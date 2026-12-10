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

fn read() -> Vec<(String, String)> {
    std::fs::read_to_string(path())
        .unwrap_or_default()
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
    if p.is_empty() || is_temp_list(p) {
        return;
    }
    let title = if p.contains("://") { title.replace(['|', '\r', '\n'], " ") } else { String::new() };
    let mut items: Vec<String> = std::fs::read_to_string(path())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty() && l.split('|').next() != Some(p))
        .collect();
    items.insert(0, if title.is_empty() { p.to_string() } else { format!("{p}|{title}") });
    items.truncate(MAX);
    if let Err(e) = crate::util::write_atomic(&path(), items.join("\r\n").as_bytes()) {
        crate::util::diag_note(&format!("最近播放寫入失敗：{e}"));
    }
    invalidate();
}

pub fn clear() {
    let _ = std::fs::remove_file(path());
    invalidate();
}

/// DLNA 用的暫存清單不記錄
fn is_temp_list(p: &str) -> bool {
    std::path::Path::new(p).file_name().is_some_and(|n| n.to_string_lossy().starts_with("amber-dlna-")) || p.contains("amber-pl-")
}
