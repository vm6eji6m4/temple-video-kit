//! 錯誤型別、回覆型別、小工具。
use crate::win;
use serde_json::{Map, Value};

#[derive(Debug)]
pub struct Fail {
    pub code: i32,
    pub errors: Vec<String>,
}
impl Fail {
    pub fn new(code: i32, msg: impl Into<String>) -> Fail {
        Fail { code, errors: vec![msg.into()] }
    }
}
pub const DISK_FULL: &str = "磁碟空間不夠，寫到一半硬碟滿了。沒寫完的不算成品。請清出空間（或把工作夾換到別的硬碟），再做一次。";

/// ERROR_HANDLE_DISK_FULL、ERROR_DISK_FULL
pub fn is_disk_full(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(39) | Some(112))
}

impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Fail {
        if is_disk_full(&e) {
            Fail::new(3, format!("{DISK_FULL}（{e}）"))
        } else {
            Fail::new(1, format!("讀寫檔案失敗：{e}"))
        }
    }
}
impl From<serde_json::Error> for Fail {
    fn from(e: serde_json::Error) -> Fail {
        Fail::new(1, format!("JSON 處理失敗：{e}"))
    }
}
pub type R<T> = Result<T, Fail>;
pub fn fail<T>(code: i32, msg: impl Into<String>) -> R<T> {
    Err(Fail::new(code, msg))
}

#[derive(Default)]
pub struct Reply {
    pub code: i32,
    pub message: String,
    pub outputs: Vec<String>,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
    pub extra: Map<String, Value>,
}

pub fn now_text() -> String {
    let (y, mo, d, h, mi, s) = win::local_time();
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
}

/// 1970-01-01 起的天數（公曆）。
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn seconds_of(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> i64 {
    days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + s
}

/// 檔案裡的拍攝時間 → (當地時間文字, 當地鐘面的秒數)。
/// 有時區標示（Z 或 +08:00）的換成這台電腦的時區；沒有標示的照原樣；看不懂的照原樣、沒有秒數。
pub fn shot_local(raw: &str) -> (String, Option<i64>) {
    let unreadable = || (raw.to_string(), None);
    let number = |from: usize, to: usize| raw.get(from..to).filter(|s| s.bytes().all(|b| b.is_ascii_digit())).and_then(|s| s.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(s)) = (number(0, 4), number(5, 7), number(8, 10), number(11, 13), number(14, 16), number(17, 19)) else {
        return unreadable();
    };
    let clock_seconds = seconds_of(y, mo, d, h, mi, s);
    let zone = raw.get(19..).unwrap_or("").trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = if zone.is_empty() {
        return (raw.to_string(), Some(clock_seconds));
    } else if zone == "Z" {
        0
    } else {
        let sign = match zone.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return unreadable(),
        };
        let digits: String = zone[1..].chars().filter(|c| *c != ':').collect();
        match digits.parse::<i64>() {
            Ok(n) if digits.len() == 4 => sign * (n / 100 * 3600 + n % 100 * 60),
            _ => return unreadable(),
        }
    };
    match win::to_local(clock_seconds - offset) {
        Some((y, mo, d, h, mi, s)) => (
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}"),
            Some(seconds_of(y.into(), mo.into(), d.into(), h.into(), mi.into(), s.into())),
        ),
        None => unreadable(),
    }
}

pub fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0 + 0.0
}

/// 秒 → 00:12.4
pub fn clock(t: f64) -> String {
    let tenths = (t * 10.0).round() as u64;
    format!("{:02}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

pub fn even(x: f64) -> u32 {
    ((x / 2.0).round() as u32).max(1) * 2
}
