//! 剪輯表：讀、檢查（所有錯一次列完）、存版本、範本。
use crate::card;
use crate::ff::Ff;
use crate::font::{self, Font};
use crate::framework;
use crate::media::Analysis;
use crate::photo;
use crate::project::{Ctx, FileRec};
use crate::util::{fail, round1, Fail, Reply, R};
use crate::{win, Args};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};
use std::path::PathBuf;

#[derive(Clone)]
pub struct Clip {
    pub src: String,
    /// 照片：start 是 0、end 是 seconds。
    pub start: f64,
    pub end: f64,
    pub section: String,
    pub why: String,
    pub subject: Option<String>,
    pub shot: Option<String>,
    pub sound: bool,
    pub text: String,
    /// 照片才有。
    pub motion: Option<String>,
    /// 使用者寫的接法（蓋掉預設）。
    pub join: Option<String>,
    pub join_seconds: Option<f64>,
    /// 跟前一段重疊幾格（算出來的，不存檔）。
    pub overlap: u64,
}

/// 照片寫 seconds、影片寫 in/out，其他欄位照原本的順序。
impl Serialize for Clip {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("src", &self.src)?;
        if self.motion.is_some() {
            m.serialize_entry("seconds", &self.end)?;
        } else {
            m.serialize_entry("in", &self.start)?;
            m.serialize_entry("out", &self.end)?;
        }
        m.serialize_entry("section", &self.section)?;
        m.serialize_entry("why", &self.why)?;
        for (k, v) in [("subject", &self.subject), ("shot", &self.shot)] {
            if let Some(v) = v {
                m.serialize_entry(k, v)?;
            }
        }
        m.serialize_entry("sound", &self.sound)?;
        m.serialize_entry("text", &self.text)?;
        for (k, v) in [("motion", &self.motion), ("join", &self.join)] {
            if let Some(v) = v {
                m.serialize_entry(k, v)?;
            }
        }
        if let Some(v) = self.join_seconds {
            m.serialize_entry("join_seconds", &v)?;
        }
        m.end()
    }
}

/// 片頭片尾在成品時間軸上當一段處理時用的 src（跟 V、P、A 編號不會撞）。
pub const OPENING: &str = "片頭";
pub const ENDING: &str = "片尾";

#[derive(Clone, Serialize)]
pub struct Card {
    pub seconds: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    pub lines: Vec<String>,
}

#[derive(Clone, Serialize)]
pub struct Music {
    /// 照使用者寫的樣子存（一個編號或一串）。
    pub src: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duck_db: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
}

impl Music {
    pub fn ids(&self) -> Vec<String> {
        match &self.src {
            Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            v => v.as_str().map(str::to_string).into_iter().collect(),
        }
    }
    pub fn duck(&self) -> f64 {
        self.duck_db.unwrap_or(15.0)
    }
    pub fn fade(&self) -> f64 {
        self.fade_out.unwrap_or(3.0)
    }
}

#[derive(Clone, Serialize)]
pub struct Plan {
    pub version: u32,
    pub framework: String,
    pub title: String,
    pub size: [u32; 2],
    pub fps: u32,
    pub fade_in: f64,
    pub fade_out: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub join_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section_join_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening: Option<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<Card>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_sections: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music: Option<Music>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font: Option<String>,
    /// 片尾跟最後一段重疊幾格（算出來的）。
    #[serde(skip)]
    pub ending_overlap: u64,
    pub clips: Vec<Clip>,
    pub missing: Vec<String>,
    /// `--first`：只做前幾格。
    #[serde(skip)]
    pub limit: Option<u64>,
}

impl Plan {
    /// 把片頭片尾當成頭尾兩段接上去；做畫面和聲音用。
    pub fn with_cards(&self) -> Plan {
        let mut all = self.clone();
        if let Some(c) = &self.opening {
            all.clips.insert(0, card_clip(OPENING, c.seconds, 0));
        }
        if let Some(c) = &self.ending {
            all.clips.push(card_clip(ENDING, c.seconds, self.ending_overlap));
        }
        all
    }

    pub fn font_path(&self) -> R<PathBuf> {
        match &self.font {
            Some(f) => Ok(PathBuf::from(f)),
            None => font::default_path(),
        }
    }

    /// 每一段在成品裡從第幾格開始。
    pub fn starts(&self) -> Vec<u64> {
        let mut at = 0u64;
        self.clips
            .iter()
            .map(|c| {
                let start = at.saturating_sub(c.overlap);
                at = start + c.frames();
                start
            })
            .collect()
    }

    /// 成品總格數：加起來減掉溶接重疊的部分。
    pub fn total_frames(&self) -> u64 {
        let whole: u64 = self.clips.iter().map(|c| c.frames()).sum::<u64>() - self.clips.iter().map(|c| c.overlap).sum::<u64>();
        self.limit.map_or(whole, |l| whole.min(l))
    }
}

fn card_clip(src: &str, seconds: f64, overlap: u64) -> Clip {
    Clip { src: src.into(), start: 0.0, end: seconds, section: src.into(), why: String::new(), subject: None, shot: None, sound: false, text: String::new(), motion: None, join: None, join_seconds: None, overlap }
}

impl Clip {
    pub fn is_card(&self) -> bool {
        self.src == OPENING || self.src == ENDING
    }

    pub fn frames(&self) -> u64 {
        ((self.end - self.start) * 30.0).round() as u64
    }
}

/// `12.5`、`"0:04"`、`"1:23.5"`、`"1:02:03"`
fn seconds(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return Some(n);
    }
    let parts: Vec<&str> = v.as_str()?.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0.0;
    for (i, p) in parts.iter().enumerate() {
        let ok = !p.is_empty() && p.chars().all(|c| c.is_ascii_digit() || c == '.');
        let n: f64 = p.parse().ok().filter(|_| ok)?;
        if i > 0 && n >= 60.0 {
            return None;
        }
        total = total * 60.0 + n;
    }
    Some(total)
}

fn strip_fence(text: &str) -> &str {
    let mut s = text.trim_start_matches('\u{feff}').trim();
    if s.starts_with("```") {
        s = s.split_once('\n').map_or("", |x| x.1).trim_end();
        s = s.strip_suffix("```").unwrap_or(s);
    }
    s.trim()
}

const TOP: [&str; 18] = ["version", "framework", "title", "size", "fps", "fade_in", "fade_out", "target_seconds", "clips", "missing", "join", "join_seconds", "section_join_seconds", "opening", "ending", "show_sections", "music", "font"];
const ROW: [&str; 13] = ["src", "in", "out", "section", "why", "subject", "shot", "sound", "text", "seconds", "motion", "join", "join_seconds"];
const FRAMEWORKS: [&str; 3] = ["single_program", "class_review", "event_highlight"];
const MOTIONS: [&str; 5] = ["in", "out", "left", "right", "none"];

fn join_field(map: &Map<String, Value>, place: &str, errors: &mut Vec<String>) -> Option<String> {
    match map.get("join")? {
        Value::String(s) if s == "cut" || s == "dissolve" => Some(s.clone()),
        v => {
            errors.push(format!("{place}欄 join：收到 {v}，只能寫 \"cut\" 或 \"dissolve\""));
            None
        }
    }
}

fn join_time(map: &Map<String, Value>, key: &str, place: &str, errors: &mut Vec<String>) -> Option<f64> {
    let v = map.get(key)?;
    let t = v.as_f64().filter(|x| (0.2..=3.0).contains(x));
    if t.is_none() {
        errors.push(format!("{place}欄 {key}：收到 {v}，應該是 0.2～3 的秒數"));
    }
    t
}

fn show(v: Option<&Value>) -> String {
    v.map_or("沒有寫".into(), Value::to_string)
}

fn text_field(map: &Map<String, Value>, key: &str, place: &str, required: bool, errors: &mut Vec<String>) -> String {
    match map.get(key) {
        None if !required => String::new(),
        Some(Value::String(s)) if !required || !s.trim().is_empty() => s.clone(),
        other => {
            errors.push(format!("{place}欄 {key}：收到 {}，應該是{}文字", show(other), if required { "不是空白的" } else { "" }));
            String::new()
        }
    }
}

/// 物件裡不認得的欄位都列出來。
fn object<'a>(v: &'a Value, place: &str, known: &[&str], errors: &mut Vec<String>) -> Option<&'a Map<String, Value>> {
    let Some(map) = v.as_object() else {
        errors.push(format!("{place}：收到 {v}，應該是 {{ ... }}"));
        return None;
    };
    for k in map.keys().filter(|k| !known.contains(&k.as_str())) {
        errors.push(format!("{place}欄 {k}：不認得的欄位，請拿掉"));
    }
    Some(map)
}

fn good_file<'a>(ctx: &'a Ctx, id: &str, kind: &str) -> Option<&'a FileRec> {
    ctx.project.files.iter().find(|f| f.id.as_deref() == Some(id) && f.kind == kind && !f.bad)
}

fn card_field(ctx: &Ctx, top: &Map<String, Value>, key: &str, place: &str, errors: &mut Vec<String>) -> Option<Card> {
    let map = object(top.get(key)?, place, &["seconds", "background", "lines"], errors)?;
    let seconds = map.get("seconds").and_then(Value::as_f64).filter(|x| (2.0..=15.0).contains(x));
    if seconds.is_none() {
        errors.push(format!("{place}欄 seconds：收到 {}，應該是 2～15 的秒數", show(map.get("seconds"))));
    }
    let background = match map.get("background") {
        None => None,
        Some(Value::String(s)) if good_file(ctx, s, "photo").is_some() => Some(s.clone()),
        Some(v) => {
            errors.push(format!("{place}欄 background：收到 {v}，應該是讀得開的照片編號（像 P001），或整欄不寫"));
            None
        }
    };
    let lines: Option<Vec<String>> = map.get("lines").and_then(Value::as_array).filter(|a| (1..=3).contains(&a.len())).and_then(|a| {
        a.iter().map(|x| x.as_str().filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control)).map(str::to_string)).collect()
    });
    if lines.is_none() {
        errors.push(format!("{place}欄 lines：收到 {}，應該是 1～3 行不是空白的文字（一行裡不能換行）", show(map.get("lines"))));
    }
    Some(Card { seconds: seconds?, background, lines: lines? })
}

fn music_field(ctx: &Ctx, top: &Map<String, Value>, errors: &mut Vec<String>) -> Option<Music> {
    let map = object(top.get("music")?, "配樂 music", &["src", "duck_db", "fade_out"], errors)?;
    let src = map.get("src").cloned().unwrap_or(Value::Null);
    let listed: Vec<&Value> = match &src {
        Value::Array(a) => a.iter().collect(),
        v => vec![v],
    };
    if listed.is_empty() || !listed.iter().all(|v| v.as_str().is_some_and(|s| good_file(ctx, s, "audio").is_some())) {
        errors.push(format!("配樂 music欄 src：收到 {}，應該是素材夾裡的錄音編號（像 A001），或一串編號", show(map.get("src"))));
    }
    let mut number = |key: &str, most: f64, want: &str| {
        let v = map.get(key)?;
        let n = v.as_f64().filter(|x| (0.0..=most).contains(x));
        if n.is_none() {
            errors.push(format!("配樂 music欄 {key}：收到 {v}，應該是{want}"));
        }
        n
    };
    let duck_db = number("duck_db", 30.0, " 0～30");
    let fade_out = number("fade_out", 3600.0, " 0 以上的秒數");
    Some(Music { src, duck_db, fade_out })
}

/// 片頭、片尾、段名要用的字：缺字、太長都在匯入時就擋下。
fn check_text(plan: &Plan, errors: &mut Vec<String>) {
    let sections = plan.show_sections == Some(true);
    if plan.opening.is_none() && plan.ending.is_none() && !sections {
        return;
    }
    let font = match plan.font_path().and_then(|p| Font::load(&p)) {
        Ok(f) => f,
        Err(e) => return errors.extend(e.errors),
    };
    let lack = |text: &str, place: &str, errors: &mut Vec<String>| {
        let missing = font.missing(text);
        if !missing.is_empty() {
            let list = missing.iter().map(char::to_string).collect::<Vec<_>>().join("、");
            errors.push(format!("{place}：字型裡沒有這些字：{list}（用 font 換一個字型，或改寫）"));
        }
        !missing.is_empty()
    };
    for (card, name) in [(&plan.opening, OPENING), (&plan.ending, ENDING)] {
        let Some(card) = card else { continue };
        let mut lacking = false;
        for (i, line) in card.lines.iter().enumerate() {
            lacking |= lack(line, &format!("{name}第 {} 行", i + 1), errors);
        }
        if !lacking {
            if let Err(e) = card::layout(&font, &card.lines, plan.size, name) {
                errors.extend(e.errors);
            }
        }
    }
    if sections {
        let mut seen: Vec<&str> = Vec::new();
        for c in &plan.clips {
            if !seen.contains(&c.section.as_str()) {
                seen.push(&c.section);
                if !lack(&c.section, &format!("段名「{}」", c.section), errors) {
                    if let Err(e) = card::check_title(&font, &c.section, plan.size) {
                        errors.extend(e.errors);
                    }
                }
            }
        }
    }
}

/// 回傳剪輯表和提醒；有任何錯就把全部錯誤一起回傳。
pub fn parse(ctx: &Ctx, text: &str) -> R<(Plan, Vec<String>)> {
    let value: Value = serde_json::from_str(strip_fence(text)).map_err(|e| Fail::new(2, format!("這不是看得懂的 JSON（第 {} 行第 {} 字附近）。請把整段剪輯表完整複製。", e.line(), e.column())))?;
    let Some(top) = value.as_object() else {
        return fail(2, "剪輯表最外層應該是 { ... }");
    };
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    for k in top.keys().filter(|k| !TOP.contains(&k.as_str())) {
        errors.push(format!("最外層欄 {k}：不認得的欄位，請拿掉"));
    }
    if top.get("version").and_then(Value::as_u64) != Some(1) {
        errors.push(format!("最外層欄 version：收到 {}，應該是 1", show(top.get("version"))));
    }
    let framework = top.get("framework").and_then(Value::as_str).filter(|f| FRAMEWORKS.contains(f)).unwrap_or("").to_string();
    if framework.is_empty() {
        errors.push(format!("最外層欄 framework：收到 {}，只認得 {}", show(top.get("framework")), FRAMEWORKS.join("、")));
    }
    let join = join_field(top, "最外層", &mut errors);
    let join_seconds = join_time(top, "join_seconds", "最外層", &mut errors);
    let section_join_seconds = join_time(top, "section_join_seconds", "最外層", &mut errors);
    let title = text_field(top, "title", "最外層", true, &mut errors);
    let mut size = [1920, 1080];
    if let Some(v) = top.get("size") {
        let allowed = [[1920, 1080], [1080, 1920], [1280, 720], [720, 1280]];
        match allowed.iter().find(|a| serde_json::json!(a) == *v) {
            Some(a) => size = *a,
            None => errors.push(format!("最外層欄 size：收到 {v}，只收 [1920,1080]、[1080,1920]、[1280,720]、[720,1280]")),
        }
    }
    if let Some(v) = top.get("fps") {
        if v.as_f64() != Some(30.0) {
            errors.push(format!("最外層欄 fps：收到 {v}，只能是 30"));
        }
    }
    let fade = |key: &str, default: f64, errors: &mut Vec<String>| match top.get(key) {
        None => default,
        Some(v) => v.as_f64().filter(|x| *x >= 0.0).unwrap_or_else(|| {
            errors.push(format!("最外層欄 {key}：收到 {v}，應該是 0 以上的秒數"));
            0.0
        }),
    };
    let fade_in = fade("fade_in", 0.5, &mut errors);
    let fade_out = fade("fade_out", 1.0, &mut errors);
    let target_seconds = top.get("target_seconds").and_then(|v| {
        let t = v.as_f64().filter(|x| *x > 0.0);
        if t.is_none() {
            errors.push(format!("最外層欄 target_seconds：收到 {v}，應該是大於 0 的秒數"));
        }
        t
    });
    let mut missing = Vec::new();
    match top.get("missing") {
        None => {}
        Some(Value::Array(a)) if a.iter().all(Value::is_string) => missing = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Some(v) => errors.push(format!("最外層欄 missing：收到 {v}，應該是文字清單")),
    }
    let empty = Vec::new();
    let rows = match top.get("clips") {
        Some(Value::Array(a)) if !a.is_empty() => a,
        other => {
            errors.push(format!("最外層欄 clips：收到 {}，至少要有一段", show(other)));
            &empty
        }
    };
    let opening = card_field(ctx, top, "opening", "片頭 opening", &mut errors);
    let ending = card_field(ctx, top, "ending", "片尾 ending", &mut errors);
    let show_sections = match top.get("show_sections") {
        None => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(v) => {
            errors.push(format!("最外層欄 show_sections：收到 {v}，應該是 true 或 false"));
            None
        }
    };
    let music = music_field(ctx, top, &mut errors);
    let font = match top.get("font") {
        None => None,
        Some(Value::String(s)) if !s.replace('/', "\\").starts_with(r"\\") && std::path::Path::new(s).is_absolute() && std::path::Path::new(s).is_file() && ["ttf", "ttc", "otf"].iter().any(|e| s.to_ascii_lowercase().ends_with(&format!(".{e}"))) => Some(s.clone()),
        Some(v) => {
            errors.push(format!("最外層欄 font：收到 {v}，應該是電腦裡字型檔的完整路徑（ttf、ttc、otf）"));
            None
        }
    };
    let mut clips: Vec<Clip> = Vec::new();
    for (n, row) in rows.iter().enumerate() {
        let place = format!("第 {} 列", n + 1);
        let Some(row) = row.as_object() else {
            errors.push(format!("{place}：收到 {row}，應該是 {{ ... }}"));
            continue;
        };
        for k in row.keys().filter(|k| !ROW.contains(&k.as_str())) {
            errors.push(format!("{place}欄 {k}：不認得的欄位，請拿掉"));
        }
        let src = text_field(row, "src", &place, true, &mut errors);
        let mut video: Option<&FileRec> = None;
        let mut picture = false;
        if !src.is_empty() {
            match ctx.project.files.iter().find(|f| f.id.as_deref() == Some(src.as_str())) {
                Some(f) => {
                    picture = f.kind == "photo";
                    if f.bad {
                        errors.push(format!("{place}欄 src：收到 {src}，這個檔是壞檔，換一個"));
                    } else if f.kind == "video" {
                        video = Some(f);
                    } else if !picture {
                        errors.push(format!("{place}欄 src：收到 {src}，它不是影片或照片（錄音不能當一段畫面）"));
                    }
                }
                None => errors.push(format!("{place}欄 src：收到 \"{src}\"，沒有這個編號。要寫像 V001、P001 的編號，不是檔名")),
            }
        }
        let time = |key: &str, errors: &mut Vec<String>| {
            let t = row.get(key).and_then(seconds).filter(|x| *x >= 0.0);
            if t.is_none() {
                errors.push(format!("{place}欄 {key}：收到 {}，應該是 0 以上的秒數，例如 95.5 或 \"1:35.5\"", show(row.get(key))));
            }
            t
        };
        let (start, end, motion) = if picture {
            if row.contains_key("in") || row.contains_key("out") {
                errors.push(format!("{place}：照片不寫 in、out，寫 seconds（1～15 秒）"));
            }
            let length = row.get("seconds").and_then(seconds).filter(|x| (1.0..=15.0).contains(x));
            if length.is_none() {
                errors.push(format!("{place}欄 seconds：收到 {}，照片要寫停幾秒，1～15", show(row.get("seconds"))));
            }
            let motion = match row.get("motion") {
                None => "in".to_string(),
                Some(Value::String(s)) if MOTIONS.contains(&s.as_str()) => s.clone(),
                Some(v) => {
                    errors.push(format!("{place}欄 motion：收到 {v}，只能寫 {}", MOTIONS.join("、")));
                    "in".to_string()
                }
            };
            (length.map(|_| 0.0), length, Some(motion))
        } else {
            if row.contains_key("seconds") {
                errors.push(format!("{place}欄 seconds：影片不寫 seconds，寫 in、out"));
            }
            if row.contains_key("motion") {
                errors.push(format!("{place}欄 motion：只有照片能寫"));
            }
            let start = time("in", &mut errors);
            let end = time("out", &mut errors);
            (start, end, None)
        };
        let row_join = join_field(row, &place, &mut errors);
        let row_join_seconds = join_time(row, "join_seconds", &place, &mut errors);
        if n == 0 && !top.contains_key("opening") && (row.contains_key("join") || row.contains_key("join_seconds")) {
            errors.push(format!("{place}欄 join：第一段前面沒有東西可以接，請拿掉"));
        }
        let section = text_field(row, "section", &place, true, &mut errors);
        let why = text_field(row, "why", &place, true, &mut errors);
        let subject = row.contains_key("subject").then(|| text_field(row, "subject", &place, false, &mut errors)).filter(|s| !s.trim().is_empty());
        let shot = match row.get("shot") {
            None => None,
            Some(Value::String(s)) if ["遠", "中", "近"].contains(&s.as_str()) => Some(s.clone()),
            Some(v) => {
                errors.push(format!("{place}欄 shot：收到 {v}，只能寫 \"遠\"、\"中\"、\"近\""));
                None
            }
        };
        let note = text_field(row, "text", &place, false, &mut errors);
        let sound = match row.get("sound") {
            None => !picture,
            Some(Value::Bool(true)) if picture => {
                errors.push(format!("{place}欄 sound：照片沒有聲音，請拿掉"));
                false
            }
            Some(Value::Bool(b)) => *b,
            Some(v) => {
                errors.push(format!("{place}欄 sound：收到 {v}，應該是 true 或 false"));
                true
            }
        };
        let (Some(start), Some(mut end)) = (start, end) else { continue };
        if end <= start {
            errors.push(format!("{place}欄 out：收到 {end}，結束要比開始（{start}）晚"));
            continue;
        }
        if let Some(info) = video.and_then(|v| v.info.as_ref()) {
            if end > info.duration + 0.05 {
                errors.push(format!("{place}欄 out：收到 {end}，超過片長，{src} 畫面只到第 {} 秒", round1(info.duration)));
                continue;
            }
            end = end.min(info.duration);
        }
        if end - start < 0.5 - 1e-9 {
            errors.push(format!("{place}欄 out：收到 {end}，這段只有 {:.2} 秒，每段至少 0.5 秒", end - start));
            continue;
        }
        if clips.iter().any(|c| c.src == src && start < c.end && c.start < end) {
            let what = if picture { "同一張照片" } else { "的同一段內容" };
            warnings.push(format!("{place}：{src} {what}用了兩次。"));
        }
        clips.push(Clip { src, start, end, section, why, subject, shot, sound, text: note, motion, join: row_join, join_seconds: row_join_seconds, overlap: 0 });
    }
    let mut ending_overlap = 0;
    if errors.is_empty() {
        let usual = join.clone().unwrap_or_else(|| if framework == "single_program" { "cut".into() } else { "dissolve".into() });
        // 片頭片尾先當成兩段接上，算完重疊再拿掉。
        let lead = usize::from(opening.is_some());
        if let Some(c) = &opening {
            clips.insert(0, card_clip(OPENING, c.seconds, 0));
        }
        if let Some(c) = &ending {
            clips.push(card_clip(ENDING, c.seconds, 0));
        }
        let place = |i: usize, c: &Clip| if c.is_card() { c.src.clone() } else { format!("第 {} 列", i + 1 - lead) };
        for i in 1..clips.len() {
            let new_section = clips[i].section != clips[i - 1].section || clips[i].is_card() || clips[i - 1].is_card();
            let label = place(i, &clips[i]);
            let c = &mut clips[i];
            let kind = c.join.clone().unwrap_or_else(|| usual.clone());
            if kind == "dissolve" {
                let default = if new_section { section_join_seconds.unwrap_or(1.2) } else { join_seconds.unwrap_or(0.8) };
                c.overlap = (c.join_seconds.unwrap_or(default) * 30.0).round() as u64;
            } else if c.join_seconds.is_some() {
                errors.push(format!("{label}欄 join_seconds：這裡是直接切（cut），要溶接請一起寫 \"join\": \"dissolve\""));
            }
        }
        // 每段要比前後重疊的部分長至少 0.5 秒。
        for (i, c) in clips.iter().enumerate() {
            let after = clips.get(i + 1).map_or(0, |n| n.overlap);
            let need = c.overlap + after + 15;
            if (c.overlap > 0 || after > 0) && c.frames() < need {
                errors.push(format!(
                    "{}：這段只有 {:.1} 秒，前後溶接要重疊 {:.1} 秒，至少要 {:.1} 秒，差 {:.1} 秒。請加長這段或把溶接改短。",
                    place(i, c), c.frames() as f64 / 30.0, (c.overlap + after) as f64 / 30.0, need as f64 / 30.0, (need - c.frames()) as f64 / 30.0
                ));
            }
        }
    }
    let seconds_of = |clips: &[Clip]| clips.iter().map(|c| c.frames().saturating_sub(c.overlap)).sum::<u64>() as f64 / 30.0;
    if errors.is_empty() {
        let total = seconds_of(&clips);
        if fade_in + fade_out > total {
            errors.push(format!("最外層欄 fade_in、fade_out：加起來 {} 秒，比總長 {total:.1} 秒還長", fade_in + fade_out));
        }
    }
    let total = seconds_of(&clips);
    let mut joins: Vec<u64> = clips.iter().skip(1).map(|c| c.overlap).collect();
    if errors.is_empty() {
        // 拿掉剛才接上的兩段。
        if ending.is_some() {
            ending_overlap = clips.pop().map_or(0, |c| c.overlap);
        }
        if opening.is_some() {
            clips.remove(0);
        }
    }
    let mut plan = Plan { version: 1, framework, title, size, fps: 30, fade_in, fade_out, target_seconds, join, join_seconds, section_join_seconds, opening, ending, show_sections, music, font, ending_overlap, clips, missing, limit: None };
    if errors.is_empty() {
        check_text(&plan, &mut errors);
    }
    if !errors.is_empty() {
        return Err(Fail { code: 2, errors });
    }
    let clips = std::mem::take(&mut plan.clips);
    if framework::IDS.contains(&plan.framework.as_str()) {
        let fw = framework::load(&plan.framework, &mut warnings)?;
        for s in fw.sections.iter().filter(|s| !s.optional && !clips.iter().any(|c| c.section == s.section)) {
            warnings.push(format!("框架「{}」不能省的段「{}」沒有出現。", fw.name, s.section));
        }
        let [least, most] = fw.total_range;
        if total < least - 1e-9 || total > most + 1e-9 {
            warnings.push(format!("總長 {total:.1} 秒，框架「{}」建議 {least}～{most} 秒。", fw.name));
        }
    }
    for (n, pair) in clips.windows(2).enumerate() {
        let (a, b) = (&pair[0], &pair[1]);
        if a.subject.is_some() && a.shot.is_some() && a.subject == b.subject && a.shot == b.shot {
            warnings.push(format!("第 {} 列和第 {} 列拍的東西和遠近都一樣，接起來會像跳了一下。", n + 1, n + 2));
        }
    }
    // 連著 8 張以上照片、遠近和動法都一樣。
    let mut run = 0;
    for (i, c) in clips.iter().enumerate() {
        let same = c.motion.is_some() && i > 0 && clips[i - 1].motion == c.motion && clips[i - 1].shot == c.shot;
        run = if same { run + 1 } else { usize::from(c.motion.is_some()) };
        if run == 8 {
            warnings.push(format!("第 {}～{} 列都是照片而且遠近、動法一樣，看起來會像照片輪播。換幾張的 motion 或穿插影片。", i - 6, i + 1));
        }
    }
    joins.sort_unstable();
    joins.dedup();
    if joins.len() > 4 {
        warnings.push(format!("整支用了 {} 種不同的接法（直接切、不同秒數的溶接），種類少一點看起來比較整齊。", joins.len()));
    }
    if let Some(target) = plan.target_seconds {
        if (total - target).abs() >= target * 0.1 - 1e-9 {
            warnings.push(format!("總長 {total:.1} 秒，跟想要的 {target} 秒差了 10% 以上。"));
        }
    }
    plan.clips = clips;
    Ok((plan, warnings))
}

fn plan_path(ctx: &Ctx, n: u32) -> PathBuf {
    ctx.guard.work.join("4_剪輯表").join(format!("剪輯表_v{n:02}.json"))
}

fn versions(ctx: &Ctx) -> R<Vec<u32>> {
    let dir = ctx.guard.work.join("4_剪輯表");
    let mut v = Vec::new();
    if dir.is_dir() {
        for e in std::fs::read_dir(dir)? {
            let name = e?.file_name().to_string_lossy().into_owned();
            if let Some(n) = name.strip_prefix("剪輯表_v").and_then(|s| s.strip_suffix(".json")).and_then(|s| s.parse().ok()) {
                v.push(n);
            }
        }
    }
    v.sort_unstable();
    Ok(v)
}

/// 逐段看原檔兩路各到哪裡：用到「畫面結束、只剩聲音」的地方就停（2）；聲音早結束只提醒。
pub fn check_streams(ctx: &mut Ctx, plan: &Plan, warnings: &mut Vec<String>) -> R<()> {
    let mut errors = Vec::new();
    let mut found: Option<Ff> = None;
    for (n, clip) in plan.clips.iter().enumerate().filter(|c| c.1.motion.is_none()) {
        let Some((path, info, cached)) = ctx.project.files.iter().find(|f| f.id.as_deref() == Some(clip.src.as_str())).and_then(|f| Some((f.path.clone(), f.info.clone()?, f.readable))) else { continue };
        let readable = match cached {
            Some(r) => r,
            None => {
                if found.is_none() {
                    found = Some(Ff::find(None)?);
                }
                let Some(ff) = found.as_ref() else { continue };
                ctx.readable(ff, &path)?
            }
        };
        if let Some(end) = readable.picture_end(info.duration).filter(|end| clip.end > end + 0.05) {
            errors.push(format!("第 {} 列欄 out：收到 {}，{}（{path}）畫面只到第 {end:.1} 秒，後面只剩聲音。請把 out 改小或換一支。", n + 1, clip.end, clip.src));
        } else if let Some(end) = readable.audio.filter(|a| clip.sound && clip.end > a + 0.1 && readable.short_at(info.duration, true).is_none()) {
            warnings.push(format!("第 {} 列：{}（{path}）聲音只到第 {end:.1} 秒，後面補靜音。", n + 1, clip.src));
        }
    }
    if !errors.is_empty() {
        return Err(Fail { code: 2, errors });
    }
    similar_photos(ctx, plan, found, warnings)
}

/// 看起來一樣的兩張都用了：提醒。分析過就用分析的結果，沒有就現在量。
fn similar_photos(ctx: &Ctx, plan: &Plan, mut found: Option<Ff>, warnings: &mut Vec<String>) -> R<()> {
    let mut used: Vec<(usize, &str)> = Vec::new();
    for (n, c) in plan.clips.iter().enumerate() {
        if c.motion.is_some() && !used.iter().any(|u| u.1 == c.src) {
            used.push((n + 1, &c.src));
        }
    }
    if used.len() < 2 {
        return Ok(());
    }
    let file = ctx.guard.work.join("3_分析").join("analysis.json");
    let analysis: Option<Analysis> = if file.is_file() { serde_json::from_slice(&std::fs::read(file)?).ok() } else { None };
    let mut keys = Vec::new();
    for (row, id) in used {
        let known = analysis.as_ref().and_then(|a| a.photos.iter().find(|p| p.id == id));
        let (look, time) = match known.and_then(|p| Some((p.look()?, p.shot_time.clone()))) {
            Some(k) => k,
            None => {
                let Some(f) = ctx.project.files.iter().find(|f| f.id.as_deref() == Some(id)) else { continue };
                let Some(info) = f.info.as_ref() else { continue };
                if found.is_none() {
                    found = Some(Ff::find(None)?);
                }
                let Some(ff) = found.as_ref() else { continue };
                (photo::look(&photo::frame(ff, &ctx.abs(f), info)?), info.shot_time.clone())
            }
        };
        keys.push((row, id, look, time));
    }
    for (i, a) in keys.iter().enumerate() {
        for b in &keys[i + 1..] {
            if photo::similar((a.2, a.3.as_deref()), (b.2, b.3.as_deref())) {
                warnings.push(format!("第 {} 列的 {} 和第 {} 列的 {} 看起來一樣（像連拍），挑一張就好。", a.0, a.1, b.0, b.1));
            }
        }
    }
    Ok(())
}

/// 舊版建的工作夾：剪輯表要用照片之前先補讀。
pub fn ready_photos(ctx: &mut Ctx) -> R<()> {
    if ctx.project.files.iter().any(|f| f.kind == "photo" && !f.bad && f.info.is_none()) {
        photo::ensure(ctx, &Ff::find(None)?)?;
    }
    Ok(())
}

/// 讀指定（或最新）版本，重新檢查一次。
pub fn load(ctx: &Ctx, wanted: Option<String>) -> R<(u32, Plan, Vec<String>)> {
    let n = match wanted {
        Some(w) => w.strip_prefix('v').unwrap_or(&w).parse::<u32>().map_err(|_| Fail::new(2, format!("--plan 要寫像 v01，收到 {w}")))?,
        None => *versions(ctx)?.last().ok_or_else(|| Fail::new(2, "還沒有剪輯表。先用 vkit plan --template 看範本，改好後用 --file 匯入。"))?,
    };
    let path = plan_path(ctx, n);
    if !path.is_file() {
        return fail(2, format!("沒有剪輯表 v{n:02}"));
    }
    let (plan, warnings) = parse(ctx, &std::fs::read_to_string(path)?)?;
    Ok((n, plan, warnings))
}

fn template(ctx: &Ctx, warnings: &mut Vec<String>) -> R<Plan> {
    let file = ctx.guard.work.join("3_分析").join("analysis.json");
    let analysis: Option<Analysis> = if file.is_file() {
        Some(serde_json::from_slice(&std::fs::read(file)?).map_err(|e| Fail::new(2, format!("analysis.json 讀不懂：{e}")))?)
    } else {
        warnings.push("還沒做分析（vkit analyze），範本先用整支。".into());
        None
    };
    let mut clips = Vec::new();
    for f in ctx.videos() {
        let (Some(id), Some(info)) = (f.id.clone(), f.info.as_ref()) else { continue };
        let found = analysis.as_ref().and_then(|a| a.videos.iter().find(|v| v.id == id));
        let length = f.readable.and_then(|r| r.picture_end(info.duration)).unwrap_or(info.duration);
        let (start, end) = found.map_or((0.0, length), |v| (v.suggest.start, v.suggest.end.min(length)));
        let end = (end * 100.0).floor() / 100.0;
        if end - start >= 0.5 {
            clips.push(Clip { src: id, start, end, section: "節目".into(), why: "建議範圍，請看過縮圖再改".into(), subject: None, shot: None, sound: true, text: String::new(), motion: None, join: None, join_seconds: None, overlap: 0 });
        }
    }
    Ok(Plan { version: 1, framework: "single_program".into(), title: ctx.project.title.clone(), size: [1920, 1080], fps: 30, fade_in: 0.5, fade_out: 1.0, target_seconds: None, join: None, join_seconds: None, section_join_seconds: None, opening: None, ending: None, show_sections: None, music: None, font: None, ending_overlap: 0, clips, missing: Vec::new(), limit: None })
}

/// 框架的段落說明，加一份還沒填段落的剪輯表。
fn framework_template(ctx: &Ctx, id: &str, warnings: &mut Vec<String>) -> R<(String, Plan)> {
    let fw = framework::load(id, warnings)?;
    let mut text = format!("框架「{}」（{id}）的段落：段名｜建議秒數｜拍什麼｜能不能省", fw.name);
    for s in &fw.sections {
        text.push_str(&format!("\n{}｜{} 秒｜{}｜{}", s.section, s.seconds, s.what.join("、"), if s.optional { "可以省" } else { "不能省" }));
    }
    let card = |c: &framework::Sample| Some(Card { seconds: c.seconds, background: None, lines: c.lines.clone() });
    let audio = ctx.project.files.iter().find(|f| f.kind == "audio" && !f.bad).and_then(|f| f.id.clone()).unwrap_or_else(|| "A001".into());
    let plan = Plan { version: 1, framework: id.into(), title: ctx.project.title.clone(), size: [1920, 1080], fps: 30, fade_in: 0.5, fade_out: 1.0, target_seconds: None, join: None, join_seconds: None, section_join_seconds: None, opening: card(&fw.opening), ending: card(&fw.ending), show_sections: Some(false), music: Some(Music { src: Value::String(audio), duck_db: Some(15.0), fade_out: Some(3.0) }), font: None, ending_overlap: 0, clips: Vec::new(), missing: Vec::new(), limit: None };
    Ok((text, plan))
}

pub fn run(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let (file, clipboard, want_template) = (a.path("--file"), a.has("--clipboard"), a.has("--template"));
    if [file.is_some(), clipboard, want_template].iter().filter(|x| **x).count() > 1 {
        return fail(2, "--file、--clipboard、--template 一次只能用一個");
    }
    let wanted = a.value("--framework");
    if let Some(id) = &wanted {
        if !want_template || !FRAMEWORKS.contains(&id.as_str()) {
            return fail(2, format!("--framework 要跟 --template 一起用，只認得 {}", FRAMEWORKS.join("、")));
        }
    }
    let mut r = Reply::default();
    if !want_template {
        ready_photos(ctx)?;
    }
    if want_template {
        r.message = "剪輯表範本（改好後存成檔案，用 vkit plan --file 匯入）".into();
        let plan = match wanted.filter(|id| framework::IDS.contains(&id.as_str())) {
            Some(id) => {
                let (text, plan) = framework_template(ctx, &id, &mut r.warnings)?;
                r.outputs.push(text);
                plan
            }
            None => template(ctx, &mut r.warnings)?,
        };
        let value = serde_json::to_value(&plan)?;
        r.outputs.push(serde_json::to_string_pretty(&value)?);
        r.extra.insert("template".into(), value);
    } else if file.is_some() || clipboard {
        let text = match file {
            Some(f) => std::fs::read_to_string(&f).map_err(|e| Fail::new(2, format!("讀不了剪輯表檔案：{}（{e}；要存成 UTF-8）", f.display())))?,
            None => win::clipboard_text().map_err(|e| Fail::new(2, e))?,
        };
        let (plan, mut warnings) = parse(ctx, &text)?;
        check_streams(ctx, &plan, &mut warnings)?;
        r.warnings = warnings;
        ctx.guard.dir("4_剪輯表")?;
        let n = versions(ctx)?.last().map_or(1, |n| n + 1);
        let dest = plan_path(ctx, n);
        ctx.guard.write_new(&dest, &serde_json::to_vec_pretty(&plan)?)?;
        ctx.record(&dest)?;
        r.message = format!("剪輯表存成 v{n:02}：{} 段。", plan.clips.len());
        r.outputs.push(dest.to_string_lossy().into_owned());
    } else {
        let all = versions(ctx)?;
        if all.is_empty() {
            r.message = "還沒有剪輯表。用 vkit plan --template 看範本。".into();
        } else {
            let (n, plan, mut warnings) = load(ctx, None)?;
            check_streams(ctx, &plan, &mut warnings)?;
            r.warnings = warnings;
            let total = plan.total_frames() as f64 / 30.0;
            r.message = format!("共 {} 版，最新 v{n:02}：{} 段、約 {total:.1} 秒。", all.len(), plan.clips.len());
            r.outputs = all.iter().map(|v| format!("v{v:02}")).collect();
        }
    }
    Ok(r)
}
