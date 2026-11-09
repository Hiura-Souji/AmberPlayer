//! 首次歡迎設定：第一次執行（還沒有設定檔）時顯示。語言、外觀、自動調整、檔案關聯，點了立即套用。
//! 之後也可以從右鍵選單「歡迎設定」或 F1 搜尋再開啟。

use crate::app::hmain;
use crate::appcfg;
use crate::lang::tr;
use crate::util::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerWelcome";
static WIN: AtomicIsize = AtomicIsize::new(0);

const IDC_LANG: u32 = 101;
const IDC_THEME0: u32 = 110;
const IDC_SCENE: u32 = 130;
const IDC_HW: u32 = 131;
const IDC_ASSOC: u32 = 140;
const IDC_START: u32 = 141;

/// 可選的外觀（主題代號）
const THEMES: &[&str] = &["amber", "dark", "pot", "modernx", "iina_light", "wmp"];

pub fn hwnd() -> HWND {
    WIN.load(Ordering::Relaxed) as HWND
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
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

/// 啟動時：第一次執行就顯示
pub fn maybe_show() {
    if appcfg::is_first_run() {
        open();
    }
}

pub fn open() {
    unsafe {
        let old = hwnd();
        if !old.is_null() {
            DestroyWindow(old);
        }
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let (ww, wh) = (s(580), s(540));
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let x = (pr.left + pr.right - ww) / 2;
        let y = ((pr.top + pr.bottom - wh) / 2).max(pr.top);
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("wel.title")).as_ptr(), WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, x, y, ww, wh, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        WIN.store(win as isize, Ordering::Relaxed);
        let face = crate::theme::font_face(&crate::theme::cur());
        let big = make_font(24, d, face);
        let font = make_font(15, d, face);
        let small = make_font(13, d, face);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(win, &mut rc);
        let cw = rc.right;
        let pad = s(24);
        let put = |h: HWND, x: i32, y: i32, w_: i32, h_: i32| {
            MoveWindow(h, x, y, w_, h_, 0);
        };
        let st = |text: &str, f: HFONT| create_ctrl(win, "STATIC", text, 0, 0, 0, f);
        // 標題
        let mut y = s(18);
        put(st(&tr("wel.head"), big), pad, y, cw - pad * 2, s(36));
        y += s(38);
        put(st(&tr("wel.sub"), small), pad, y, cw - pad * 2, s(38));
        y += s(46);
        // 1. 語言
        put(st(&tr("wel.lang"), font), pad, y + s(3), s(150), s(24));
        // CBS_DROPDOWNLIST | WS_VSCROLL
        let combo = create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | 0x0003, 0, IDC_LANG, font);
        put(combo, pad + s(160), y, s(220), s(300));
        let cur = crate::lang::code();
        for (i, (code, name)) in crate::lang::available().iter().enumerate() {
            let t = w(name);
            SendMessageW(combo, 0x0143, 0, t.as_ptr() as isize); // CB_ADDSTRING
            if *code == cur {
                SendMessageW(combo, 0x014E, i, 0); // CB_SETCURSEL
            }
        }
        y += s(42);
        // 2. 外觀
        put(st(&tr("wel.look"), font), pad, y, cw - pad * 2, s(24));
        y += s(28);
        let cur_t = crate::theme::cur_id();
        let colw = (cw - pad * 2) / 2;
        for (i, id) in THEMES.iter().enumerate() {
            // BS_AUTORADIOBUTTON；第一個加 WS_GROUP
            let style = WS_TABSTOP | 0x0009 | if i == 0 { WS_GROUP } else { 0 };
            let b = create_ctrl(win, "BUTTON", &tr(&format!("theme.{id}")), style, 0, IDC_THEME0 + i as u32, font);
            put(b, pad + s(12) + (i as i32 % 2) * colw, y + (i as i32 / 2) * s(30), colw - s(16), s(26));
            if cur_t == *id {
                SendMessageW(b, BM_SETCHECK, 1, 0);
            }
        }
        y += s(30) * ((THEMES.len() as i32 + 1) / 2) + s(14);
        // 3. 自動調整
        put(st(&tr("wel.auto"), font), pad, y, cw - pad * 2, s(24));
        y += s(28);
        // BS_AUTOCHECKBOX
        let c1 = create_ctrl(win, "BUTTON", &tr("sc.auto"), WS_TABSTOP | 0x0003, 0, IDC_SCENE, font);
        put(c1, pad + s(12), y, cw - pad * 2 - s(12), s(26));
        SendMessageW(c1, BM_SETCHECK, crate::scene::auto_on() as usize, 0);
        y += s(28);
        let c2 = create_ctrl(win, "BUTTON", &tr("hw.menu_auto"), WS_TABSTOP | 0x0003, 0, IDC_HW, font);
        put(c2, pad + s(12), y, cw - pad * 2 - s(12), s(26));
        SendMessageW(c2, BM_SETCHECK, crate::hw::auto_on() as usize, 0);
        y += s(40);
        // 4. 檔案關聯
        let a = create_ctrl(win, "BUTTON", &tr("wel.assoc"), WS_TABSTOP, 0, IDC_ASSOC, font);
        put(a, pad, y, s(200), s(32));
        put(st(&tr("wel.assoc_d"), small), pad + s(212), y + s(7), cw - pad * 2 - s(212), s(22));
        // 底部
        let by = rc.bottom - s(56);
        put(st(&tr("wel.tip"), small), pad, by, cw - pad * 2 - s(156), s(40));
        let go = create_ctrl(win, "BUTTON", &tr("wel.start"), WS_TABSTOP | 0x0001, 0, IDC_START, font);
        put(go, cw - pad - s(140), by, s(140), s(36));
        // 字型跟著視窗一起釋放
        SetPropW(win, w("f1").as_ptr(), big as _);
        SetPropW(win, w("f2").as_ptr(), font as _);
        SetPropW(win, w("f3").as_ptr(), small as _);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(go);
    }
}

unsafe fn close(h: HWND) {
    for k in ["f1", "f2", "f3"] {
        let f = RemovePropW(h, w(k).as_ptr());
        if !f.is_null() {
            DeleteObject(f as _);
        }
    }
    DestroyWindow(h);
    WIN.store(0, Ordering::Relaxed);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            let id = (wp & 0xffff) as u32;
            let code = ((wp >> 16) & 0xffff) as u32;
            match id {
                IDC_LANG if code == 1 => {
                    // CBN_SELCHANGE：換語言後整個視窗用新語言重開
                    let i = SendMessageW(lp as HWND, 0x0147, 0, 0); // CB_GETCURSEL
                    if let Some((code, _)) = crate::lang::available().get(i.max(0) as usize) {
                        let code = code.clone();
                        close(h);
                        crate::app::set_language(&code);
                        open();
                    }
                }
                x if (IDC_THEME0..IDC_THEME0 + THEMES.len() as u32).contains(&x) && code == 0 => {
                    crate::app::set_theme(THEMES[(x - IDC_THEME0) as usize]);
                    // 主題換了，這個視窗的配色也重套
                    crate::skin::apply(h);
                }
                IDC_SCENE => {
                    let on = SendMessageW(lp as HWND, BM_GETCHECK, 0, 0) == 1;
                    if on != crate::scene::auto_on() {
                        crate::scene::toggle_auto();
                    }
                }
                IDC_HW => {
                    let on = SendMessageW(lp as HWND, BM_GETCHECK, 0, 0) == 1;
                    if on != crate::hw::auto_on() {
                        crate::hw::toggle_auto();
                    }
                }
                IDC_ASSOC => crate::assoc::open_dialog(),
                IDC_START | 2 => close(h),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            close(h);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
