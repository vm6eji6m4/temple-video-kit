//! 照片：讀得開嗎、轉正後多大、拍攝時間、量畫面、像不像。只讀不寫。
use crate::ff::{color_chain, num, Ff, MediaInfo, PhotoSource};
use crate::project::Ctx;
use crate::util::{fail, shot_local, Fail, R};
use std::path::Path;

/// 看檔頭決定用哪一種讀法；副檔名不算數，認不出來就是壞檔。
fn demuxer(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpeg_pipe")
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png_pipe")
    } else if head.len() > 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("webp_pipe")
    } else if head.len() > 12 && &head[4..8] == b"ftyp" {
        Some("mov")
    } else {
        None
    }
}

/// 檔案裡 EXIF 的 DateTimeOriginal → `2030-01-02 09:10:00`；沒有就是沒有（不拿檔案時間代替）。
fn exif_time(bytes: &[u8]) -> Option<String> {
    // 同樣的字樣可能出現好幾次（HEIC 的項目清單裡就有一個 "Exif"），要一個一個試到讀得出來。
    // JPEG、HEIC 是 "Exif\0\0"；PNG、WebP 的區塊名稱後面直接接 TIFF（WebP 中間還有 4 位元組長度）。
    [(&b"Exif\0\0"[..], 0), (b"eXIf", 0), (b"EXIF", 4)].into_iter().find_map(|(key, skip)| {
        bytes.windows(key.len()).enumerate().filter(|(_, w)| *w == key).find_map(|(at, _)| tiff_time(bytes.get(at + key.len() + skip..)?))
    })
}

fn tiff_time(t: &[u8]) -> Option<String> {
    let little = match t.get(..4)? {
        b"II*\0" => true,
        b"MM\0*" => false,
        _ => return None,
    };
    let number = |at: usize, len: usize| -> Option<usize> {
        let b = t.get(at..at.checked_add(len)?)?;
        let fold = |v: usize, x: &u8| v << 8 | *x as usize;
        Some(if little { b.iter().rev().fold(0, fold) } else { b.iter().fold(0, fold) })
    };
    // 回傳那個標籤的那一筆從哪裡開始。
    let entry = |ifd: usize, tag: usize| (0..number(ifd, 2)?.min(512)).map(|i| ifd + 2 + i * 12).find(|&at| number(at, 2) == Some(tag));
    let sub = number(entry(number(4, 4)?, 0x8769)? + 8, 4)?;
    let at = number(entry(sub, 0x9003)? + 8, 4)?;
    let s = std::str::from_utf8(t.get(at..at.checked_add(19)?)?).ok()?;
    let digits = s.bytes().enumerate().all(|(i, c)| if matches!(i, 4 | 7 | 10 | 13 | 16) { c == b':' || c == b' ' } else { c.is_ascii_digit() });
    (digits && !s.starts_with("0000")).then(|| format!("{}-{}-{}", &s[..4], &s[5..7], &s[8..]))
}

/// 讀整張照片：解得開、而且解出來的大小跟檔頭寫的一樣才算。
pub fn probe(ff: &Ff, path: &Path) -> R<MediaInfo> {
    let bytes = std::fs::read(path)?;
    let demuxer = demuxer(&bytes).ok_or_else(|| Fail::new(1, "不是看得懂的照片格式"))?;
    let d = ff.probe_photo(path, demuxer)?;
    let mut map = "[0:v:0]".to_string();
    let mut header = None;
    let mut matrix = String::new();
    if let Some(v) = d["streams"].as_array().and_then(|a| a.iter().find(|s| s["codec_type"] == "video")) {
        header = num(&v["width"]).zip(num(&v["height"]));
        matrix = v["color_space"].as_str().unwrap_or("").to_string();
    }
    // HEIC 常常切成很多塊：要拼好的整張。
    if let Some(groups) = d["stream_groups"].as_array() {
        let grids: Vec<_> = groups.iter().filter(|g| g["type"] == "Tile Grid").collect();
        if let Some(g) = grids.iter().find(|g| g["disposition"]["default"] == 1).or(grids.first()) {
            map = format!("[0:g:{}]", g["index"].as_u64().unwrap_or(0));
            header = num(&g["components"][0]["width"]).zip(num(&g["components"][0]["height"]));
        }
    }
    if matrix.is_empty() || matrix == "gbr" || matrix == "unknown" {
        // JPEG 的慣例是 BT.601。
        matrix = "bt470bg".into();
    }
    let source = PhotoSource { demuxer: demuxer.into(), map };
    let (w, h) = ff.photo_size(path, &source)?;
    // 奇數邊長的照片解出來常少一兩個像素（4:2:0 要偶數）；少一整塊才是沒讀全。
    let close = |a: f64, b: u32| (a - f64::from(b)).abs() <= 2.0;
    match header {
        Some((a, b)) if (close(a, w) && close(b, h)) || (close(b, w) && close(a, h)) => {}
        Some((a, b)) => return fail(1, format!("讀不到整張照片（檔頭寫 {a}x{b}，實際只讀到 {w}x{h}）")),
        None => return fail(1, format!("讀不到整張照片（檔頭沒有寫大小，實際只讀到 {w}x{h}）")),
    }
    Ok(MediaInfo { duration: 0.0, width: w, height: h, matrix, shot_time: exif_time(&bytes), photo: Some(source), ..Default::default() })
}

/// 舊版建的工作夾裡，照片還沒讀過：這裡補讀；讀不出來的記成壞檔。
pub fn ensure(ctx: &mut Ctx, ff: &Ff) -> R<()> {
    let mut changed = false;
    for i in 0..ctx.project.files.len() {
        let f = &ctx.project.files[i];
        if f.kind != "photo" || f.bad || f.info.is_some() {
            continue;
        }
        let found = probe(ff, &ctx.abs(f));
        match found {
            Ok(info) => ctx.project.files[i].info = Some(info),
            Err(e) if e.code == 1 => ctx.project.files[i].bad = true,
            Err(e) => return Err(e),
        }
        changed = true;
    }
    if changed {
        ctx.save_project()?;
    }
    Ok(())
}

/// 量畫面用的大小（跟影片分析一樣）。
pub const WIDE: usize = 320;
pub const HIGH: usize = 180;

/// 照片 → 兩張疊在一起的 WIDE×HIGH 小圖（rgb24）：上面灰階、下面彩色。
/// 灰階轉法跟影片分析一樣，同一組門檻才能用。
pub fn frame(ff: &Ff, path: &Path, info: &MediaInfo) -> R<Vec<u8>> {
    let filter = format!("{},split[g][c];[g]format=gray,format=rgb24[top];[c]format=rgb24[bottom];[top][bottom]vstack", color_chain(info, WIDE as u32, HIGH as u32));
    let bytes = ff.photo_frame(path, info, &filter, "rgb24", "看照片", None)?;
    if bytes.len() != WIDE * HIGH * 6 {
        return fail(1, "照片讀不出畫面");
    }
    Ok(bytes)
}

/// 上面那張的灰階。
pub fn gray(frame: &[u8]) -> Vec<u8> {
    frame.chunks_exact(3).take(WIDE * HIGH).map(|p| p[0]).collect()
}

/// 比「像不像」用的三個量。
#[derive(Clone, Copy)]
pub struct Look {
    /// 9×8 灰階、左右相鄰比大小，64 位元。
    pub hash: u64,
    /// 64 對裡有幾對左右真的有差。
    pub changes: u32,
    /// 整張的平均顏色（紅、綠、藍）。
    pub color: [f64; 3],
}

/// 差不到半階算一樣亮，平的地方才不會靠雜訊分大小。
pub fn look(frame: &[u8]) -> Look {
    let gray = gray(frame);
    let cell = |x: usize, y: usize| -> f64 {
        let (x0, x1) = (x * WIDE / 9, (x + 1) * WIDE / 9);
        let (y0, y1) = (y * HIGH / 8, (y + 1) * HIGH / 8);
        let sum: u64 = (y0..y1).flat_map(|j| (x0..x1).map(move |i| (i, j))).map(|(i, j)| gray[j * WIDE + i] as u64).sum();
        sum as f64 / ((x1 - x0) * (y1 - y0)) as f64
    };
    let (mut hash, mut changes) = (0u64, 0);
    for y in 0..8 {
        for x in 0..8 {
            let step = cell(x, y) - cell(x + 1, y);
            hash = hash << 1 | u64::from(step > 0.5);
            changes += u32::from(step.abs() > 0.5);
        }
    }
    let mut sum = [0u64; 3];
    for p in frame[WIDE * HIGH * 3..].chunks_exact(3) {
        for (s, v) in sum.iter_mut().zip(p) {
            *s += u64::from(*v);
        }
    }
    Look { hash, changes, color: sum.map(|s| s as f64 / (WIDE * HIGH) as f64) }
}

/// 差 6 位元以內而且拍攝時間差 60 秒內（有一張沒時間就只看畫面、3 位元以內），
/// 平均顏色紅綠藍都差 25 以內。兩張都幾乎沒有左右明暗變化就不判。
pub fn similar(a: (Look, Option<&str>), b: (Look, Option<&str>)) -> bool {
    if a.0.changes < 6 && b.0.changes < 6 {
        return false;
    }
    if a.0.color.iter().zip(b.0.color).any(|(x, y)| (x - y).abs() > 25.0) {
        return false;
    }
    let differ = (a.0.hash ^ b.0.hash).count_ones();
    let at = |s: Option<&str>| s.and_then(|s| shot_local(s).1);
    match (at(a.1), at(b.1)) {
        (Some(x), Some(y)) => differ <= 6 && (x - y).abs() <= 60,
        _ => differ <= 3,
    }
}
