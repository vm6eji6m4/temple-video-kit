"""把給 AI 看的說明合成一個檔「拖給AI.md」，網頁聊天的人只要拖一次。改了下面任何一份，就要重跑：py -3.11 -X utf8 docs-dev/bundle.py"""
from pathlib import Path
G = Path(__file__).resolve().parent.parent
FILES = ["AGENTS.md", "ai/老手清單.md", "ai/plan.md", "說明/第一次使用.md", "說明/放進剪映和匯出.md", "frameworks/class_review.md", "frameworks/event_highlight.md", "frameworks/single_program.md"]

def read(p):
    return p.read_bytes().decode("utf-8").replace("\r\n", "\n").strip()

def build():
    head = ("# 拖給 AI 的合併檔\n\n**AI 請看**：這一個檔裡已經有下面全部的說明，不用再請使用者傳別的說明檔。每一份前面有檔名，說明裡提到哪個檔，就在這裡找。你多半不能操作他的電腦，請照 `AGENTS.md` 第 5 節「不能」那一段做。\n\n"
            + "\n".join(f"- `{f}`" for f in FILES))
    return head + "".join(f"\n\n\n---\n\n# 〔檔名：{f}〕\n\n{read(G / f)}" for f in FILES) + "\n"

if __name__ == "__main__":
    (G / "拖給AI.md").write_bytes(build().encode("utf-8"))
