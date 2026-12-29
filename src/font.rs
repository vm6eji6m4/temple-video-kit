//! 讀字型檔（ttf、otf、ttc 的第一個）：有沒有這個字、這行字有多寬。只讀不寫。
use crate::util::{fail, Fail, R};
use std::path::Path;

pub struct Font {
    data: Vec<u8>,
    cmap: usize,
    format: u16,
    hmtx: usize,
    metrics: usize,
    units: f64,
}

impl Font {
    pub fn load(path: &Path) -> R<Font> {
        let data = std::fs::read(path).map_err(|e| Fail::new(2, format!("讀不了字型檔：{}（{e}）", path.display())))?;
        Self::parse(data).ok_or_else(|| Fail::new(2, format!("這不是看得懂的字型檔（ttf、ttc、otf）：{}", path.display())))
    }

    fn parse(data: Vec<u8>) -> Option<Font> {
        let base = if data.get(..4)? == b"ttcf" { u32_at(&data, 12)? as usize } else { 0 };
        let table = |tag: &[u8]| -> Option<usize> {
            (0..u16_at(&data, base + 4)? as usize).map(|i| base + 12 + i * 16).find(|&at| data.get(at..at + 4) == Some(tag)).and_then(|at| u32_at(&data, at + 8)).map(|x| x as usize)
        };
        let units = u16_at(&data, table(b"head")? + 18)? as f64;
        let metrics = u16_at(&data, table(b"hhea")? + 34)? as usize;
        let hmtx = table(b"hmtx")?;
        let cmap = table(b"cmap")?;
        // 挑涵蓋最廣的 Unicode 對照表：完整的（format 12）優先，再來基本的（format 4）。
        let mut best: Option<(u16, usize)> = None;
        for i in 0..u16_at(&data, cmap + 2)? as usize {
            let at = cmap + 4 + i * 8;
            let (platform, encoding) = (u16_at(&data, at)?, u16_at(&data, at + 2)?);
            if !(platform == 0 || (platform == 3 && (encoding == 1 || encoding == 10))) {
                continue;
            }
            let sub = cmap + u32_at(&data, at + 4)? as usize;
            let format = u16_at(&data, sub)?;
            if (format == 4 || format == 12) && best.is_none_or(|b| format > b.0) {
                best = Some((format, sub));
            }
        }
        let (format, cmap) = best?;
        (units > 0.0 && metrics > 0).then_some(Font { data, cmap, format, hmtx, metrics, units })
    }

    /// 0＝這個字型沒有這個字。
    fn glyph(&self, c: char) -> u32 {
        self.lookup(c as u32).unwrap_or(0)
    }

    fn lookup(&self, c: u32) -> Option<u32> {
        let (d, at) = (&self.data, self.cmap);
        if self.format == 12 {
            for i in 0..u32_at(d, at + 12)? as usize {
                let g = at + 16 + i * 12;
                let (start, end) = (u32_at(d, g)?, u32_at(d, g + 4)?);
                if c >= start && c <= end {
                    return Some(u32_at(d, g + 8)? + (c - start));
                }
            }
            return None;
        }
        let c = u16::try_from(c).ok()?;
        let n = u16_at(d, at + 6)? as usize;
        let i = (0..n / 2).find(|&i| u16_at(d, at + 14 + i * 2).is_some_and(|end| end >= c))?;
        let start = u16_at(d, at + 16 + n + i * 2)?;
        if c < start {
            return None;
        }
        let delta = u16_at(d, at + 16 + n * 2 + i * 2)?;
        let range_at = at + 16 + n * 3 + i * 2;
        let range = u16_at(d, range_at)? as usize;
        if range == 0 {
            return Some(c.wrapping_add(delta) as u32);
        }
        let glyph = u16_at(d, range_at + range + (c - start) as usize * 2)?;
        Some(if glyph == 0 { 0 } else { glyph.wrapping_add(delta) as u32 })
    }

    /// 字型裡沒有的字（空白、全形空白不算），照出現順序、不重複。
    pub fn missing(&self, text: &str) -> Vec<char> {
        let mut out = Vec::new();
        for c in text.chars().filter(|c| *c != ' ' && *c != '\u{3000}') {
            if self.glyph(c) == 0 && !out.contains(&c) {
                out.push(c);
            }
        }
        out
    }

    /// 這行字的寬度是字級的幾倍。
    pub fn width(&self, text: &str) -> f64 {
        let advance = |c: char| {
            let i = (self.glyph(c) as usize).min(self.metrics - 1);
            u16_at(&self.data, self.hmtx + i * 4).map_or(self.units, f64::from)
        };
        text.chars().map(advance).sum::<f64>() / self.units
    }
}

fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// 沒指定 font 時用的：微軟正黑體粗體。
pub fn default_path() -> R<std::path::PathBuf> {
    let Some(root) = std::env::var_os("SystemRoot") else { return fail(3, "找不到系統資料夾") };
    let fonts = std::path::PathBuf::from(root).join("Fonts");
    ["msjhbd.ttc", "msjh.ttc"].iter().map(|f| fonts.join(f)).find(|p| p.is_file()).ok_or_else(|| Fail::new(3, "找不到微軟正黑體，請在剪輯表用 font 指定字型檔"))
}
