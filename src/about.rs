//! 「關於琥珀影音」視窗：版本、mpv／FFmpeg 版本、授權、專案網址，左邊是看板娘「琥珀娘」。
//! 看板娘關掉、或圖檔不在的時候，就是一個只有文字的小視窗。
//!
//! 彩蛋兩個：
//! - 點琥珀娘：換一個樣子，下面那段說明換成她說的一句話（mascot::bust_step）。
//! - 點標題左邊的標誌：標誌掉到視窗底下彈幾下，再回到原位（drop_offset）。
//!   掉下去的是另外開的一個小分層視窗（逐像素透明），不會和對話框裡的文字互相蓋來蓋去。

use crate::app::hmain;
use crate::lang::{tr, trf};
use crate::mascot;
use crate::util::*;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerAbout";
const LOGO_CLASS: &str = "AmberPlayerAboutLogo";
/// 掉下去的那個標誌（分層視窗）
const DROP_CLASS: &str = "AmberPlayerAboutDrop";
static WIN: AtomicIsize = AtomicIsize::new(0);

/// 標誌掉落動畫的計時器
const TIMER_DROP: usize = 2;
/// 掉到底要多久（毫秒）
const FALL_MS: f64 = 380.0;
/// 彈完之後在底下停多久、再花多久回到原位（毫秒）
const REST_MS: f64 = 450.0;
const RISE_MS: f64 = 320.0;

/// 標誌掉落動畫：開始後 t 毫秒時，標誌離原位往下多少（drop＝原位到地板的距離）。動畫結束回傳 None。
/// 先自由落下，落地後彈三下（每次彈的高度是前一次的四分之一），停一下，再滑回原位
pub fn drop_offset(t_ms: f64, drop: f64) -> Option<f64> {
    if t_ms < FALL_MS {
        return Some(drop * (t_ms / FALL_MS).powi(2));
    }
    let mut t = t_ms - FALL_MS;
    for k in 1..=3 {
        let e = 0.5f64.powi(k);
        let (dur, height) = (2.0 * FALL_MS * e, drop * e * e);
        if t < dur {
            let x = 2.0 * t / dur - 1.0;
            return Some(drop - height * (1.0 - x * x));
        }
        t -= dur;
    }
    if t < REST_MS {
        return Some(drop);
    }
    t -= REST_MS;
    if t < RISE_MS {
        return Some(drop * (1.0 - t / RISE_MS).powi(3));
    }
    None
}

const IDC_UPDATE: u32 = 101;
const IDC_WEB: u32 = 102;
const IDC_CLOSE: u32 = 103;

// 靜態文字的樣式
const SS_NOPREFIX: u32 = 0x0080;
const SS_PATHELLIPSIS: u32 = 0x8000;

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
        // 標題左邊的標誌、掉下去的標誌
        for (name, f) in [(LOGO_CLASS, logo_proc as WndProcFn), (DROP_CLASS, DefWindowProcW as WndProcFn)] {
            let cls = w(name);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(f),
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
}

type WndProcFn = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub fn open() {
    unsafe {
        let old = hwnd();
        if !old.is_null() {
            SetForegroundWindow(old);
            return;
        }
        let m = crate::app::mpv();
        let ver = m.get_str("mpv-version").unwrap_or_default();
        let ff = m.get_str("ffmpeg-version").unwrap_or_default();
        let lib = m.dll_path.to_string_lossy().into_owned();

        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let girl = mascot::path(mascot::Pose::Bust).is_some();
        // 工作區大小：有看板娘時左邊多一欄
        let (pic, pad) = (s(230), s(24));
        let left = if girl { pad + pic + s(22) } else { pad };
        let (cw, ch) = (left + s(400) + pad, s(318));
        let mut wr = rect(0, 0, cw, ch);
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut wr, style, 0, 0, d);
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("about.title")).as_ptr(), style, 0, 0, wr.right - wr.left, wr.bottom - wr.top, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        WIN.store(win as isize, Ordering::Relaxed);
        let face = crate::theme::font_face(&crate::theme::cur());
        let big = make_font(24, d, face);
        let font = make_font(15, d, face);
        let small = make_font(13, d, face);
        let put = |h: HWND, x: i32, y: i32, w_: i32, h_: i32| {
            MoveWindow(h, x, y, w_, h_, 0);
        };
        let st = |text: &str, f: HFONT, style: u32| create_ctrl(win, "STATIC", text, SS_NOPREFIX | style, 0, 0, f);
        // 底部按鈕列的位置（先算好：琥珀娘要在按鈕列上方的空間裡上下置中）
        let (bw, bh, gap) = (s(118), s(34), s(10));
        let by = ch - bh - s(18);
        if girl {
            // 左右位置固定在左邊界；上下置中在視窗頂端到按鈕列頂端之間
            mascot::view(win, mascot::Pose::Bust, pad, ((by - pic) / 2).max(0), pic, pic);
        }
        let rw = cw - left - pad;
        let mut y = s(20);
        // 標誌（彩蛋：點它會掉下去彈幾下）＋程式名稱
        let lsz = s(34);
        let hinst = GetModuleHandleW(null());
        let icon = LoadImageW(hinst, 1 as _, IMAGE_ICON, lsz, lsz, LR_DEFAULTCOLOR);
        let logo = CreateWindowExW(0, w(LOGO_CLASS).as_ptr(), null(), WS_CHILD | WS_VISIBLE, left, y + s(1), lsz, lsz, win, null_mut(), hinst, null());
        SetPropW(logo, w("ico").as_ptr(), icon);
        put(st(&format!("{} Amber Player", tr("app.name")), big, 0), left + lsz + s(10), y, rw - lsz - s(10), s(36));
        y += s(40);
        put(st(&trf("about.ver", &[env!("CARGO_PKG_VERSION")]), font, 0), left, y, rw, s(24));
        y += s(34);
        for line in [ver, format!("FFmpeg {ff}")] {
            put(st(&line, small, 0x4000), left, y, rw, s(20)); // SS_ENDELLIPSIS
            y += s(22);
        }
        put(st(&format!("libmpv：{lib}"), small, SS_PATHELLIPSIS), left, y, rw, s(20));
        y += s(30);
        put(st(&tr("about.license"), small, 0), left, y, rw, s(20));
        y += s(22);
        put(st(&trf("about.project", &[crate::update::APP_REPO]), small, 0), left, y, rw, s(20));
        y += s(30);
        let note = st(&tr("about.note"), small, 0);
        put(note, left, y, rw, s(40));
        SetPropW(win, w("note").as_ptr(), note as _);
        SetPropW(win, w("logo").as_ptr(), logo as _);
        // 底部按鈕（靠右）：檢查更新｜專案網頁｜關閉
        let mut x = cw - pad - bw * 3 - gap * 2;
        let upd = create_ctrl(win, "BUTTON", &tr("about.update"), WS_TABSTOP | WS_GROUP | 0x0001, 0, IDC_UPDATE, font);
        put(upd, x, by, bw, bh);
        x += bw + gap;
        put(create_ctrl(win, "BUTTON", &tr("about.web"), WS_TABSTOP, 0, IDC_WEB, font), x, by, bw, bh);
        x += bw + gap;
        put(create_ctrl(win, "BUTTON", &tr("about.close"), WS_TABSTOP, 0, IDC_CLOSE, font), x, by, bw, bh);
        // 字型跟著視窗一起釋放
        SetPropW(win, w("f1").as_ptr(), big as _);
        SetPropW(win, w("f2").as_ptr(), font as _);
        SetPropW(win, w("f3").as_ptr(), small as _);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(upd);
    }
}

/// 標題左邊的標誌：畫程式圖示；被點到就通知對話框開始掉落
unsafe extern "system" fn logo_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let b = CreateSolidBrush(crate::skin::pal().bg);
            FillRect(dc, &rc, b);
            DeleteObject(b as _);
            DrawIconEx(dc, 0, 0, GetPropW(h, w("ico").as_ptr()) as HICON, rc.right, rc.bottom, 0, null_mut(), DI_NORMAL);
            EndPaint(h, &ps);
            0
        }
        WM_LBUTTONDOWN => {
            start_drop(GetParent(h), h);
            0
        }
        WM_DESTROY => {
            let ico = RemovePropW(h, w("ico").as_ptr());
            if !ico.is_null() {
                DestroyIcon(ico as HICON);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 彩蛋：標誌掉下去。對話框裡的標誌先藏起來，換成一個一模一樣的小分層視窗來掉（已經在掉就不重來）
unsafe fn start_drop(win: HWND, logo: HWND) {
    if !GetPropW(win, w("drop").as_ptr()).is_null() {
        return;
    }
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(logo, &mut r);
    let size = r.right - r.left;
    let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    let pop = CreateWindowExW(ex, w(DROP_CLASS).as_ptr(), null(), WS_POPUP, r.left, r.top, size, size, win, null_mut(), GetModuleHandleW(null()), null());
    if pop.is_null() {
        return;
    }
    // 圖示畫進 32 位元點陣（帶透明度），整張交給分層視窗
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = size;
    bi.bmiHeader.biHeight = -size;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    let ob = SelectObject(dc, bmp as _);
    DrawIconEx(dc, 0, 0, GetPropW(logo, w("ico").as_ptr()) as HICON, size, size, 0, null_mut(), DI_NORMAL);
    let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 }; // AC_SRC_OVER、AC_SRC_ALPHA
    let (sz, src, dst) = (SIZE { cx: size, cy: size }, POINT { x: 0, y: 0 }, POINT { x: r.left, y: r.top });
    UpdateLayeredWindow(pop, screen, &dst, &sz, dc, &src, 0, &blend, ULW_ALPHA);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
    ReleaseDC(null_mut(), screen);
    ShowWindow(pop, SW_SHOWNOACTIVATE);
    ShowWindow(logo, SW_HIDE);
    SetPropW(win, w("drop").as_ptr(), pop as _);
    SetPropW(win, w("drop_t0").as_ptr(), windows_sys::Win32::System::SystemInformation::GetTickCount64() as usize as HANDLE);
    SetTimer(win, TIMER_DROP, 15, None);
}

/// 掉落動畫的每一格；結束時把小視窗收掉、對話框裡的標誌放回來
unsafe fn drop_tick(win: HWND) {
    let pop = GetPropW(win, w("drop").as_ptr()) as HWND;
    let logo = GetPropW(win, w("logo").as_ptr()) as HWND;
    if pop.is_null() || logo.is_null() {
        KillTimer(win, TIMER_DROP);
        return;
    }
    // 每一格都重新量位置：動畫中途拖動視窗，標誌也會跟著
    let (mut lr, mut cr): (RECT, RECT) = (std::mem::zeroed(), std::mem::zeroed());
    GetWindowRect(logo, &mut lr);
    GetClientRect(win, &mut cr);
    let mut floor = POINT { x: 0, y: cr.bottom };
    ClientToScreen(win, &mut floor);
    let size = lr.bottom - lr.top;
    let drop = (floor.y - sc(6, dpi_of(win)) - size - lr.top).max(0) as f64;
    let t = windows_sys::Win32::System::SystemInformation::GetTickCount64().saturating_sub(GetPropW(win, w("drop_t0").as_ptr()) as u64);
    match drop_offset(t as f64, drop) {
        Some(dy) => {
            SetWindowPos(pop, null_mut(), lr.left, lr.top + dy.round() as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        None => end_drop(win),
    }
}

unsafe fn end_drop(win: HWND) {
    KillTimer(win, TIMER_DROP);
    let pop = RemovePropW(win, w("drop").as_ptr()) as HWND;
    RemovePropW(win, w("drop_t0").as_ptr());
    if !pop.is_null() {
        DestroyWindow(pop);
    }
    let logo = GetPropW(win, w("logo").as_ptr()) as HWND;
    if !logo.is_null() {
        ShowWindow(logo, SW_SHOW);
    }
}

unsafe fn close(h: HWND) {
    end_drop(h);
    RemovePropW(h, w("note").as_ptr());
    RemovePropW(h, w("logo").as_ptr());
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
        WM_TIMER if wp == TIMER_DROP => {
            drop_tick(h);
            0
        }
        WM_COMMAND => {
            match (wp & 0xffff) as u32 {
                // 彩蛋：琥珀娘被點到，下面那段說明換成她說的話
                mascot::VIEW_ID => {
                    let note = GetPropW(h, w("note").as_ptr()) as HWND;
                    let text = match mascot::bust_step(mascot::clicks_of(lp as HWND)).1 {
                        Some(key) => trf("about.says", &[&tr("mascot.name"), &tr(key)]),
                        None => tr("about.note"),
                    };
                    SetWindowTextW(note, w(&text).as_ptr());
                }
                IDC_UPDATE => {
                    // 所有更新都集中在「檢查更新」視窗
                    close(h);
                    crate::update::open();
                }
                IDC_WEB => shell_open(&format!("https://github.com/{}", crate::update::APP_REPO), None),
                // 2＝IDCANCEL（Esc）
                IDC_CLOSE | 2 => close(h),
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

#[cfg(test)]
mod tests {
    use super::drop_offset;

    #[test]
    fn logo_falls_bounces_three_times_and_returns() {
        let d = 200.0;
        // 一開始在原位，越掉越快，380 毫秒落地
        assert_eq!(drop_offset(0.0, d), Some(0.0));
        assert!(drop_offset(190.0, d).unwrap() < d / 2.0);
        assert!((drop_offset(379.9, d).unwrap() - d).abs() < 1.0);
        // 第一下彈到四分之一高（彈跳時間的正中間），第二下十六分之一
        assert!((drop_offset(380.0 + 190.0, d).unwrap() - (d - d / 4.0)).abs() < 1e-6);
        assert!((drop_offset(380.0 + 380.0 + 95.0, d).unwrap() - (d - d / 16.0)).abs() < 1e-6);
        // 彈完停在地板上
        let landed = 380.0 + 380.0 + 190.0 + 95.0;
        assert_eq!(drop_offset(landed + 10.0, d), Some(d));
        // 回到原位，然後結束
        let back = drop_offset(landed + 450.0 + 319.0, d).unwrap();
        assert!(back < 1.0, "{back}");
        assert_eq!(drop_offset(landed + 450.0 + 320.0, d), None);
        // 從頭到尾都在原位和地板之間
        let mut t = 0.0;
        while let Some(y) = drop_offset(t, d) {
            assert!((0.0..=d + 1e-9).contains(&y), "t={t} y={y}");
            t += 7.0;
        }
        // 視窗太矮、沒有地方掉：原地不動，照樣會結束
        assert_eq!(drop_offset(100.0, 0.0), Some(0.0));
    }
}
