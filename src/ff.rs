//! ffmpeg／ffprobe 呼叫、探測、濾鏡、輸出核對。
use crate::out::Guard;
use crate::util::{even, fail, Fail, DISK_FULL, R};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct MediaInfo {
    pub duration: f64,
    /// 轉正後、像素校正後的寬高
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
    pub hdr: bool,
    pub transfer: String,
    pub matrix: String,
    pub shot_time: Option<String>,
    /// 照片才有：怎麼讀它。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photo: Option<PhotoSource>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PhotoSource {
    pub demuxer: String,
    /// 濾鏡圖裡要接哪一路（切塊的 HEIC 要接拼好的那一組）。
    pub map: String,
}

/// 一項核對：要多少、量到多少。
#[derive(Serialize)]
pub struct Check {
    pub name: String,
    pub ok: bool,
    pub want: Value,
    pub got: Value,
}

impl Check {
    pub fn new(name: &str, ok: bool, want: impl Serialize, got: impl Serialize) -> Check {
        let value = |v: Result<Value, serde_json::Error>| v.unwrap_or_else(|e| Value::String(format!("寫不出來：{e}")));
        Check { name: name.into(), ok, want: value(serde_json::to_value(want)), got: value(serde_json::to_value(got)) }
    }
}

/// 實際解得出來的長度（秒），照時間戳算。
#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct Readable {
    pub video: f64,
    pub audio: Option<f64>,
    /// 檔頭寫的那一路自己的長度；MKV 這類沒寫。
    #[serde(default)]
    pub video_declared: Option<f64>,
    #[serde(default)]
    pub audio_declared: Option<f64>,
}

impl Readable {
    /// 後面讀不到時回傳只讀到第幾秒（少超過 1 秒而且超過 2% 才算）。
    /// 檔頭有寫那一路的長度就跟自己比；沒寫的，畫面和聲音取讀得遠的跟片長比。`sound`：要不要看聲音那一路。
    pub fn short_at(&self, duration: f64, sound: bool) -> Option<f64> {
        let short = |want: f64, got: f64| (want - got > 1.0 && want - got > want * 0.02).then_some(got);
        let video = self.video_declared.and_then(|d| short(d, self.video));
        let audio = self.audio.filter(|_| sound).zip(self.audio_declared).and_then(|(a, d)| short(d, a));
        let undeclared = self.video_declared.is_none() || (self.audio.is_some() && self.audio_declared.is_none());
        let both = if undeclared { short(duration, self.video.max(self.audio.unwrap_or(0.0))) } else { None };
        [video, audio, both].into_iter().flatten().reduce(f64::min)
    }

    /// 畫面已經結束、只剩聲音時，回傳畫面到第幾秒。
    pub fn picture_end(&self, duration: f64) -> Option<f64> {
        let only_sound = self.audio.is_some_and(|a| a > self.video + 0.1);
        (only_sound && self.video < duration - 0.1 && self.short_at(duration, true).is_none()).then_some(self.video)
    }
}

pub fn short_message(end: f64) -> String {
    format!("後面讀不到，只讀到第 {:.1} 秒", end)
}

/// framecrc 的文字 → 每一路最後一格結束的時間。第 0 路是畫面、第 1 路是聲音。
fn read_to(text: &str, has_audio: bool) -> Readable {
    let mut base = [0.0f64; 2];
    let mut end = [0.0f64; 2];
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("#tb ") {
            if let Some((i, (a, b))) = rest.split_once(": ").and_then(|(i, f)| Some((i.parse::<usize>().ok()?, f.trim().split_once('/')?))) {
                if let (true, Ok(a), Ok(b)) = (i < 2, a.parse::<f64>(), b.parse::<f64>()) {
                    base[i] = a / b;
                }
            }
        } else if !line.starts_with('#') {
            let mut f = line.split(',').map(str::trim);
            let (Some(i), _, Some(pts), Some(len)) = (f.next(), f.next(), f.next(), f.next()) else { continue };
            if let (Ok(i), Ok(pts), Ok(len)) = (i.parse::<usize>(), pts.parse::<f64>(), len.parse::<f64>()) {
                if i < 2 {
                    end[i] = end[i].max((pts + len) * base[i]);
                }
            }
        }
    }
    Readable { video: end[0], audio: has_audio.then_some(end[1]), video_declared: None, audio_declared: None }
}

/// 多開一路輸出：解出來的每一格的時間戳寫到標準輸出。
fn crc_output(c: &mut Command, has_audio: bool) {
    c.args(["-map", "0:v:0"]);
    if has_audio {
        c.args(["-map", "0:a:0"]);
    }
    c.args(["-vf", "scale=8:8:flags=neighbor", "-fps_mode", "passthrough", "-c:v", "rawvideo", "-c:a", "pcm_s16le", "-f", "framecrc", "pipe:1"]);
}

pub struct Ff {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    pub from_env: bool,
    pub threads: Option<u32>,
}

/// 讀素材只准開本機檔，而且只認真正的影音格式：
/// 播放清單（HLS、DASH、concat…）會叫 ffmpeg 再去開別的檔或網址，一律不讀。
const LOCAL_ONLY: [&str; 4] = ["-protocol_whitelist", "file", "-format_whitelist", "mov,matroska,avi,mpegts,mpeg,wav,w64,mp3,aac,flac,ogg"];

fn tail(err: &str) -> String {
    let lines: Vec<&str> = err.lines().filter(|l| !l.trim().is_empty()).collect();
    lines[lines.len().saturating_sub(8)..].join(" / ")
}

/// ffmpeg 失敗：硬碟滿要認出來（結束碼 3）。
fn broke<T>(what: &str, err: &str) -> R<T> {
    if err.contains("No space left on device") || err.contains("not enough space on the disk") {
        return fail(3, format!("{DISK_FULL}（{what}時）"));
    }
    fail(1, format!("{what}失敗。ffmpeg 最後幾行：{}", tail(err)))
}

impl Ff {
    pub fn find(threads: Option<u32>) -> R<Ff> {
        let env = std::env::var_os("VKIT_FFMPEG_DIR").filter(|v| !v.is_empty());
        let from_env = env.is_some();
        let dir = match env {
            Some(v) => PathBuf::from(v),
            None => std::env::current_exe()?.parent().map(|p| p.join("ffmpeg").join("bin")).ok_or_else(|| Fail::new(3, "找不到程式所在資料夾"))?,
        };
        let ff = Ff { ffmpeg: dir.join("ffmpeg.exe"), ffprobe: dir.join("ffprobe.exe"), from_env, threads };
        if !ff.ffmpeg.is_file() || !ff.ffprobe.is_file() {
            return fail(3, format!("找不到 ffmpeg.exe 和 ffprobe.exe（應該在 {}）。只缺這個，不用裝別的。做法在「說明\\第一次使用.md」的第 3 步：下載 ffmpeg，把它的 bin 資料夾放進 vkit.exe 旁邊的 ffmpeg 資料夾。", dir.display()));
        }
        Ok(ff)
    }

    pub fn note(&self) -> Option<String> {
        self.from_env.then(|| format!("使用 VKIT_FFMPEG_DIR 指定的 ffmpeg：{}", self.ffmpeg.display()))
    }

    pub fn command(&self) -> Command {
        let mut c = Command::new(&self.ffmpeg);
        c.args(["-hide_banner", "-nostdin", "-n", "-nostats"]).stdin(Stdio::null());
        if let Some(t) = self.threads {
            let t = t.to_string();
            c.args(["-filter_threads", &t, "-filter_complex_threads", &t]);
        }
        c
    }

    /// 放在輸出前面管編碼。x264 每多一條執行緒就多佔一份畫格記憶體（1080p 約 30 MB），
    /// 核心多的電腦讓它自己決定會超過 1.5 GB，所以最多 ENCODE_THREADS 條。
    pub fn encoder_args(&self, c: &mut Command) {
        let cores = || std::thread::available_parallelism().map_or(ENCODE_THREADS, |n| n.get() as u32);
        let t = self.threads.unwrap_or_else(cores).min(ENCODE_THREADS);
        c.args(["-threads", &t.to_string()]);
    }

    /// --threads 有給才傳。放在 -i 前面管解碼、放在輸出前面管編碼。
    pub fn thread_args(&self, c: &mut Command) {
        if let Some(t) = self.threads {
            c.args(["-threads", &t.to_string()]);
        }
    }

    pub fn input(&self, c: &mut Command, path: &Path) {
        self.thread_args(c);
        c.args(LOCAL_ONLY).arg("-i").arg(path);
    }

    /// 跑完回傳 (標準輸出, 標準錯誤)；失敗帶出最後幾行。
    pub fn run_full(&self, mut c: Command, what: &str) -> R<(Vec<u8>, String)> {
        let o = c.output().map_err(|e| Fail::new(3, format!("叫不動 ffmpeg：{e}")))?;
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        if !o.status.success() {
            return broke(what, &err);
        }
        Ok((o.stdout, err))
    }

    pub fn run(&self, c: Command, what: &str) -> R<String> {
        Ok(self.run_full(c, what)?.1)
    }

    /// 把資料從標準輸入餵給 ffmpeg，拿回標準輸出。
    pub fn filter_bytes(&self, mut c: Command, input: Vec<u8>, what: &str) -> R<Vec<u8>> {
        c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| Fail::new(3, format!("叫不動 ffmpeg：{e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| Fail::new(1, "沒有標準輸入"))?;
        let writer = std::thread::spawn(move || stdin.write_all(&input));
        let o = child.wait_with_output()?;
        let written = writer.join().map_err(|_| Fail::new(1, "餵資料給 ffmpeg 時中斷"))?;
        if !o.status.success() || written.is_err() {
            return broke(what, &String::from_utf8_lossy(&o.stderr));
        }
        Ok(o.stdout)
    }

    /// 把好幾個指令的標準輸出接力餵給同一個指令：一次只開一個來源，記憶體不會跟著段數長。
    pub fn pipe(&self, feeds: Vec<Command>, mut sink: Command, what: &str) -> R<()> {
        sink.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut child = sink.spawn().map_err(|e| Fail::new(3, format!("叫不動 ffmpeg：{e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| Fail::new(1, "沒有標準輸入"))?;
        let mut errp = child.stderr.take().ok_or_else(|| Fail::new(1, "沒有標準錯誤"))?;
        let errt = std::thread::spawn(move || {
            let mut v = Vec::new();
            errp.read_to_end(&mut v).map(|_| v)
        });
        let mut wrong = None;
        for mut feed in feeds {
            feed.stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut source = match feed.spawn() {
                Ok(s) => s,
                Err(e) => {
                    wrong = Some(Fail::new(3, format!("叫不動 ffmpeg：{e}")));
                    break;
                }
            };
            let Some(mut out) = source.stdout.take() else {
                wrong = Some(Fail::new(1, "沒有標準輸出"));
                break;
            };
            // -v error：來源只會寫錯誤訊息，量很小，不會塞住。
            let copied = std::io::copy(&mut out, &mut stdin);
            drop(out);
            if copied.is_err() {
                let _ = source.kill();
            }
            let done = source.wait_with_output()?;
            if copied.is_err() {
                break;
            }
            if !done.status.success() {
                wrong = Some(broke::<()>(what, &String::from_utf8_lossy(&done.stderr)).err().unwrap_or_else(|| Fail::new(1, "ffmpeg 失敗")));
                break;
            }
        }
        if wrong.is_some() {
            let _ = child.kill();
        }
        drop(stdin);
        let status = child.wait()?;
        let err = errt.join().map_err(|_| Fail::new(1, "讀 ffmpeg 訊息時中斷"))??;
        if let Some(e) = wrong {
            return Err(e);
        }
        if !status.success() {
            return broke(what, &String::from_utf8_lossy(&err));
        }
        Ok(())
    }

    /// 邊跑邊讀固定大小的畫格；回傳標準錯誤。
    pub fn frames(&self, mut c: Command, size: usize, what: &str, mut each: impl FnMut(&[u8])) -> R<String> {
        c.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().map_err(|e| Fail::new(3, format!("叫不動 ffmpeg：{e}")))?;
        let mut out = child.stdout.take().ok_or_else(|| Fail::new(1, "沒有標準輸出"))?;
        let mut errp = child.stderr.take().ok_or_else(|| Fail::new(1, "沒有標準錯誤"))?;
        let errt = std::thread::spawn(move || {
            let mut v = Vec::new();
            errp.read_to_end(&mut v).map(|_| v)
        });
        let mut buf = vec![0u8; size];
        let mut filled = 0;
        loop {
            let n = out.read(&mut buf[filled..])?;
            if n == 0 {
                break;
            }
            filled += n;
            if filled == size {
                each(&buf);
                filled = 0;
            }
        }
        let status = child.wait()?;
        let err = errt.join().map_err(|_| Fail::new(1, "讀 ffmpeg 訊息時中斷"))??;
        let err = String::from_utf8_lossy(&err).into_owned();
        if !status.success() {
            return broke(what, &err);
        }
        Ok(err)
    }

    /// 整支解一次，看實際讀得到第幾秒。
    pub fn readable(&self, path: &Path, has_audio: bool) -> R<Readable> {
        let mut c = self.command();
        self.input(&mut c, path);
        crc_output(&mut c, has_audio);
        let (stdout, _) = self.run_full(c, "檢查讀不讀得完")?;
        let mut value = read_to(&String::from_utf8_lossy(&stdout), has_audio);
        self.declared(path, &mut value)?;
        Ok(value)
    }

    fn declared(&self, path: &Path, into: &mut Readable) -> R<()> {
        let d = self.probe_json(path, false)?;
        let length = |kind| stream(&d, kind).and_then(|s| num(&s["duration"])).filter(|x| *x > 0.0);
        into.video_declared = length("video");
        into.audio_declared = length("audio");
        Ok(())
    }

    pub fn probe_json(&self, path: &Path, count: bool) -> R<Value> {
        let mut c = Command::new(&self.ffprobe);
        c.args(["-v", "error", "-show_streams", "-show_format", "-of", "json"]).stdin(Stdio::null());
        if count {
            c.arg("-count_packets");
        }
        c.args(LOCAL_ONLY).arg(path);
        let o = c.output().map_err(|e| Fail::new(3, format!("叫不動 ffprobe：{e}")))?;
        if !o.status.success() {
            return fail(1, format!("ffprobe 讀不了：{}", tail(&String::from_utf8_lossy(&o.stderr))));
        }
        Ok(serde_json::from_slice(&o.stdout)?)
    }

    pub fn probe(&self, path: &Path) -> R<MediaInfo> {
        let d = self.probe_json(path, false)?;
        let v = stream(&d, "video").ok_or_else(|| Fail::new(1, "沒有畫面"))?;
        let duration = num(&v["duration"]).or_else(|| num(&d["format"]["duration"])).unwrap_or(0.0);
        let (mut w, h) = (v["width"].as_u64().unwrap_or(0) as f64, v["height"].as_u64().unwrap_or(0) as f64);
        if duration <= 0.0 || w < 1.0 || h < 1.0 {
            return fail(1, "讀不到長度或畫面大小");
        }
        if let Some((a, b)) = v["sample_aspect_ratio"].as_str().and_then(|s| s.split_once(':')) {
            let (a, b) = (a.parse::<f64>().unwrap_or(0.0), b.parse::<f64>().unwrap_or(0.0));
            if a > 0.0 && b > 0.0 {
                w = w * a / b;
            }
        }
        let rotation = rotation_of(v);
        let (w, h) = if (rotation.abs().round() as i64) % 180 == 90 { (h, w) } else { (w, h) };
        let fps = v["avg_frame_rate"].as_str().and_then(|s| s.split_once('/')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).filter(|x| x.is_finite()).unwrap_or(0.0);
        let transfer = v["color_transfer"].as_str().unwrap_or("").to_string();
        Ok(MediaInfo {
            duration,
            width: w.round() as u32,
            height: h.round() as u32,
            fps,
            has_audio: stream(&d, "audio").is_some(),
            hdr: transfer == "arib-std-b67" || transfer == "smpte2084",
            transfer,
            matrix: v["color_space"].as_str().unwrap_or("").to_string(),
            shot_time: d["format"]["tags"]["creation_time"].as_str().map(str::to_string),
            photo: None,
        })
    }

    /// 照片一律指定讀法、只開本機檔：不讓 ffmpeg 自己猜成播放清單。
    pub(crate) fn photo_input(&self, c: &mut Command, path: &Path, demuxer: &str) {
        self.thread_args(c);
        c.args(["-protocol_whitelist", "file", "-f", demuxer, "-i"]).arg(path);
    }

    pub fn probe_photo(&self, path: &Path, demuxer: &str) -> R<Value> {
        let mut c = Command::new(&self.ffprobe);
        c.args(["-v", "error", "-show_streams", "-show_stream_groups", "-of", "json", "-protocol_whitelist", "file", "-f", demuxer]).arg(path).stdin(Stdio::null());
        let o = c.output().map_err(|e| Fail::new(3, format!("叫不動 ffprobe：{e}")))?;
        if !o.status.success() {
            return fail(1, format!("ffprobe 讀不了：{}", tail(&String::from_utf8_lossy(&o.stderr))));
        }
        Ok(serde_json::from_slice(&o.stdout)?)
    }

    /// 整張解一次，回傳轉正後的寬高。解的時候有任何毛病就算讀不出來。
    pub fn photo_size(&self, path: &Path, source: &PhotoSource) -> R<(u32, u32)> {
        let mut c = self.command();
        c.args(["-xerror", "-err_detect", "explode"]);
        self.photo_input(&mut c, path, &source.demuxer);
        c.args(["-filter_complex", &format!("{}showinfo[o]", source.map), "-map", "[o]", "-frames:v", "1", "-f", "null", "pipe:1"]);
        let (_, err) = self.run_full(c, "讀照片")?;
        err.lines()
            .filter(|l| l.contains("Parsed_showinfo"))
            .find_map(|l| l.split(" s:").nth(1)?.split_whitespace().next()?.split_once('x'))
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .ok_or_else(|| Fail::new(1, "讀不到照片畫面"))
    }

    /// 照片轉正後過一段濾鏡，拿回一格原始畫素。`dir`：寫字要在字型資料夾裡跑。
    pub fn photo_frame(&self, path: &Path, info: &MediaInfo, filter: &str, pixels: &str, what: &str, dir: Option<&Path>) -> R<Vec<u8>> {
        let source = info.photo.as_ref().ok_or_else(|| Fail::new(1, "project.json 缺這張照片的資料"))?;
        let mut c = self.command();
        if let Some(d) = dir {
            c.current_dir(d);
        }
        self.photo_input(&mut c, path, &source.demuxer);
        c.args(["-filter_complex", &format!("{}{filter}[o]", source.map), "-map", "[o]", "-frames:v", "1", "-f", "rawvideo", "-pix_fmt", pixels, "pipe:1"]);
        Ok(self.run_full(c, what)?.0)
    }
}

pub fn stream<'a>(d: &'a Value, kind: &str) -> Option<&'a Value> {
    d["streams"].as_array()?.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
}
pub fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}
fn rotation_of(v: &Value) -> f64 {
    v["side_data_list"].as_array().and_then(|a| a.iter().find_map(|x| num(&x["rotation"]))).or_else(|| num(&v["tags"]["rotate"])).unwrap_or(0.0)
}

/// 放進 w×h 框裡的最大偶數尺寸。
pub fn fit(info: &MediaInfo, w: u32, h: u32) -> (u32, u32) {
    let (sw, sh) = (info.width as f64, info.height as f64);
    let k = (w as f64 / sw).min(h as f64 / sh);
    let (mut fw, mut fh) = (even(sw * k).min(w), even(sh * k).min(h));
    if (fw as i64 - w as i64).abs() <= 4 {
        fw = w;
    }
    if (fh as i64 - h as i64).abs() <= 4 {
        fh = h;
    }
    (fw, fh)
}

/// 縮到 fw×fh，轉成 BT.709 8-bit（HDR 先線性化再 tonemap）。
pub fn color_chain(info: &MediaInfo, fw: u32, fh: u32) -> String {
    let tags = "setsar=1,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";
    if info.hdr {
        format!("scale={fw}:{fh},zscale=tin={}:min=bt2020nc:pin=bt2020:t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,{tags}", info.transfer)
    } else {
        let matrix = match info.matrix.as_str() {
            "bt709" => "bt709",
            "smpte170m" | "bt470bg" => "bt601",
            "bt2020nc" | "bt2020c" => "bt2020",
            "smpte240m" => "smpte240m",
            _ if info.width >= 1280 || info.height >= 720 => "bt709",
            _ => "bt601",
        };
        format!("scale={fw}:{fh}:in_color_matrix={matrix}:out_color_matrix=bt709:out_range=tv,{tags}")
    }
}

pub struct Segment<'a> {
    pub source: &'a Path,
    pub info: &'a MediaInfo,
    pub start: f64,
    pub frames: u64,
    pub width: u32,
    pub height: u32,
    pub sound: bool,
    /// 照片才有：怎麼動（in、out、left、right、none）。
    pub motion: Option<&'a str>,
}

const ENCODE_THREADS: u32 = 16;
pub const H264: [&str; 12] = ["-profile:v", "high", "-pix_fmt", "yuv420p", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709", "-color_range", "tv"];
pub const AAC: [&str; 8] = ["-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-ac", "2"];

/// 每像素每秒的位元上限：畫面再雜，檔案大小也估得到（crf 照舊，只限最高碼率）。
pub const CAP_PROXY: u64 = 10;
pub const CAP_PREVIEW: u64 = 5;
pub const CAP_PIECE: u64 = 15;
pub const CAP_TEMP: u64 = 20;

pub fn rate_cap(width: u32, height: u32, cap: u64) -> [String; 4] {
    let rate = width as u64 * height as u64 * cap;
    ["-maxrate".into(), rate.to_string(), "-bufsize".into(), (rate * 2).to_string()]
}

/// 有照片時用：照片雜訊多、又常常只有一兩秒，緩衝要小，整段平均才不會超過上限。
pub fn tight_cap(width: u32, height: u32, cap: u64) -> [String; 4] {
    let rate = width as u64 * height as u64 * cap;
    ["-maxrate".into(), (rate * 8 / 10).to_string(), "-bufsize".into(), (rate * 2 / 10).to_string()]
}

/// 照片的推移：在兩倍大的畫布上取一塊，每格位置不是整數也可以（不會一格一格抖）。
/// 放大、平移都不超過 6%。
fn motion_filter(motion: &str, frames: u64) -> String {
    let p = format!("min(on/{},1)", frames.saturating_sub(1).max(1));
    // k：放大倍率；at：左右位置（0＝靠左、1＝靠右）
    let (k, at) = match motion {
        "in" => (format!("(1+0.06*{p})"), "0.5".to_string()),
        "out" => (format!("(1.06-0.06*{p})"), "0.5".to_string()),
        "left" => ("1.06".to_string(), format!("(1-{p})")),
        "right" => ("1.06".to_string(), p),
        _ => return String::new(),
    };
    let left = format!("(W-W/{k})*{at}");
    let right = format!("{left}+W/{k}");
    let top = format!("(H-H/{k})/2");
    let bottom = format!("{top}+H/{k}");
    format!("perspective=x0='{left}':y0='{top}':x1='{right}':y1='{top}':x2='{left}':y2='{bottom}':x3='{right}':y3='{bottom}':interpolation=cubic:eval=frame,")
}

impl Ff {
    /// 把原片的一段轉成固定規格（剛好 frames 格、frames×1600 個聲音取樣）。
    /// `pcm` 是預覽用的中間檔：聲音不壓縮。
    pub fn render(&self, s: &Segment, preset: &str, crf: u32, cap: u64, pcm: bool, dest: &Path, mut measured: Option<&mut Option<Readable>>) -> R<()> {
        if let Some(motion) = s.motion {
            return self.render_photo(s, motion, preset, crf, cap, pcm, dest);
        }
        let pre = (s.start - 2.0).max(0.0);
        let off = s.start - pre;
        let length = s.frames as f64 / 30.0;
        let mut c = self.command();
        c.args(["-ss", &format!("{pre:.4}"), "-t", &format!("{:.4}", off + length + 6.0)]);
        self.input(&mut c, s.source);
        let silent = !(s.sound && s.info.has_audio);
        if silent {
            c.args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
        }
        let (fw, fh) = fit(s.info, s.width, s.height);
        let mut graph = format!(
            "[0:v:0]fps=30:start_time={off:.4},tpad=stop_mode=clone:stop_duration={:.3},trim=end_frame={},setpts=PTS-STARTPTS,{}",
            length + 6.0,
            s.frames,
            color_chain(s.info, fw, fh)
        );
        if (fw, fh) != (s.width, s.height) {
            let (w, h) = (s.width, s.height);
            graph.push_str(&format!(",split[bg][fg];[bg]scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},boxblur=20:2[blur];[blur][fg]overlay=(W-w)/2:(H-h)/2,setsar=1,format=yuv420p"));
        }
        graph.push_str("[v];");
        let whole_file = measured.is_some();
        let samples = s.frames * 1600;
        if silent {
            graph.push_str(&format!("[1:a]atrim=end_sample={samples}[a]"));
        } else {
            graph.push_str(&format!("[0:a:0]aresample=48000:async=1:first_pts=0,aformat=channel_layouts=stereo,atrim=start={off:.4},asetpts=PTS-STARTPTS,apad,atrim=end_sample={samples}[a]"));
        }
        c.args(["-filter_complex", &graph]);
        if whole_file {
            crc_output(&mut c, s.info.has_audio);
        }
        let stdout = self.encode(c, preset, crf, rate_cap(s.width, s.height, cap), pcm, dest)?;
        if let Some(out) = measured.as_mut() {
            **out = Some(read_to(&String::from_utf8_lossy(&stdout), s.info.has_audio));
        }
        made_something(dest)
    }

    /// 接在濾鏡圖後面的共同輸出設定（畫面叫 [v]、聲音叫 [a]）。
    pub(crate) fn encode(&self, mut c: Command, preset: &str, crf: u32, limit: [String; 4], pcm: bool, dest: &Path) -> R<Vec<u8>> {
        c.args(["-map", "[v]", "-map", "[a]", "-r", "30", "-fps_mode", "cfr"]);
        self.encoder_args(&mut c);
        c.args(["-c:v", "libx264", "-preset", preset, "-crf", &crf.to_string()]).args(limit).args(H264);
        if pcm {
            c.args(["-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2"]);
        } else {
            c.args(AAC).args(["-movflags", "+faststart"]);
        }
        c.args(["-map_metadata", "-1", "-map_chapters", "-1", "-f", if pcm { "mov" } else { "mp4" }]).arg(dest);
        Ok(self.run_full(c, "轉檔")?.0)
    }

    /// 一張照片 → 剛好 frames 格、沒有聲音。先在兩倍大的畫布排好（只算一次），再逐格取景。
    #[allow(clippy::too_many_arguments)]
    fn render_photo(&self, s: &Segment, motion: &str, preset: &str, crf: u32, cap: u64, pcm: bool, dest: &Path) -> R<()> {
        let source = s.info.photo.as_ref().ok_or_else(|| Fail::new(1, "project.json 缺這張照片的資料"))?;
        let (w, h) = (s.width, s.height);
        let (bw, bh) = (w * 2, h * 2);
        let (fw, fh) = fit(s.info, bw, bh);
        let mut c = self.command();
        self.photo_input(&mut c, s.source, &source.demuxer);
        c.args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
        let mut graph = format!("{}{}", source.map, color_chain(s.info, fw, fh));
        if (fw, fh) != (bw, bh) {
            graph.push_str(&format!(",split[bg][fg];[bg]scale={bw}:{bh}:force_original_aspect_ratio=increase,crop={bw}:{bh},boxblur=40:2[blur];[blur][fg]overlay=(W-w)/2:(H-h)/2,setsar=1,format=yuv420p"));
        }
        graph.push_str(&format!(
            ",loop=loop=-1:size=1,setpts=N/(30*TB),fps=30,trim=end_frame={},{}scale={w}:{h}:flags=bicubic,setsar=1,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709[v];[1:a]atrim=end_sample={}[a]",
            s.frames,
            motion_filter(motion, s.frames),
            s.frames * 1600
        ));
        c.args(["-filter_complex", &graph]);
        self.encode(c, preset, crf, tight_cap(w, h, cap), pcm, dest)?;
        made_something(dest)
    }

    /// 成品逐項核對：每一項寫要多少、量到多少。
    pub fn inspect(&self, path: &Path, frames: u64, width: u32, height: u32) -> R<Vec<Check>> {
        let size = path.metadata().map(|m| m.len()).unwrap_or(0);
        let mut list = vec![Check::new("檔案大小", size > 0, "大於 0", size)];
        if size == 0 {
            return Ok(list);
        }
        let d = self.probe_json(path, true)?;
        let (v, a) = (stream(&d, "video"), stream(&d, "audio"));
        list.push(Check::new("有畫面和聲音", v.is_some() && a.is_some(), "都有", format!("畫面 {}、聲音 {}", v.is_some(), a.is_some())));
        let (Some(v), Some(a)) = (v, a) else {
            return Ok(list);
        };
        for (s, key, want) in [
            (v, "codec_name", "h264"),
            (v, "profile", "High"),
            (v, "pix_fmt", "yuv420p"),
            (v, "avg_frame_rate", "30/1"),
            (v, "color_transfer", "bt709"),
            (v, "color_primaries", "bt709"),
            (v, "color_space", "bt709"),
            (a, "codec_name", "aac"),
            (a, "sample_rate", "48000"),
        ] {
            let got = s[key].as_str().unwrap_or("沒有");
            list.push(Check::new(key, got == want, want, got));
        }
        list.push(Check::new("channels", a["channels"] == 2, 2, &a["channels"]));
        list.push(Check::new("大小", v["width"] == width && v["height"] == height, format!("{width}x{height}"), format!("{}x{}", v["width"], v["height"])));
        list.push(Check::new("旋轉標記", rotation_of(v) == 0.0, 0, rotation_of(v)));
        let got = num(&v["nb_read_packets"]).unwrap_or(0.0);
        list.push(Check::new("格數", (got - frames as f64).abs() <= 1.0, frames, got));
        let (vd, ad) = (num(&v["duration"]).unwrap_or(-1.0), num(&a["duration"]).unwrap_or(-9.0));
        let want = frames as f64 / 30.0;
        list.push(Check::new("畫面長度", (vd - want).abs() <= 0.05, format!("{want:.3}"), format!("{vd:.3}")));
        list.push(Check::new("聲音和畫面長度差", (vd - ad).abs() <= 0.1, "0.1 秒內", format!("{:.3}", (vd - ad).abs())));
        let front = moov_first(path)?;
        list.push(Check::new("索引在前面", front, true, front));
        Ok(list)
    }

    /// 轉一段、核對、改正式檔名。失敗時清掉自己的暫存檔。
    /// `measured` 有給（整支轉時）：順便量原檔讀到第幾秒，明顯不足就不做成品。
    pub fn render_to(&self, g: &Guard, s: &Segment, preset: &str, crf: u32, cap: u64, dest: &Path, checks: &mut Vec<Check>, mut measured: Option<&mut Option<Readable>>) -> R<()> {
        let part = g.part(dest)?;
        let result = self
            .render(s, preset, crf, cap, false, &part, measured.as_deref_mut())
            .and_then(|_| match measured.as_deref_mut().and_then(Option::as_mut) {
                Some(m) => self.declared(s.source, m),
                None => Ok(()),
            })
            .and_then(|_| match measured.as_deref().copied().flatten().and_then(|m| m.short_at(s.info.duration, true)) {
                Some(end) => fail(1, short_message(end)),
                None => Ok(()),
            })
            .and_then(|_| self.inspect(&part, s.frames, s.width, s.height))
            .and_then(|list| {
                *checks = list;
                verdict(checks)
            })
            .and_then(|_| g.finish(&part, dest));
        if result.is_err() {
            g.discard(&part)?;
        }
        result
    }
}

fn made_something(dest: &Path) -> R<()> {
    if dest.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
        return fail(1, "ffmpeg 說成功，但沒有產生檔案");
    }
    Ok(())
}

/// 有一項沒過就是失敗。
pub fn verdict(checks: &[Check]) -> R<()> {
    let wrong: Vec<String> = checks.iter().filter(|c| !c.ok).map(|c| format!("{}={}（要 {}）", c.name, c.got, c.want)).collect();
    if wrong.is_empty() {
        Ok(())
    } else {
        fail(1, format!("輸出核對不通過：{}", wrong.join("、")))
    }
}

/// MP4 最外層的 box：moov 要在 mdat 前面。
fn moov_first(path: &Path) -> R<bool> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let mut at = 0u64;
    while at + 8 <= len {
        f.seek(SeekFrom::Start(at))?;
        let mut head = [0u8; 8];
        f.read_exact(&mut head)?;
        let mut size = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as u64;
        match &head[4..] {
            b"moov" => return Ok(true),
            b"mdat" => return Ok(false),
            _ => {}
        }
        if size == 1 {
            let mut big = [0u8; 8];
            f.read_exact(&mut big)?;
            size = u64::from_be_bytes(big);
        }
        if size < 8 {
            break;
        }
        at += size;
    }
    Ok(false)
}
