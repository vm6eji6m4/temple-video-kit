//! check、new、verify、report。
use crate::ff::{Ff, MediaInfo, Segment};
use crate::out::{self, Guard};
use crate::project::{kind_of, quick_hash, scan, scrub_with, Ctx, FileRec, Project};
use crate::util::{fail, now_text, Fail, Reply, R};
use crate::{photo, win, Args};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Machine {
    windows: String,
    cpu: String,
    threads: usize,
    memory_gb: f64,
    display: String,
}

fn machine() -> Machine {
    let names = win::display_names();
    Machine {
        windows: win::windows_version(),
        cpu: win::cpu_name(),
        threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        memory_gb: win::total_memory() as f64 / (1u64 << 30) as f64,
        display: if names.is_empty() { "查不到".into() } else { names.join("、") },
    }
}

fn ffmpeg_version(ff: &Ff) -> R<String> {
    let mut c = std::process::Command::new(&ff.ffmpeg);
    c.args(["-hide_banner", "-version"]).stdin(std::process::Stdio::null());
    let (stdout, _) = ff.run_full(c, "查 ffmpeg 版本")?;
    Ok(String::from_utf8_lossy(&stdout).lines().next().unwrap_or("").to_string())
}

/// 真的做一支 1 秒測試片到系統暫存夾並讀回來。
fn test_clip(ff: &Ff) -> R<()> {
    let temp = std::env::temp_dir();
    let guard = Guard::new(&temp, None)?;
    let part = guard.part(&guard.work.join("vkit_check.mp4"))?;
    let mut c = ff.command();
    c.args(["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=1", "-f", "lavfi", "-i", "sine=440:r=48000:d=1"]);
    c.args(["-c:v", "libx264", "-preset", "veryfast"]).args(crate::ff::H264).args(crate::ff::AAC);
    c.args(["-shortest", "-f", "mp4"]).arg(&part);
    let result = ff.run(c, "做測試片").and_then(|_| {
        let info: MediaInfo = ff.probe(&part)?;
        if (info.duration - 1.0).abs() > 0.1 || !info.has_audio {
            return fail(3, "測試片讀回來不對");
        }
        Ok(())
    });
    guard.discard(&part)?;
    result
}

pub fn check(a: &Args) -> R<Reply> {
    let ff = Ff::find(a.threads()?)?;
    let m = machine();
    let version = ffmpeg_version(&ff)?;
    let major = version.strip_prefix("ffmpeg version ").map(|v| v.trim_start_matches('n')).and_then(|v| v.split('.').next()?.parse::<u32>().ok());
    if major.is_some_and(|m| m < 9) {
        return fail(3, format!("ffmpeg 太舊，要 9.1 以上（現在是 {version}）。"));
    }
    let dir = a.path("--work").unwrap_or(std::env::current_dir()?);
    let existing = dir.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf).unwrap_or(std::env::temp_dir());
    let free = win::free_space(&existing)? as f64 / (1u64 << 30) as f64;
    let tested = test_clip(&ff);
    let verdict = match &tested {
        Err(_) => "這台不適合",
        Ok(_) if m.memory_gb < 3.5 => "這台不適合",
        Ok(_) if m.threads < 4 || m.memory_gb < 7.5 || free < 10.0 => "可以做但會比較慢",
        Ok(_) => "可以做",
    };
    if let Err(mut e) = tested {
        e.code = 3;
        return Err(e);
    }
    if verdict == "這台不適合" {
        return fail(3, format!("這台不適合：記憶體只有 {:.1} GB", m.memory_gb));
    }
    let mut r = Reply { message: format!("結論：{verdict}"), ..Default::default() };
    r.extra.insert(
        "computer".into(),
        json!({"windows": m.windows, "cpu": m.cpu, "threads": m.threads, "memory_gb": (m.memory_gb * 10.0).round() / 10.0, "display": m.display, "free_gb": (free * 10.0).round() / 10.0, "ffmpeg": version}),
    );
    r.outputs.push(format!("{} / {} / {} 緒 / 記憶體 {:.1} GB / 顯示卡 {} / {} 剩餘 {:.1} GB / {}", m.windows, m.cpu, m.threads, m.memory_gb, m.display, std::path::absolute(&existing)?.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned()).unwrap_or_default(), free, version));
    r.warnings.extend(ff.note());
    Ok(r)
}

fn safe_title(title: &str) -> String {
    let s: String = title.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    let s = s.trim().trim_end_matches(['.', ' ']).chars().take(80).collect::<String>();
    if s.is_empty() {
        "影片".into()
    } else {
        s
    }
}

pub fn new(a: &Args) -> R<Reply> {
    let source = a.path("--source").ok_or_else(|| Fail::new(2, "缺少 --source <素材夾>"))?;
    let title = a.value("--title").ok_or_else(|| Fail::new(2, "缺少 --title <片名>"))?;
    let backup = a.value("--backup");
    if let Some(b) = &backup {
        if b != "yes" && b != "no" {
            return fail(2, "--backup 只能寫 yes 或 no");
        }
    }
    if !source.is_dir() {
        return fail(2, format!("找不到素材夾：{}", source.display()));
    }
    let work = match a.path("--work") {
        Some(w) => w,
        None => {
            let (y, mo, d, ..) = win::local_time();
            let videos = win::videos_folder().ok_or_else(|| Fail::new(2, "找不到「影片」資料夾，請用 --work 指定工作夾"))?;
            videos.join("我的剪片").join(format!("{y:04}{mo:02}{d:02}_{}", safe_title(&title)))
        }
    };
    let (source, work) = out::check_overlap(&source, &work)?;
    if work.symlink_metadata().is_ok() {
        return fail(2, format!("工作夾已經存在，不會蓋掉：{}。請換一個名字。", work.display()));
    }
    let ff = Ff::find(a.threads()?)?;
    let mut warnings = Vec::new();
    let found = scan(&source, &mut warnings)?;
    // RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE
    let cloud: Vec<String> = found.iter().filter(|f| f.attributes & (0x0040_0000 | 0x0004_0000 | 0x1000) != 0).map(|f| format!("還沒下載到電腦的雲端檔案，請先下載：{}", f.rel)).collect();
    if !cloud.is_empty() {
        return Err(Fail { code: 2, errors: cloud });
    }
    if !found.iter().any(|f| matches!(kind_of(&f.rel), "video" | "photo")) {
        return fail(2, "素材夾裡沒有任何影片或照片（影片收 mp4 mov m4v mkv avi mts m2ts webm 3gp，照片收 jpg jpeg png webp heic）。");
    }
    let mut files = Vec::new();
    let mut bad = Vec::new();
    let (mut v, mut p, mut au) = (0, 0, 0);
    for f in &found {
        let kind = kind_of(&f.rel);
        let id = match kind {
            "video" => {
                v += 1;
                Some(format!("V{v:03}"))
            }
            "photo" => {
                p += 1;
                Some(format!("P{p:03}"))
            }
            "audio" => {
                au += 1;
                Some(format!("A{au:03}"))
            }
            _ => None,
        };
        let (hash, hash_kind) = quick_hash(&f.abs, f.size).map_err(|e| Fail::new(2, format!("讀不了素材：{}（{e}）", f.rel)))?;
        let mut info = None;
        if kind == "video" || kind == "photo" {
            let found = if kind == "video" { ff.probe(&f.abs) } else { photo::probe(&ff, &f.abs) };
            match found {
                Ok(i) => info = Some(i),
                Err(e) => bad.push(format!("壞檔（打不開，跳過）：{}（{}）", f.rel, e.errors.join("；"))),
            }
        }
        let is_bad = (kind == "video" || kind == "photo") && info.is_none();
        let full = (hash_kind == "full").then(|| hash.clone());
        files.push(FileRec { id, path: f.rel.clone(), kind: kind.into(), size: f.size, mtime: f.mtime, hash, hash_kind, full_sha256: full, late_baseline: false, bad: is_bad, info, readable: None });
    }
    if let Some(existing) = work.ancestors().find(|p| p.is_dir()) {
        need_space(existing, 1_000_000)?;
    }
    let guard = Guard::new(&work, Some(&source))?;
    guard.create_work()?;
    for d in ["1_看片版", "2_縮圖", "3_分析", "4_剪輯表", "5_預覽", "6_小段", "7_報告", "8_檢查"] {
        guard.dir(d)?;
    }
    let project = Project { version: 1, title, created: now_text(), backup: backup.clone(), source: source.to_string_lossy().into_owned(), files };
    guard.write_new(&guard.work.join("project.json"), &serde_json::to_vec_pretty(&project)?)?;
    match backup.as_deref() {
        None => warnings.push("開始前先備份一份素材。".into()),
        Some("no") => warnings.push("再提醒一次：素材沒有備份，建議先複製到別的硬碟。".into()),
        _ => {}
    }
    warnings.extend(ff.note());
    let broken = |kind: &str| project.files.iter().filter(|f| f.bad && f.kind == kind).count();
    let bad_photos = if broken("photo") > 0 { format!("（壞 {} 張）", broken("photo")) } else { String::new() };
    let mut r = Reply { message: format!("工作夾建好了：影片 {v} 支（壞 {} 支）、照片 {p} 張{bad_photos}、錄音 {au} 個。", broken("video")), warnings, ..Default::default() };
    r.outputs.push(guard.work.to_string_lossy().into_owned());
    r.code = if bad.is_empty() { 0 } else { 4 };
    r.errors = bad;
    Ok(r)
}

pub fn verify(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let mut r = Reply::default();
    ctx.roll_call(a.has("--full"), &mut r.warnings)?;
    r.message = format!("點名通過：{} 個原檔都在、比對的部分沒變。", ctx.project.files.len());
    Ok(r)
}

pub fn report(ctx: &mut Ctx) -> R<Reply> {
    let m = machine();
    let ffmpeg = match Ff::find(None).and_then(|ff| ffmpeg_version(&ff)) {
        Ok(v) => v,
        Err(e) => format!("取不到（{}）", e.errors.join("；")),
    };
    let log = ctx.guard.work.join("log.txt");
    let log = if log.is_file() { std::fs::read_to_string(log)? } else { String::new() };
    let lines: Vec<&str> = log.lines().collect();
    let last_error = lines.iter().rev().find(|l| l.split('\t').nth(2).is_some_and(|c| c != "0"));
    let mut text = format!(
        "vkit {VERSION} 問題報告 {}\r\n{}\r\nCPU：{}（{} 緒）\r\n記憶體：{:.1} GB\r\n顯示卡：{}\r\n{}\r\n\r\n最近的紀錄：\r\n",
        now_text(), m.windows, m.cpu, m.threads, m.memory_gb, m.display, ffmpeg
    );
    for l in &lines[lines.len().saturating_sub(20)..] {
        text.push_str(l);
        text.push_str("\r\n");
    }
    text.push_str(&format!("\r\n最後的錯誤：{}\r\n", last_error.copied().unwrap_or("沒有")));
    let text = scrub_with(&ctx.scrub(&text), Vec::new());
    let dir = ctx.guard.dir("7_報告")?;
    let (y, mo, d, h, mi, s) = win::local_time();
    let stamp = format!("{y:04}{mo:02}{d:02}_{h:02}{mi:02}{s:02}");
    let mut dest: PathBuf = dir.join(format!("問題報告_{stamp}.txt"));
    let mut i = 1;
    while dest.exists() {
        i += 1;
        dest = dir.join(format!("問題報告_{stamp}_{i}.txt"));
    }
    ctx.guard.write_new(&dest, text.as_bytes())?;
    ctx.record(&dest)?;
    let mut r = Reply { message: "問題報告寫好了，可以整份貼給幫你的人。".into(), ..Default::default() };
    r.outputs.push(dest.to_string_lossy().into_owned());
    r.extra.insert("report".into(), Value::String(text));
    Ok(r)
}

/// 寫檔前估空間：剩餘不到「估計量＋1 GB」就停。
pub fn need_space(dir: &Path, estimate: u64) -> R<()> {
    let free = match std::env::var("VKIT_TEST_FREE_BYTES") {
        Ok(v) => v.parse::<u64>().map_err(|_| Fail::new(2, "VKIT_TEST_FREE_BYTES 不是數字"))?,
        Err(_) => win::free_space(dir)?,
    };
    let need = estimate.saturating_add(1 << 30);
    if free < need {
        return fail(3, format!("磁碟空間不夠：大約需要 {:.1} GB，只剩 {:.1} GB。請清出空間，或把工作夾換到別的硬碟。", need as f64 / 1e9, free as f64 / 1e9));
    }
    Ok(())
}

/// 給其他模組用：整支影片當一段。
pub fn whole<'a>(source: &'a Path, info: &'a MediaInfo, width: u32, height: u32) -> Segment<'a> {
    Segment { source, info, start: 0.0, frames: ((info.duration * 30.0).round() as u64).max(1), width, height, sound: true, motion: None }
}
