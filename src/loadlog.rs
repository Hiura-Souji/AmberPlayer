//! 載入時間記錄：從開始開檔到第一個畫面出現，每一步花了多久（portable_config\load.log）。
//! 載入期間把 mpv 的記錄調到詳細（v），出現畫面後調回 warn，方便查「黑畫面等很久」卡在哪裡。

use crate::app::mpv;
use std::sync::Mutex;
use std::time::Instant;

struct St {
    t0: Instant,
    lines: Vec<String>,
    done: bool,
}

static ST: Mutex<Option<St>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    crate::util::config_dir().join("load.log")
}

pub fn start(file: &str) {
    if let Ok(mut g) = ST.lock() {
        *g = Some(St { t0: Instant::now(), lines: vec![format!("開始：{}", crate::live::mask(file))], done: false });
    }
    mpv().request_log("v");
}

pub fn active() -> bool {
    ST.lock().ok().and_then(|g| g.as_ref().map(|s| !s.done)).unwrap_or(false)
}

pub fn mark(what: &str) {
    if let Ok(mut g) = ST.lock() {
        if let Some(s) = g.as_mut().filter(|s| !s.done) {
            let ms = s.t0.elapsed().as_millis();
            s.lines.push(format!("{ms:>7} ms  {what}"));
        }
    }
}

/// 量一段程式花多久，超過 30 ms 才記
pub fn timed<T>(what: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    let ms = t.elapsed().as_millis();
    if ms >= 30 && active() {
        mark(&format!("[{what}] 花了 {ms} ms"));
    }
    r
}

/// mpv 的記錄（載入期間才收）
pub fn on_log(prefix: &str, level: &str, text: &str) {
    if active() {
        let t: String = text.chars().take(200).collect();
        mark(&format!("mpv[{prefix}][{level}] {}", crate::live::mask(&t)));
    }
}

/// 第一個畫面出現（或載入失敗）：寫檔，mpv 記錄調回 warn
pub fn finish(what: &str) {
    mark(what);
    let text = ST.lock().ok().and_then(|mut g| {
        let s = g.as_mut().filter(|s| !s.done)?;
        s.done = true;
        Some(s.lines.join("\r\n"))
    });
    if let Some(t) = text {
        let _ = std::fs::write(path(), format!("\u{feff}{t}\r\n"));
        mpv().request_log("warn");
    }
}
