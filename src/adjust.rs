//! 影像／音效調整視窗（PotPlayer 的「影像調整」＋「等化器」）。
//! 影像用 mpv 的 brightness 等屬性；等化器用 lavfi equalizer 串成一個 @rseq 濾鏡。

#![allow(clippy::too_many_arguments)]
use crate::app::{hmain, mpv};
use crate::appcfg;
use crate::lang::tr;
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerAdjust";
const TBM_GETPOS: u32 = WM_USER;
const IDC_VRESET: u32 = 601;
const IDC_ERESET: u32 = 602;
const IDC_PRESET: u32 = 603;
const IDC_EQON: u32 = 604;
const TIMER_EQ: usize = 1;

/// （mpv 屬性, 語言鍵）
const VIDEO: &[(&str, &str)] = &[
    ("brightness", "adj.brightness"),
    ("contrast", "adj.contrast"),
    ("saturation", "adj.saturation"),
    ("gamma", "adj.gamma"),
    ("hue", "adj.hue"),
];
const BANDS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const EQ_RANGE: i32 = 12;
/// （語言鍵, 各頻段增益 dB）
const PRESETS: &[(&str, [i32; 10])] = &[
    ("eq.flat", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
    ("eq.pop", [-1, 1, 3, 4, 3, 0, -1, -1, 1, 2]),
    ("eq.rock", [5, 4, 2, -1, -2, -1, 2, 4, 5, 5]),
    ("eq.classical", [4, 3, 2, 1, -1, -1, 0, 2, 3, 4]),
    ("eq.jazz", [3, 2, 1, 2, -1, -1, 0, 1, 2, 3]),
    ("eq.vocal", [-2, -2, -1, 1, 4, 4, 3, 1, 0, -1]),
    ("eq.bass", [7, 6, 5, 3, 1, 0, 0, 0, 0, 0]),
    ("eq.treble", [0, 0, 0, 0, 0, 1, 3, 5, 6, 7]),
];

static HWND_ADJ: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_ADJ.load(Ordering::Relaxed) as HWND
}

struct A {
    font: HFONT,
    vbars: Vec<HWND>,
    vvals: Vec<HWND>,
    ebars: Vec<HWND>,
    evals: Vec<HWND>,
    eqon: HWND,
    preset: HWND,
}

thread_local! {
    static ST: RefCell<Option<A>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&A) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow().ok().and_then(|g| g.as_ref().map(f)))
}

// ───────────── 等化器設定（存在 AmberPlayer.ini 的 eq=） ─────────────

/// AmberPlayer.ini 的 eq：「on|g1,g2,…」或「off|…」
pub fn saved_eq() -> (bool, [i32; 10]) {
    let s = appcfg::get().eq;
    let (on, gains) = s.split_once('|').unwrap_or(("off", ""));
    let mut g = [0i32; 10];
    for (i, v) in gains.split(',').take(10).enumerate() {
        g[i] = v.trim().parse::<i32>().unwrap_or(0).clamp(-EQ_RANGE, EQ_RANGE);
    }
    (on == "on", g)
}

fn save_eq(on: bool, g: &[i32; 10]) {
    let s = format!("{}|{}", if on { "on" } else { "off" }, g.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","));
    appcfg::update(|c| c.eq = s);
}

/// 套用到 mpv：先移除舊的 @rseq，有開啟且不是全 0 才加回去
pub fn apply_eq(on: bool, g: &[i32; 10]) {
    let m = mpv();
    let _ = m.command(&["af", "remove", "@rseq"]);
    if !on || g.iter().all(|v| *v == 0) {
        return;
    }
    let chain: Vec<String> = BANDS.iter().zip(g.iter()).filter(|(_, v)| **v != 0).map(|(f, v)| format!("equalizer=f={f}:t=o:w=1:g={v}")).collect();
    let filter = format!("@rseq:lavfi=[{}]", chain.join(","));
    let _ = m.command(&["af", "add", &filter]);
}

/// 啟動時呼叫：套用上次存的等化器
pub fn apply_saved() {
    let (on, g) = saved_eq();
    apply_eq(on, &g);
}

// ───────────── 視窗 ─────────────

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

unsafe fn bar(parent: HWND, font: HFONT, vert: bool, min: i32, max: i32, pos: i32, x: i32, y: i32, cx: i32, cy: i32) -> HWND {
    let style = WS_TABSTOP | if vert { TBS_VERT | TBS_BOTH } else { TBS_BOTH } | TBS_AUTOTICKS;
    let h = create_ctrl(parent, "msctls_trackbar32", "", style, 0, 0, font);
    SendMessageW(h, TBM_SETRANGEMIN, 0, min as isize);
    SendMessageW(h, TBM_SETRANGEMAX, 1, max as isize);
    SendMessageW(h, TBM_SETTICFREQ, if vert { 3 } else { 25 }, 0);
    SendMessageW(h, TBM_SETPAGESIZE, 0, if vert { 3 } else { 10 });
    SendMessageW(h, TBM_SETPOS, 1, pos as isize);
    MoveWindow(h, x, y, cx, cy, 0);
    h
}

unsafe fn label(parent: HWND, font: HFONT, text: &str, center: bool, x: i32, y: i32, cx: i32, cy: i32) -> HWND {
    // SS_CENTER=1、SS_RIGHT=2、SS_NOPREFIX=0x80、SS_CENTERIMAGE=0x200
    let h = create_ctrl(parent, "STATIC", text, 0x80 | 0x200 | if center { 1 } else { 0 }, 0, 0, font);
    MoveWindow(h, x, y, cx, cy, 0);
    h
}

unsafe fn button(parent: HWND, font: HFONT, text: &str, id: u32, style: u32, x: i32, y: i32, cx: i32, cy: i32) -> HWND {
    let h = create_ctrl(parent, "BUTTON", text, WS_TABSTOP | style, 0, id, font);
    MoveWindow(h, x, y, cx, cy, 0);
    h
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
        let cls = w(CLASS);
        let title = w(&tr("adj.title"));
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(620), bottom: s(520) };
        AdjustWindowRectExForDpi(&mut rc, style, 0, WS_EX_TOOLWINDOW, d);
        let win = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            cls.as_ptr(),
            title.as_ptr(),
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
        HWND_ADJ.store(win as isize, Ordering::Relaxed);
        let font = make_font(13, d, "Microsoft JhengHei UI");
        let gb = BS_GROUPBOX as u32;

        // 影像
        button(win, font, &tr("adj.video"), 0, gb, s(10), s(6), s(600), s(212));
        let m = mpv();
        let mut vbars = Vec::new();
        let mut vvals = Vec::new();
        for (i, (prop, key)) in VIDEO.iter().enumerate() {
            let y = s(28 + i as i32 * 31);
            let v = m.get_i64(prop).unwrap_or(0) as i32;
            label(win, font, &tr(key), false, s(24), y, s(90), s(28));
            vbars.push(bar(win, font, false, -100, 100, v, s(116), y, s(400), s(30)));
            vvals.push(label(win, font, &v.to_string(), true, s(520), y, s(44), s(28)));
        }
        button(win, font, &tr("adj.reset"), IDC_VRESET, BS_PUSHBUTTON as u32, s(500), s(186), s(96), s(26));

        // 等化器
        let (on, gains) = saved_eq();
        button(win, font, &tr("adj.eq"), 0, gb, s(10), s(226), s(600), s(286));
        let eqon = button(win, font, &tr("adj.eq_on"), IDC_EQON, BS_AUTOCHECKBOX as u32, s(24), s(250), s(160), s(26));
        SendMessageW(eqon, BM_SETCHECK, if on { BST_CHECKED as usize } else { 0 }, 0);
        label(win, font, &tr("adj.preset"), false, s(330), s(250), s(70), s(26));
        let preset = create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 0, IDC_PRESET, font);
        MoveWindow(preset, s(400), s(248), s(196), s(300), 0);
        for (k, _) in PRESETS {
            let t = w(&tr(k));
            SendMessageW(preset, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let cur = PRESETS.iter().position(|(_, g)| *g == gains).map(|i| i as isize).unwrap_or(-1);
        SendMessageW(preset, CB_SETCURSEL, cur as usize, 0);
        let mut ebars = Vec::new();
        let mut evals = Vec::new();
        for (i, f) in BANDS.iter().enumerate() {
            let x = s(28 + i as i32 * 56);
            // 直式滑桿上方是最小值，所以存反向值：上推＝增益變大
            evals.push(label(win, font, &fmt_db(gains[i]), true, x, s(282), s(52), s(22)));
            ebars.push(bar(win, font, true, -EQ_RANGE, EQ_RANGE, -gains[i], x + s(8), s(304), s(36), s(150)));
            let name = if *f >= 1000 { format!("{}k", f / 1000) } else { f.to_string() };
            label(win, font, &name, true, x, s(456), s(52), s(22));
        }
        button(win, font, &tr("adj.reset"), IDC_ERESET, BS_PUSHBUTTON as u32, s(500), s(480), s(96), s(26));

        ST.with(|c| *c.borrow_mut() = Some(A { font, vbars, vvals, ebars, evals, eqon, preset }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn fmt_db(v: i32) -> String {
    if v > 0 {
        format!("+{v}")
    } else {
        v.to_string()
    }
}

fn pos(h: HWND) -> i32 {
    unsafe { SendMessageW(h, TBM_GETPOS, 0, 0) as i32 }
}

fn read_eq() -> Option<(bool, [i32; 10])> {
    with(|a| {
        let on = unsafe { SendMessageW(a.eqon, BM_GETCHECK, 0, 0) } == BST_CHECKED as isize;
        let mut g = [0i32; 10];
        for (i, b) in a.ebars.iter().enumerate() {
            g[i] = -pos(*b);
        }
        (on, g)
    })
}

/// 等化器變動：更新數值顯示，延遲套用（拖曳時不要每一格都重建濾鏡）
fn eq_changed(h: HWND) {
    let Some((_, g)) = read_eq() else { return };
    with(|a| {
        for (i, l) in a.evals.iter().enumerate() {
            set_text(*l, &fmt_db(g[i]));
        }
        let cur = PRESETS.iter().position(|(_, p)| *p == g).map(|i| i as isize).unwrap_or(-1);
        unsafe {
            SendMessageW(a.preset, CB_SETCURSEL, cur as usize, 0);
        }
    });
    unsafe {
        SetTimer(h, TIMER_EQ, 150, None);
    }
}

fn set_eq_bars(g: &[i32; 10], h: HWND) {
    with(|a| {
        for (i, b) in a.ebars.iter().enumerate() {
            unsafe {
                SendMessageW(*b, TBM_SETPOS, 1, -g[i] as isize);
            }
        }
        // 選預設值就順便開啟等化器
        unsafe {
            SendMessageW(a.eqon, BM_SETCHECK, BST_CHECKED as usize, 0);
        }
    });
    eq_changed(h);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_HSCROLL | WM_VSCROLL => {
            let ctl = lp as HWND;
            if let Some(Some(i)) = with(|a| a.vbars.iter().position(|b| *b == ctl)) {
                let v = pos(ctl);
                let _ = mpv().set_prop(VIDEO[i].0, &v.to_string());
                with(|a| set_text(a.vvals[i], &v.to_string()));
            } else if with(|a| a.ebars.contains(&ctl)) == Some(true) {
                eq_changed(h);
            }
            0
        }
        WM_TIMER if wp == TIMER_EQ => {
            KillTimer(h, TIMER_EQ);
            if let Some((on, g)) = read_eq() {
                apply_eq(on, &g);
                save_eq(on, &g);
            }
            0
        }
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match id {
                IDC_VRESET => {
                    with(|a| {
                        for (i, b) in a.vbars.iter().enumerate() {
                            SendMessageW(*b, TBM_SETPOS, 1, 0);
                            set_text(a.vvals[i], "0");
                        }
                    });
                    for (p, _) in VIDEO {
                        let _ = mpv().set_prop(p, "0");
                    }
                }
                IDC_ERESET => set_eq_bars(&[0; 10], h),
                IDC_EQON => eq_changed(h),
                IDC_PRESET if code == CBN_SELCHANGE => {
                    let sel = with(|a| SendMessageW(a.preset, CB_GETCURSEL, 0, 0)).unwrap_or(-1);
                    if let Some((_, g)) = usize::try_from(sel).ok().and_then(|i| PRESETS.get(i)) {
                        set_eq_bars(g, h);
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
            // 關窗前把還沒套用的等化器變更處理掉
            if KillTimer(h, TIMER_EQ) != 0 {
                if let Some((on, g)) = read_eq() {
                    apply_eq(on, &g);
                    save_eq(on, &g);
                }
            }
            HWND_ADJ.store(0, Ordering::Relaxed);
            if let Some(a) = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                DeleteObject(a.font as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
