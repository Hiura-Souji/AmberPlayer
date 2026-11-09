//! 即時串流（網路攝影機、監視器、直播源）：rtsp://、rtsps://、rtmp://、srt://、udp://、rtp://、mms://
//! - 開啟時顯示「正在連線」
//! - 低延遲：不預先緩衝（攝影機畫面不會慢好幾秒）
//! - 斷線自動重連（曾經連上過才重連，帳號密碼打錯不會一直重試）
//! - 網址裡的帳號密碼不顯示在標題、播放清單、最近播放

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

const SCHEMES: &[&str] = &["rtsp://", "rtsps://", "rtsp+tcp://", "rtmp://", "rtmps://", "rtmpt://", "rtmpe://", "srt://", "udp://", "rtp://", "mms://", "mmsh://", "mmst://", "tcp://"];
const MAX_TRIES: u32 = 5;

static CUR: Mutex<String> = Mutex::new(String::new());
static TRIES: AtomicU32 = AtomicU32::new(0);
/// 這個網址最近一次成功連上的時間（0＝還沒連上過）
static LOADED_AT: AtomicU64 = AtomicU64::new(0);
static CONNECTING: AtomicBool = AtomicBool::new(false);
static RETRY_GEN: AtomicU64 = AtomicU64::new(0);
/// 目前播放的是即時串流（控制列把總長換成「● 直播」）
static ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// 線上直播（YouTube／Twitch 直播、HLS 直播源）：網址不是 rtsp 這類，要看總長會不會一直變長
static FIRST_DUR: AtomicU64 = AtomicU64::new(0);

/// duration 屬性變化（app 呼叫）
pub fn on_duration(d: f64) {
    if ACTIVE.load(Ordering::Relaxed) || d <= 0.0 {
        return;
    }
    let path = CUR.lock().map(|g| g.clone()).unwrap_or_default();
    if !path.contains("://") {
        return;
    }
    let first = f64::from_bits(FIRST_DUR.load(Ordering::Relaxed));
    if first <= 0.0 {
        FIRST_DUR.store(d.to_bits(), Ordering::Relaxed);
    } else if d > first + 1.5 {
        // 播放中總長一直增加＝直播
        ACTIVE.store(true, Ordering::Relaxed);
        unsafe {
            windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hbar(), std::ptr::null(), 0);
        }
    }
}

pub fn is_live(path: &str) -> bool {
    let l = path.trim().to_ascii_lowercase();
    SCHEMES.iter().any(|s| l.starts_with(s))
}

pub fn lowlat_on() -> bool {
    appcfg::ext_on("live_lowlat", true)
}

pub fn reconnect_on() -> bool {
    appcfg::ext_on("live_reconnect", true)
}

fn now_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// 網址的帳號密碼遮起來：rtsp://admin:1234@192.168.1.10/… → rtsp://admin:***@192.168.1.10/…
pub fn mask(s: &str) -> String {
    let Some(i) = s.find("://") else { return s.to_string() };
    let start = i + 3;
    let rest = &s[start..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let Some(at) = rest[..end].rfind('@') else { return s.to_string() };
    let user = &rest[..at];
    let shown = match user.split_once(':') {
        Some((u, _)) => format!("{u}:***"),
        None => user.to_string(),
    };
    format!("{}{shown}{}", &s[..start], &rest[at..])
}

/// on_load 鉤子：即時串流套用低延遲設定（只影響這個檔案，播別的檔案自動還原）
pub fn on_load(path: &str) {
    if !is_live(path) || !lowlat_on() {
        return;
    }
    let m = mpv();
    let set = |k: &str, v: &str| {
        let _ = m.set_prop(&format!("file-local-options/{k}"), v);
    };
    // 不預先緩衝：攝影機畫面不會比現場慢好幾秒
    set("cache", "no");
    set("video-latency-hacks", "yes");
    set("demuxer-lavf-analyzeduration", "1");
    let lavf = m.get_str("demuxer-lavf-o").unwrap_or_default();
    if !lavf.contains("fflags") {
        let v = if lavf.is_empty() { "fflags=+nobuffer".to_string() } else { format!("{lavf},fflags=+nobuffer") };
        set("demuxer-lavf-o", &v);
    }
    // 連不上時 10 秒就放棄（預設要等 60 秒）
    let t = m.get_f64("network-timeout").unwrap_or(0.0);
    if t <= 0.0 || t > 10.0 {
        set("network-timeout", "10");
    }
}

pub fn on_start_file(path: &str) {
    let same = CUR.lock().map(|g| *g == path).unwrap_or(false);
    if !same {
        TRIES.store(0, Ordering::Relaxed);
        LOADED_AT.store(0, Ordering::Relaxed);
        if let Ok(mut g) = CUR.lock() {
            *g = path.to_string();
        }
    }
    RETRY_GEN.fetch_add(1, Ordering::AcqRel);
    ACTIVE.store(is_live(path), Ordering::Relaxed);
    FIRST_DUR.store(0, Ordering::Relaxed);
    if is_live(path) {
        CONNECTING.store(true, Ordering::Relaxed);
        let n = TRIES.load(Ordering::Relaxed);
        let text = if n == 0 { tr("live.connecting") } else { trf("live.reconnecting", &[&n.to_string(), &MAX_TRIES.to_string()]) };
        mpv().cmd(&["show-text", &text, "15000"]);
    } else {
        CONNECTING.store(false, Ordering::Relaxed);
    }
}

pub fn on_file_loaded() {
    if CONNECTING.swap(false, Ordering::Relaxed) {
        mpv().cmd(&["show-text", "", "1"]);
    }
    let path = CUR.lock().map(|g| g.clone()).unwrap_or_default();
    if is_live(&path) {
        LOADED_AT.store(now_ms(), Ordering::Relaxed);
    } else if path.contains("://") {
        let m = mpv();
        // 網路串流沒有總長、也不能跳轉（HLS 直播源）
        let dur = m.get_f64("duration").unwrap_or(0.0);
        if dur <= 0.0 && !m.get_bool("seekable") {
            ACTIVE.store(true, Ordering::Relaxed);
        }
    }
}

/// end-file：即時串流斷線就自動重連。回傳 true＝已安排重連（不要顯示「無法播放」）
pub fn on_end_file() -> bool {
    if CONNECTING.swap(false, Ordering::Relaxed) {
        mpv().cmd(&["show-text", "", "1"]);
    }
    let path = CUR.lock().map(|g| g.clone()).unwrap_or_default();
    if !is_live(&path) || !reconnect_on() {
        return false;
    }
    let (reason, _) = mpv().last_end_file();
    // 0＝串流結束（攝影機斷線常是這個）、4＝錯誤；使用者按停止、關閉、換檔不重連
    let single = mpv().get_i64("playlist-count").unwrap_or(1) <= 1;
    if !(reason == 4 || (reason == 0 && single)) {
        return false;
    }
    let loaded = LOADED_AT.load(Ordering::Relaxed);
    // 從來沒連上過（網址、帳號密碼錯）：直接顯示原因，不重試
    if loaded == 0 {
        return false;
    }
    // 穩定播放超過 30 秒才斷：重新計算次數
    if now_ms().saturating_sub(loaded) > 30_000 {
        TRIES.store(0, Ordering::Relaxed);
    }
    let n = TRIES.fetch_add(1, Ordering::Relaxed) + 1;
    if n > MAX_TRIES {
        TRIES.store(0, Ordering::Relaxed);
        return false;
    }
    mpv().cmd(&["show-text", &trf("live.lost", &[&n.to_string(), &MAX_TRIES.to_string()]), "4000"]);
    let gen = RETRY_GEN.load(Ordering::Acquire);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1000 + 1000 * n as u64));
        // 等待期間使用者開了別的檔案：不要搶
        if RETRY_GEN.load(Ordering::Acquire) != gen {
            return;
        }
        let m = mpv();
        let idle = m.get_bool("idle-active");
        let now = m.get_str("path").unwrap_or_default();
        if idle || now == path {
            m.cmd(&["loadfile", &path, "replace"]);
        }
    });
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn mask() {
        assert_eq!(super::mask("rtsp://admin:12@34@192.168.1.10:554/s1"), "rtsp://admin:***@192.168.1.10:554/s1");
        assert_eq!(super::mask("rtsp://192.168.1.10/a@b"), "rtsp://192.168.1.10/a@b");
        assert_eq!(super::mask("rtmp://user@host/live"), "rtmp://user@host/live");
        assert!(super::is_live("RTSP://cam/1"));
        assert!(!super::is_live("https://x"));
    }
}
