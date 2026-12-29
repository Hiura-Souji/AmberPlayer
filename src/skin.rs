//! 讓所有對話框（偏好設定、進階設定、檔案關聯、開啟網址、DLNA、影像調整）和右鍵選單跟著佈景主題配色。
//! 深色主題：啟用 Windows 的深色模式（標題列、選單、捲軸、按鈕、下拉選單），背景與文字顏色用主題的 panel_* 色。
//! 勾選框、選項鈕、群組框的文字在深色模式下 Windows 仍畫成黑色，所以這三種自己畫。

use crate::gfx::mix;
use crate::theme;
use crate::util::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// （背景, 控制項背景）筆刷與建立時的顏色
thread_local! {
    static BRUSHES: Cell<(HBRUSH, HBRUSH, COLORREF, COLORREF)> = const { Cell::new((null_mut(), null_mut(), 0, 0)) };
}

pub struct Pal {
    pub bg: COLORREF,
    pub ctl: COLORREF,
    pub text: COLORREF,
    pub dim: COLORREF,
    pub line: COLORREF,
    pub accent: COLORREF,
    pub sel: COLORREF,
    pub dark: bool,
}

pub fn pal() -> Pal {
    let t = theme::cur();
    Pal {
        bg: t.panel_bg,
        ctl: mix(t.panel_bg, t.panel_text, if t.dark { 0.08 } else { 0.03 }),
        text: t.panel_text,
        dim: t.panel_dim,
        line: mix(t.panel_bg, t.panel_text, 0.25),
        accent: t.accent,
        sel: t.panel_sel,
        dark: t.dark,
    }
}

fn brushes() -> (HBRUSH, HBRUSH) {
    let p = pal();
    BRUSHES.with(|c| {
        let (b, k, cb, ck) = c.get();
        if !b.is_null() && cb == p.bg && ck == p.ctl {
            return (b, k);
        }
        unsafe {
            if !b.is_null() {
                DeleteObject(b as _);
                DeleteObject(k as _);
            }
            let nb = CreateSolidBrush(p.bg);
            let nk = CreateSolidBrush(p.ctl);
            c.set((nb, nk, p.bg, p.ctl));
            (nb, nk)
        }
    })
}

/// 視窗背景色的筆刷
pub fn bg_brush() -> HBRUSH {
    brushes().0
}

type FnPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FnAllowDark = unsafe extern "system" fn(HWND, i32) -> i32;
type FnFlush = unsafe extern "system" fn();

fn uxtheme_ord(ord: usize) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let m = LoadLibraryW(w("uxtheme.dll").as_ptr());
        if m.is_null() {
            return None;
        }
        GetProcAddress(m, ord as *const u8)
    }
}

/// 整個程式的深色模式（影響右鍵選單、捲軸等）；啟動與換主題時呼叫
pub fn set_app_mode() {
    let dark = theme::cur().dark;
    unsafe {
        // 135：SetPreferredAppMode（1＝允許深色、2＝強制深色、3＝強制淺色），136：FlushMenuThemes
        if let Some(f) = uxtheme_ord(135) {
            let f: FnPreferredAppMode = std::mem::transmute(f);
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = uxtheme_ord(136) {
            let f: FnFlush = std::mem::transmute(f);
            f();
        }
    }
}

fn allow_dark(h: HWND, dark: bool) {
    unsafe {
        // 133：AllowDarkModeForWindow
        if let Some(f) = uxtheme_ord(133) {
            let f: FnAllowDark = std::mem::transmute(f);
            f(h, dark as i32);
        }
    }
}

/// 標題列配色
pub fn title_bar(h: HWND) {
    let t = theme::cur();
    unsafe {
        let dark: i32 = t.dark as i32;
        DwmSetWindowAttribute(h, 20, &dark as *const _ as *const _, 4);
        let cap: u32 = t.panel_bg;
        DwmSetWindowAttribute(h, 35, &cap as *const _ as *const _, 4);
        let txt: u32 = t.panel_text;
        DwmSetWindowAttribute(h, 36, &txt as *const _ as *const _, 4);
    }
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize]).to_ascii_lowercase()
}

unsafe extern "system" fn enum_child(h: HWND, _: LPARAM) -> windows_sys::core::BOOL {
    skin_control(h);
    // 群組框放到最底層：雙緩衝合成（WS_EX_COMPOSITED）時才不會蓋住框裡的控制項
    if class_of(h) == "button" && GetWindowLongW(h, GWL_STYLE) as u32 & 0xF == 7 {
        // 再加上 WS_CLIPSIBLINGS：群組框重畫時會避開框裡（在它上層）的控制項
        let st = GetWindowLongW(h, GWL_STYLE) as u32;
        SetWindowLongW(h, GWL_STYLE, (st | WS_CLIPSIBLINGS) as i32);
        SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    1
}

/// 自繪視窗的系統捲軸跟著主題深／淺（播放清單等）
pub fn theme_scrollbars(h: HWND) {
    let p = pal();
    allow_dark(h, p.dark);
    unsafe {
        SetWindowTheme(h, w(if p.dark { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null());
        SendMessageW(h, WM_THEMECHANGED, 0, 0);
    }
}

/// 套用到單一控制項
pub fn skin_control(h: HWND) {
    let p = pal();
    let cls = class_of(h);
    let theme_name = |dark: &str, light: &str| w(if p.dark { dark } else { light });
    allow_dark(h, p.dark);
    unsafe {
        match cls.as_str() {
            "button" => {
                let style = GetWindowLongW(h, GWL_STYLE) as u32 & 0xF;
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
                // 勾選框、選項鈕、群組框自己畫文字
                if matches!(style, 2 | 3 | 4 | 5 | 6 | 9 | 7) {
                    SetWindowSubclass(h, Some(button_proc), 1, 0);
                }
            }
            "edit" if GetWindowLongW(h, GWL_STYLE) as u32 & (WS_VSCROLL | WS_HSCROLL) != 0 => {
                // 多行編輯框：捲軸跟著主題深／淺
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
            }
            "combobox" | "edit" => {
                SetWindowTheme(h, theme_name("DarkMode_CFD", "CFD").as_ptr(), null());
            }
            "listbox" | "scrollbar" | "msctls_trackbar32" => {
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
            }
            "syslistview32" => {
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
                SendMessageW(h, LVM_SETBKCOLOR, 0, p.ctl as isize);
                SendMessageW(h, LVM_SETTEXTBKCOLOR, 0, p.ctl as isize);
                SendMessageW(h, LVM_SETTEXTCOLOR, 0, p.text as isize);
                let header = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
                if !header.is_null() {
                    allow_dark(header, p.dark);
                    SetWindowTheme(header, theme_name("DarkMode_ItemsView", "ItemsView").as_ptr(), null());
                    // 欄位標題的字系統一律畫成黑色，深色主題下幾乎看不到：改用主題的文字顏色
                    SetWindowSubclass(h, Some(list_proc), 2, 0);
                }
            }
            _ => {}
        }
        SendMessageW(h, WM_THEMECHANGED, 0, 0);
    }
}

/// 對話框建立完控制項後呼叫：標題列＋所有子控制項
pub fn apply(win: HWND) {
    title_bar(win);
    crate::macframe::attach(win, win == crate::app::hmain());
    allow_dark(win, pal().dark);
    unsafe {
        EnumChildWindows(win, Some(enum_child), 0);
        InvalidateRect(win, null(), 1);
    }
}

/// 顯示對話框：先用 DWM 隱藏（cloak），整個視窗含所有控制項都畫好後再一次顯示，
/// 不會看到控制項一個一個出現的閃爍；並開啟雙緩衝合成，之後的重畫也不閃
/// 對話框置中在主視窗上（主視窗縮到最小或看不到時，置中在螢幕上），並保持在工作區內
pub fn center_on_main(win: HWND) {
    let main = crate::app::hmain();
    if win.is_null() || win == main {
        return;
    }
    unsafe {
        let mut wr: RECT = std::mem::zeroed();
        GetWindowRect(win, &mut wr);
        let (ww, wh) = (wr.right - wr.left, wr.bottom - wr.top);
        let mon = windows_sys::Win32::Graphics::Gdi::MonitorFromWindow(if main.is_null() { win } else { main }, 2);
        let mut mi: windows_sys::Win32::Graphics::Gdi::MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::MONITORINFO>() as u32;
        windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let mut anchor = wa;
        if !main.is_null() && IsWindowVisible(main) != 0 && IsIconic(main) == 0 {
            GetWindowRect(main, &mut anchor);
        }
        let x = ((anchor.left + anchor.right) / 2 - ww / 2).clamp(wa.left, (wa.right - ww).max(wa.left));
        let y = ((anchor.top + anchor.bottom) / 2 - wh / 2).clamp(wa.top, (wa.bottom - wh).max(wa.top));
        SetWindowPos(win, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub fn show_ready(win: HWND) {
    center_on_main(win);
    unsafe {
        // 有清單檢視（ListView）的視窗不開合成，捲動才不會出問題
        let mut has_list = false;
        let mut c = GetWindow(win, GW_CHILD);
        while !c.is_null() {
            if class_of(c) == "syslistview32" {
                has_list = true;
                break;
            }
            c = GetWindow(c, GW_HWNDNEXT);
        }
        if !has_list {
            let ex = GetWindowLongW(win, GWL_EXSTYLE) as u32;
            SetWindowLongW(win, GWL_EXSTYLE, (ex | WS_EX_COMPOSITED) as i32);
        }
        let on: i32 = 1;
        // 3＝DWMWA_TRANSITIONS_FORCEDISABLED：關掉開窗的縮放淡入動畫（動畫期間會看到殘影）
        DwmSetWindowAttribute(win, 3, &on as *const _ as *const _, 4);
        // 13＝DWMWA_CLOAK
        DwmSetWindowAttribute(win, 13, &on as *const _ as *const _, 4);
        ShowWindow(win, SW_SHOWNORMAL);
        reveal_later(win);
    }
}

/// 計時器代號：畫好後再解除隱藏
pub const TIMER_REVEAL: usize = 0x5EED;

/// 把所有子視窗畫完、等 DWM 合成一次之後，再解除隱藏（立即解除時 DWM 可能還沒拿到畫好的內容）
pub fn reveal_later(win: HWND) {
    unsafe {
        crate::app::step("reveal_redraw");
        RedrawWindow(win, null(), null_mut(), RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        crate::app::step("reveal_gdiflush");
        GdiFlush();
        crate::app::step("reveal_dwmflush");
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        crate::app::step("reveal_done");
        SetTimer(win, TIMER_REVEAL, 40, None);
    }
}

/// WM_TIMER 收到 TIMER_REVEAL 時呼叫
pub fn reveal_now(win: HWND) {
    unsafe {
        KillTimer(win, TIMER_REVEAL);
        RedrawWindow(win, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        let off: i32 = 0;
        DwmSetWindowAttribute(win, 13, &off as *const _ as *const _, 4);
    }
}

/// 對話框視窗程序開頭呼叫：處理背景與控制項配色
pub fn handle(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let p = pal();
    let (bg, ctl) = brushes();
    unsafe {
        match msg {
            WM_TIMER if wp == TIMER_REVEAL => {
                reveal_now(h);
                Some(0)
            }
            WM_ERASEBKGND => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(h, &mut rc);
                FillRect(wp as HDC, &rc, bg);
                Some(1)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG => {
                let dc = wp as HDC;
                // 唯讀的編輯框也會送 CTLCOLORSTATIC
                let is_edit = class_of(lp as HWND) == "edit";
                SetTextColor(dc, if IsWindowEnabled(lp as HWND) != 0 { p.text } else { p.dim });
                SetBkColor(dc, if is_edit { p.ctl } else { p.bg });
                Some(if is_edit { ctl } else { bg } as LRESULT)
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let dc = wp as HDC;
                SetTextColor(dc, p.text);
                SetBkColor(dc, p.ctl);
                Some(ctl as LRESULT)
            }
            WM_DRAWITEM if lp != 0 => {
                let di = &*(lp as *const DRAWITEMSTRUCT);
                let mark = if di.CtlType == ODT_LISTBOX { GetWindowLongPtrW(di.hwndItem, GWLP_USERDATA) } else { 0 };
                if mark == OWN_LIST_MARK || mark == OWN_LIST_PATHS {
                    draw_list_item(di, mark == OWN_LIST_PATHS);
                    Some(1)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// 一般清單方塊（LISTBOX）建立時要加上的樣式：每一列由我們自己畫。
/// 系統畫的選取列在深色模式下會變成整條白底白字（字看不到），而且顏色不跟主題走；
/// 自己畫的話選取列和偏好設定左側的分頁清單同一個樣子，各版 Windows 也一致
pub const OWN_LIST_STYLE: u32 = (LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32;

/// 標記在清單方塊的 GWLP_USERDATA 上：WM_DRAWITEM 時認得是要自己畫的清單
/// （偏好設定、F1 搜尋各自處理的自繪清單沒有標記，不會被這裡接走）
const OWN_LIST_MARK: isize = 0x414D_4C42;
/// 同上，但每一列是檔案路徑：放不下時省略中間的資料夾，保留最後的檔名
const OWN_LIST_PATHS: isize = 0x414D_4C50;

/// 清單方塊建立（並設好字型）後呼叫：標記成自己畫，列高依字型決定。
/// 之後如果換了清單的字型，要再呼叫一次重算列高
pub fn own_list(h: HWND) {
    own_list_as(h, OWN_LIST_MARK);
}

/// 每一列是檔案路徑的清單（太長時保留檔名）
pub fn own_list_paths(h: HWND) {
    own_list_as(h, OWN_LIST_PATHS);
}

fn own_list_as(h: HWND, mark: isize) {
    if h.is_null() {
        return;
    }
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, mark);
        let d = dpi_of(h);
        // 字高；拿不到 DC 時維持 0，改用下面的最小列高
        let mut text_h = 0;
        let dc = GetDC(h);
        if !dc.is_null() {
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            let old = if font.is_null() { null_mut() } else { SelectObject(dc, font as _) };
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            if GetTextMetricsW(dc, &mut tm) != 0 {
                text_h = tm.tmHeight;
            }
            if !old.is_null() {
                SelectObject(dc, old);
            }
            ReleaseDC(h, dc);
        }
        let row = (text_h + sc(6, d)).max(sc(18, d));
        SendMessageW(h, LB_SETITEMHEIGHT, 0, row as isize);
    }
}

/// 自己畫清單方塊的一列：選取列用主題的選取底色（圓角）加左側強調色細條。
/// 不管是哪一種重畫原因（整列、選取改變、焦點改變）都整列重畫，所以焦點框不必用 XOR 的方式切換
unsafe fn draw_list_item(di: &DRAWITEMSTRUCT, paths: bool) {
    // 空清單取得焦點時也會送來（itemID＝-1），沒有東西要畫
    if di.itemID == u32::MAX {
        return;
    }
    let p = pal();
    let (_, ctl) = brushes();
    let dc = di.hDC;
    let r = di.rcItem;
    FillRect(dc, &r, ctl);
    let d = dpi_of(di.hwndItem);
    let sel = di.itemState & ODS_SELECTED != 0;
    // 用鍵盤操作時（系統要求顯示焦點框）才標出焦點在哪一列；用滑鼠點的時候不畫
    let focus = di.itemState & ODS_FOCUS != 0 && di.itemState & ODS_NOFOCUSRECT == 0;
    let inner = RECT { left: r.left + sc(2, d), top: r.top + sc(1, d), right: r.right - sc(2, d), bottom: r.bottom - sc(1, d) };
    if sel || focus {
        if let Some(g) = crate::gfx::G::new(dc) {
            if sel {
                g.round_rect(&inner, sc(4, d), crate::gfx::argb(p.sel, 255));
                let bar = RECT { left: inner.left, top: inner.top + sc(4, d), right: inner.left + sc(3, d), bottom: inner.bottom - sc(4, d) };
                g.round_rect(&bar, sc(2, d), crate::gfx::argb(p.accent, 255));
            }
            if focus {
                let line = RECT { left: inner.left, top: inner.top, right: inner.right - 1, bottom: inner.bottom - 1 };
                g.round_outline(&line, sc(4, d), crate::gfx::argb(p.accent, 255), sc(1, d).max(1) as f32);
            }
        } else {
            if sel {
                let b = CreateSolidBrush(p.sel);
                FillRect(dc, &inner, b);
                DeleteObject(b as _);
            }
            if focus {
                DrawFocusRect(dc, &inner);
            }
        }
    }
    let cap = SendMessageW(di.hwndItem, LB_GETTEXTLEN, di.itemID as usize, 0);
    if cap <= 0 {
        return;
    }
    let mut buf = vec![0u16; cap as usize + 1];
    // 實際寫進緩衝區的字數以 LB_GETTEXT 的回傳值為準
    let n = SendMessageW(di.hwndItem, LB_GETTEXT, di.itemID as usize, buf.as_mut_ptr() as isize).min(cap);
    if n <= 0 {
        return;
    }
    let mut tr_ = RECT { left: r.left + sc(9, d), top: r.top, right: r.right - sc(4, d), bottom: r.bottom };
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, if di.itemState & ODS_DISABLED != 0 { p.dim } else { p.text });
    // 路徑清單：放不下時省略中間的資料夾、保留檔名；其他清單省略結尾
    let cut = if paths { DT_PATH_ELLIPSIS } else { DT_END_ELLIPSIS };
    DrawTextW(dc, buf.as_ptr(), n as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | cut);
}

/// 清單：欄位標題自己畫（標題列是清單的子視窗，它的自繪通知送到清單這裡）。
/// 系統畫的標題文字一律是黑色，深色主題下幾乎看不到；自己畫的話各版 Windows 看起來也一致
unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_NOTIFY && lp != 0 {
        let hdr = &*(lp as *const NMHDR);
        if hdr.code == NM_CUSTOMDRAW && hdr.hwndFrom == SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND {
            let cd = &*(lp as *const NMCUSTOMDRAW);
            match cd.dwDrawStage {
                CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
                CDDS_POSTPAINT => {
                    // 最後一欄右邊剩下的空白也補上同樣的底色（舊版 Windows 那裡會是白的）
                    let p = pal();
                    let n = SendMessageW(hdr.hwndFrom, HDM_GETITEMCOUNT, 0, 0);
                    let mut last: RECT = std::mem::zeroed();
                    if n > 0 {
                        SendMessageW(hdr.hwndFrom, HDM_GETITEMRECT, (n - 1) as usize, &mut last as *mut _ as isize);
                    }
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hdr.hwndFrom, &mut rc);
                    if last.right < rc.right {
                        let br = CreateSolidBrush(mix(p.ctl, p.text, 0.08));
                        FillRect(cd.hdc, &RECT { left: last.right, top: rc.top, right: rc.right, bottom: rc.bottom }, br);
                        DeleteObject(br);
                        let line = CreateSolidBrush(mix(p.ctl, p.text, 0.22));
                        FillRect(cd.hdc, &RECT { left: last.right, top: rc.bottom - 1, right: rc.right, bottom: rc.bottom }, line);
                        DeleteObject(line);
                    }
                    return CDRF_DODEFAULT as LRESULT;
                }
                CDDS_ITEMPREPAINT => {
                    let p = pal();
                    let mut buf = [0u16; 128];
                    let mut it: HDITEMW = std::mem::zeroed();
                    it.mask = HDI_TEXT | HDI_FORMAT;
                    it.pszText = buf.as_mut_ptr();
                    it.cchTextMax = buf.len() as i32;
                    SendMessageW(hdr.hwndFrom, HDM_GETITEMW, cd.dwItemSpec, &mut it as *mut _ as isize);
                    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                    let pressed = cd.uItemState & CDIS_SELECTED != 0;
                    let bg = mix(p.ctl, p.text, if pressed { 0.16 } else { 0.08 });
                    let br = CreateSolidBrush(bg);
                    FillRect(cd.hdc, &cd.rc, br);
                    DeleteObject(br);
                    // 欄與欄之間、標題和內容之間各一條細線
                    let line = CreateSolidBrush(mix(p.ctl, p.text, 0.22));
                    FillRect(cd.hdc, &RECT { left: cd.rc.right - 1, top: cd.rc.top + 3, right: cd.rc.right, bottom: cd.rc.bottom - 3 }, line);
                    FillRect(cd.hdc, &RECT { left: cd.rc.left, top: cd.rc.bottom - 1, right: cd.rc.right, bottom: cd.rc.bottom }, line);
                    DeleteObject(line);
                    let pad = (cd.rc.bottom - cd.rc.top) / 3;
                    let mut r = RECT { left: cd.rc.left + pad, top: cd.rc.top, right: cd.rc.right - pad, bottom: cd.rc.bottom };
                    let align = if it.fmt & HDF_RIGHT != 0 {
                        DT_RIGHT
                    } else if it.fmt & HDF_CENTER != 0 {
                        DT_CENTER
                    } else {
                        DT_LEFT
                    };
                    SetBkMode(cd.hdc, TRANSPARENT as _);
                    SetTextColor(cd.hdc, p.text);
                    DrawTextW(cd.hdc, buf.as_ptr(), n as i32, &mut r, align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }
                _ => {}
            }
        }
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// 勾選框／選項鈕／群組框：框用系統主題畫，文字用主題色
unsafe extern "system" fn button_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            paint_button(h, dc);
            EndPaint(h, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        // 狀態改變時預設程序會直接畫，改成整個重畫
        BM_SETCHECK | BM_SETSTATE | WM_ENABLE | WM_SETTEXT | WM_SETFOCUS | WM_KILLFOCUS | WM_MOUSELEAVE | WM_LBUTTONUP => {
            let r = DefSubclassProc(h, msg, wp, lp);
            InvalidateRect(h, null(), 0);
            r
        }
        WM_UPDATEUISTATE => {
            let r = DefSubclassProc(h, msg, wp, lp);
            InvalidateRect(h, null(), 0);
            r
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

/// 群組框：只畫框線和標題，不塗滿內部（內部是其他控制項）
unsafe fn paint_group(h: HWND, dc: HDC) {
    let p = pal();
    let (bg, _) = brushes();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    FillRect(dc, &rc, bg);
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    let d = dpi_of(h);
    let mut tm: TEXTMETRICW = std::mem::zeroed();
    GetTextMetricsW(dc, &mut tm);
    let top = tm.tmHeight / 2;
    let br = CreateSolidBrush(p.line);
    FrameRect(dc, &rect(0, top, rc.right, rc.bottom), br);
    DeleteObject(br as _);
    let text = get_text(h);
    let t: Vec<u16> = text.encode_utf16().collect();
    if !t.is_empty() {
        let mut sz: SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
        let tr_ = rect(sc(8, d), 0, sc(8, d) + sz.cx + sc(8, d), tm.tmHeight);
        FillRect(dc, &tr_, bg);
        let mut r2 = rect(tr_.left + sc(4, d), 0, tr_.right, tm.tmHeight);
        SetTextColor(dc, p.dim);
        if !t.is_empty() {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r2, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
        }
    }
    SelectObject(dc, of);
}

unsafe fn paint_button(h: HWND, hdc: HDC) {
    if GetWindowLongW(h, GWL_STYLE) as u32 & 0xF == 7 {
        paint_group(h, hdc);
        return;
    }
    let p = pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let (bg, _) = brushes();
    FillRect(dc, &rc, bg);
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    let style = GetWindowLongW(h, GWL_STYLE) as u32 & 0xF;
    let enabled = IsWindowEnabled(h) != 0;
    let text = get_text(h);
    let t: Vec<u16> = text.encode_utf16().collect();
    let d = dpi_of(h);
    if style == 7 {
        // 群組框：細框線＋左上角標題
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(dc, &mut tm);
        let top = tm.tmHeight / 2;
        let frame = rect(0, top, w_, ht);
        let br = CreateSolidBrush(p.line);
        FrameRect(dc, &frame, br);
        DeleteObject(br as _);
        if !t.is_empty() {
            let mut sz: SIZE = std::mem::zeroed();
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            let tr_ = rect(sc(8, d), 0, sc(8, d) + sz.cx + sc(8, d), tm.tmHeight);
            FillRect(dc, &tr_, bg);
            let mut r2 = rect(tr_.left + sc(4, d), 0, tr_.right, tm.tmHeight);
            SetTextColor(dc, p.dim);
            if !t.is_empty() {
                DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r2, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
    } else {
        let radio = matches!(style, 4 | 9);
        let checked = SendMessageW(h, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
        let state = SendMessageW(h, BM_GETSTATE, 0, 0) as u32;
        let pressed = state & BST_PUSHED != 0;
        let hot = state & BST_HOT != 0;
        let base = if !enabled { 4 } else if pressed { 3 } else if hot { 2 } else { 1 };
        let st = base + if checked { 4 } else { 0 };
        let part = if radio { 2 } else { 3 }; // BP_RADIOBUTTON／BP_CHECKBOX
        let box_sz = sc(13, d);
        let by = (ht - box_sz) / 2;
        let br = rect(0, by, box_sz, by + box_sz);
        let cls = w(if p.dark { "DarkMode_Explorer::Button" } else { "Button" });
        let mut th = OpenThemeData(h, cls.as_ptr());
        if th == 0 {
            th = OpenThemeData(h, w("Button").as_ptr());
        }
        if th != 0 {
            DrawThemeBackground(th, dc, part, st, &br, null());
            CloseThemeData(th);
        } else {
            let mut r = br;
            DrawFrameControl(dc, &mut r, DFC_BUTTON, if radio { DFCS_BUTTONRADIO } else { DFCS_BUTTONCHECK } | if checked { DFCS_CHECKED } else { 0 });
        }
        let mut tr_ = rect(box_sz + sc(6, d), 0, w_, ht);
        SetTextColor(dc, if enabled { p.text } else { p.dim });
        if !t.is_empty() {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
        if GetFocus() == h && SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0 {
            let mut sz: SIZE = std::mem::zeroed();
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            let fr = rect(tr_.left - 2, (ht - sz.cy) / 2 - 1, tr_.left + sz.cx + 2, (ht + sz.cy) / 2 + 1);
            DrawFocusRect(dc, &fr);
        }
    }
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}
