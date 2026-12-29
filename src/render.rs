//! rough（預覽）和 export（小段）。
use crate::basic::need_space;
use crate::card::{self, Card, Texts, FADE};
use crate::ff::{rate_cap, tight_cap, short_message, verdict, Check, Ff, MediaInfo, Segment, AAC, CAP_PIECE, CAP_PREVIEW, CAP_TEMP, H264};
use crate::font::Font;
use crate::media::{after, audio_length, preview_sheet};
use crate::plan::{self, Clip, Music, Plan, ENDING, OPENING};
use crate::project::{Ctx, Snapshot};
use crate::util::{clock, fail, round1, Fail, Reply, R};
use crate::Args;
use std::path::{Path, PathBuf};
use std::process::Command;

fn source_of(ctx: &Ctx, src: &str) -> R<(PathBuf, MediaInfo, String)> {
    let f = ctx.project.files.iter().find(|f| f.id.as_deref() == Some(src)).ok_or_else(|| Fail::new(2, format!("沒有這個編號：{src}")))?;
    let info = f.info.clone().ok_or_else(|| Fail::new(2, format!("{src} 是壞檔")))?;
    Ok((ctx.abs(f), info, f.path.clone()))
}

pub fn rough(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let ff = Ff::find(a.threads()?)?;
    let dir = ctx.guard.dir("5_預覽")?;
    let mut r = Reply::default();
    let snapshot = ctx.roll_call(false, &mut r.warnings)?;
    plan::ready_photos(ctx)?;
    let (n, plan, warnings) = plan::load(ctx, a.value("--plan"))?;
    let mut plan = plan.with_cards();
    r.warnings.extend(warnings);
    ctx.check_tag = Some(format!("v{n:02}"));
    let first = a.integer("--first", 1, 600)?;
    let name = match first {
        Some(s) => format!("預覽_v{n:02}_前{s}秒.mp4"),
        None => format!("預覽_v{n:02}.mp4"),
    };
    let dest = dir.join(&name);
    if dest.symlink_metadata().is_ok() {
        return fail(2, format!("{name} 已經有了，不覆蓋。改過剪輯表的話，先用 vkit plan --file 匯入成新版。"));
    }
    if let Some(s) = first {
        take_first(&mut plan, s as u64 * 30);
    }
    check_readable(ctx, &ff, &plan)?;
    plan::check_streams(ctx, &plan, &mut r.warnings)?;
    let total = plan.total_frames();
    // 溶接的重疊處要另外做一份中間檔。
    let extra: u64 = plan.clips.iter().map(|c| c.overlap).sum();
    need_space(&ctx.guard.work, (total + extra * 2) * 400_000)?;
    let mut temps = Vec::new();
    let mut checks = Vec::new();
    let result = build(ctx, &ff, &plan, &dest, &snapshot, &mut temps, &mut r, &mut checks);
    ctx.note_file(&dest, checks, result.as_ref().err());
    for t in &temps {
        ctx.guard.discard(t)?;
    }
    result?;
    ctx.record(&dest)?;
    r.outputs.push(dest.to_string_lossy().into_owned());
    r.message = format!("預覽做好了：{name}，{} 段、{:.1} 秒。", plan.clips.len(), total as f64 / 30.0);
    // 縮圖做不出來：預覽照留，結束碼 4。
    let picture = format!("{}_縮圖.jpg", name.trim_end_matches(".mp4"));
    // 每一段沒有在溶接的那一截（秒）。
    let starts = plan.starts();
    let spans: Vec<(f64, f64, String)> = plan
        .clips
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let from = starts[i] + c.overlap;
            let to = starts.get(i + 1).copied().unwrap_or(total);
            (from as f64 / 30.0, to as f64 / 30.0, c.src.clone())
        })
        .collect();
    eprintln!("預覽縮圖…");
    let thumbnail = dir.join(&picture);
    match preview_sheet(ctx, &ff, &dest, &thumbnail, &spans, &mut r.outputs) {
        Ok(()) => {}
        Err(e) => {
            r.code = 4;
            r.errors.push(format!("預覽做好了（{name}），但是縮圖 {picture} 做不出來：{}", e.errors.join("；")));
        }
    }
    ctx.roll_call(false, &mut Vec::new())?;
    r.warnings.extend(ff.note());
    Ok(r)
}

/// 剪輯表用到原檔讀不到的那段就停。
fn check_readable(ctx: &mut Ctx, ff: &Ff, plan: &Plan) -> R<()> {
    let mut errors = Vec::new();
    let lead = usize::from(plan.clips.first().is_some_and(Clip::is_card));
    for (n, clip) in plan.clips.iter().enumerate().filter(|c| c.1.motion.is_none() && !c.1.is_card()) {
        let (_, info, path) = source_of(ctx, &clip.src)?;
        if let Some(end) = ctx.readable(ff, &path)?.short_at(info.duration, clip.sound) {
            if clip.end > end + 0.05 {
                errors.push(format!("第 {} 列：{}（{path}）{}，這一段用到第 {:.1} 秒。請把 out 改小或換一支。", n + 1 - lead, clip.src, short_message(end), clip.end));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Fail { code: 2, errors })
    }
}

/// 只留前 `frames` 格；結尾不淡出。
fn take_first(plan: &mut Plan, frames: u64) {
    let starts = plan.starts();
    let keep = starts.iter().take_while(|s| **s < frames).count();
    plan.clips.truncate(keep);
    // 最後一支影片用不到的部分不用轉；照片整段做完再切，動法才跟整支一樣。
    if let Some((clip, start)) = plan.clips.last_mut().zip(starts.get(keep.saturating_sub(1))) {
        let left = (frames - start).max(clip.overlap);
        if clip.motion.is_none() && !clip.is_card() && clip.frames() > left {
            clip.end = clip.start + left as f64 / 30.0;
        }
    }
    plan.limit = Some(frames);
    plan.fade_out = 0.0;
}

/// 成品的一塊：某個中間檔的第 from～to 格。
struct Part {
    file: PathBuf,
    from: u64,
    to: u64,
}

/// 核對中間檔的格數。
fn count_frames(ff: &Ff, file: &Path, want: u64, what: &str) -> R<()> {
    let probe = ff.probe_json(file, true)?;
    let got = crate::ff::stream(&probe, "video").and_then(|v| crate::ff::num(&v["nb_read_packets"])).unwrap_or(0.0);
    if got != want as f64 {
        return fail(1, format!("{what}格數不對：{got}（要 {want}）"));
    }
    Ok(())
}

/// 兩段重疊的地方另外做：前一段的尾巴和這一段的開頭溶在一起。
fn dissolve(ff: &Ff, a: &Path, a_frames: u64, b: &Path, overlap: u64, size: [u32; 2], dest: &Path) -> R<()> {
    let seconds = overlap as f64 / 30.0;
    let graph = format!(
        "[0:v]trim=start_frame={tail},setpts=PTS-STARTPTS[x];[1:v]trim=end_frame={overlap},setpts=PTS-STARTPTS[y];[x][y]xfade=transition=fade:duration={seconds:.6}:offset=0,format=yuv420p[v];\
         [0:a]atrim=start_sample={tail_samples},asetpts=PTS-STARTPTS[p];[1:a]atrim=end_sample={samples},asetpts=PTS-STARTPTS[q];[p][q]acrossfade=ns={samples}:c1=tri:c2=tri[a]",
        tail = a_frames - overlap,
        tail_samples = (a_frames - overlap) * 1600,
        samples = overlap * 1600,
    );
    let mut c = ff.command();
    c.args(["-i"]).arg(a).args(["-i"]).arg(b);
    c.args(["-filter_complex", &graph, "-map", "[v]", "-map", "[a]", "-r", "30"]);
    ff.thread_args(&mut c);
    c.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "14"]).args(rate_cap(size[0], size[1], CAP_TEMP)).args(H264);
    c.args(["-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", "-f", "mov"]).arg(dest);
    ff.run(c, "做溶接")?;
    Ok(())
}

/// 量整支響度和真峰值。
fn levels(ff: &Ff, mut c: Command, inputs: &str, chain: &str) -> R<(f64, f64)> {
    c.args(["-filter_complex", &format!("{inputs}{chain}ebur128=peak=true[o]"), "-map", "[o]", "-f", "null", "-"]);
    let err = ff.run(c, "量響度")?;
    let summary = err.rsplit("Summary:").next().unwrap_or("");
    let read = |key: &str| summary.lines().find_map(|l| l.trim().strip_prefix(key)?.split_whitespace().next()?.parse::<f64>().ok());
    let loud = read("I:").ok_or_else(|| Fail::new(1, "量不到響度"))?;
    Ok((loud, read("Peak:").unwrap_or(-70.0)))
}

/// 片頭或片尾：哪張照片當底、字排在哪。
struct Titles {
    background: Option<(PathBuf, MediaInfo)>,
    lines: Vec<card::Line>,
}

fn titles(ctx: &Ctx, plan: &Plan, which: &str) -> R<Titles> {
    let found = if which == OPENING { &plan.opening } else { &plan.ending };
    let found = found.as_ref().ok_or_else(|| Fail::new(1, format!("剪輯表沒有{which}")))?;
    let background = match &found.background {
        Some(id) => {
            let (path, info, _) = source_of(ctx, id)?;
            Some((path, info))
        }
        None => None,
    };
    let font = Font::load(&plan.font_path()?)?;
    Ok(Titles { background, lines: card::layout(&font, &found.lines, plan.size, which)? })
}

impl Titles {
    fn card(&self, frames: u64) -> Card<'_> {
        Card { frames, background: self.background.as_ref().map(|(p, i)| (p.as_path(), i)), lines: &self.lines }
    }
}

/// 段名換掉的地方：（第幾格開始, 到第幾格, 段名）。
fn section_marks(plan: &Plan) -> Vec<(u64, u64, String)> {
    let starts = plan.starts();
    let mut found: Vec<(u64, u64, String)> = Vec::new();
    let mut last: Option<&str> = None;
    for (i, clip) in plan.clips.iter().enumerate() {
        if clip.is_card() {
            // 下一段的段名最晚到片尾開始。
            if let Some(mark) = found.last_mut() {
                mark.1 = mark.1.min(starts[i]);
            }
            continue;
        }
        if last != Some(clip.section.as_str()) {
            if let Some(mark) = found.last_mut() {
                mark.1 = mark.1.min(starts[i]);
            }
            found.push((starts[i], starts[i] + 90, clip.section.clone()));
        }
        last = Some(&clip.section);
    }
    found
}

/// 配樂的音量：有現場聲的地方壓低，前後 0.5 秒慢慢變。
fn duck_filter(ctx: &Ctx, plan: &Plan, duck: f64) -> R<String> {
    let starts = plan.starts();
    let mut spans: Vec<(f64, f64)> = Vec::new();
    for (i, clip) in plan.clips.iter().enumerate() {
        if clip.sound && !clip.is_card() && clip.motion.is_none() && source_of(ctx, &clip.src)?.1.has_audio {
            let (a, b) = (starts[i] as f64 / 30.0, (starts[i] + clip.frames()) as f64 / 30.0);
            match spans.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => spans.push((a, b)),
            }
        }
    }
    if spans.is_empty() || duck <= 0.0 {
        return Ok(String::new());
    }
    let terms: Vec<String> = spans.iter().map(|(a, b)| format!("clip(min((t-{a:.3})/0.5+1,({b:.3}-t)/0.5+1),0,1)")).collect();
    Ok(format!("volume='pow(10,-{duck:.2}/20*min(1,{}))':eval=frame,", terms.join("+")))
}

/// 配樂接好、切成片長、淡出、壓低，輸出叫 [m]。第 0 個輸入是現場聲，配樂從第 1 個開始。
fn music_chain(ctx: &Ctx, ff: &Ff, plan: &Plan, music: &Music, total: u64, c: &mut Command, warnings: &mut Vec<String>) -> R<String> {
    let mut graph = String::new();
    let mut length = 0.0;
    let mut joined = String::new();
    for (i, id) in music.ids().iter().enumerate() {
        let f = ctx.project.files.iter().find(|f| f.id.as_deref() == Some(id.as_str())).ok_or_else(|| Fail::new(2, format!("沒有這個編號：{id}")))?;
        let path = ctx.abs(f);
        let seconds = audio_length(ff, &path).ok_or_else(|| Fail::new(2, format!("配樂 {id} 讀不出長度，換一個")))?;
        ff.input(c, &path);
        graph.push_str(&format!("[{}:a:0]aresample=48000,aformat=channel_layouts=stereo,asetpts=PTS-STARTPTS[s{i}];", i + 1));
        if i == 0 {
            joined = "[s0]".into();
            length = seconds;
        } else {
            graph.push_str(&format!("{joined}[s{i}]acrossfade=d=1:c1=tri:c2=tri[x{i}];"));
            joined = format!("[x{i}]");
            length += seconds - 1.0;
        }
    }
    let film = total as f64 / 30.0;
    let end = length.min(film);
    let fade = music.fade().min(end);
    if length < film - 0.05 {
        warnings.push(format!("配樂只到第 {length:.1} 秒，後面 {:.1} 秒沒有音樂。", film - length));
    }
    graph.push_str(&joined);
    graph.push_str(&format!("atrim=end={end:.4},"));
    if fade > 0.0 {
        graph.push_str(&format!("afade=t=out:st={:.4}:d={fade:.4},", end - fade));
    }
    graph.push_str(&format!("apad,atrim=end_sample={},", total * 1600));
    graph.push_str(&duck_filter(ctx, plan, music.duck())?);
    graph.push_str("anull[m];");
    Ok(graph)
}

/// 只開一段、吐出原始資料的指令（給 `Ff::pipe` 接力用）。
fn feed(ff: &Ff, p: &Part) -> Command {
    let mut c = ff.command();
    c.args(["-v", "error", "-threads", "2", "-i"]).arg(&p.file);
    c
}

fn build(ctx: &Ctx, ff: &Ff, plan: &Plan, dest: &Path, snapshot: &Snapshot, temps: &mut Vec<PathBuf>, r: &mut Reply, checks: &mut Vec<Check>) -> R<()> {
    let g = &ctx.guard;
    let [width, height] = plan.size;
    let mut segments = Vec::new();
    let folder = dest.parent().ok_or_else(|| Fail::new(1, "目的地沒有上層資料夾"))?;
    let marks = if plan.show_sections == Some(true) { section_marks(plan) } else { Vec::new() };
    let cards = plan.clips.iter().any(Clip::is_card);
    let mut texts = if cards || !marks.is_empty() { Some(Texts::new(g, folder, &plan.font_path()?)?) } else { None };
    let photos = plan.clips.iter().any(|c| c.motion.is_some()) || plan.opening.iter().chain(&plan.ending).any(|c| c.background.is_some());
    // 有照片時碼率緩衝收緊（照片雜訊多）。
    let limit = |w, h, cap| if photos { tight_cap(w, h, cap) } else { rate_cap(w, h, cap) };
    for (i, clip) in plan.clips.iter().enumerate() {
        eprintln!("預覽：第 {}/{} 段…", i + 1, plan.clips.len());
        let part = g.part(&dest.with_file_name(format!("seg{i:03}")))?;
        temps.push(part.clone());
        if let (true, Some(texts)) = (clip.is_card(), texts.as_mut()) {
            let found = titles(ctx, plan, &clip.src)?;
            card::render(ff, texts, &found.card(clip.frames()), plan.size, "veryfast", 14, limit(width, height, CAP_TEMP), true, &part)?;
        } else {
            let (source, info, _) = source_of(ctx, &clip.src)?;
            let seg = Segment { source: &source, info: &info, start: clip.start, frames: clip.frames(), width, height, sound: clip.sound, motion: clip.motion.as_deref() };
            ff.render(&seg, "veryfast", 14, CAP_TEMP, true, &part, None)?;
        }
        count_frames(ff, &part, clip.frames(), &format!("第 {} 段", i + 1))?;
        segments.push(part);
        snapshot.quick_check()?;
    }

    // 排成一塊一塊：[這段跟前段重疊的部分][這段自己的部分]…
    let mut parts: Vec<Part> = Vec::new();
    for (i, clip) in plan.clips.iter().enumerate() {
        let frames = clip.frames();
        if clip.overlap > 0 {
            eprintln!("預覽：第 {i} 段和第 {} 段溶接…", i + 1);
            let part = g.part(&dest.with_file_name(format!("join{i:03}")))?;
            temps.push(part.clone());
            dissolve(ff, &segments[i - 1], plan.clips[i - 1].frames(), &segments[i], clip.overlap, plan.size, &part)?;
            count_frames(ff, &part, clip.overlap, &format!("第 {} 段前面的溶接", i + 1))?;
            parts.push(Part { file: part, from: 0, to: clip.overlap });
        }
        let to = frames - plan.clips.get(i + 1).map_or(0, |n| n.overlap).min(frames);
        if to > clip.overlap {
            parts.push(Part { file: segments[i].clone(), from: clip.overlap, to });
        }
    }
    // --first：超過的部分切掉。
    let total = plan.total_frames();
    let mut at = 0u64;
    for p in &mut parts {
        let n = (p.to - p.from).min(total.saturating_sub(at));
        p.to = p.from + n;
        at += n;
    }
    parts.retain(|p| p.to > p.from);
    let length = total as f64 / 30.0;
    let (fi, fo) = (plan.fade_in, plan.fade_out);

    // 畫面：一次解一段，接力餵給同一個編碼器。
    let video = g.part(&dest.with_file_name("video"))?;
    temps.push(video.clone());
    let mut filters = Vec::new();
    if fi > 0.0 {
        filters.push(format!("fade=t=in:st=0:d={fi:.3}"));
    }
    if fo > 0.0 {
        filters.push(format!("fade=t=out:st={:.3}:d={fo:.3}", length - fo));
    }
    if let Some(texts) = texts.as_mut() {
        for (from, to, name) in &marks {
            let extra = format!("{}:enable='between(n,{from},{})'", card::title_place(plan.size), to.saturating_sub(1));
            filters.push(texts.drawtext(name, card::title_size(plan.size), &extra)?);
        }
    }
    filters.push("format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709".into());
    let feeds = parts
        .iter()
        .map(|p| {
            let mut c = feed(ff, p);
            c.args(["-map", "0:v:0", "-vf", &format!("trim=start_frame={}:end_frame={},setpts=PTS-STARTPTS", p.from, p.to)]);
            c.args(["-r", "30", "-f", "rawvideo", "-pix_fmt", "yuv420p", "pipe:1"]);
            c
        })
        .collect();
    let mut c = ff.command();
    if let Some(texts) = texts.as_ref() {
        c.current_dir(&texts.dir);
    }
    c.args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", &format!("{width}x{height}"), "-framerate", "30", "-i", "pipe:0"]);
    c.args(["-filter_complex", &format!("[0:v]{}[v]", filters.join(",")), "-map", "[v]", "-r", "30"]);
    ff.encoder_args(&mut c);
    c.args(["-c:v", "libx264", "-preset", "fast", "-crf", "20"]).args(limit(width, height, CAP_PREVIEW)).args(H264).args(["-f", "mp4"]).arg(&video);
    ff.pipe(feeds, c, "接預覽畫面")?;
    if let Some(texts) = texts.as_mut() {
        texts.discard()?;
    }
    r.warnings.extend(black_parts(ff, &video, plan, length)?);

    // 聲音：現場聲接起來（加配樂）、淡入淡出，做成一個檔；再調到 -14 LUFS、限制峰值，量過不對就修正再做。
    let program = g.part(&dest.with_file_name("program"))?;
    temps.push(program.clone());
    let feeds = parts
        .iter()
        .map(|p| {
            let mut c = feed(ff, p);
            c.args(["-map", "0:a:0", "-af", &format!("atrim=start_sample={}:end_sample={},asetpts=PTS-STARTPTS", p.from * 1600, p.to * 1600)]);
            c.args(["-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"]);
            c
        })
        .collect();
    let mut c = ff.command();
    c.args(["-f", "s16le", "-ar", "48000", "-ch_layout", "stereo", "-i", "pipe:0"]);
    let mut graph = match &plan.music {
        Some(music) => format!("{}[0:a][m]amix=inputs=2:duration=first:normalize=0", music_chain(ctx, ff, plan, music, total, &mut c, &mut r.warnings)?),
        None => "[0:a]anull".into(),
    };
    if fi > 0.0 {
        graph.push_str(&format!(",afade=t=in:st=0:d={fi:.3}"));
    }
    if fo > 0.0 {
        graph.push_str(&format!(",afade=t=out:st={:.3}:d={fo:.3}", length - fo));
    }
    graph.push_str("[a]");
    c.args(["-filter_complex", &graph, "-map", "[a]", "-c:a", "pcm_f32le", "-f", "mov"]).arg(&program);
    ff.pipe(feeds, c, "接預覽聲音")?;
    let measure = |path: &Path| {
        let mut m = ff.command();
        ff.input(&mut m, path);
        levels(ff, m, "[0:a]", "")
    };
    let (before, _) = measure(&program)?;
    let silent = before <= -69.0;
    let mut gain = if silent { 0.0 } else { -14.0 - before };
    let mut ceiling = -2.0f64;
    let mut tries = 0;
    let (audio, loud, peak) = loop {
        tries += 1;
        let audio = g.part(&dest.with_file_name(format!("audio{}", temps.len())))?;
        temps.push(audio.clone());
        let limit = 10f64.powf(ceiling / 20.0);
        let chain = format!("[0:a]volume={gain:.2}dB,aresample=192000,alimiter=limit={limit:.5}:level=false:attack=5:release=50,aresample=48000[a]");
        let mut c = ff.command();
        ff.input(&mut c, &program);
        c.args(["-filter_complex", &chain, "-map", "[a]"]).args(AAC).args(["-f", "mp4"]).arg(&audio);
        ff.run(c, "調預覽聲音")?;
        let (loud, peak) = measure(&audio)?;
        if silent || ((loud + 14.0).abs() <= 0.5 && peak <= -1.0) || tries >= 5 {
            break (audio, loud, peak);
        }
        gain += -14.0 - loud;
        if peak > -1.0 {
            ceiling -= peak + 1.0 + 0.3;
        }
    };
    r.extra.insert("loudness_lufs".into(), round1(loud).into());
    r.extra.insert("peak_dbtp".into(), round1(peak).into());
    if silent {
        r.warnings.push("整支沒有聲音，沒有調響度。".into());
    } else if (loud + 14.0).abs() > 1.0 || peak > -1.0 {
        r.warnings.push(format!("響度沒有完全達標：實際 {loud:.1} LUFS、峰值 {peak:.1} dBTP（目標 -14、-1 以下）。"));
    }

    let part = g.part(dest)?;
    temps.push(part.clone());
    let mut c = ff.command();
    c.arg("-i").arg(&video).arg("-i").arg(&audio);
    c.args(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy", "-movflags", "+faststart", "-map_metadata", "-1", "-f", "mp4"]).arg(&part);
    ff.run(c, "合併預覽")?;
    *checks = ff.inspect(&part, total, width, height)?;
    verdict(checks)?;
    g.finish(&part, dest)
}

/// 整支預覽裡 0.5 秒以上的黑畫面（扣掉頭尾淡入淡出）。只提醒。
fn black_parts(ff: &Ff, video: &Path, plan: &Plan, length: f64) -> R<Vec<String>> {
    let starts = plan.starts();
    let mut c = ff.command();
    ff.input(&mut c, video);
    c.args(["-an", "-vf", "blackdetect=d=0.5:pix_th=0.05", "-f", "null", "-"]);
    let err = ff.run(c, "檢查黑畫面")?;
    let mut found = Vec::new();
    for line in err.lines() {
        let (Some(start), Some(end)) = (after(line, "black_start:"), after(line, "black_end:")) else { continue };
        let (mut a, mut b) = (start.max(plan.fade_in), end.min(length - plan.fade_out));
        for (clip, at) in plan.clips.iter().zip(&starts).filter(|c| c.0.is_card()) {
            let (from, to) = (*at as f64 / 30.0, (*at + clip.frames()) as f64 / 30.0);
            for (lo, hi) in [(from, from + FADE), (to - FADE, to)] {
                if a >= lo && a < hi {
                    a = hi;
                }
                if b > lo && b <= hi {
                    b = lo;
                }
            }
        }
        // 少一格以內的誤差算滿 0.5 秒
        if b - a < 0.5 - 1.0 / 30.0 {
            continue;
        }
        let mut hit = Vec::new();
        for (i, clip) in plan.clips.iter().enumerate() {
            let (at, next) = (starts[i], starts[i] + clip.frames());
            if (at as f64 / 30.0) < b - 0.001 && next as f64 / 30.0 > a + 0.001 {
                let lead = usize::from(plan.clips[0].is_card());
                hit.push(if clip.is_card() { clip.src.clone() } else { format!("第 {} 段「{}」", i + 1 - lead, clip.section) });
            }
        }
        found.push(format!("預覽 {} 到 {} 是黑畫面（{}）。如果不是故意的，請改那一段的 in、out。", clock(a), clock(b), hit.join("、")));
    }
    Ok(found)
}

fn safe_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).take(40).collect();
    let s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        "段".into()
    } else {
        s
    }
}

fn srt_time(t: f64) -> String {
    let ms = (t * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// 新建；已經有而且內容一樣就算做好；不一樣就停。
fn write_same(ctx: &Ctx, dest: &Path, text: &str) -> R<()> {
    let bytes = format!("\u{feff}{text}").into_bytes();
    if dest.is_file() {
        if std::fs::read(dest)? != bytes {
            return fail(2, format!("{} 已經有了而且內容不同（是不是換過 --handles？），不覆蓋。", dest.display()));
        }
    } else {
        ctx.guard.write_new(dest, &bytes)?;
    }
    ctx.record(dest)
}

fn note_text(ctx: &mut Ctx, path: &Path) -> R<()> {
    let size = path.metadata()?.len();
    ctx.note_file(path, vec![Check::new("檔案大小", size > 0, "大於 0", size)], None);
    Ok(())
}

/// 錄音沒有畫面資訊，只拿檔名。
fn source_name(ctx: &Ctx, id: &str) -> R<String> {
    ctx.project.files.iter().find(|f| f.id.as_deref() == Some(id)).map(|f| f.path.clone()).ok_or_else(|| Fail::new(2, format!("沒有這個編號：{id}")))
}

pub fn export(ctx: &mut Ctx, a: &Args) -> R<Reply> {
    let handles = a.number("--handles", 0.0, 10.0)?.unwrap_or(1.0);
    let ff = Ff::find(a.threads()?)?;
    let mut r = Reply::default();
    let snapshot = ctx.roll_call(false, &mut r.warnings)?;
    plan::ready_photos(ctx)?;
    let (n, plan, warnings) = plan::load(ctx, a.value("--plan"))?;
    r.warnings.extend(warnings);
    ctx.check_tag = Some(format!("v{n:02}"));
    check_readable(ctx, &ff, &plan)?;
    plan::check_streams(ctx, &plan, &mut r.warnings)?;
    let plan = plan.with_cards();
    let dir = ctx.guard.dir(&format!("6_小段/v{n:02}"))?;
    let [width, height] = plan.size;

    struct Item {
        clip: Clip,
        source: PathBuf,
        info: MediaInfo,
        original: String,
        from: f64,
        frames: u64,
        dest: PathBuf,
        titles: Option<Titles>,
    }
    let lead = usize::from(plan.clips.first().is_some_and(Clip::is_card));
    let mut items = Vec::new();
    for (i, clip) in plan.clips.iter().enumerate() {
        if clip.is_card() {
            let number = if clip.src == OPENING { "000" } else { "999" };
            let found = titles(ctx, &plan, &clip.src)?;
            let background = if clip.src == ENDING { &plan.ending } else { &plan.opening };
            let original = background.as_ref().and_then(|c| c.background.clone()).unwrap_or_default();
            let dest = dir.join(format!("{number}_{}.mp4", clip.src));
            items.push(Item { clip: clip.clone(), source: PathBuf::new(), info: MediaInfo::default(), original, from: 0.0, frames: clip.frames(), dest, titles: Some(found) });
            continue;
        }
        let (source, info, original) = source_of(ctx, &clip.src)?;
        // 照片不用前後多留，長度就是 seconds。
        let (from, frames) = if clip.motion.is_some() {
            (0.0, clip.frames())
        } else {
            let from = (clip.start - handles).max(0.0);
            // 前後多留的部分也不能伸進讀不到的地方。
            let readable = ctx.readable(&ff, &original)?;
            let limit = readable.short_at(info.duration, clip.sound).or_else(|| readable.picture_end(info.duration)).unwrap_or(info.duration);
            let to = (clip.end + handles).min(limit).max(clip.end);
            (from, ((to - from) * 30.0).round() as u64)
        };
        let dest = dir.join(format!("{:03}_{}.mp4", i + 1 - lead, safe_name(&clip.section)));
        items.push(Item { clip: clip.clone(), source, info, original, from, frames, dest, titles: None });
    }
    let remaining: u64 = items.iter().filter(|i| !i.dest.exists()).map(|i| i.frames).sum();
    need_space(&ctx.guard.work, remaining * 150_000)?;
    let leftovers = std::fs::read_dir(&dir)?.filter_map(Result::ok).filter(|e| e.file_name().to_string_lossy().ends_with(".part")).count();
    if leftovers > 0 {
        r.warnings.push(format!("有 {leftovers} 個上次中斷留下的 .part 暫存檔，不算成品，這次重做。"));
    }
    let (mut made, mut kept) = (0, 0);
    let marks = if plan.show_sections == Some(true) { section_marks(&plan) } else { Vec::new() };
    let mut texts = if marks.is_empty() && !plan.clips.iter().any(Clip::is_card) { None } else { Some(Texts::new(&ctx.guard, &dir, &plan.font_path()?)?) };
    for (i, item) in items.iter().enumerate() {
        if item.dest.symlink_metadata().is_ok() {
            let mut checks = Vec::new();
            let checked = ff.inspect(&item.dest, item.frames, width, height).and_then(|list| {
                checks = list;
                verdict(&checks)
            });
            ctx.note_file(&item.dest, checks, checked.as_ref().err());
            checked.map_err(|e| Fail::new(2, format!("{} 已經有了但是不對（{}）。不覆蓋，請把它改名或移走再做。", item.dest.display(), e.errors.join("；"))))?;
            kept += 1;
        } else {
            eprintln!("小段：第 {}/{} 段…", i + 1, items.len());
            let mut checks = Vec::new();
            let made_it = match (&item.titles, texts.as_mut()) {
                (Some(found), Some(texts)) => {
                    let part = ctx.guard.part(&item.dest)?;
                    let made = card::render(&ff, texts, &found.card(item.frames), plan.size, "medium", 18, rate_cap(width, height, CAP_PIECE), false, &part)
                        .and_then(|_| ff.inspect(&part, item.frames, width, height))
                        .and_then(|list| {
                            checks = list;
                            verdict(&checks)
                        })
                        .and_then(|_| ctx.guard.finish(&part, &item.dest));
                    if made.is_err() {
                        ctx.guard.discard(&part)?;
                    }
                    made
                }
                _ => {
                    let seg = Segment { source: &item.source, info: &item.info, start: item.from, frames: item.frames, width, height, sound: item.clip.sound, motion: item.clip.motion.as_deref() };
                    ff.render_to(&ctx.guard, &seg, "medium", 18, CAP_PIECE, &item.dest, &mut checks, None)
                }
            };
            ctx.note_file(&item.dest, checks, made_it.as_ref().err());
            made_it?;
            made += 1;
        }
        ctx.record(&item.dest)?;
        r.outputs.push(item.dest.to_string_lossy().into_owned());
        snapshot.quick_check()?;
    }

    // 段名另出透明圖，不壓在小段裡。
    if let Some(texts) = texts.as_mut() {
        let mut names: Vec<(String, String)> = Vec::new();
        for (_, _, section) in &marks {
            if names.iter().any(|n| &n.0 == section) {
                continue;
            }
            let base = safe_name(section);
            let mut file = format!("段名_{base}.png");
            let mut k = 1;
            while names.iter().any(|n| n.1 == file) {
                k += 1;
                file = format!("段名_{base}_{k}.png");
            }
            names.push((section.clone(), file));
        }
        if !names.is_empty() {
            let folder = ctx.guard.dir(&format!("6_小段/v{n:02}/字卡"))?;
            for (section, file) in names {
                let dest = folder.join(file);
                let part = ctx.guard.part(&dest)?;
                let made = card::title_png(&ff, texts, &section, plan.size, &part).and_then(|_| {
                    if dest.symlink_metadata().is_err() {
                        ctx.guard.finish(&part, &dest)
                    } else if std::fs::read(&dest)? != std::fs::read(&part)? {
                        fail(2, format!("{} 已經有了而且內容不同，不覆蓋。", dest.display()))
                    } else {
                        Ok(())
                    }
                });
                ctx.guard.discard(&part)?;
                made?;
                note_text(ctx, &dest)?;
                ctx.record(&dest)?;
                r.outputs.push(dest.to_string_lossy().into_owned());
            }
        }
        texts.discard()?;
    }

    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut tsv = String::from("序號\t檔名\t段名\t來源編號\t來源檔名\t原片起\t原片訖\t小段裡開始\t小段裡結束\t總長\r\n");
    let mut srt = String::new();
    let (starts, mut cue) = (plan.starts(), 0);
    for (i, item) in items.iter().enumerate() {
        let c = &item.clip;
        let inside = c.start - item.from;
        let name = item.dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let number = if c.is_card() { c.src.clone() } else { (i + 1 - lead).to_string() };
        tsv.push_str(&format!(
            "{number}\t{name}\t{}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\r\n",
            clean(&c.section), c.src, clean(&item.original), c.start, c.end, inside, inside + (c.end - c.start), item.frames as f64 / 30.0
        ));
        let timeline = starts[i];
        let next = starts.get(i + 1).copied().unwrap_or(timeline + c.frames());
        if !c.text.trim().is_empty() {
            cue += 1;
            // 字幕的時間照預覽；空行會切斷一則字幕，拿掉。
            let text: Vec<&str> = c.text.lines().filter(|l| !l.trim().is_empty()).collect();
            srt.push_str(&format!("{cue}\r\n{} --> {}\r\n{}\r\n\r\n", srt_time(timeline as f64 / 30.0), srt_time(next as f64 / 30.0), text.join("\r\n")));
        }
    }
    if let Some(music) = &plan.music {
        let files: Vec<String> = music.ids().iter().map(|id| Ok(format!("{id} {}", clean(&source_name(ctx, id)?)))).collect::<R<_>>()?;
        tsv.push_str(&format!("配樂（沒有混進小段）\t{}\t有現場聲的地方壓低 {} dB\r\n", files.join("、"), music.duck()));
    }
    let table = dir.join("剪輯表.tsv");
    write_same(ctx, &table, &tsv)?;
    note_text(ctx, &table)?;
    r.outputs.push(table.to_string_lossy().into_owned());
    if cue > 0 {
        let path = dir.join("剪輯表.srt");
        write_same(ctx, &path, &srt)?;
        note_text(ctx, &path)?;
        r.outputs.push(path.to_string_lossy().into_owned());
    }
    ctx.roll_call(false, &mut Vec::new())?;
    r.message = format!("小段好了（v{n:02}）：新做 {made} 段，之前做好的 {kept} 段。拖進剪映接著做。");
    r.warnings.extend(ff.note());
    Ok(r)
}
