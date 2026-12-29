//! 專案檔、掃描素材、點名、made.json、紀錄。
use crate::ff::{Check, Ff, MediaInfo, Readable};
use crate::out::{self, Guard};
use crate::util::{fail, now_text, Fail, Reply, R};
use crate::win;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

const BIG: u64 = 64 * 1024 * 1024;
const EDGE: u64 = 4 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone)]
pub struct FileRec {
    pub id: Option<String>,
    pub path: String,
    pub kind: String,
    pub size: u64,
    pub mtime: u64,
    pub hash: String,
    pub hash_kind: String,
    pub full_sha256: Option<String>,
    /// 完整雜湊是在修改時間已經變過之後才第一次算的：不能拿來保證原檔沒變。
    #[serde(default)]
    pub late_baseline: bool,
    pub bad: bool,
    pub info: Option<MediaInfo>,
    /// 整支解過一次的結果；原檔沒變（點名管）就一直有效。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readable: Option<Readable>,
}

#[derive(Serialize, Deserialize)]
pub struct Project {
    pub version: u32,
    pub title: String,
    pub created: String,
    pub backup: Option<String>,
    pub source: String,
    pub files: Vec<FileRec>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Made {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub command: String,
    pub time: String,
}

pub struct Scanned {
    pub rel: String,
    pub abs: PathBuf,
    pub size: u64,
    pub mtime: u64,
    pub attributes: u32,
}

pub fn scan(source: &Path, warnings: &mut Vec<String>) -> R<Vec<Scanned>> {
    let mut found = Vec::new();
    let mut stack = vec![(source.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|e| Fail::new(2, format!("讀不了資料夾：{}（{e}）", dir.display())))?;
        for entry in entries {
            let entry = entry?;
            let rel = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                stack.push((entry.path(), format!("{rel}/")));
                continue;
            }
            let mut meta = entry.metadata()?;
            if kind.is_symlink() {
                meta = match std::fs::metadata(entry.path()) {
                    Ok(m) if m.is_file() => m,
                    _ => {
                        warnings.push(format!("連結夾沒有進去看：{rel}"));
                        continue;
                    }
                };
            }
            found.push(Scanned { rel, abs: entry.path(), size: meta.len(), mtime: meta.last_write_time(), attributes: meta.file_attributes() });
        }
    }
    found.sort_by(|a, b| (a.rel.to_lowercase(), &a.rel).cmp(&(b.rel.to_lowercase(), &b.rel)));
    Ok(found)
}

pub fn kind_of(rel: &str) -> &'static str {
    let ext = Path::new(rel).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mov" | "m4v" | "mkv" | "avi" | "mts" | "m2ts" | "webm" | "3gp" => "video",
        "jpg" | "jpeg" | "png" | "heic" | "webp" => "photo",
        "wav" | "mp3" | "m4a" | "aac" | "flac" => "audio",
        _ => "other",
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn feed(h: &mut Sha256, f: &mut std::fs::File, mut left: u64) -> std::io::Result<()> {
    let mut buf = vec![0u8; 1 << 20];
    while left > 0 {
        let want = left.min(buf.len() as u64) as usize;
        let n = f.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        left -= n as u64;
    }
    Ok(())
}

pub fn sha_full(p: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    feed(&mut h, &mut f, u64::MAX)?;
    Ok(hex(&h.finalize()))
}

/// 64 MB 以下算完整 sha256；更大的算頭尾各 4 MB＋大小。
pub fn quick_hash(p: &Path, size: u64) -> std::io::Result<(String, String)> {
    if size <= BIG {
        return Ok((sha_full(p)?, "full".into()));
    }
    let mut f = std::fs::File::open(p)?;
    let mut h = Sha256::new();
    feed(&mut h, &mut f, EDGE)?;
    f.seek(SeekFrom::Start(size - EDGE))?;
    feed(&mut h, &mut f, EDGE)?;
    h.update(size.to_le_bytes());
    Ok((hex(&h.finalize()), "quick".into()))
}

/// 一次點名當下的狀態，用來做每個輸出後的快速點名。
pub struct Snapshot(Vec<(PathBuf, String, u64, u64)>);

impl Snapshot {
    pub fn quick_check(&self) -> R<()> {
        let mut bad = Vec::new();
        for (abs, rel, size, mtime) in &self.0 {
            match std::fs::metadata(abs) {
                Err(_) => bad.push(format!("原檔少了：{rel}")),
                Ok(m) if m.len() != *size => bad.push(format!("原檔大小變了：{rel}")),
                Ok(m) if m.last_write_time() != *mtime => bad.push(format!("原檔修改時間變了：{rel}")),
                Ok(_) => {}
            }
        }
        if bad.is_empty() {
            Ok(())
        } else {
            Err(Fail { code: 5, errors: bad })
        }
    }
}

/// 一個輸出檔的核對結果。
#[derive(Serialize)]
pub struct FileCheck {
    pub path: String,
    pub ok: bool,
    pub checks: Vec<Check>,
}

#[derive(Serialize)]
struct CheckReport<'a> {
    command: &'a str,
    time: String,
    ok: bool,
    files: &'a [FileCheck],
    warnings: Vec<String>,
}

pub struct Ctx {
    /// 這次執行核對過的輸出，和結果檔檔名裡的版本。
    pub checks: Vec<FileCheck>,
    pub check_tag: Option<String>,
    pub project: Project,
    pub guard: Guard,
    pub source: PathBuf,
    pub command: String,
    /// 使用者在指令列給的其他路徑；紀錄和報告裡要換掉。
    pub private: Vec<String>,
}

impl Ctx {
    pub fn open(work: &Path, command: &str) -> R<Ctx> {
        let file = work.join("project.json");
        if !work.is_dir() || !file.is_file() {
            return fail(2, format!("「{}」不是 vkit 的工作夾（找不到 project.json）。先用 vkit new 建一個。", work.display()));
        }
        let text = std::fs::read_to_string(&file)?;
        let project: Project = serde_json::from_str(&text).map_err(|e| Fail::new(2, format!("project.json 讀不懂：{e}")))?;
        let source = PathBuf::from(&project.source);
        let (source, _) = out::check_overlap(&source, work)?;
        let guard = Guard::new(work, Some(&source))?;
        Ok(Ctx { project, guard, source, command: command.to_string(), checks: Vec::new(), check_tag: None, private: Vec::new() })
    }

    /// 記一個輸出的核對結果。`error` 是沒走到核對、或核對沒過時的原因。
    pub fn note_file(&mut self, file: &Path, mut checks: Vec<Check>, error: Option<&Fail>) {
        if let Some(e) = error {
            if checks.iter().all(|c| c.ok) {
                checks.push(Check::new("做出這個檔", false, "成功", self.scrub(&e.errors.join("；"))));
            }
        }
        let path = file.strip_prefix(&self.guard.work).unwrap_or(file).to_string_lossy().replace('\\', "/");
        self.checks.push(FileCheck { path, ok: checks.iter().all(|c| c.ok), checks });
    }

    fn write_checks(&self, command: &str, ok: bool, warnings: Vec<String>) -> R<PathBuf> {
        let dir = self.guard.dir("8_檢查")?;
        let (y, mo, d, h, mi, s) = win::local_time();
        let tag = self.check_tag.as_deref().unwrap_or("all");
        let stem = format!("{command}_{tag}_{y:04}{mo:02}{d:02}_{h:02}{mi:02}{s:02}");
        let mut dest = dir.join(format!("{stem}.json"));
        let mut i = 1;
        while dest.symlink_metadata().is_ok() {
            i += 1;
            dest = dir.join(format!("{stem}_{i}.json"));
        }
        let report = CheckReport { command, time: now_text(), ok, files: &self.checks, warnings };
        self.guard.write_new(&dest, &serde_json::to_vec_pretty(&report)?)?;
        Ok(dest)
    }

    /// 寫檢查結果檔。寫不下時照樣回錯誤，並說結果沒存到。
    pub fn save_checks(&self, command: &str, result: R<Reply>) -> R<Reply> {
        let ok = matches!(&result, Ok(r) if r.code == 0) && self.checks.iter().all(|f| f.ok);
        let notes: Vec<String> = match &result {
            Ok(r) => r.warnings.iter().chain(&r.errors).map(|s| self.scrub(s)).collect(),
            Err(e) => e.errors.iter().map(|s| self.scrub(s)).collect(),
        };
        let written = self.write_checks(command, ok, notes);
        match (written, result) {
            (Ok(path), Ok(mut r)) => {
                if let Err(e) = self.record(&path) {
                    r.warnings.push(format!("檢查結果檔記不進 made.json：{}", e.errors.join("；")));
                }
                Ok(r)
            }
            (Ok(path), Err(mut e)) => {
                if let Err(more) = self.record(&path) {
                    e.errors.extend(more.errors);
                }
                Err(e)
            }
            (Err(w), Ok(mut r)) => {
                r.errors.push(format!("檢查結果沒存到：{}", w.errors.join("；")));
                r.code = w.code;
                Ok(r)
            }
            (Err(w), Err(mut e)) => {
                e.errors.push(format!("檢查結果沒存到：{}", w.errors.join("；")));
                Err(e)
            }
        }
    }

    pub fn set_readable(&mut self, path: &str, value: Readable) -> R<()> {
        if let Some(f) = self.project.files.iter_mut().find(|f| f.path == path) {
            f.readable = Some(value);
            self.save_project()?;
        }
        Ok(())
    }

    /// 這支實際讀得到第幾秒；沒量過就量一次記下來。
    pub fn readable(&mut self, ff: &Ff, path: &str) -> R<Readable> {
        let rec = self.project.files.iter().find(|f| f.path == path).ok_or_else(|| Fail::new(1, format!("project.json 沒有這支：{path}")))?;
        if let Some(r) = rec.readable {
            return Ok(r);
        }
        let has_audio = rec.info.as_ref().is_some_and(|i| i.has_audio);
        let value = ff.readable(&self.abs(rec), has_audio)?;
        self.set_readable(path, value)?;
        Ok(value)
    }

    pub fn abs(&self, f: &FileRec) -> PathBuf {
        self.source.join(f.path.replace('/', "\\"))
    }

    pub fn videos(&self) -> Vec<FileRec> {
        self.project.files.iter().filter(|f| f.kind == "video" && !f.bad).cloned().collect()
    }

    /// 所有照片（含讀不出來的）。
    pub fn photos(&self) -> Vec<FileRec> {
        self.project.files.iter().filter(|f| f.kind == "photo").cloned().collect()
    }

    pub fn bad_videos(&self) -> Vec<String> {
        self.project.files.iter().filter(|f| f.bad).map(|f| f.path.clone()).collect()
    }

    /// 點名。素材少了或內容變了回結束碼 5。只有時間變、多出新檔只提醒。
    pub fn roll_call(&mut self, full: bool, warnings: &mut Vec<String>) -> R<Snapshot> {
        let mut skipped = Vec::new();
        let now = if self.source.is_dir() { scan(&self.source, &mut skipped)? } else { Vec::new() };
        let mut bad = Vec::new();
        let mut snapshot = Vec::new();
        let mut updated = false;
        for i in 0..self.project.files.len() {
            let rec = self.project.files[i].clone();
            let Some(cur) = now.iter().find(|s| s.rel == rec.path) else {
                bad.push(format!("原檔少了：{}", rec.path));
                continue;
            };
            snapshot.push((cur.abs.clone(), rec.path.clone(), cur.size, cur.mtime));
            if cur.size != rec.size {
                bad.push(format!("原檔大小變了：{}", rec.path));
                continue;
            }
            let (hash, _) = quick_hash(&cur.abs, cur.size).map_err(|e| Fail::new(5, format!("原檔讀不了：{}（{e}）", rec.path)))?;
            let mut same = hash == rec.hash;
            let big = rec.hash_kind != "full";
            let touched = cur.mtime != rec.mtime;
            // 時間變了、又有完整雜湊可比：大檔也整支比。
            if same && (full || (big && touched && rec.full_sha256.is_some())) {
                let sha = if rec.hash_kind == "full" { hash } else { sha_full(&cur.abs)? };
                match &rec.full_sha256 {
                    Some(old) => same = *old == sha,
                    None => {
                        warnings.push(format!("第一次算這支的完整雜湊，之後才比得出中段變動；在這之前的變動查不出來：{}", rec.path));
                        self.project.files[i].full_sha256 = Some(sha);
                        self.project.files[i].late_baseline = touched;
                        updated = true;
                    }
                }
            }
            if !same {
                bad.push(format!("原檔內容變了：{}", rec.path));
            } else if touched && big && rec.full_sha256.is_none() {
                warnings.push(format!("修改時間變了；這支超過 64 MB，只比了頭尾各 4 MB，中間有沒有變不知道：{}", rec.path));
            } else if touched && rec.late_baseline {
                warnings.push(format!("修改時間變了；跟第一次算完整雜湊時一樣，但算之前時間就變過，更早的中段變動查不出來：{}", rec.path));
            } else if touched {
                warnings.push(format!("只有修改時間變了、內容一樣：{}", rec.path));
            }
        }
        for s in &now {
            if !self.project.files.iter().any(|f| f.path == s.rel) {
                warnings.push(format!("素材夾多了新檔（不在這個專案裡）：{}", s.rel));
            }
        }
        if !bad.is_empty() {
            return Err(Fail { code: 5, errors: bad });
        }
        if updated {
            self.save_project()?;
        }
        Ok(Snapshot(snapshot))
    }

    pub fn save_project(&self) -> R<()> {
        self.guard.replace_record("project.json", &serde_json::to_vec_pretty(&self.project)?)
    }

    pub fn made(&self) -> R<Vec<Made>> {
        let p = self.guard.work.join("made.json");
        if !p.is_file() {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&std::fs::read(p)?).map_err(|e| Fail::new(2, format!("made.json 讀不懂：{e}")))
    }

    /// 把工具剛建好的檔記進 made.json。
    pub fn record(&self, file: &Path) -> R<()> {
        let rel = file.strip_prefix(&self.guard.work).map_err(|_| Fail::new(1, "記錄的檔不在工作夾裡"))?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        let mut list = self.made()?;
        list.retain(|m| m.path != rel);
        list.push(Made { path: rel, size: file.metadata()?.len(), sha256: sha_full(file)?, command: self.command.clone(), time: now_text() });
        self.guard.replace_record("made.json", &serde_json::to_vec_pretty(&list)?)
    }

    /// 把路徑和素材檔名換成代號，給紀錄和問題報告用。
    pub fn scrub(&self, text: &str) -> String {
        let mut pairs: Vec<(String, &str)> = Vec::new();
        for (p, tag) in [(self.source.clone(), "<素材夾>"), (self.guard.work.clone(), "<工作夾>")] {
            let s = p.to_string_lossy().into_owned();
            pairs.push((s.replace('\\', "/"), tag));
            pairs.push((s, tag));
        }
        for f in &self.project.files {
            pairs.push((f.path.clone(), "<檔名>"));
            pairs.push((f.path.replace('/', "\\"), "<檔名>"));
            if let Some(name) = f.path.rsplit('/').next() {
                pairs.push((name.to_string(), "<檔名>"));
            }
        }
        for p in &self.private {
            pairs.push((p.clone(), "<指定的檔>"));
        }
        scrub_with(text, pairs)
    }

    pub fn log(&self, command: &str, code: i32, message: &str) -> R<()> {
        let p = self.guard.work.join("log.txt");
        let mut text = if p.is_file() { std::fs::read_to_string(&p)? } else { String::new() };
        let message = self.scrub(message).replace(['\r', '\n', '\t'], " ");
        text.push_str(&format!("{}\t{command}\t{code}\t{message}\r\n", now_text()));
        self.guard.replace_record("log.txt", text.as_bytes())
    }
}

/// 長的先換；使用者名稱和電腦名稱最後換。
pub fn scrub_with(text: &str, mut pairs: Vec<(String, &str)>) -> String {
    if let Ok(home) = std::env::var("USERPROFILE") {
        pairs.push((home, "<使用者>"));
    }
    pairs.retain(|p| p.0.len() > 2);
    pairs.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
    let mut s = text.to_string();
    for (from, to) in &pairs {
        s = s.replace(from.as_str(), to);
    }
    for (var, tag) in [("USERNAME", "<使用者>"), ("COMPUTERNAME", "<電腦>")] {
        if let Ok(v) = std::env::var(var) {
            if v.len() > 1 {
                s = s.replace(&v, tag);
            }
        }
    }
    s
}
