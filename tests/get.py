"""get-ffmpeg：沒按 Y 不連網；按 Y 做到底；每一種壞掉都說對話、不留半套。會真的下載 ffmpeg（約 120 MB，最多幾次）。
  py -3.11 -X utf8 get.py --vkit <vkit.exe> --root <不存在的測試夾> [--badhash <sha256 故意改錯的 vkit.exe>]
連線全部導到自己開的代理伺服器，用它記有沒有連網、把連線切斷或擋住。回 0＝全過。"""
import argparse, ctypes as C, hashlib, json, os, shutil, socket, subprocess as sp, sys, threading, time
from ctypes import wintypes as W
from pathlib import Path

if len(sys.argv) > 2 and sys.argv[1] == "--console":   # 在自己的（隱藏）主控台裡：先把字打進去，再叫程式
    k = C.WinDLL("kernel32", use_last_error=True); 任 = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8")); k.CreateFileW.restype = W.HANDLE
    h = W.HANDLE(k.CreateFileW("CONIN$", 0xC0000000, 3, None, 3, 0, None))
    class 鍵(C.Structure): _fields_ = [("t", W.WORD), ("pad", W.WORD), ("down", W.BOOL), ("rep", W.WORD), ("vk", W.WORD), ("sc", W.WORD), ("ch", W.WCHAR), ("st", W.DWORD)]
    for c in 任["type"]:
        for d in (1, 0): e = 鍵(1, 0, d, 1, 13 if c == "\r" else 0, 0, c, 0); n = W.DWORD(); k.WriteConsoleInputW(h, C.byref(e), 1, C.byref(n))
    with open("CONIN$", "r") as i, open(任["out"], "wb") as o: r = sp.run(任["cmd"], stdin=i, stdout=o, stderr=o, cwd=任["cwd"], env=任["env"])
    Path(任["out"] + ".rc").write_text(str(r.returncode)); sys.exit()

ap = argparse.ArgumentParser(); ap.add_argument("--vkit", required=True); ap.add_argument("--root", required=True); ap.add_argument("--badhash"); a = ap.parse_args()
R = Path(a.root).resolve(); R.mkdir(parents=True); 果 = []; 序 = [0]; G = Path(__file__).resolve().parent.parent
def 記(n, ok, s=""): 果.append(bool(ok)); print("過  " if ok else "沒過", n, "｜", str(s).replace("\r", "\n")[-330:], flush=True)

class 代理:
    """HTTPS CONNECT 代理。切＝往回傳幾個位元組就斷；擋＝一律 403。"""
    def __init__(s, 切=None, 擋=False):
        s.連 = []; s.切, s.擋 = 切, 擋; s.s = socket.create_server(("127.0.0.1", 0)); s.url = f"http://127.0.0.1:{s.s.getsockname()[1]}"; threading.Thread(target=s.聽, daemon=True).start()
    def 聽(s):
        while True:
            try: c, _ = s.s.accept()
            except OSError: return
            threading.Thread(target=s.接, args=(c,), daemon=True).start()
    def 接(s, c):
        try:
            q = b""
            while b"\r\n\r\n" not in q: q += c.recv(4096)
            目 = q.split()[1].decode(); s.連.append(目)
            if s.擋: c.sendall(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n"); c.close(); return
            主, 埠 = 目.rsplit(":", 1); u = socket.create_connection((主, int(埠)), 20); c.sendall(b"HTTP/1.1 200 OK\r\n\r\n")
            def 上():
                try:
                    while d := c.recv(65536): u.sendall(d)
                except OSError: pass
            threading.Thread(target=上, daemon=True).start(); 量 = 0
            while d := u.recv(262144):
                c.sendall(d); 量 += len(d)
                if s.切 and 量 > s.切: break
            c.close(); u.close()
        except OSError: pass

def 備(名, exe=None):
    D = R / 名; D.mkdir(parents=True); shutil.copy(exe or a.vkit, D / "vkit.exe"); shutil.copy(G / "開始.cmd", D / "開始.cmd"); return D
def 跑(D, 打, 代, cmd=None, 限=150, **env):
    序[0] += 1; o = R / f"輸出{序[0]}.txt"; t = R / f"任{序[0]}.json"; e = {k: v for k, v in os.environ.items() if k.upper() not in ("VKIT_FFMPEG_DIR", "NO_PROXY", "ALL_PROXY")}; e.update(HTTPS_PROXY=代.url, https_proxy=代.url, **env)
    t.write_text(json.dumps({"type": 打, "out": str(o), "cmd": cmd or [str(D / "vkit.exe"), "get-ffmpeg"], "cwd": os.environ["SystemRoot"], "env": e}), encoding="utf-8")
    si = sp.STARTUPINFO(); si.dwFlags = 1; si.wShowWindow = 0; sp.run([sys.executable, "-X", "utf8", __file__, "--console", str(t)], creationflags=sp.CREATE_NEW_CONSOLE, startupinfo=si, timeout=限)
    b = o.read_bytes(); return int(Path(str(o) + ".rc").read_text()), "\n".join(x.decode("utf-8") if 能(x) else x.decode("oem", "replace") for x in b.splitlines())
def 能(x):
    try: x.decode("utf-8"); return True
    except UnicodeDecodeError: return False
def 乾淨(D): f = D / "ffmpeg"; return not f.exists() or not any(f.iterdir())
def 雜(p): return hashlib.sha256(p.read_bytes()).hexdigest()

P = 代理()
for 名, 打 in (("按 Enter", "\r"), ("打 N", "N\r"), ("打 yes", "yes\r"), ("貼到別的字", "vkit check\r")):
    D = 備("不要_" + 名); rc, t = 跑(D, 打, P); 記(f"{名}：沒下載、沒上網、講得清楚", rc == 0 and "120 MB" in t and "github.com/GyanD" in t and "沒有上網" in t and not P.連 and not (D / "ffmpeg").exists(), (rc, P.連, t))
r = sp.run([str(D / "vkit.exe"), "get-ffmpeg"], input=b"Y\r\n", capture_output=True, env={**os.environ, "HTTPS_PROXY": P.url}); 記("AI 用管線送 Y：拒絕，沒上網", r.returncode == 2 and "本人" in r.stderr.decode("utf-8") and not P.連 and not (D / "ffmpeg").exists(), r.stderr.decode("utf-8"))
P = 代理(擋=True); D = 備("被擋"); rc, t = 跑(D, "Y\r", P); 記("網路被擋：說沒成功、給手動做法、不留東西（也證明按 Y 才會連、代理抓得到）", rc == 3 and P.連 and "下載沒有成功" in t and "第 3 步" in t and 乾淨(D), (rc, P.連, t))
P = 代理(切=9_000_000); D = 備("斷線"); rc, t = 跑(D, "y\r", P); 記("下載到一半斷線：說沒成功、不留半套", rc == 3 and P.連 and "下載沒有成功" in t and 乾淨(D), (rc, P.連, t))
P = 代理(); D = 備("沒空間"); rc, t = 跑(D, "Y\r", P, VKIT_TEST_FREE_BYTES="1000"); 記("硬碟太小：下載前就停、沒上網", rc == 3 and "空間不夠" in t and not P.連 and 乾淨(D), (rc, P.連, t))
D = 備("中文 有空格 (1) & 好"); rc, t = 跑(D, "Y\rexit\rexit\r", P, cmd=f'cmd.exe /d /s /c ""{D / "開始.cmd"}""'); f = D / "ffmpeg"
記("從「開始.cmd」按 Y：下載、放好、接著說可以做", "放好了" in t and "結論：" in t and "貼在這個視窗" in t and sorted(x.name for x in f.iterdir()) == ["LICENSE", "README.txt", "bin"] and sorted(x.name for x in (f / "bin").iterdir()) == ["ffmpeg.exe", "ffprobe.exe"], (sorted(str(x.relative_to(D)) for x in D.rglob("*")), t))
記("只連過 GitHub", P.連 and all(x.split(":")[0] == "github.com" or x.split(":")[0].endswith(".githubusercontent.com") for x in P.連), P.連)
P2 = 代理(); 前 = {x: (雜(x), x.stat().st_mtime_ns) for x in f.rglob("*") if x.is_file()}; rc, t = 跑(D, "Y\r", P2); rc2, t2 = 跑(D, "exit\rexit\r", P2, cmd=f'cmd.exe /d /s /c ""{D / "開始.cmd"}""'); 記("已經有了：不問、不連網、不動它", rc == 0 and "已經有了" in t and "120 MB" not in t2 and "結論：" in t2 and not P2.連 and 前 == {x: (雜(x), x.stat().st_mtime_ns) for x in f.rglob("*") if x.is_file()}, (rc, t, t2))
D2 = 備("缺一半"); (D2 / "ffmpeg/bin").mkdir(parents=True); shutil.copy(f / "bin/ffmpeg.exe", D2 / "ffmpeg/bin"); rc, t = 跑(D2, "Y\r", P2); 記("bin 缺一個檔：不動它、不連網、說怎麼辦", rc == 3 and "移開" in t and not P2.連 and [x.name for x in (D2 / "ffmpeg/bin").iterdir()] == ["ffmpeg.exe"], (rc, t))
D3 = 備("上次中斷"); (D3 / "ffmpeg/download.tmp").mkdir(parents=True); (D3 / "ffmpeg/download.tmp/ffmpeg.zip").write_bytes(b"x" * 999); P3 = 代理(擋=True); rc, t = 跑(D3, "Y\r", P3); 記("上次中斷的半套會先清掉", rc == 3 and P3.連 and 乾淨(D3), (rc, t))
D4 = 備("夾裡有別的"); (D4 / "ffmpeg/download.tmp").mkdir(parents=True); (D4 / "ffmpeg/download.tmp/我的影片.mp4").write_bytes(b"x"); P3 = 代理(); rc, t = 跑(D4, "Y\r", P3); 記("暫存夾裡有不認得的檔：不刪它", rc == 3 and not P3.連 and (D4 / "ffmpeg/download.tmp/我的影片.mp4").exists(), (rc, t))
if a.badhash: D5 = 備("核對不符", a.badhash); P3 = 代理(); rc, t = 跑(D5, "Ｙ\r", P3); 記("sha256 不對：不用它、刪掉、給手動做法（全形 Ｙ 也認得）", rc == 3 and P3.連 and "不一樣" in t and "第 3 步" in t and 乾淨(D5), (rc, t))
print(f"{sum(果)}/{len(果)} 過" + ("" if a.badhash else "（沒考 sha256 不對）")); sys.exit(0 if all(果) else 1)
