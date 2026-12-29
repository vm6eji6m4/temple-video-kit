"""第二條路的驗收：照片、溶接、片頭片尾、配樂、兩種框架。只看 vkit 的結束碼和輸出，不讀它的程式。素材全部自己產生。
  py -3.11 -X utf8 acceptance2.py --vkit <vkit.exe> --ffmpeg <bin 夾> --root <不存在的測試夾> [--part 1|2|all]
part 1＝照片、溶接；part 2＝片頭片尾、段名、配樂、框架。回 0＝全過。要 Pillow、numpy。本程式不刪任何東西。"""
import argparse, hashlib, json, subprocess as sp, sys, os
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw
ap = argparse.ArgumentParser(); [ap.add_argument(x, required=True) for x in ("--vkit", "--ffmpeg", "--root")]; ap.add_argument("--part", default="all"); a = ap.parse_args()
V, B, R = Path(a.vkit).resolve(), Path(a.ffmpeg).resolve(), Path(a.root).resolve(); R.mkdir(parents=True); 結果 = []
def 記(n, ok, s=""): 結果.append((n, bool(ok))); print("過  " if ok else "沒過", n, "｜", str(s)[:420], flush=True)
def ff(*x, exe="ffmpeg.exe"):
    r = sp.run([str(B / exe), "-hide_banner", "-v", "error", *map(str, x)], capture_output=True, stdin=sp.DEVNULL)
    if r.returncode: raise SystemExit("造素材或量測失敗：" + r.stderr.decode("utf-8", "replace")[-500:])
    return r.stdout
def vk(*x):
    r = sp.run([str(V), *map(str, x), "--json"], capture_output=True, stdin=sp.DEVNULL, env={**os.environ, "VKIT_FFMPEG_DIR": str(B)}, timeout=1200); t = (r.stdout + r.stderr).decode("utf-8", "replace")
    try: return r.returncode, json.loads(r.stdout.decode("utf-8", "replace")), t
    except Exception: return r.returncode, {"message": t, "warnings": [], "errors": []}, t
def 雜(d): return {str(p.relative_to(d)): (p.stat().st_size, p.stat().st_mtime_ns, hashlib.sha256(p.read_bytes()).hexdigest()) for p in sorted(d.rglob("*")) if p.is_file()}
def 長(p): d = json.loads(ff("-count_frames", "-show_streams", "-of", "json", p, exe="ffprobe.exe"))["streams"]; v = next(s for s in d if s["codec_type"] == "video"); u = next((s for s in d if s["codec_type"] == "audio"), None); return int(v["nb_read_frames"]), v["width"], v["height"], v["codec_name"], v["pix_fmt"], float(u["duration"]) if u else None
def 格(p, t, w=320, h=180): return np.frombuffer(ff("-ss", t, "-i", p, "-frames:v", 1, "-vf", f"scale={w}:{h}", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"), np.uint8).reshape(h, w, 3).astype(float)
def 色(p, t): return 格(p, t)[80:100, 150:170].mean((0, 1))
def 近(c, d, k=28): return max(abs(np.array(c) - np.array(d))) < k
def 聲(p, s, d, f=None):
    """某一段的音量 dB；給 f 就只看那個頻率附近。"""
    x = np.frombuffer(ff("-ss", s, "-t", d, "-i", p, "-ac", 1, "-ar", 48000, "-f", "s16le", "pipe:1"), np.int16) / 32768
    if f is None: return 20 * np.log10(np.sqrt((x ** 2).mean()) + 1e-9)
    X = np.abs(np.fft.rfft(x * np.hanning(len(x)))) / len(x) * 4; k = np.fft.rfftfreq(len(x), 1 / 48000); return 20 * np.log10(X[(k > f - 15) & (k < f + 15)].max() + 1e-9)

# ---- 素材 ----
S = R / "素材"; S.mkdir(); 紅, 綠, 藍, 黃 = (200, 40, 40), (40, 160, 60), (40, 70, 190), (210, 190, 50)
def 照(名, 色_, 時=None, 向=None, 大=(1600, 1200), 畫=None, 雜訊=0):
    im = Image.new("RGB", 大, 色_); d = ImageDraw.Draw(im); [d.rectangle([x, 0, x + 6, 大[1]], fill=tuple(int(c * .8) for c in 色_)) for x in range(0, 大[0], 90) if not 大[0] * .4 < x < 大[0] * .6]
    if 畫: 畫(d)
    e = Image.Exif()
    if 時: e.get_ifd(0x8769)[0x9003] = 時
    if 向: e[0x112] = 向
    im.save(S / 名, quality=92, exif=e)
照("a紅.jpg", 紅, "2030:01:02 09:10:00"); 照("b綠.jpg", 綠, "2030:01:02 09:20:00"); 照("c藍.jpg", 藍, "2030:01:02 09:05:00")
照("d紅_連拍.jpg", (203, 42, 42), "2030:01:02 09:10:08")
照("e直_轉.jpg", 黃, "2030:01:02 10:00:00", 向=6, 畫=lambda d: d.rectangle([0, 0, 300, 1200], fill=(0, 0, 0)))   # 存成橫的、標記要轉：轉正後黑條在上面
照("f沒時間.jpg", (90, 90, 90)); Image.new("RGB", (800, 600), (150, 60, 160)).save(S / "g紫.png"); (S / "h壞.jpg").write_bytes((S / "a紅.jpg").read_bytes()[:300])
X = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac"]
ff("-n", "-f", "lavfi", "-i", "color=c=white:s=1280x720:r=30:d=8", "-f", "lavfi", "-i", "sine=1000:d=8", "-vf", "drawbox=x=0:y=0:w=200:h=720:c=gray:t=fill", *X, S / "白.mp4")
ff("-n", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*300*t)':s=48000:d=60", S / "樂長.wav"); ff("-n", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*300*t)':s=48000:d=9", S / "樂短.mp3")
原 = 雜(S); W = R / "工作"; rc, j, t = vk("new", "--source", S, "--title", "回顧", "--work", W, "--backup", "yes"); 檔 = {f["path"]: f for f in json.loads((W / "project.json").read_text(encoding="utf-8"))["files"]}
號 = {k: f["id"] for k, f in 檔.items()}; 記("壞照片列成壞檔，其他照做", rc == 4 and 檔["h壞.jpg"]["bad"] and not any(檔[k]["bad"] for k in 檔 if k != "h壞.jpg"), t[-200:]); P = lambda k: 號[k]
版 = 0
def 匯(**k):
    f = R / f"表{len(list(R.glob('表*.json')))}.json"; f.write_text(json.dumps({"version": 1, "title": "回顧", "framework": "class_review", **k}, ensure_ascii=False), encoding="utf-8"); return vk("plan", "--work", W, "--file", f)
def 片(k, s=3, **e): return {"src": P(k), "seconds": s, "section": "上課", "why": "x", **e}
def 影(a_, b, **e): return {"src": P("白.mp4"), "in": a_, "out": b, "section": "討論", "why": "x", **e}
def 出(*x): rc, j, t = vk("rough", "--work", W, *x); return rc, j, next((Path(o) for o in j.get("outputs", []) if str(o).endswith(".mp4")), None), t
def 退(n, 要字=None, **k): rc, j, t = 匯(**k); 記("退回：" + n, rc == 2 and (not 要字 or 要字 in t), t[:260])

if a.part in ("1", "all"):
    rc, j, t = vk("sheet", "--work", W); 記("照片總表", rc in (0, 4) and (W / "2_縮圖/照片總表_01.jpg").is_file(), t[-200:])
    rc, j, t = vk("sheet", "--work", W, "--ids", P("e直_轉.jpg")); g = W / f"2_縮圖/細看_照片_{P('e直_轉.jpg')}.jpg"; im = np.asarray(Image.open(g).convert("RGB")).astype(float) if g.is_file() else np.zeros((1, 2, 3)); 記("細看照片：有轉正（直的、黑條在上面）", rc == 0 and im.shape[0] == 1600 and im.shape[0] > im.shape[1] and im[60:200, :].mean() < 25 and im[900:].mean() > 90, im.shape)
    rc, j, t = vk("analyze", "--work", W); A = json.loads((W / "3_分析/analysis.json").read_text(encoding="utf-8-sig")); Q = {x["id"]: x for x in A.get("photos", [])}; 總 = "\n".join(map(str, A["overview"]))
    記("分析有照片：時間照原樣、沒時間就空白、直的", rc in (0, 4) and Q[P("a紅.jpg")]["shot_time_local"] == "2030-01-02 09:10:00" and not Q[P("f沒時間.jpg")]["shot_time_local"] and Q[P("e直_轉.jpg")]["height"] > Q[P("e直_轉.jpg")]["width"], Q.get(P("a紅.jpg")))
    記("連拍兩張抓得到，不一樣的不亂抓", Q[P("a紅.jpg")]["similar_to"] == [P("d紅_連拍.jpg")] and not Q[P("b綠.jpg")]["similar_to"], {k: v["similar_to"] for k, v in Q.items()}); 記("總覽寫到照片和錄音", "照片" in 總 and "用不到" not in 總 and "配樂" in 總, 總)
    退("照片寫 in/out", "seconds", clips=[{"src": P("a紅.jpg"), "in": 0, "out": 3, "section": "上課", "why": "x"}]); 退("影片寫 seconds", None, clips=[影(0, 4, seconds=3)]); 退("照片太短", None, clips=[片("a紅.jpg", .5)]); 退("照片要聲音", None, clips=[片("a紅.jpg", sound=True)]); 退("第一段寫接法", None, clips=[片("a紅.jpg", join="cut"), 片("b綠.jpg")]); 退("比溶接還短", None, clips=[片("a紅.jpg", 3, ), 片("b綠.jpg", 1, join_seconds=.8), 片("c藍.jpg", 3, join_seconds=.8)]); 退("用壞照片", None, clips=[片("h壞.jpg")]); 退("不認得的動法", None, clips=[片("a紅.jpg", motion="spin")])
    rc, j, t = 匯(clips=[片("a紅.jpg"), 片("b綠.jpg", motion="none"), 片("c藍.jpg", join="cut"), 影(1, 5)]); 記("匯入照片剪輯表", rc == 0, t[-300:])
    rc, j, p, t = 出(); n, w, h, c, pf, u = 長(p) if p else (0,) * 6; 要 = round((3 + 3 + 3 + 4 - .8 - 1.2) * 30); 記("預覽：總長＝加起來減掉重疊", rc == 0 and abs(n - 要) <= 1 and (w, h, c, pf) == (1920, 1080, "h264", "yuv420p") and abs(u - n / 30) < .1, (rc, n, 要, u, t[-200:]))
    if p:
        記("順序對：紅、綠、藍、白", 近(色(p, 1), 紅) and 近(色(p, 3.6), 綠) and 近(色(p, 6.6), 藍) and 近(色(p, 9.3), (255,) * 3), [色(p, x).round() for x in (1, 3.6, 6.6, 9.3)])
        m = 色(p, 2.6); 記("溶接中間是兩張混在一起", m[0] < 紅[0] - 25 and m[1] > 紅[1] + 25, m.round()); 記("cut 前後沒有混色", 近(色(p, 5.1), 綠) and 近(色(p, 5.3), 藍), [色(p, 5.1).round(), 色(p, 5.3).round()])
        記("推近真的有動、none 真的不動", abs(格(p, .6) - 格(p, 2.0)).mean() > 1 and abs(格(p, 3.3) - 格(p, 4.8)).mean() < 1, (abs(格(p, .6) - 格(p, 2.0)).mean(), abs(格(p, 3.3) - 格(p, 4.8)).mean())); 記("照片沒聲音、影片有聲音", 聲(p, 3.3, 1.5) < -60 and 聲(p, 9.5, .8) > -30, (聲(p, 3.3, 1.5), 聲(p, 9.5, .8)))
    匯(clips=[片("e直_轉.jpg", 4, motion="none")]); rc, j, p, t = 出(); g = 格(p, 2) if p else np.zeros((180, 320, 3)); 記("直的照片放橫片：轉正、左右補滿", rc == 0 and g[5:20, 140:180].mean() < 40 and g[120:170, 140:180].mean() > 100 and g[120:170, 5:40].mean() > 30, t[-200:])
    rc, j, t = 匯(clips=[片("a紅.jpg", shot="遠")] * 2 + [片("d紅_連拍.jpg")] + [片(k, shot="遠") for k in ("b綠.jpg", "c藍.jpg", "g紫.png") * 3]); 記("重複、連拍、像輪播：提醒但收下", rc == 0 and sum(any(k in x for k in ("兩次", "一樣", "輪播")) for x in j["warnings"]) >= 3, j["warnings"])
    匯(clips=[片("a紅.jpg"), 片("e直_轉.jpg", 2.5), 影(2, 5)]); rc, j, t = vk("export", "--work", W); D = sorted((W / "6_小段").iterdir())[-1]; m = sorted(D.glob("*.mp4")); L = [長(x) for x in m]; 記("小段：照片長度就是 seconds，格式一樣", rc == 0 and len(m) == 3 and L[0][0] == 90 and L[1][0] == 75 and all(x[1:5] == (1920, 1080, "h264", "yuv420p") for x in L), (rc, L, t[-200:]))

if a.part in ("2", "all"):
    頭 = dict(opening={"seconds": 5, "background": P("b綠.jpg"), "lines": ["社區學苑", "春季研習回顧", "2030 年 1 月 2 日"]}, ending={"seconds": 4, "lines": ["感恩大家　明年再見"]})
    退("字型裡沒有的字，並說是哪個", "𠮷", opening={"seconds": 4, "lines": ["𠮷祥"]}, clips=[片("a紅.jpg")], font="C:/Windows/Fonts/arial.ttf"); 退("字太長", None, opening={"seconds": 4, "lines": ["一二三四五六七八九十" * 6]}, clips=[片("a紅.jpg")]); 退("四行字", None, opening={"seconds": 4, "lines": ["一"] * 4}, clips=[片("a紅.jpg")]); 退("配樂寫成影片", None, music={"src": P("白.mp4")}, clips=[片("a紅.jpg")]); 退("不認得的欄位照樣退", None, opening={"seconds": 4, "lines": ["一"], "color": "red"}, clips=[片("a紅.jpg")])
    rc, j, t = 匯(**頭, show_sections=True, music={"src": P("樂長.wav"), "duck_db": 15, "fade_out": 3}, clips=[片("a紅.jpg", 4), 片("c藍.jpg", 4), 影(1, 7)]); 記("片頭片尾配樂匯入", rc == 0, t[-300:])
    rc, j, p, t = 出(); 要 = round((5 + 4 + 4 + 6 + 4 - 1.2 - .8 - 1.2 - 1.2) * 30); n = 長(p)[0] if p else 0; 記("總長含片頭片尾", rc == 0 and abs(n - 要) <= 1, (rc, n, 要, t[-300:]))
    if p:
        白字 = lambda t_: (格(p, t_, 960, 540).min(2) > 225).mean(); 記("片頭有白字、底是壓暗的綠", .005 < 白字(2.5) < .3 and 近(格(p, 2.5)[5:15, 150:170].mean((0, 1)), [c * .55 for c in 綠], 30), (白字(2.5), 格(p, 2.5)[5:15, 150:170].mean((0, 1)).round())); 記("片尾有字", .003 < 白字(n / 30 - 2) < .3, 白字(n / 30 - 2))
        左上 = lambda t_: (格(p, t_, 960, 540)[:140, :400].min(2) > 215).mean(); 記("段名出現在左上，幾秒後不見", 左上(6) > .003 and 左上(8.6) < .001, (左上(6), 左上(8.6)))
        甲, 乙 = 聲(p, 6, 2, 300), 聲(p, 13.5, 2, 300); 記("有現場聲時配樂壓低約 15 dB，現場聲聽得到", 12 < 甲 - 乙 < 18 and 聲(p, 13.5, 2, 1000) > 乙 + 5, (甲, 乙, 聲(p, 13.5, 2, 1000))); 記("片尾配樂淡出", 聲(p, n / 30 - .4, .35, 300) < 甲 - 12, 聲(p, n / 30 - .4, .35, 300))
    匯(opening={"seconds": 4, "lines": ["100%：it's C:\\a", "a,b;[c]=d"]}, clips=[片("a紅.jpg")]); rc, j, p, t = 出(); 記("特殊符號照樣做得出來", rc == 0, t[-200:])
    匯(size=[1080, 1920], **頭, clips=[片("a紅.jpg")]); rc, j, p, t = 出(); 記("直的影片也排得下", rc == 0 and p and 長(p)[1:3] == (1080, 1920), t[-200:])
    匯(music={"src": P("樂短.mp3")}, clips=[片("a紅.jpg", 8), 片("b綠.jpg", 8)]); rc, j, p, t = 出(); 記("配樂不夠長：不重複，有提醒", rc == 0 and any("配樂" in x for x in j["warnings"]) and 聲(p, 12, 2, 300) < -60, j["warnings"]); 匯(music={"src": [P("樂短.mp3"), P("樂長.wav")]}, clips=[片("a紅.jpg", 8), 片("b綠.jpg", 8)]); rc, j, p, t = 出(); 記("兩首接起來", rc == 0 and 聲(p, 11, 1.5, 300) > -35, t[-150:])
    匯(**頭, show_sections=True, clips=[片("a紅.jpg"), 影(1, 5)]); rc, j, t = vk("export", "--work", W); D = sorted((W / "6_小段").iterdir())[-1]; k = sorted(D.rglob("段名_*.png")); im = Image.open(k[0]) if k else Image.new("RGB", (1, 1)); 記("小段有片頭片尾，段名是透明 PNG", rc == 0 and (D / "000_片頭.mp4").is_file() and (D / "999_片尾.mp4").is_file() and len(k) == 2 and im.mode == "RGBA" and im.size == (1920, 1080) and im.getpixel((960, 900))[3] == 0 and im.getextrema()[3][1] > 200, (rc, [x.name for x in D.rglob("*")], im.mode))
    for f in ("class_review", "event_highlight"): rc, j, t = vk("plan", "--work", W, "--template", "--framework", f); 記(f"{f} 的範本", rc == 0 and f in t and "opening" in t, t[:200])
    rc, j, t = 匯(clips=[片("a紅.jpg")]); 記("少了框架必要的段、太短：提醒但收下", rc == 0 and len(j["warnings"]) >= 2, j["warnings"]); 退("不認得的框架", None, framework="movie", clips=[片("a紅.jpg")])
S3 = R / "只有照片"; S3.mkdir(); [(S3 / f"{i}.jpg").write_bytes((S / n).read_bytes()) for i, n in enumerate(("a紅.jpg", "b綠.jpg"))]; rc, j, t = vk("new", "--source", S3, "--title", "只有照片", "--work", R / "工作3", "--backup", "yes"); 記("只有照片的資料夾也能開", rc == 0, t[-200:])
# ---- 預覽縮圖：每一段至少一格，超過 60 格分張 ----
S4 = R / "色塊"; S4.mkdir(); 色表 = [(220, 30, 30), (30, 170, 30), (30, 60, 220), (220, 210, 30), (30, 200, 210), (200, 40, 200), (240, 130, 20), (120, 60, 20), (245, 245, 245), (20, 20, 100), (130, 130, 130), (120, 220, 130), (240, 150, 180)]
for i, c in enumerate(色表): Image.new("RGB", (640, 360), c).save(S4 / f"{i:02d}.png")
W4 = R / "工作4"; vk("new", "--source", S4, "--title", "色塊", "--work", W4, "--backup", "yes"); I4 = {f["path"]: f["id"] for f in json.loads((W4 / "project.json").read_text(encoding="utf-8"))["files"]}
def 塊(i, s, **e): return {"src": I4[f"{i:02d}.png"], "seconds": s, "section": "上課", "why": "x", "motion": "none", **e}
def 排(名, 段):
    f = R / f"色表_{名}.json"; f.write_text(json.dumps({"version": 1, "title": "色塊", "framework": "class_review", "fade_in": 0, "fade_out": 0, "clips": 段}, ensure_ascii=False), encoding="utf-8"); vk("plan", "--work", W4, "--file", f); rc, j, t = vk("rough", "--work", W4)
    return rc, [Path(o) for o in j.get("outputs", []) if str(o).endswith(".jpg")], t
def 格子(p): im = np.asarray(Image.open(p).convert("RGB")).astype(float); return [im[y + 80:y + 150, x + 120:x + 200].mean((0, 1)) for y in range(0, im.shape[0], 180) for x in range(0, 1920, 320)]
rc, 圖, t = 排("長短", [塊(0, 15), 塊(1, 15)] + [塊(i, 15 if i == 8 else 1.0, join="cut") for i in range(2, 13)])
有 = [any(近(c, d, 30) for p in 圖 for c in 格子(p)) for d in 色表]; 記("縮圖：13 段長短不一，每一段的顏色都看得到", rc == 0 and len(圖) == 1 and all(有) and Image.open(圖[0]).size == (1920, 720), (rc, len(圖), "缺第", [i for i, x in enumerate(有) if not x], t[-200:]))
rc, 圖, t = 排("七十", [塊(i % 13, 1.0, **({"join": "cut"} if i else {})) for i in range(70)])
大 = [Image.open(p).size for p in 圖]; 序 = [c for p in 圖 for c in 格子(p)][:70]; 記帳 = (W4 / "made.json").read_text(encoding="utf-8"); 檢 = "".join(x.read_text(encoding="utf-8") for x in (W4 / "8_檢查").glob("rough_*.json"))
記("縮圖：70 段分兩張、照順序、兩張都有記", rc == 0 and [p.name for p in 圖] == ["預覽_v02_縮圖.jpg", "預覽_v02_縮圖_2.jpg"] and 大 == [(1920, 1800), (1920, 360)] and len(序) == 70 and all(近(c, 色表[i % 13], 30) for i, c in enumerate(序)) and all(p.name in 記帳 and p.name in 檢 for p in 圖), (rc, [p.name for p in 圖], 大, t[-200:]))
記("前面全部做完，原檔沒變", 雜(S) == 原); rc, j, t = vk("verify", "--work", W, "--full"); 記("點名通過", rc == 0, t[-150:])
print(f"\n{sum(x for _, x in 結果)}/{len(結果)} 過"); [print("  沒過：", n) for n, x in 結果 if not x]; sys.exit(0 if all(x for _, x in 結果) else 1)
