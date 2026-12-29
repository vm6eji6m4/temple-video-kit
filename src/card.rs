//! 片頭、片尾、段名：排版、畫字。使用者打的字一律先寫成檔案再交給 ffmpeg，不拼進濾鏡字串。
use crate::ff::{color_chain, Ff, MediaInfo};
use crate::font::Font;
use crate::out::Guard;
use crate::util::{fail, Fail, R};
use std::path::{Path, PathBuf};

/// 片頭片尾的字淡入淡出幾秒。
pub const FADE: f64 = 0.6;

pub struct Line {
    pub text: String,
    pub size: u32,
    pub y: u32,
}

/// 一行字最寬到畫面寬的 86%；要縮就縮，縮到比預設的一半還小就不做。
pub fn layout(font: &Font, lines: &[String], size: [u32; 2], what: &str) -> R<Vec<Line>> {
    let [w, h] = size.map(f64::from);
    let unit = w.min(h);
    let shares: &[f64] = match lines.len() {
        1 => &[0.105],
        2 => &[0.105, 0.058],
        _ => &[0.055, 0.105, 0.055],
    };
    let mut sizes = Vec::new();
    for (i, (text, share)) in lines.iter().zip(shares).enumerate() {
        let base = unit * share;
        // 黑邊和陰影也佔一點寬度。
        let room = w * 0.86 - base * 0.1;
        let need = font.width(text) * base;
        let s = if need > room { base * room / need } else { base };
        if s < base / 2.0 {
            let chars = text.chars().count();
            let most = (chars as f64 * room / (font.width(text) * base / 2.0)).floor();
            return fail(2, format!("{what}第 {} 行有 {chars} 個字，太長了，畫面排不下；建議最多 {most} 個字，或分成兩行。", i + 1));
        }
        sizes.push(s.floor().max(1.0));
    }
    let block: f64 = sizes.iter().map(|s| s * 1.45).sum();
    let mut y = (h * 0.62 - block / 2.0).min(h * 0.92 - block).max(0.0);
    Ok(lines
        .iter()
        .zip(sizes)
        .map(|(text, s)| {
            let line = Line { text: text.clone(), size: s as u32, y: y as u32 };
            y += s * 1.45;
            line
        })
        .collect())
}

/// 給 drawtext 用的暫存文字檔。指令要在 `dir` 裡執行，濾鏡裡只寫我們自己取的檔名。
pub struct Texts {
    guard: Guard,
    pub dir: PathBuf,
    font: String,
    count: usize,
    pub temps: Vec<PathBuf>,
}

impl Texts {
    pub fn new(guard: &Guard, dir: &Path, font: &Path) -> R<Texts> {
        let mut t = Texts { guard: guard.clone(), dir: dir.to_path_buf(), font: String::new(), count: 0, temps: Vec::new() };
        // 字型路徑也是使用者打的字：同樣放進檔案。
        t.font = t.file(&font.to_string_lossy())?;
        Ok(t)
    }

    fn file(&mut self, text: &str) -> R<String> {
        self.count += 1;
        let path = self.guard.part(&self.dir.join(format!("text{}", self.count)))?;
        self.guard.write_new(&path, text.as_bytes())?;
        self.temps.push(path.clone());
        path.file_name().map(|n| n.to_string_lossy().into_owned()).ok_or_else(|| Fail::new(1, "暫存檔沒有檔名"))
    }

    /// 一個 drawtext 濾鏡。`extra` 只放程式自己算的 x、y、alpha、enable。
    pub fn drawtext(&mut self, text: &str, size: u32, extra: &str) -> R<String> {
        let name = self.file(text)?;
        let border = (size / 24).max(2);
        let shadow = (size / 20).max(2);
        Ok(format!(
            "drawtext=/fontfile={}:textfile={name}:expansion=none:fontsize={size}:y_align=font:fontcolor=white:borderw={border}:bordercolor=black@0.9:shadowx={shadow}:shadowy={shadow}:shadowcolor=black@0.45:{extra}",
            self.font
        ))
    }

    pub fn discard(&mut self) -> R<()> {
        for t in self.temps.drain(..) {
            self.guard.discard(&t)?;
        }
        Ok(())
    }
}

/// 中途失敗（例如硬碟滿了）也要收掉自己的暫存字檔。這裡刪不掉就留著，下次會提醒有 .part。
impl Drop for Texts {
    fn drop(&mut self) {
        for t in self.temps.drain(..) {
            let _ = self.guard.discard(&t);
        }
    }
}

pub struct Card<'a> {
    pub frames: u64,
    /// 照片當底；沒有就是深藍到墨綠的漸層。
    pub background: Option<(&'a Path, &'a MediaInfo)>,
    pub lines: &'a [Line],
}

const TAGS: &str = "setsar=1,format=yuv420p,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709";

/// 做一段片頭或片尾：剛好 frames 格、沒有聲音。底只算一次，字淡入淡出。
#[allow(clippy::too_many_arguments)]
pub fn render(ff: &Ff, texts: &mut Texts, card: &Card, size: [u32; 2], preset: &str, crf: u32, limit: [String; 4], pcm: bool, dest: &Path) -> R<()> {
    let [w, h] = size;
    let mut c = ff.command();
    c.current_dir(&texts.dir);
    let mut graph = match card.background {
        Some((path, info)) => {
            let source = info.photo.as_ref().ok_or_else(|| Fail::new(1, "project.json 缺這張照片的資料"))?;
            ff.photo_input(&mut c, path, &source.demuxer);
            // 放大到蓋滿整個畫面再裁掉多的。
            let k = (f64::from(w) / f64::from(info.width)).max(f64::from(h) / f64::from(info.height));
            let big = |side: u32, least: u32| ((f64::from(side) * k / 2.0).ceil() as u32 * 2).max(least);
            let (fw, fh) = (big(info.width, w), big(info.height, h));
            let dim = |v: &str, zero: u32| format!("{v}='{zero}+(val-{zero})*0.55'");
            format!("{}{},crop={w}:{h},boxblur=4:2,lutyuv={}:{}:{},{TAGS}", source.map, color_chain(info, fw, fh), dim("y", 16), dim("u", 128), dim("v", 128))
        }
        None => {
            c.args(["-f", "lavfi", "-i", &format!("gradients=s={w}x{h}:c0=0x13285a:c1=0x0f4238:x0=0:y0=0:x1={w}:y1={h}:nb_colors=2:d=1:r=30")]);
            format!("[0:v:0]trim=end_frame=1,scale=out_color_matrix=bt709:out_range=tv,{TAGS}")
        }
    };
    c.args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"]);
    graph.push_str(&format!(",loop=loop=-1:size=1,setpts=N/(30*TB),fps=30,trim=end_frame={}", card.frames));
    let length = card.frames as f64 / 30.0;
    let alpha = format!("x=(w-text_w)/2:alpha='clip(min(t/{FADE},({length:.4}-t)/{FADE}),0,1)'");
    for line in card.lines {
        graph.push(',');
        graph.push_str(&texts.drawtext(&line.text, line.size, &format!("y={}:{alpha}", line.y))?);
    }
    graph.push_str(&format!(",{TAGS}[v];[1:a]atrim=end_sample={}[a]", card.frames * 1600));
    c.args(["-filter_complex", &graph]);
    ff.encode(c, preset, crf, limit, pcm, dest)?;
    Ok(())
}

/// 段名的透明 PNG：跟畫面一樣大，字在左上角。
pub fn title_png(ff: &Ff, texts: &mut Texts, name: &str, size: [u32; 2], dest: &Path) -> R<()> {
    let [w, h] = size;
    let filter = texts.drawtext(name, title_size(size), &title_place(size))?;
    let mut c = ff.command();
    c.current_dir(&texts.dir);
    c.args(["-f", "lavfi", "-i", &format!("color=c=black@0.0:s={w}x{h}:r=30,format=rgba"), "-vf", &filter]);
    c.args(["-frames:v", "1", "-c:v", "png", "-f", "image2", "-update", "1"]).arg(dest);
    ff.run(c, "做段名圖")?;
    Ok(())
}

pub fn title_size(size: [u32; 2]) -> u32 {
    size[0].min(size[1]) * 6 / 100
}

pub fn title_place(size: [u32; 2]) -> String {
    let edge = size[0].min(size[1]) * 5 / 100;
    format!("x={edge}:y={edge}")
}

/// 段名太長就報錯（左上角一行要放得下）。
pub fn check_title(font: &Font, name: &str, size: [u32; 2]) -> R<()> {
    if font.width(name) * f64::from(title_size(size)) > f64::from(size[0]) * 0.86 {
        return fail(2, format!("段名「{name}」有 {} 個字，左上角排不下，請改短。", name.chars().count()));
    }
    Ok(())
}
