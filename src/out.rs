//! 唯一會寫檔、建夾、改名、刪自己暫存檔的模組。
//! 原檔保護：每次寫之前重新解析目的資料夾，必須在工作夾裡、不在素材夾裡。
//! 從不開啟既有檔案來寫（更新紀錄檔＝寫新的 .part 再改名蓋過），避免寫穿連結。
use crate::util::{fail, Fail, R};
use crate::win;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

fn plain(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p
    }
}

/// 解析成真實路徑：捷徑夾、連結夾、大小寫、`..`、短檔名。還不存在的尾段原樣接上。
pub fn real_path(p: &Path) -> R<PathBuf> {
    let abs = std::path::absolute(p).map_err(|e| Fail::new(2, format!("看不懂這個路徑：{}（{e}）", p.display())))?;
    let mut cur = abs.as_path();
    let mut rest = Vec::new();
    loop {
        if cur.symlink_metadata().is_ok() {
            break;
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                cur = parent;
            }
            _ => break,
        }
    }
    let mut real = plain(cur.canonicalize().map_err(|e| Fail::new(2, format!("解析不了路徑：{}（{e}）", cur.display())))?);
    for name in rest.iter().rev() {
        real.push(name);
    }
    Ok(real)
}

fn parts(p: &Path) -> Vec<String> {
    p.components()
        .filter(|c| !matches!(c, Component::CurDir))
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase().trim_end_matches('\\').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// child 是 parent 本身或在它裡面（兩者都要先經過 real_path）。
pub fn within(child: &Path, parent: &Path) -> bool {
    let (c, p) = (parts(child), parts(parent));
    if c.len() >= p.len() && c[..p.len()] == p[..] {
        return true;
    }
    // UNC 別名（\\localhost\E$ 之類）解析後文字仍不同：一層層往上比檔案身分。
    win::identity(parent).is_some_and(|id| child.ancestors().any(|a| win::identity(a) == Some(id)))
}

/// 工作夾和素材夾不能相同、不能互相包含。回傳兩者的真實路徑。
pub fn check_overlap(source: &Path, work: &Path) -> R<(PathBuf, PathBuf)> {
    let (s, w) = (real_path(source)?, real_path(work)?);
    if within(&w, &s) {
        return fail(2, "工作夾不能放在素材夾裡面（也不能就是素材夾）。請換一個地方當工作夾。");
    }
    if within(&s, &w) {
        return fail(2, "素材夾不能放在工作夾裡面。請換一個地方當工作夾。");
    }
    Ok((s, w))
}

#[derive(Clone)]
pub struct Guard {
    pub work: PathBuf,
    source: Option<PathBuf>,
}

impl Guard {
    pub fn new(work: &Path, source: Option<&Path>) -> R<Guard> {
        Ok(Guard { work: real_path(work)?, source: source.map(real_path).transpose()? })
    }

    pub fn check_dir(&self, dir: &Path) -> R<PathBuf> {
        let real = real_path(dir)?;
        if let Some(s) = &self.source {
            if within(&real, s) {
                return fail(2, format!("停下來：「{}」實際上指到素材夾裡面，不能寫。請把這個連結夾移開。", dir.display()));
            }
        }
        if !within(&real, &self.work) {
            return fail(2, format!("停下來：「{}」實際上指到工作夾外面，不能寫。", dir.display()));
        }
        Ok(real)
    }

    /// 建工作夾本身（不存在才建；上層一併建）。
    pub fn create_work(&self) -> R<()> {
        if let Some(s) = &self.source {
            if within(&real_path(&self.work)?, s) {
                return fail(2, "工作夾不能放在素材夾裡面。");
            }
        }
        if let Some(parent) = self.work.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::create_dir(&self.work)?;
        Ok(())
    }

    /// 工作夾下的子資料夾，一層一層建，每層都檢查。
    pub fn dir(&self, rel: &str) -> R<PathBuf> {
        let mut cur = self.work.clone();
        for name in rel.split('/').filter(|s| !s.is_empty()) {
            self.check_dir(&cur)?;
            cur.push(name);
            if cur.symlink_metadata().is_err() {
                std::fs::create_dir(&cur)?;
            }
            self.check_dir(&cur)?;
        }
        Ok(cur)
    }

    /// 給 `dest` 一個還不存在的 .part 路徑（檢查過資料夾）。
    pub fn part(&self, dest: &Path) -> R<PathBuf> {
        let parent = dest.parent().ok_or_else(|| Fail::new(1, "目的地沒有上層資料夾"))?;
        self.check_dir(parent)?;
        let name = dest.file_name().ok_or_else(|| Fail::new(1, "目的地沒有檔名"))?.to_string_lossy().into_owned();
        for i in 0..1000 {
            let p = parent.join(format!("{name}.{}-{i}.part", std::process::id()));
            if p.symlink_metadata().is_err() {
                return Ok(p);
            }
        }
        fail(1, "找不到可用的暫存檔名")
    }

    /// .part 改成正式檔名，不覆蓋。
    pub fn finish(&self, part: &Path, dest: &Path) -> R<()> {
        self.check_dir(dest.parent().ok_or_else(|| Fail::new(1, "目的地沒有上層資料夾"))?)?;
        if dest.symlink_metadata().is_ok() {
            return fail(2, format!("檔案已經存在，不覆蓋：{}", dest.display()));
        }
        win::move_file(part, dest, false)?;
        Ok(())
    }

    /// 只刪自己這次行程建的 .part。
    pub fn discard(&self, part: &Path) -> R<()> {
        let name = part.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mine = name.ends_with(".part") && name.contains(&format!(".{}-", std::process::id()));
        if mine && part.symlink_metadata().is_ok() {
            self.check_dir(part.parent().ok_or_else(|| Fail::new(1, "暫存檔沒有上層資料夾"))?)?;
            std::fs::remove_file(part)?;
        }
        Ok(())
    }

    /// 把下載夾裡核對過的檔放到 `ffmpeg`：授權檔先放，bin 最後放，bin 出現就代表齊了。
    pub fn place_download(&self, temp: &Path, dir: &Path) -> R<()> {
        self.check_dir(temp)?;
        self.check_dir(dir)?;
        for name in ["LICENSE", "README.txt"] {
            let to = dir.join(name);
            if to.symlink_metadata().is_err() {
                win::move_file(&temp.join(name), &to, false)?;
            }
        }
        win::move_file(&temp.join("bin"), &dir.join("bin"), false)?;
        Ok(())
    }

    /// 清掉 get-ffmpeg 的下載夾：只刪自己會放進去的那幾個檔名，夾裡有別的東西就留著。
    pub fn clear_download(&self, temp: &Path) -> R<()> {
        if temp.symlink_metadata().is_err() {
            return Ok(());
        }
        self.check_dir(temp)?;
        for name in ["ffmpeg.zip", "bin/ffmpeg.exe", "bin/ffprobe.exe", "LICENSE", "README.txt"] {
            let p = temp.join(name);
            if p.symlink_metadata().is_ok() {
                self.check_dir(p.parent().ok_or_else(|| Fail::new(1, "暫存檔沒有上層資料夾"))?)?;
                std::fs::remove_file(&p)?;
            }
        }
        let bin = temp.join("bin");
        if bin.symlink_metadata().is_ok() {
            std::fs::remove_dir(&bin)?;
        }
        std::fs::remove_dir(temp)?;
        Ok(())
    }

    fn fill_part(&self, dest: &Path, bytes: &[u8]) -> R<PathBuf> {
        let part = self.part(dest)?;
        let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&part).and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        });
        if let Err(e) = written {
            self.discard(&part)?;
            return Err(e.into());
        }
        Ok(part)
    }

    /// 建新檔（不存在才建）。
    pub fn write_new(&self, dest: &Path, bytes: &[u8]) -> R<()> {
        let part = self.fill_part(dest, bytes)?;
        let result = self.finish(&part, dest);
        if result.is_err() {
            self.discard(&part)?;
        }
        result
    }

    /// 只給工具自己的紀錄檔（project.json、made.json、log.txt）用。
    pub fn replace_record(&self, name: &str, bytes: &[u8]) -> R<()> {
        if !["project.json", "made.json", "log.txt"].contains(&name) {
            return fail(1, "只有紀錄檔可以更新");
        }
        let dest = self.work.join(name);
        let part = self.fill_part(&dest, bytes)?;
        if let Err(e) = win::move_file(&part, &dest, true) {
            self.discard(&part)?;
            return Err(e.into());
        }
        Ok(())
    }
}
