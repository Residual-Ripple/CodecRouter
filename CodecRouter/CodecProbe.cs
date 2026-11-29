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
            // 先按文件头嗅探真实容器（扩展名标错也能识别），再按扩展名兜底
            var sniff = Sniff(fs);
            fs.Position = 0;
            if (sniff != null) return ProbeByContainer(fs, sniff, path);

            var ext = Path.GetExtension(path).ToLowerInvariant();
            string? byExt = ext switch
            {
                ".mp4" or ".m4v" or ".mov" or ".3gp" or ".3g2" or ".f4v" => "mp4",
                ".mkv" or ".webm" or ".mka" => "mkv",
                ".avi" or ".divx" => "avi",
                ".flv" => "flv",
                ".ts" or ".m2ts" or ".mts" or ".m2t" => "ts",
                ".wmv" or ".asf" => "asf",
                ".mpg" or ".mpeg" or ".vob" or ".m1v" or ".m2v" or ".mpv" => "ps",
                ".rm" or ".rmvb" => "rm",
                ".ogv" or ".ogg" => "ogg",
                _ => null
            };
            if (byExt != null)
            {
                var r = ProbeByContainer(fs, byExt, path);
                if (r.Codec != "UNKNOWN") return r;
                return r;
            }
            return ProbeResult.Unknown(ext.TrimStart('.').ToUpperInvariant(), "不支持解析该容器");
        }
        catch (Exception ex)
        {
            return ProbeResult.Unknown("?", "读取失败: " + ex.Message);
        }
    }

    private static string? Sniff(Stream s)
    {
        var b = new byte[16];
        int n = s.Read(b, 0, 16);
        if (n < 8) return null;
        if (n >= 8 && Encoding.ASCII.GetString(b, 4, 4) == "ftyp") return "mp4";
        if (b[0] == 0x1A && b[1] == 0x45 && b[2] == 0xDF && b[3] == 0xA3) return "mkv";
        if (Encoding.ASCII.GetString(b, 0, 4) == "RIFF" && n >= 12 && Encoding.ASCII.GetString(b, 8, 4) == "AVI ") return "avi";
        if (Encoding.ASCII.GetString(b, 0, 3) == "FLV") return "flv";
        if (Encoding.ASCII.GetString(b, 0, 4) == ".RMF") return "rm";
        if (Encoding.ASCII.GetString(b, 0, 4) == "OggS") return "ogg";
        if (b[0] == 0x30 && b[1] == 0x26 && b[2] == 0xB2 && b[3] == 0x75) return "asf";
        if (b[0] == 0x47 || (n > 4 && b[4] == 0x47)) return "ts";
        if (b[0] == 0 && b[1] == 0 && b[2] == 1 && (b[3] == 0xBA || b[3] == 0xB3)) return "ps";
        return null;
    }

    private static ProbeResult ProbeByContainer(Stream s, string kind, string path)
    {
        switch (kind)
        {
            case "mp4": return ProbeMp4(s) ?? ProbeResult.Unknown("MP4/MOV", "未能解析 stsd");
            case "mkv": return ProbeMatroska(s) ?? ProbeResult.Unknown("MKV/WebM", "未能解析 CodecID");
            case "avi": return ProbeAvi(s) ?? ProbeResult.Unknown("AVI", "未能解析 strf");
            case "flv": return ProbeFlv(s) ?? ProbeResult.Unknown("FLV", "未能解析视频 Tag");
            case "ts": return ProbeTs(s) ?? ProbeResult.Unknown("MPEG-TS", "未能解析 PAT/PMT");
            case "asf": return ProbeAsf(s) ?? ProbeResult.Unknown("ASF/WMV", "未能解析流属性");
            case "ps": return ProbePs(s) ?? ProbeResult.Unknown("MPEG-PS", "未能找到序列头");
            case "rm": return ProbeRm(s) ?? ProbeResult.Unknown("RealMedia", "未能解析视频流");
            case "ogg": return ProbeOgg(s) ?? ProbeResult.Unknown("Ogg", "未能解析流标识");
            default: return ProbeResult.Unknown("?", "未知容器");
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

    // ---------- FLV ----------
    private static ProbeResult? ProbeFlv(Stream s)
    {
        var hdr = new byte[13];
        if (s.Read(hdr, 0, 13) < 13) return null;
        if (Encoding.ASCII.GetString(hdr, 0, 3) != "FLV") return null;
        long limit = Math.Min(s.Length, 4 * 1024 * 1024);
        var tag = new byte[11];
        while (s.Position + 11 <= limit)
        {
            if (s.Read(tag, 0, 11) < 11) return null;
            int type = tag[0] & 0x1F;
            int size = (tag[1] << 16) | (tag[2] << 8) | tag[3];
            if (type == 9 && size >= 1) // video tag
            {
                int first = s.ReadByte();
                if (first < 0) return null;
                if ((first & 0x80) != 0) // Enhanced FLV：packetType(1) + FourCC(4)
                {
                    s.ReadByte(); // packetType
                    var four = new byte[4];
                    if (s.Read(four, 0, 4) == 4)
                    {
                        var f = Encoding.ASCII.GetString(four).ToLowerInvariant();
                        var (c, d) = f switch
                        {
                            "hvc1" or "hev1" => ("HEVC", "HEVC / H.265"),
                            "avc1" => ("H264", "H.264 / AVC"),
                            "av01" => ("AV1", "AV1"),
                            "vp09" => ("VP9", "VP9"),
                            _ => ("UNKNOWN", "其他 (" + f + ")")
                        };
                        return new ProbeResult("FLV", c, d, "Enhanced FLV FourCC: " + f);
                    }
                    return null;
                }
                int codecId = first & 0x0F;
                var (codec, display) = codecId switch
                {
                    2 => ("H263", "Sorenson H.263"),
                    3 => ("SCREEN", "Screen Video"),
                    4 or 5 => ("VP6", "VP6"),
                    6 => ("SCREEN", "Screen Video 2"),
                    7 => ("H264", "H.264 / AVC"),
                    _ => ("UNKNOWN", "其他 (codecid " + codecId + ")")
                };
                return new ProbeResult("FLV", codec, display, "FLV VideoTag codecID: " + codecId);
            }
            s.Position += size + 4; // payload + PreviousTagSize
        }
        return null;
    }

    // ---------- MPEG-TS（PAT → PMT → stream_type） ----------
    private static ProbeResult? ProbeTs(Stream s)
    {
        // 探测包长：188（TS）或 192（M2TS，4 字节时间戳前缀）
        int pkt = 188, offset = 0;
        var probe = new byte[400];
        int got = s.Read(probe, 0, 400);
        if (got >= 380 && probe[0] == 0x47 && probe[188] == 0x47) { pkt = 188; offset = 0; }
        else if (got >= 388 && probe[4] == 0x47 && probe[196] == 0x47) { pkt = 192; offset = 4; }
        else return null;
        s.Position = 0;

        long limit = Math.Min(s.Length, 4 * 1024 * 1024);
        int pmtPid = -1;
        string? found = null;
        var buf = new byte[pkt];
        while (s.Position + pkt <= limit && found == null)
        {
            if (s.Read(buf, 0, pkt) < pkt) break;
            if (buf[offset] != 0x47) { s.Position -= pkt - 1; continue; } // 重新对齐
            int pid = ((buf[offset + 1] & 0x1F) << 8) | buf[offset + 2];
            bool pusi = (buf[offset + 1] & 0x40) != 0;
            int afc = (buf[offset + 3] >> 4) & 3;
            int pos = offset + 4;
            if ((afc & 2) != 0) pos += 1 + buf[pos];
            if ((afc & 1) == 0 || pos >= offset + pkt) continue;
            if (pusi) pos += 1 + buf[pos]; // pointer_field
            if (pos + 8 > offset + pkt) continue;

            if (pid == 0 && pmtPid < 0 && buf[pos] == 0x00) // PAT
            {
                int secLen = ((buf[pos + 1] & 0x0F) << 8) | buf[pos + 2];
                int end = Math.Min(pos + 3 + secLen - 4, offset + pkt); // 去 CRC
                for (int p = pos + 8; p + 4 <= end; p += 4)
                {
                    int progNum = (buf[p] << 8) | buf[p + 1];
                    int pidVal = ((buf[p + 2] & 0x1F) << 8) | buf[p + 3];
                    if (progNum != 0) { pmtPid = pidVal; break; }
                }
            }
            else if (pid == pmtPid && buf[pos] == 0x02) // PMT
            {
                int secLen = ((buf[pos + 1] & 0x0F) << 8) | buf[pos + 2];
                int end = Math.Min(pos + 3 + secLen - 4, offset + pkt);
                if (pos + 12 > end) continue;
                int infoLen = ((buf[pos + 10] & 0x0F) << 8) | buf[pos + 11];
                int p = pos + 12 + infoLen;
                while (p + 5 <= end)
                {
                    int st = buf[p];
                    int esLen = ((buf[p + 3] & 0x0F) << 8) | buf[p + 4];
                    var (c, d) = st switch
                    {
                        0x01 => ("MPEG1", "MPEG-1"),
                        0x02 => ("MPEG2", "MPEG-2"),
                        0x10 => ("MPEG4", "MPEG-4 Part 2"),
                        0x1B => ("H264", "H.264 / AVC"),
                        0x24 => ("HEVC", "HEVC / H.265"),
                        0x06 => ("UNKNOWN", "私有流 (PES 0x06)"),
                        _ => ("", "")
                    };
                    if (c.Length > 0)
                    {
                        found = c;
                        return new ProbeResult(pkt == 192 ? "M2TS" : "MPEG-TS", c, d,
                            $"PMT stream_type: 0x{st:X2}");
                    }
                    p += 5 + esLen;
                }
            }
        }
        return null;
    }

    // ---------- ASF / WMV ----------
    private static readonly byte[] AsfHeaderGuid =
        { 0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C };
    private static readonly byte[] AsfStreamPropsGuid =
        { 0xB7, 0xDC, 0x07, 0x91, 0xA9, 0xB7, 0x11, 0xCF, 0x8E, 0xE6, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65 };
    private static readonly byte[] AsfVideoMediaGuid =
        { 0xC0, 0xEF, 0x19, 0xBC, 0x4D, 0x5B, 0xCF, 0x11, 0x8E, 0xE5, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65 };

    private static ProbeResult? ProbeAsf(Stream s)
    {
        var hdr = new byte[30];
        if (s.Read(hdr, 0, 30) < 30) return null;
        if (!hdr.AsSpan(0, 16).SequenceEqual(AsfHeaderGuid)) return null;
        long headerSize = (long)ReadU64Le(hdr, 16);
        long end = Math.Min(s.Length, headerSize);
        var obj = new byte[24];
        while (s.Position + 24 <= end)
        {
            long start = s.Position;
            if (s.Read(obj, 0, 24) < 24) return null;
            long size = (long)ReadU64Le(obj, 16);
            if (size < 24) return null;
            long payload = start + 24;
            long objEnd = Math.Min(start + size, end);
            if (obj.AsSpan(0, 16).SequenceEqual(AsfStreamPropsGuid) && size >= 24 + 78)
            {
                var body = new byte[78];
                if (s.Read(body, 0, 78) < 78) return null;
                if (body.AsSpan(0, 16).SequenceEqual(AsfVideoMediaGuid))
                {
                    // body: streamType(16) + ecType(16) + timeOffset(8) + typeSpecificLen(4)
                    //       + ecLen(4) + flags(2) + reserved(4) = 54，随后 BITMAPINFOHEADER
                    string fourcc = Encoding.ASCII.GetString(body, 54 + 16, 4).Trim('\0', ' ');
                    var (c, d) = fourcc.ToUpperInvariant() switch
                    {
                        "WMV1" => ("WMV", "WMV7"),
                        "WMV2" => ("WMV", "WMV8"),
                        "WMV3" => ("WMV", "WMV9"),
                        "WVC1" => ("WMV", "VC-1"),
                        "MP4S" or "MP42" => ("MPEG4", "MPEG-4 Part 2"),
                        "H264" or "AVC1" => ("H264", "H.264 / AVC"),
                        "HEVC" or "HVC1" => ("HEVC", "HEVC / H.265"),
                        _ => ("UNKNOWN", "其他 (" + fourcc + ")")
                    };
                    return new ProbeResult("ASF/WMV", c, d, "biCompression: " + fourcc);
                }
            }
            s.Position = objEnd;
        }
        return null;
    }

    // ---------- MPEG-PS ----------
    private static ProbeResult? ProbePs(Stream s)
    {
        long limit = Math.Min(s.Length, 4 * 1024 * 1024);
        var buf = new byte[1024 * 1024 + 4];
        long scanned = 0;
        bool sawPack = false;
        int carry = 0;
        while (scanned < limit)
        {
            int want = (int)Math.Min(buf.Length - carry, limit - scanned);
            int n = s.Read(buf, carry, want);
            if (n <= 0) break;
            int total = carry + n;
            for (int i = 0; i + 4 <= total; i++)
            {
                if (buf[i] != 0 || buf[i + 1] != 0 || buf[i + 2] != 1) continue;
                if (buf[i + 3] == 0xBA) sawPack = true;
                if (buf[i + 3] == 0xB3) // sequence header → MPEG-1/2 视频
                {
                    // 向后找 sequence extension（00 00 01 B5，首字节高 4 位为 1）→ MPEG-2
                    bool mpeg2 = false;
                    for (int j = i + 4; j + 5 <= total; j++)
                    {
                        if (buf[j] == 0 && buf[j + 1] == 0 && buf[j + 2] == 1 && buf[j + 3] == 0xB5
                            && (buf[j + 4] & 0xF0) == 0x10) { mpeg2 = true; break; }
                        if (buf[j] == 0 && buf[j + 1] == 0 && buf[j + 2] == 1 && buf[j + 3] == 0xB7) break;
                    }
                    return new ProbeResult("MPEG-PS", mpeg2 ? "MPEG2" : "MPEG1",
                        mpeg2 ? "MPEG-2" : "MPEG-1", "sequence header 0x000001B3" + (mpeg2 ? " + extension" : ""));
                }
            }
            scanned += n;
            carry = Math.Min(4, total);
            Array.Copy(buf, total - carry, buf, 0, carry);
        }
        return sawPack ? ProbeResult.Unknown("MPEG-PS", "找到 pack 头但无视频序列头") : null;
    }

    // ---------- RealMedia ----------
    private static ProbeResult? ProbeRm(Stream s)
    {
        var hdr = new byte[4];
        if (s.Read(hdr, 0, 4) < 4 || Encoding.ASCII.GetString(hdr) != ".RMF") return null;
        // 在前 256KB 内查找 RealVideo FourCC（RV10/RV20/RV30/RV40/RVTR）
        long limit = Math.Min(s.Length, 256 * 1024);
        var buf = new byte[(int)limit];
        int n = s.Read(buf, 0, buf.Length);
        string text = Encoding.ASCII.GetString(buf, 0, n);
        foreach (var (fcc, name) in new[]
        {
            ("RV40", "RealVideo 9/10"), ("RV30", "RealVideo 8"),
            ("RV20", "RealVideo G2"), ("RV10", "RealVideo 1"), ("RVTR", "RealVideo (transform)")
        })
        {
            if (text.Contains(fcc))
                return new ProbeResult("RealMedia", "REAL", name, "FourCC: " + fcc);
        }
        return null;
    }

    // ---------- Ogg ----------
    private static ProbeResult? ProbeOgg(Stream s)
    {
        var hdr = new byte[4];
        if (s.Read(hdr, 0, 4) < 4 || Encoding.ASCII.GetString(hdr) != "OggS") return null;
        long limit = Math.Min(s.Length, 256 * 1024);
        s.Position = 0;
        var buf = new byte[(int)limit];
        int n = s.Read(buf, 0, buf.Length);
        // Theora 标识包：0x80 + "theora"
        for (int i = 0; i + 7 <= n; i++)
        {
            if (buf[i] == 0x80 && buf[i + 1] == 't' && buf[i + 2] == 'h' && buf[i + 3] == 'e'
                && buf[i + 4] == 'o' && buf[i + 5] == 'r' && buf[i + 6] == 'a')
                return new ProbeResult("Ogg", "THEORA", "Theora", "identification header: 0x80 theora");
        }
        return ProbeResult.Unknown("Ogg", "未找到 Theora 视频流（可能为纯音频）");
    }

    private static uint ReadU32(byte[] b, int o) =>
        (uint)((b[o] << 24) | (b[o + 1] << 16) | (b[o + 2] << 8) | b[o + 3]);

    private static uint ReadU32Le(byte[] b, int o) =>
        (uint)(b[o] | (b[o + 1] << 8) | (b[o + 2] << 16) | (b[o + 3] << 24));

    private static ulong ReadU64Le(byte[] b, int o) =>
        ReadU32Le(b, o) | ((ulong)ReadU32Le(b, o + 4) << 32);

    private static ulong ReadU64(byte[] b, int o) =>
        ((ulong)ReadU32(b, o) << 32) | ReadU32(b, o + 4);
}