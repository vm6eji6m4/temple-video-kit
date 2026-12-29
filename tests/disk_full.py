"""寫到一半硬碟滿：素材和工作夾都放在同一顆小碟上，故意塞滿再出片。
  py -3.11 -X utf8 disk_full.py --vkit <vkit.exe> --ffmpeg <bin 夾> --drive V:\\ --label <那顆碟的標籤>
只接受 1 GB 以下、標籤相符的碟，免得塞滿真的硬碟。跑完刪掉自己在小碟上建的那個夾。回 0＝全過。"""
import argparse, ctypes, hashlib, json, os, shutil, subprocess as sp, sys, time
from pathlib import Path
ap = argparse.ArgumentParser(); ap.add_argument("--vkit", required=True); ap.add_argument("--ffmpeg", required=True); ap.add_argument("--drive", required=True); ap.add_argument("--label", required=True); a = ap.parse_args()
D = Path(a.drive); 名 = ctypes.create_unicode_buffer(64); ctypes.windll.kernel32.GetVolumeInformationW(str(D), 名, 64, None, None, None, None, 0)
if 名.value != a.label or shutil.disk_usage(D).total > 1 << 30: sys.exit(f"{D} 標籤是「{名.value}」、大小 {shutil.disk_usage(D).total >> 20} MB，不是測試用的小碟，停")
R = D / f"t_{time.strftime('%H%M%S')}"; S = R / "素材"; W = R / "工作"; S.mkdir(parents=True); 果 = []
def 記(n, ok, s=""): 果.append(bool(ok)); print("過  " if ok else "沒過", n, "｜", str(s)[:260], flush=True)
def 雜(): return {p.name: (p.stat().st_size, p.stat().st_mtime_ns, hashlib.sha256(p.read_bytes()).hexdigest()) for p in S.iterdir()}
def vk(*x):
    r = sp.run([a.vkit, *map(str, x), "--json"], capture_output=True, stdin=sp.DEVNULL, env={**os.environ, "VKIT_FFMPEG_DIR": a.ffmpeg, "VKIT_TEST_FREE_BYTES": str(1 << 40)}); o = r.stdout.decode("utf-8", "replace")
    try: return r.returncode, json.loads(o)
    except Exception: return r.returncode, {"ok": None, "message": o + r.stderr.decode("utf-8", "replace")}
def 塞(留):
    """塞到只剩約「留」位元組。"""
    p = R / "填充.bin"; n = shutil.disk_usage(D).free - 留
    with p.open("xb") as f:
        while n > 0: b = min(n, 4 << 20); f.write(b"\0" * b); n -= b
    return p
r = sp.run([str(Path(a.ffmpeg) / "ffmpeg.exe"), "-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=20,noise=alls=60:allf=t", "-f", "lavfi", "-i", "sine=440:d=20", "-c:v", "libx264", "-preset", "ultrafast", "-crf", "30", "-pix_fmt", "yuv420p", "-c:a", "aac", str(S / "雜訊.mp4")], capture_output=True)
if r.returncode: sys.exit(r.stderr.decode("utf-8", "replace"))
原 = 雜(); rc, j = vk("new", "--source", S, "--title", "滿", "--work", W, "--backup", "yes"); 記("開工", rc == 0, j["message"])
q = R / "表.json"; q.write_text(json.dumps({"version": 1, "framework": "single_program", "title": "滿", "clips": [{"src": "V001", "in": 0, "out": 20, "section": "節目", "why": "x"}]}), encoding="utf-8"); rc, j = vk("plan", "--work", W, "--file", q); 記("匯入剪輯表", rc == 0, j["message"])
for 指, 夾 in (("proxy", "1_看片版"), ("rough", "5_預覽"), ("export", "6_小段")):
    p = 塞(3 << 20); 前 = (W / "project.json").read_bytes(); rc, j = vk(指, "--work", W); 滿時 = shutil.disk_usage(D).free
    成 = [x.name for x in (W / 夾).rglob("*") if x.suffix == ".mp4"] if (W / 夾).exists() else []
    記(f"{指} 寫到一半滿了：停、沒有說做好", rc not in (0, None) and j["ok"] is False, f"rc={rc} 剩 {滿時 >> 10} KB；{j['message']}"); 記(f"{指} 有講是空間不夠", any(k in json.dumps(j, ensure_ascii=False) for k in ("空間", "磁碟滿", "硬碟滿")), j.get("errors")); 記(f"{指} 沒留下看起來像成品的半套檔", not 成, 成)
    記(f"{指} 之後原檔沒變", 雜() == 原)
    try: json.loads((W / "project.json").read_text(encoding="utf-8")); 好 = True
    except Exception: 好 = False
    記(f"{指} 之後 project.json 還讀得懂", 好 and 前); p.unlink()
    rc, j = vk(指, "--work", W); 記(f"空出位置後 {指} 可以重做成功", rc == 0, f"rc={rc} {j['message']}")
記("最後原檔沒變", 雜() == 原); print(f"{sum(果)}/{len(果)} 過"); shutil.rmtree(R); sys.exit(0 if all(果) else 1)
