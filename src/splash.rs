//! 啟動很慢的時候（硬碟正忙、剛開機、記憶體被別的程式佔滿）先顯示一個「啟動中」小視窗，
//! 免得使用者以為沒反應又多點幾次，結果一次跑出好幾個視窗。
//! - 主執行緒載入播放核心時可能卡很久，所以這個視窗在自己的執行緒建立、自己跑訊息迴圈。
//!   視窗在載入播放核心「之前」就先建好（藏著）並把字畫過一次：之後要顯示時不必再載入任何東西，
//!   不會跟著主執行緒一起被卡住。
//! - 主視窗在 SHOW_AFTER_MS 內出現的話完全不顯示。
//! - 啟動守門：另一個琥珀影音還在啟動（主視窗還沒建立）時，新開的這個不重頭啟動，等對方的視窗出現後交給它。

use crate::lang::{tr, trf};
use crate::util::{sc, w};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberSplash";
const MUTEX: &str = "Local\\AmberPlayer.Starting";
/// 從程式開始執行算起，超過這麼久主視窗還沒出現才顯示
pub const SHOW_AFTER_MS: u64 = 1500;
/// 等這麼多秒以後，文字改成「電腦正忙，已經等了 N 秒」
const SLOW_TEXT_S: u64 = 5;
/// 等別的琥珀影音啟動，最多等這麼久（超過就自己啟動）
const WAIT_OTHER_MS: u64 = 180_000;
/// 主執行緒等這個視窗準備好，最多等這麼久
const READY_WAIT_MS: u64 = 300;

static DONE: AtomicBool = AtomicBool::new(false);
static GUARD: AtomicIsize = AtomicIsize::new(0);
static ICON: AtomicIsize = AtomicIsize::new(0);

// ───────────── 啟動守門 ─────────────

/// 宣告「我正在啟動」。主視窗建立後呼叫 release()；程式中途結束時系統會自動收掉
pub fn claim() {
    let name = w(MUTEX);
    let h = unsafe { windows_sys::Win32::System::Threading::CreateMutexW(null(), 0, name.as_ptr()) };
    GUARD.store(h as isize, Ordering::Relaxed);
}

pub fn release() {
    let h = GUARD.swap(0, Ordering::Relaxed);
    if h != 0 {
        unsafe {
            CloseHandle(h as HANDLE);
        }
    }
}

fn other_starting() -> bool {
    let name = w(MUTEX);
    // 0x00100000＝SYNCHRONIZE
    let h = unsafe { windows_sys::Win32::System::Threading::OpenMutexW(0x0010_0000, 0, name.as_ptr()) };
    if h.is_null() {
        return false;
    }
    unsafe {
        CloseHandle(h);
    }
    true
}

/// 另一個琥珀影音還在啟動時等它。回傳 true＝它的視窗出現了（found() 成立），可以把工作交給它
pub fn wait_for_other(found: impl Fn() -> bool) -> bool {
    let t = std::time::Instant::now();
    while other_starting() {
        if found() {
            return true;
        }
        if t.elapsed().as_millis() as u64 > WAIT_OTHER_MS {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    found()
}

// ───────────── 「啟動中」小視窗 ─────────────

/// 還要等多久才顯示（已經超過就是 0）
pub fn delay_before_show(elapsed_ms: u64) -> u64 {
    SHOW_AFTER_MS.saturating_sub(elapsed_ms)
}

/// 小視窗上的第二行字
fn status_text(elapsed_ms: u64) -> String {
    let s = elapsed_ms / 1000;
    if s < SLOW_TEXT_S {
        tr("splash.starting")
    } else {
        trf("splash.slow", &[&s.to_string()])
    }
}

/// 主視窗出現（或啟動失敗要跳訊息）時呼叫：收掉小視窗
pub fn done() {
    DONE.store(true, Ordering::Relaxed);
}

fn finished() -> bool {
    if DONE.load(Ordering::Relaxed) || crate::app::start_done() {
        return true;
    }
    // 主視窗是先藏著（DWM cloak）畫好才亮出來的：藏著的時候 IsWindowVisible 也是真，要連 cloak 一起看
    let h = crate::app::hmain();
    if h.is_null() || unsafe { IsWindowVisible(h) } == 0 {
        return false;
    }
    let mut cloaked: u32 = 0;
    unsafe {
        // 14＝DWMWA_CLOAKED
        windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, 14, &mut cloaked as *mut _ as *mut _, 4);
    }
    cloaked == 0
}

/// 啟動時呼叫一次（要在載入播放核心之前）。會等小視窗準備好才回來，通常幾毫秒
pub fn start() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let ok = std::thread::Builder::new().name("splash".into()).spawn(move || unsafe { run(tx) }).is_ok();
    if ok {
        let _ = rx.recv_timeout(Duration::from_millis(READY_WAIT_MS));
    }
}

unsafe fn paint(dc: HDC, cw: i32, ch: i32, dpi: u32) {
    let c = crate::theme::cur();
    let full = RECT { left: 0, top: 0, right: cw, bottom: ch };
    let edge = CreateSolidBrush(c.track);
    FillRect(dc, &full, edge);
    DeleteObject(edge as _);
    let inner = RECT { left: 1, top: 1, right: cw - 1, bottom: ch - 1 };
    let bg = CreateSolidBrush(c.panel_bg);
    FillRect(dc, &inner, bg);
    DeleteObject(bg as _);
    let pad = sc(20, dpi);
    let isz = sc(40, dpi);
    let icon = ICON.load(Ordering::Relaxed);
    if icon != 0 {
        DrawIconEx(dc, pad, sc(20, dpi), icon as HICON, isz, isz, 0, null_mut(), DI_NORMAL);
    }
    SetBkMode(dc, TRANSPARENT as _);
    let tx = pad + isz + sc(14, dpi);
    let elapsed = crate::app::start_elapsed_ms();
    let f1 = crate::util::make_font(18, dpi, "Microsoft JhengHei UI");
    let old = SelectObject(dc, f1 as _);
    SetTextColor(dc, c.panel_text);
    let t1 = w(&crate::util::app_name());
    let mut r1 = RECT { left: tx, top: sc(18, dpi), right: cw - pad, bottom: sc(44, dpi) };
    DrawTextW(dc, t1.as_ptr(), -1, &mut r1, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    let f2 = crate::util::make_font(13, dpi, "Microsoft JhengHei UI");
    SelectObject(dc, f2 as _);
    SetTextColor(dc, c.panel_dim);
    let t2 = w(&status_text(elapsed));
    let mut r2 = RECT { left: tx, top: sc(46, dpi), right: cw - pad, bottom: sc(68, dpi) };
    DrawTextW(dc, t2.as_ptr(), -1, &mut r2, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(dc, old);
    DeleteObject(f1 as _);
    DeleteObject(f2 as _);
    // 來回跑的進度條：讓人看得出程式還活著
    let (bx0, bx1) = (pad, cw - pad);
    let (by0, by1) = (ch - sc(18, dpi), ch - sc(14, dpi));
    let track = CreateSolidBrush(c.track);
    FillRect(dc, &RECT { left: bx0, top: by0, right: bx1, bottom: by1 }, track);
    DeleteObject(track as _);
    let (tw, seg) = (bx1 - bx0, (bx1 - bx0) / 4);
    let pos = ((elapsed / 6) % (tw + seg) as u64) as i32 - seg;
    let bar = CreateSolidBrush(c.accent);
    FillRect(dc, &RECT { left: (bx0 + pos).max(bx0), top: by0, right: (bx0 + pos + seg).min(bx1), bottom: by1 }, bar);
    DeleteObject(bar as _);
}

unsafe fn paint_buffered(h: HWND, dc: HDC) {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, cw.max(1), ch.max(1));
    let old = SelectObject(mem, bmp as _);
    paint(mem, cw, ch, windows_sys::Win32::UI::HiDpi::GetDpiForSystem());
    BitBlt(dc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if finished() {
                DestroyWindow(h);
            } else if IsWindowVisible(h) != 0 {
                InvalidateRect(h, null(), 0);
            } else if delay_before_show(crate::app::start_elapsed_ms()) == 0 {
                ShowWindow(h, SW_SHOWNOACTIVATE);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            paint_buffered(h, dc);
            EndPaint(h, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        // 點一下就收起來
        WM_LBUTTONDOWN => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            KillTimer(h, 1);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe fn run(ready: std::sync::mpsc::Sender<()>) {
    let hinst = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
    let cls = w(CLASS);
    let mut wc: WNDCLASSW = std::mem::zeroed();
    wc.lpfnWndProc = Some(proc);
    wc.hInstance = hinst;
    wc.lpszClassName = cls.as_ptr();
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    RegisterClassW(&wc);
    let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForSystem();
    let (cw, ch) = (sc(420, dpi), sc(100, dpi));
    // 放在滑鼠所在螢幕的正中間
    let mut pt: POINT = std::mem::zeroed();
    GetCursorPos(&mut pt);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let (mut x, mut y) = (200, 200);
    if GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY), &mut mi) != 0 {
        x = mi.rcWork.left + (mi.rcWork.right - mi.rcWork.left - cw) / 2;
        y = mi.rcWork.top + (mi.rcWork.bottom - mi.rcWork.top - ch) / 2;
    }
    let isz = sc(40, dpi);
    ICON.store(LoadImageW(hinst, 1 as _, IMAGE_ICON, isz, isz, 0) as isize, Ordering::Relaxed);
    let title = w(&crate::util::app_name());
    let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, cls.as_ptr(), title.as_ptr(), WS_POPUP, x, y, cw, ch, null_mut(), null_mut(), hinst, null());
    if h.is_null() {
        let _ = ready.send(());
        return;
    }
    // 先在記憶體裡畫一次：字型、圖示這些第一次用到才載入的東西現在就備妥
    let dc = GetDC(h);
    let mem = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, cw, ch);
    let old = SelectObject(mem, bmp as _);
    paint(mem, cw, ch, dpi);
    SelectObject(mem, old);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    ReleaseDC(h, dc);
    SetTimer(h, 1, 50, None);
    let _ = ready.send(());
    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let icon = ICON.swap(0, Ordering::Relaxed);
    if icon != 0 {
        DestroyIcon(icon as HICON);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_after_the_threshold() {
        assert_eq!(delay_before_show(0), SHOW_AFTER_MS);
        assert_eq!(delay_before_show(400), SHOW_AFTER_MS - 400);
        assert_eq!(delay_before_show(SHOW_AFTER_MS), 0);
        // 程式檔本身就讀了很久：一進來就該顯示
        assert_eq!(delay_before_show(9000), 0);
    }

    #[test]
    fn nobody_starting_means_no_wait() {
        // 沒有別的琥珀影音在啟動：馬上回來，結果就是 found() 的值
        assert!(!wait_for_other(|| false));
        assert!(wait_for_other(|| true));
    }
}
