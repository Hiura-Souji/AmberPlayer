//! 「自訂控制列按鈕」視窗：勾選控制列要顯示哪些按鈕，勾了立刻生效。
//! 以前是右鍵選單 «外觀 › 控制列樣式 › 顯示的按鈕» 裡的 24 個項目，選單每勾一次就關掉，要調好幾顆很麻煩。

use crate::app::hmain;
use crate::bar::{self, Btn};
use crate::lang::tr;
use crate::util::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::BST_CHECKED;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerBarButtons";
/// 勾選框的控制項代號：BTN_BASE + 在 ALL_BTNS 裡的位置
const BTN_BASE: u32 = 1000;
const IDC_DEFAULT: u32 = 100;
const IDC_ALL: u32 = 101;
/// 每一欄幾顆
const ROWS: usize = 13;

static HWND_BB: AtomicIsize = AtomicIsize::new(0);
static FONT: AtomicIsize = AtomicIsize::new(0);

fn hwnd() -> HWND {
    HWND_BB.load(Ordering::Relaxed) as HWND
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

/// 關閉視窗（切換語言時使用）
pub fn close() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            DestroyWindow(h);
        }
    }
}

/// 勾選框旁的文字：按鈕提示裡分號後面是滑鼠右鍵、中鍵的說明，這裡只要前半段的名稱
fn short_label(b: Btn) -> String {
    let full = bar::btn_label(b);
    let cut = full.find(['；', ';']).unwrap_or(full.len());
    full[..cut].trim().replace('&', "&&")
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
        let cols = bar::ALL_BTNS.len().div_ceil(ROWS) as i32;
        let (col_w, row_h) = (330, 28);
        let (cw, ch) = (16 + cols * col_w + 16, 16 + 24 + 12 + ROWS as i32 * row_h + 16 + 32 + 16);
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(cw), bottom: s(ch) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("bb.title")).as_ptr(),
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
        HWND_BB.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        FONT.store(font as isize, Ordering::Relaxed);
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        put(create_ctrl(win, "STATIC", &tr("bb.hint"), 0x80, 0, 0, font), 16, 16, cw - 32, 24);
        for (i, b) in bar::ALL_BTNS.iter().enumerate() {
            let (col, row) = ((i / ROWS) as i32, (i % ROWS) as i32);
            let c = create_ctrl(win, "BUTTON", &short_label(*b), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, BTN_BASE + i as u32, font);
            put(c, 16 + col * col_w, 52 + row * row_h, col_w - 12, row_h - 2);
            // 播放／暫停一定要有
            if *b == Btn::Play {
                EnableWindow(c, 0);
            }
        }
        let by = ch - 16 - 32;
        put(create_ctrl(win, "BUTTON", &tr("bb.default"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_DEFAULT, font), 16, by, 150, 32);
        put(create_ctrl(win, "BUTTON", &tr("bb.all"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_ALL, font), 174, by, 150, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 2, font), cw - 16 - 110, by, 110, 32);
        refresh(win);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

/// 把勾選狀態更新成目前的設定
unsafe fn refresh(win: HWND) {
    for (i, b) in bar::ALL_BTNS.iter().enumerate() {
        let c = GetDlgItem(win, (BTN_BASE + i as u32) as i32);
        if !c.is_null() {
            SendMessageW(c, BM_SETCHECK, if bar::btn_hidden(*b) { 0 } else { BST_CHECKED as usize }, 0);
        }
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            let id = loword(wp);
            match id {
                IDC_DEFAULT => {
                    bar::set_hidden(bar::DEFAULT_HIDE);
                    refresh(h);
                }
                IDC_ALL => {
                    bar::set_hidden("");
                    refresh(h);
                }
                2 => {
                    DestroyWindow(h);
                }
                x if x >= BTN_BASE && ((x - BTN_BASE) as usize) < bar::ALL_BTNS.len() => {
                    let b = bar::ALL_BTNS[(x - BTN_BASE) as usize];
                    let want_shown = SendMessageW(lp as HWND, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
                    if b != Btn::Play && want_shown == bar::btn_hidden(b) {
                        bar::toggle_btn(b);
                    }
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
            HWND_BB.store(0, Ordering::Relaxed);
            let f = FONT.swap(0, Ordering::Relaxed);
            if f != 0 {
                DeleteObject(f as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
