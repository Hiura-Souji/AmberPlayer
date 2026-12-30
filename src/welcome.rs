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
const IDC_DARK: u32 = 126;
const IDC_LIGHT: u32 = 127;
const IDC_SCENE: u32 = 130;
const IDC_HW: u32 = 131;
const IDC_ASSOC: u32 = 140;
const IDC_START: u32 = 141;

/// 外觀列出全部內建主題系列；深色／淺色另外選（和右鍵選單「外觀」同一套）
const FAMILIES: &[&str] = crate::theme::FAMILIES;
/// 主題系列一列排幾個
const COLS: i32 = 3;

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
        // 看板娘開著（而且圖檔在）時，右邊多一欄放全身立繪
        let girl_w = if crate::mascot::path(crate::mascot::Pose::Full).is_some() { s(232) } else { 0 };
        // 高度跟著主題系列的列數走（五列時是 602）
        let rows = (FAMILIES.len() as i32 + COLS - 1) / COLS;
        let (ww, wh) = (s(640) + girl_w, s(452) + s(30) * rows);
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
        let cw = rc.right - girl_w;
        let pad = s(24);
        if girl_w > 0 {
            crate::mascot::view(win, crate::mascot::Pose::Full, cw - s(6), s(10), girl_w, rc.bottom - s(10));
        }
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
        // 2. 外觀：標題右邊選深色／淺色，下面是全部主題系列
        put(st(&tr("wel.look"), font), pad, y, s(300), s(24));
        let dark_now = crate::theme::cur().dark;
        // BS_AUTORADIOBUTTON；每一組的第一個加 WS_GROUP
        for (i, (id, key)) in [(IDC_DARK, "menu.mode_dark"), (IDC_LIGHT, "menu.mode_light")].iter().enumerate() {
            let style = WS_TABSTOP | 0x0009 | if i == 0 { WS_GROUP } else { 0 };
            let b = create_ctrl(win, "BUTTON", &tr(key), style, 0, *id, font);
            put(b, cw - pad - s(200) + i as i32 * s(100), y - s(1), s(96), s(26));
            SendMessageW(b, BM_SETCHECK, ((i == 0) == dark_now) as usize, 0);
        }
        y += s(30);
        let cur_fam = crate::theme::family_of(&crate::theme::cur_id());
        let colw = (cw - pad * 2 - s(12)) / COLS;
        for (i, fam) in FAMILIES.iter().enumerate() {
            let style = WS_TABSTOP | 0x0009 | if i == 0 { WS_GROUP } else { 0 };
            let b = create_ctrl(win, "BUTTON", &tr(&format!("tf.{fam}")), style, 0, IDC_THEME0 + i as u32, font);
            put(b, pad + s(12) + (i as i32 % COLS) * colw, y + (i as i32 / COLS) * s(30), colw - s(8), s(26));
            if cur_fam == *fam {
                SendMessageW(b, BM_SETCHECK, 1, 0);
            }
        }
        y += s(30) * rows + s(14);
        // 3. 自動調整
        put(st(&tr("wel.auto"), font), pad, y, cw - pad * 2, s(24));
        y += s(28);
        // BS_AUTOCHECKBOX；WS_GROUP：主題系列那一組單選鈕到這裡結束
        let c1 = create_ctrl(win, "BUTTON", &tr("sc.auto"), WS_TABSTOP | WS_GROUP | 0x0003, 0, IDC_SCENE, font);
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

/// 主題換了：這個視窗的配色重套、看板娘換穿搭，單選鈕對齊實際套用的結果
/// （自訂主題沒有另一種明暗時，深色／淺色會維持原樣）
unsafe fn restyle(h: HWND) {
    crate::skin::apply(h);
    crate::mascot::refresh(h);
    let dark = crate::theme::cur().dark;
    windows_sys::Win32::UI::Controls::CheckRadioButton(h, IDC_DARK as i32, IDC_LIGHT as i32, if dark { IDC_DARK } else { IDC_LIGHT } as i32);
    let fam = crate::theme::family_of(&crate::theme::cur_id());
    match FAMILIES.iter().position(|f| *f == fam) {
        Some(i) => {
            windows_sys::Win32::UI::Controls::CheckRadioButton(h, IDC_THEME0 as i32, (IDC_THEME0 + FAMILIES.len() as u32 - 1) as i32, (IDC_THEME0 + i as u32) as i32);
        }
        None => {
            for i in 0..FAMILIES.len() as u32 {
                SendMessageW(GetDlgItem(h, (IDC_THEME0 + i) as i32), BM_SETCHECK, 0, 0);
            }
        }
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
    // 在這個視窗裡換過主題之後，關掉時 Windows 不一定會把主視窗帶回前景（實機上焦點跑到別的程式），自己帶回來
    let m = hmain();
    if !m.is_null() && IsWindowVisible(m) != 0 && IsIconic(m) == 0 {
        SetForegroundWindow(m);
    }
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
                x if (IDC_THEME0..IDC_THEME0 + FAMILIES.len() as u32).contains(&x) && code == 0 => {
                    // 換主題系列：維持目前的深色／淺色
                    let fam = FAMILIES[(x - IDC_THEME0) as usize];
                    let dark = crate::theme::cur().dark;
                    if let Some(id) = crate::theme::variant(fam, dark).or_else(|| crate::theme::variant(fam, !dark)) {
                        crate::app::set_theme(&id);
                    }
                    restyle(h);
                }
                IDC_DARK | IDC_LIGHT if code == 0 => {
                    // 換深色／淺色：維持目前的主題系列
                    let want_dark = id == IDC_DARK;
                    let cur = crate::theme::cur_id();
                    if crate::theme::cur().dark != want_dark {
                        if let Some(t) = crate::theme::variant(&crate::theme::family_of(&cur), want_dark).or_else(|| crate::theme::sibling(&cur)) {
                            crate::app::set_theme(&t);
                        }
                    }
                    restyle(h);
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
