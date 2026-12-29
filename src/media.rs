//! proxy、sheet、analyze。
use crate::basic::{need_space, whole};
use crate::ff::{color_chain, fit, num, short_message, verdict, Check, Ff, MediaInfo, CAP_PROXY};
use crate::photo;
use crate::project::{Ctx, FileRec};
use crate::util::{clock, even, fail, round1, shot_local, Fail, Reply, R};
use crate::Args;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn info_of(f: &FileRec) -> R<&MediaInfo> {
    f.info.as_ref().ok_or_else(|| Fail::new(1, format!("project.json 缺這支的資料：{}", f.path)))
}
fn id_of(f: &FileRec) -> R<&str> {
    f.id.as_deref().ok_or_else(|| Fail::new(1, format!("project.json 缺編號：{}", f.path)))
}

/// 壞檔讓結果變成「部分有問題」。
/// `only_videos`：點名要看幾個檔時，沒點到的壞照片不算這次沒做完。
fn finish_partial(ctx: &Ctx, r: &mut Reply, only_videos: bool) {
    let skip: Vec<String> = if only_videos { ctx.photos().into_iter().filter(|f| f.bad).map(|f| f.path).collect() } else { Vec::new() };
    for p in ctx.bad_videos().into_iter().filter(|p| !skip.contains(p)) {
        r.errors.push(format!("壞檔，沒有處理：{p}"));
    }
    if !r.errors.is_empty() {
        r.code = 4;
    }
}

fn leftover_parts(dir: &Path, warnings: &mut Vec<String>) -> R<()> {
    let n = std::fs::read_dir(dir)?.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count();
    if n > 0 {
        warnings.push(format!("有 {n} 個上次中斷留下的 .part 暫存檔（在 {}），不會被當成成品，可以自己刪掉。", dir.display()));
    }
    Ok(())
}

fn proxy_size(i: &MediaInfo, short: u32) -> (u32, u32) {
    if i.height > i.width {
        (short, even(short as f64 * i.height as f64 / i.width as f64))
    } else {
        (even(short as f64 * i.width as f64 / i.height as f64), short)
    }
}

/// 轉檔的工作量：寬×高×幀率×秒數，HDR 再乘 2。
fn work(i: &MediaInfo, seconds: f64) -> f64 {
    let fps = if i.fps > 0.0 { i.fps } else { 30.0 };
    i.width as f64 * i.height as f64 * fps * seconds * if i.hdr { 2.0 } else { 1.0 }
}

/// 估出來的秒數 → 印成範圍：0.7～1.5 倍，下限捨去、上限進位。
fn estimate_text(seconds: f64) -> String {
    let high = (seconds * 1.5 / 60.0).ceil() as u64;
    if high <= 1 {
        return "全部不到 1 分鐘".into();
    }
    let low = ((seconds * 0.7 / 60.0).floor() as u64).max(1);
    format!("全部大約要 {low}～{high} 分鐘")
}

/// 同樣大小、幀率、HDR 的影片算一組，總長最長的 6 組各試 1 秒和 10 秒；其他組照工作量換算。回傳估計秒數。
fn estimate(ctx: &Ctx, ff: &Ff, todo: &[(&FileRec, PathBuf)], short: u32) -> R<f64> {
    let mut groups: Vec<(&FileRec, &Path, f64)> = Vec::new();
    for (f, dest) in todo {
        let i = info_of(f)?;
        let same = |o: &FileRec| o.info.as_ref().is_some_and(|x| (x.width, x.height, x.hdr, x.fps.round()) == (i.width, i.height, i.hdr, i.fps.round()));
        match groups.iter_mut().find(|g| same(g.0)) {
            Some(g) => {
                g.2 += i.duration;
                if i.duration > info_of(g.0)?.duration {
                    (g.0, g.1) = (f, dest);
                }
            }
            None => groups.push((f, dest, i.duration)),
        }
    }
    groups.sort_by(|a, b| b.2.total_cmp(&a.2));
    let (mut spent, mut tried_work, mut rest) = (0.0, 0.0, 0.0);
    for (n, (f, dest, seconds)) in groups.iter().enumerate() {
        let i = info_of(f)?;
        if n >= 6 {
            rest += work(i, *seconds);
            continue;
        }
        let (w, h) = proxy_size(i, short);
        let source = ctx.abs(f);
        let try_frames = |frames: u64| -> R<(f64, f64)> {
            let mut seg = whole(&source, i, w, h);
            seg.frames = seg.frames.min(frames);
            let part = ctx.guard.part(dest)?;
            let started = Instant::now();
            let result = ff.render(&seg, "veryfast", 23, CAP_PROXY, false, &part, None);
            ctx.guard.discard(&part)?;
            result?;
            Ok((started.elapsed().as_secs_f64(), seg.frames as f64 / 30.0))
        };
        // 試一短一長，相減去掉每次開頭的準備時間；量出來不合理時用長的那次。
        let (short_time, short_len) = try_frames(30)?;
        let (time, len) = try_frames(300)?;
        let whole_rate = time / len;
        let rate = if len > short_len + 1.0 { ((time - short_time) / (len - short_len)).clamp(whole_rate * 0.2, whole_rate) } else { whole_rate };
        spent += rate * seconds;
        tried_work += work(i, *seconds);
    }
    Ok(spent * (1.0 + rest / tried_work.max(1.0)))
}

/// `--ids V001,V003`：只留這幾支；沒寫就全部。
fn pick_ids(videos: &mut Vec<FileRec>, a: &Args) -> R<()> {
    if let Some(list) = a.value("--ids") {
        let ids: Vec<&str> = list.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let unknown: Vec<&str> = ids.iter().copied().filter(|i| !videos.iter().any(|v| v.id.as_deref() == Some(i))).collect();
        if ids.is_empty() || !unknown.is_empty() {
            return fail(2, format!("--ids 裡有不是可用影片的編號：{}", unknown.join(",")));
        }
        videos.retain(|v| v.id.as_deref().is_some_and(|i| ids.contains(&i)));
    }
    Ok(())
}

pub fn proxy(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let short = a.integer("--height", 240, 1080)?.unwrap_or(540);
    if short % 2 != 0 {
        return fail(2, "--height 要是偶數");
    }
    let mut videos = ctx.videos();
    pick_ids(&mut videos, a)?;
    let ff = Ff::find(a.threads()?)?;
    let dir = ctx.guard.dir("1_看片版")?;
    let mut r = Reply::default();
    let snapshot = ctx.roll_call(false, &mut r.warnings)?;
    leftover_parts(&dir, &mut r.warnings)?;
    let mut todo = Vec::new();
    let mut skipped = 0;
    for f in &videos {
        let dest = dir.join(format!("{}.mp4", id_of(f)?));
        if dest.exists() {
            let i = info_of(f)?;
            let (w, h) = proxy_size(i, short);
            // 已經有的要核對過才算數；只有大小不同（換過 --height）算提醒，其他沒過算失敗。
            let id = id_of(f)?;
            let mut checks = Vec::new();
            let checked = ff.inspect(&dest, whole(Path::new(""), i, w, h).frames, w, h).and_then(|list| {
                checks = list;
                if let Some(size) = checks.iter_mut().find(|c| c.name == "大小" && !c.ok) {
                    size.ok = true;
                    size.want = "沿用原本的大小".into();
                    r.warnings.push(format!("{id} 原本的看片版大小跟這次要的不一樣。"));
                }
                verdict(&checks)
            });
            ctx.note_file(&dest, checks, checked.as_ref().err());
            match checked {
                Ok(()) => r.warnings.push(format!("{id} 已經有看片版，跳過。")),
                Err(e) => r.errors.push(format!("{id} 已經有的看片版不對，沒有覆蓋：{}", e.errors.join("；"))),
            }
            skipped += 1;
            if let Some(end) = ctx.readable(&ff, &f.path)?.short_at(i.duration, true) {
                r.errors.push(format!("{id}（{}）{}。", f.path, short_message(end)));
            }
        } else {
            todo.push((f, dest));
        }
    }
    let total: f64 = todo.iter().map(|(f, _)| f.info.as_ref().map_or(0.0, |i| i.duration)).sum();
    need_space(&ctx.guard.work, (total * 600_000.0) as u64)?;
    if !todo.is_empty() {
        let text = format!("先試做幾小段，{}。", estimate_text(estimate(ctx, &ff, &todo, short)?));
        eprintln!("{text}");
        r.extra.insert("estimate".into(), text.into());
    }
    let mut made = 0;
    for (f, dest) in &todo {
        let i = info_of(f)?;
        let (w, h) = proxy_size(i, short);
        eprintln!("看片版 {}…", id_of(f)?);
        let source = ctx.abs(f);
        let mut checks = Vec::new();
        // 之前量過讀不完的，不用再轉一次。
        let known = ctx.project.files.iter().find(|x| x.path == f.path).and_then(|x| x.readable).and_then(|x| x.short_at(i.duration, true));
        let mut measured = None;
        let made_it = match known {
            Some(end) => fail(1, short_message(end)),
            None => ff.render_to(&ctx.guard, &whole(&source, i, w, h), "veryfast", 23, CAP_PROXY, dest, &mut checks, Some(&mut measured)),
        };
        ctx.note_file(dest, checks, made_it.as_ref().err());
        if let Some(m) = measured {
            ctx.set_readable(&f.path, m)?;
        }
        match made_it {
            Ok(()) => {
                ctx.record(dest)?;
                r.outputs.push(dest.to_string_lossy().into_owned());
                made += 1;
            }
            Err(e) if e.code == 2 || e.code == 3 => return Err(e),
            Err(e) => r.errors.push(format!("{}（{}）做不出看片版：{}", id_of(f)?, f.path, e.errors.join("；"))),
        }
        snapshot.quick_check()?;
    }
    ctx.roll_call(false, &mut Vec::new())?;
    r.message = format!("看片版：新做 {made} 支，跳過 {skipped} 支。");
    r.warnings.extend(ff.note());
    finish_partial(ctx, &mut r, false);
    Ok(r)
}

const CELL_W: usize = 320;
const CELL_H: usize = 180;
const GRAY: u8 = 64;

/// sheet 的 `--ids`：影片、照片混著寫都行。
fn pick_both(videos: &mut Vec<FileRec>, photos: &mut Vec<FileRec>, a: &Args) -> R<()> {
    if let Some(list) = a.value("--ids") {
        let ids: Vec<&str> = list.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        let known = |i: &str| videos.iter().chain(photos.iter()).any(|f| f.id.as_deref() == Some(i));
        let unknown: Vec<&str> = ids.iter().copied().filter(|i| !known(i)).collect();
        if ids.is_empty() || !unknown.is_empty() {
            return fail(2, format!("--ids 裡有不是可用影片或照片的編號：{}", unknown.join(",")));
        }
        for list in [videos, photos] {
            list.retain(|v| v.id.as_deref().is_some_and(|i| ids.contains(&i)));
        }
    }
    Ok(())
}

/// `from`～`to` 之間的抽樣時間點。格數不超過那一段的影片格數，也不超過最後一格。
fn sample_points(i: &MediaInfo, from: f64, to: f64, per: usize) -> Vec<f64> {
    let fps = if i.fps > 0.0 { i.fps } else { 30.0 };
    let span = (to - from).max(0.0);
    let count = ((span * fps).round() as usize).clamp(1, per);
    let last = (i.duration - 1.0 / fps - 0.001).max(0.0);
    (0..count).map(|k| (from + (k as f64 + 0.5) * span / count as f64).min(last)).collect()
}

/// JPEG 的寬高（讀 SOF 區段）；不是完整的 JPEG 回 None。
fn jpeg_size(b: &[u8]) -> Option<(usize, usize)> {
    if !b.starts_with(&[0xFF, 0xD8]) || !b.ends_with(&[0xFF, 0xD9]) {
        return None;
    }
    let mut at = 2;
    while at + 9 < b.len() && b[at] == 0xFF {
        if matches!(b[at + 1], 0xC0..=0xC2) {
            let number = |i: usize| (b[i] as usize) << 8 | b[i + 1] as usize;
            return Some((number(at + 7), number(at + 5)));
        }
        at += 2 + ((b[at + 2] as usize) << 8 | b[at + 3] as usize);
    }
    None
}

fn font() -> R<(PathBuf, &'static str)> {
    let root = std::env::var_os("SystemRoot").ok_or_else(|| Fail::new(3, "找不到系統資料夾"))?;
    let dir = PathBuf::from(root).join("Fonts");
    ["consola.ttf", "arial.ttf", "segoeui.ttf"].iter().find(|f| dir.join(f).is_file()).map(|f| (dir.clone(), *f)).ok_or_else(|| Fail::new(3, "找不到可以寫字的字型"))
}

/// 抽一格，回傳 320x180 的 rgb24。
fn grab(ff: &Ff, source: &Path, info: &MediaInfo, at: f64, label: &str) -> R<Vec<u8>> {
    // 「片頭」「片尾」這種中文標籤要用有中文的字型。
    let (dir, font) = if label.is_ascii() { font()? } else { cjk_font()? };
    let (fw, fh) = fit(info, CELL_W as u32, CELL_H as u32);
    let vf = format!(
        "{},pad={CELL_W}:{CELL_H}:(ow-iw)/2:(oh-ih)/2:black,format=rgb24,drawtext=fontfile={font}:expansion=none:text='{}':x=6:y=h-24:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.6:boxborderw=3",
        color_chain(info, fw, fh),
        label.replace(':', "\\:")
    );
    let mut c = ff.command();
    c.current_dir(dir);
    c.args(["-ss", &format!("{at:.3}")]);
    ff.input(&mut c, source);
    c.args(["-an", "-frames:v", "1", "-vf", &vf, "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"]);
    let (bytes, _) = ff.run_full(c, "抽縮圖")?;
    if bytes.len() != CELL_W * CELL_H * 3 {
        return fail(1, format!("這一格抽不出來（{label}）"));
    }
    Ok(bytes)
}

/// 把一格貼到畫布的 (x, y)。
fn place(canvas: &mut [u8], width: usize, cell: &[u8], x: usize, y: usize) {
    for line in 0..CELL_H {
        let from = line * CELL_W * 3;
        let to = ((y + line) * width + x) * 3;
        canvas[to..to + CELL_W * 3].copy_from_slice(&cell[from..from + CELL_W * 3]);
    }
}

/// 畫布 → JPEG，附「寬高」核對。
fn to_jpeg(ff: &Ff, canvas: Vec<u8>, width: usize, height: usize) -> R<(Vec<u8>, Check)> {
    let mut c = ff.command();
    c.args(["-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &format!("{width}x{height}"), "-i", "pipe:0"]);
    c.args(["-frames:v", "1", "-vf", "scale=out_range=pc,format=yuvj420p", "-q:v", "3", "-c:v", "mjpeg", "-f", "image2pipe", "pipe:1"]);
    let jpg = ff.filter_bytes(c, canvas, "拼總表")?;
    let found = jpeg_size(&jpg);
    let check = Check::new("寬高", found == Some((width, height)), format!("{width}x{height}"), found.map_or("讀不出".into(), |(w, h)| format!("{w}x{h}")));
    Ok((jpg, check))
}

/// 預覽縮圖要抽哪幾格：每一段取中間（避開溶接），不到 24 格再平均補到 24，照時間排。
/// `spans`：每一段沒有在溶接的那一截（起、迄秒）和用的編號。
fn thumbnail_points<'a>(spans: &'a [(f64, f64, String)], duration: f64) -> Vec<(f64, &'a str)> {
    const LEAST: usize = 24;
    let mut points: Vec<(f64, &str)> = spans.iter().map(|s| ((s.0 + s.1.max(s.0)) / 2.0, s.2.as_str())).collect();
    let more = LEAST.saturating_sub(points.len());
    for k in 0..more {
        let at = duration * (k as f64 + 0.5) / more as f64;
        // 落在溶接裡就挪到下一段乾淨的開頭。
        if let Some(s) = spans.iter().find(|s| at < s.1).or(spans.last()) {
            points.push((at.max(s.0), s.2.as_str()));
        }
    }
    points.sort_by(|a, b| a.0.total_cmp(&b.0));
    points
}

/// 預覽的縮圖：每列 6 格，一張最多 60 格；第二張起檔名加 _2、_3。
pub fn preview_sheet(ctx: &mut Ctx, ff: &Ff, video: &Path, dest: &Path, spans: &[(f64, f64, String)], outputs: &mut Vec<String>) -> R<()> {
    const COLS: usize = 6;
    const PER_SHEET: usize = 60;
    let info = ff.probe(video)?;
    let points = thumbnail_points(spans, info.duration);
    let stem = dest.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for (n, cells) in points.chunks(PER_SHEET).enumerate() {
        let dest = if n == 0 { dest.to_path_buf() } else { dest.with_file_name(format!("{stem}_{}.jpg", n + 1)) };
        let mut checks = Vec::new();
        let made = (|| -> R<()> {
            let (width, height) = (COLS * CELL_W, cells.len().div_ceil(COLS) * CELL_H);
            let mut canvas = vec![GRAY; width * height * 3];
            for (k, (at, id)) in cells.iter().enumerate() {
                let cell = grab(ff, video, &info, *at, &format!("{}  {id}", clock(*at)))?;
                place(&mut canvas, width, &cell, (k % COLS) * CELL_W, (k / COLS) * CELL_H);
            }
            checks.push(Check::new("抽出格數", true, cells.len(), cells.len()));
            let (jpg, size) = to_jpeg(ff, canvas, width, height)?;
            let ok = size.ok;
            checks.push(size);
            if !ok {
                return fail(1, "做出來的圖大小不對，沒有存");
            }
            ctx.guard.write_new(&dest, &jpg)
        })();
        ctx.note_file(&dest, checks, made.as_ref().err());
        made?;
        ctx.record(&dest)?;
        outputs.push(dest.to_string_lossy().into_owned());
    }
    Ok(())
}

const PHOTO_COLS: usize = 8;
const PHOTO_PER_SHEET: usize = 64;

fn cjk_font() -> R<(PathBuf, &'static str)> {
    let root = std::env::var_os("SystemRoot").ok_or_else(|| Fail::new(3, "找不到系統資料夾"))?;
    let dir = PathBuf::from(root).join("Fonts");
    ["msjh.ttc", "mingliu.ttc"].iter().find(|f| dir.join(f).is_file()).map(|f| (dir.clone(), *f)).ok_or_else(|| Fail::new(3, "找不到可以寫中文的字型"))
}

fn photo_time(f: &FileRec) -> Option<&str> {
    f.info.as_ref()?.shot_time.as_deref()
}

/// 一格照片總表；讀不出來的回 Err。
fn photo_cell(ff: &Ff, path: &Path, info: &MediaInfo, label: &str) -> R<Vec<u8>> {
    let (dir, font) = font()?;
    let (fw, fh) = fit(info, CELL_W as u32, CELL_H as u32);
    let filter = format!(
        "{},pad={CELL_W}:{CELL_H}:(ow-iw)/2:(oh-ih)/2:black,format=rgb24,drawtext=fontfile={font}:expansion=none:text='{}':x=6:y=6:fontsize=18:fontcolor=white:box=1:boxcolor=black@0.6:boxborderw=3",
        color_chain(info, fw, fh),
        label.replace(':', "\\:")
    );
    let bytes = ff.photo_frame(path, info, &filter, "rgb24", "抽照片縮圖", Some(&dir))?;
    if bytes.len() != CELL_W * CELL_H * 3 {
        return fail(1, format!("這一格抽不出來（{label}）"));
    }
    Ok(bytes)
}

/// 讀不出來的照片：灰底寫「讀不出」。
fn unreadable_cell(ff: &Ff, id: &str) -> R<Vec<u8>> {
    let (dir, font) = cjk_font()?;
    let mut c = ff.command();
    c.current_dir(dir);
    let filter = format!("drawtext=fontfile={font}:expansion=none:text='{id} 讀不出':x=(w-text_w)/2:y=(h-text_h)/2:fontsize=22:fontcolor=white,format=rgb24");
    c.args(["-f", "lavfi", "-i", &format!("color=c=0x606060:s={CELL_W}x{CELL_H}"), "-vf", &filter, "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"]);
    let (bytes, _) = ff.run_full(c, "寫讀不出的格子")?;
    if bytes.len() != CELL_W * CELL_H * 3 {
        return fail(1, "寫不出「讀不出」那一格");
    }
    Ok(bytes)
}

/// 做好的圖：核對大小、存檔、記錄。已經有的跳過。`make` 回傳 (JPEG, 核對)。
fn save_sheet(ctx: &mut Ctx, r: &mut Reply, dest: &Path, make: impl FnOnce(&mut Reply) -> R<(Vec<u8>, Vec<Check>)>) -> R<()> {
    let name = dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if dest.exists() {
        r.warnings.push(format!("{name} 已經有了，跳過。"));
        let found = jpeg_size(&std::fs::read(dest)?);
        let check = Check::new("讀得出寬高（原本就有，跳過）", found.is_some(), "讀得出", found.map_or("讀不出".into(), |(w, h)| format!("{w}x{h}")));
        let ok = check.ok;
        ctx.note_file(dest, vec![check], None);
        if !ok {
            r.errors.push(format!("{name} 原本就有，但是讀不出來。請改名或移走再做。"));
        }
        return Ok(());
    }
    let (jpg, checks) = make(r)?;
    let written = match checks.iter().all(|c| c.ok) {
        true => ctx.guard.write_new(dest, &jpg),
        false => fail(1, format!("{name} 做出來的不對，沒有存。")),
    };
    ctx.note_file(dest, checks, written.as_ref().err());
    written?;
    ctx.record(dest)?;
    r.outputs.push(dest.to_string_lossy().into_owned());
    Ok(())
}

/// 照片總表（沒寫 --ids）或一張一張細看（有寫 --ids）。
fn photo_sheets(ctx: &mut Ctx, ff: &Ff, r: &mut Reply, dir: &Path, mut photos: Vec<FileRec>, close: bool) -> R<()> {
    // 照拍攝時間排；沒時間的排最後、照編號。
    photos.sort_by(|a, b| {
        let key = |f: &FileRec| (photo_time(f).is_none(), photo_time(f).map(str::to_string), f.id.clone());
        key(a).cmp(&key(b))
    });
    if close {
        for f in &photos {
            let id = id_of(f)?;
            let dest = dir.join(format!("細看_照片_{id}.jpg"));
            let source = ctx.abs(f);
            let Some(info) = f.info.as_ref().filter(|_| !f.bad) else {
                r.errors.push(format!("{id}（{}）是壞檔，看不了。", f.path));
                continue;
            };
            eprintln!("細看照片 {id}…");
            let (w, h) = fit(info, 1600, 1600);
            let filter = format!("{},format=rgb24", color_chain(info, w, h));
            let made = save_sheet(ctx, r, &dest, |_| {
                let pixels = ff.photo_frame(&source, info, &filter, "rgb24", "放大照片", None)?;
                let (jpg, check) = to_jpeg(ff, pixels, w as usize, h as usize)?;
                Ok((jpg, vec![check]))
            });
            match made {
                Err(e) if e.code == 1 => r.errors.push(format!("{id}（{}）讀不出：{}", f.path, e.errors.join("；"))),
                other => other?,
            }
        }
        return Ok(());
    }
    for (n, group) in photos.chunks(PHOTO_PER_SHEET).enumerate() {
        let dest = dir.join(format!("照片總表_{:02}.jpg", n + 1));
        let (width, height) = (PHOTO_COLS * CELL_W, group.len().div_ceil(PHOTO_COLS) * CELL_H);
        let sources: Vec<PathBuf> = group.iter().map(|f| ctx.abs(f)).collect();
        save_sheet(ctx, r, &dest, |r| {
            let mut canvas = vec![GRAY; width * height * 3];
            for (k, (f, source)) in group.iter().zip(&sources).enumerate() {
                let id = id_of(f)?;
                eprintln!("照片縮圖 {id}…");
                let label = match photo_time(f).and_then(|t| t.get(11..16)) {
                    Some(t) => format!("{id}  {t}"),
                    None => id.to_string(),
                };
                let cell = match f.info.as_ref().filter(|_| !f.bad) {
                    Some(info) => photo_cell(ff, source, info, &label),
                    None => fail(1, "壞檔"),
                };
                let cell = match cell {
                    Ok(c) => c,
                    Err(e) if e.code == 1 => {
                        r.errors.push(format!("{id}（{}）讀不出。", f.path));
                        unreadable_cell(ff, id)?
                    }
                    Err(e) => return Err(e),
                };
                place(&mut canvas, width, &cell, (k % PHOTO_COLS) * CELL_W, (k / PHOTO_COLS) * CELL_H);
            }
            let (jpg, check) = to_jpeg(ff, canvas, width, height)?;
            Ok((jpg, vec![Check::new("抽出格數", true, group.len(), group.len()), check]))
        })?;
    }
    Ok(())
}

/// 檔名裡的秒數：平常一位小數；更細的照原值寫，不同範圍才不會同名被跳過。
fn second_name(s: f64) -> String {
    let short = format!("{s:.1}");
    if short.parse() == Ok(s) {
        short
    } else {
        s.to_string()
    }
}

pub fn sheet(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    // 有寫 --ids＝細看：一支一張、每列 6 格。
    let close = a.value("--ids").is_some();
    let per = a.integer("--per-video", 1, 48)?.unwrap_or(if close { 36 } else { 12 }) as usize;
    let mut videos = ctx.videos();
    let mut photos = ctx.photos();
    pick_both(&mut videos, &mut photos, a)?;
    let range = match (a.number("--from", 0.0, 1e9)?, a.number("--to", 0.0, 1e9)?) {
        (None, None) => None,
        (Some(from), Some(to)) => {
            if !close || videos.len() != 1 || !photos.is_empty() {
                return fail(2, "--from、--to 要配一支 --ids，例如 --ids V007 --from 280 --to 360");
            }
            let length = info_of(&videos[0])?.duration;
            if from >= to {
                return fail(2, format!("--from 要比 --to 小，收到 {from} 和 {to}"));
            }
            if to > length + 0.05 {
                return fail(2, format!("--to 收到 {to}，超過片長，{} 只有 {:.1} 秒", id_of(&videos[0])?, length));
            }
            Some((from, to))
        }
        _ => return fail(2, "--from 和 --to 要一起寫"),
    };
    let ff = Ff::find(a.threads()?)?;
    let dir = ctx.guard.dir("2_縮圖")?;
    let mut r = Reply::default();
    let snapshot = ctx.roll_call(false, &mut r.warnings)?;
    leftover_parts(&dir, &mut r.warnings)?;
    need_space(&ctx.guard.work, videos.len() as u64 * 2_000_000 + photos.len() as u64 * 300_000)?;
    photo::ensure(ctx, &ff)?;
    // 剛補讀過的資料要重新拿。
    let photos: Vec<FileRec> = ctx.photos().into_iter().filter(|f| photos.iter().any(|p| p.id == f.id)).collect();
    let cols = if close { per.min(6) } else if per > 4 { per.div_ceil(2) } else { per };
    let rows = per.div_ceil(cols);
    let (width, block) = (cols * CELL_W, rows * CELL_H);
    let gap = 8;
    for (n, group) in videos.chunks(if close { 1 } else { 6 }).enumerate() {
        let name = match range {
            Some((from, to)) => format!("細看_{}_{}-{}_{per}格.jpg", id_of(&group[0])?, second_name(from), second_name(to)),
            None if close => format!("細看_{}_{per}格.jpg", id_of(&group[0])?),
            None => format!("總表_{:02}.jpg", n + 1),
        };
        let dest = dir.join(&name);
        if dest.exists() {
            r.warnings.push(format!("{name} 已經有了，跳過。"));
            let found = jpeg_size(&std::fs::read(&dest)?);
            let check = Check::new("讀得出寬高（原本就有，跳過）", found.is_some(), "讀得出", found.map_or("讀不出".into(), |(w, h)| format!("{w}x{h}")));
            let ok = check.ok;
            ctx.note_file(&dest, vec![check], None);
            if !ok {
                r.errors.push(format!("{name} 原本就有，但是讀不出來。請改名或移走再做。"));
            }
            continue;
        }
        let height = group.len() * block + (group.len() - 1) * gap;
        let mut canvas = vec![0u8; width * height * 3];
        // 每支的格子先鋪灰底；抽不到的就留灰的。
        for vi in 0..group.len() {
            let from = vi * (block + gap) * width * 3;
            canvas[from..from + block * width * 3].fill(GRAY);
        }
        let mut checks = Vec::new();
        let mut done = 0;
        for (vi, f) in group.iter().enumerate() {
            let i = info_of(f)?;
            let id = id_of(f)?;
            eprintln!("縮圖 {id}…");
            let source = ctx.abs(f);
            let mut sampled = i.clone();
            let (points, cells, problem) = loop {
                let (from, to) = range.map_or((0.0, sampled.duration), |(a, b)| (a, b.min(sampled.duration)));
                let points = sample_points(&sampled, from, to, per);
                let mut cells = Vec::new();
                let mut problem = None;
                for (k, at) in points.iter().enumerate() {
                    let label = format!("{id}-{:02}  {}", k + 1, clock(*at));
                    match grab(&ff, &source, i, *at, &label) {
                        Ok(cell) => cells.push(cell),
                        Err(e) if e.code == 1 => {
                            problem = Some(e.errors.join("；"));
                            break;
                        }
                        Err(e) => return Err(e),
                    }
                }
                // 畫面比聲音早結束的完整片：只在有畫面的範圍重抽一次。
                if problem.is_some() && sampled.duration == i.duration {
                    if let Some(end) = ctx.readable(&ff, &f.path).ok().and_then(|x| x.picture_end(i.duration)) {
                        sampled.duration = end;
                        continue;
                    }
                }
                break (points, cells, problem);
            };
            if let Some(why) = problem {
                // 抽不出來的是來源影片：寫在 warnings、整體算沒過；總表檔本身另外核對。
                r.errors.push(format!("{id}（{}）抽不出縮圖：{why}", f.path));
                continue;
            }
            checks.push(Check::new(&format!("{id} 抽出格數"), cells.len() == points.len(), points.len(), cells.len()));
            done += 1;
            for (k, cell) in cells.iter().enumerate() {
                let (x, y) = ((k % cols) * CELL_W, vi * (block + gap) + (k / cols) * CELL_H);
                place(&mut canvas, width, cell, x, y);
            }
        }
        if done == 0 {
            ctx.note_file(&dest, checks, None);
            continue;
        }
        let (jpg, size_check) = to_jpeg(&ff, canvas, width, height)?;
        if !size_check.ok {
            let wrong = Fail::new(1, format!("總表_{:02}.jpg 做出來的不對，沒有存。", n + 1));
            checks.push(size_check);
            ctx.note_file(&dest, checks, None);
            return Err(wrong);
        }
        checks.push(size_check);
        let written = ctx.guard.write_new(&dest, &jpg);
        // 有一支抽不出來時，其他支的總表照樣存。
        if let Err(e) = written {
            ctx.note_file(&dest, checks, Some(&e));
            return Err(e);
        }
        ctx.note_file(&dest, checks, None);
        ctx.record(&dest)?;
        r.outputs.push(dest.to_string_lossy().into_owned());
        snapshot.quick_check()?;
    }
    let pictures = photos.len();
    photo_sheets(ctx, &ff, &mut r, &dir, photos, close)?;
    ctx.roll_call(false, &mut Vec::new())?;
    r.message = format!("縮圖總表：{} 支影片，每支 {per} 格。", videos.len());
    if pictures > 0 {
        r.message.push_str(&format!("照片 {pictures} 張。"));
    }
    r.warnings.extend(ff.note());
    finish_partial(ctx, &mut r, close);
    Ok(r)
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}
#[derive(Serialize, Deserialize)]
pub struct Window {
    pub start: f64,
    pub end: f64,
    pub brightness: f64,
    pub sharpness: f64,
    pub motion: f64,
    pub loudness: Option<f64>,
    pub notes: Vec<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Suggest {
    pub label: String,
    pub start: f64,
    pub end: f64,
    pub reasons: Vec<String>,
}
#[derive(Serialize, Deserialize)]
pub struct Video {
    pub id: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub orientation: String,
    pub fps: f64,
    pub has_audio: bool,
    pub hdr: bool,
    pub shot_time: Option<String>,
    #[serde(default)]
    pub shot_time_local: Option<String>,
    #[serde(default)]
    pub measured_from: String,
    /// 只有「後面讀不到」的片才有：實際讀到第幾秒。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readable_seconds: Option<f64>,
    pub loudness: Option<f64>,
    pub silences: Vec<Span>,
    pub black: Vec<Span>,
    pub scene_changes: Vec<f64>,
    pub windows: Vec<Window>,
    pub suggest: Suggest,
    pub content: String,
}
#[derive(Serialize, Deserialize)]
pub struct Still {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub orientation: String,
    pub shot_time: Option<String>,
    pub shot_time_local: Option<String>,
    pub brightness: f64,
    pub sharpness: f64,
    pub notes: Vec<String>,
    pub similar_to: Vec<String>,
    /// 比像不像用的指紋。
    pub dhash: String,
    /// 左右有明暗變化的對數（0～64）。
    #[serde(default)]
    pub changes: Option<u32>,
    /// 整張的平均顏色（紅、綠、藍）。
    #[serde(default)]
    pub color: Option<[f64; 3]>,
}

#[derive(Serialize, Deserialize)]
pub struct Name {
    pub id: String,
    pub name: String,
}
#[derive(Serialize, Deserialize)]
pub struct Analysis {
    #[serde(default)]
    pub overview: Vec<String>,
    pub videos: Vec<Video>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub photos: Vec<Still>,
    pub files: Vec<Name>,
}

/// 取出 `key` 後面的數字。
pub fn after(line: &str, key: &str) -> Option<f64> {
    let rest = &line[line.find(key)? + key.len()..];
    rest.split_whitespace().next()?.parse().ok()
}

fn span(start: f64, end: f64, duration: f64) -> Span {
    Span { start: round1(start.max(0.0)), end: round1(end.min(duration)) }
}

struct Picture {
    brightness: f64,
    sharpness: f64,
    motion: f64,
}

const AW: usize = 320;
const AH: usize = 180;
const FPS: usize = 4;

fn measure(frame: &[u8], previous: Option<&[u8]>) -> Picture {
    let brightness = frame.iter().map(|&p| p as u64).sum::<u64>() as f64 / frame.len() as f64;
    let mut edge = 0u64;
    for y in 1..AH - 1 {
        for x in 1..AW - 1 {
            let i = y * AW + x;
            let l = 4 * frame[i] as i32 - frame[i - 1] as i32 - frame[i + 1] as i32 - frame[i - AW] as i32 - frame[i + AW] as i32;
            edge += l.unsigned_abs() as u64;
        }
    }
    let motion = previous.map_or(0.0, |p| frame.iter().zip(p).map(|(&a, &b)| a.abs_diff(b) as u64).sum::<u64>() as f64 / frame.len() as f64);
    Picture { brightness, sharpness: edge as f64 / ((AW - 2) * (AH - 2)) as f64, motion }
}

/// 建議可用範圍用的「畫面變化大」。
const MOVING: f64 = 12.0;
/// 每 5 秒一列的「晃動大」提醒門檻；12 用真的手機影片量幾乎一半的列都中。
const SHAKY: f64 = 25.0;

/// `source` 是實際拿來量的檔（看片版或原檔），`picture` 是它的畫面資料；`i` 是原檔的資料。
fn analyze_one(ff: &Ff, source: &Path, picture: &MediaInfo, id: &str, i: &MediaInfo, short: Option<f64>, picture_end: Option<f64>) -> R<Video> {
    // 後面讀不到、或畫面先結束的片，區段和建議範圍只算有畫面的部分。
    let dur = short.or(picture_end).unwrap_or(i.duration);
    let (mut loudness, mut momentary, mut silences) = (None, Vec::new(), Vec::new());
    if i.has_audio {
        let mut c = ff.command();
        ff.input(&mut c, source);
        c.args(["-map", "0:a:0", "-af", "ebur128", "-f", "null", "-"]);
        let err = ff.run(c, "量響度")?;
        let mut summary = false;
        for line in err.lines() {
            summary |= line.contains("Summary:");
            if !summary {
                if let (Some(t), Some(m)) = (after(line, " t:"), after(line, " M:")) {
                    momentary.push((t, m));
                }
            } else if line.trim_start().starts_with("I:") {
                loudness = after(line, "I:");
            }
        }
        let integrated = loudness.ok_or_else(|| Fail::new(1, format!("{id} 量不到響度")))?;
        let threshold = if integrated <= -69.0 { -50.0 } else { integrated - 10.0 };
        let mut c = ff.command();
        ff.input(&mut c, source);
        c.args(["-map", "0:a:0", "-af", &format!("aresample=48000,silencedetect=noise={threshold:.1}dB:d=1"), "-f", "null", "-"]);
        let err = ff.run(c, "找沒聲音的地方")?;
        let mut open = None;
        for line in err.lines() {
            if let Some(s) = after(line, "silence_start:") {
                open = Some(s);
            }
            if let (Some(e), Some(s)) = (after(line, "silence_end:"), open) {
                silences.push(span(s, e, dur));
                open = None;
            }
        }
        if let Some(s) = open {
            silences.push(span(s, dur, dur));
        }
    } else {
        silences.push(span(0.0, dur, dur));
    }

    let mut c = ff.command();
    ff.input(&mut c, source);
    // 一次解碼分兩路：一路量亮度等和黑畫面，一路找換鏡點。
    let graph = format!(
        "[0:v:0]{},split[m][s];[m]blackdetect=d=0.5:pix_th=0.05,fps={FPS},format=gray[g];[s]select='gt(scene,0.35)',showinfo,nullsink",
        color_chain(picture, AW as u32, AH as u32)
    );
    c.args(["-filter_complex", &graph]);
    c.args(["-map", "[g]", "-f", "rawvideo", "-pix_fmt", "gray", "pipe:1"]);
    let mut pictures: Vec<Picture> = Vec::new();
    let mut previous: Option<Vec<u8>> = None;
    let err = ff.frames(c, AW * AH, "看畫面", |frame| {
        pictures.push(measure(frame, previous.as_deref()));
        previous = Some(frame.to_vec());
    })?;
    if pictures.is_empty() {
        return fail(1, format!("{id} 讀不到任何畫面"));
    }
    let black: Vec<Span> = err.lines().filter_map(|l| Some(span(after(l, "black_start:")?, after(l, "black_end:")?, dur))).collect();
    let scene_changes: Vec<f64> = err.lines().filter_map(|l| after(l, "pts_time:")).map(round1).collect();

    let mut windows = Vec::new();
    let count = (dur / 5.0 - 0.02).ceil().max(1.0) as usize;
    for w in 0..count {
        let (start, end) = (w as f64 * 5.0, (w as f64 * 5.0 + 5.0).min(dur));
        let from = (w * 5 * FPS).min(pictures.len() - 1);
        let to = ((w + 1) * 5 * FPS).min(pictures.len()).max(from + 1);
        let part = &pictures[from..to];
        let mean = |f: fn(&Picture) -> f64| part.iter().map(f).sum::<f64>() / part.len() as f64;
        let (b, s, m) = (mean(|p| p.brightness), mean(|p| p.sharpness), mean(|p| p.motion));
        let power: Vec<f64> = momentary.iter().filter(|(t, _)| *t > start && *t <= end).map(|(_, v)| 10f64.powf(v / 10.0)).collect();
        let level = (!power.is_empty()).then(|| round1((10.0 * (power.iter().sum::<f64>() / power.len() as f64).log10()).max(-70.0)));
        let quiet: f64 = silences.iter().map(|x| (x.end.min(end) - x.start.max(start)).max(0.0)).sum();
        let mut notes = Vec::new();
        for (yes, text) in [(b < 50.0, "太暗"), (b > 205.0, "太亮"), (s < 3.0, "模糊"), (m > SHAKY, "晃動大或變化大"), (quiet > (end - start) * 0.6, "沒聲音")] {
            if yes {
                notes.push(text.to_string());
            }
        }
        windows.push(Window { start: round1(start), end: round1(end), brightness: round1(b), sharpness: round1(s), motion: round1(m), loudness: level, notes });
    }

    // 建議可用範圍：扣掉頭尾的黑畫面、沒聲音且畫面變化大的部分。
    let (mut start, mut end) = (0.0, dur);
    let mut reasons = Vec::new();
    for b in &black {
        if b.start <= start + 0.2 {
            start = b.end;
            reasons.push(format!("開頭黑畫面到 {} 秒", b.end));
        }
        if b.end >= dur - 0.2 {
            end = b.start;
            reasons.push(format!("結尾從 {} 秒起是黑畫面", b.start));
        }
    }
    let moving = |s: f64, e: f64| {
        let from = ((s * FPS as f64) as usize).min(pictures.len() - 1);
        let to = ((e * FPS as f64) as usize).clamp(from + 1, pictures.len());
        pictures[from..to].iter().map(|p| p.motion).sum::<f64>() / (to - from) as f64 > MOVING
    };
    if i.has_audio {
        for s in &silences {
            if s.start <= start + 0.2 && s.end > start && moving(start, s.end) {
                start = s.end;
                reasons.push(format!("開頭到 {} 秒沒聲音而且畫面變化大", s.end));
            }
            if s.end >= end - 0.2 && s.start < end && moving(s.start, end) {
                end = s.start;
                reasons.push(format!("結尾從 {} 秒起沒聲音而且畫面變化大", s.start));
            }
        }
    }
    if end - start < 0.5 {
        (start, end) = (0.0, dur);
        reasons = vec!["整支幾乎都有問題，先整支列出，請看縮圖".into()];
    }
    if reasons.is_empty() {
        reasons.push("頭尾沒有明顯要去掉的部分".into());
    }
    Ok(Video {
        id: id.into(),
        duration: round1(i.duration),
        readable_seconds: short.map(round1),
        width: i.width,
        height: i.height,
        orientation: if i.height > i.width { "直" } else { "橫" }.into(),
        fps: round1(i.fps),
        has_audio: i.has_audio,
        hdr: i.hdr,
        shot_time: i.shot_time.clone(),
        shot_time_local: i.shot_time.as_deref().map(|s| shot_local(s).0),
        measured_from: String::new(),
        loudness: loudness.map(round1),
        silences,
        black,
        scene_changes,
        windows,
        suggest: Suggest { label: "建議".into(), start: round1(start), end: round1(end), reasons },
        content: String::new(),
    })
}

fn spans_text(v: &[Span]) -> String {
    if v.is_empty() {
        "沒有".into()
    } else {
        v.iter().map(|s| format!("{}～{}", clock(s.start), clock(s.end))).collect::<Vec<_>>().join("、")
    }
}

fn summary(a: &Analysis) -> String {
    let mut t = String::new();
    for line in &a.overview {
        t.push_str(line);
        t.push_str("\r\n");
    }
    t.push_str("\r\n影片分析（秒數是原片的時間；「建議」只是參考）\r\n");
    for v in &a.videos {
        t.push_str(&format!(
            "\r\n[{}] 長度 {} 秒、{}x{}（{}）、{} fps、{}{}\r\n",
            v.id, v.duration, v.width, v.height, v.orientation, v.fps,
            match v.loudness { Some(l) => format!("響度 {l} LUFS"), None => "沒有聲音軌".into() },
            if v.hdr { "、HDR" } else { "" }
        ));
        if let Some(s) = &v.shot_time_local {
            t.push_str(&format!("拍攝時間：{s}\r\n"));
        }
        t.push_str(&format!("沒聲音：{}\r\n黑畫面：{}\r\n", spans_text(&v.silences), spans_text(&v.black)));
        if !v.scene_changes.is_empty() {
            t.push_str(&format!("換鏡點（線索）：{}\r\n", v.scene_changes.iter().take(30).map(|s| clock(*s)).collect::<Vec<_>>().join("、")));
        }
        for w in &v.windows {
            t.push_str(&format!("  {}～{} 亮度{} 清晰{} 變化{} 響度{} {}\r\n", clock(w.start), clock(w.end), w.brightness, w.sharpness, w.motion, w.loudness.map_or("-".into(), |l| l.to_string()), w.notes.join("、")));
        }
        t.push_str(&format!("建議可用：{}～{} 秒（{}）\r\n內容：\r\n", v.suggest.start, v.suggest.end, v.suggest.reasons.join("；")));
    }
    if !a.photos.is_empty() {
        t.push_str("\r\n照片（拍攝時間是相機寫的當地時間）\r\n");
    }
    for p in &a.photos {
        let like = if p.similar_to.is_empty() { String::new() } else { format!(" 很像 {}", p.similar_to.join("、")) };
        t.push_str(&format!(
            "[{}] {}x{}（{}） {} 亮度{} 清晰{} {}{like}\r\n",
            p.id, p.width, p.height, p.orientation, p.shot_time_local.as_deref().unwrap_or("沒有拍攝時間"), p.brightness, p.sharpness, p.notes.join("、")
        ));
    }
    t.push_str("\r\n編號對檔名：\r\n");
    for n in &a.files {
        t.push_str(&format!("{}\t{}\r\n", n.id, n.name));
    }
    t
}

/// 當地鐘面的秒數 → 年-月-日 時:分:秒（給空檔用）。
fn stamp(seconds: i64) -> String {
    let z = seconds.div_euclid(86_400) + 719_468;
    let (era, day) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let doy = day - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let t = seconds.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}

/// 一張照片的數字和指紋。
fn analyze_photo(ff: &Ff, source: &Path, id: &str, info: &MediaInfo) -> R<Still> {
    let frame = photo::frame(ff, source, info)?;
    let (gray, look) = (photo::gray(&frame), photo::look(&frame));
    // measure 用的畫面大小跟影片分析一樣。
    let p = measure(&gray, None);
    let mut notes = Vec::new();
    for (yes, text) in [(p.brightness < 50.0, "太暗"), (p.brightness > 205.0, "太亮"), (p.sharpness < 3.0, "模糊")] {
        if yes {
            notes.push(text.to_string());
        }
    }
    Ok(Still {
        id: id.into(),
        width: info.width,
        height: info.height,
        orientation: if info.height > info.width { "直" } else { "橫" }.into(),
        shot_time: info.shot_time.clone(),
        shot_time_local: info.shot_time.as_deref().map(|s| shot_local(s).0),
        brightness: round1(p.brightness),
        sharpness: round1(p.sharpness),
        notes,
        similar_to: Vec::new(),
        dhash: format!("{:016x}", look.hash),
        changes: Some(look.changes),
        color: Some(look.color.map(round1)),
    })
}

impl Still {
    /// 舊版的 analysis.json 沒有顏色：回 None，用的時候重新量。
    pub fn look(&self) -> Option<photo::Look> {
        Some(photo::Look { hash: u64::from_str_radix(&self.dhash, 16).ok()?, changes: self.changes?, color: self.color? })
    }
}

fn mark_similar(photos: &mut [Still]) {
    let keys: Vec<(Option<photo::Look>, Option<String>)> = photos.iter().map(|p| (p.look(), p.shot_time.clone())).collect();
    for i in 0..photos.len() {
        for j in 0..photos.len() {
            let (Some(a), Some(b)) = (keys[i].0, keys[j].0) else { continue };
            if i != j && photo::similar((a, keys[i].1.as_deref()), (b, keys[j].1.as_deref())) {
                let id = photos[j].id.clone();
                photos[i].similar_to.push(id);
            }
        }
    }
}

/// 互相像的歸成一組。
fn similar_groups(photos: &[Still]) -> Vec<Vec<String>> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    for p in photos.iter().filter(|p| !p.similar_to.is_empty()) {
        let mut group = vec![p.id.clone()];
        group.extend(p.similar_to.iter().cloned());
        groups.retain(|g| {
            let touches = g.iter().any(|x| group.contains(x));
            if touches {
                group.extend(g.iter().cloned());
            }
            !touches
        });
        group.sort();
        group.dedup();
        groups.push(group);
    }
    groups.sort();
    groups
}

/// 錄音的長度（秒）；讀不出來回 None。
pub fn audio_length(ff: &Ff, path: &Path) -> Option<f64> {
    let d = ff.probe_json(path, false).ok()?;
    let a = crate::ff::stream(&d, "audio")?;
    num(&a["duration"]).or_else(|| num(&d["format"]["duration"])).filter(|x| *x > 0.0)
}

fn photo_lines(photos: &[Still]) -> Vec<String> {
    let tall = photos.iter().filter(|p| p.orientation == "直").count();
    let groups = similar_groups(photos);
    let mut lines = vec![format!("照片 {} 張：直的 {tall} 張、橫的 {} 張。", photos.len(), photos.len() - tall)];
    if !photos.is_empty() {
        lines.push(format!("沒有拍攝時間的照片：{} 張", photos.iter().filter(|p| p.shot_time.is_none()).count()));
        let list = if groups.is_empty() { String::new() } else { format!("（{}）", groups.iter().map(|g| g.join("、")).collect::<Vec<_>>().join("；")) };
        lines.push(format!("很像的照片：{} 組{list}", groups.len()));
    }
    lines
}

fn audio_line(audios: &[(String, Option<f64>)]) -> String {
    if audios.is_empty() {
        return "錄音 0 個。".into();
    }
    let list: Vec<String> = audios.iter().map(|(id, s)| s.map_or(format!("{id} 讀不出"), |s| format!("{id} {} 秒", round1(s)))).collect();
    format!("錄音 {} 個（{}），可以當配樂。", audios.len(), list.join("、"))
}

/// 有什麼、沒有什麼：只寫工具真的知道的。
fn overview(ctx: &Ctx, videos: &[Video], photos: &[Still], audios: &[(String, Option<f64>)]) -> Vec<String> {
    let ids = |keep: &dyn Fn(&Video) -> bool| -> Vec<String> { videos.iter().filter(|v| keep(v)).map(|v| v.id.clone()).collect() };
    let count = |list: Vec<String>| if list.is_empty() { "0 支".to_string() } else { format!("{} 支（{}）", list.len(), list.join("、")) };
    let total: f64 = videos.iter().map(|v| v.duration).sum();
    let tall = videos.iter().filter(|v| v.orientation == "直").count();
    let bad: Vec<String> = ctx.project.files.iter().filter(|f| f.bad).filter_map(|f| f.id.clone()).collect();
    let mut lines = vec![
        format!("影片 {} 支，總共 {:.1} 分鐘。", videos.len(), total / 60.0),
        format!("直的 {tall} 支、橫的 {} 支。", videos.len() - tall),
        format!("沒有聲音的：{}", count(ids(&|v| !v.has_audio))),
        format!("HDR 的：{}", count(ids(&|v| v.hdr))),
        format!("短於 3 秒的：{}", count(ids(&|v| v.duration < 3.0))),
        format!("讀不了的：{}", count(bad)),
        format!("後面讀不到的：{}", count(ids(&|v| v.readable_seconds.is_some()))),
    ];
    // (開始, 結束, 開始的文字)，照開始時間排。
    let mut times: Vec<(i64, i64, String)> = videos
        .iter()
        .filter_map(|v| {
            let (text, at) = shot_local(v.shot_time.as_deref()?);
            let at = at?;
            Some((at, at + v.duration.ceil() as i64, text))
        })
        .collect();
    times.sort();
    match (times.first(), times.last()) {
        (Some(first), Some(last)) => lines.push(format!("拍攝時間：{} 到 {}。", first.2, last.2)),
        _ => lines.push("拍攝時間：檔案裡查不到。".into()),
    }
    lines.push(format!("沒有拍攝時間（或看不懂）的：{} 支", videos.len() - times.len()));
    let mut gaps = Vec::new();
    let mut covered: Option<i64> = None;
    for (start, end, _) in &times {
        if let Some(c) = covered {
            if start - c > 30 * 60 {
                gaps.push(format!("{} 到 {}", stamp(c), stamp(*start)));
            }
        }
        covered = Some(covered.map_or(*end, |c| c.max(*end)));
    }
    let list = if gaps.is_empty() { String::new() } else { format!("（{}）", gaps.join("、")) };
    lines.push(format!("中間超過 30 分鐘沒有素材的空檔：{} 個{list}", gaps.len()));
    lines.extend(photo_lines(photos));
    lines.push(audio_line(audios));
    lines.push("畫面拍的是什麼，工具不知道，請看縮圖。".into());
    lines
}

pub fn analyze(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let ff = Ff::find(a.threads()?)?;
    let dir = ctx.guard.dir("3_分析")?;
    let mut r = Reply::default();
    let snapshot = ctx.roll_call(false, &mut r.warnings)?;
    let (json, text) = (dir.join("analysis.json"), dir.join("分析.txt"));
    let analysis: Analysis = if json.is_file() {
        r.warnings.push("analysis.json 已經有了，沒有重新分析。".into());
        serde_json::from_slice(&std::fs::read(&json)?).map_err(|e| Fail::new(2, format!("analysis.json 讀不懂：{e}")))?
    } else {
        need_space(&ctx.guard.work, 5_000_000)?;
        photo::ensure(ctx, &ff)?;
        let mut out = Analysis { overview: Vec::new(), videos: Vec::new(), photos: Vec::new(), files: Vec::new() };
        for f in ctx.videos() {
            let (id, info) = (id_of(&f)?, info_of(&f)?);
            eprintln!("分析 {id}…");
            // 有看片版就從看片版量（比較快）；沒有才讀原檔。
            let proxy = ctx.guard.work.join("1_看片版").join(format!("{id}.mp4"));
            let (from, path, picture) = if proxy.is_file() {
                let picture = ff.probe(&proxy)?;
                ("proxy", proxy, picture)
            } else {
                ("source", ctx.abs(&f), info.clone())
            };
            let readable = ctx.readable(&ff, &f.path)?;
            let short = readable.short_at(info.duration, true);
            let mut video = analyze_one(&ff, &path, &picture, id, info, short, readable.picture_end(info.duration))?;
            video.measured_from = from.into();
            out.videos.push(video);
            out.files.push(Name { id: id_of(&f)?.into(), name: f.path.clone() });
            snapshot.quick_check()?;
        }
        for f in ctx.photos().iter().filter(|f| !f.bad) {
            let (id, info) = (id_of(f)?, info_of(f)?);
            eprintln!("分析 {id}…");
            match analyze_photo(&ff, &ctx.abs(f), id, info) {
                Ok(still) => {
                    out.photos.push(still);
                    out.files.push(Name { id: id.into(), name: f.path.clone() });
                }
                Err(e) if e.code == 1 => r.errors.push(format!("{id}（{}）讀不出：{}", f.path, e.errors.join("；"))),
                Err(e) => return Err(e),
            }
        }
        mark_similar(&mut out.photos);
        let mut audios = Vec::new();
        for f in ctx.project.files.iter().filter(|f| f.kind == "audio") {
            audios.push((id_of(f)?.to_string(), audio_length(&ff, &ctx.abs(f))));
        }
        snapshot.quick_check()?;
        out.overview = overview(ctx, &out.videos, &out.photos, &audios);
        ctx.guard.write_new(&json, &serde_json::to_vec_pretty(&out)?)?;
        ctx.record(&json)?;
        out
    };
    if !text.exists() {
        ctx.guard.write_new(&text, format!("\u{feff}{}", summary(&analysis)).as_bytes())?;
        ctx.record(&text)?;
    }
    for v in &analysis.videos {
        if let Some(end) = v.readable_seconds {
            let name = analysis.files.iter().find(|n| n.id == v.id).map_or("", |n| n.name.as_str());
            r.errors.push(format!("{}（{name}）{}。", v.id, short_message(end)));
        }
    }
    ctx.roll_call(false, &mut Vec::new())?;
    r.outputs = vec![json.to_string_lossy().into_owned(), text.to_string_lossy().into_owned()];
    let pictures = if analysis.photos.is_empty() { String::new() } else { format!("、{} 張照片", analysis.photos.len()) };
    r.message = format!("分析好了：{} 支影片{pictures}。分析.txt 可以整段貼給聊天 AI。", analysis.videos.len());
    r.warnings.extend(ff.note());
    finish_partial(ctx, &mut r, false);
    Ok(r)
}
