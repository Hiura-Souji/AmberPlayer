//! 最近播放清單（portable_config\recent.txt，一行「路徑|標題」，最新的在最上面）

use crate::util::config_dir;
use std::path::PathBuf;

pub const MAX: usize = 20;

fn path() -> PathBuf {
    config_dir().join("recent.txt")
}

use std::sync::Mutex;

static CACHE: Mutex<Option<Vec<(String, String)>>> = Mutex::new(None);

/// （路徑, 顯示名稱）；讀過一次就快取，待機畫面滑鼠移動時不用一直讀檔
pub fn list() -> Vec<(String, String)> {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(read).clone()
}

fn invalidate() {
    if let Ok(mut g) = CACHE.lock() {
        *g = None;
    }
    // 歡迎畫面的「最近播放」「繼續播放」立刻更新
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
    }
}

/// 目前的內容。寫檔是在背景做的（見 bgwrite），還沒寫進硬碟的那一份才是最新的，先看它
fn text() -> String {
    match crate::bgwrite::pending(&path()) {
        Some(b) => String::from_utf8_lossy(&b).into_owned(),
        None => std::fs::read_to_string(path()).unwrap_or_default(),
    }
}

fn read() -> Vec<(String, String)> {
    text()
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() {
                return None;
            }
            let (p, t) = l.split_once('|').unwrap_or((l, ""));
            Some((p.to_string(), display_name(p, t)))
        })
        .collect()
}

fn display_name(p: &str, title: &str) -> String {
    if !title.is_empty() {
        return crate::live::mask(title);
    }
    if p.contains("://") {
        return crate::live::mask(p);
    }
    std::path::Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.to_string())
}

/// 記錄一筆；本機檔案的標題不存（顯示檔名就好），網址才存 media-title
pub fn add(p: &str, title: &str) {
    if p.is_empty() || is_temp_list(p) || private() {
        return;
    }
    let title = if p.contains("://") { title.replace(['|', '\r', '\n'], " ") } else { String::new() };
    let mut items: Vec<String> = text()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && l.split('|').next() != Some(p))
        .collect();
    items.insert(0, if title.is_empty() { p.to_string() } else { format!("{p}|{title}") });
    items.truncate(MAX);
    // 不等硬碟（以前每開一部影片都在這裡等寫檔）
    crate::bgwrite::queue(&path(), items.join("\r\n").into_bytes(), |e| crate::util::diag_note(&format!("最近播放寫入失敗：{e}")));
    invalidate();
}

pub fn clear() {
    // 還排著沒寫的那一份不要了，不然刪完又被寫回來
    crate::bgwrite::cancel(&path());
    let _ = std::fs::remove_file(path());
    invalidate();
}

/// DLNA 用的暫存清單不記錄
fn is_temp_list(p: &str) -> bool {
    std::path::Path::new(p).file_name().is_some_and(|n| n.to_string_lossy().starts_with("amber-dlna-")) || p.contains("amber-pl-")
}

// ───────────── 無痕播放 ─────────────
// 開啟時像瀏覽器的無痕視窗：不記最近播放、開過的網址和續播位置，也不使用已儲存的網站登入資料（Cookie）和動畫瘋帳號。
// 無痕期間可以另外登入，但只放在記憶體，關閉無痕或結束程式就登出，不會保存。
// 設定會記住（下次啟動還是無痕），標題列會顯示「無痕」提醒。

/// 無痕時續播位置寫到這裡，關閉無痕或結束程式時整個刪掉
const PRIVATE_DIR: &str = "~~/_cache/watch_later_private";
/// 開啟無痕前的設定（續播、續播資料夾、mpv 自己的 Cookie），關閉時還原
static SAVED: Mutex<Option<[String; 3]>> = Mutex::new(None);
const KEYS: [&str; 3] = ["save-position-on-quit", "watch-later-dir", "cookies"];

pub fn private() -> bool {
    crate::appcfg::ext_on("private_mode", false)
}

fn wipe_private_dir() {
    let _ = std::fs::remove_dir_all(config_dir().join("_cache").join("watch_later_private"));
}

/// 把無痕的狀態套到 mpv 和網站登入資料上（啟動時、切換時）
pub fn apply_private() {
    let m = crate::app::mpv();
    let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    if private() {
        if saved.is_none() {
            *saved = Some(KEYS.map(|k| m.get_str(&format!("options/{k}")).unwrap_or_default()));
        }
        wipe_private_dir();
        for (k, v) in KEYS.iter().zip(["no", PRIVATE_DIR, "no"]) {
            let _ = m.set_prop(&format!("options/{k}"), v);
        }
    } else if let Some(old) = saved.take() {
        for (k, v) in KEYS.iter().zip(&old) {
            let _ = m.set_prop(&format!("options/{k}"), v);
        }
        wipe_private_dir();
    }
    crate::sites::apply_private(private());
    crate::bahamut::clear_private();
}

pub fn toggle_private() {
    let on = !private();
    crate::appcfg::set_ext("private_mode", if on { "yes" } else { "no" });
    apply_private();
    crate::app::refresh_title();
    crate::app::mpv().cmd(&["show-text", &crate::lang::tr(if on { "pv.on" } else { "pv.off" }), "4000"]);
}

/// 結束程式時：無痕期間寫下的東西不留
pub fn cleanup_private() {
    if private() {
        wipe_private_dir();
    }
}
