"""第二次審查抓到的兩項。用法：py -3.11 -X utf8 regression2.py <vkit.exe> <ffmpeg bin 夾> <不存在的資料夾>。素材自己合成。"""
import json, os, subprocess as sp, sys
from pathlib import Path

V, FF, R = sys.argv[1], sys.argv[2], Path(sys.argv[3])
R.mkdir(parents=True)
res = []


def rec(name, ok, detail=""):
    res.append(ok)
    print("PASS" if ok else "FAIL", name, "|", str(detail)[:500], flush=True)


def vk(*x):
    r = sp.run([V, *map(str, x), "--json"], capture_output=True, stdin=sp.DEVNULL, env={**os.environ, "VKIT_FFMPEG_DIR": FF})
    return r.returncode, json.loads(r.stdout.decode("utf-8", "replace"))


S = R / "src"
S.mkdir()
sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=6", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", str(S / "big.mp4")], check=True)
with open(S / "big.mp4", "ab") as f:
    for _ in range(70):
        f.write(bytes(1 << 20))
W = R / "w"
rc, j = vk("new", "--source", S, "--title", "a", "--work", W, "--backup", "yes")
assert rc == 0, j

# 中段被改、時間也變了，之後才第一次 --full：再點名不可以說「內容一樣」
with open(S / "big.mp4", "r+b") as f:
    f.seek(35 << 20)
    f.write(b"CHANGED")
os.utime(S / "big.mp4", (1e9, 1e9))
vk("verify", "--work", W, "--full")
rc, j = vk("verify", "--work", W)
rec("late baseline must not claim content same", rc == 0 and not any("內容一樣" in w for w in j["warnings"]) and any("查不出來" in w for w in j["warnings"]), (rc, j["warnings"]))
with open(S / "big.mp4", "r+b") as f:
    f.seek(36 << 20)
    f.write(b"AGAIN")
os.utime(S / "big.mp4", (1.1e9, 1.1e9))
rc, j = vk("verify", "--work", W)
rec("control: change after the baseline is still caught", rc == 5, (rc, j["errors"]))

# 兩個不同的範圍不可以同一個檔名
W2 = R / "w2"
vk("new", "--source", S, "--title", "b", "--work", W2, "--backup", "yes")
for start in ("1.01", "1.04", "2"):
    vk("sheet", "--work", W2, "--ids", "V001", "--from", start, "--to", "5")
names = sorted(p.name for p in (W2 / "2_\u7e2e\u5716").glob("*.jpg"))
rec("different ranges give different files", len(names) == 3, names)
rec("control: round numbers keep one decimal", any("_2.0-5.0_" in n for n in names), names)
# 內容其實是播放清單的假影片：不可以連出去，也不可以去開它指的別的檔
import socket, threading
hits = []
server = socket.create_server(("127.0.0.1", 0))
port = server.getsockname()[1]


def listen():
    while True:
        try:
            c, _ = server.accept()
        except OSError:
            return
        hits.append(1)
        c.close()


threading.Thread(target=listen, daemon=True).start()
S3 = R / "fake"
S3.mkdir()
sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-f", "mpegts", str(R / "other.ts")], check=True)
url = f"http://127.0.0.1:{port}/a.ts"
other = (R / "other.ts").as_posix()
head = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\n"
(S3 / "hls_url.mp4").write_text(head + url + "\n#EXT-X-ENDLIST\n", encoding="utf-8")
(S3 / "hls_file.mp4").write_text(head + other + "\n#EXT-X-ENDLIST\n", encoding="utf-8")
(S3 / "concat_url.mov").write_text(f"ffconcat version 1.0\nfile '{url}'\n", encoding="utf-8")
(S3 / "concat_file.mov").write_text("ffconcat version 1.0\nfile 'real.mp4'\nduration 2\n", encoding="utf-8")
sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=2", "-c:v", "libx264", "-pix_fmt", "yuv420p", str(S3 / "real.mp4")], check=True)
sp.run([FF + r"\ffprobe.exe", "-v", "error", "-allowed_extensions", "ALL", "-extension_picky", "0", str(S3 / "hls_url.mp4")], capture_output=True, timeout=60)
sp.run([FF + r"\ffprobe.exe", "-v", "error", "-safe", "0", "-protocol_whitelist", "file,http,tcp", "-f", "concat", str(S3 / "concat_url.mov")], capture_output=True, timeout=60)
rec("control: bare ffprobe does connect (the trap works)", len(hits) > 0, len(hits))
hits.clear()
W3 = R / "w3"
rc, j = vk("new", "--source", S3, "--title", "c", "--work", W3, "--backup", "yes")
files = {f["path"]: f["bad"] for f in json.loads((W3 / "project.json").read_text(encoding="utf-8"))["files"]}
rec("playlists disguised as video are listed as bad", rc == 4 and files == {"hls_url.mp4": True, "hls_file.mp4": True, "concat_url.mov": True, "concat_file.mov": True, "real.mp4": False}, (rc, files))
for step in ("proxy", "sheet", "analyze"):
    vk(step, "--work", W3)
rec("nothing connected out", not hits, len(hits))
hits.clear()

# 假照片、假歌：內容其實是清單、SVG、指向別的檔；不可以連出去，也不可以去開別的檔
S4 = R / "fake2"
S4.mkdir()
sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", "color=red:s=640x480", "-frames:v", "1", str(S4 / "real.jpg")], check=True)
sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", "sine=440:d=8", str(S4 / "real.mp3")], check=True)
hls_u, hls_f = head + url + "\n#EXT-X-ENDLIST\n", head + other + "\n#EXT-X-ENDLIST\n"
svg = f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="64" height="64"><image xlink:href="{url}" width="64" height="64"/></svg>'
for ext in ("jpg", "png", "webp", "heic"):
    (S4 / f"hls_url.{ext}").write_text(hls_u, encoding="utf-8")
    (S4 / f"concat.{ext}").write_text(f"ffconcat version 1.0\nfile 'real.jpg'\nduration 2\n", encoding="utf-8")
    (S4 / f"svg.{ext}").write_text(svg, encoding="utf-8")
for ext in ("mp3", "m4a", "wav"):
    (S4 / f"hls_url.{ext}").write_text(hls_u, encoding="utf-8")
    (S4 / f"hls_file.{ext}").write_text(hls_f, encoding="utf-8")
    (S4 / f"concat.{ext}").write_text("ffconcat version 1.0\nfile 'real.mp3'\nduration 8\n", encoding="utf-8")
W4 = R / "w4"
rc, j = vk("new", "--source", S4, "--title", "d", "--work", W4, "--backup", "yes")
recs = json.loads((W4 / "project.json").read_text(encoding="utf-8"))["files"]
good = [f["path"] for f in recs if f["kind"] == "photo" and not f["bad"]]
rec("fake photos are all bad, the real one is not", rc == 4 and good == ["real.jpg"], (rc, good))
for step in ("sheet", "analyze"):
    vk(step, "--work", W4)
photo = next(f["id"] for f in recs if f["path"] == "real.jpg")


def cut(music, **extra):
    t = R / "t.json"
    t.write_text(json.dumps({"version": 1, "framework": "class_review", "title": "d", "music": {"src": music}, "clips": [{"src": photo, "seconds": 3, "section": "s", "why": "x"}], **extra}), encoding="utf-8")
    code, a = vk("plan", "--work", W4, "--file", t)
    if code:
        return code, a["errors"]
    code, a = vk("rough", "--work", W4)
    return code, a.get("errors")


songs = {f["path"]: f["id"] for f in recs if f["kind"] == "audio"}
got = {n: cut(i)[0] for n, i in songs.items()}
rec("fake songs are refused, the real one works", len(got) == 10 and got.pop("real.mp3") == 0 and all(got.values()), got)
rec("nothing connected out from photos and songs", not hits, len(hits))
for bad in (r"\\127.0.0.1\c$\Windows\Fonts\arial.ttf", "//127.0.0.1/c$/Windows/Fonts/arial.ttf", r"\\?\UNC\127.0.0.1\c$\Windows\Fonts\arial.ttf"):
    code, why = cut(songs["real.mp3"], font=bad)
    rec("network font path is refused", code == 2 and any("font" in w for w in why), (code, why))
code, why = cut(songs["real.mp3"], font=r"C:\Windows\Fonts\arial.ttf")
rec("control: a local font works", code == 0, (code, why))
server.close()
print(f"{sum(res)}/{len(res)} PASS")
sys.exit(0 if all(res) else 1)
