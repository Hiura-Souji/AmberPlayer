//! 子選單「瞄準」保護：滑鼠從母選單的項目斜著移向已經打開的子選單時，途中會經過母選單的其他項目，
//! 系統選單一碰到別的項目就會把子選單換掉（Windows 的「選單顯示延遲」調得越短越容易發生），
//! 本來要點的項目就不見了。
//!
//! 做法和網頁選單常見的 menu-aim 一樣：用「選單最後知道的滑鼠位置」和子選單靠近母選單那一邊的上下兩個角
//! 圍成一個三角形，滑鼠在三角形裡面、而且確實往子選單那一側前進，就代表正要移進子選單，
//! 這段期間的滑鼠移動不交給選單，子選單就不會被換掉。停下來超過 0.3 秒，或離開三角形，就恢復正常
//! （停在另一個項目上不動，0.3 秒後照樣會切換過去）。
//!
//! 在選單自己的訊息迴圈裡用 WH_MSGFILTER（MSGF_MENU）攔 WM_MOUSEMOVE；點擊、鍵盤完全不受影響。
//!
//! 另外順便替每個選單視窗的外框上色（outline_open_menus）：子選單放不下、疊在母選單上面時，
//! 深色選單彼此的邊界幾乎看不出來，一堆項目像是連在一起；外框改成主題的強調色就分得清楚。

use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 停住不動多久之後，讓選單看到滑鼠真正的位置（毫秒）
const PAUSE_MS: u64 = 300;
/// 連續保護最久多久（毫秒）：再怎麼慢慢移也不會一直卡著
const MAX_MS: u64 = 2000;

#[derive(Default)]
struct St {
    hook: isize,
    /// 巢狀呼叫（選單裡再開選單）的層數
    depth: u32,
    /// 目前開著的選單視窗，由外到內
    menus: Vec<isize>,
    /// 選單最後知道的滑鼠位置（螢幕座標）
    anchor: (i32, i32),
    /// 這一段保護從什麼時候開始（0＝沒有在保護）
    streak: u64,
    last_swallow: u64,
    /// 最後一則被攔下的滑鼠移動，停住之後原樣補送
    last: Option<(isize, usize, isize)>,
    /// 下一則滑鼠移動是補送的，直接放行
    flush: bool,
    timer: usize,
    /// 已經上過外框顏色的選單視窗
    outlined: Vec<isize>,
}

thread_local! {
    static ST: RefCell<St> = RefCell::new(St::default());
}

/// 顯示彈出選單之前呼叫
pub unsafe fn begin() {
    ST.with(|c| {
        let mut s = c.borrow_mut();
        s.depth += 1;
        if s.depth == 1 {
            *s = St { depth: 1, ..St::default() };
            s.hook = SetWindowsHookExW(WH_MSGFILTER, Some(filter), null_mut(), GetCurrentThreadId()) as isize;
        }
    });
}

/// 選單關閉之後呼叫
pub unsafe fn end() {
    ST.with(|c| {
        let mut s = c.borrow_mut();
        s.depth = s.depth.saturating_sub(1);
        if s.depth == 0 {
            if s.hook != 0 {
                UnhookWindowsHookEx(s.hook as HHOOK);
            }
            if s.timer != 0 {
                KillTimer(null_mut(), s.timer);
            }
            *s = St::default();
        }
    });
}

unsafe extern "system" fn filter(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == MSGF_MENU as i32 && lp != 0 {
        // 剛打開的（子）選單如果被工作列蓋到，馬上搬回工作區裡
        keep_menus_in_work_area();
        let msg = &*(lp as *const MSG);
        if msg.message == WM_MOUSEMOVE && swallow(msg) {
            // 傳回非 0：選單不處理這則訊息
            return 1;
        }
    }
    CallNextHookEx(null_mut(), code, wp, lp)
}

/// 這個執行緒目前看得到的選單視窗（由上層到下層）
unsafe fn menu_windows() -> Vec<isize> {
    unsafe extern "system" fn each(w: HWND, lp: LPARAM) -> windows_sys::core::BOOL {
        if IsWindowVisible(w) != 0 {
            let mut buf = [0u16; 16];
            let k = GetClassNameW(w, buf.as_mut_ptr(), buf.len() as i32);
            if k > 0 && String::from_utf16_lossy(&buf[..k as usize]) == "#32768" {
                (*(lp as *mut Vec<isize>)).push(w as isize);
            }
        }
        1
    }
    let mut v: Vec<isize> = Vec::new();
    EnumThreadWindows(GetCurrentThreadId(), Some(each), &mut v as *mut Vec<isize> as LPARAM);
    v
}

unsafe fn rect_of(w: isize) -> RECT {
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(w as HWND, &mut r);
    r
}

/// 選單視窗要搬到哪裡才不會被工作列蓋到（r＝選單視窗、work＝那個螢幕的工作區）；不用搬回傳 None。
/// 選單放不下時 Windows 是貼齊「螢幕」邊緣、不是貼齊工作區，而 Windows 11 的工作列永遠蓋在選單上面，
/// 所以很長的子選單（例如最近播放）最下面幾項會被工作列蓋住。比工作區還高（寬）的貼齊上（左）緣
pub fn fit_work_area(r: &RECT, work: &RECT) -> Option<(i32, i32)> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (mut x, mut y) = (r.left, r.top);
    if r.bottom > work.bottom {
        y = work.bottom - h;
    }
    if y < work.top {
        y = work.top;
    }
    if r.right > work.right {
        x = work.right - w;
    }
    if x < work.left {
        x = work.left;
    }
    ((x, y) != (r.left, r.top)).then_some((x, y))
}

/// 開著的選單視窗（含子選單）超出工作區的搬回來。選單開著的期間定時呼叫，選單收到訊息時也會呼叫
pub unsafe fn keep_menus_in_work_area() {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO};
    for m in menu_windows() {
        let r = rect_of(m);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        // 2＝MONITOR_DEFAULTTONEAREST
        if GetMonitorInfoW(MonitorFromWindow(m as HWND, 2), &mut mi) == 0 {
            continue;
        }
        if let Some((x, y)) = fit_work_area(&r, &mi.rcWork) {
            SetWindowPos(m as HWND, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }
}

/// 選單視窗的外框改成主題的強調色。選單開著的期間定時呼叫（新開的子選單也要上色）。
/// 用的是 Windows 11 的視窗外框顏色屬性；Windows 10 沒有這個屬性，呼叫會失敗、維持原樣
pub unsafe fn outline_open_menus() {
    let cur = menu_windows();
    ST.with(|c| {
        if let Ok(mut s) = c.try_borrow_mut() {
            outline(&mut s, &cur);
        }
    });
}

unsafe fn outline(s: &mut St, cur: &[isize]) {
    s.outlined.retain(|m| cur.contains(m));
    for m in cur {
        if !s.outlined.contains(m) {
            s.outlined.push(*m);
            let t = crate::theme::cur();
            let color: u32 = crate::gfx::mix(t.panel_bg, t.accent, 0.85);
            // 34＝DWMWA_BORDER_COLOR
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(*m as HWND, 34, &color as *const _ as *const _, 4);
        }
    }
}

/// 這則滑鼠移動要不要攔下來
unsafe fn swallow(msg: &MSG) -> bool {
    let now = GetTickCount64();
    let cur = menu_windows();
    ST.with(|c| {
        let Ok(mut s) = c.try_borrow_mut() else { return false };
        outline(&mut s, &cur);
        // 整理選單清單：關掉的移除；新出現的接在後面（比較上層的是比較內層的子選單，所以由下往上加）
        s.menus.retain(|m| cur.contains(m));
        for m in cur.iter().rev() {
            if !s.menus.contains(m) {
                s.menus.push(*m);
            }
        }
        let pt = (msg.pt.x, msg.pt.y);
        if s.flush {
            s.flush = false;
            return pass(&mut s, pt);
        }
        let inside = |w: isize| {
            let r = rect_of(w);
            pt.0 >= r.left && pt.0 < r.right && pt.1 >= r.top && pt.1 < r.bottom
        };
        // 滑鼠在哪一層選單上（內層優先）
        let Some(ui) = (0..s.menus.len()).rev().find(|&i| inside(s.menus[i])) else {
            return pass(&mut s, pt);
        };
        // 已經在最內層：沒有要保護的子選單
        let Some(&child) = s.menus.get(ui + 1) else {
            return pass(&mut s, pt);
        };
        // 停住過，或保護太久：讓選單跟上
        if s.streak != 0 && (now.saturating_sub(s.last_swallow) > PAUSE_MS || now.saturating_sub(s.streak) > MAX_MS) {
            return pass(&mut s, pt);
        }
        let (cr, ur) = (rect_of(child), rect_of(s.menus[ui]));
        let on_right = cr.left + cr.right >= ur.left + ur.right;
        if aiming(s.anchor, pt, &cr, on_right, GetSystemMetrics(SM_CYMENU).max(8)) {
            if s.streak == 0 {
                s.streak = now;
            }
            s.last_swallow = now;
            s.last = Some((msg.hwnd as isize, msg.wParam, msg.lParam));
            if s.timer != 0 {
                KillTimer(null_mut(), s.timer);
            }
            s.timer = SetTimer(null_mut(), 0, PAUSE_MS as u32, Some(on_pause));
            return true;
        }
        pass(&mut s, pt)
    })
}

/// 放行：選單會看到這個位置，下一次從這裡起算
unsafe fn pass(s: &mut St, pt: (i32, i32)) -> bool {
    s.anchor = pt;
    s.streak = 0;
    s.last = None;
    if s.timer != 0 {
        KillTimer(null_mut(), s.timer);
        s.timer = 0;
    }
    false
}

/// 滑鼠停住了：把最後一則被攔下的移動原樣補送，選單就會選到滑鼠底下的項目
unsafe extern "system" fn on_pause(_: HWND, _: u32, id: usize, _: u32) {
    KillTimer(null_mut(), id);
    ST.with(|c| {
        let Ok(mut s) = c.try_borrow_mut() else { return };
        if s.timer == id {
            s.timer = 0;
        }
        if s.streak != 0 {
            if let Some((h, wp, lp)) = s.last.take() {
                s.flush = true;
                PostMessageW(h as HWND, WM_MOUSEMOVE, wp, lp);
            }
        }
    });
}

/// 從 anchor 移到 pt，是不是正朝著子選單（child）前進。
/// on_right＝子選單在母選單右邊；pad＝上下多留的寬容範圍（像素）
fn aiming(anchor: (i32, i32), pt: (i32, i32), child: &RECT, on_right: bool, pad: i32) -> bool {
    // 靠近母選單的那一邊
    let edge = if on_right { child.left } else { child.right };
    // 一定要往子選單那一側前進；垂直移動、往回移動都不算
    let forward = if on_right { pt.0 > anchor.0 && anchor.0 < edge } else { pt.0 < anchor.0 && anchor.0 > edge };
    if !forward {
        return false;
    }
    in_triangle(pt, anchor, (edge, child.top - pad), (edge, child.bottom + pad))
}

fn in_triangle(p: (i32, i32), a: (i32, i32), b: (i32, i32), c: (i32, i32)) -> bool {
    let cross = |o: (i32, i32), u: (i32, i32), v: (i32, i32)| (u.0 - o.0) as i64 * (v.1 - o.1) as i64 - (u.1 - o.1) as i64 * (v.0 - o.0) as i64;
    let (d1, d2, d3) = (cross(a, b, p), cross(b, c, p), cross(c, a, p));
    let neg = d1 < 0 || d2 < 0 || d3 < 0;
    let pos = d1 > 0 || d2 > 0 || d3 > 0;
    !(neg && pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_covered_by_the_taskbar_move_back_into_the_work_area() {
        let r = |l, t, rt, b| RECT { left: l, top: t, right: rt, bottom: b };
        // 2560×1440 的螢幕，工作列在下面占 72 像素
        let work = r(0, 0, 2560, 1368);
        // 貼齊螢幕底部的長子選單：往上搬 72，左右不動
        assert_eq!(fit_work_area(&r(20, 660, 1160, 1440), &work), Some((20, 588)));
        // 本來就在工作區裡：不動
        assert_eq!(fit_work_area(&r(900, 300, 1200, 900), &work), None);
        assert_eq!(fit_work_area(&r(900, 968, 1200, 1368), &work), None);
        // 比工作區還高：貼齊上緣（下面放不下的沒辦法）
        assert_eq!(fit_work_area(&r(20, 10, 320, 1440), &work), Some((20, 0)));
        // 已經貼齊上緣了：不動
        assert_eq!(fit_work_area(&r(20, 0, 320, 1440), &work), None);
        // 工作列在上面（Windows 10 可以放上面）：選單往下搬
        let top_bar = r(0, 72, 2560, 1440);
        assert_eq!(fit_work_area(&r(100, 0, 400, 500), &top_bar), Some((100, 72)));
        // 工作列在右邊：往左搬
        let right_bar = r(0, 0, 2460, 1440);
        assert_eq!(fit_work_area(&r(2300, 100, 2560, 400), &right_bar), Some((2200, 100)));
        // 第二個螢幕（座標是負的）
        let second = r(-1920, 0, 0, 1040);
        assert_eq!(fit_work_area(&r(-500, 700, -200, 1080), &second), Some((-500, 660)));
    }

    fn child() -> RECT {
        // 子選單在右邊：左緣 x=300，上下 100～500
        RECT { left: 300, top: 100, right: 560, bottom: 500 }
    }

    #[test]
    fn diagonal_move_towards_the_submenu_is_protected() {
        // 母選單的項目在 (150, 120)，斜著往右下移向子選單下半部
        assert!(aiming((150, 120), (200, 220), &child(), true, 20));
        assert!(aiming((150, 120), (280, 400), &child(), true, 20));
        // 往右上（子選單上緣附近）也算
        assert!(aiming((150, 300), (250, 180), &child(), true, 20));
    }

    #[test]
    fn moving_along_the_parent_menu_is_not_protected() {
        // 垂直往下：要換到母選單的下一個項目
        assert!(!aiming((150, 120), (150, 160), &child(), true, 20));
        // 往回（離開子選單的方向）
        assert!(!aiming((150, 120), (100, 160), &child(), true, 20));
        // 幾乎垂直、只偏右一點點但往下很多：超出三角形
        assert!(!aiming((150, 120), (152, 420), &child(), true, 20));
        // 往右但跑到子選單範圍之外很遠的上方
        assert!(!aiming((150, 300), (200, 20), &child(), true, 20));
    }

    #[test]
    fn submenu_on_the_left_side_works_too() {
        // 子選單在左邊：右緣 x=260
        let c = RECT { left: 0, top: 100, right: 260, bottom: 500 };
        assert!(aiming((400, 120), (340, 240), &c, false, 20));
        assert!(!aiming((400, 120), (400, 200), &c, false, 20));
        assert!(!aiming((400, 120), (450, 200), &c, false, 20));
    }
}
