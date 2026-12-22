//! Modern X 的左側直排工具列（播放中也顯示）：
//! 視窗模式停靠在影片左邊；全螢幕或懸浮控制列時變成浮動圓角工具列，跟控制列一起出現／隱藏。
//! 待機中由待機畫面自己畫（停靠時待機畫面就不再畫一份）。

use crate::app::{self, hmain};
use crate::gfx::G;
use crate::lang::tr;
use crate::theme;
use crate::util::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerSide";
static HWND_SIDE: AtomicIsize = AtomicIsize::new(0);
static OVERLAY: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, PartialEq)]
enum It {
    Open,
    Menu,
    Settings,
    Audio,
    Sub,
    Playlist,
    Url,
    Dlna,
}

/// 第 3、6 個後面有分隔線
const ITEMS: &[It] = &[It::Open, It::Menu, It::Settings, It::Audio, It::Sub, It::Playlist, It::Url, It::Dlna];

thread_local! {
    static HOVER: Cell<Option<It>> = const { Cell::new(None) };
    static PRESS: Cell<Option<It>> = const { Cell::new(None) };
    static TIP: Cell<(HWND, Option<It>)> = const { Cell::new((null_mut(), None)) };
}

pub fn hwnd() -> HWND {
    HWND_SIDE.load(Ordering::Relaxed) as HWND
}

/// 目前的主題有沒有左側工具列（Modern X、ACG 磨砂）
pub fn available() -> bool {
    matches!(theme::cur().idle, theme::IDLE_MODERNX | theme::IDLE_ACG)
}

/// 使用者選擇要不要顯示左側工具列（沒選過：Modern X 顯示、ACG 磨砂不顯示）
pub fn wanted() -> bool {
    crate::appcfg::ext_on("side_bar", theme::cur().idle != theme::IDLE_ACG)
}

pub fn toggle_wanted() {
    crate::appcfg::set_ext("side_bar", if wanted() { "no" } else { "yes" });
    app::layout();
}

pub fn enabled() -> bool {
    available() && wanted()
}

/// 停靠寬度（96 DPI）
pub fn dock_width(dpi: u32) -> i32 {
    let (l, r, _, _) = margins(dpi);
    sc(56, dpi) + l + r
}

/// 停靠時四周的留白（左、右、上、下）：ACG 主題的工具列是浮在背景上的圓角面板，其他主題貼滿
fn margins(dpi: u32) -> (i32, i32, i32, i32) {
    if theme::cur().idle == theme::IDLE_ACG && !OVERLAY.load(Ordering::Relaxed) {
        (sc(10, dpi), sc(4, dpi), sc(10, dpi), sc(4, dpi))
    } else {
        (0, 0, 0, 0)
    }
}

/// 停靠中且顯示（待機畫面就不用再畫自己的工具列）
pub fn docked() -> bool {
    let h = hwnd();
    !h.is_null() && !OVERLAY.load(Ordering::Relaxed) && unsafe { IsWindowVisible(h) } != 0
}

fn glyph(it: It) -> &'static str {
    match it {
        It::Open => "\u{E8E5}",
        It::Menu => "\u{E700}",
        It::Settings => "\u{E713}",
        It::Audio => "\u{E8D6}",
        It::Sub => "\u{E7F0}",
        It::Playlist => "\u{E8FD}",
        It::Url => "\u{E774}",
        It::Dlna => "\u{E968}",
    }
}

fn tip(it: It) -> String {
    match it {
        It::Open => format!("{}  Ctrl+O", tr("idle.open")),
        It::Menu => tr("idle.menu"),
        It::Settings => tr("idle.settings"),
        It::Audio => tr("idle.audio"),
        It::Sub => tr("idle.sub"),
        It::Playlist => tr("idle.playlist"),
        It::Url => format!("{}  Ctrl+U", tr("idle.url")),
        It::Dlna => tr("idle.dlna"),
    }
}

fn run(it: It) {
    match it {
        It::Open => app::open_dialog(),
        It::Menu => crate::menu::show_context(),
        It::Settings => crate::prefs::open(),
        It::Audio => crate::menu::show_tracks("audio"),
        It::Sub => crate::menu::show_tracks("sub"),
        It::Playlist => crate::playlist::toggle(),
        It::Url => crate::netui::open_url_dialog(),
        It::Dlna => crate::dlna::open(),
    }
}

/// 各項目的位置；浮動時高度剛好包住內容
fn items(dpi: u32, w: i32) -> Vec<(It, RECT)> {
    let s = |v: i32| sc(v, dpi);
    let mut v = Vec::new();
    let (ml, mr, mt, _) = margins(dpi);
    let mut y = s(8) + mt;
    for (i, it) in ITEMS.iter().enumerate() {
        if i == 3 || i == 6 {
            y += s(12);
        }
        v.push((*it, rect(ml + s(6), y, w - mr - s(6), y + s(44))));
        y += s(46);
    }
    v
}

/// 圓角面板（ACG）太矮放不下的項目就不顯示，不要切一半
fn fits(r: &RECT, h: i32, dpi: u32) -> bool {
    let (ml, _, _, mb) = margins(dpi);
    ml == 0 || r.bottom + sc(4, dpi) <= h - mb
}

/// 浮動工具列的高度
pub fn content_height(dpi: u32) -> i32 {
    items(dpi, 100).last().map(|(_, r)| r.bottom).unwrap_or(0) + sc(8, dpi)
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
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn create(parent: HWND, hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let h = CreateWindowExW(0, cls.as_ptr(), null(), WS_CHILD | WS_CLIPSIBLINGS, 0, 0, 10, 10, parent, null_mut(), hinst, null());
        HWND_SIDE.store(h as isize, Ordering::Relaxed);
    }
}

/// 切換停靠（主視窗的子視窗）／浮動（半透明獨立視窗）
pub fn set_overlay(overlay: bool) {
    let h = hwnd();
    if h.is_null() || OVERLAY.swap(overlay, Ordering::Relaxed) == overlay {
        return;
    }
    unsafe {
        ShowWindow(h, SW_HIDE);
        if overlay {
            // 先設 NOACTIVATE 再變成獨立視窗，不然切換那一下會搶走焦點（全螢幕後 Enter、Esc 沒反應）
            SetWindowLongPtrW(h, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
            SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_CLIPSIBLINGS) as isize);
            SetParent(h, null_mut());
            SetWindowLongPtrW(h, GWLP_HWNDPARENT, hmain() as isize);
            SetLayeredWindowAttributes(h, 0, 232, LWA_ALPHA);
        } else {
            SetWindowRgn(h, null_mut(), 0);
            SetWindowLongPtrW(h, GWL_EXSTYLE, 0);
            SetWindowLongPtrW(h, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS) as isize);
            SetParent(h, hmain());
        }
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    crate::app::reclaim_focus(h);
}

/// 浮動模式：顯示／隱藏（跟懸浮控制列同步）；待機中不顯示（待機畫面有自己的）
pub fn show_overlay(show: bool, idle: bool) {
    let h = hwnd();
    if h.is_null() || !OVERLAY.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        if show && enabled() && !idle {
            position_overlay();
            ShowWindow(h, SW_SHOWNOACTIVATE);
        } else {
            ShowWindow(h, SW_HIDE);
        }
    }
}

/// 浮動工具列放在影片左側、上下置中（避開下方控制列）
pub fn position_overlay() {
    let h = hwnd();
    unsafe {
        let d = dpi_of(hmain());
        let mut vr: RECT = std::mem::zeroed();
        GetClientRect(app::hvideo(), &mut vr);
        let mut tl = POINT { x: 0, y: 0 };
        ClientToScreen(app::hvideo(), &mut tl);
        let bh = crate::bar::overlay_height(d);
        let (sw, sh) = (dock_width(d), content_height(d));
        let avail = vr.bottom - bh;
        let y = tl.y + ((avail - sh) / 2).max(sc(8, d));
        SetWindowPos(h, null_mut(), tl.x + sc(14, d), y, sw, sh, SWP_NOZORDER | SWP_NOACTIVATE);
        let rad = sc(14, d) * 2;
        SetWindowRgn(h, CreateRoundRectRgn(0, 0, sw + 1, sh + 1, rad, rad), 1);
    }
}

/// 滑鼠是不是在浮動工具列上（懸浮控制列判斷要不要隱藏）
pub fn mouse_over(pt: POINT) -> bool {
    let h = hwnd();
    if h.is_null() || unsafe { IsWindowVisible(h) } == 0 {
        return false;
    }
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    pt_in(&r, pt.x, pt.y)
}

fn hit(h: HWND, x: i32, y: i32) -> Option<It> {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h, &mut rc) };
    items(dpi_of(h), rc.right).into_iter().find(|(_, r)| pt_in(r, x, y) && fits(r, rc.bottom, dpi_of(h))).map(|(it, _)| it)
}

unsafe fn update_tip(h: HWND, want: Option<It>) {
    let (tw, cur) = TIP.with(|t| t.get());
    if want == cur {
        return;
    }
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let r = want.and_then(|it| items(dpi_of(h), rc.right).into_iter().find(|(x, _)| *x == it));
    let tw = track_tip(tw, h, r.map(|(it, r)| (tip(it), r)));
    TIP.with(|t| t.set((tw, want)));
}

/// 在項目右邊顯示提示（None＝收起）；tw 是上次回傳的提示視窗，第一次給 null 會建立
pub unsafe fn track_tip(mut tw: HWND, h: HWND, show: Option<(String, RECT)>) -> HWND {
    if tw.is_null() {
        if show.is_none() {
            return tw;
        }
        tw = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, null(), WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP, 0, 0, 0, 0, h, null_mut(), null_mut(), null());
        let mut ti: TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        ti.uFlags = TTF_TRACK | TTF_ABSOLUTE;
        ti.hwnd = h;
        ti.uId = 1;
        let empty = w(" ");
        ti.lpszText = empty.as_ptr() as *mut u16;
        SendMessageW(tw, TTM_ADDTOOLW, 0, &ti as *const _ as isize);
        crate::skin::skin_control(tw);
    }
    let mut ti: TTTOOLINFOW = std::mem::zeroed();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = h;
    ti.uId = 1;
    let Some((label, r)) = show else {
        SendMessageW(tw, TTM_TRACKACTIVATE, 0, &ti as *const _ as isize);
        return tw;
    };
    let text = w(&label);
    ti.lpszText = text.as_ptr() as *mut u16;
    SendMessageW(tw, TTM_UPDATETIPTEXTW, 0, &ti as *const _ as isize);
    let mut pt = POINT { x: r.right + sc(8, dpi_of(h)), y: r.top + sc(10, dpi_of(h)) };
    ClientToScreen(h, &mut pt);
    SendMessageW(tw, TTM_TRACKPOSITION, 0, ((pt.y as u16 as isize) << 16) | (pt.x as u16 as isize));
    SendMessageW(tw, TTM_TRACKACTIVATE, 1, &ti as *const _ as isize);
    tw
}

unsafe fn paint(h: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(h, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let oldb = SelectObject(dc, bmp as _);
    let th = crate::bar::cur_theme();
    let d = dpi_of(h);
    let br = CreateSolidBrush(th.bar_bg);
    FillRect(dc, &rc, br);
    DeleteObject(br as _);
    SetBkMode(dc, TRANSPARENT as _);
    let font = make_font(20, d, crate::bar::icon_font());
    let of = SelectObject(dc, font as _);
    {
        let g = G::new(dc);
        if th.glass {
            let (ml, mr, mt, mb) = margins(d);
            let panel = rect(ml, mt, w_ - mr, ht - mb);
            if ml > 0 {
                crate::glass::backdrop(dc, h, &rc);
            }
            crate::glass::card(dc, g.as_ref(), h, &panel, if ml > 0 { sc(th.radius, d).max(1) } else { 0 });
        }
        let hover = HOVER.with(|c| c.get());
        let press = PRESS.with(|c| c.get());
        let mut prev_bottom = 0;
        for (it, r) in items(d, w_) {
            if !fits(&r, ht, d) {
                break;
            }
            if prev_bottom > 0 && r.top - prev_bottom > sc(6, d) {
                let y = prev_bottom + (r.top - prev_bottom) / 2;
                let lb = CreateSolidBrush(th.track);
                FillRect(dc, &rect(r.left + sc(6, d), y, r.right - sc(6, d), y + 1), lb);
                DeleteObject(lb as _);
            }
            prev_bottom = r.bottom;
            if hover == Some(it) {
                let c = if press == Some(it) { th.press } else { th.hover };
                match g.as_ref() {
                    Some(g) if th.glass => g.round_rect(&r, sc(10, d), crate::gfx::argb(th.accent, if press == Some(it) { 80 } else { 46 })),
                    Some(g) => g.round_rect(&r, sc(6, d), crate::gfx::argb(c, 255)),
                    None => {
                        let hb = CreateSolidBrush(c);
                        FillRect(dc, &r, hb);
                        DeleteObject(hb as _);
                    }
                }
            }
            let on = it == It::Playlist && crate::playlist::visible();
            let t: Vec<u16> = glyph(it).encode_utf16().collect();
            let mut rr = r;
            SetTextColor(dc, if on { th.accent } else { th.bar_icon });
            if !t.is_empty() {
                DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rr, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
    }
    SelectObject(dc, of);
    DeleteObject(font as _);
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, oldb);
    DeleteObject(bmp as _);
    DeleteDC(dc);
    EndPaint(h, &ps);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = (lp & 0xffff) as i16 as i32;
    let y = ((lp >> 16) & 0xffff) as i16 as i32;
    match msg {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let it = hit(h, x, y);
            if HOVER.with(|c| c.replace(it)) != it {
                InvalidateRect(h, null(), 0);
                update_tip(h, it);
            }
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            0
        }
        WM_MOUSELEAVE => {
            HOVER.with(|c| c.set(None));
            PRESS.with(|c| c.set(None));
            update_tip(h, None);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            PRESS.with(|c| c.set(hit(h, x, y)));
            SetCapture(h);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let p = PRESS.with(|c| c.take());
            InvalidateRect(h, null(), 0);
            if let Some(it) = p.filter(|p| hit(h, x, y) == Some(*p)) {
                update_tip(h, None);
                run(it);
            }
            0
        }
        WM_RBUTTONUP => {
            crate::menu::show_context();
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 主題或停靠狀態改變時重畫
pub fn refresh() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            InvalidateRect(h, null(), 0);
        }
    }
}
