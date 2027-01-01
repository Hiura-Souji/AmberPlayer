//! 載入時間記錄：從開始開檔到第一個畫面出現，每一步花了多久（portable_config\_log\load.log）。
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
    crate::util::log_file("load.log")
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

/// 開一個檔案超過這麼久才出現畫面，就在 load_slow.log 記一行（load.log 只留最後一次，這個會累積）
const SLOW_MS: u64 = 3000;

/// 從記錄裡找出最久的幾段：回傳（這一段花了幾毫秒, 這一段開始前的最後一行）。
/// 每一行開頭是「距離開始幾毫秒」；中間完全沒有記錄的那一段就是在等的地方
fn longest_gaps(lines: &[String], n: usize) -> Vec<(u64, String)> {
    let mut prev: Option<(u64, &str)> = None;
    let mut gaps: Vec<(u64, String)> = Vec::new();
    for l in lines {
        let t = l.trim_start();
        let Some((ms, rest)) = t.split_once(" ms") else { continue };
        let Ok(ms) = ms.trim().parse::<u64>() else { continue };
        if let Some((p, what)) = prev {
            if ms > p {
                gaps.push((ms - p, what.trim().chars().take(70).collect()));
            }
        }
        prev = Some((ms, rest));
    }
    gaps.sort_by_key(|g| std::cmp::Reverse(g.0));
    gaps.truncate(n);
    gaps
}

/// 第一個畫面出現（或載入失敗）：寫檔，mpv 記錄調回 warn
pub fn finish(what: &str) {
    mark(what);
    let done = ST.lock().ok().and_then(|mut g| {
        let s = g.as_mut().filter(|s| !s.done)?;
        s.done = true;
        Some((s.lines.clone(), s.t0.elapsed().as_millis() as u64))
    });
    if let Some((lines, total)) = done {
        let _ = std::fs::write(path(), format!("\u{feff}{}\r\n", lines.join("\r\n")));
        mpv().request_log("warn");
        if total >= SLOW_MS {
            let parts: Vec<String> = longest_gaps(&lines, 3).into_iter().map(|(ms, after)| format!("{ms} ms（在「{after}」之後）")).collect();
            let line = format!("[{}] {} {what}，花了 {total} ms；最久的幾段：{}\r\n", crate::util::now_string(), env!("CARGO_PKG_VERSION"), parts.join("、"));
            let p = crate::util::log_file("load_slow.log");
            // 超過 64 KB 就重新開始
            let fresh = std::fs::metadata(&p).map(|m| m.len() > 64 * 1024).unwrap_or(true);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&p) {
                use std::io::Write;
                let _ = f.write_all(if fresh { format!("\u{feff}{line}") } else { line }.as_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_gaps_finds_where_the_time_went() {
        let lines: Vec<String> = ["開始：a.mp4", "      2 ms  開檔", "    854 ms  開檔完成", "   1593 ms  找硬體解碼", "   4372 ms  檔案載入完成", "   4816 ms  開始播放", "   7216 ms  VO", "   8930 ms  第一個畫面"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let g = longest_gaps(&lines, 3);
        assert_eq!(g.iter().map(|x| x.0).collect::<Vec<_>>(), vec![2779, 2400, 1714]);
        assert_eq!(g[0].1, "找硬體解碼");
        assert_eq!(g[1].1, "開始播放");
        // 沒有時間的行、空的記錄都不會出錯
        assert!(longest_gaps(&[], 3).is_empty());
        assert!(longest_gaps(&["沒有時間".to_string()], 3).is_empty());
    }
}
