//! 網路相關介面：開啟網址視窗、區網常用資料夾。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::util::*;
use crate::{app, appcfg};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ───────────── 區網常用資料夾 ─────────────

fn places_path() -> PathBuf {
    config_dir().join("lan_places.txt")
}

/// （顯示名稱, 路徑）
pub fn lan_places() -> Vec<(String, String)> {
    std::fs::read_to_string(places_path())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}'))
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(';'))
        .map(|l| match l.split_once('|') {
            Some((n, p)) => (n.trim().to_string(), p.trim().to_string()),
            None => {
                let name = std::path::Path::new(l).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| l.to_string());
                (name, l.to_string())
            }
        })
        .collect()
}

fn ensure_places_file() {
    let p = places_path();
    if !p.exists() {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(
            &p,
            "; 琥珀影音區網常用資料夾，一行一個：顯示名稱|路徑（也可以只寫路徑）\r\n; 例如：NAS 動畫|\\\\NAS\\Video\\Anime\r\n",
        );
    }
}

pub fn lan_add() {
    let Some(dir) = pick_folder(hmain(), &tr("lan.pick")) else { return };
    ensure_places_file();
    let name = std::path::Path::new(&dir).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| dir.clone());
    let mut text = std::fs::read_to_string(places_path()).unwrap_or_default();
    if !text.ends_with('\n') && !text.is_empty() {
        text.push_str("\r\n");
    }
    text.push_str(&format!("{name}|{dir}\r\n"));
    let _ = std::fs::write(places_path(), text);
}

/// 管理常用資料夾的視窗（新增、改名、改路徑、排順序）
pub fn lan_edit() {
    ensure_places_file();
    crate::listedit::open_places(&places_path(), lan_places());
}

/// 開啟整個資料夾（mpv 會把資料夾內的檔案加入播放清單）
pub fn lan_open(path: &str) {
    if std::fs::metadata(path).is_err() {
        msgbox(hmain(), &trf("lan.unreachable", &[path]), MB_ICONWARNING);
        return;
    }
    mpv().cmd(&["loadfile", path, "replace"]);
}

// ───────────── 開啟網址視窗 ─────────────

const CLASS: &str = "AmberPlayerOpenUrl";
const IDC_URL: u32 = 401;
const IDC_QUALITY: u32 = 402;
const IDC_ENQUEUE: u32 = 403;
const HISTORY_MAX: usize = 30;

/// （yt-dlp 格式, 顯示名稱的語言鍵或文字）
pub const QUALITIES: &[(&str, &str)] = &[
    ("", "url.q_auto"),
    ("bv*[height<=2160]+ba/b[height<=2160]/b", "2160p (4K)"),
    ("bv*[height<=1440]+ba/b[height<=1440]/b", "1440p"),
    ("bv*[height<=1080]+ba/b[height<=1080]/b", "1080p"),
    ("bv*[height<=720]+ba/b[height<=720]/b", "720p"),
    ("bv*[height<=480]+ba/b[height<=480]/b", "480p"),
    ("ba/b", "url.q_audio"),
];

static HWND_URL: AtomicIsize = AtomicIsize::new(0);

pub fn url_hwnd() -> HWND {
    HWND_URL.load(Ordering::Relaxed) as HWND
}

struct U {
    url: HWND,
    quality: HWND,
    font: HFONT,
}

thread_local! {
    static UST: RefCell<Option<U>> = const { RefCell::new(None) };
}

fn history_path() -> PathBuf {
    config_dir().join("url_history.txt")
}

fn history() -> Vec<String> {
    std::fs::read_to_string(history_path())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

pub fn history_len() -> usize {
    history().len()
}

pub fn clear_history() {
    let _ = std::fs::remove_file(history_path());
}

fn save_history(urls: &[String]) {
    if crate::recent::private() {
        return;
    }
    let mut h = history();
    for u in urls.iter().rev() {
        h.retain(|x| x != u);
        h.insert(0, u.clone());
    }
    h.truncate(HISTORY_MAX);
    let _ = std::fs::write(history_path(), h.join("\r\n"));
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(url_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn open_url_dialog() {
    let existing = url_hwnd();
    if !existing.is_null() {
        unsafe {
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let (ww, wh) = (sc(620, d), sc(220, d));
        let mut mr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut mr);
        let x = (mr.left + mr.right - ww) / 2;
        let y = (mr.top + mr.bottom - wh) / 2;
        let cls = w(CLASS);
        let title = w(&tr("url.title"));
        let win = CreateWindowExW(
            WS_EX_DLGMODALFRAME,
            cls.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CAPTION | WS_SYSMENU,
            x,
            y,
            ww,
            wh,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_URL.store(win as isize, Ordering::Relaxed);
        let font = make_font(13, d, "Microsoft JhengHei UI");
        let p = sc(14, d);
        let mut cr: RECT = std::mem::zeroed();
        GetClientRect(win, &mut cr);
        let cw = cr.right - p * 2;
        let lbl = create_ctrl(win, "STATIC", &tr("url.label"), 0x80, 0, 0, font);
        MoveWindow(lbl, p, p, cw, sc(20, d), 1);
        let url = create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | (CBS_DROPDOWN as u32) | (CBS_AUTOHSCROLL as u32), 0, IDC_URL, font);
        MoveWindow(url, p, p + sc(24, d), cw, sc(300, d), 1);
        let ql = create_ctrl(win, "STATIC", &tr("url.quality"), 0x80 | 0x200, 0, 0, font);
        MoveWindow(ql, p, p + sc(64, d), sc(70, d), sc(26, d), 1);
        let quality = create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | (CBS_DROPDOWNLIST as u32), 0, IDC_QUALITY, font);
        MoveWindow(quality, p + sc(72, d), p + sc(64, d), sc(200, d), sc(300, d), 1);
        let bw = sc(120, d);
        let bh = sc(30, d);
        let by = cr.bottom - p - bh;
        let b1 = create_ctrl(win, "BUTTON", &tr("url.play"), WS_TABSTOP | (BS_DEFPUSHBUTTON as u32), 0, 1, font);
        MoveWindow(b1, cr.right - p - bw * 3 - sc(16, d), by, bw, bh, 1);
        let b2 = create_ctrl(win, "BUTTON", &tr("url.enqueue"), WS_TABSTOP | (BS_PUSHBUTTON as u32), 0, IDC_ENQUEUE, font);
        MoveWindow(b2, cr.right - p - bw * 2 - sc(8, d), by, bw, bh, 1);
        let b3 = create_ctrl(win, "BUTTON", &tr("url.cancel"), WS_TABSTOP | (BS_PUSHBUTTON as u32), 0, 2, font);
        MoveWindow(b3, cr.right - p - bw, by, bw, bh, 1);

        for h in history() {
            let t = w(&h);
            SendMessageW(url, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let clip = clipboard_text(hmain());
        let first = clip.lines().map(|l| l.trim()).find(|l| l.contains("://")).map(|s| s.to_string()).or_else(|| history().into_iter().next());
        if let Some(f) = first {
            set_text(url, &f);
        }
        for (_, label) in QUALITIES {
            let text = if label.starts_with("url.") { tr(label) } else { label.to_string() };
            let t = w(&text);
            SendMessageW(quality, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let qi = appcfg::get().url_quality.clamp(0, QUALITIES.len() as i32 - 1);
        SendMessageW(quality, CB_SETCURSEL, qi as usize, 0);
        UST.with(|c| *c.borrow_mut() = Some(U { url, quality, font }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(url);
        // 全選網址文字，方便直接貼上覆蓋
        SendMessageW(url, CB_SETEDITSEL, 0, 0xFFFF_0000u32 as isize);
    }
}

fn submit(h: HWND, append: bool) {
    let Some((text, qi)) = UST.with(|c| {
        c.try_borrow().ok().and_then(|g| {
            g.as_ref().map(|u| {
                let qi = unsafe { SendMessageW(u.quality, CB_GETCURSEL, 0, 0) } as i64;
                (get_text(u.url), qi.max(0) as usize)
            })
        })
    }) else {
        return;
    };
    // 貼上分享文字（含標題）也可以：只取出網址；沒有網址時當成本機路徑
    let mut urls = extract_urls(&text);
    if urls.is_empty() && !text.trim().is_empty() {
        urls.push(text.trim().trim_matches('"').to_string());
    }
    if urls.is_empty() {
        msgbox(h, &tr("url.empty"), MB_ICONINFORMATION);
        return;
    }
    appcfg::update(|c| c.url_quality = qi as i32);
    save_history(&urls);
    let fmt = QUALITIES.get(qi).map(|q| q.0).unwrap_or("");
    let opts = if fmt.is_empty() { String::new() } else { format!("ytdl-format=%{}%{}", fmt.len(), fmt) };
    for (i, u) in urls.iter().enumerate() {
        let mode = if append { "append-play" } else if i == 0 { "replace" } else { "append" };
        app::loadfile_with_opts(u, mode, &opts);
    }
    unsafe {
        DestroyWindow(h);
    }
}

unsafe extern "system" fn url_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                1 => submit(h, false),
                IDC_ENQUEUE => submit(h, true),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_URL.store(0, Ordering::Relaxed);
            if let Some(u) = UST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                DeleteObject(u.font as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
