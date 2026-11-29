using System.IO;
using System.Text;

namespace CodecRouter;

public record ProbeResult(string Container, string Codec, string CodecDisplay, string Detail)
{
    public static ProbeResult Unknown(string container, string detail) =>
        new(container, "UNKNOWN", "未知编码", detail);
}

/// <summary>
/// 轻量级容器解析器：直接读取 MP4/MOV、MKV/WebM、AVI 的文件头识别视频编码，
/// 不依赖 FFmpeg 等外部组件。
/// </summary>
public static class CodecProbe
{
    public static ProbeResult Probe(string path)
    {
        try
        {
            using var fs = File.OpenRead(path);
            var ext = Path.GetExtension(path).ToLowerInvariant();
            // MP4 / MOV / M4V
            if (ext is ".mp4" or ".mov" or ".m4v" or ".3gp")
                return ProbeMp4(fs) ?? ProbeResult.Unknown("MP4/MOV", "未能解析 stsd");
            // Matroska / WebM
            if (ext is ".mkv" or ".webm" or ".mka")
                return ProbeMatroska(fs) ?? ProbeResult.Unknown("MKV/WebM", "未能解析 CodecID");
            // AVI
            if (ext is ".avi" or ".divx")
                return ProbeAvi(fs) ?? ProbeResult.Unknown("AVI", "未能解析 strf");
            // 其他容器：按扩展名推断
            return ext switch
            {
                ".ts" or ".m2ts" or ".mts" => new ProbeResult("MPEG-TS", "UNKNOWN", "未知编码", "TS 流需播放器自行识别"),
                ".wmv" or ".asf" => new ProbeResult("ASF/WMV", "WMV", "WMV/VC-1", "按扩展名推断"),
                ".flv" => new ProbeResult("FLV", "H264", "H.264 (推断)", "按扩展名推断"),
                ".mpg" or ".mpeg" or ".vob" => new ProbeResult("MPEG-PS", "MPEG2", "MPEG-2 (推断)", "按扩展名推断"),
                _ => ProbeResult.Unknown(ext.TrimStart('.').ToUpperInvariant(), "不支持解析该容器")
            };
        }
        catch (Exception ex)
        {
            return ProbeResult.Unknown("?", "读取失败: " + ex.Message);
        }
    }

    // ---------- MP4 ----------
    private static readonly HashSet<string> Mp4Containers = new()
        { "moov", "trak", "mdia", "minf", "stbl", "edts", "udta", "mvex" };

    private static ProbeResult? ProbeMp4(Stream s)
    {
        string? found = null;
        WalkMp4(s, s.Length, 0, ref found);
        if (found == null) return null;
        var (codec, display) = MapMp4Codec(found);
        return new ProbeResult("MP4/MOV", codec, display, "stsd sample entry: " + found);
    }

    private static void WalkMp4(Stream s, long end, int depth, ref string? found)
    {
        if (depth > 8 || found != null) return;
        var hdr = new byte[16];
        while (s.Position + 8 <= end && found == null)
        {
            long boxStart = s.Position;
            if (s.Read(hdr, 0, 8) < 8) return;
            long size = ReadU32(hdr, 0);
            string type = Encoding.ASCII.GetString(hdr, 4, 4);
            int hdrLen = 8;
            if (size == 1)
            {
                if (s.Read(hdr, 8, 8) < 8) return;
                size = (long)ReadU64(hdr, 8);
                hdrLen = 16;
            }
            else if (size == 0) size = end - boxStart;
            if (size < hdrLen) return;
            long payload = boxStart + hdrLen;
            long boxEnd = Math.Min(boxStart + size, end);

            if (type == "stsd")
            {
                s.Position = payload + 8; // version/flags + entry_count
                if (s.Position + 8 <= boxEnd)
                {
                    s.Read(hdr, 0, 8);
                    found = Encoding.ASCII.GetString(hdr, 4, 4).Trim();
                }
                return;
            }
            if (Mp4Containers.Contains(type))
            {
                s.Position = payload;
                WalkMp4(s, boxEnd, depth + 1, ref found);
                if (found != null) return;
            }
            s.Position = boxEnd;
        }
    }

    private static (string, string) MapMp4Codec(string f) => f.ToLowerInvariant() switch
    {
        "hvc1" or "hev1" or "hvt1" => ("HEVC", "HEVC / H.265"),
        "avc1" or "avc2" or "avc3" or "dva1" or "dvav" => ("H264", "H.264 / AVC"),
        "av01" => ("AV1", "AV1"),
        "vp09" => ("VP9", "VP9"),
        "vp08" => ("VP8", "VP8"),
        "mp4v" or "xvid" or "divx" => ("MPEG4", "MPEG-4 Part 2"),
        "dvh1" or "dvhe" => ("HEVC", "HEVC / H.265 (Dolby Vision)"),
        "encv" => ("UNKNOWN", "加密视频"),
        _ => ("UNKNOWN", "其他 (" + f + ")")
    };

    // ---------- Matroska / WebM (EBML) ----------
    private static ProbeResult? ProbeMatroska(Stream s)
    {
        // 在前 8MB 内查找 Tracks 元素（跳过 Cluster 大段数据）
        long limit = Math.Min(s.Length, 8 * 1024 * 1024);
        string? codecId = null;
        WalkEbml(s, limit, 0, ref codecId);
        if (codecId == null) return null;
        var (codec, display) = MapMkvCodec(codecId);
        return new ProbeResult("MKV/WebM", codec, display, "CodecID: " + codecId);
    }

    // 需要递归进入的 Master 元素 ID
    private static readonly HashSet<ulong> EbmlMasters = new()
    {
        0x1A45DFA3, // EBML
        0x18538067, // Segment
        0x1654AE6B, // Tracks
        0xAE,       // TrackEntry
        0x114D9B74, // SeekHead
        0x1F43B675, // Cluster (进入但通常很快跳过)
    };

    private static void WalkEbml(Stream s, long end, int depth, ref string? codecId)
    {
        if (depth > 6 || codecId != null) return;
        while (s.Position < end && codecId == null)
        {
            ulong id = ReadVint(s, keepMarker: true);
            if (id == ulong.MaxValue) return;
            ulong size = ReadVint(s, keepMarker: false);
            if (size == ulong.MaxValue) return;
            long payload = s.Position;
            long boxEnd = payload + (long)size;
            if (boxEnd > s.Length) return;

            if (id == 0x86) // CodecID (string)
            {
                int len = (int)Math.Min(size, 64);
                var buf = new byte[len];
                s.Read(buf, 0, len);
                codecId = Encoding.ASCII.GetString(buf).TrimEnd('\0');
                return;
            }
            if (EbmlMasters.Contains(id))
            {
                // Cluster 内不含 Tracks，直接跳过以提速
                if (id != 0x1F43B675)
                {
                    WalkEbml(s, Math.Min(boxEnd, end), depth + 1, ref codecId);
                    if (codecId != null) return;
                }
            }
            if (boxEnd <= payload) return;
            s.Position = boxEnd;
        }
    }

    private static ulong ReadVint(Stream s, bool keepMarker)
    {
        int first = s.ReadByte();
        if (first <= 0) return ulong.MaxValue;
        int len = 1;
        while (len <= 8 && (first & (0x80 >> (len - 1))) == 0) len++;
        if (len > 8) return ulong.MaxValue;
        ulong val = keepMarker ? (ulong)first : (ulong)(first & (0xFF >> len));
        for (int i = 1; i < len; i++)
        {
            int b = s.ReadByte();
            if (b < 0) return ulong.MaxValue;
            val = (val << 8) | (byte)b;
        }
        // 全 1 表示未知长度
        ulong allOnes = (1UL << (7 * len)) - 1;
        if (!keepMarker && val == allOnes) return ulong.MaxValue;
        return val;
    }

    private static (string, string) MapMkvCodec(string id) => id switch
    {
        "V_MPEGH/ISO/HEVC" => ("HEVC", "HEVC / H.265"),
        "V_MPEG4/ISO/AVC" => ("H264", "H.264 / AVC"),
        "V_AV1" => ("AV1", "AV1"),
        "V_VP9" => ("VP9", "VP9"),
        "V_VP8" => ("VP8", "VP8"),
        "V_MPEG4/MS/V3" or "V_MPEG4/ISO/ASP" or "V_MPEG4/ISO/SP" => ("MPEG4", "MPEG-4 Part 2"),
        "V_MPEG2" => ("MPEG2", "MPEG-2"),
        "V_MPEG1" => ("MPEG1", "MPEG-1"),
        _ => ("UNKNOWN", "其他 (" + id + ")")
    };

    // ---------- AVI ----------
    private static ProbeResult? ProbeAvi(Stream s)
    {
        var hdr = new byte[12];
        if (s.Read(hdr, 0, 12) < 12) return null;
        if (Encoding.ASCII.GetString(hdr, 0, 4) != "RIFF") return null;
        long end = Math.Min(s.Length, 12 + ReadU32Le(hdr, 4));
        string? fourcc = FindAviVidsStrf(s, end, 0);
        if (fourcc == null) return null;
        var (codec, display) = MapAviCodec(fourcc);
        return new ProbeResult("AVI", codec, display, "biCompression: " + fourcc);
    }

    private static string? FindAviVidsStrf(Stream s, long end, int depth)
    {
        if (depth > 6) return null;
        var hdr = new byte[12];
        bool sawVids = false;
        while (s.Position + 8 <= end)
        {
            long start = s.Position;
            if (s.Read(hdr, 0, 8) < 8) return null;
            string type = Encoding.ASCII.GetString(hdr, 0, 4);
            long size = ReadU32Le(hdr, 4);
            long payload = start + 8;
            long boxEnd = Math.Min(payload + size + (size % 2), end);

            if (type == "LIST")
            {
                if (s.Read(hdr, 8, 4) < 4) return null;
                string listType = Encoding.ASCII.GetString(hdr, 8, 4);
                if (listType == "strl")
                {
                    var r = FindAviVidsStrf(s, boxEnd, depth + 1);
                    if (r != null) return r;
                }
                else
                {
                    var r = FindAviVidsStrf(s, boxEnd, depth + 1);
                    if (r != null) return r;
                }
            }
            else if (type == "strh")
            {
                var b = new byte[8];
                if (s.Read(b, 0, 8) == 8)
                    sawVids = Encoding.ASCII.GetString(b, 0, 4) == "vids";
            }
            else if (type == "strf" && sawVids)
            {
                var b = new byte[20];
                if (s.Read(b, 0, 20) == 20)
                    return Encoding.ASCII.GetString(b, 16, 4).Trim('\0', ' ');
            }
            s.Position = boxEnd;
        }
        return null;
    }

    private static (string, string) MapAviCodec(string f) => f.ToUpperInvariant() switch
    {
        "HEVC" or "H265" or "HVC1" or "HEV1" => ("HEVC", "HEVC / H.265"),
        "H264" or "X264" or "AVC1" or "DAVC" => ("H264", "H.264 / AVC"),
        "AV01" => ("AV1", "AV1"),
        "VP90" => ("VP9", "VP9"),
        "VP80" => ("VP8", "VP8"),
        "XVID" or "DIVX" or "DX50" or "FMP4" or "MP4V" or "DIV3" or "MP43" => ("MPEG4", "MPEG-4 Part 2"),
        "MPG2" or "MPEG" => ("MPEG2", "MPEG-2"),
        "WMV3" or "WVC1" => ("WMV", "WMV/VC-1"),
        _ => ("UNKNOWN", "其他 (" + f + ")")
    };

    private static uint ReadU32(byte[] b, int o) =>
        (uint)((b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3]);

    private static uint ReadU32Le(byte[] b, int o) =>
        (uint)(b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24));

    private static ulong ReadU64(byte[] b, int o) =>
        ((ulong)ReadU32(b, o) << 32) | ReadU32(b, o + 4);
}