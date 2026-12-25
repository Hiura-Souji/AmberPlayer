//! 無法播放時提示原因：mpv 只會給英文錯誤（或什麼都不顯示），這裡依錯誤碼、最近的錯誤記錄、檔案狀態
//! 判斷原因，用白話顯示「原因＋建議怎麼做」。
//! 播放器回到待機畫面時 mpv 的畫面訊息看不到，所以待機畫面上方也會顯示提示（下一個檔案開始播放時消失）。

use crate::app::mpv;
use crate::lang::{tr, trf};
use std::path::Path;
use std::sync::Mutex;

/// 這個檔案開始播放以來的錯誤／警告記錄（最多 30 行）
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static CUR: Mutex<String> = Mutex::new(String::new());
/// 待機畫面要顯示的提示：（原因, 建議）
static BANNER: Mutex<Option<(String, String)>> = Mutex::new(None);

pub fn on_start_file(path: &str) {
    if path.starts_with("http://") || path.starts_with("https://") {
        crate::update::ytdlp_on_url();
    }
    if let Ok(mut g) = LOG.lock() {
        g.clear();
    }
    if let Ok(mut g) = CUR.lock() {
        *g = path.to_string();
    }
}

pub fn on_file_loaded() {
    let had = BANNER.lock().ok().and_then(|mut g| g.take()).is_some();
    if had {
        unsafe {
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
        }
    }
}

pub fn on_log(prefix: &str, level: &str, text: &str) {
    if let Ok(mut g) = LOG.lock() {
        g.push(format!("[{prefix}][{level}] {text}"));
        let n = g.len();
        if n > 30 {
            g.drain(..n - 30);
        }
    }
}

/// 待機畫面的提示
pub fn banner() -> Option<(String, String)> {
    BANNER.lock().ok().and_then(|g| g.clone())
}

/// 在待機畫面顯示提示（例如背景下載中）；reason 自己帶圖示
pub fn set_banner(reason: String, hint: String) {
    if let Ok(mut g) = BANNER.lock() {
        *g = Some((reason, hint));
    }
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
    }
}

pub fn dismiss() {
    if let Ok(mut g) = BANNER.lock() {
        *g = None;
    }
}

/// mpv 錯誤碼
const LOADING_FAILED: i32 = -13;
const AO_INIT_FAILED: i32 = -14;
const VO_INIT_FAILED: i32 = -15;
const NOTHING_TO_PLAY: i32 = -16;
const UNKNOWN_FORMAT: i32 = -17;

/// 判斷原因：回傳語言檔的代號（pe.<代號> 是原因、pe.<代號>_h 是建議）
fn diagnose(path: &str, err: i32, log: &str) -> &'static str {
    let l = log.to_lowercase();
    let url = path.contains("://");
    let has = |ks: &[&str]| ks.iter().any(|k| l.contains(k));
    if !url {
        let p = Path::new(path);
        let lower = path.to_lowercase();
        if (lower.starts_with("\\\\") || lower.starts_with("//")) && !p.exists() {
            return "lan";
        }
        if !path.is_empty() && !p.exists() {
            return "missing";
        }
        if p.metadata().map(|m| m.len() == 0).unwrap_or(false) {
            return "empty";
        }
        // 下載到一半的檔案：說清楚缺的是哪裡
        if crate::partial::head_missing(p) {
            return "partial_head";
        }
        if crate::partial::mp4_index_missing(p) {
            return "partial_index";
        }
        if [".part", ".crdownload", ".!ut", ".!qb", ".td", ".xltd", ".tmp", ".download", ".downloading", ".bc!"].iter().any(|e| lower.ends_with(e)) {
            return "partial";
        }
        if has(&["permission denied", "access is denied", "access denied"]) {
            return "denied";
        }
    }
    // 網路攝影機、監視器等即時串流
    if crate::live::is_live(path) {
        if has(&["401", "unauthorized", "authorization failed", "authentication"]) {
            return "live_auth";
        }
        if has(&["404", "not found", "454", "session not found"]) {
            return "live_path";
        }
        if has(&["461", "unsupported transport"]) {
            return "live_transport";
        }
        return "live_conn";
    }
    if url {
        if has(&["youtube-dl failed", "not found"]) && has(&["ytdl", "youtube-dl", "yt-dlp"]) && crate::update::ytdlp_path().is_none() {
            return "ytdlp";
        }
        if has(&["drm", "widevine", "playready"]) {
            return "drm";
        }
        if has(&["cookie database", "cookies database", "failed to decrypt", "dpapi", "app-bound"]) && has(&["cookie"]) {
            return "cookie_browser";
        }
        if has(&["sign in", "login", "log in", "cookies", "members only", "member", "private video", "premium", "需要登入", "登录", "subscriber"]) {
            return "login";
        }
        if has(&["not available in your country", "geo", "region", "地區", "地区"]) {
            return "geo";
        }
        if has(&["unsupported url"]) {
            return "unsupported_url";
        }
        if has(&["404", "not found", "video unavailable", "has been removed", "deleted"]) {
            return "gone";
        }
        if has(&["403", "forbidden", "429", "too many requests"]) {
            return "forbidden";
        }
        if has(&["resolve", "timed out", "timeout", "connection refused", "network is unreachable", "connection reset", "ssl", "tls", "certificate"]) {
            return "network";
        }
    }
    match err {
        AO_INIT_FAILED => "audio",
        VO_INIT_FAILED => "video",
        NOTHING_TO_PLAY => "nothing",
        UNKNOWN_FORMAT => "format",
        _ if has(&["failed to recognize file format", "no demuxer", "invalid data found", "moov atom not found"]) => "format",
        _ if has(&["codec not found", "could not open codec", "unsupported codec"]) => "codec",
        LOADING_FAILED if url => "network",
        _ => "unknown",
    }
}

/// end-file 時呼叫：播放失敗就顯示原因
pub fn on_end_file() {
    let (reason, err) = mpv().last_end_file();
    if reason != 4 {
        return;
    }
    let path = CUR.lock().map(|g| g.clone()).unwrap_or_default();
    let log = LOG.lock().map(|g| g.join("\n")).unwrap_or_default();
    let code = diagnose(&path, err, &log);
    // 網址解析失敗（yt-dlp 出錯）：yt-dlp 缺少或太舊就自動更新後重播
    let ytdl_err = {
        let l = log.to_lowercase();
        l.contains("ytdl_hook") || l.contains("youtube-dl failed") || l.contains("unable to extract") || l.contains("nsig") || l.contains("please report this issue")
    };
    if path.contains("://") && (code == "ytdlp" || (ytdl_err && !matches!(code, "drm" | "login" | "cookie_browser" | "geo" | "network"))) && crate::update::ytdlp_fix_and_retry(&path) {
        return;
    }
    // 讀不到瀏覽器的 Cookie（Chrome／Edge 新版加密）：yt-dlp 整個失敗，連內建登入、匯入的 Cookie 也用不到。
    // 自動停用「讀取瀏覽器 Cookie」，改用其他登入方式重播一次
    if code == "cookie_browser" && path.contains("://") && crate::sites::browser_failed() {
        mpv().cmd(&["loadfile", &path, "replace"]);
        return;
    }
    let name = if path.contains("://") {
        crate::live::mask(&path).chars().take(60).collect::<String>()
    } else {
        Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone())
    };
    let reason_text = trf(&format!("pe.{code}"), &[&name]);
    let mut hint = tr(&format!("pe.{code}_h"));
    // 原因不明時附上 mpv 最後一行錯誤，方便查
    if code == "unknown" {
        if let Some(last) = log.lines().rev().find(|l| l.contains("[error]") || l.contains("[fatal]")) {
            let t: String = last.split("] ").last().unwrap_or(last).chars().take(160).collect();
            hint = format!("{hint}\n{t}");
        }
    }
    if let Ok(mut g) = BANNER.lock() {
        *g = Some((format!("⚠  {reason_text}"), hint.clone()));
    }
    mpv().cmd(&["show-text", &format!("⚠ {reason_text}\n{hint}"), "8000"]);
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
    }
}
