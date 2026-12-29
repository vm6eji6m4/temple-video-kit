//! get-ffmpeg：使用者本人在視窗按 Y，才下載固定版本的 ffmpeg、核對、放好。整個工具只有這裡會連網。
use crate::basic::need_space;
use crate::out::Guard;
use crate::project::sha_full;
use crate::util::{fail, Fail, Reply, DISK_FULL, R};
use crate::win;
use std::io::{BufRead, IsTerminal};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// 換版本時，這四個要一起改。
const VERSION: &str = "9.1";
const URL: &str = "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip";
const SHA256: &str = "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd";
const SIZE: u64 = 119_467_219;

const ASK: &str = "
還缺一個免費的程式 ffmpeg，用來處理影片。可以幫你下載：
  從哪裡：https://github.com/GyanD/codexffmpeg （ffmpeg 官網列出的 Windows 版，9.1 版）
  大小：大約 120 MB，放好後大約 220 MB。
  放哪裡：只放在這個工具的 ffmpeg 資料夾，不會安裝。不要時，把那個資料夾刪掉就好。
  下載完會核對，跟我們測過的一模一樣才會用。

要下載，打 Y 再按 Enter。不要，直接按 Enter（不會上網）：";
const MANUAL: &str = "可以改成自己下載，做法在「說明\\第一次使用.md」的第 3 步。";
const TEMP: &str = "download.tmp";
const ZIP: &str = "ffmpeg.zip";

fn system_tool(name: &str) -> R<PathBuf> {
    let root = std::env::var_os("SystemRoot").ok_or_else(|| Fail::new(3, "找不到 Windows 資料夾"))?;
    let p = PathBuf::from(root).join("System32").join(name);
    if !p.is_file() {
        return fail(3, format!("這台 Windows 沒有內建 {name}，沒辦法自動下載。{MANUAL}"));
    }
    Ok(p)
}

fn agreed() -> R<bool> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return fail(2, "下載 ffmpeg 要使用者本人同意：請他點兩下「開始.cmd」，看完說明，在視窗裡打 Y。沒有下載任何東西。");
    }
    eprint!("{ASK}");
    let mut line = String::new();
    stdin.lock().read_line(&mut line)?;
    // 開著中文輸入法時，可能打出全形的字。
    Ok(matches!(line.trim(), "Y" | "y" | "Ｙ" | "ｙ"))
}

/// 下載、核對、解壓縮，全部在暫存夾裡。任何一步不對就回錯誤，由呼叫的人清掉暫存夾。
fn fetch(guard: &Guard, temp: &Path) -> R<()> {
    let (curl, tar) = (system_tool("curl.exe")?, system_tool("tar.exe")?);
    guard.check_dir(temp)?;
    eprintln!("\n下載中，大約 120 MB，請不要關掉視窗…");
    let status = Command::new(curl)
        .args(["-q", "--proto", "=https", "--proto-redir", "=https", "--location", "--max-redirs", "5", "--fail", "--show-error", "--progress-bar"])
        .args(["--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60", "--max-filesize", &(SIZE + 1).to_string(), "--output", ZIP, URL])
        .current_dir(temp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()?;
    let zip = temp.join(ZIP);
    if !status.success() {
        if status.code() == Some(23) || win::free_space(temp)? < (1 << 20) {
            return fail(3, DISK_FULL);
        }
        return fail(3, format!("下載沒有成功（curl {}）。可能是網路斷了，或公司、學校的網路擋住。{MANUAL}", status.code().unwrap_or(-1)));
    }
    if zip.metadata()?.len() != SIZE || sha_full(&zip)? != SHA256 {
        return fail(3, format!("下載回來的檔案跟我們測過的不一樣，沒有使用，已經刪掉。{MANUAL}"));
    }
    eprintln!("核對過了，解壓縮中…");
    // -m：不還原檔案時間。exFAT（很多隨身碟）還原會失敗，tar 就回報錯誤。
    let done = Command::new(tar)
        .args(["-m", "-xf", ZIP, "--strip-components", "1", "*/bin/ffmpeg.exe", "*/bin/ffprobe.exe", "*/LICENSE", "*/README.txt"])
        .current_dir(temp)
        .stdin(Stdio::null())
        .creation_flags(0x0800_0000)
        .output()?;
    if !done.status.success() {
        if win::free_space(temp)? < (1 << 20) {
            return fail(3, DISK_FULL);
        }
        return fail(3, format!("解壓縮沒有成功。{MANUAL}"));
    }
    let run = Command::new(temp.join("bin").join("ffmpeg.exe")).args(["-hide_banner", "-version"]).stdin(Stdio::null()).output()?;
    if !run.status.success() || !String::from_utf8_lossy(&run.stdout).starts_with(&format!("ffmpeg version {VERSION}")) {
        return fail(3, format!("下載回來的 ffmpeg 在這台電腦打不開。{MANUAL}"));
    }
    Ok(())
}

pub fn run() -> R<Reply> {
    let exe = std::env::current_exe()?;
    let home = exe.parent().ok_or_else(|| Fail::new(3, "找不到程式所在資料夾"))?;
    let dir = home.join("ffmpeg");
    let bin = dir.join("bin");
    if bin.join("ffmpeg.exe").is_file() && bin.join("ffprobe.exe").is_file() {
        return Ok(Reply { message: "ffmpeg 已經有了，不用下載。".into(), ..Default::default() });
    }
    if bin.symlink_metadata().is_ok() {
        return fail(3, format!("已經有 {}，但裡面少了 ffmpeg.exe 或 ffprobe.exe。我不動它，請把這個 bin 資料夾移開，再點兩下「開始.cmd」。", bin.display()));
    }
    if !agreed()? {
        return Ok(Reply { message: format!("好，沒有下載，也沒有上網。{MANUAL}"), ..Default::default() });
    }
    need_space(home, SIZE + 230_000_000)?;
    let guard = Guard::new(home, None)?;
    guard.dir("ffmpeg")?;
    let temp = dir.join(TEMP);
    // 上次中斷留下的先清掉；清不掉就是另一個視窗正在下載。
    guard.clear_download(&temp).map_err(|_| Fail::new(3, "另一個視窗可能正在下載 ffmpeg。請先關掉那個視窗，再試一次。"))?;
    guard.dir(&format!("ffmpeg/{TEMP}"))?;
    let result = fetch(&guard, &temp).and_then(|()| guard.place_download(&temp, &dir));
    let cleared = guard.clear_download(&temp);
    result?;
    let mut r = Reply { message: format!("ffmpeg {VERSION} 下載、核對、放好了。"), ..Default::default() };
    if cleared.is_err() {
        r.warnings.push(format!("暫存的 {} 沒有清乾淨，可以自己刪掉。", temp.display()));
    }
    Ok(r)
}
