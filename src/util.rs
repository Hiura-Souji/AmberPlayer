//! 共用小工具：寬字串、路徑、DPI、字型、訊息框。

use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 程式名稱（依介面語言：琥珀影音／Amber Player）
pub fn app_name() -> String {
    let n = crate::lang::tr("app.name");
    if n.is_empty() || n == "app.name" {
        "Amber Player".into()
    } else {
        n
    }
}

/// &str → 以 0 結尾的 UTF-16
pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 多段字串（篩選器用）：a\0b\0c\0\0
pub fn w_multi(parts: &[&str]) -> Vec<u16> {
    let mut v = Vec::new();
    for p in parts {
        v.extend(p.encode_utf16());
        v.push(0);
    }
    v.push(0);
    v
}

pub fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// 可攜式設定資料夾（與 mpv.exe 的 portable_config 慣例相同）
pub fn config_dir() -> PathBuf {
    exe_dir().join("portable_config")
}

pub fn fmt_time(t: f64) -> String {
    if !t.is_finite() || t < 0.0 {
        return "00:00".into();
    }
    let s = t as u64;
    let (h, m, s) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// 以 96 DPI 為基準縮放
pub fn sc(v: i32, dpi: u32) -> i32 {
    (v as i64 * dpi as i64 / 96) as i32
}

pub fn dpi_of(h: HWND) -> u32 {
    let d = unsafe { GetDpiForWindow(h) };
    if d == 0 {
        96
    } else {
        d
    }
}

pub fn rect(l: i32, t: i32, r: i32, b: i32) -> RECT {
    RECT { left: l, top: t, right: r, bottom: b }
}

pub fn pt_in(rc: &RECT, x: i32, y: i32) -> bool {
    x >= rc.left && x < rc.right && y >= rc.top && y < rc.bottom
}

pub fn x_lparam(lp: LPARAM) -> i32 {
    (lp & 0xffff) as u16 as i16 as i32
}

pub fn y_lparam(lp: LPARAM) -> i32 {
    ((lp >> 16) & 0xffff) as u16 as i16 as i32
}

pub fn loword(v: usize) -> u32 {
    (v & 0xffff) as u32
}

pub fn hiword(v: usize) -> u32 {
    ((v >> 16) & 0xffff) as u32
}

static UI_FONT: std::sync::RwLock<(String, i32)> = std::sync::RwLock::new((String::new(), 100));
static FONT_GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 介面字型與大小（百分比）；空字型＝跟著主題
pub fn set_ui_font(face: &str, scale: i32) {
    if let Ok(mut g) = UI_FONT.write() {
        *g = (face.trim().to_string(), scale.clamp(70, 200));
    }
    FONT_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub fn ui_font() -> (String, i32) {
    UI_FONT.read().map(|g| g.clone()).unwrap_or_default()
}

/// 字型快取用的鍵：DPI＋介面字型設定的版本
pub fn font_key(dpi: u32) -> u32 {
    dpi | (FONT_GEN.load(std::sync::atomic::Ordering::Relaxed) << 20)
}

pub fn make_font(px: i32, dpi: u32, face: &str) -> HFONT {
    let (over, scale) = ui_font();
    let icon = ["MDL2", "Fluent", "Icons", "Symbol", "Consolas"].iter().any(|k| face.contains(k));
    let face = if !over.is_empty() && !icon { over.as_str() } else { face };
    let px = if icon { px } else { px * scale.max(70) / 100 };
    let f = w(face);
    unsafe {
        CreateFontW(
            -sc(px, dpi),
            0,
            0,
            0,
            FW_NORMAL as _,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            CLEARTYPE_QUALITY as _,
            (DEFAULT_PITCH as u32) as _,
            f.as_ptr(),
        )
    }
}

pub fn msgbox(owner: HWND, text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let t = w(text);
    let c = w(&app_name());
    unsafe { MessageBoxW(owner, t.as_ptr(), c.as_ptr(), flags) }
}

/// 用系統預設程式開啟檔案、資料夾或網址
pub fn shell_open(file: &str, params: Option<&str>) {
    let f = w(file);
    let op = w("open");
    let p = params.map(w);
    unsafe {
        ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            f.as_ptr(),
            p.as_ref().map_or(null(), |v| v.as_ptr()),
            null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn set_text(h: HWND, s: &str) {
    let t = w(s);
    unsafe {
        SetWindowTextW(h, t.as_ptr());
    }
}

pub fn get_text(h: HWND) -> String {
    unsafe {
        let n = GetWindowTextLengthW(h);
        if n <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; n as usize + 1];
        GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        from_wide(&buf)
    }
}

pub fn file_ext(path: &str) -> String {
    std::path::Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// 建立子控制項並套用字型
pub unsafe fn create_ctrl(parent: HWND, class: &str, text: &str, style: u32, ex: u32, id: u32, font: HFONT) -> HWND {
    let c = w(class);
    let t = w(text);
    let h = CreateWindowExW(
        ex,
        c.as_ptr(),
        t.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(h, WM_SETFONT, font as usize, 1);
    h
}

/// 選擇資料夾（可選網路位置，例如 \\NAS\影片）
pub fn pick_folder(owner: HWND, title: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::{SHBrowseForFolderW, SHGetPathFromIDListW, BROWSEINFOW};
    let title = w(title);
    let mut name = vec![0u16; 260];
    unsafe {
        let bi = BROWSEINFOW {
            hwndOwner: owner,
            pidlRoot: null_mut(),
            pszDisplayName: name.as_mut_ptr(),
            lpszTitle: title.as_ptr(),
            ulFlags: 0x0001 | 0x0040, // BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE
            lpfn: None,
            lParam: 0,
            iImage: 0,
        };
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0;
        windows_sys::Win32::System::Com::CoTaskMemFree(pidl as _);
        ok.then(|| from_wide(&buf)).filter(|s| !s.is_empty())
    }
}

/// 讀取剪貼簿文字
pub fn clipboard_text(owner: HWND) -> String {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(owner) == 0 {
            return String::new();
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut s = String::new();
        if !h.is_null() {
            let p = GlobalLock(h as _) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(h as _);
            }
        }
        CloseClipboard();
        s
    }
}

/// 系統是否安裝了某字型（結果快取）
pub fn font_exists(face: &str) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use windows_sys::Win32::Graphics::Gdi::{EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW};
    static CACHE: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
    if let Some(v) = CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(face).copied())) {
        return v;
    }
    unsafe extern "system" fn cb(_: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, lp: LPARAM) -> i32 {
        *(lp as *mut bool) = true;
        0
    }
    let mut found = false;
    unsafe {
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfCharSet = DEFAULT_CHARSET;
        for (i, c) in face.encode_utf16().take(31).enumerate() {
            lf.lfFaceName[i] = c;
        }
        let dc = GetDC(null_mut());
        EnumFontFamiliesExW(dc, &lf, Some(cb), &mut found as *mut bool as LPARAM, 0);
        ReleaseDC(null_mut(), dc);
    }
    if let Ok(mut g) = CACHE.lock() {
        g.get_or_insert_with(HashMap::new).insert(face.to_string(), found);
    }
    found
}

/// 把文字放進剪貼簿
pub fn set_clipboard_text(owner: HWND, text: &str) {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        if OpenClipboard(owner) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                GlobalUnlock(h);
                SetClipboardData(CF_UNICODETEXT, h as _);
            }
        }
        CloseClipboard();
    }
}

/// 開啟檔案對話框（單選）；filter 為「說明, *.ext;…」，回傳選擇的路徑
pub fn open_dialog(owner: HWND, filter: &[&str], title: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filt = w_multi(filter);
    let mut buf = vec![0u16; 2048];
    let t = w(title);
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filt.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = t.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    Some(from_wide(&buf))
}

/// 另存新檔對話框；filter 為「說明\0*.ext\0…」，回傳選擇的路徑
pub fn save_dialog(owner: HWND, filter: &[&str], default_name: &str, ext: &str) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let filt = w_multi(filter);
    let mut buf = vec![0u16; 1024];
    for (i, c) in default_name.encode_utf16().take(1000).enumerate() {
        buf[i] = c;
    }
    let def_ext = w(ext);
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = owner;
        ofn.lpstrFilter = filt.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrDefExt = def_ext.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
        if GetSaveFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    Some(from_wide(&buf))
}

/// 從任意文字（例如 B 站、抖音 App 的分享文字「【標題】 https://b23.tv/xxxx」）取出可播放的網址。
/// - 有 scheme 的網址（http、https、rtsp、rtmp、smb、ftp、mms、udp…）：遇到空白、全形標點、引號就截斷
/// - 沒有 scheme 的常見影音網址（b23.tv/…、www.…）自動補上 https://
/// - 單獨的 BV 號自動轉成 B 站網址
/// - 整行是本機或網路芳鄰路徑（C:\…、\\NAS\…）則整行保留
pub fn extract_urls(text: &str) -> Vec<String> {
    fn stop(c: char) -> bool {
        c.is_whitespace()
            || matches!(c, '"' | '\'' | '<' | '>' | '`' | '|' | '^' | '{' | '}')
            || ('\u{3000}'..='\u{303F}').contains(&c) // 全形標點（、。「」【】《》…）
            || ('\u{FF00}'..='\u{FFEF}').contains(&c) // 全形字元（，！？（）：…）
            || ('\u{4E00}'..='\u{9FFF}').contains(&c) // 中文字
            || ('\u{2018}'..='\u{201F}').contains(&c)
            || c == '\u{2026}'
    }
    fn trim_tail(s: &str) -> &str {
        s.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']'])
    }
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let l = line.trim().trim_matches('"');
        if l.is_empty() {
            continue;
        }
        let b = l.as_bytes();
        let is_path = (b.len() > 2 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') && b[0].is_ascii_alphabetic()) || l.starts_with("\\\\");
        if is_path {
            out.push(l.to_string());
            continue;
        }
        let mut found = false;
        let mut rest = l;
        while let Some(i) = rest.find("://") {
            // 往回找 scheme（英文字母、數字、+ - .）
            let head = &rest[..i];
            let start = head.char_indices().rev().find(|(_, c)| !(c.is_ascii_alphanumeric() || *c == '+' || *c == '-' || *c == '.')).map(|(p, c)| p + c.len_utf8()).unwrap_or(0);
            let scheme = &head[start..];
            let tail = &rest[i + 3..];
            let end = tail.find(stop).unwrap_or(tail.len());
            let url = trim_tail(&rest[start..i + 3 + end]);
            if !scheme.is_empty() && url.len() > scheme.len() + 3 {
                out.push(url.to_string());
                found = true;
            }
            rest = &tail[end..];
        }
        if found {
            continue;
        }
        for tok in l.split(stop).filter(|t| !t.is_empty()) {
            let t = trim_tail(tok);
            let lower = t.to_ascii_lowercase();
            let known = ["b23.tv/", "bilibili.com/", "www.", "youtu.be/", "youtube.com/", "v.douyin.com/", "douyin.com/", "iqiyi.com/", "youku.com/", "v.qq.com/", "mgtv.com/", "ixigua.com/", "acfun.cn/", "weibo.com/", "huya.com/", "douyu.com/", "xiaohongshu.com/", "xhslink.com/", "ani.gamer.com.tw/"];
            if known.iter().any(|k| lower.starts_with(k) || lower.contains(&format!(".{k}"))) {
                out.push(format!("https://{t}"));
            } else if t.len() == 12 && t.starts_with("BV") && t[2..].chars().all(|c| c.is_ascii_alphanumeric()) {
                out.push(format!("https://www.bilibili.com/video/{t}"));
            }
        }
    }
    let mut out: Vec<String> = out.into_iter().map(|u| normalize_url(&u)).collect();
    out.dedup();
    out
}

/// 整理常見網址：B 站多語系路徑（/zh-Hans/video/…）yt-dlp 不認得，改回 /video/…
pub fn normalize_url(u: &str) -> String {
    let lower = u.to_ascii_lowercase();
    if lower.contains("bilibili.com/") {
        for loc in ["/zh-hans/", "/zh-hant/", "/zh-cn/", "/zh-tw/", "/en/", "/ja/"] {
            if let Some(i) = lower.find(loc) {
                if lower[i + loc.len()..].starts_with("video/") || lower[i + loc.len()..].starts_with("bangumi/") {
                    return format!("{}/{}", &u[..i], &u[i + loc.len()..]);
                }
            }
        }
    }
    u.to_string()
}

/// 現在的本地時間「2026-11-05 22:40:01」（記錄檔用）
pub fn now_string() -> String {
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }
}

/// 選顏色（Windows 色彩對話框）；回傳 RRGGBB
pub fn pick_color(owner: HWND, init: u32) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
    static mut CUSTOM: [u32; 16] = [0xFFFFFF; 16];
    let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
    cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
    cc.hwndOwner = owner;
    cc.rgbResult = init;
    cc.lpCustColors = std::ptr::addr_of_mut!(CUSTOM) as *mut u32;
    cc.Flags = CC_RGBINIT | CC_FULLOPEN;
    if unsafe { ChooseColorW(&mut cc) } == 0 {
        return None;
    }
    let c = cc.rgbResult;
    Some(format!("{:02X}{:02X}{:02X}", c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff))
}
