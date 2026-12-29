//! vkit：影片剪輯小工具。原檔一律唯讀。
mod basic;
mod card;
mod ff;
mod font;
mod framework;
mod get;
mod media;
mod out;
mod photo;
mod plan;
mod project;
mod render;
mod util;
mod win;

use project::Ctx;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use util::{fail, Fail, Reply, R};

/// (指令, 帶值的選項, 開關, 說明)
const COMMANDS: [(&str, &[&str], &[&str], &str); 11] = [
    ("check", &["--work", "--threads"], &["--start"], "vkit check：看這台電腦能不能做（--start 是給「開始.cmd」用的，多印接下來怎麼做）"),
    ("new", &["--source", "--title", "--work", "--backup", "--threads"], &[], "vkit new --source <素材夾> --title <片名> [--work <工作夾>] [--backup yes|no]（只記下使用者說有沒有另外備份，不會幫忙備份）"),
    ("proxy", &["--work", "--height", "--ids", "--threads"], &[], "vkit proxy --work <工作夾> [--height 540] [--ids V001,V003]"),
    ("sheet", &["--work", "--per-video", "--ids", "--from", "--to", "--threads"], &[], "vkit sheet --work <工作夾> [--per-video 12]（1～48）[--ids V001,V003]（細看：一支一張，每支 36 格）[--from 秒 --to 秒]（只看那一段，--ids 只能一支）"),
    ("analyze", &["--work", "--threads"], &[], "vkit analyze --work <工作夾>"),
    ("plan", &["--work", "--file", "--framework"], &["--clipboard", "--template"], "vkit plan --work <工作夾> [--file <json> | --clipboard | --template [--framework class_review|event_highlight]]"),
    ("rough", &["--work", "--plan", "--first", "--threads"], &[], "vkit rough --work <工作夾> [--plan v01] [--first 秒]（1～600）"),
    ("export", &["--work", "--plan", "--handles", "--threads"], &[], "vkit export --work <工作夾> [--plan v01] [--handles 1.0]"),
    ("verify", &["--work"], &["--full"], "vkit verify --work <工作夾> [--full]"),
    ("report", &["--work"], &[], "vkit report --work <工作夾>"),
    ("get-ffmpeg", &[], &[], "vkit get-ffmpeg：缺 ffmpeg 時，問過使用者本人才下載（「開始.cmd」會自己叫它）"),
];

/// 點兩下「開始.cmd」後，檢查完印在最下面的話。
const NEXT: &str = "
----------------------------------------
這個視窗已經開在對的位置，請不要關掉。

1. 把上面的字選起來，按 Ctrl+C，貼給你的 AI。
2. 之後 AI 給你的指令（開頭都是 vkit），貼在這個視窗，按 Enter。
3. 跑完，再把出現的字貼回給 AI。

不用裝 Python。下次要用，再點兩下「開始.cmd」。";

pub struct Args {
    values: HashMap<String, String>,
    flags: Vec<String>,
}

impl Args {
    pub fn value(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }
    pub fn path(&self, key: &str) -> Option<PathBuf> {
        self.values.get(key).map(PathBuf::from)
    }
    pub fn has(&self, key: &str) -> bool {
        self.flags.iter().any(|f| f == key)
    }
    pub fn integer(&self, key: &str, min: u32, max: u32) -> R<Option<u32>> {
        self.value(key)
            .map(|v| v.parse::<u32>().ok().filter(|n| (min..=max).contains(n)).ok_or_else(|| Fail::new(2, format!("{key} 要是 {min}～{max} 的整數，收到 {v}"))))
            .transpose()
    }
    pub fn number(&self, key: &str, min: f64, max: f64) -> R<Option<f64>> {
        self.value(key)
            .map(|v| v.parse::<f64>().ok().filter(|n| *n >= min && *n <= max).ok_or_else(|| Fail::new(2, format!("{key} 要在 {min}～{max} 之間，收到 {v}"))))
            .transpose()
    }
    pub fn threads(&self) -> R<Option<u32>> {
        self.integer("--threads", 1, 64)
    }
}

fn parse(raw: &[String]) -> R<(Option<usize>, Args, bool)> {
    let mut args = Args { values: HashMap::new(), flags: Vec::new() };
    let Some(first) = raw.first() else { return Ok((None, args, true)) };
    if first == "--help" || first == "-h" {
        return Ok((None, args, true));
    }
    if first == "--version" || first == "-V" {
        return Ok((None, args, false));
    }
    let index = COMMANDS.iter().position(|c| c.0 == first).ok_or_else(|| Fail::new(2, format!("不認得的指令：{first}。打 vkit --help 看有哪些。")))?;
    let (_, values, flags, _) = COMMANDS[index];
    let mut help = false;
    let mut seen: Vec<&str> = Vec::new();
    let mut it = raw[1..].iter().peekable();
    while let Some(a) = it.next() {
        if seen.contains(&a.as_str()) {
            return fail(2, format!("選項寫了兩次：{a}"));
        }
        seen.push(a);
        if a == "--json" {
        } else if a == "--help" {
            help = true;
        } else if flags.contains(&a.as_str()) {
            args.flags.push(a.clone());
        } else if values.contains(&a.as_str()) {
            match it.next_if(|v| !v.starts_with("--")) {
                Some(v) if !v.is_empty() => {
                    args.values.insert(a.clone(), v.clone());
                }
                _ => return fail(2, format!("{a} 後面缺少內容")),
            }
        } else {
            return fail(2, format!("{first} 不認得這個選項：{a}"));
        }
    }
    Ok((Some(index), args, help))
}

fn execute(name: &str, args: &Args) -> R<Reply> {
    // 先把數字檢查完：打錯就什麼都不做。
    args.threads()?;
    args.integer("--height", 240, 1080)?;
    args.integer("--per-video", 1, 48)?;
    args.number("--handles", 0.0, 10.0)?;
    args.integer("--first", 1, 600)?;
    args.number("--from", 0.0, 1e9)?;
    args.number("--to", 0.0, 1e9)?;
    match name {
        "check" => return basic::check(args),
        "get-ffmpeg" => return get::run(),
        "new" => return basic::new(args),
        _ => {}
    }
    let work = args.path("--work").ok_or_else(|| Fail::new(2, "缺少 --work <工作夾>"))?;
    let mut ctx = Ctx::open(&work, name)?;
    ctx.private.extend(args.path("--file").map(|p| p.display().to_string()));
    let result = match name {
        "proxy" => media::proxy(&mut ctx, args),
        "sheet" => media::sheet(&mut ctx, args),
        "analyze" => media::analyze(&mut ctx, args),
        "plan" => plan::run(&mut ctx, args),
        "rough" => render::rough(&mut ctx, args),
        "export" => render::export(&mut ctx, args),
        "verify" => basic::verify(&mut ctx, args),
        "report" => basic::report(&mut ctx),
        _ => fail(2, "不認得的指令"),
    };
    let result = match name {
        "proxy" | "sheet" | "rough" | "export" => ctx.save_checks(name, result),
        _ => result,
    };
    let (code, message) = match &result {
        Ok(r) => (r.code, if r.errors.is_empty() { r.message.clone() } else { format!("{} {}", r.message, r.errors.join("；")) }),
        Err(e) => (e.code, e.errors.join("；")),
    };
    match (ctx.log(name, code, &message), result) {
        (Ok(()), result) => result,
        (Err(e), Ok(mut r)) => {
            r.warnings.push(format!("紀錄寫不進 log.txt：{}", e.errors.join("；")));
            Ok(r)
        }
        (Err(_), result) => result,
    }
}

fn run(raw: &[String]) -> (String, Reply) {
    let command = raw.first().cloned().unwrap_or_default();
    let result = parse(raw).and_then(|(index, args, help)| match (index, help) {
        (None, false) => Ok(Reply { message: format!("vkit {}", basic::VERSION), ..Default::default() }),
        (None, true) => {
            let list: Vec<String> = COMMANDS.iter().map(|c| c.3.to_string()).collect();
            Ok(Reply { message: "vkit 的指令（每個都能加 --json、--help）".into(), outputs: list, ..Default::default() })
        }
        (Some(i), true) => Ok(Reply { message: COMMANDS[i].3.into(), ..Default::default() }),
        (Some(i), false) => {
            win::kill_children_on_exit().map_err(|e| Fail::new(3, e))?;
            execute(COMMANDS[i].0, &args)
        }
    });
    let reply = result.unwrap_or_else(|e| Reply { code: e.code, message: e.errors.join("\n"), errors: e.errors, ..Default::default() });
    (command, reply)
}

fn main() {
    let raw: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let as_json = raw.iter().any(|a| a == "--json");
    let without: Vec<String> = if raw.first().is_some_and(|a| a == "--json") { raw[1..].to_vec() } else { raw.clone() };
    let (command, r) = std::panic::catch_unwind(|| run(&without)).unwrap_or_else(|_| {
        let message = "程式內部出錯了。請用 vkit report 產生問題報告。".to_string();
        (String::new(), Reply { code: 1, message: message.clone(), errors: vec![message], ..Default::default() })
    });
    // 輸出管線被關掉時不讓程式崩潰；結束碼照樣回報。
    let (mut out, mut err) = (std::io::stdout().lock(), std::io::stderr().lock());
    for e in &r.errors {
        let _ = writeln!(err, "{e}");
    }
    if as_json {
        let mut object = r.extra.clone();
        for (k, v) in [
            ("ok", json!(r.code == 0)),
            ("code", json!(r.code)),
            ("command", json!(command)),
            ("message", json!(r.message)),
            ("outputs", json!(r.outputs)),
            ("warnings", json!(r.warnings)),
            ("errors", json!(r.errors)),
        ] {
            object.insert(k.into(), v);
        }
        let _ = writeln!(out, "{}", Value::Object(object));
    } else {
        if r.errors.is_empty() || r.code == 4 {
            let _ = writeln!(out, "{}", r.message);
        }
        for o in &r.outputs {
            let _ = writeln!(out, "{o}");
        }
        for w in &r.warnings {
            let _ = writeln!(out, "提醒：{w}");
        }
        if command == "check" && without.iter().any(|a| a == "--start") {
            let _ = writeln!(out, "{NEXT}");
        }
    }
    let _ = out.flush();
    std::process::exit(r.code);
}
