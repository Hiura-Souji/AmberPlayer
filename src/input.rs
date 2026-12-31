//! 把鍵盤、滑鼠送進 mpv。
//! 用 --wid 嵌入時 mpv 會把自己的視窗設成停用（EnableWindow FALSE），所有輸入都落在琥珀影音的視窗，
//! 必須自己轉成 mpv 的按鍵名稱（keypress／keydown／keyup／mouse），input.conf 和 uosc 才會動作。
//! 視窗拖曳：mpv 判斷可以拖曳時（沒有落在 uosc 等腳本的區域）會對自己的視窗送 WM_NCLBUTTONDOWN／HTCAPTION，
//! 這裡把 mpv 的視窗子類別化，攔下來改成拖曳琥珀影音主視窗。

use crate::app::{self, hmain, hvideo, mpv};
use crate::util::{dpi_of, fmt_time, sc};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DRAG: u32 = WM_APP + 30;

thread_local! {
    static LAST_POS: Cell<(i32, i32)> = const { Cell::new((i32::MIN, i32::MIN)) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
    static WHEEL_ACC: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static HIGH_SURROGATE: Cell<u16> = const { Cell::new(0) };
    static CURSOR_HIDDEN: Cell<bool> = const { Cell::new(false) };
    static LAST_MOVE: Cell<u32> = const { Cell::new(0) };
    static GEST: Cell<Gest> = const { Cell::new(Gest { active: false, x0: 0, y0: 0, kind: 0, base: 0.0, target: 0.0, lx: 0, ly: 0 }) };
}

/// 滑鼠手勢：左鍵拖曳（全螢幕時）水平＝快轉、垂直＝音量；360° 模式時拖曳轉動視角
#[derive(Clone, Copy)]
struct Gest {
    active: bool,
    x0: i32,
    y0: i32,
    /// 0＝還沒決定、1＝快轉、2＝音量、3＝VR 視角
    kind: u8,
    base: f64,
    target: f64,
    lx: i32,
    ly: i32,
}

pub fn gestures_on() -> bool {
    crate::appcfg::ext_on("gestures", true)
}

/// 全螢幕或有標題列的視窗（可以用標題列拖曳）時啟用手勢；無邊框視窗左鍵拖曳仍是移動視窗
fn gesture_allowed() -> bool {
    // 光碟選單開著時滑鼠是用來點選單的
    if crate::disc::menu_active() {
        return false;
    }
    crate::feats::vr_active() || (gestures_on() && (app::is_fullscreen() || (!app::is_borderless() && !app::is_mini())))
}

/// 正在進行手勢（拖曳視窗要讓開）
pub fn gesture_busy() -> bool {
    let g = GEST.with(|g| g.get());
    g.active && (g.kind != 0 || crate::feats::vr_active())
}

fn video_size() -> (f64, f64) {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe {
        GetClientRect(hvideo(), &mut rc);
    }
    ((rc.right - rc.left).max(1) as f64, (rc.bottom - rc.top).max(1) as f64)
}

fn gesture_move(x: i32, y: i32) -> bool {
    let mut g = GEST.with(|g| g.get());
    if !g.active || !down(VK_LBUTTON) {
        return false;
    }
    let (w, h) = video_size();
    let (dx, dy) = (x - g.x0, y - g.y0);
    let th = sc(24, dpi_of(hvideo()));
    let m = mpv();
    if g.kind == 0 {
        if crate::feats::vr_active() {
            g.kind = 3;
            g.lx = g.x0;
            g.ly = g.y0;
        } else if dx.abs() > th && dx.abs() > dy.abs() * 2 {
            g.kind = 1;
            g.base = m.get_f64("time-pos").unwrap_or(0.0);
        } else if dy.abs() > th && dy.abs() > dx.abs() * 2 {
            g.kind = 2;
            g.base = m.get_f64("volume").unwrap_or(100.0);
        }
    }
    match g.kind {
        1 => {
            let dur = m.get_f64("duration").unwrap_or(0.0);
            // 整個畫面寬度＝影片長度的 1/4（最少 2 分鐘、最多 10 分鐘）
            let span = (dur / 4.0).clamp(120.0, 600.0);
            g.target = (g.base + dx as f64 / w * span).clamp(0.0, dur.max(0.0));
            let d = g.target - g.base;
            m.cmd(&["show-text", &format!("{}  ({}{:.0}s)", fmt_time(g.target), if d >= 0.0 { "+" } else { "−" }, d.abs()), "1000"]);
        }
        2 => {
            let v = (g.base - dy as f64 / h * 100.0).clamp(0.0, 130.0).round();
            m.cmd(&["osd-msg-bar", "set", "volume", &format!("{v}")]);
        }
        3 => {
            crate::feats::vr_drag((x - g.lx) as f64 / w, (y - g.ly) as f64 / h);
            g.lx = x;
            g.ly = y;
        }
        _ => {}
    }
    GEST.with(|c| c.set(g));
    g.kind != 0
}

/// 雙擊畫面左右兩側：倒退／前進 10 秒（回傳 true 表示已處理）
pub fn side_double_click(x: i32) -> bool {
    if !gestures_on() || crate::feats::vr_active() {
        return false;
    }
    let (w, _) = video_size();
    let f = x as f64 / w;
    let step = crate::appcfg::ext("dbl_seek", "10");
    if f < 0.3 {
        mpv().cmd(&["osd-msg-bar", "seek", &format!("-{step}")]);
        true
    } else if f > 0.7 {
        mpv().cmd(&["osd-msg-bar", "seek", &step]);
        true
    } else {
        false
    }
}

fn down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk as i32) < 0 }
}

/// 修飾鍵前綴；with_shift=false 用在一般字元（大小寫已表示 Shift）
fn mods(with_shift: bool) -> String {
    let mut s = String::new();
    let altgr = down(VK_RMENU) && down(VK_LCONTROL);
    if with_shift && down(VK_SHIFT) {
        s.push_str("Shift+");
    }
    if down(VK_CONTROL) && !altgr {
        s.push_str("Ctrl+");
    }
    if down(VK_MENU) && !altgr {
        s.push_str("Alt+");
    }
    if down(VK_LWIN) || down(VK_RWIN) {
        s.push_str("Meta+");
    }
    s
}

// ───────────── 長按 → 暫時加速（B 站／YouTube 的習慣） ─────────────
// 短按照樣快轉（放開時才快轉）；按住超過 0.35 秒改成加速播放，放開恢復原速。

thread_local! {
    /// 0＝沒按、1＝按下等待判斷、2＝加速中
    static HOLD: Cell<u8> = const { Cell::new(0) };
    static HOLD_T: Cell<u32> = const { Cell::new(0) };
    static HOLD_OLD: Cell<f64> = const { Cell::new(1.0) };
}

pub fn hold_on() -> bool {
    crate::appcfg::ext_on("hold_speed_on", true)
}

pub fn toggle_hold() {
    crate::appcfg::set_ext("hold_speed_on", if hold_on() { "no" } else { "yes" });
}

fn hold_target() -> f64 {
    let v = crate::appcfg::ext("hold_speed", "2").parse::<f64>().unwrap_or(2.0).clamp(1.25, 4.0);
    // 動畫瘋等受保護的串流：不超過官方允許的 2 倍
    if crate::media::protected() {
        v.min(2.0)
    } else {
        v
    }
}

fn hold_stop() {
    if HOLD.with(|h| h.replace(0)) == 2 {
        let m = mpv();
        m.cmd(&["set", "speed", &format!("{}", HOLD_OLD.with(|o| o.get()))]);
        m.cmd(&["show-text", "", "1"]);
    }
}

pub fn hold_reset() {
    hold_stop();
}

/// 回傳 true 表示已處理（不要再送給 mpv）
fn hold_key(msg: &MSG, vk: u16) -> bool {
    // 光碟選單開著時方向鍵是用來移動選單的，不做長按加速
    if vk != VK_RIGHT || !hold_on() || !mods(true).is_empty() || crate::disc::menu_active() {
        return false;
    }
    let m = mpv();
    if m.get_bool("idle-active") || m.get_bool("pause") {
        return false;
    }
    let repeat = (msg.lParam >> 30) & 1 != 0;
    let now = unsafe { GetTickCount() };
    match HOLD.with(|h| h.get()) {
        // 剛按下：先不快轉，等放開或按住
        0 | 2 if !repeat => {
            hold_stop();
            HOLD.with(|h| h.set(1));
            HOLD_T.with(|t| t.set(now));
            true
        }
        1 => {
            if now.wrapping_sub(HOLD_T.with(|t| t.get())) >= 350 {
                HOLD_OLD.with(|o| o.set(m.get_f64("speed").unwrap_or(1.0)));
                let sp = hold_target();
                m.cmd(&["set", "speed", &format!("{sp}")]);
                m.cmd(&["show-text", &crate::lang::trf("hold.on", &[&format!("{sp}")]), "600000"]);
                HOLD.with(|h| h.set(2));
            }
            true
        }
        2 => true,
        _ => false,
    }
}

/// 放開 →：短按就照原本的快轉；加速中就恢復原速
fn hold_key_up(vk: u16) -> bool {
    if vk != VK_RIGHT {
        return false;
    }
    match HOLD.with(|h| h.get()) {
        1 => {
            HOLD.with(|h| h.set(0));
            send_key("keypress", "RIGHT");
            true
        }
        2 => {
            hold_stop();
            true
        }
        _ => false,
    }
}

/// 第一次播放影片時提示一次 F1 搜尋與長按加速
pub fn first_tip() {
    if crate::appcfg::ext_on("tip_shown", false) {
        return;
    }
    crate::appcfg::set_ext("tip_shown", "yes");
    mpv().cmd(&["show-text", &crate::lang::tr("tip.first"), "6000"]);
}

fn send_key(cmd: &str, name: &str) {
    mpv().cmd(&[cmd, name]);
}

/// 有名稱的特殊鍵（mpv 的 keycodes）
fn vk_name(vk: u16, extended: bool) -> Option<String> {
    let s = match vk {
        VK_SPACE => "SPACE",
        VK_RETURN if extended => "KP_ENTER",
        VK_RETURN => "ENTER",
        VK_ESCAPE => "ESC",
        VK_BACK => "BS",
        VK_TAB => "TAB",
        VK_INSERT if !extended => "KP_INS",
        VK_INSERT => "INS",
        VK_DELETE if !extended => "KP_DEL",
        VK_DELETE => "DEL",
        VK_HOME if !extended => "KP_HOME",
        VK_HOME => "HOME",
        VK_END if !extended => "KP_END",
        VK_END => "END",
        VK_PRIOR if !extended => "KP_PGUP",
        VK_PRIOR => "PGUP",
        VK_NEXT if !extended => "KP_PGDWN",
        VK_NEXT => "PGDWN",
        VK_LEFT if !extended => "KP_LEFT",
        VK_LEFT => "LEFT",
        VK_RIGHT if !extended => "KP_RIGHT",
        VK_RIGHT => "RIGHT",
        VK_UP if !extended => "KP_UP",
        VK_UP => "UP",
        VK_DOWN if !extended => "KP_DOWN",
        VK_DOWN => "DOWN",
        VK_CLEAR => "KP_BEGIN",
        VK_NUMPAD0..=VK_NUMPAD9 => return Some(format!("KP{}", vk - VK_NUMPAD0)),
        VK_DECIMAL => "KP_DEC",
        VK_F1..=VK_F24 => return Some(format!("F{}", vk - VK_F1 + 1)),
        VK_PAUSE => "PAUSE",
        VK_PRINT | VK_SNAPSHOT => "PRINT",
        VK_MEDIA_PLAY_PAUSE => "PLAYPAUSE",
        VK_MEDIA_STOP => "STOP",
        VK_MEDIA_NEXT_TRACK => "NEXT",
        VK_MEDIA_PREV_TRACK => "PREV",
        VK_BROWSER_BACK => "GO_BACK",
        VK_BROWSER_FORWARD => "GO_FORWARD",
        VK_APPS => "MENU",
        _ => return None,
    };
    Some(s.to_string())
}

fn char_name(c: char) -> String {
    match c {
        ' ' => "SPACE".into(),
        '#' => "SHARP".into(),
        _ => c.to_string(),
    }
}

/// 不含 Ctrl／Alt 時這個鍵會打出的字元（Ctrl+O → 'o'；Ctrl+Shift+O → 'O'）
fn char_of(vk: u16, scan: u32) -> Option<char> {
    let mut state = [0u8; 256];
    if down(VK_SHIFT) {
        state[VK_SHIFT as usize] = 0x80;
    }
    if unsafe { GetKeyState(VK_CAPITAL as i32) } & 1 != 0 {
        state[VK_CAPITAL as usize] = 1;
    }
    let mut buf = [0u16; 8];
    // flags 4：不改變鍵盤狀態（避免吃掉 dead key）
    let n = unsafe { ToUnicode(vk as u32, scan, state.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, 4) };
    if n <= 0 {
        return None;
    }
    char::decode_utf16(buf[..n as usize].iter().copied()).next()?.ok().filter(|c| !c.is_control())
}

/// 是否是要交給 mpv 的視窗（主視窗、影片區、控制列；播放清單和對話框自己處理）
pub fn is_player_window(h: HWND) -> bool {
    let main = hmain();
    let pl = crate::playlist::hwnd();
    let bar = app::hbar();
    let side = crate::side::hwnd();
    let in_win = |w: HWND| !w.is_null() && (h == w || unsafe { IsChild(w, h) } != 0);
    unsafe { h == main || in_win(bar) || in_win(side) || (IsChild(main, h) != 0 && h != pl && (pl.is_null() || IsChild(pl, h) == 0)) }
}

/// 訊息迴圈呼叫：處理掉就回傳 true（不要再 Translate／Dispatch）
pub fn pre_translate(msg: &MSG) -> bool {
    // 焦點在播放清單上：清單自己的鍵（上下、Enter、Delete、F3、F6、Ctrl+F）留給它，
    // 其餘照樣是播放器的快速鍵。以前整個不轉，F1 搜尋功能、空白鍵暫停在點過清單以後都沒反應
    let in_list = crate::playlist::owns(msg.hwnd);
    if !(in_list || is_player_window(msg.hwnd)) || app::mpv_ready().is_none() {
        return false;
    }
    if in_list && crate::playlist::takes_key(msg) {
        return false;
    }
    match msg.message {
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = msg.wParam as u16;
            let extended = (msg.lParam >> 24) & 1 != 0;
            if matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU) {
                return msg.message == WM_SYSKEYDOWN; // 單按 Alt 不要觸發系統選單
            }
            // Alt+F4 照 Windows 慣例關閉視窗
            if vk == VK_F4 && down(VK_MENU) {
                return false;
            }
            // 音量鍵交給系統
            if matches!(vk, VK_VOLUME_UP | VK_VOLUME_DOWN | VK_VOLUME_MUTE) {
                return false;
            }
            if hold_key(msg, vk) {
                return true;
            }
            if let Some(name) = vk_name(vk, extended) {
                send_key("keypress", &format!("{}{name}", mods(true)));
                return true;
            }
            let ctrl_alt = (down(VK_CONTROL) || down(VK_MENU) || down(VK_LWIN) || down(VK_RWIN)) && !(down(VK_RMENU) && down(VK_LCONTROL));
            if ctrl_alt {
                let scan = ((msg.lParam >> 16) & 0xff) as u32;
                if let Some(c) = char_of(vk, scan) {
                    send_key("keypress", &format!("{}{}", mods(false), char_name(c)));
                    return true;
                }
            }
            false // 一般字元：TranslateMessage 產生 WM_CHAR 再送
        }
        WM_CHAR | WM_SYSCHAR => {
            let u = msg.wParam as u16;
            if (0xD800..0xDC00).contains(&u) {
                HIGH_SURROGATE.with(|h| h.set(u));
                return true;
            }
            let c = if (0xDC00..0xE000).contains(&u) {
                let hi = HIGH_SURROGATE.with(|h| h.replace(0));
                char::decode_utf16([hi, u]).next().and_then(|r| r.ok())
            } else {
                char::from_u32(u as u32)
            };
            if let Some(c) = c.filter(|c| !c.is_control()) {
                send_key("keypress", &format!("{}{}", mods(false), char_name(c)));
            }
            true
        }
        WM_KEYUP | WM_SYSKEYUP => hold_key_up(msg.wParam as u16) || msg.wParam as u16 == VK_MENU || msg.wParam as u16 == VK_F10,
        _ => false,
    }
}

// ───────────── 滑鼠 ─────────────

fn mouse_mods() -> String {
    mods(true)
}

pub fn mouse_move(x: i32, y: i32) {
    let moved = LAST_POS.with(|p| p.replace((x, y)) != (x, y));
    if !moved {
        return;
    }
    LAST_MOVE.with(|t| t.set(unsafe { GetTickCount() }));
    if gesture_move(x, y) {
        return;
    }
    if CURSOR_HIDDEN.with(|c| c.replace(false)) {
        unsafe {
            SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_ARROW));
        }
    }
    if !TRACKING.with(|t| t.replace(true)) {
        let mut tme = windows_sys::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hvideo(),
            dwHoverTime: 0,
        };
        unsafe {
            TrackMouseEvent(&mut tme);
        }
    }
    mpv().cmd(&["mouse", &x.to_string(), &y.to_string()]);
}

pub fn note_move() {
    LAST_MOVE.with(|t| t.set(unsafe { GetTickCount() }));
}

pub fn mouse_leave() {
    TRACKING.with(|t| t.set(false));
    LAST_POS.with(|p| p.set((i32::MIN, i32::MIN)));
    send_key("keypress", "MOUSE_LEAVE");
}

pub fn button(name: &str, pressed: bool, x: i32, y: i32) {
    if name == "MBTN_LEFT" {
        if pressed && gesture_allowed() {
            GEST.with(|g| g.set(Gest { active: true, x0: x, y0: y, kind: 0, base: 0.0, target: 0.0, lx: x, ly: y }));
        } else if !pressed {
            let g = GEST.with(|g| g.replace(Gest { active: false, x0: 0, y0: 0, kind: 0, base: 0.0, target: 0.0, lx: 0, ly: 0 }));
            if g.active && g.kind == 1 {
                mpv().cmd(&["osd-msg-bar", "seek", &format!("{:.2}", g.target), "absolute"]);
            }
        }
    }
    unsafe {
        if pressed {
            SetFocus(hvideo());
            SetCapture(hvideo());
        } else if !(down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON)) {
            ReleaseCapture();
        }
    }
    mpv().cmd(&["mouse", &x.to_string(), &y.to_string()]);
    send_key(if pressed { "keydown" } else { "keyup" }, &format!("{}{name}", mouse_mods()));
}

/// 滾輪：累積到 120 才送一次（高解析度滾輪）
pub fn wheel(delta: i32, horizontal: bool) {
    if crate::feats::vr_active() && !horizontal {
        crate::feats::vr_zoom(delta.signum());
        return;
    }
    let n = WHEEL_ACC.with(|a| {
        let (mut v, mut h) = a.get();
        let acc = if horizontal { &mut h } else { &mut v };
        *acc += delta;
        let n = *acc / 120;
        *acc -= n * 120;
        a.set((v, h));
        n
    });
    if !horizontal && n != 0 && crate::more::on_wheel(n) {
        return;
    }
    let name = match (horizontal, n > 0) {
        (false, true) => "WHEEL_UP",
        (false, false) => "WHEEL_DOWN",
        (true, true) => "WHEEL_RIGHT",
        (true, false) => "WHEEL_LEFT",
    };
    for _ in 0..n.unsigned_abs().min(10) {
        send_key("keypress", &format!("{}{name}", mouse_mods()));
    }
}

// ───────────── 游標自動隱藏（mpv 的視窗停用了，cursor-autohide 要自己做） ─────────────

/// WM_SETCURSOR：回傳 true 表示已處理
pub fn set_cursor() -> bool {
    if CURSOR_HIDDEN.with(|c| c.get()) {
        unsafe {
            SetCursor(std::ptr::null_mut());
        }
        return true;
    }
    false
}

/// 計時器呼叫（每 250ms）
pub fn cursor_tick(idle: bool, fullscreen: bool) {
    if idle || CURSOR_HIDDEN.with(|c| c.get()) {
        return;
    }
    let ms = match mpv().get_str("cursor-autohide").as_deref() {
        Some("no") => return,
        Some("always") => 0,
        Some(v) => v.parse::<u32>().unwrap_or(1000),
        None => 1000,
    };
    if mpv().get_bool("cursor-autohide-fs-only") && !fullscreen {
        return;
    }
    let elapsed = unsafe { GetTickCount() }.wrapping_sub(LAST_MOVE.with(|t| t.get()));
    if elapsed < ms {
        return;
    }
    unsafe {
        // 只在游標位於影片區、沒有按鍵按住、沒有選單開著時隱藏
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        let under = WindowFromPoint(pt);
        let over = under == hvideo() || GetParent(under) == hvideo();
        if !over || down(VK_LBUTTON) || down(VK_RBUTTON) || (!GetCapture().is_null() && GetCapture() != hvideo()) {
            return;
        }
        CURSOR_HIDDEN.with(|c| c.set(true));
        SetCursor(std::ptr::null_mut());
    }
}

// ───────────── 拖曳視窗 ─────────────

static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

/// mpv 的視窗出現或重建後呼叫，攔截它送給自己的拖曳訊息
pub fn hook_mpv_window() {
    unsafe {
        let child = GetWindow(hvideo(), GW_CHILD);
        if child.is_null() {
            return;
        }
        let ours = mpv_child_proc as *const () as isize;
        if GetWindowLongPtrW(child, GWLP_WNDPROC) == ours {
            return;
        }
        let old = SetWindowLongPtrW(child, GWLP_WNDPROC, ours);
        if old != 0 && old != ours {
            OLD_PROC.store(old, Ordering::Release);
        }
    }
}

/// 在 mpv 的 GUI 執行緒上執行
unsafe extern "system" fn mpv_child_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCLBUTTONDOWN && wp == HTCAPTION as usize {
        PostMessageW(hmain(), WM_APP_DRAG, 0, 0);
        return 0;
    }
    let old = OLD_PROC.load(Ordering::Acquire);
    if old == 0 {
        return DefWindowProcW(h, msg, wp, lp);
    }
    let f: WNDPROC = std::mem::transmute::<isize, WNDPROC>(old);
    CallWindowProcW(f, h, msg, wp, lp)
}

/// 主執行緒：開始拖曳主視窗（左鍵還按著才拖）
pub fn begin_drag() {
    // 有標題列的視窗用手勢（拖曳快轉／音量），不拖曳視窗
    if app::is_fullscreen() || !down(VK_LBUTTON) || gesture_busy() || GEST.with(|g| g.get().active) {
        return;
    }
    unsafe {
        ReleaseCapture();
        // SC_MOVE | HTCAPTION
        SendMessageW(hmain(), WM_SYSCOMMAND, 0xF012, 0);
    }
    // 拖完 mpv 收不到放開，補一個
    send_key("keyup", "MBTN_LEFT");
}

/// 待機畫面等 mpv 沒有視窗時，直接拖曳
pub fn drag_window_now() {
    if app::is_fullscreen() {
        return;
    }
    unsafe {
        ReleaseCapture();
        SendMessageW(hmain(), WM_SYSCOMMAND, 0xF012, 0);
    }
}
