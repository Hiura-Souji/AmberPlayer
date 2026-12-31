//! Apple／IINA 主題的 macOS 風格視窗外框：自己畫標題列（左上角紅黃綠三顆圓鈕、置中標題）、圓角。
//! 做法：關閉 DWM 的非工作區繪製（DWMNCRP_DISABLED），用 WM_NCCALCSIZE 只留上方一條標題列，
//! 在 WM_NCPAINT 自己畫；按鈕用 HTCLOSE／HTMINBUTTON／HTMAXBUTTON 回報，按下放開時自己處理。
//! 主視窗和所有對話框共用（對話框在 skin::apply 時套用）。

use crate::app;
use crate::gfx::{argb, mix, G};
use crate::theme;
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SUB_ID: usize = 0x4D4143;
const WM_NCUAHDRAWCAPTION: u32 = 0x00AE;
const WM_NCUAHDRAWFRAME: u32 = 0x00AF;
const WM_NCMOUSELEAVE: u32 = 0x02A2;

#[derive(Default, Clone, Copy)]
struct St {
    main: bool,
    /// 滑鼠所在（HTCLOSE／HTMINBUTTON／HTMAXBUTTON，或 0）
    hover: u32,
    pressed: u32,
    inactive: bool,
    tracking: bool,
    /// 目前是否關掉了 DWM 外框（自己畫標題列時才關）
    nc_off: bool,
}

thread_local! {
    static WINS: RefCell<HashMap<isize, St>> = RefCell::new(HashMap::new());
}

fn st(h: HWND) -> Option<St> {
    WINS.with(|m| m.borrow().get(&(h as isize)).copied())
}

fn set_st(h: HWND, f: impl FnOnce(&mut St)) {
    WINS.with(|m| {
        if let Some(s) = m.borrow_mut().get_mut(&(h as isize)) {
            f(s);
        }
    });
}

/// 目前主題要不要用 macOS 外框
pub fn active() -> bool {
    let id = theme::cur_id();
    id.starts_with("apple") || id.starts_with("iina")
}

fn applies(h: HWND, s: &St) -> bool {
    if !active() {
        return false;
    }
    if s.main {
        !app::is_fullscreen() && !app::is_borderless() && !app::is_mini()
    } else {
        let _ = h;
        true
    }
}

/// 主視窗目前是否使用 macOS 外框（縮放邊緣判斷用）
pub fn main_applies() -> bool {
    st(app::hmain()).is_some_and(|s| applies(app::hmain(), &s))
}

fn cap_h(h: HWND) -> i32 {
    sc(30, dpi_of(h))
}

unsafe fn zoom_inset(h: HWND) -> (i32, i32) {
    if IsZoomed(h) == 0 {
        return (0, 0);
    }
    let d = dpi_of(h);
    let fx = windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXSIZEFRAME, d) + windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
    let fy = windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
    (fx, fy)
}

unsafe fn set_nc_policy(h: HWND, disabled: bool) {
    // DWMWA_NCRENDERING_POLICY：0＝依樣式、1＝停用
    let v: i32 = disabled as i32;
    DwmSetWindowAttribute(h, 2, &v as *const _ as *const _, 4);
}

/// 是不是獨立的視窗（主視窗或對話框）。視窗裡的子視窗（例如偏好設定右邊放設定項目的那一塊）不是
unsafe fn top_level(h: HWND) -> bool {
    GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_CHILD == 0
}

/// 套用到視窗（主題不是 Apple／IINA 時會自動移除）
/// 只有獨立的視窗才加標題列：子視窗加了會多出一排紅黃綠圓鈕，位置也會被當成螢幕座標搬走
pub fn attach(h: HWND, main: bool) {
    if h.is_null() || !unsafe { top_level(h) } {
        return;
    }
    if !active() {
        detach(h);
        return;
    }
    unsafe {
        let had = st(h).is_some();
        if !had {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            WINS.with(|m| m.borrow_mut().insert(h as isize, St { main, ..Default::default() }));
            SetWindowSubclass(h, Some(sub_proc), SUB_ID, 0);
            let cs = GetClassLongPtrW(h, GCL_STYLE);
            SetClassLongPtrW(h, GCL_STYLE, (cs | CS_DROPSHADOW as usize) as isize);
            SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            // 對話框：保持原本的工作區大小（內容位置是固定的）
            if !main && IsZoomed(h) == 0 {
                let mut wr: RECT = std::mem::zeroed();
                GetWindowRect(h, &mut wr);
                let (nw, nh) = (rc.right, rc.bottom + cap_h(h));
                let (cx, cy) = ((wr.left + wr.right) / 2, (wr.top + wr.bottom) / 2);
                SetWindowPos(h, null_mut(), cx - nw / 2, cy - nh / 2, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE);
            }
        } else {
            SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
        update_region(h);
        RedrawWindow(h, std::ptr::null(), null_mut(), RDW_FRAME | RDW_INVALIDATE);
    }
}

pub fn attached(h: HWND) -> bool {
    st(h).is_some()
}

pub fn detach(h: HWND) {
    if st(h).is_none() {
        return;
    }
    WINS.with(|m| m.borrow_mut().remove(&(h as isize)));
    if LAST_RGN.with(|c| c.get()).0 == h as isize {
        LAST_RGN.with(|c| c.set((0, 0, 0)));
    }
    unsafe {
        RemoveWindowSubclass(h, Some(sub_proc), SUB_ID);
        // 先拿掉圓角區域（有視窗區域時 Windows 會改畫舊式外框），再讓 DWM 接手畫外框
        SetWindowRgn(h, null_mut(), 1);
        // 2＝DWMNCRP_ENABLED：明確開啟 DWM 外框（只設回「依樣式」有時會留在舊式外框）
        let v: i32 = 2;
        DwmSetWindowAttribute(h, 2, &v as *const _ as *const _, 4);
        let cs = GetClassLongPtrW(h, GCL_STYLE);
        SetClassLongPtrW(h, GCL_STYLE, (cs & !(CS_DROPSHADOW as usize)) as isize);
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // 讓標題列用新的外框重畫（作用中／非作用中各送一次）
        let active = GetForegroundWindow() == h;
        SendMessageW(h, WM_NCACTIVATE, (!active) as usize, 0);
        SendMessageW(h, WM_NCACTIVATE, active as usize, 0);
        RedrawWindow(h, std::ptr::null(), null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN);
    }
}

/// 保險：主視窗不該自己畫外框時，確認 DWM 外框是開著的、沒有殘留的圓角區域。
/// 有修正就記在 diag.log，方便追查是哪個狀態造成的
pub fn ensure_native(h: HWND) {
    if h.is_null() {
        return;
    }
    if st(h).is_some_and(|s| applies(h, &s)) {
        return;
    }
    unsafe {
        let mut enabled: i32 = 1;
        // 1＝DWMWA_NCRENDERING_ENABLED
        windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, 1, &mut enabled as *mut _ as *mut _, 4);
        let mut rb: RECT = std::mem::zeroed();
        // GetWindowRgnBox：沒有區域時回傳 0（ERROR）
        let has_rgn = windows_sys::Win32::Graphics::Gdi::GetWindowRgnBox(h, &mut rb) != 0;
        let style = GetWindowLongW(h, GWL_STYLE) as u32;
        let framed = style & WS_CAPTION == WS_CAPTION;
        if !framed || (enabled != 0 && !has_rgn) {
            return;
        }
        let note = format!(
            "外框修正：theme={} attached={} ncrendering={} region={} borderless={} fullscreen={} mini={}\r\n",
            theme::cur_id(),
            st(h).is_some(),
            enabled,
            has_rgn,
            app::is_borderless(),
            app::is_fullscreen(),
            app::is_mini()
        );
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::util::exe_dir().join("diag.log")) {
            use std::io::Write;
            let _ = f.write_all(note.as_bytes());
        }
        SetWindowRgn(h, null_mut(), 1);
        let v: i32 = 2;
        DwmSetWindowAttribute(h, 2, &v as *const _ as *const _, 4);
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        RedrawWindow(h, std::ptr::null(), null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

unsafe extern "system" fn enum_win(h: HWND, _: LPARAM) -> windows_sys::core::BOOL {
    let mut buf = [0u16; 64];
    let n = GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32);
    let cls = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
    if cls.starts_with("AmberPlayer") && IsWindowVisible(h) != 0 && GetParent(h).is_null() {
        let main = h == app::hmain();
        if main || GetWindow(h, GW_OWNER) == app::hmain() {
            attach(h, main);
        }
    }
    1
}

/// 切換主題後：主視窗和開著的對話框一起更新
pub fn refresh_all() {
    unsafe {
        EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(), Some(enum_win), 0);
    }
}

thread_local! {
    static IN_RGN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LAST_RGN: std::cell::Cell<(isize, i32, i32)> = const { std::cell::Cell::new((0, 0, 0)) };
}

/// 圓角（最大化、全螢幕時取消）。SetWindowRgn 會再送 WM_SIZE 等訊息，要防止遞迴
unsafe fn update_region(h: HWND) {
    if IN_RGN.with(|c| c.replace(true)) {
        return;
    }
    update_region_inner(h);
    IN_RGN.with(|c| c.set(false));
}

unsafe fn update_region_inner(h: HWND) {
    let Some(s) = st(h) else { return };
    // 自己畫外框時才關掉 DWM 外框；全螢幕、無邊框、迷你模式時交還給 Windows，
    // 否則 Windows 會改畫舊式（Windows 7 經典）標題列
    let want_off = applies(h, &s);
    if want_off != s.nc_off {
        set_st(h, |x| x.nc_off = want_off);
        if want_off {
            set_nc_policy(h, true);
        } else {
            let v: i32 = 2;
            DwmSetWindowAttribute(h, 2, &v as *const _ as *const _, 4);
        }
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    if !applies(h, &s) || IsZoomed(h) != 0 {
        if LAST_RGN.with(|c| c.get()).0 == h as isize {
            LAST_RGN.with(|c| c.set((0, 0, 0)));
            SetWindowRgn(h, null_mut(), 1);
        }
        return;
    }
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let key = (h as isize, wr.right - wr.left, wr.bottom - wr.top);
    if LAST_RGN.with(|c| c.get()) == key {
        return;
    }
    LAST_RGN.with(|c| c.set(key));
    let r = sc(10, dpi_of(h));
    let rgn = CreateRoundRectRgn(0, 0, wr.right - wr.left + 1, wr.bottom - wr.top + 1, r * 2, r * 2);
    SetWindowRgn(h, rgn, 1);
}

/// 三顆按鈕的圓心（視窗座標）
fn lights(h: HWND, top: i32) -> [(u32, i32, i32); 3] {
    let d = dpi_of(h);
    let cy = top + cap_h(h) / 2;
    let x0 = sc(20, d);
    let gap = sc(20, d);
    [(HTCLOSE, x0, cy), (HTMINBUTTON, x0 + gap, cy), (HTMAXBUTTON, x0 + gap * 2, cy)]
}

unsafe fn has(h: HWND, ht: u32) -> bool {
    let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
    match ht {
        HTMINBUTTON => style & WS_MINIMIZEBOX != 0,
        HTMAXBUTTON => style & WS_MAXIMIZEBOX != 0 && style & WS_THICKFRAME != 0,
        _ => true,
    }
}

unsafe fn hit(h: HWND, sx: i32, sy: i32) -> u32 {
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let (x, y) = (sx - wr.left, sy - wr.top);
    let (w, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let (_, oy) = zoom_inset(h);
    let d = dpi_of(h);
    let resizable = GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_THICKFRAME != 0 && IsZoomed(h) == 0;
    if resizable {
        let b = sc(5, d);
        let (l, r, t, bt) = (x < b, x >= w - b, y < b, y >= ht - b);
        match (l, r, t, bt) {
            (true, _, true, _) => return HTTOPLEFT,
            (_, true, true, _) => return HTTOPRIGHT,
            (true, _, _, true) => return HTBOTTOMLEFT,
            (_, true, _, true) => return HTBOTTOMRIGHT,
            (true, ..) => return HTLEFT,
            (_, true, ..) => return HTRIGHT,
            (_, _, true, _) => return HTTOP,
            (.., true) => return HTBOTTOM,
            _ => {}
        }
    }
    if y < oy + cap_h(h) {
        let rr = sc(9, d);
        for (code, cx, cy) in lights(h, oy) {
            if (x - cx).pow(2) + (y - cy).pow(2) <= rr * rr && has(h, code) {
                return code;
            }
        }
        return HTCAPTION;
    }
    HTCLIENT
}

unsafe fn paint(h: HWND) {
    let Some(s) = st(h) else { return };
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let w = wr.right - wr.left;
    let (_, oy) = zoom_inset(h);
    let ch = cap_h(h);
    let total = oy + ch;
    let wdc = GetWindowDC(h);
    if wdc.is_null() {
        return;
    }
    let dc = CreateCompatibleDC(wdc);
    let bmp = CreateCompatibleBitmap(wdc, w.max(1), total.max(1));
    let old = SelectObject(dc, bmp as _);
    let th = theme::cur();
    let (bg, fg) = if s.main { (th.bar_bg, th.bar_text) } else { (th.panel_bg, th.panel_text) };
    // 標題列比內容略深／略亮，像 macOS 的工具列
    let cap_bg = mix(bg, if th.dark { 0x000000 } else { 0xFFFFFF }, if th.dark { 0.12 } else { 0.35 });
    let br = CreateSolidBrush(cap_bg);
    let all = rect(0, 0, w, total);
    FillRect(dc, &all, br);
    DeleteObject(br as _);
    let line = CreateSolidBrush(mix(cap_bg, fg, if th.dark { 0.18 } else { 0.12 }));
    FillRect(dc, &rect(0, total - 1, w, total), line);
    DeleteObject(line as _);
    let d = dpi_of(h);
    let group_hover = s.hover != 0;
    if let Some(g) = G::new(dc) {
        for (code, cx, cy) in lights(h, oy) {
            let enabled = has(h, code);
            let base = match code {
                HTCLOSE => 0x575FFF,
                HTMINBUTTON => 0x2EBCFE,
                _ => 0x40C828,
            };
            let c = if s.inactive && !group_hover || !enabled {
                if th.dark {
                    0x5A5A5A
                } else {
                    0xD0D0D0
                }
            } else if s.pressed == code {
                mix(base, 0x000000, 0.25)
            } else {
                base
            };
            let r = sc(6, d);
            g.circle(cx, cy, r, argb(c, 255));
            g.round_outline(&rect(cx - r, cy - r, cx + r, cy + r), r, argb(mix(c, 0x000000, 0.18), 120), 0.8);
            if group_hover && enabled {
                let gc = argb(mix(base, 0x000000, 0.62), 230);
                let k = sc(3, d);
                let wd = (d as f32 / 96.0) * 1.3;
                match code {
                    HTCLOSE => {
                        g.line(cx - k, cy - k, cx + k, cy + k, gc, wd);
                        g.line(cx - k, cy + k, cx + k, cy - k, gc, wd);
                    }
                    HTMINBUTTON => g.line(cx - k - 1, cy, cx + k + 1, cy, gc, wd),
                    _ => {
                        // 全螢幕／縮放：兩個對角三角形
                        g.polygon(&[(cx - k, cy - k), (cx + k - 1, cy - k), (cx - k, cy + k - 1)], gc);
                        g.polygon(&[(cx + k, cy + k), (cx - k + 1, cy + k), (cx + k, cy - k + 1)], gc);
                    }
                }
            }
        }
    }
    // 標題（置中）
    let mut buf = [0u16; 512];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    let title: Vec<u16> = buf[..n.max(0) as usize].to_vec();
    let font = make_font(13, d, crate::theme::font_face(&th));
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, if s.inactive { mix(fg, cap_bg, 0.45) } else { mix(fg, cap_bg, 0.08) });
    let side = sc(80, d);
    let mut tr_ = rect(side, oy, w - side, total);
    if !title.is_empty() {
        DrawTextW(dc, title.as_ptr(), title.len() as i32, &mut tr_, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX);
    }
    SelectObject(dc, of);
    DeleteObject(font as _);
    BitBlt(wdc, 0, 0, w, total, dc, 0, 0, SRCCOPY);
    SelectObject(dc, old);
    DeleteObject(bmp as _);
    DeleteDC(dc);
    ReleaseDC(h, wdc);
}

unsafe fn redraw(h: HWND) {
    paint(h);
}

unsafe extern "system" fn sub_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let Some(s) = st(h) else { return DefSubclassProc(h, msg, wp, lp) };
    if msg == WM_NCDESTROY {
        WINS.with(|m| m.borrow_mut().remove(&(h as isize)));
        RemoveWindowSubclass(h, Some(sub_proc), SUB_ID);
        return DefSubclassProc(h, msg, wp, lp);
    }
    if !applies(h, &s) {
        if msg == WM_SIZE || msg == WM_STYLECHANGED {
            update_region(h);
        }
        return DefSubclassProc(h, msg, wp, lp);
    }
    match msg {
        WM_NCCALCSIZE if wp != 0 => {
            let p = &mut *(lp as *mut NCCALCSIZE_PARAMS);
            let (fx, fy) = zoom_inset(h);
            let r = &mut p.rgrc[0];
            r.left += fx;
            r.right -= fx;
            r.bottom -= fy;
            r.top += fy + cap_h(h);
            0
        }
        WM_NCPAINT => {
            redraw(h);
            0
        }
        WM_NCACTIVATE => {
            set_st(h, |s| s.inactive = wp == 0);
            redraw(h);
            1
        }
        WM_NCUAHDRAWCAPTION | WM_NCUAHDRAWFRAME => 0,
        WM_SETTEXT => {
            let r = DefSubclassProc(h, msg, wp, lp);
            redraw(h);
            r
        }
        WM_NCHITTEST => hit(h, x_lparam(lp), y_lparam(lp)) as LRESULT,
        WM_NCMOUSEMOVE => {
            let hv = match wp as u32 {
                HTCLOSE | HTMINBUTTON | HTMAXBUTTON => wp as u32,
                _ => 0,
            };
            if !s.tracking {
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut tme);
                set_st(h, |s| s.tracking = true);
            }
            if hv != s.hover {
                set_st(h, |s| s.hover = hv);
                redraw(h);
            }
            if hv != 0 {
                0
            } else {
                DefSubclassProc(h, msg, wp, lp)
            }
        }
        WM_NCMOUSELEAVE => {
            set_st(h, |s| {
                s.hover = 0;
                s.pressed = 0;
                s.tracking = false;
            });
            redraw(h);
            0
        }
        WM_NCLBUTTONDOWN if matches!(wp as u32, HTCLOSE | HTMINBUTTON | HTMAXBUTTON) => {
            set_st(h, |s| s.pressed = wp as u32);
            redraw(h);
            0
        }
        WM_NCLBUTTONUP if matches!(wp as u32, HTCLOSE | HTMINBUTTON | HTMAXBUTTON) => {
            let was = s.pressed;
            set_st(h, |s| s.pressed = 0);
            redraw(h);
            if was == wp as u32 {
                let cmd = match wp as u32 {
                    HTCLOSE => SC_CLOSE,
                    HTMINBUTTON => SC_MINIMIZE,
                    _ => {
                        if IsZoomed(h) != 0 {
                            SC_RESTORE
                        } else {
                            SC_MAXIMIZE
                        }
                    }
                };
                PostMessageW(h, WM_SYSCOMMAND, cmd as usize, 0);
            }
            0
        }
        // 標題列按右鍵：系統選單；DefWindowProc 會畫舊式按鈕，這幾個訊息只交給原本的處理
        WM_NCLBUTTONDBLCLK if matches!(wp as u32, HTCLOSE | HTMINBUTTON | HTMAXBUTTON) => 0,
        WM_SIZE | WM_STYLECHANGED => {
            let r = DefSubclassProc(h, msg, wp, lp);
            update_region(h);
            RedrawWindow(h, std::ptr::null(), null_mut(), RDW_FRAME | RDW_INVALIDATE);
            r
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 偏好設定的設定頁是對話框裡的子視窗，skin::apply 也會經過它；它不能被當成獨立的視窗加上標題列
    #[test]
    fn only_top_level_windows_get_the_frame() {
        unsafe {
            let cls = w("STATIC");
            let parent = CreateWindowExW(0, cls.as_ptr(), cls.as_ptr(), WS_POPUP, 300, 200, 400, 300, null_mut(), null_mut(), null_mut(), std::ptr::null());
            assert!(!parent.is_null());
            let child = CreateWindowExW(0, cls.as_ptr(), cls.as_ptr(), WS_CHILD | WS_VISIBLE, 170, 100, 200, 150, parent, null_mut(), null_mut(), std::ptr::null());
            assert!(!child.is_null());
            assert!(top_level(parent));
            assert!(!top_level(child));
            // 不管現在是哪個主題，子視窗都不會被登記，位置也不會動
            attach(child, false);
            assert!(!attached(child));
            let mut rc: RECT = std::mem::zeroed();
            GetWindowRect(child, &mut rc);
            let mut pt = POINT { x: rc.left, y: rc.top };
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(parent, &mut pt);
            assert_eq!((pt.x, pt.y), (170, 100));
            DestroyWindow(parent);
        }
    }
}
