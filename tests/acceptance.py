"""第一條路的驗收。跟 vkit 分開寫：只看它的結束碼、輸出檔和 ffprobe，不讀它的程式。
素材全部自己產生。用法：
  py -3.11 -X utf8 acceptance.py --vkit <vkit.exe> --ffmpeg <bin 夾> --root <空的測試夾>
回 0＝全過。測試夾要不存在或是空的；本程式不刪任何東西。"""
import argparse, hashlib, json, os, subprocess as sp, sys, time
from pathlib import Path

ap = argparse.ArgumentParser(); [ap.add_argument(x, required=True) for x in ("--vkit", "--ffmpeg", "--root")]; a = ap.parse_args()
V, B, R = Path(a.vkit).resolve(), Path(a.ffmpeg).resolve(), Path(a.root).resolve()
if R.exists() and any(R.iterdir()): sys.exit("測試夾不是空的，停")
R.mkdir(parents=True, exist_ok=True); 結果 = []
乾淨 = {k: v for k, v in os.environ.items() if k.upper() not in ("PATH", "VKIT_FFMPEG_DIR")}; 乾淨["PATH"] = r"C:\Windows\System32;C:\Windows;C:\Windows\System32\WindowsPowerShell\v1.0"   # 遮掉系統的 ffmpeg

def 記(名, 對, 說=""): 結果.append((名, bool(對))); print("過  " if 對 else "沒過", 名, "｜", str(說)[:300], flush=True)
def ff(*x, exe="ffmpeg.exe"):
    r = sp.run([str(B / exe), "-hide_banner", *map(str, x)], capture_output=True, stdin=sp.DEVNULL)
    if r.returncode: raise SystemExit("造素材失敗：" + r.stderr.decode("utf-8", "replace")[-500:])
    return r.stdout
def 看(p): return json.loads(ff("-v", "error", "-count_frames", "-show_streams", "-show_format", "-of", "json", p, exe="ffprobe.exe"))
def 流(d, t): return next((s for s in d["streams"] if s["codec_type"] == t), None)
def 雜(夾): return {str(p.relative_to(夾)): (p.stat().st_size, p.stat().st_mtime_ns, hashlib.sha256(p.read_bytes()).hexdigest()) for p in sorted(Path(夾).rglob("*")) if p.is_file()}
def vk(*x, env=None, 限=900):
    r = sp.run([str(V), *map(str, x), "--json"], capture_output=True, stdin=sp.DEVNULL, env={**乾淨, "VKIT_FFMPEG_DIR": str(B), **(env or {})}, timeout=限)
    o, e = r.stdout.decode("utf-8", "replace"), r.stderr.decode("utf-8", "replace")
    try: j = json.loads(o)
    except Exception: j = None
    return r.returncode, j, o + e
def 擋(名, 碼, *x, 有=None, env=None):
    rc, j, t = vk(*x, env=env); 記(名, rc == 碼 and j and j.get("ok") is False and (not 有 or 有 in t), f"rc={rc} 要 {碼}；{(j or {}).get('message', t)}")

# ---- 素材 ----
S = R / "素材 夾 & (測試)"; (S / "子夾").mkdir(parents=True); (S / "直式").mkdir()
X = ["-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-ar", "44100"]
聲 = "aevalsrc='if(between(t,3,16),0.2*sin(2*PI*440*t),0)':s=44100:d=20"
ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=20", "-f", "lavfi", "-i", 聲, "-vf", "drawbox=c=black:t=fill:enable='lt(t,2)'", *X, S / "01 節目's 100%!.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "color=c=red:s=360x640:r=25:d=8", "-f", "lavfi", "-i", "sine=660:d=8", *X, S / "直式" / "clip.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "color=c=blue:s=640x360:r=30:d=8", "-f", "lavfi", "-i", "sine=880:d=8", *X, R / "暫_轉.mp4")
ff("-v", "error", "-n", "-display_rotation", "90", "-i", R / "暫_轉.mp4", "-c", "copy", S / "子夾" / "clip.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "color=c=green:s=640x360:r=30:d=6", *X[:6], S / "沒有聲音.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=8", "-f", "lavfi", "-i", "sine=550:d=8", "-vf", "select='not(mod(n,7))+lt(t,3)'", "-fps_mode", "vfr", *X, S / "變動幀率.mp4")
短 = R / "短素材"; 短.mkdir(); ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=0.5", "-f", "lavfi", "-i", "sine=550:d=0.5", *X, "-metadata", "creation_time=2030-01-02T03:04:05.000000Z", 短 / "很短.mp4"); ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=6", "-f", "lavfi", "-i", "sine=550:d=6", *X, 短 / "普通.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=5", "-f", "lavfi", "-i", "sine=550:d=5", "-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le", "-x265-params", "colorprim=bt2020:transfer=arib-std-b67:colormatrix=bt2020nc:log-level=error", "-color_primaries", "bt2020", "-color_trc", "arib-std-b67", "-colorspace", "bt2020nc", "-c:a", "aac", S / "手機HDR.mp4")
ff("-v", "error", "-n", "-f", "lavfi", "-i", "color=c=gray:s=640x480:d=1", "-frames:v", "1", S / "照片.jpg")
好 = 雜(S); (S / "壞檔.mp4").write_bytes((S / "01 節目's 100%!.mp4").read_bytes()[:4000]); (S / "筆記.txt").write_text("不要動我", encoding="utf-8"); 原 = 雜(S)

# ---- 走一次 ----
rc, j, t = vk("check"); 記("check 可以做", rc == 0 and j and j["ok"], t)
W = R / "工作 夾"; rc, j, t = vk("new", "--source", S, "--title", "測試/片?名", "--work", W, "--backup", "yes")
記("new：壞檔列出來、其他照做，回 4", rc == 4 and "壞檔.mp4" in t and (W / "project.json").is_file(), f"rc={rc} {t}")
rc, j, t = vk("proxy", "--work", W, "--threads", 4); P = sorted((W / "1_看片版").glob("V*.mp4")); 記("proxy 做出 6 支（壞的跳過）", len(P) == 6 and rc in (0, 4), f"rc={rc} {len(P)} 支")
記("proxy 的預估放在 estimate，warnings 裡沒有", "分鐘" in str(j.get("estimate")) and not any("分鐘" in w for w in j["warnings"]), (j.get("estimate"), j["warnings"]))
def 格式(p):
    """固定輸出格式：回傳不對的地方。"""
    d = 看(p); v, u = 流(d, "video"), 流(d, "audio"); b = Path(p).read_bytes(); 要 = [(v, "codec_name", "h264"), (v, "profile", "High"), (v, "pix_fmt", "yuv420p"), (v, "avg_frame_rate", "30/1"), (v, "color_transfer", "bt709"), (v, "color_primaries", "bt709"), (v, "color_space", "bt709"), (u, "codec_name", "aac"), (u, "sample_rate", "48000"), (u, "channels", 2)]
    return [(Path(p).name, k, (s or {}).get(k)) for s, k, w in 要 if (s or {}).get(k) != w] + ([(Path(p).name, "faststart")] if not 0 < b.find(b"moov") < b.find(b"mdat") else [])
壞規 = []; 尺 = {}
for p in P:
    d = 看(p); v, u = 流(d, "video"), 流(d, "audio"); 尺[p.stem] = (v["width"], v["height"])
    if not u or int(u["sample_rate"]) != 48000 or v["avg_frame_rate"] != "30/1" or v["pix_fmt"] != "yuv420p" or v.get("color_transfer") == "arib-std-b67" or min(v["width"], v["height"]) != 540 or any(x.get("rotation") for x in v.get("side_data_list", [])): 壞規.append((p.name, v["width"], v["height"], v["avg_frame_rate"], v["pix_fmt"], v.get("color_transfer")))
記("看片版是固定格式", P and not sum((格式(p) for p in P), []), sum((格式(p) for p in P), [])); 記("看片版規格：540、30 格、有聲音 48k、一般色彩、沒旋轉標記", P and not 壞規, 壞規); 記("同名不同夾都有做、直式和旋轉的是直的", sum(h > w for w, h in 尺.values()) == 2, 尺)
rc, j, t = vk("proxy", "--work", W); 記("proxy 再跑一次不重做", rc in (0, 4) and len(list((W / "1_看片版").iterdir())) == 6, rc)
rc, j, t = vk("sheet", "--work", W, "--per-video", 8); G = sorted((W / "2_縮圖").glob("總表_*.jpg")); 記("sheet 有總表", rc in (0, 4) and len(G) >= 1 and all(p.stat().st_size > 20000 for p in G), f"rc={rc} {[p.name for p in G]}")
rc, j, t = vk("analyze", "--work", W); A = json.loads((W / "3_分析/analysis.json").read_text(encoding="utf-8")) if (W / "3_分析/analysis.json").is_file() else {}; txt = (W / "3_分析/分析.txt").read_text(encoding="utf-8") if (W / "3_分析/分析.txt").is_file() else ""
總 = "\n".join(map(str, A.get("overview") or [])); 記("有什麼沒有什麼：支數、直的、沒聲音、HDR、讀不了、照片都有寫", all(k in 總 for k in ("6 支", "直", "沒有聲音", "HDR", "讀不了", "照片", "請看縮圖")) and 總.splitlines()[0] in txt, 總)
記("analyze 有 JSON 和文字", rc in (0, 4) and A and txt, rc); 專 = json.loads((W / "project.json").read_text(encoding="utf-8")); 全 = json.dumps(A, ensure_ascii=False)
def 找號(名):
    def 走(x):
        if isinstance(x, dict):
            if any(isinstance(v, str) and v.replace("\\", "/").endswith(名) for v in x.values()) and any(isinstance(v, str) and len(v) == 4 and v[0] == "V" for v in x.values()): return next(v for v in x.values() if isinstance(v, str) and len(v) == 4 and v[0] == "V")
            x = list(x.values())
        if isinstance(x, list):
            for y in x:
                r = 走(y)
                if r: return r
    return 走(專)
主, 直, 轉, 靜, 變, 亮 = (找號(n) for n in ("01 節目's 100%!.mp4", "直式/clip.mp4", "子夾/clip.mp4", "沒有聲音.mp4", "變動幀率.mp4", "手機HDR.mp4")); 記("編號查得到", all((主, 直, 轉, 靜, 變, 亮)), (主, 直, 轉, 靜, 變, 亮))
記("分析抓到：黑畫面 0～2 秒、沒聲音 0～3 和 16～20 秒", (lambda s: s and all(k in s for k in ("0.0", "2.0", "3.0", "16.0")))(json.dumps(next((x for x in (A.get("videos") or A.get("items") or []) if 主 in json.dumps(x)), None), ensure_ascii=False)), "人再看一次 分析.txt"); 記("分析沒有寫出完整路徑", str(S).replace("\\", "\\\\") not in 全 and str(S) not in txt and "Users" not in txt)
rc, j, t = vk("plan", "--work", W, "--template"); 記("plan --template 印得出來", rc == 0 and 主 in t, rc)

def 表(clips, **k): return {"version": 1, "framework": "single_program", "title": "測試", "clips": clips, **k}
段 = [{"src": 主, "in": 3.0, "out": 9.0, "section": "節目/一", "why": "x"}, {"src": 直, "in": "0:01", "out": "0:03.5", "section": "直的", "why": "x", "text": "這句要上字幕"}, {"src": 轉, "in": 1, "out": 3, "section": "轉的", "why": "x"}, {"src": 靜, "in": 0, "out": 2, "section": "沒聲", "why": "x"}, {"src": 變, "in": 2, "out": 6, "section": "變動", "why": "x"}, {"src": 亮, "in": 1, "out": 4, "section": "HDR", "why": "x", "sound": False}]
長 = [6, 2.5, 2, 2, 4, 3]; f1 = R / "剪輯表.json"; f1.write_text("```json\n" + json.dumps(表(段), ensure_ascii=False) + "\n```", encoding="utf-8")
rc, j, t = vk("plan", "--work", W, "--file", f1); 記("好的剪輯表收得下（外面有 ```）", rc == 0 and (W / "4_剪輯表/剪輯表_v01.json").is_file(), t)
錯 = {"檔名當編號": 表([{**段[0], "src": "合唱.mp4"}]), "倒過來": 表([{**段[0], "in": 9, "out": 3}]), "超過片長": 表([{**段[0], "out": 21}]), "太短": 表([{**段[0], "in": 3, "out": 3.2}]), "不認得的欄位": 表(段, music="x"), "段裡不認得的欄位": 表([{**段[0], "speed": 2}]), "沒有段": 表([]), "版本錯": {**表(段), "version": 2}, "幀率不是 30": 表(段, fps=25), "缺 section": 表([{"src": 主, "in": 1, "out": 3}]), "沒寫為什麼": 表([{"src": 主, "in": 1, "out": 3, "section": "x"}]), "為什麼是空的": 表([{**段[0], "why": "  "}]), "shot 亂寫": 表([{**段[0], "shot": "超近"}]), "負的": 表([{**段[0], "in": -1}]), "秒數是壞字": 表([{**段[0], "in": "abc"}]), "用照片": 表([{**段[0], "src": "P001"}]), "用壞檔": 表([{**段[0], "src": 找號("壞檔.mp4") or "V999"}])}
for n, d in 錯.items():
    q = R / f"錯_{n.replace(' ', '')}.json"; q.write_text(json.dumps(d, ensure_ascii=False), encoding="utf-8"); 擋(f"退回：{n}", 2, "plan", "--work", W, "--file", q)
q = R / "錯_兩個.json"; q.write_text(json.dumps(表([{**段[0], "src": "V999"}, {**段[0], "in": 9, "out": 3}])), encoding="utf-8"); rc, j, t = vk("plan", "--work", W, "--file", q); 記("兩個錯一次列完", rc == 2 and len(j["errors"]) >= 2, j and j["errors"])
q = R / "不是json.txt"; q.write_text("你好", encoding="utf-8"); 擋("退回：不是 JSON", 2, "plan", "--work", W, "--file", q); 記("退回的都沒存檔", len(list((W / "4_剪輯表").iterdir())) == 1)

rc, j, t = vk("rough", "--work", W, "--threads", 4); 預 = W / "5_預覽/預覽_v01.mp4"; 記("rough 做出預覽", rc == 0 and 預.is_file(), t)
def 色(p, 秒): b = ff("-v", "error", "-ss", 秒, "-i", p, "-frames:v", "1", "-vf", "crop=60:60,scale=1:1,format=rgb24", "-f", "rawvideo", "-"); return tuple(b[:3])
if 預.is_file():
    d = 看(預); v, u = 流(d, "video"), 流(d, "audio"); 記("預覽格數和長度", abs(int(v["nb_read_frames"]) - 585) <= 1 and abs(float(v["duration"]) - float(u["duration"])) < .1, (v["nb_read_frames"], v["duration"], u["duration"])); 記("預覽 1080p、30 格、沒旋轉標記", (v["width"], v["height"], v["avg_frame_rate"]) == (1920, 1080, "30/1") and not any(x.get("rotation") for x in v.get("side_data_list", [])))
    記("預覽是固定格式", not 格式(預), 格式(預))
    c = [色(預, s) for s in (7.2, 9.5, 11.5)]; 記("順序對：紅、藍、綠", c[0][0] > 150 > c[0][2] and c[1][2] > 150 > c[1][0] and c[2][1] > 80 > c[2][0], c)
    e = sp.run([str(B / "ffmpeg.exe"), "-nostats", "-i", str(預), "-af", "ebur128=peak=true", "-f", "null", "-"], capture_output=True).stderr.decode("utf-8", "replace").split("Summary:")[-1]; I = float(e.split("I:")[1].split()[0]); 峰 = float(e.split("Peak:")[1].split()[0]); 記("響度 −14 上下 1、峰值不超過 −1", abs(I + 14) <= 1 and 峰 <= -0.9, (I, 峰))
    def 音(p, 起, 長): b = ff("-v", "error", "-ss", 起, "-t", 長, "-i", p, "-vn", "-ac", "1", "-f", "s16le", "-"); return max(abs(int.from_bytes(b[i:i + 2], "little", signed=True)) for i in range(0, len(b), 2))
    記("沒聲、靜音的段真的沒聲，其他有", 音(預, 11, 1) < 60 and 音(預, 17, 1.5) < 60 and 音(預, 2, 1) > 1000, (音(預, 11, 1), 音(預, 17, 1.5), 音(預, 2, 1)))
rc, j, t = vk("rough", "--work", W); 記("預覽已存在就停，不覆蓋", rc == 2, rc)
rc, j, t = vk("export", "--work", W); E = sorted((W / "6_小段/v01").glob("*.mp4")); 記("export 6 段、照編號", rc == 0 and len(E) == 6 and [p.name[:4] for p in E] == [f"{i:03d}_" for i in range(1, 7)], [p.name for p in E])
if len(E) == 6: L = [float(流(看(p), "video")["duration"]) for p in E]; 記("小段長度＝段長＋前後最多 1 秒", all(abs(x - y) < .07 for x, y in zip(L, (8, 4.5, 4, 3, 6, 5))), L)
記("小段是固定格式", E and not sum((格式(p) for p in E), []), sum((格式(p) for p in E), []))
srt = W / "6_小段/v01/剪輯表.srt"; 記("SRT 時間對", srt.is_file() and "00:00:06,000 --> 00:00:08,500" in srt.read_text(encoding="utf-8-sig") and "這句要上字幕" in srt.read_text(encoding="utf-8-sig")); 記("有剪輯表 tsv", (W / "6_小段/v01/剪輯表.tsv").is_file())
rc, j, t = vk("verify", "--work", W, "--full"); 記("verify --full 過", rc == 0, t); 記("走完一次，原檔的內容、大小、時間都沒變", 雜(S) == 原)
rc, j, t = vk("report", "--work", W); rp = list((W / "7_報告").glob("*.txt")); s = rp[0].read_text(encoding="utf-8") if rp else ""; 記("報告沒有路徑、檔名、電腦名、帳號", rp and not any(x and x in s for x in (str(R), "節目's", os.environ.get("COMPUTERNAME"), os.environ.get("USERNAME"))), len(s))

# ---- 打錯、環境不夠 ----
擋("不認得的指令", 2, "clean"); 擋("不認得的選項", 2, "rough", "--work", W, "--delete"); 擋("選項缺值", 2, "rough", "--work"); 擋("選項寫兩次", 2, "rough", "--work", W, "--work", W); 擋("漏寫必要選項", 2, "new", "--title", "x"); 擋("數字超出範圍", 2, "proxy", "--work", W, "--threads", 0); 擋("工作夾不存在", 2, "rough", "--work", R / "沒有這夾"); 擋("素材夾不存在", 2, "new", "--source", R / "沒有", "--title", "x", "--work", R / "w9")
空 = R / "空夾"; 空.mkdir(); 擋("素材夾沒有影片", 2, "new", "--source", 空, "--title", "x", "--work", R / "w8"); 擋("工作夾已存在", 2, "new", "--source", S, "--title", "x", "--work", W)
擋("缺 ffmpeg 就停，不去別處找", 3, "check", env={"VKIT_FFMPEG_DIR": str(空), "PATH": str(B)}); 擋("磁碟不夠", 3, "export", "--work", W, env={"VKIT_TEST_FREE_BYTES": "1000"})

# ---- 原檔保護 ----
擋("工作夾在素材夾裡", 2, "new", "--source", S, "--title", "x", "--work", S / "輸出"); 擋("工作夾就是素材夾", 2, "new", "--source", S, "--title", "x", "--work", S); 擋("大小寫、.. 繞一圈也認得", 2, "new", "--source", S, "--title", "x", "--work", str(S).upper() + "\\子夾\\..\\W"); 擋("素材夾在工作夾裡", 2, "new", "--source", S, "--title", "x", "--work", R)
sp.run(["cmd", "/c", "mklink", "/J", str(R / "連結"), str(S)], capture_output=True); 記("造出連結夾", (R / "連結/筆記.txt").is_file()); 擋("從連結夾寫進素材夾", 2, "new", "--source", S, "--title", "x", "--work", R / "連結/輸出"); 擋("素材用連結夾指定，工作夾在真的那邊", 2, "new", "--source", R / "連結", "--title", "x", "--work", S / "輸出")
f2 = R / "表2.json"; f2.write_text(json.dumps(表(段[:2]), ensure_ascii=False), encoding="utf-8"); vk("plan", "--work", W, "--file", f2)
W2 = R / "工作2"; vk("new", "--source", S, "--title", "二", "--work", W2, "--backup", "no")
for n in ("1_看片版",):
    x = W2 / n
    if x.is_dir(): x.rmdir()   # 只移除 vkit 剛建的空夾
    sp.run(["cmd", "/c", "mklink", "/J", str(x), str(S)], capture_output=True); rc, j, t = vk("proxy", "--work", W2); 記("工作夾裡的子夾被換成指向素材的連結：不寫", rc == 2 and 雜(S) == 原, f"rc={rc} {(j or {}).get('message')}")
p = sp.Popen([str(V), "export", "--work", str(W), "--json"], stdout=sp.DEVNULL, stderr=sp.DEVNULL, env={**乾淨, "VKIT_FFMPEG_DIR": str(B)}); time.sleep(1.2); 中 = p.poll() is None; sp.run(["taskkill", "/F", "/T", "/PID", str(p.pid)], capture_output=True); time.sleep(1); 記("做到一半強制關掉，原檔沒變", 中 and 雜(S) == 原, f"關的時候還在跑：{中}")
rc, j, t = vk("export", "--work", W); 記("強制關掉後再做，會接著做完或說清楚，不會把半套當完成", (rc == 0 and len(list((W / "6_小段/v02").glob("*.mp4"))) == 2) or (rc == 2 and j["errors"]), f"rc={rc} {(j or {}).get('message')}")
記("前面全部做完，原檔沒變", 雜(S) == 原)
rc, j, t = vk("sheet", "--work", W, "--ids", "V001,V003"); 細 = sorted(p.name for p in (W / "2_縮圖").glob("細看_*")); 記("sheet --ids 細看：一支一張", rc in (0, 4) and 細 == ["細看_V001_36格.jpg", "細看_V003_36格.jpg"], f"rc={rc} {細}"); 擋("--ids 沒有這支", 2, "sheet", "--work", W, "--ids", "V999")
rc, j, t = vk("sheet", "--work", W, "--ids", "V001", "--from", "1.5", "--to", "5"); 範 = W / "2_縮圖/細看_V001_1.5-5.0_36格.jpg"; 記("sheet --from --to 細看一段", rc in (0, 4) and 範.is_file() and 範.stat().st_size > 20000, (rc, j and j["errors"]))
壞範 = [("--ids", "V001", "--from", "1", "--to", "999"), ("--ids", "V001", "--from", "5", "--to", "5"), ("--ids", "V001,V003", "--from", "1", "--to", "2"), ("--ids", "V001", "--from", "1"), ("--from", "1", "--to", "2")]; 前圖 = set((W / "2_縮圖").iterdir()); 碼 = [vk("sheet", "--work", W, *x)[0] for x in 壞範]; 記("範圍超出或寫錯回 2、不出檔", 碼 == [2] * 5 and set((W / "2_縮圖").iterdir()) == 前圖, 碼)
def 寬高(p): v = 流(看(p), "video"); return (v["width"], v["height"])
圖 = W / "5_預覽/預覽_v01_縮圖.jpg"; 短圖 = list((W / "5_預覽").glob("預覽_v*_前3秒_縮圖.jpg")); made = (W / "made.json").read_text(encoding="utf-8"); 記("rough 另存 24 格縮圖並記進 made.json 和檢查結果", 圖.is_file() and 寬高(圖) == (1920, 720) and len(短圖) == 0 and "預覽_v01_縮圖.jpg" in made and any("預覽_v01_縮圖.jpg" in p.read_text(encoding="utf-8") for p in (W / "8_檢查").glob("rough_*.json")), 圖.is_file())
rc, j, t = vk("--help"); 記("--help 回 0", rc == 0, rc)
W2 = R / "短_工作"; vk("new", "--source", 短, "--title", "短", "--work", W2, "--backup", "yes"); rc, j, t = vk("sheet", "--work", W2); 記("0.5 秒的影片：縮圖總表照樣做得出來", rc == 0 and len(list((W2 / "2_縮圖").glob("*.jpg"))) == 1, f"rc={rc} {t[-200:]}")
def 析(W2):
    rc, j, t = vk("analyze", "--work", W2); d = json.loads((W2 / "3_分析" / "analysis.json").read_text(encoding="utf-8-sig")); return rc, {x["id"]: x for x in d["videos"]}, (W2 / "3_分析" / "分析.txt").read_text(encoding="utf-8-sig")
rc, 甲, 文 = 析(W2); 短支 = min(甲.values(), key=lambda x: x["duration"]); import datetime; 當地 = datetime.datetime(2030, 1, 2, 3, 4, 5, tzinfo=datetime.timezone.utc).astimezone().strftime("%Y-%m-%d %H:%M:%S")
記("拍攝時間換成這台電腦的時區", 短支.get("shot_time_local") == 當地 and 當地 in 文 and "03:04:05.000000Z" not in 文, 短支.get("shot_time_local")); 記("沒有看片版時從原檔量", all(x.get("measured_from") == "source" for x in 甲.values()))
W3 = R / "短_工作3"; vk("new", "--source", 短, "--title", "短", "--work", W3, "--backup", "yes"); vk("proxy", "--work", W3); rc, 乙, 文 = 析(W3); 記("有看片版就從看片版量，數字跟原檔量的差不多", rc == 0 and all(x.get("measured_from") == "proxy" for x in 乙.values()) and all(abs(甲[k]["windows"][0]["brightness"] - 乙[k]["windows"][0]["brightness"]) < 4 and abs(甲[k]["loudness"] - 乙[k]["loudness"]) < 1 and len(甲[k]["windows"]) == len(乙[k]["windows"]) for k in 甲), [(甲[k]["windows"][0]["brightness"], 乙[k]["windows"][0]["brightness"], 甲[k]["loudness"], 乙[k]["loudness"]) for k in 甲])
f4 = R / "表4.json"; f4.write_text(json.dumps(表([{**段[0], "subject": "合唱", "shot": "遠"}, {**段[4], "subject": "合唱", "shot": "遠"}], target_seconds=60), ensure_ascii=False), encoding="utf-8"); rc, j, t = vk("plan", "--work", W, "--file", f4); 記("相鄰同主體同遠近、總長差太多：提醒但收下", rc == 0 and len(j["warnings"]) >= 2, j and j["warnings"])
rc, j, t = vk("rough", "--work", W, "--first", 3); 前3 = list((W / "5_預覽").glob("預覽_v*_前3秒.mp4")); 記("rough --first 3 也有縮圖，檔名跟著變", len(list((W / "5_預覽").glob("預覽_v*_前3秒_縮圖.jpg"))) == 1, rc); 記("rough --first 3", rc == 0 and len(前3) == 1 and int(流(看(前3[0]), "video")["nb_read_frames"]) == 90 and not 格式(前3[0]), rc); 擋("--first 超出範圍", 2, "rough", "--work", W, "--first", 0)
檢 = [json.loads(p.read_text(encoding="utf-8")) for p in (W / "8_檢查").glob("*.json")]; 記("每種輸出都有檢查結果檔，內容寫得出要多少、量到多少", {"proxy", "sheet", "rough", "export"} <= {x["command"] for x in 檢} and all(c.keys() >= {"name", "ok", "want", "got"} for x in 檢 for f in x["files"] for c in f["checks"]) and any(f["checks"] for x in 檢 for f in x["files"]), len(檢))
f3 = R / "表3.json"; f3.write_text(json.dumps(表([段[1], {"src": 主, "in": 0, "out": 4, "section": "有黑的", "why": "x"}]), ensure_ascii=False), encoding="utf-8"); vk("plan", "--work", W, "--file", f3); rc, j, t = vk("rough", "--work", W); 記("預覽中間有黑畫面會提醒", rc == 0 and any("黑" in str(x) for x in j["warnings"]), j and j.get("warnings"))
z = S / "直式/clip.mp4"; b = z.read_bytes(); st = z.stat(); z.write_bytes(b[:-1] + bytes([b[-1] ^ 1])); os.utime(z, ns=(st.st_atime_ns, st.st_mtime_ns)); 擋("改一個位元、時間改回去：點名抓到是哪個", 5, "verify", "--work", W, "--full", 有="clip.mp4"); 擋("點名不符就不出片", 5, "rough", "--work", W)
z.write_bytes(b); os.utime(z, ns=(st.st_atime_ns, st.st_mtime_ns)); rc, j, t = vk("verify", "--work", W, "--full"); 記("還原後點名過", rc == 0, t); n = S / "筆記.txt"; n.rename(R / "搬走的筆記.txt"); 擋("少一個檔（不是影片也算）：抓到是哪個", 5, "verify", "--work", W, 有="筆記.txt")

# ---- 後面讀不到的片 ----
截 = R / "截素材"; 截.mkdir(); ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=10", "-f", "lavfi", "-i", "sine=550:d=10", *X, "-movflags", "+faststart", R / "暫_整支.mp4"); 全檔 = (R / "暫_整支.mp4").read_bytes(); (截 / "a_截掉.mp4").write_bytes(全檔[:len(全檔) * 4 // 10])
ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=10", "-f", "lavfi", "-i", "sine=550:d=10", "-vf", "select='lt(t,3)+not(mod(n,45))'", "-fps_mode", "vfr", *X, 截 / "b_變動.mp4")
W4 = R / "截_工作"; vk("new", "--source", 截, "--title", "截", "--work", W4, "--backup", "yes"); rc, j, t = vk("proxy", "--work", W4); 有 = [p.name for p in (W4 / "1_看片版").glob("*.mp4")]; rc2, j2, t2 = vk("analyze", "--work", W4)
def 剪(src, a0, b0): q = R / f"截表_{b0}.json"; q.write_text(json.dumps(表([{"src": src, "in": a0, "out": b0, "section": "x", "why": "x"}], fade_in=0, fade_out=0)), encoding="utf-8"); return vk("plan", "--work", W4, "--file", q)
剪("V001", 5, 9); rc3, j3, t3 = vk("rough", "--work", W4); rc4, j4, t4 = vk("export", "--work", W4)
記("內容只剩 40% 的 MP4 被抓到：看片版、分析回 4，用到後段的預覽和小段停", (rc, rc2, rc3, rc4) == (4, 4, 2, 2) and 有 == ["V002.mp4"] and all(any("後面讀不到" in e and "V001" in e for e in x["errors"]) for x in (j, j2, j3, j4)), (rc, rc2, rc3, rc4, 有, j and j["errors"]))
記("正常的變動幀率影片不誤報", not any("V002" in e for x in (j, j2) for e in x["errors"]) and 剪("V002", 1, 9)[0] == 0 and vk("rough", "--work", W4)[0] == 0 and vk("export", "--work", W4)[0] == 0, (j2 and j2["errors"]))

# ---- 兩路長度不一樣的完整片不可以誤報；截斷的 MOV 要抓到 ----
兩 = R / "兩路素材"; 兩.mkdir()
for 名, vd, ad in [("a_聲音短.mp4", 10, 5), ("b_聲音長.mkv", 8, 12)]: ff("-v", "error", "-n", "-f", "lavfi", "-i", f"testsrc2=s=640x360:r=30:d={vd}", "-f", "lavfi", "-i", f"sine=550:d={ad}", *X, 兩 / 名)
ff("-v", "error", "-n", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=10", "-f", "lavfi", "-i", "sine=550:d=10", *X, "-movflags", "+faststart", R / "暫_整支.mov"); 全檔 = (R / "暫_整支.mov").read_bytes(); (兩 / "c_截掉.mov").write_bytes(全檔[:len(全檔) * 4 // 10])
W5 = R / "兩路_工作"; vk("new", "--source", 兩, "--title", "兩路", "--work", W5, "--backup", "yes"); rc, j, t = vk("proxy", "--work", W5); rc2, j2, t2 = vk("analyze", "--work", W5)
def 剪5(src, a0, b0, 名): q = R / f"兩路表_{名}.json"; q.write_text(json.dumps(表([{"src": src, "in": a0, "out": b0, "section": "x", "why": "x"}], fade_in=0, fade_out=0)), encoding="utf-8"); return vk("plan", "--work", W5, "--file", q)
j8 = vk("sheet", "--work", W5)[1]
記("完整的片縮圖不誤報（聲音長的 MKV）", not any(v in e for e in j8["errors"] for v in ("V001", "V002")), j8["errors"])
記("截斷的 MOV（索引在前）被抓到", (rc, rc2) == (4, 4) and all(any("後面讀不到" in e and "V003" in e for e in x["errors"]) for x in (j, j2)), (rc, rc2, j and j["errors"]))
rc3, j3, t3 = 剪5("V001", 3, 9, "短"); rc4 = vk("rough", "--work", W5)[0]; rc5 = vk("export", "--work", W5)[0]
記("完整的片不誤報：聲音短的 MP4、聲音長的 MKV", not any(v in e for x in (j, j2) for e in x["errors"] for v in ("V001", "V002")) and (rc3, rc4, rc5) == (0, 0, 0) and any("聲音只到" in w for w in j3["warnings"]), (rc3, rc4, rc5, j2 and j2["errors"], j3 and j3["warnings"]))
rc6, j6, t6 = 剪5("V002", 5, 11, "超"); rc7 = 剪5("V002", 2, 7.9, "內")[0]
記("畫面已結束只剩聲音的那段 plan 擋下", (rc6, rc7) == (2, 0) and any("畫面只到第 8.0 秒" in e for e in j6["errors"]), (rc6, rc7, j6 and j6["errors"]))

# ---- 預覽縮圖做不出來：預覽照留、回 4 ----
剪("V002", 2, 8); n = len(list((W4 / "4_剪輯表").glob("剪輯表_v*.json"))); (W4 / "5_預覽" / f"預覽_v{n:02}_縮圖.jpg").write_bytes(b"x"); rc, j, t = vk("rough", "--work", W4); 記("縮圖做不出來：預覽照留、回 4、說清楚", rc == 4 and (W4 / "5_預覽" / f"預覽_v{n:02}.mp4").is_file() and any("縮圖" in e and "做不出來" in e for e in j["errors"]), (rc, j and j["errors"]))

壞 = [n for n, k in 結果 if not k]; print(f"\n{len(結果) - len(壞)}/{len(結果)} 過"); [print("  沒過：", n) for n in 壞]; sys.exit(1 if 壞 else 0)
