//! 工作列整合（ITaskbarList3）：工作列按鈕上的播放進度，以及縮圖預覽下方的「上一個／播放／下一個」按鈕。
//! windows-sys 沒有 COM 介面定義，這裡直接照 vtable 順序呼叫。

use crate::app::hmain;
use crate::lang::tr;
use crate::util::*;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::UI::Shell::{TaskbarList, THUMBBUTTON, THBN_CLICKED};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const IID_ITASKBARLIST3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
// vtable 位置
const V_RELEASE: usize = 2;
const V_HRINIT: usize = 3;
const V_SET_PROGRESS_VALUE: usize = 9;
const V_SET_PROGRESS_STATE: usize = 10;
const V_THUMBBAR_ADD: usize = 15;
const V_THUMBBAR_UPDATE: usize = 16;

const TBPF_NOPROGRESS: i32 = 0;
const TBPF_NORMAL: i32 = 2;
const TBPF_PAUSED: i32 = 8;

pub const ID_PREV: u32 = 9001;
pub const ID_PLAY: u32 = 9002;
pub const ID_NEXT: u32 = 9003;
pub const ID_REW: u32 = 9004;
pub const ID_STOP: u32 = 9005;
pub const ID_FF: u32 = 9006;
pub const ID_FULL: u32 = 9007;

thread_local! {
    static TB: Cell<*mut c_void> = const { Cell::new(null_mut()) };
    static MSG_CREATED: Cell<u32> = const { Cell::new(0) };
    static LAST: Cell<(i32, u64)> = const { Cell::new((-1, u64::MAX)) };
    static ICONS: Cell<[HICON; 8]> = const { Cell::new([null_mut(); 8]) };
    static PAUSED: Cell<Option<bool>> = const { Cell::new(None) };
    /// mpv 的 taskbar-progress 選項
    static SHOW_PROGRESS: Cell<bool> = const { Cell::new(true) };
}

unsafe fn vfn(obj: *mut c_void, i: usize) -> *const c_void {
    let vt = *(obj as *const *const *const c_void);
    *vt.add(i)
}

/// 程式啟動時呼叫（建立主視窗前）
pub fn init() {
    unsafe {
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let id = RegisterWindowMessageW(w("TaskbarButtonCreated").as_ptr());
        MSG_CREATED.with(|m| m.set(id));
    }
}

pub fn created_msg() -> u32 {
    MSG_CREATED.with(|m| m.get())
}

/// 收到 TaskbarButtonCreated（工作列按鈕建立或 Explorer 重新啟動）
pub fn on_button_created() {
    unsafe {
        release();
        let mut p: *mut c_void = null_mut();
        if CoCreateInstance(&TaskbarList, null_mut(), CLSCTX_INPROC_SERVER, &IID_ITASKBARLIST3, &mut p) < 0 || p.is_null() {
            return;
        }
        let hr_init: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(vfn(p, V_HRINIT));
        if hr_init(p) < 0 {
            let rel: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vfn(p, V_RELEASE));
            rel(p);
            return;
        }
        TB.with(|t| t.set(p));
        SHOW_PROGRESS.with(|c| c.set(crate::app::mpv().get_str("options/taskbar-progress").as_deref() != Some("no")));
        LAST.with(|l| l.set((-1, u64::MAX)));
        make_icons();
        let paused = PAUSED.with(|p| p.get()).unwrap_or(true);
        let mut btns = buttons(paused);
        let add: unsafe extern "system" fn(*mut c_void, HWND, u32, *mut THUMBBUTTON) -> i32 = std::mem::transmute(vfn(p, V_THUMBBAR_ADD));
        add(p, hmain(), btns.len() as u32, btns.as_mut_ptr());
    }
}

fn release() {
    let p = TB.with(|t| t.replace(null_mut()));
    if !p.is_null() {
        unsafe {
            let rel: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(vfn(p, V_RELEASE));
            rel(p);
        }
    }
}

/// 縮圖工具列：上一個、倒退、停止、播放／暫停、快轉、下一個、全螢幕（最多 7 個）
fn buttons(paused: bool) -> [THUMBBUTTON; 7] {
    let icons = ICONS.with(|i| i.get());
    let mk = |id: u32, icon: HICON, tip: &str| {
        let mut b: THUMBBUTTON = unsafe { std::mem::zeroed() };
        b.dwMask = 2 | 4 | 8; // THB_ICON | THB_TOOLTIP | THB_FLAGS
        b.iId = id;
        b.hIcon = icon;
        for (i, c) in tip.encode_utf16().take(259).enumerate() {
            b.szTip[i] = c;
        }
        b
    };
    [
        mk(ID_PREV, icons[0], &tr("menu.prev")),
        mk(ID_REW, icons[4], &tr("bar.tip.rew")),
        mk(ID_STOP, icons[5], &tr("menu.stop")),
        mk(ID_PLAY, if paused { icons[1] } else { icons[2] }, &tr("menu.playpause")),
        mk(ID_FF, icons[6], &tr("bar.tip.ff")),
        mk(ID_NEXT, icons[3], &tr("menu.next")),
        mk(ID_FULL, icons[7], &tr("menu.full")),
    ]
}

/// 用圖示字型畫白色符號，轉成帶透明度的圖示
unsafe fn glyph_icon(glyph: &str, size: i32) -> HICON {
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = size;
    bi.bmiHeader.biHeight = -size;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    let mut bits: *mut c_void = null_mut();
    let color = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if color.is_null() || bits.is_null() {
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        return null_mut();
    }
    let old = SelectObject(dc, color as _);
    let r = rect(0, 0, size, size);
    FillRect(dc, &r, GetStockObject(BLACK_BRUSH) as HBRUSH);
    let font = CreateFontW(-(size * 7 / 8), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 4, 0, w(crate::bar::icon_font()).as_ptr());
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, 0xFFFFFF);
    let t: Vec<u16> = glyph.encode_utf16().collect();
    let mut rc = r;
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
    SelectObject(dc, of);
    DeleteObject(font as _);
    GdiFlush();
    // 亮度當透明度，顏色固定白色（預乘）
    let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
    for p in px.iter_mut() {
        let a = ((*p & 0xff) + ((*p >> 8) & 0xff) + ((*p >> 16) & 0xff)) / 3;
        *p = a << 24 | a << 16 | a << 8 | a;
    }
    SelectObject(dc, old);
    let mask = CreateBitmap(size, size, 1, 1, null());
    let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&ii);
    DeleteObject(mask as _);
    DeleteObject(color as _);
    DeleteDC(dc);
    ReleaseDC(null_mut(), screen);
    icon
}

fn make_icons() {
    let size = sc(16, dpi_of(hmain()));
    let old = ICONS.with(|i| i.get());
    unsafe {
        for h in old {
            if !h.is_null() {
                DestroyIcon(h);
            }
        }
        let n = [
            glyph_icon("\u{E892}", size),
            glyph_icon("\u{E768}", size),
            glyph_icon("\u{E769}", size),
            glyph_icon("\u{E893}", size),
            glyph_icon("\u{EB9E}", size),
            glyph_icon("\u{E71A}", size),
            glyph_icon("\u{EB9D}", size),
            glyph_icon("\u{E740}", size),
        ];
        ICONS.with(|i| i.set(n));
    }
}

/// 播放狀態改變時更新播放／暫停按鈕
pub fn set_paused(paused: bool) {
    if PAUSED.with(|p| p.replace(Some(paused))) == Some(paused) {
        return;
    }
    let p = TB.with(|t| t.get());
    if p.is_null() {
        return;
    }
    unsafe {
        let mut btns = buttons(paused);
        let upd: unsafe extern "system" fn(*mut c_void, HWND, u32, *mut THUMBBUTTON) -> i32 = std::mem::transmute(vfn(p, V_THUMBBAR_UPDATE));
        upd(p, hmain(), btns.len() as u32, btns.as_mut_ptr());
    }
    LAST.with(|l| l.set((-1, u64::MAX)));
}

/// 更新工作列進度；idle 或沒有長度時清掉
pub fn set_progress(time: f64, duration: f64, paused: bool, idle: bool) {
    let p = TB.with(|t| t.get());
    if p.is_null() {
        return;
    }
    let (state, val) = if idle || duration <= 0.0 || !SHOW_PROGRESS.with(|c| c.get()) {
        (TBPF_NOPROGRESS, 0u64)
    } else {
        (if paused { TBPF_PAUSED } else { TBPF_NORMAL }, ((time / duration).clamp(0.0, 1.0) * 1000.0) as u64)
    };
    if LAST.with(|l| l.replace((state, val))) == (state, val) {
        return;
    }
    unsafe {
        let set_state: unsafe extern "system" fn(*mut c_void, HWND, i32) -> i32 = std::mem::transmute(vfn(p, V_SET_PROGRESS_STATE));
        set_state(p, hmain(), state);
        if state != TBPF_NOPROGRESS {
            let set_val: unsafe extern "system" fn(*mut c_void, HWND, u64, u64) -> i32 = std::mem::transmute(vfn(p, V_SET_PROGRESS_VALUE));
            set_val(p, hmain(), val, 1000);
        }
    }
}

/// WM_COMMAND：縮圖按鈕被按下回傳 true
pub fn on_command(wp: WPARAM) -> bool {
    if hiword(wp) != THBN_CLICKED {
        return false;
    }
    match loword(wp) {
        ID_PREV => crate::menu::run(crate::menu::ID_PREV),
        ID_PLAY => crate::menu::run(crate::menu::ID_PLAYPAUSE),
        ID_NEXT => crate::menu::run(crate::menu::ID_NEXT),
        ID_REW => crate::app::mpv().cmd_str("osd-msg-bar seek -10"),
        ID_FF => crate::app::mpv().cmd_str("osd-msg-bar seek 10"),
        ID_STOP => crate::menu::run(crate::menu::ID_STOP),
        ID_FULL => crate::menu::run(crate::menu::ID_FULL),
        _ => return false,
    }
    true
}

pub fn shutdown() {
    release();
}
