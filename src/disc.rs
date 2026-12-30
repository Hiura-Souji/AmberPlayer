//! 光碟（DVD／藍光）的原盤選單。
//!
//! mpv 0.42 起核心內建：`--disc-menu`（開啟光碟時先進選單）、`discnav` 指令（上下左右、選取、
//! 根選單、彈出選單…）、`disc-menu-active` 屬性（畫面上有可選的選單按鈕）。
//! 選單按鈕出現時，方向鍵、Enter、Esc／Backspace 和滑鼠由 mpv 內建的 {discnav} 按鍵區段接手，
//! 琥珀影音只要把按鍵和滑鼠照常轉給 mpv，並且不要讓自己的手勢、長按加速、懸浮控制列擋路。
//!
//! 舊版 libmpv 沒有這些功能：設定選項會失敗、屬性永遠不會出現，等於整個功能自動關閉。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::tr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static MENU_ACTIVE: AtomicBool = AtomicBool::new(false);
static IS_DISC: AtomicBool = AtomicBool::new(false);
/// 這次開啟已經改用「不進選單」重試過（避免一直重試）
static RETRIED: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<String> = Mutex::new(String::new());

/// 開啟光碟時先進入原盤選單。實驗性功能（還沒有用實體光碟測過），所以預設關
pub fn boot_menu() -> bool {
    appcfg::ext_on("disc_menu", false)
}

pub fn set_boot_menu(on: bool) {
    appcfg::set_ext("disc_menu", if on { "yes" } else { "no" });
    apply_option();
}

/// 把設定套到 mpv（啟動時、設定變更時、每次開新檔時）
pub fn apply_option() {
    let _ = mpv().set_prop("disc-menu", if boot_menu() { "yes" } else { "no" });
}

/// 這個核心有沒有原盤選單功能
pub fn supported() -> bool {
    mpv().get_str("disc-menu").is_some()
}

/// 是不是光碟類的來源（bd://、dvd://、ISO 映像檔、BDMV／VIDEO_TS 資料夾）
pub fn is_disc_path(p: &str) -> bool {
    let l = p.to_ascii_lowercase();
    if ["bd://", "bluray://", "dvd://", "dvdnav://", "dvda://"].iter().any(|s| l.starts_with(s)) {
        return true;
    }
    let l = l.trim_end_matches(['/', '\\']);
    l.ends_with(".iso") || l.ends_with("bdmv") || l.ends_with("video_ts") || l.ends_with("index.bdmv") || l.ends_with("video_ts.ifo")
}

/// 正在播放光碟
pub fn is_disc() -> bool {
    IS_DISC.load(Ordering::Relaxed)
}

/// 畫面上有可以選的光碟選單按鈕
pub fn menu_active() -> bool {
    MENU_ACTIVE.load(Ordering::Relaxed)
}

pub fn set_menu_active(on: bool) {
    MENU_ACTIVE.store(on, Ordering::Relaxed);
}

/// on_load 鉤子：記下這次要開的來源；不是重試就把「進選單」恢復成使用者的設定
pub fn on_load() {
    let m = mpv();
    let p = m.get_str("stream-open-filename").or_else(|| m.get_str("path")).unwrap_or_default();
    let disc = is_disc_path(&p);
    IS_DISC.store(disc, Ordering::Relaxed);
    MENU_ACTIVE.store(false, Ordering::Relaxed);
    let same = LAST.lock().map(|g| *g == p).unwrap_or(false);
    if !(same && RETRIED.load(Ordering::Relaxed)) {
        RETRIED.store(false, Ordering::Relaxed);
        if disc {
            apply_option();
        }
    }
    if let Ok(mut g) = LAST.lock() {
        *g = p;
    }
}

/// 檔案載入完成：有些光碟來源要載入後才看得出來（例如直接開 .iso）
pub fn on_file_loaded() {
    let m = mpv();
    let demux = m.get_str("current-demuxer").unwrap_or_default();
    if demux == "disc" {
        IS_DISC.store(true, Ordering::Relaxed);
    }
}

/// 播放失敗：光碟選單開不起來（常見原因是藍光的 BD-J 選單需要 Java）時，
/// 改成不進選單、直接播正片再試一次。回傳 true 表示已經接手處理。
pub fn on_end_file_error() -> bool {
    if !is_disc() || !boot_menu() || RETRIED.swap(true, Ordering::Relaxed) {
        return false;
    }
    let path = LAST.lock().map(|g| g.clone()).unwrap_or_default();
    if path.is_empty() {
        return false;
    }
    let m = mpv();
    if m.set_prop("disc-menu", "no").is_err() {
        return false;
    }
    m.cmd(&["loadfile", &path]);
    m.cmd(&["show-text", &tr("disc.menu_fallback"), "8000"]);
    true
}

/// 光碟導覽：menu（根選單）、popup（藍光彈出選單）、title-menu、up、down、left、right、select、prev…
pub fn nav(action: &str) {
    mpv().cmd(&["discnav", action]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disc_sources() {
        for p in ["bd://", "bd://menu", "dvd://1", "BLURAY://longest", r"D:\Movies\Film.iso", r"D:\Movies\Film.ISO", r"E:\BDMV", r"E:\BDMV\", "E:/VIDEO_TS/", r"E:\BDMV\index.bdmv", r"E:\VIDEO_TS\VIDEO_TS.IFO"] {
            assert!(is_disc_path(p), "{p}");
        }
        for p in [r"D:\Movies\Film.mkv", "https://example.com/a.mp4", r"D:\isolated\clip.mp4", r"D:\Movies\BDMV\STREAM\00001.m2ts", ""] {
            assert!(!is_disc_path(p), "{p}");
        }
    }
}
