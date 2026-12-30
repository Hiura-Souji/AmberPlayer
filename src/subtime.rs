//! 字幕時間調整（類似 AdjustAssTime）：批次平移時間軸、轉換 FPS、合併多個字幕。
//! 原檔不動，另存為「原檔名.delay 500ms.ass」之類的新檔。

use crate::app::{hmain, mpv};
use crate::asstools::{self, Xform};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerSubTime";
const IDC_FILES: u32 = 100;
const IDC_ADD: u32 = 101;
const IDC_ADD_CUR: u32 = 102;
const IDC_REMOVE: u32 = 103;
const IDC_UP: u32 = 104;
const IDC_DOWN: u32 = 105;
const IDC_MODE: u32 = 106;
const IDC_A: u32 = 107;
const IDC_B: u32 = 108;
const IDC_LA: u32 = 109;
const IDC_LB: u32 = 110;
const IDC_GO: u32 = 111;
const IDC_STATUS: u32 = 112;
const IDC_USE_DELAY: u32 = 113;
const IDC_LOAD: u32 = 114;
const IDC_ALASS: u32 = 115;
const LB_ADDSTRING: u32 = 0x0180;
const LB_GETCURSEL: u32 = 0x0188;
const LB_SETCURSEL: u32 = 0x0186;
const LB_RESETCONTENT: u32 = 0x0184;
const CB_ADDSTRING: u32 = 0x0143;
const CB_GETCURSEL: u32 = 0x0147;
const CB_SETCURSEL: u32 = 0x014E;
const CBN_SELCHANGE: u32 = 1;

struct S {
    files_lb: HWND,
    mode: HWND,
    la: HWND,
    lb: HWND,
    a: HWND,
    b: HWND,
    use_delay: HWND,
    alass: HWND,
    load: HWND,
    status: HWND,
    font: HFONT,
    files: Vec<PathBuf>,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_ST: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_ST.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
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

/// 目前播放中的外掛字幕（.ass／.ssa／.srt）
fn current_subs() -> Vec<PathBuf> {
    let m = mpv();
    let sid = m.get_i64("sid").unwrap_or(0);
    let tracks = m.get_node("track-list").unwrap_or_default();
    let mut v: Vec<(bool, PathBuf)> = tracks
        .as_array()
        .iter()
        .filter(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub"))
        .filter_map(|t| {
            let f = t.get("external-filename").and_then(|n| n.as_str())?;
            let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
            Some((id == sid, PathBuf::from(f)))
        })
        .filter(|(_, p)| p.is_file() && p.extension().is_some_and(|e| matches!(e.to_string_lossy().to_ascii_lowercase().as_str(), "ass" | "ssa" | "srt")))
        .collect();
    // 正在顯示的排第一
    v.sort_by_key(|(sel, _)| !*sel);
    v.into_iter().map(|(_, p)| p).collect()
}

pub fn open() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(640), bottom: s(600) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("st.title")).as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_ST.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        put(create_ctrl(win, "STATIC", &tr("st.files"), 0, 0, 0, font), 16, 12, 400, 22);
        // 每一列自己畫（skin::own_list_paths）：選取列跟著主題；路徑太長時省略中間的資料夾、保留檔名。
        // 以前開了水平捲軸（WS_HSCROLL）但沒設定捲動範圍，捲軸不會出現，長路徑的檔名直接被切掉
        let files_lb = put(create_ctrl(win, "LISTBOX", "", WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | crate::skin::OWN_LIST_STYLE, WS_EX_CLIENTEDGE, IDC_FILES, font), 16, 36, 470, 150);
        crate::skin::own_list_paths(files_lb);
        for (i, (id, k)) in [(IDC_ADD, "st.add"), (IDC_ADD_CUR, "st.add_cur"), (IDC_REMOVE, "st.remove"), (IDC_UP, "st.up"), (IDC_DOWN, "st.down")].iter().enumerate() {
            put(create_ctrl(win, "BUTTON", &tr(k), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, *id, font), 496, 36 + i as i32 * 31, 128, 28);
        }
        put(create_ctrl(win, "STATIC", &tr("st.mode"), 0, 0, 0, font), 16, 202, 120, 24);
        let mode = put(create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | 0x3, 0, IDC_MODE, font), 140, 198, 346, 200);
        for k in ["st.m_shift", "st.m_fps", "st.m_merge", "st.m_auto", "st.m_auto1"] {
            let t = w(&tr(k));
            SendMessageW(mode, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        SendMessageW(mode, CB_SETCURSEL, 0, 0);
        let la = put(create_ctrl(win, "STATIC", "", 0, 0, IDC_LA, font), 16, 240, 470, 22);
        let a = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_A, font), 16, 264, 470, 28);
        let lb = put(create_ctrl(win, "STATIC", "", 0, 0, IDC_LB, font), 16, 300, 470, 22);
        let b = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_B, font), 16, 324, 470, 28);
        let use_delay = put(create_ctrl(win, "BUTTON", "", WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_USE_DELAY, font), 496, 264, 128, 28);
        let alass = put(create_ctrl(win, "BUTTON", &tr("st.alass"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_ALASS, font), 496, 324, 128, 28);
        let load = put(create_ctrl(win, "BUTTON", &tr("st.load"), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, IDC_LOAD, font), 16, 362, 470, 24);
        SendMessageW(load, BM_SETCHECK, 1, 0);
        let status = put(create_ctrl(win, "STATIC", "", 0x80, 0, IDC_STATUS, font), 16, 390, 608, 166);
        put(create_ctrl(win, "BUTTON", &tr("st.go"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_GO, font), 410, 560, 110, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 526, 560, 98, 32);
        ST.with(|c| *c.borrow_mut() = Some(S { files_lb, mode, la, lb, a, b, use_delay, alass, load, status, font, files: Vec::new() }));
        crate::skin::apply(win);
        add_files(current_subs());
        mode_changed();
        crate::skin::show_ready(win);
    }
}

/// 直接開成「自動對時」模式
pub fn open_auto() {
    open_mode(MODE_AUTO);
}

/// 直接開成「自動對時（只有一部影片）」模式
pub fn open_auto1() {
    open_mode(MODE_AUTO1);
}

/// 功能下拉選單的第幾項
const MODE_AUTO: isize = 3;
const MODE_AUTO1: isize = 4;

fn open_mode(i: isize) {
    open();
    if let Some(m) = with(|s| s.mode) {
        unsafe {
            SendMessageW(m, CB_SETCURSEL, i as usize, 0);
        }
        mode_changed();
    }
}

fn refresh_list() {
    let Some((lb, files)) = with(|s| (s.files_lb, s.files.clone())) else { return };
    unsafe {
        SendMessageW(lb, LB_RESETCONTENT, 0, 0);
        for f in &files {
            let t = w(&f.to_string_lossy());
            SendMessageW(lb, LB_ADDSTRING, 0, t.as_ptr() as isize);
        }
    }
}

fn add_files(v: Vec<PathBuf>) {
    with(|s| {
        for f in v {
            if !s.files.contains(&f) {
                s.files.push(f);
            }
        }
    });
    refresh_list();
}

fn mode() -> isize {
    with(|s| unsafe { SendMessageW(s.mode, CB_GETCURSEL, 0, 0) }).unwrap_or(0)
}

fn mode_changed() {
    let m = mode();
    let Some((la, lb, a, b, ud, al)) = with(|s| (s.la, s.lb, s.a, s.b, s.use_delay, s.alass)) else { return };
    unsafe { ShowWindow(al, if m == 0 || m == MODE_AUTO { SW_SHOW } else { SW_HIDE }) };
    set_text(al, &tr(if m == MODE_AUTO { "st.browse" } else { "st.alass" }));
    let delay = mpv().get_f64("sub-delay").unwrap_or(0.0);
    match m {
        1 => {
            set_text(la, &tr("st.fps_src"));
            set_text(lb, &tr("st.fps_dst"));
            set_text(a, "23.976");
            set_text(b, "25");
            unsafe { ShowWindow(ud, SW_HIDE) };
        }
        MODE_AUTO1 => {
            // 只有一部影片：A＝要套用字幕的影片（預設為正在播放的）、B＝前後最多找幾秒
            set_text(la, &tr("st.auto1_media"));
            set_text(lb, &tr("st.auto1_max"));
            set_text(a, &mpv().get_str("path").filter(|p| !p.contains("://")).unwrap_or_default());
            set_text(b, "60");
            set_text(ud, &tr("st.browse"));
            unsafe { ShowWindow(ud, SW_SHOW) };
        }
        MODE_AUTO => {
            // 自動對時：A＝字幕目前對應的影片、B＝要套用的影片（預設為正在播放的）
            set_text(la, &tr("st.auto_src"));
            set_text(lb, &tr("st.auto_dst"));
            set_text(a, "");
            set_text(b, &mpv().get_str("path").filter(|p| !p.contains("://")).unwrap_or_default());
            set_text(ud, &tr("st.browse"));
            unsafe { ShowWindow(ud, SW_SHOW) };
        }
        2 => {
            set_text(la, &tr("st.merge_starts"));
            set_text(lb, &tr("st.merge_out"));
            set_text(a, "0;0:23:42.086");
            set_text(b, "");
            unsafe { ShowWindow(ud, SW_HIDE) };
        }
        _ => {
            set_text(la, &tr("st.shift"));
            set_text(lb, &tr("st.after"));
            set_text(a, &format!("{:+}", (delay * 1000.0).round() as i64));
            set_text(b, "");
            set_text(ud, &trf("st.use_delay", &[&format!("{delay:+.2}")]));
            unsafe { ShowWindow(ud, SW_SHOW) };
        }
    }
    set_text(with(|s| s.status).unwrap_or(null_mut()), &tr(["st.hint_shift", "st.hint_fps", "st.hint_merge", "st.hint_auto", "st.hint_auto1"][m.clamp(0, 4) as usize]));
}

fn status(t: &str) {
    if let Some(h) = with(|s| s.status) {
        set_text(h, t);
    }
}

fn ms_label(ms: i64) -> String {
    if ms % 1000 == 0 {
        format!("{}s", ms / 1000)
    } else {
        format!("{ms}ms")
    }
}

fn go() {
    let Some((files, a, b, load)) = with(|s| (s.files.clone(), get_text(s.a), get_text(s.b), unsafe { SendMessageW(s.load, BM_GETCHECK, 0, 0) } == 1)) else { return };
    if files.is_empty() {
        status(&tr("st.no_files"));
        return;
    }
    if mode() == MODE_AUTO {
        auto_sync(files, a.trim().trim_matches('"').to_string(), b.trim().trim_matches('"').to_string(), load);
        return;
    }
    if mode() == MODE_AUTO1 {
        auto_sync1(files, a.trim().trim_matches('"').to_string(), b.trim(), load);
        return;
    }
    let mut out: Vec<PathBuf> = Vec::new();
    let mut errs: Vec<String> = Vec::new();
    match mode() {
        1 => {
            let (Ok(src), Ok(dst)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>()) else {
                status(&tr("st.bad_value"));
                return;
            };
            if src <= 0.0 || dst <= 0.0 {
                status(&tr("st.bad_value"));
                return;
            }
            let (src, dst) = (asstools::exact_fps(src), asstools::exact_fps(dst));
            let x = Xform { shift: 0, scale: src / dst, after: i64::MIN };
            for f in &files {
                match asstools::adjust_file(f, x, &format!("fps {}-{}", a.trim(), b.trim())) {
                    Ok(p) => out.push(p),
                    Err(e) => errs.push(e),
                }
            }
        }
        2 => {
            if files.len() < 2 {
                status(&tr("st.merge_need2"));
                return;
            }
            // 起始時間：每個檔各一個；只有一個值且不是 0 時＝固定間隔
            let vals: Vec<i64> = a.split([';', ',', ' ']).filter(|x| !x.trim().is_empty()).filter_map(asstools::parse_ms).collect();
            let starts: Vec<i64> = if vals.len() >= files.len() {
                vals
            } else if vals.len() == 2 && vals[0] == 0 {
                (0..files.len() as i64).map(|i| i * vals[1]).collect()
            } else if vals.len() == 1 && vals[0] > 0 {
                (0..files.len() as i64).map(|i| i * vals[0]).collect()
            } else {
                status(&tr("st.bad_value"));
                return;
            };
            let first = &files[0];
            let dst = if b.trim().is_empty() {
                let stem = first.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                let ext = first.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                first.with_file_name(format!("{stem}.merged.{ext}"))
            } else {
                PathBuf::from(b.trim())
            };
            match asstools::merge(&files, &starts, &dst) {
                Ok(_) => out.push(dst),
                Err(e) => errs.push(e),
            }
        }
        _ if a.trim_start().starts_with("alass:") => {
            // alass 紀錄檔：每個區塊各自平移
            let path = a.trim_start().trim_start_matches("alass:").trim();
            let blocks = std::fs::read_to_string(path).map(|t| asstools::alass_blocks(&t)).unwrap_or_default();
            if blocks.is_empty() {
                status(&tr("st.alass_bad"));
                return;
            }
            for f in &files {
                match asstools::adjust_file_blocks(f, &blocks) {
                    Ok(p) => out.push(p),
                    Err(e) => errs.push(e),
                }
            }
        }
        _ => {
            let Some(shift) = asstools::parse_ms(&a) else {
                status(&tr("st.bad_value"));
                return;
            };
            let after = if b.trim().is_empty() { i64::MIN } else { asstools::parse_ms(&b).unwrap_or(i64::MIN) };
            let x = Xform { shift, scale: 1.0, after };
            for f in &files {
                match asstools::adjust_file(f, x, &format!("delay {}", ms_label(shift))) {
                    Ok(p) => out.push(p),
                    Err(e) => errs.push(e),
                }
            }
            // 已經寫進檔案了，播放中的延遲歸零
            if load && shift != 0 {
                let _ = mpv().set_prop("sub-delay", "0");
            }
        }
    }
    if load {
        if let Some(p) = out.first() {
            mpv().cmd(&["sub-add", &p.to_string_lossy(), "select"]);
        }
    }
    let names: Vec<String> = out.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect();
    let mut msg = trf("st.done", &[&out.len().to_string(), &names.join("、")]);
    if !errs.is_empty() {
        msg.push_str(&format!("\n{}", errs.join("\n")));
    }
    status(&msg);
}

const WM_SYNC: u32 = WM_APP + 76;
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

enum SyncMsg {
    Progress(String),
    Done(Result<(Vec<PathBuf>, String), String>, bool),
}

fn post_sync(m: SyncMsg) {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let raw = Box::into_raw(Box::new(m));
    unsafe {
        if PostMessageW(h, WM_SYNC, 0, raw as isize) == 0 {
            drop(Box::from_raw(raw));
        }
    }
}

/// 依音訊自動對時（背景執行）
fn auto_sync(files: Vec<PathBuf>, src: String, dst: String, load: bool) {
    if src.is_empty() || dst.is_empty() || !std::path::Path::new(&src).is_file() || !std::path::Path::new(&dst).is_file() {
        status(&tr("st.auto_need"));
        return;
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    status(&tr("as.start"));
    std::thread::spawn(move || {
        let r = crate::autosync::run(&src, &dst, &files, 10_000, &|t| post_sync(SyncMsg::Progress(t)));
        post_sync(SyncMsg::Done(r, load));
        BUSY.store(false, Ordering::Release);
    });
}

/// 「前後最多找幾秒」那一格的內容 → 毫秒：空白＝60 秒，範圍 5～600 秒；不是數字回傳 None
fn max_offset_ms(text: &str) -> Option<i64> {
    let t = text.trim().trim_end_matches(['s', 'S', '秒']).trim();
    if t.is_empty() {
        return Some(60_000);
    }
    let v: f64 = t.parse().ok()?;
    v.is_finite().then(|| (v.clamp(5.0, 600.0) * 1000.0).round() as i64)
}

/// 只有一部影片的自動對時：字幕對上影片裡的人聲（背景執行；實驗性）
fn auto_sync1(files: Vec<PathBuf>, media: String, max: &str, load: bool) {
    if media.is_empty() || !std::path::Path::new(&media).is_file() {
        status(&tr("st.auto1_need"));
        return;
    }
    let Some(max_ms) = max_offset_ms(max) else {
        status(&tr("st.bad_value"));
        return;
    };
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    status(&tr("as.start"));
    std::thread::spawn(move || {
        let r = crate::speechsync::run(&media, &files, max_ms, &|t| post_sync(SyncMsg::Progress(t)));
        post_sync(SyncMsg::Done(r, load));
        BUSY.store(false, Ordering::Release);
    });
}

fn browse_media(target_b: bool) {
    let v = crate::app::file_dialog(&[&tr("app.filter_media"), &crate::assoc::media_filter(), &tr("app.filter_all"), "*.*"], false);
    if let (Some(p), Some((a, b))) = (v.first(), with(|s| (s.a, s.b))) {
        set_text(if target_b { b } else { a }, p);
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match id {
                IDC_MODE if code == CBN_SELCHANGE => mode_changed(),
                IDC_ADD => {
                    let v = crate::app::file_dialog(&[&tr("st.filter"), "*.ass;*.ssa;*.srt", &tr("app.filter_all"), "*.*"], true);
                    add_files(v.into_iter().map(PathBuf::from).collect());
                }
                IDC_ADD_CUR => add_files(current_subs()),
                IDC_REMOVE | IDC_UP | IDC_DOWN => {
                    let Some(lb) = with(|s| s.files_lb) else { return 0 };
                    let i = SendMessageW(lb, LB_GETCURSEL, 0, 0);
                    if i >= 0 {
                        let i = i as usize;
                        let new = with(|s| {
                            match id {
                                IDC_REMOVE if i < s.files.len() => {
                                    s.files.remove(i);
                                    None
                                }
                                IDC_UP if i > 0 && i < s.files.len() => {
                                    s.files.swap(i, i - 1);
                                    Some(i - 1)
                                }
                                IDC_DOWN if i + 1 < s.files.len() => {
                                    s.files.swap(i, i + 1);
                                    Some(i + 1)
                                }
                                _ => Some(i),
                            }
                        })
                        .flatten();
                        refresh_list();
                        if let Some(n) = new {
                            SendMessageW(lb, LB_SETCURSEL, n, 0);
                        }
                    }
                }
                IDC_USE_DELAY if matches!(mode(), MODE_AUTO | MODE_AUTO1) => browse_media(false),
                IDC_ALASS if mode() == MODE_AUTO => browse_media(true),
                IDC_USE_DELAY => {
                    let d = mpv().get_f64("sub-delay").unwrap_or(0.0);
                    if let Some(a) = with(|s| s.a) {
                        set_text(a, &format!("{:+}", (d * 1000.0).round() as i64));
                    }
                }
                IDC_ALASS => {
                    let v = crate::app::file_dialog(&[&tr("st.alass_filter"), "*.txt;*.log", &tr("app.filter_all"), "*.*"], false);
                    if let (Some(p), Some(a)) = (v.first(), with(|s| s.a)) {
                        set_text(a, &format!("alass:{p}"));
                    }
                }
                IDC_GO => go(),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_SYNC => {
            match *Box::from_raw(lp as *mut SyncMsg) {
                SyncMsg::Progress(t) => status(&t),
                SyncMsg::Done(r, load) => match r {
                    Ok((files, report)) => {
                        if load {
                            if let Some(p) = files.first() {
                                // 目前播放的就是目標影片才載入
                                mpv().cmd(&["sub-add", &p.to_string_lossy(), "select"]);
                            }
                        }
                        status(&format!("{}\n{}", trf("st.done", &[&files.len().to_string(), &files.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect::<Vec<_>>().join("、")]), report));
                    }
                    Err(e) => status(&trf("as.fail", &[&e])),
                },
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_ST.store(0, Ordering::Relaxed);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(s.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::max_offset_ms;

    #[test]
    fn search_range_field() {
        assert_eq!(max_offset_ms(""), Some(60_000));
        assert_eq!(max_offset_ms("  90 "), Some(90_000));
        assert_eq!(max_offset_ms("120s"), Some(120_000));
        assert_eq!(max_offset_ms("45 秒"), Some(45_000));
        assert_eq!(max_offset_ms("12.5"), Some(12_500));
        // 超出範圍的收進 5～600 秒
        assert_eq!(max_offset_ms("1"), Some(5_000));
        assert_eq!(max_offset_ms("-30"), Some(5_000));
        assert_eq!(max_offset_ms("99999"), Some(600_000));
        // 不是數字
        assert_eq!(max_offset_ms("abc"), None);
        assert_eq!(max_offset_ms("nan"), None);
        assert_eq!(max_offset_ms("inf"), None);
    }
}
