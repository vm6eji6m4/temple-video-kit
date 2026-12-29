//! 框架：`vkit.exe` 旁邊的 `frameworks\<代號>.json`，沒有就用內建的那一份。只讀。
use crate::util::{fail, Fail, R};
use serde::Deserialize;

pub const IDS: [&str; 2] = ["class_review", "event_highlight"];

#[derive(Deserialize)]
pub struct Framework {
    pub id: String,
    pub name: String,
    pub total_range: [f64; 2],
    pub opening: Sample,
    pub ending: Sample,
    pub sections: Vec<Section>,
}

#[derive(Deserialize)]
pub struct Sample {
    pub seconds: f64,
    pub lines: Vec<String>,
}

#[derive(Deserialize)]
pub struct Section {
    pub section: String,
    pub what: Vec<String>,
    pub seconds: f64,
    pub optional: bool,
}

fn builtin(id: &str) -> &'static str {
    if id == "event_highlight" {
        include_str!("../frameworks/event_highlight.json")
    } else {
        include_str!("../frameworks/class_review.json")
    }
}

/// 外面那一份壞了就報錯，不悄悄改用內建的。
pub fn load(id: &str, warnings: &mut Vec<String>) -> R<Framework> {
    let exe = std::env::current_exe()?;
    let path = exe.parent().unwrap_or(&exe).join("frameworks").join(format!("{id}.json"));
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            warnings.push(format!("程式旁邊沒有 frameworks\\{id}.json，這次用內建的框架。"));
            builtin(id).to_string()
        }
        Err(e) => return fail(2, format!("讀不了框架檔 {}（{e}）", path.display())),
    };
    let found: Framework = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| Fail::new(2, format!("框架檔壞了：{}（第 {} 行：{e}）。修好或移走它再做。", path.display(), e.line())))?;
    if found.id != id || found.sections.is_empty() {
        return fail(2, format!("框架檔壞了：{}（id 要是 {id}，而且要有 sections）。修好或移走它再做。", path.display()));
    }
    Ok(found)
}
