"""
Pathway to Glory: Reforged — Batch HD Texture Exporter for `assets_hd/overrides/`
-------------------------------------------------------------------------------
Extracts all 180 unique terrain `.tc` textures (and optionally map props) from
`system/apps/6r72/data.pak` to 32-bit RGBA PNGs inside `assets_hd/raw_export/`
so you can batch-upscale them 4x with Real-ESRGAN / 4x-UltraSharp (e.g.:
    realesrgan-ncnn-vulkan -i assets_hd/raw_export -o assets_hd/overrides -n realesrgan-x4plus
) and the game will automatically load every PNG from `assets_hd/overrides/` at
the EXACT original world scale!

Animated `.tc` sprites (several frames) need one PNG per frame in `overrides/`:
`<name>.png` (frame 0), `<name>_f1.png`, `<name>_f2.png`, ... If any frame is
missing, the game keeps the original animated sprite instead of freezing it.
(This exporter only writes frame 0, which is all the terrain textures use.)

Usage (from project root):
    python tools/export_hd_assets.py
"""
import os
import struct
import zlib

PAK_PATH = os.path.join("system", "apps", "6r72", "data.pak")
OUT_ROOT = os.path.join("assets_hd", "raw_export")


def pak_hash(path: str) -> int:
    if path.startswith(".") and len(path) >= 2:
        path = path[2:]
    b = path.encode("latin1")
    h, seed = 0, len(b)
    for c in b:
        if 0x61 <= c <= 0x7A:
            c -= 0x20
        if c == ord("\\"):
            c = ord("/")
        h = (h + c * seed) & 0xFFFFFFFF
        s = seed if seed < 0x80000000 else seed - 0x100000000
        seed = (((s >> 16) & 0xFFFFFFFF) + (seed & 0xFFFF) * 18000) & 0xFFFFFFFF
    return h & 0x7FFFFFFF


def decode_tc_frame0(data: bytes):
    if len(data) < 8:
        return None
    flags, w, h, _ = struct.unpack_from("<HHHH", data, 0)
    if w == 0 or h == 0 or w > 1024 or h > 1024:
        return None
    img = bytearray(w * h * 4)

    def argb(c, opaque):
        a = 255 if opaque else ((c >> 12) & 0xF) * 17
        r = ((c >> 8) & 0xF) * 17
        g = ((c >> 4) & 0xF) * 17
        b = (c & 0xF) * 17
        return bytes([r, g, b, a])

    if flags == 0:
        pos = 8
        bw = (w // 4) or ((w + 3) // 4)
        bh = (h // 4) or ((h + 3) // 4)
        for by in range(bh):
            for bx in range(bw):
                if pos + 12 > len(data):
                    break
                idxs, p0, p1, p2, p3 = struct.unpack_from("<IHHHH", data, pos)
                pos += 12
                pal = (p0, p1, p2, p3)
                for py in range(4):
                    y = by * 4 + py
                    if y >= h:
                        continue
                    for px in range(4):
                        x = bx * 4 + px
                        if x >= w:
                            continue
                        ci = (idxs >> ((py * 4 + px) * 2)) & 3
                        o = (y * w + x) * 4
                        img[o : o + 4] = argb(pal[ci], True)
    elif flags in (1, 3):
        pos = 8
        for y in range(h):
            if pos + 2 > len(data):
                break
            skip, cnt = data[pos], data[pos + 1]
            pos += 2
            if skip == 255 and cnt == 255:
                continue
            for i in range(cnt):
                if pos + 2 > len(data):
                    break
                c = struct.unpack_from("<H", data, pos)[0]
                pos += 2
                x = skip + i
                if x < w:
                    o = (y * w + x) * 4
                    img[o : o + 4] = argb(c, False)
    elif flags in (4, 8):
        pos = 12
        fend = len(data)
        if flags == 8:
            if pos + 4 > len(data):
                return None
            fsz = struct.unpack_from("<I", data, pos)[0]
            pos += 4
            fend = min(pos + fsz, len(data))
        for y in range(h):
            if pos >= fend:
                break
            if pos + 2 <= fend and data[pos] == 0xFF and data[pos + 1] == 0xFF:
                pos += 2
                continue
            x = 0
            while x < w and pos + 2 <= fend:
                skip, acnt = data[pos], data[pos + 1]
                pos += 2
                x += skip
                for _ in range(acnt):
                    if pos + 2 > fend:
                        break
                    c = struct.unpack_from("<H", data, pos)[0]
                    pos += 2
                    if x < w:
                        o = (y * w + x) * 4
                        img[o : o + 4] = argb(c, False)
                    x += 1
                if pos + 2 > fend:
                    break
                ocnt = struct.unpack_from("<H", data, pos)[0]
                pos += 2
                for _ in range(ocnt):
                    if pos + 2 > fend:
                        break
                    c = struct.unpack_from("<H", data, pos)[0]
                    pos += 2
                    if x < w:
                        o = (y * w + x) * 4
                        img[o : o + 4] = argb(c, True)
                    x += 1
    else:
        return None
    return w, h, bytes(img)


def write_png(path: str, w: int, h: int, rgba: bytes):
    os.makedirs(os.path.dirname(path), exist_ok=True)

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)
        )

    raw = b"".join(b"\x00" + rgba[y * w * 4 : (y + 1) * w * 4] for y in range(h))
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 6))
        + chunk(b"IEND", b"")
    )
    with open(path, "wb") as f:
        f.write(png)


def main():
    if not os.path.isfile(PAK_PATH):
        raise SystemExit(f"Could not find {PAK_PATH}. Run from the project root.")

    with open(PAK_PATH, "rb") as f:
        raw_pak = f.read()
    _, count = struct.unpack_from("<II", raw_pak, 0)
    entries = {
        struct.unpack_from("<I", raw_pak, 8 + i * 17)[0]: struct.unpack_from(
            "<IIIBI", raw_pak, 8 + i * 17
        )
        for i in range(count)
    }

    def read_pak(p: str):
        e = entries.get(pak_hash(p))
        if not e:
            return None
        _, csz, _, flg, off = e
        ch = raw_pak[off : off + csz]
        return zlib.decompress(ch) if flg == 1 else ch

    lm = read_pak("data/level/ingame_levelmaps.txt").decode("latin1")
    tex_stems = set()
    for ln in lm.splitlines():
        toks = ln.split()
        if len(toks) < 2:
            continue
        lvl = read_pak("levels/" + toks[0])
        if not lvl:
            continue
        nt = lvl[24]
        for i in range(nt):
            raw_name = lvl[25 + i * 32 : 25 + (i + 1) * 32].split(b"\x00", 1)[0].decode("latin1")
            stem = raw_name
            for ext in (".png", ".jpg", ".tga"):
                if stem.endswith(ext):
                    stem = stem[: -len(ext)]
            if stem and not stem.lower().startswith("col"):
                tex_stems.add(stem)

    exported = 0
    for stem in sorted(tex_stems):
        tc_path = f"textures/{stem}.tc"
        data = read_pak(tc_path)
        if not data:
            continue
        dec = decode_tc_frame0(data)
        if not dec:
            continue
        w, h, rgba = dec
        out_png = os.path.join(OUT_ROOT, "textures", f"{stem}.png")
        write_png(out_png, w, h, rgba)
        exported += 1

    print(f"Exported {exported} unique terrain textures to {OUT_ROOT}/textures/")
    print("To upscale 4x with Real-ESRGAN and activate automatically in-game:")
    print(f"  realesrgan-ncnn-vulkan -i {OUT_ROOT}/textures -o assets_hd/overrides/textures -n realesrgan-x4plus")


if __name__ == "__main__":
    main()
