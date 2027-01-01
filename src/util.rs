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

/// 記錄檔的資料夾：portable_config\_log。以前記錄檔散在設定資料夾和程式資料夾裡，現在集中放這裡
pub fn log_dir() -> PathBuf {
    config_dir().join("_log")
}

/// 某個記錄檔的路徑（資料夾不在就先建立）
pub fn log_file(name: &str) -> PathBuf {
    let d = log_dir();
    let _ = std::fs::create_dir_all(&d);
    d.join(name)
}

/// 以前放在設定資料夾的記錄檔
const OLD_CONFIG_LOGS: &[&str] = &["start.log", "close.log", "load.log", "load_slow.log", "menu_slow.log", "bahamut.log", "cast.log", "vsynth.log"];
/// 以前放在程式資料夾的記錄檔
const OLD_EXE_LOGS: &[&str] = &["crash.log", "hang.log", "diag.log", "frame.log"];

/// 把舊位置的記錄檔搬進 _log（啟動時做一次）。新位置已經有同名的，舊的改名成 .old.log 一起搬過去
pub fn migrate_logs() {
    migrate_logs_in(&config_dir(), &exe_dir(), &log_dir());
}

fn migrate_logs_in(cfg: &std::path::Path, exe: &std::path::Path, dest: &std::path::Path) {
    let old: Vec<PathBuf> = OLD_CONFIG_LOGS.iter().map(|n| cfg.join(n)).chain(OLD_EXE_LOGS.iter().map(|n| exe.join(n))).filter(|p| p.is_file()).collect();
    if old.is_empty() {
        return;
    }
    let _ = std::fs::create_dir_all(dest);
    for p in old {
        let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
        let to = dest.join(name);
        let to = if to.exists() { dest.join(format!("{}.old.log", name.trim_end_matches(".log"))) } else { to };
        // 搬不動（檔案正被別的程式開著）就留在原地，下次再試
        if std::fs::rename(&p, &to).is_err() && std::fs::copy(&p, &to).is_ok() {
            let _ = std::fs::remove_file(&p);
        }
    }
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

static UI_LANG: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// 介面語言改變：字型要跟著換，快取的字型全部失效
pub fn set_ui_lang(code: &str) {
    if let Ok(mut g) = UI_LANG.write() {
        *g = code.to_string();
    }
    FONT_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// 各語言預設的介面字型。主題和各視窗指定的是繁體中文用的字型（微軟正黑體等）；
/// 其他語言改用 Windows 在該語言的預設介面字型，字形、標點和假名才是那個語言的樣子。
/// 圖示字型、等寬字型和主題特別指定的其他字型不動。
pub fn lang_face<'a>(lang: &str, face: &'a str) -> &'a str {
    let general = matches!(face, "Microsoft JhengHei UI" | "Microsoft JhengHei" | "Microsoft YaHei UI" | "Microsoft YaHei" | "Segoe UI");
    if !general {
        return face;
    }
    let l = lang.to_ascii_lowercase();
    if l.is_empty() || l == "zh" || l.starts_with("zh-tw") || l.starts_with("zh-hk") || l.starts_with("zh-mo") || l.starts_with("zh-hant") {
        face
    } else if l.starts_with("zh") {
        "Microsoft YaHei UI"
    } else if l.starts_with("ja") {
        "Yu Gothic UI"
    } else if l.starts_with("ko") {
        "Malgun Gothic"
    } else {
        "Segoe UI"
    }
}

/// 畫在影片上的小標籤（規格角標、來源資訊列）用的字型：和介面同一個，不跟著 OSD 字型。
/// OSD 字型可能是等寬或手寫風的字型，字寬差很多，底框和文字會對不上
pub fn overlay_face() -> String {
    let (over, _) = ui_font();
    if !over.is_empty() {
        return over;
    }
    const BASE: &str = "Microsoft JhengHei UI";
    let lang = UI_LANG.read().map(|g| g.clone()).unwrap_or_default();
    let by_lang = lang_face(&lang, BASE);
    if by_lang != BASE && font_exists(by_lang) {
        by_lang.to_string()
    } else {
        BASE.to_string()
    }
}

/// 用指定字型量一段文字有多寬，單位是「字級的倍數」（字級＝字的格子高度，和 ASS 的 \fs 同一種算法）。
/// 量不到（沒有這個字型的 DC 等）回傳 None
pub fn text_width_em(face: &str, text: &str, bold: bool) -> Option<f64> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::SIZE;
    use windows_sys::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC, DeleteObject, GetTextExtentPoint32W, SelectObject};
    if text.is_empty() {
        return Some(0.0);
    }
    type Key = (String, String, bool);
    static CACHE: Mutex<Option<HashMap<Key, f64>>> = Mutex::new(None);
    let key: Key = (face.to_string(), text.to_string(), bold);
    if let Some(v) = CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&key).copied())) {
        return Some(v);
    }
    // 用大一點的字量，四捨五入的誤差才小
    const H: i32 = 200;
    let f = w(face);
    let t: Vec<u16> = text.encode_utf16().collect();
    let width = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        // 高度給正數＝整個字格的高度（上緣＋下緣）
        let font = CreateFontW(H, 0, 0, 0, if bold { FW_BOLD } else { FW_NORMAL } as _, 0, 0, 0, DEFAULT_CHARSET as _, 0, 0, CLEARTYPE_QUALITY as _, 0, f.as_ptr());
        let old = SelectObject(dc, font as _);
        let mut sz = SIZE { cx: 0, cy: 0 };
        let ok = GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz) != 0;
        SelectObject(dc, old);
        DeleteObject(font as _);
        DeleteDC(dc);
        if !ok {
            return None;
        }
        sz.cx as f64 / H as f64
    };
    if let Ok(mut g) = CACHE.lock() {
        let m = g.get_or_insert_with(HashMap::new);
        // 碼率、網速這些數字一直變，別讓快取無限長大
        if m.len() > 400 {
            m.clear();
        }
        m.insert(key, width);
    }
    Some(width)
}

pub fn make_font(px: i32, dpi: u32, face: &str) -> HFONT {
    let (over, scale) = ui_font();
    let icon = ["MDL2", "Fluent", "Icons", "Symbol", "Consolas"].iter().any(|k| face.contains(k));
    let lang = UI_LANG.read().map(|g| g.clone()).unwrap_or_default();
    let by_lang = lang_face(&lang, face);
    // 使用者自己指定的字型優先；語言預設字型沒安裝時維持原本的
    let face = if !over.is_empty() && !icon {
        over.as_str()
    } else if by_lang != face && font_exists(by_lang) {
        by_lang
    } else {
        face
    };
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
    let owner = crate::skin::top_owner(owner);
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
    let owner = crate::skin::top_owner(owner);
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
        let _d = crate::app::SysDialog::enter();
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
    open_dialog_with(owner, filter, title, false)
}

/// 同上；keep_links＝選到捷徑（.lnk）時回傳捷徑本身，不要換成它指向的檔案
pub fn open_dialog_with(owner: HWND, filter: &[&str], title: &str, keep_links: bool) -> Option<String> {
    let owner = crate::skin::top_owner(owner);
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
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY | if keep_links { OFN_NODEREFERENCELINKS } else { 0 };
        let _d = crate::app::SysDialog::enter();
        if GetOpenFileNameW(&mut ofn) == 0 {
            return None;
        }
    }
    Some(from_wide(&buf))
}

/// 另存新檔對話框；filter 為「說明\0*.ext\0…」，回傳選擇的路徑
pub fn save_dialog(owner: HWND, filter: &[&str], default_name: &str, ext: &str) -> Option<String> {
    let owner = crate::skin::top_owner(owner);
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
        let _d = crate::app::SysDialog::enter();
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
    let owner = crate::skin::top_owner(owner);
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

/// 安全寫檔：先寫到同資料夾、每次都不同名的暫存檔，完整寫好並 sync 才換掉原檔。
/// 寫到一半當機或斷電，原檔仍然完整；兩個程式同時寫也不會互相截斷暫存檔（結果是後寫的那份完整取代）。
/// 任何一步失敗都會刪掉暫存檔
pub fn write_atomic(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    static SEQ: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    struct Cleanup(PathBuf, bool);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            if !self.1 {
                let _ = std::fs::remove_file(&self.0);
            }
        }
    }
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut f = None;
    let mut tmp = PathBuf::new();
    for _ in 0..16 {
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        tmp = dir.join(format!("{name}.{}-{n}.tmp~", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(h) => {
                f = Some(h);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let mut f = f.ok_or_else(|| std::io::Error::other("no temp name"))?;
    let mut guard = Cleanup(tmp.clone(), false);
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    guard.1 = true;
    Ok(())
}

/// 寫一行到 _log\diag.log；不能寫時改寫到暫存資料夾的 AmberPlayer-diag.log（除錯用，失敗就算了）
pub fn diag_note(msg: &str) {
    use std::io::Write;
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    for p in [log_file("diag.log"), std::env::temp_dir().join("AmberPlayer-diag.log")] {
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            if writeln!(f, "[{t}] {msg}").is_ok() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod write_atomic_tests {
    fn test_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("amber_atomic_{tag}_{}_{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn leftovers(d: &std::path::Path) -> usize {
        std::fs::read_dir(d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".tmp~")).count()
    }

    /// 兩個執行緒同時反覆寫同一個檔：結果一定是其中一份完整內容、至少各成功過一次，而且不留暫存檔
    #[test]
    fn concurrent_writers() {
        let d = test_dir("conc");
        let p = d.join("cfg.ini");
        let a = vec![b'a'; 200_000];
        let b = vec![b'b'; 150_000];
        let ts: Vec<_> = [a.clone(), b.clone()]
            .into_iter()
            .map(|data| {
                let p = p.clone();
                std::thread::spawn(move || {
                    let mut ok = 0;
                    for _ in 0..30 {
                        if super::write_atomic(&p, &data).is_ok() {
                            ok += 1;
                        }
                    }
                    ok
                })
            })
            .collect();
        let oks: Vec<i32> = ts.into_iter().map(|t| t.join().unwrap()).collect();
        // Windows 上兩邊同時 rename 可能偶爾失敗（目標被佔用），但不能全部失敗
        assert!(oks.iter().all(|&n| n > 0), "寫入成功次數 {oks:?}");
        let got = std::fs::read(&p).unwrap();
        assert!(got == a || got == b, "內容被混寫，長度 {}", got.len());
        assert_eq!(leftovers(&d), 0, "留下暫存檔");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 寫入失敗（目標是資料夾，rename 會失敗）：回傳錯誤、原本的東西不變、不留暫存檔
    #[test]
    fn failure_cleans_up() {
        let d = test_dir("fail");
        let target = d.join("is_a_dir");
        std::fs::create_dir_all(target.join("inner")).unwrap();
        assert!(super::write_atomic(&target, b"data").is_err());
        assert!(target.join("inner").is_dir());
        assert_eq!(leftovers(&d), 0, "失敗後留下暫存檔");
        // 資料夾不存在：直接失敗
        assert!(super::write_atomic(&d.join("no_such_dir").join("x.ini"), b"data").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 正常寫入：內容正確、覆寫舊檔、不留暫存檔
    #[test]
    fn replaces_existing() {
        let d = test_dir("ok");
        let p = d.join("a.ini");
        std::fs::write(&p, b"old").unwrap();
        super::write_atomic(&p, b"new content").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new content");
        assert_eq!(leftovers(&d), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}

/// SHA-256（下載檔案的完整性檢查；外部元件都固定版本與雜湊值）
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, b) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

#[cfg(test)]
mod sha_tests {
    #[test]
    fn sha256_vectors() {
        assert_eq!(super::sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(super::sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = vec![b'a'; 1000];
        assert_eq!(super::sha256_hex(&long), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }
}

#[cfg(test)]
mod lang_face_tests {
    use super::lang_face;

    #[test]
    fn each_language_gets_its_own_ui_font() {
        // 繁體中文：照主題原本指定的
        assert_eq!(lang_face("zh-TW", "Microsoft JhengHei UI"), "Microsoft JhengHei UI");
        assert_eq!(lang_face("zh-TW", "Segoe UI"), "Segoe UI");
        assert_eq!(lang_face("", "Microsoft JhengHei UI"), "Microsoft JhengHei UI");
        // 其他語言：換成該語言的預設介面字型
        assert_eq!(lang_face("zh-CN", "Microsoft JhengHei UI"), "Microsoft YaHei UI");
        assert_eq!(lang_face("zh-CN", "Segoe UI"), "Microsoft YaHei UI");
        assert_eq!(lang_face("ja", "Microsoft JhengHei UI"), "Yu Gothic UI");
        assert_eq!(lang_face("ja", "Microsoft YaHei UI"), "Yu Gothic UI");
        assert_eq!(lang_face("en", "Microsoft JhengHei UI"), "Segoe UI");
        assert_eq!(lang_face("ko", "Microsoft JhengHei"), "Malgun Gothic");
        assert_eq!(lang_face("fr", "Microsoft JhengHei UI"), "Segoe UI");
        // 圖示、等寬和主題特別指定的字型不動
        assert_eq!(lang_face("ja", "Segoe MDL2 Assets"), "Segoe MDL2 Assets");
        assert_eq!(lang_face("en", "Consolas"), "Consolas");
        assert_eq!(lang_face("ja", "LXGW WenKai TC"), "LXGW WenKai TC");
    }
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn old_logs_move_into_the_log_folder() {
        let base = std::env::temp_dir().join(format!("amber_logmove_{}", std::process::id()));
        let (cfg, exe, dest) = (base.join("portable_config"), base.clone(), base.join("portable_config").join("_log"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&cfg).unwrap();
        std::fs::write(cfg.join("start.log"), "a").unwrap();
        std::fs::write(cfg.join("cast.log"), "b").unwrap();
        std::fs::write(exe.join("crash.log"), "c").unwrap();
        // 不是記錄檔的不動
        std::fs::write(cfg.join("mpv.conf"), "x").unwrap();
        std::fs::write(cfg.join("my.log"), "y").unwrap();
        migrate_logs_in(&cfg, &exe, &dest);
        assert_eq!(std::fs::read_to_string(dest.join("start.log")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(dest.join("cast.log")).unwrap(), "b");
        assert_eq!(std::fs::read_to_string(dest.join("crash.log")).unwrap(), "c");
        assert!(!cfg.join("start.log").exists() && !exe.join("crash.log").exists());
        assert!(cfg.join("mpv.conf").exists() && cfg.join("my.log").exists());
        // 新位置已經有同名的：舊的改名成 .old.log，兩個都留著
        std::fs::write(cfg.join("start.log"), "older").unwrap();
        migrate_logs_in(&cfg, &exe, &dest);
        assert_eq!(std::fs::read_to_string(dest.join("start.log")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(dest.join("start.old.log")).unwrap(), "older");
        assert!(!cfg.join("start.log").exists());
        // 沒有舊檔時不會平白建立資料夾
        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        migrate_logs_in(&empty, &empty, &empty.join("_log"));
        assert!(!empty.join("_log").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
