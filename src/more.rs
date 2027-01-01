//! 更多功能：字幕清單視窗、書籤管理、輸入框、變調、聲道、色彩預設、視窗半透明、
//! 整部轉檔、滑鼠滾輪設定、我的清單。

use crate::app::{hmain, mpv};
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::mpv::{Event, Mpv};
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn osd(s: &str) {
    mpv().cmd(&["show-text", s, "2000"]);
}

fn has_label(prop: &str, label: &str) -> bool {
    mpv().get_node(prop).unwrap_or_default().as_array().iter().any(|f| f.get("label").and_then(|n| n.as_str()) == Some(label))
}

// ───────────── 變調（升降 Key） ─────────────

thread_local! {
    static PITCH: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

pub fn pitch() -> i32 {
    PITCH.with(|c| c.get())
}

/// 半音，速度不變。優先用 rubberband（音質好），沒有就用 asetrate＋atempo
pub fn set_pitch(semi: i32) {
    let semi = semi.clamp(-12, 12);
    let m = mpv();
    if has_label("af", "rspitch") {
        m.cmd(&["af", "remove", "@rspitch"]);
    }
    PITCH.with(|c| c.set(semi));
    if semi == 0 {
        osd(&trf("mo.pitch", &["0"]));
        return;
    }
    let k = 2f64.powf(semi as f64 / 12.0);
    let ok = m.command(&["af", "add", &format!("@rspitch:rubberband=pitch-scale={k:.6}")]).is_ok() && has_label("af", "rspitch");
    if !ok {
        let sr = m.get_i64("audio-params/samplerate").unwrap_or(48000);
        let _ = m.command(&["af", "add", &format!("@rspitch:lavfi=[asetrate={},aresample={sr},atempo={:.6}]", (sr as f64 * k).round() as i64, 1.0 / k)]);
    }
    osd(&trf("mo.pitch", &[&format!("{semi:+}")]));
}

// ───────────── 聲道 ─────────────

pub const CHANNEL_MODES: &[(&str, &str)] = &[
    ("mo.ch_swap", "pan=stereo|c0=c1|c1=c0"),
    ("mo.ch_mono", "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1"),
    ("mo.ch_left", "pan=stereo|c0=c0|c1=c0"),
    ("mo.ch_right", "pan=stereo|c0=c1|c1=c1"),
];

thread_local! {
    static CHMODE: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static COLOR: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub fn channel_mode() -> Option<usize> {
    CHMODE.with(|c| c.get())
}

pub fn set_channel(i: Option<usize>) {
    let m = mpv();
    if has_label("af", "rsch") {
        m.cmd(&["af", "remove", "@rsch"]);
    }
    CHMODE.with(|c| c.set(None));
    let Some(i) = i else {
        osd(&tr("mo.ch_normal"));
        return;
    };
    if m.command(&["af", "add", &format!("@rsch:lavfi=[aformat=channel_layouts=stereo,{}]", CHANNEL_MODES[i].1)]).is_ok() {
        CHMODE.with(|c| c.set(Some(i)));
        osd(&tr(CHANNEL_MODES[i].0));
    }
}

// ───────────── 畫面色彩預設 ─────────────

pub const COLOR_MODES: &[(&str, &str)] = &[
    ("mo.col_warm", "colortemperature=temperature=4800"),
    ("mo.col_cool", "colortemperature=temperature=8500"),
    ("mo.col_night", "colortemperature=temperature=3400,eq=brightness=-0.05:saturation=0.85"),
    ("mo.col_vivid", "eq=saturation=1.3:contrast=1.05"),
    ("mo.col_gray", "hue=s=0"),
    ("mo.col_sepia", "colorchannelmixer=.393:.769:.189:0:.349:.686:.168:0:.272:.534:.131"),
];

pub fn color_mode() -> Option<usize> {
    COLOR.with(|c| c.get())
}

pub fn set_color(i: Option<usize>) {
    let m = mpv();
    if has_label("vf", "rscolor") {
        m.cmd(&["vf", "remove", "@rscolor"]);
    }
    COLOR.with(|c| c.set(None));
    let Some(i) = i else {
        osd(&tr("mo.col_normal"));
        return;
    };
    match m.command(&["vf", "add", &format!("@rscolor:lavfi=[{}]", COLOR_MODES[i].1)]) {
        Ok(_) => {
            COLOR.with(|c| c.set(Some(i)));
            osd(&tr(COLOR_MODES[i].0));
        }
        Err(e) => osd(&format!("{}：{e}", tr(COLOR_MODES[i].0))),
    }
}

// ───────────── 視窗半透明 ─────────────

pub const OPACITY: &[u8] = &[100, 90, 80, 70, 60, 50];

pub fn opacity() -> u8 {
    appcfg::ext("opacity", "100").parse().unwrap_or(100)
}

pub fn apply_opacity() {
    let v = opacity().clamp(20, 100);
    unsafe {
        let h = hmain();
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        if v >= 100 {
            if ex & WS_EX_LAYERED != 0 {
                SetWindowLongW(h, GWL_EXSTYLE, (ex & !WS_EX_LAYERED) as i32);
            }
        } else {
            SetWindowLongW(h, GWL_EXSTYLE, (ex | WS_EX_LAYERED) as i32);
            SetLayeredWindowAttributes(h, 0, (v as u32 * 255 / 100) as u8, LWA_ALPHA);
        }
    }
}

pub fn set_opacity(v: u8) {
    appcfg::set_ext("opacity", &v.to_string());
    apply_opacity();
}

// ───────────── 滑鼠滾輪 ─────────────

pub const WHEEL_MODES: &[&str] = &["volume", "seek", "none"];

pub fn wheel_mode() -> String {
    appcfg::ext("wheel_mode", "volume")
}

/// 回傳 true 表示已處理（不要再送給 mpv）
pub fn on_wheel(steps: i32) -> bool {
    match wheel_mode().as_str() {
        "seek" => {
            let secs = appcfg::ext("wheel_seek", "5");
            let v: f64 = secs.parse().unwrap_or(5.0) * steps as f64;
            mpv().cmd(&["osd-msg-bar", "seek", &format!("{v}")]);
            true
        }
        "none" => true,
        // 音量：自己處理，不讓 mpv 再跳左上角的文字（右上角有音量提示）
        "volume" => {
            mpv().cmd(&["no-osd", "add", "volume", &format!("{}", 5 * steps)]);
            true
        }
        _ => false,
    }
}

// ───────────── 整部轉檔 ─────────────

/// 0＝MP4、2＝MP3（只有聲音）
pub fn convert_whole(kind: u8) {
    let m = mpv();
    let dur = m.get_f64("duration").unwrap_or(0.0);
    if dur <= 0.0 {
        return;
    }
    let _ = m.set_prop("ab-loop-a", "0");
    let _ = m.set_prop("ab-loop-b", &format!("{dur:.3}"));
    crate::media::export_clip(kind);
    let _ = m.set_prop("ab-loop-a", "no");
    let _ = m.set_prop("ab-loop-b", "no");
}

// ───────────── 我的清單（多個播放清單） ─────────────

fn lists_dir() -> std::path::PathBuf {
    config_dir().join("playlists")
}

pub fn saved_lists() -> Vec<(String, std::path::PathBuf)> {
    let mut v: Vec<(String, std::path::PathBuf)> = std::fs::read_dir(lists_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("m3u8") || x.eq_ignore_ascii_case("m3u")))
                .map(|p| (p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), p))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

pub fn save_current_list() {
    input_box(&tr("mo.list_save"), &tr("mo.list_name"), "", |name| {
        let name: String = name.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
        if name.trim().is_empty() {
            return;
        }
        let list = crate::playlist::items();
        let mut s = String::from("#EXTM3U\r\n");
        for (title, p) in &list {
            s.push_str(&format!("#EXTINF:-1,{}\r\n{}\r\n", title.replace(['\r', '\n'], " "), p));
        }
        let _ = std::fs::create_dir_all(lists_dir());
        let path = lists_dir().join(format!("{}.m3u8", name.trim()));
        match std::fs::write(&path, s) {
            Ok(_) => osd(&trf("mo.list_saved", &[name.trim()])),
            Err(e) => osd(&e.to_string()),
        }
    });
}

pub fn open_list(i: usize) {
    if let Some((_, p)) = saved_lists().get(i) {
        mpv().cmd(&["loadlist", &p.to_string_lossy(), "replace"]);
    }
}

pub fn open_lists_dir() {
    let d = lists_dir();
    let _ = std::fs::create_dir_all(&d);
    shell_open(&d.to_string_lossy(), None);
}

// ───────────── 輸入框（非強制回應） ─────────────

const INPUT_CLASS: &str = "AmberPlayerInput";
type InputCb = Box<dyn Fn(String)>;
thread_local! {
    static INPUT: RefCell<Option<(HWND, HFONT, InputCb)>> = const { RefCell::new(None) };
}
static INPUT_WIN: AtomicIsize = AtomicIsize::new(0);

pub fn input_hwnd() -> HWND {
    INPUT_WIN.load(Ordering::Relaxed) as HWND
}

pub fn input_box(title: &str, prompt: &str, default: &str, cb: impl Fn(String) + 'static) {
    unsafe {
        let old = input_hwnd();
        if !old.is_null() {
            DestroyWindow(old);
        }
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU;
        let mut rc = RECT { left: 0, top: 0, right: s(380), bottom: s(128) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let win = CreateWindowExW(0, w(INPUT_CLASS).as_ptr(), w(title).as_ptr(), style, (pr.left + pr.right - ww) / 2, (pr.top + pr.bottom - wh) / 2, ww, wh, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        INPUT_WIN.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        put(create_ctrl(win, "STATIC", prompt, 0, 0, 0, font), 16, 12, 350, 22);
        let edit = put(create_ctrl(win, "EDIT", default, WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, 100, font), 16, 40, 348, 28);
        put(create_ctrl(win, "BUTTON", &tr("mo.ok"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 1, font), 180, 84, 88, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 276, 84, 88, 32);
        INPUT.with(|c| *c.borrow_mut() = Some((edit, font, Box::new(cb))));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(edit);
        SendMessageW(edit, 0x00B1, 0, -1);
    }
}

unsafe extern "system" fn input_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                1 => {
                    let taken = INPUT.with(|c| c.borrow_mut().take());
                    if let Some((edit, font, cb)) = taken {
                        let t = get_text(edit);
                        DestroyWindow(h);
                        DeleteObject(font as _);
                        cb(t);
                    }
                }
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
            INPUT_WIN.store(0, Ordering::Relaxed);
            if let Some((_, f, _)) = INPUT.with(|c| c.borrow_mut().take()) {
                DeleteObject(f as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ───────────── 清單視窗（字幕清單、書籤管理共用） ─────────────

const LIST_CLASS: &str = "AmberPlayerListWin";
const IDC_FIND: u32 = 300;
const IDC_LIST: u32 = 301;
const IDC_B1: u32 = 1;
const IDC_B2: u32 = 2;
const IDC_B3: u32 = 3;
const IDC_CLOSE: u32 = 4;
const WM_SUBS_READY: u32 = WM_APP + 93;
/// 耳機型號清單下載好了
const WM_HP_READY: u32 = WM_APP + 94;
/// 清單一次最多顯示幾列（耳機型號有幾千個，全部塞進去每打一個字都要等）
const LIST_MAX_SHOWN: usize = 400;

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Subs,
    Bookmarks,
    Headphones,
}

struct ListSt {
    mode: Mode,
    find: HWND,
    list: HWND,
    font: HFONT,
    /// （時間, 文字）全部資料
    rows: Vec<(f64, String)>,
    /// 目前顯示的列對應 rows 的索引
    shown: Vec<usize>,
}

thread_local! {
    static LST: RefCell<Option<ListSt>> = const { RefCell::new(None) };
}
static LIST_WIN: AtomicIsize = AtomicIsize::new(0);
static SUB_RESULT: std::sync::Mutex<Option<Vec<(f64, String)>>> = std::sync::Mutex::new(None);
/// 耳機型號清單（下載結果；清單視窗的每一列對應這裡的索引）
static HP_ENTRIES: std::sync::Mutex<Vec<crate::hpeq::Entry>> = std::sync::Mutex::new(Vec::new());
static HP_ERROR: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn list_hwnd() -> HWND {
    LIST_WIN.load(Ordering::Relaxed) as HWND
}

pub fn register(hinst: HINSTANCE) {
    for (cls, proc_) in [(LIST_CLASS, list_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT), (INPUT_CLASS, input_proc)] {
        let c = w(cls);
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
                lpszClassName: c.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);
        }
    }
}

unsafe fn open_list_win(mode: Mode, title: &str, buttons: &[&str]) {
    let old = list_hwnd();
    if !old.is_null() {
        DestroyWindow(old);
    }
    let d = dpi_of(hmain());
    let s = |v: i32| sc(v, d);
    let mut pr: RECT = std::mem::zeroed();
    GetWindowRect(hmain(), &mut pr);
    let (ww, wh) = (s(560), s(560));
    let win = CreateWindowExW(0, w(LIST_CLASS).as_ptr(), w(title).as_ptr(), WS_OVERLAPPEDWINDOW, (pr.left + pr.right - ww) / 2, (pr.top + pr.bottom - wh) / 2, ww, wh, hmain(), null_mut(), GetModuleHandleW(null()), null());
    if win.is_null() {
        return;
    }
    LIST_WIN.store(win as isize, Ordering::Relaxed);
    let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
    let find = create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_FIND, font);
    // 每一列自己畫（skin::own_list）：選取列跟著主題
    let list = create_ctrl(win, "LISTBOX", "", WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | crate::skin::OWN_LIST_STYLE, WS_EX_CLIENTEDGE, IDC_LIST, font);
    crate::skin::own_list(list);
    for (i, b) in buttons.iter().enumerate() {
        create_ctrl(win, "BUTTON", b, WS_TABSTOP | if i == 0 { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON } as u32, 0, IDC_B1 + i as u32, font);
    }
    create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_CLOSE, font);
    LST.with(|c| *c.borrow_mut() = Some(ListSt { mode, find, list, font, rows: Vec::new(), shown: Vec::new() }));
    list_layout(win);
    crate::skin::apply(win);
    crate::skin::show_ready(win);
    windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(find);
}

unsafe fn list_layout(h: HWND) {
    let d = dpi_of(h);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let Some((find, list)) = LST.with(|c| c.borrow().as_ref().map(|l| (l.find, l.list))) else { return };
    MoveWindow(find, s(10), s(10), rc.right - s(20), s(28), 1);
    MoveWindow(list, s(10), s(46), rc.right - s(20), rc.bottom - s(100), 1);
    let mut x = s(10);
    for id in [IDC_B1, IDC_B2, IDC_B3] {
        let b = GetDlgItem(h, id as i32);
        if !b.is_null() {
            MoveWindow(b, x, rc.bottom - s(44), s(110), s(32), 1);
            x += s(118);
        }
    }
    MoveWindow(GetDlgItem(h, IDC_CLOSE as i32), rc.right - s(100), rc.bottom - s(44), s(90), s(32), 1);
}

fn fill_list() {
    LST.with(|c| {
        let mut g = c.borrow_mut();
        let Some(st) = g.as_mut() else { return };
        let q = get_text(st.find).to_lowercase();
        // 可以打好幾個詞（「sony 1000」），每個詞都要出現
        let words: Vec<&str> = q.split_whitespace().collect();
        let plain = st.mode == Mode::Headphones;
        st.shown = st.rows.iter().enumerate().filter(|(_, (_, t))| { let l = t.to_lowercase(); words.iter().all(|w| l.contains(w)) }).map(|(i, _)| i).take(if plain { LIST_MAX_SHOWN } else { usize::MAX }).collect();
        unsafe {
            SendMessageW(st.list, 0x0184, 0, 0); // LB_RESETCONTENT
            SendMessageW(st.list, WM_SETREDRAW, 0, 0);
            for i in &st.shown {
                let (t, text) = &st.rows[*i];
                let line = if plain { text.clone() } else { format!("{}　{}", fmt_time(*t), text.replace(['\r', '\n'], " ")) };
                let wl = w(&line);
                SendMessageW(st.list, 0x0180, 0, wl.as_ptr() as isize); // LB_ADDSTRING
            }
            SendMessageW(st.list, WM_SETREDRAW, 1, 0);
            InvalidateRect(st.list, null(), 1);
        }
    });
}

fn selected() -> Option<(usize, f64)> {
    LST.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let sel = unsafe { SendMessageW(st.list, 0x0188, 0, 0) }; // LB_GETCURSEL
        if sel < 0 {
            return None;
        }
        let i = *st.shown.get(sel as usize)?;
        Some((i, st.rows[i].0))
    })
}

fn list_mode() -> Option<Mode> {
    LST.with(|c| c.borrow().as_ref().map(|s| s.mode))
}

fn set_rows(rows: Vec<(f64, String)>) {
    LST.with(|c| {
        if let Some(st) = c.borrow_mut().as_mut() {
            st.rows = rows;
        }
    });
    fill_list();
}

unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_SIZE => {
            list_layout(h);
            0
        }
        WM_SUBS_READY => {
            let rows = SUB_RESULT.lock().ok().and_then(|mut g| g.take()).unwrap_or_default();
            if rows.is_empty() {
                SetWindowTextW(h, w(&tr("mo.subs_empty")).as_ptr());
            } else {
                SetWindowTextW(h, w(&trf("mo.subs_title_n", &[&rows.len().to_string()])).as_ptr());
            }
            set_rows(rows);
            0
        }
        WM_HP_READY => {
            let n = HP_ENTRIES.lock().map(|g| g.len()).unwrap_or(0);
            if n == 0 {
                let err = HP_ERROR.lock().map(|g| g.clone()).unwrap_or_default();
                SetWindowTextW(h, w(&trf("hp.dl_fail", &[&err])).as_ptr());
            } else {
                SetWindowTextW(h, w(&trf("hp.pick_title_n", &[&n.to_string()])).as_ptr());
            }
            let rows = HP_ENTRIES.lock().map(|g| g.iter().enumerate().map(|(i, e)| (i as f64, if e.source.is_empty() { e.name.clone() } else { format!("{}　—　{}", e.name, e.source) })).collect()).unwrap_or_default();
            set_rows(rows);
            0
        }
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match (id, code) {
                (IDC_FIND, 0x0300) => fill_list(), // EN_CHANGE
                (IDC_LIST, 2) | (IDC_B1, _) if list_mode() == Some(Mode::Headphones) => {
                    // 雙擊或「套用」：下載這個型號的設定檔並啟用
                    if let Some((i, _)) = selected() {
                        let entry = HP_ENTRIES.lock().ok().and_then(|g| g.get(i).cloned());
                        if let Some(e) = entry {
                            crate::hpeq::pick(e);
                            DestroyWindow(h);
                        }
                    }
                }
                (IDC_LIST, 2) | (IDC_B1, _) => {
                    // 雙擊或「跳至」
                    if let Some((_, t)) = selected() {
                        let delay = if list_mode() == Some(Mode::Subs) { mpv().get_f64("sub-delay").unwrap_or(0.0) } else { 0.0 };
                        mpv().cmd(&["seek", &format!("{:.3}", (t + delay).max(0.0)), "absolute+exact"]);
                    }
                }
                (IDC_B2, _) => match list_mode() {
                    Some(Mode::Subs) => {
                        if let Some((i, _)) = selected() {
                            let text = LST.with(|c| c.borrow().as_ref().map(|s| s.rows[i].1.clone())).unwrap_or_default();
                            set_clipboard_text(h, &text);
                        }
                    }
                    Some(Mode::Bookmarks) => {
                        if let Some((i, _)) = selected() {
                            let cur = crate::extras::bookmarks().get(i).map(|b| b.1.clone()).unwrap_or_default();
                            input_box(&tr("mo.bm_rename"), &tr("mo.bm_name"), &cur, move |name| {
                                crate::extras::bookmark_rename(i, &name);
                                refresh_bookmarks();
                            });
                        }
                    }
                    _ => {}
                },
                (IDC_B3, _) if list_mode() == Some(Mode::Bookmarks) => {
                    if let Some((i, _)) = selected() {
                        crate::extras::bookmark_delete(i);
                        refresh_bookmarks();
                    }
                }
                (IDC_CLOSE, _) => {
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
            LIST_WIN.store(0, Ordering::Relaxed);
            if let Some(st) = LST.with(|c| c.borrow_mut().take()) {
                DeleteObject(st.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// 耳機型號

/// 「選擇耳機型號…」：清單在背景下載（有快取就直接用），可以打字搜尋
pub fn open_headphones() {
    unsafe {
        open_list_win(Mode::Headphones, &tr("hp.loading"), &[&tr("hp.apply")]);
    }
    std::thread::spawn(|| {
        let r = crate::hpeq::load_index();
        if let (Ok(mut list), Ok(mut err)) = (HP_ENTRIES.lock(), HP_ERROR.lock()) {
            match r {
                Ok(v) => *list = v,
                Err(e) => {
                    list.clear();
                    *err = e;
                }
            }
        }
        unsafe {
            PostMessageW(list_hwnd(), WM_HP_READY, 0, 0);
        }
    });
}

// 書籤管理

fn refresh_bookmarks() {
    let rows: Vec<(f64, String)> = crate::extras::bookmarks().into_iter().map(|(t, n)| (t, if n.is_empty() { fmt_time(t) } else { n })).collect();
    set_rows(rows);
}

pub fn open_bookmarks() {
    if mpv().get_bool("idle-active") {
        return;
    }
    unsafe {
        open_list_win(Mode::Bookmarks, &tr("mo.bm_title"), &[&tr("mo.go"), &tr("mo.rename"), &tr("mo.delete")]);
    }
    refresh_bookmarks();
}

// 字幕清單

/// 去掉 ASS 的特效標籤
pub fn strip_ass(t: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in t.chars() {
        match c {
            '{' => depth += 1,
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.replace("\\N", " ").replace("\\n", " ").replace("\\h", " ")
}

/// 外掛文字字幕直接解析（.ass／.ssa／.srt／.vtt）
fn parse_text_sub(path: &str) -> Option<Vec<(f64, String)>> {
    let (text, _) = crate::asstools::read(std::path::Path::new(path)).ok()?;
    let lower = path.to_lowercase();
    let mut rows = Vec::new();
    if lower.ends_with(".ass") || lower.ends_with(".ssa") {
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("Dialogue:") else { continue };
            let parts: Vec<&str> = rest.splitn(10, ',').collect();
            if parts.len() < 10 {
                continue;
            }
            let Some(ms) = crate::asstools::parse_ms(parts[1].trim()) else { continue };
            let t = strip_ass(parts[9]).trim().to_string();
            if !t.is_empty() {
                rows.push((ms as f64 / 1000.0, t));
            }
        }
    } else if lower.ends_with(".srt") || lower.ends_with(".vtt") {
        let mut cur: Option<f64> = None;
        let mut buf = String::new();
        for line in text.lines().chain(std::iter::once("")) {
            if let Some((a, _)) = line.split_once("-->") {
                let a = a.trim().replace(',', ".");
                cur = crate::asstools::parse_ms(&a).map(|ms| ms as f64 / 1000.0);
                buf.clear();
            } else if line.trim().is_empty() {
                if let Some(t) = cur.take() {
                    let s = strip_ass(&buf).trim().to_string();
                    if !s.is_empty() {
                        rows.push((t, s));
                    }
                }
                buf.clear();
            } else if cur.is_some() {
                if !buf.is_empty() {
                    buf.push(' ');
                }
                buf.push_str(line.trim());
            }
        }
    } else {
        return None;
    }
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    Some(rows)
}

/// 內嵌字幕：另一個隱藏的 libmpv 逐句跳（sub-seek）讀出所有字幕
fn scan_embedded(path: &str, sid: i64) -> Vec<(f64, String)> {
    let mut rows = Vec::new();
    let Ok(m) = Mpv::load() else { return rows };
    for (k, v) in [
        ("config", "no"),
        ("load-scripts", "no"),
        ("terminal", "no"),
        ("vo", "null"),
        ("audio", "no"),
        ("pause", "yes"),
        ("idle", "yes"),
        ("ytdl", "no"),
        ("osc", "no"),
        ("hwdec", "no"),
        ("sub-auto", "no"),
        ("vd-lavc-skiploopfilter", "all"),
        ("vd-lavc-fast", "yes"),
        ("vf", "scale=64:-2"),
    ] {
        let _ = m.set_option(k, v);
    }
    let _ = m.set_option("sid", &sid.to_string());
    let r1 = m.initialize();
    let r2 = m.command(&["loadfile", path]);
    if r1.is_err() || r2.is_err() {
        return rows;
    }
    let wait = |want: fn(&Event) -> bool, ms: u64| {
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < end {
            let ev = m.wait_event(0.05);
            if want(&ev) {
                return true;
            }
            if matches!(ev, Event::Shutdown | Event::EndFile) {
                return false;
            }
        }
        false
    };
    if !wait(|e| matches!(e, Event::FileLoaded), 15000) {
        return rows;
    }
    wait(|e| matches!(e, Event::PlaybackRestart), 3000);
    let mut last = -1.0f64;
    let mut stuck = 0;
    for _ in 0..20000 {
        let start = m.get_f64("sub-start").unwrap_or(-1.0);
        let text = m.get_str("sub-text").unwrap_or_default();
        if start > last + 0.001 {
            if !text.trim().is_empty() {
                rows.push((start, text.trim().to_string()));
            }
            last = start;
            stuck = 0;
        } else {
            stuck += 1;
            if stuck > 1 {
                break;
            }
        }
        if m.command(&["sub-seek", "1"]).is_err() {
            break;
        }
        wait(|e| matches!(e, Event::PlaybackRestart), 800);
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    rows
}

pub fn open_sub_list() {
    let m = mpv();
    if m.get_bool("idle-active") {
        return;
    }
    let tracks = m.get_node("track-list").unwrap_or_default();
    let cur = tracks.as_array().iter().find(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub") && t.get("selected").and_then(|n| n.as_bool()) == Some(true)).cloned();
    let Some(t) = cur else {
        osd(&tr("mo.subs_none"));
        return;
    };
    unsafe {
        open_list_win(Mode::Subs, &tr("mo.subs_loading"), &[&tr("mo.go"), &tr("ft.copy")]);
    }
    let ext = t.get("external-filename").and_then(|n| n.as_str()).map(|s| s.to_string());
    let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
    let src_id = t.get("src-id").and_then(|n| n.as_i64()).unwrap_or(-1);
    let path = m.get_str("path").unwrap_or_default();
    std::thread::spawn(move || {
        // MKV 內嵌文字字幕直接讀檔（快）；其他格式才用隱藏播放器逐句跳
        let fast = || if src_id >= 0 && !path.contains("://") { crate::mkvsub::read(&path, src_id as u64) } else { None };
        let rows = ext.as_deref().and_then(parse_text_sub).unwrap_or_else(|| if ext.is_some() { Vec::new() } else { fast().unwrap_or_else(|| scan_embedded(&path, id)) });
        if let Ok(mut g) = SUB_RESULT.lock() {
            *g = Some(rows);
        }
        unsafe {
            PostMessageW(list_hwnd(), WM_SUBS_READY, 0, 0);
        }
    });
}
