"""手工組最小 HEIC（grid 2x2 + irot + Exif），素材自己合成。用法：mkheic.py <ffmpeg bin> <輸出資料夾（要是新的或空的）> [寬 高]"""
import struct, subprocess as sp, sys
from pathlib import Path

B, D = Path(sys.argv[1]), Path(sys.argv[2])
D.mkdir(parents=True, exist_ok=True)


def box(t, *p):
    b = b"".join(p)
    return struct.pack(">I4s", len(b) + 8, t) + b


def full(t, v, f, *p):
    return box(t, struct.pack(">I", (v << 24) | f), *p)


def find(data, path):
    at, end = 0, len(data)
    for name in path:
        while at < end:
            size, t = struct.unpack(">I4s", data[at:at + 8])
            head = 8
            if size == 1:
                size = struct.unpack(">Q", data[at + 8:at + 16])[0]
                head = 16
            if t == name:
                break
            at += size
        else:
            raise SystemExit(f"沒有 {name}")
        end = at + size
        at += head
        if name == b"stsd":
            at += 8
        if name in (b"hvc1", b"hev1"):
            at += 78
    return data[at:end]


# 四塊 512x512：左上紅、右上綠、左下藍、右下黃
tiles = []
for i, c in enumerate(["0xC82828", "0x28A03C", "0x2846BE", "0xD2BE32"]):
    f = D / f"tile{i}.mp4"
    sp.run([str(B / "ffmpeg.exe"), "-v", "error", "-n", "-f", "lavfi", "-i", f"color=c={c}:s=512x512:d=1:r=1", "-frames:v", "1",
            "-c:v", "libx265", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-x265-params", "log-level=error", str(f)], check=True)
    raw = f.read_bytes()
    hvcc = find(raw, [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"stsd", b"hvc1", b"hvcC"])
    data = find(raw, [b"mdat"])
    tiles.append((hvcc, data))

W, H = (int(sys.argv[3]), int(sys.argv[4])) if len(sys.argv) > 4 else (1000, 800)   # grid 裁成這個大小
grid = struct.pack(">BBBBHH", 0, 0, 1, 1, W, H)
tiff = b"II*\0" + struct.pack("<I", 8)
tiff += struct.pack("<H", 2)
tiff += struct.pack("<HHII", 0x112, 3, 1, 6)          # Orientation=6（應該被忽略，以 irot 為準）
tiff += struct.pack("<HHII", 0x8769, 4, 1, 8 + 2 + 24 + 4)
tiff += struct.pack("<I", 0)
tiff += struct.pack("<H", 1) + struct.pack("<HHII", 0x9003, 2, 20, len(tiff) + 2 + 12 + 4) + struct.pack("<I", 0)
tiff += b"2030:01:02 11:22:33\0"
exif = struct.pack(">I", 6) + b"Exif\0\0" + tiff


def build(irot, name, truncate=0):
    ids = [1, 2, 3, 4]
    payload = [t[1] for t in tiles] + [grid, exif]

    def meta(offsets):
        infe = [full(b"infe", 2, 0, struct.pack(">HH4s", i, 0, b"hvc1"), b"\0") for i in ids]
        infe.append(full(b"infe", 2, 0, struct.pack(">HH4s", 5, 0, b"grid"), b"\0"))
        infe.append(full(b"infe", 2, 0, struct.pack(">HH4s", 6, 0, b"Exif"), b"\0"))
        iinf = full(b"iinf", 0, 0, struct.pack(">H", 6), *infe)
        loc = b"".join(struct.pack(">HHHII", i + 1, 0, 1, o, len(p)) for i, (o, p) in enumerate(zip(offsets, payload)))
        iloc = full(b"iloc", 0, 0, struct.pack(">BBH", 0x44, 0x00, 6), loc)
        iref = full(b"iref", 0, 0, box(b"dimg", struct.pack(">HHHHHH", 5, 4, *ids)), box(b"cdsc", struct.pack(">HHH", 6, 1, 5)))
        props = [box(b"hvcC", t[0]) for t in tiles]                                  # 1..4
        props.append(full(b"ispe", 0, 0, struct.pack(">II", 512, 512)))              # 5
        props.append(full(b"ispe", 0, 0, struct.pack(">II", W, H)))                  # 6
        props.append(box(b"irot", struct.pack(">B", irot)))                          # 7
        assoc = b"".join(struct.pack(">HBBB", i, 2, 0x80 | i, 5) for i in ids)
        assoc += struct.pack(">HBBB", 5, 2, 6, 0x80 | 7)
        ipma = full(b"ipma", 0, 0, struct.pack(">I", 5), assoc)
        iprp = box(b"iprp", box(b"ipco", *props), ipma)
        return full(b"meta", 0, 0, full(b"hdlr", 0, 0, struct.pack(">I4s12x", 0, b"pict"), b"\0"), full(b"pitm", 0, 0, struct.pack(">H", 5)), iinf, iloc, iref, iprp)

    ftyp = box(b"ftyp", b"heic", struct.pack(">I", 0), b"mif1", b"heic")
    base = len(ftyp) + len(meta([0] * 6)) + 8
    offs, at = [], base
    for p in payload:
        offs.append(at)
        at += len(p)
    out = ftyp + meta(offs) + box(b"mdat", *payload)
    if truncate:
        out = out[:len(out) - truncate]
    (D / name).write_bytes(out)


build(0, "grid.heic")
build(3, "grid_rot.heic")    # irot=3：逆時針 270 度＝順時針 90 度
build(0, "cut.heic", truncate=len(tiles[3][1]) + len(exif) + len(grid) + 10)   # 最後一塊沒了
print("ok")
