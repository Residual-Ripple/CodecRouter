// 视频内嵌封面提取（MP4 covr / MKV cover 附件），纯 C++ 无外部依赖
#pragma once
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
#include <vector>

namespace cover {

inline uint32_t U32(const uint8_t* b) {
    return (uint32_t(b[0]) << 24) | (uint32_t(b[1]) << 16) | (uint32_t(b[2]) << 8) | b[3];
}
inline uint64_t U64(const uint8_t* b) {
    return (uint64_t(U32(b)) << 32) | U32(b + 4);
}

class Reader {
public:
    explicit Reader(FILE* f) : f_(f) {}
    int64_t pos() { return _ftelli64(f_); }
    bool seek(int64_t p) { return _fseeki64(f_, p, SEEK_SET) == 0; }
    bool read(uint8_t* buf, size_t n) { return fread(buf, 1, n, f_) == n; }
    int64_t size() {
        int64_t cur = pos();
        _fseeki64(f_, 0, SEEK_END);
        int64_t end = pos();
        seek(cur);
        return end;
    }
private:
    FILE* f_;
};

// ---------- MP4 ----------
inline bool IsContainer(const char* t) {
    static const char* list[] = {"moov","udta","ilst","trak","mdia","minf","stbl"};
    for (auto s : list) if (!memcmp(t, s, 4)) return true;
    return false;
}

inline bool ReadDataAtom(Reader& r, int64_t end, std::vector<uint8_t>& out) {
    uint8_t hdr[16];
    while (r.pos() + 8 <= end) {
        int64_t start = r.pos();
        if (!r.read(hdr, 8)) return false;
        int64_t size = U32(hdr);
        if (size < 8) return false;
        int64_t boxEnd = start + size; if (boxEnd > end) boxEnd = end;
        if (!memcmp(hdr + 4, "data", 4) && size > 16) {
            int64_t len = boxEnd - (start + 16);
            if (len <= 0 || len > 32 * 1024 * 1024) return false;
            r.seek(start + 16);
            out.resize((size_t)len);
            return r.read(out.data(), out.size());
        }
        r.seek(boxEnd);
    }
    return false;
}

inline bool WalkMp4(Reader& r, int64_t end, int depth, std::vector<uint8_t>& out) {
    if (depth > 10) return false;
    uint8_t hdr[16];
    while (r.pos() + 8 <= end) {
        int64_t start = r.pos();
        if (!r.read(hdr, 8)) return false;
        int64_t size = U32(hdr);
        int hdrLen = 8;
        if (size == 1) {
            if (!r.read(hdr + 8, 8)) return false;
            size = (int64_t)U64(hdr + 8);
            hdrLen = 16;
        } else if (size == 0) size = end - start;
        if (size < hdrLen) return false;
        int64_t payload = start + hdrLen;
        int64_t boxEnd = start + size; if (boxEnd > end) boxEnd = end;
        const char* t = (const char*)hdr + 4;

        if (!memcmp(t, "covr", 4)) {
            r.seek(payload);
            if (ReadDataAtom(r, boxEnd, out)) return true;
        } else if (!memcmp(t, "meta", 4)) {
            r.seek(payload + 4); // fullbox
            if (WalkMp4(r, boxEnd, depth + 1, out)) return true;
        } else if (IsContainer(t)) {
            r.seek(payload);
            if (WalkMp4(r, boxEnd, depth + 1, out)) return true;
        }
        r.seek(boxEnd);
    }
    return false;
}

// ---------- EBML (MKV) ----------
inline uint64_t Vint(Reader& r, bool keepMarker) {
    int first = 0;
    if (!r.read((uint8_t*)&first, 1) || first <= 0) return UINT64_MAX;
    int len = 1;
    while (len <= 8 && (first & (0x80 >> (len - 1))) == 0) len++;
    if (len > 8) return UINT64_MAX;
    uint64_t val = keepMarker ? (uint64_t)first : (uint64_t)(first & (0xFF >> len));
    for (int i = 1; i < len; i++) {
        uint8_t b;
        if (!r.read(&b, 1)) return UINT64_MAX;
        val = (val << 8) | b;
    }
    if (!keepMarker && val == (1ULL << (7 * len)) - 1) return UINT64_MAX;
    return val;
}

inline bool ParseAttachedFile(const std::vector<uint8_t>& buf, std::vector<uint8_t>& out) {
    // 内存版 EBML 解析
    size_t p = 0;
    auto vint = [&](bool keep, uint64_t& v) -> bool {
        if (p >= buf.size()) return false;
        uint8_t first = buf[p++];
        if (first == 0) return false;
        int len = 1;
        while (len <= 8 && (first & (0x80 >> (len - 1))) == 0) len++;
        if (len > 8 || p + len - 1 > buf.size()) return false;
        v = keep ? first : (first & (0xFF >> len));
        for (int i = 1; i < len; i++) v = (v << 8) | buf[p++];
        if (!keep && v == (1ULL << (7 * len)) - 1) return false;
        return true;
    };
    std::string name, mime;
    std::vector<uint8_t> data;
    while (p < buf.size()) {
        uint64_t id, size;
        if (!vint(true, id) || !vint(false, size)) return false;
        if (p + size > buf.size()) return false;
        if (id == 0x466E) name.assign((const char*)buf.data() + p, (size_t)size);
        else if (id == 0x4660) mime.assign((const char*)buf.data() + p, (size_t)size);
        else if (id == 0x465C) data.assign(buf.begin() + p, buf.begin() + p + (size_t)size);
        p += (size_t)size;
    }
    if (data.empty()) return false;
    for (auto& c : name) c = (char)tolower((unsigned char)c);
    bool isCover = name.rfind("cover", 0) == 0 || name.find("poster") != std::string::npos ||
                   name.find("folder") != std::string::npos || mime.rfind("image/", 0) == 0;
    if (!isCover) return false;
    out = std::move(data);
    return true;
}

inline bool IsMaster(uint64_t id) {
    switch (id) {
        case 0x1A45DFA3: case 0x18538067: case 0x1941A469: case 0x61A7:
        case 0x114D9B74: case 0x1654AE6B: case 0xAE: case 0x1F43B675:
        case 0x1254C367: case 0x7373:
            return true;
    }
    return false;
}

inline bool WalkEbml(Reader& r, int64_t end, int depth, std::vector<uint8_t>& out) {
    if (depth > 8) return false;
    while (r.pos() < end) {
        uint64_t id = Vint(r, true);
        if (id == UINT64_MAX) return false;
        uint64_t size = Vint(r, false);
        if (size == UINT64_MAX) return false;
        int64_t payload = r.pos();
        int64_t boxEnd = payload + (int64_t)size;
        if (boxEnd > end || boxEnd <= payload) return false;

        if (id == 0x61A7 && size <= 32 * 1024 * 1024) { // AttachedFile
            std::vector<uint8_t> buf((size_t)size);
            if (r.read(buf.data(), buf.size()) && ParseAttachedFile(buf, out)) return true;
        } else if (IsMaster(id)) {
            if (WalkEbml(r, boxEnd, depth + 1, out)) return true;
        }
        r.seek(boxEnd);
    }
    return false;
}

// 入口：成功返回封面字节
inline bool Extract(const wchar_t* path, std::vector<uint8_t>& out) {
    FILE* f = _wfopen(path, L"rb");
    if (!f) return false;
    Reader r(f);
    std::wstring ext;
    const wchar_t* dot = wcsrchr(path, L'.');
    if (dot) { ext = dot; for (auto& c : ext) c = (wchar_t)towlower(c); }
    bool ok = false;
    int64_t sz = r.size();
    if (ext == L".mp4" || ext == L".m4v" || ext == L".mov" || ext == L".3gp")
        ok = WalkMp4(r, sz, 0, out);
    else if (ext == L".mkv" || ext == L".webm")
        ok = WalkEbml(r, sz, 0, out);
    fclose(f);
    return ok;
}

} // namespace cover