"""審查抓到的問題，一條一組回歸。用法：py -3.11 -X utf8 regression.py <vkit.exe> <ffmpeg bin 夾> <不存在的資料夾>。
素材都是自己合成的；A 組要有管理共用（本機的 C$ 之類），沒有就印 SKIP。"""
import json, os, subprocess as sp, sys
from pathlib import Path

V, FF, R = sys.argv[1], sys.argv[2], Path(sys.argv[3])
R.mkdir(parents=True)
env = {**os.environ, "VKIT_FFMPEG_DIR": FF}
res = []


def rec(name, ok, detail=""):
    res.append(ok)
    print("PASS" if ok else "FAIL", name, "|", str(detail)[:500], flush=True)


def vk(*x, extra=None):
    r = sp.run([V, *map(str, x), "--json"], capture_output=True, stdin=sp.DEVNULL, env={**env, **(extra or {})})
    try:
        return r.returncode, json.loads(r.stdout.decode("utf-8", "replace"))
    except Exception:
        text = r.stdout.decode("utf-8", "replace") + r.stderr.decode("utf-8", "replace")
        return r.returncode, {"message": text, "warnings": [], "errors": []}


def make(p, d=3):
    sp.run([FF + r"\ffmpeg.exe", "-v", "error", "-n", "-f", "lavfi", "-i", f"testsrc2=s=640x360:r=30:d={d}",
            "-f", "lavfi", "-i", f"sine=d={d}", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
            "-c:a", "aac", str(p)], check=True)


def tree(p):
    return sorted(str(x.relative_to(p)) for x in p.rglob("*"))


# A. 同一個資料夾的 UNC 別名
S = R / "src"
S.mkdir()
make(S / "clip.mp4")
drive = str(S.resolve())[0]


def unc(p, host="localhost"):
    return "\\\\" + host + "\\" + drive + "$" + str(p.resolve())[2:]


if Path(unc(S)).is_dir():
    cases = [("work=UNC inside source", S, unc(S) + "\\w1"),
             ("source=UNC, work=local inside", unc(S), str(S / "w2")),
             ("two UNC hosts", unc(S), unc(S, "127.0.0.1") + "\\w3")]
    for label, src, work in cases:
        before = tree(S)
        rc, j = vk("new", "--source", src, "--title", "a", "--work", work, "--backup", "yes")
        added = [x for x in tree(S) if x not in before]
        rec("A " + label + ": rc=2 and nothing written into source", rc == 2 and not added, (rc, j["message"], added[:3]))
    rc, j = vk("new", "--source", S, "--title", "a", "--work", unc(R) + "\\ok_unc", "--backup", "yes")
    rec("A control: UNC work outside source still works", rc == 0, (rc, j["message"]))
else:
    print("SKIP A: admin share not reachable")

# B. 大檔中段被改、時間也變了
S2 = R / "big"
S2.mkdir()
make(S2 / "big.mp4")
with open(S2 / "big.mp4", "ab") as f:
    for _ in range(70):
        f.write(bytes(1 << 20))


def change(offset, data, stamp):
    with open(S2 / "big.mp4", "r+b") as f:
        f.seek(offset)
        f.write(data)
    os.utime(S2 / "big.mp4", (stamp, stamp))


W = R / "wbig"
rc, j = vk("new", "--source", S2, "--title", "b", "--work", W, "--backup", "yes")
assert rc == 0, j
rc, j = vk("verify", "--work", W)
rec("B control: untouched big file passes without warning", rc == 0 and not any("big.mp4" in w for w in j["warnings"]), (rc, j["warnings"]))
change(35 << 20, b"CHANGED-IN-THE-MIDDLE", 1e9)
rc, j = vk("verify", "--work", W)
rec("B must not claim 'content same' for unread middle", not any("內容一樣" in w for w in j["warnings"]), (rc, j["message"], j["warnings"]))
rc, j = vk("verify", "--work", W, "--full")
rec("B first --full after a change must say it cannot vouch for the past", rc != 0 or any("第一次" in w for w in j["warnings"]), (rc, j["message"], j["warnings"]))
change(36 << 20, b"SECOND-CHANGE", 1.1e9)
rc, j = vk("verify", "--work", W)
rec("B2 with stored full sha, plain verify catches the middle change (rc=5)", rc == 5, (rc, j["message"], j["warnings"], j["errors"]))

# C. 問題報告漏出素材夾外的路徑
W3 = R / "wrep"
vk("new", "--source", S, "--title", "c", "--work", W3, "--backup", "yes")
secret = R / "SECRETFOLDER_abc" / "SECRETNAME_xyz.json"
vk("plan", "--work", W3, "--file", secret)
rc, j = vk("report", "--work", W3)
text = j.get("report", "")
rec("C report has no folder/file name from --file", rc == 0 and "SECRETFOLDER_abc" not in text and "SECRETNAME_xyz" not in text, [l for l in text.splitlines() if "SECRET" in l][:1])
rec("C control: report still says the plan file could not be read", "讀不了剪輯表檔案" in text)

# D. new 在空間不夠時不可留下擋住重做的工作夾
W4 = R / "wfull"
rc, j = vk("new", "--source", S, "--title", "d", "--work", W4, "--backup", "yes", extra={"VKIT_TEST_FREE_BYTES": "1000"})
rec("D new with no space: rc=3 and no work folder", rc == 3 and not W4.exists(), (rc, j["message"], W4.exists()))
if not W4.exists():
    rc, j = vk("new", "--source", S, "--title", "d", "--work", W4, "--backup", "yes")
    rec("D control: retry works", rc == 0, (rc, j["message"]))

# E. 奇數寬的切塊 HEIC（手機常見）：少一兩個像素不算壞檔；少一整塊還是要擋
E = R / "heic"
sp.run([sys.executable, "-X", "utf8", str(Path(__file__).with_name("mkheic.py")), FF, str(E), "999", "799"], check=True)
S5 = R / "src_heic"
S5.mkdir()
(S5 / "odd.heic").write_bytes((E / "grid.heic").read_bytes())
(S5 / "cut.heic").write_bytes((E / "cut.heic").read_bytes())
rc, j = vk("new", "--source", S5, "--title", "e", "--work", R / "wheic", "--backup", "yes")
files = {f["path"]: f for f in json.loads((R / "wheic" / "project.json").read_text(encoding="utf-8"))["files"]}
info = files["odd.heic"]["info"] or {}
rec("E odd-width tiled HEIC (999x799) is read", not files["odd.heic"]["bad"] and abs(info.get("width", 0) - 999) <= 2 and abs(info.get("height", 0) - 799) <= 2, (rc, info.get("width"), info.get("height"), j["errors"]))
rec("E control: HEIC missing a whole tile is still bad", files["cut.heic"]["bad"] and rc == 4, (rc, j["errors"]))
rec("E no program syntax leaks into the message", not any("Some(" in e for e in j["errors"]), j["errors"])

print(f"{sum(res)}/{len(res)} PASS")
sys.exit(0 if all(res) else 1)
