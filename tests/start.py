"""「開始.cmd」：從 system32 啟動、各種怪資料夾名，都要開在對的位置，vkit 打得到，中文不亂碼。
  py -3.11 -X utf8 start.py --vkit <vkit.exe> --ffmpeg <bin 夾> --root <不存在的測試夾>
回 0＝全過。本程式不刪任何東西。"""
import argparse, os, shutil, subprocess as sp, sys
from pathlib import Path
ap = argparse.ArgumentParser(); [ap.add_argument(x, required=True) for x in ("--vkit", "--ffmpeg", "--root")]; a = ap.parse_args()
R = Path(a.root).resolve(); R.mkdir(parents=True); 啟 = Path(__file__).resolve().parent.parent / "開始.cmd"; 果 = []; S32 = os.path.join(os.environ["SystemRoot"], "System32")
def 記(n, ok, s=""): 果.append(bool(ok)); print("過  " if ok else "沒過", n, "｜", str(s)[-400:], flush=True)
def 解(b):
    """vkit 印 UTF-8，cmd 自己印系統編碼，一行一行分開解。"""
    r = []
    for x in b.splitlines():
        try: r.append(x.decode("utf-8"))
        except UnicodeDecodeError: r.append(x.decode("oem", "replace"))
    return "\n".join(r)
def 點(p, 打="", ff=True):
    e = {k: v for k, v in os.environ.items() if k.upper() != "VKIT_FFMPEG_DIR"}; e["NoDefaultCurrentDirectoryInExePath"] = "1"   # 證明是靠 PATH 找到的
    if ff: e["VKIT_FFMPEG_DIR"] = a.ffmpeg
    r = sp.run(f'cmd.exe /d /s /c ""{p}""', input=打.encode("oem"), capture_output=True, cwd=S32, env=e, timeout=120); return r.returncode, 解(r.stdout + r.stderr)
b = 啟.read_bytes(); 記("全部英文字元、CRLF", b.isascii() and b.count(b"\n") == b.count(b"\r\n") and b.startswith(b"@echo off"))
for 名 in ("普通", "中文 有空格", "OneDrive - 某某學苑/桌面/temple-video-kit", "怪 (1) & 100% 好! ^x", "分;號, 逗=號", "撇'號 [方]"):
    D = R / 名; D.mkdir(parents=True); shutil.copy(a.vkit, D / "vkit.exe"); shutil.copy(啟, D / "開始.cmd")
    rc, t = 點(D / "開始.cmd", "vkit --version\r\ncd\r\nexit\r\n"); 記(f"「{名}」：檢查、說明、之後打 vkit 都行", "結論：" in t and "貼在這個視窗" in t and "\nvkit 0." in "\n" + t.replace(">vkit --version", "").replace("\r", "") and str(D).lower() in t.lower() and "�" not in t, t)
D = R / "普通"; rc, t = 點(D / "開始.cmd", "exit\r\n", ff=False); 記("沒有 ffmpeg：說只缺它，接下來怎麼做照樣印", "找不到 ffmpeg.exe" in t and "只缺這個" in t and "貼在這個視窗" in t, t)
D = R / "Temp1_temple-video-kit.zip"; D.mkdir(); shutil.copy(啟, D / "開始.cmd"); rc, t = 點(D / "開始.cmd", "\r\n"); 記("還在 zip 裡：說先解壓縮", rc == 1 and "解壓縮全部" in t and "extract the zip" in t and "�" not in t, t)
sys.path.insert(0, str(啟.parent / "docs-dev")); import bundle
記("「拖給AI.md」跟原本的說明一致", bundle.read(啟.parent / "拖給AI.md") == bundle.build().strip(), "不一致就重跑 docs-dev/bundle.py")
print(f"{sum(果)}/{len(果)} 過"); sys.exit(0 if all(果) else 1)
