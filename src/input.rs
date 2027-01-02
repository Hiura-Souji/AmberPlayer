//! 把鍵盤、滑鼠送進 mpv。
//! 用 --wid 嵌入時 mpv 會把自己的視窗設成停用（EnableWindow FALSE），所有輸入都落在琥珀影音的視窗，
//! 必須自己轉成 mpv 的按鍵名稱（keypress／keydown／keyup／mouse），input.conf 和 uosc 才會動作。
//! 視窗拖曳：mpv 判斷可以拖曳時（沒有落在 uosc 等腳本的區域）會對自己的視窗送 WM_NCLBUTTONDOWN／HTCAPTION，
//! 這裡把 mpv 的視窗子類別化，攔下來改成拖曳琥珀影音主視窗。

use crate::app::{self, hmain, hvideo, mpv};
use crate::util::{dpi_of, fmt_time, sc};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::Graphics::Gdi::{MapWindowPoints, LOGFONTW};
use windows_sys::Win32::UI::Input::Ime::{
    ImmAssociateContextEx, ImmGetContext, ImmGetVirtualKey, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionFontW, ImmSetCompositionWindow, CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT,
    COMPOSITIONFORM, IACE_DEFAULT,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_DRAG: u32 = WM_APP + 30;
/// 長按畫面再拖＝移動視窗：按下後過這麼久還沒開始手勢，就改成拖曳視窗
pub const TIMER_HOLD: usize = 0x484C;
const HOLD_DRAG_MS: u32 = 300;

/// 開著滑鼠手勢時，長按再拖曳可以移動視窗（偏好設定可關）
pub fn hold_drag_on() -> bool {
    crate::appcfg::ext_on("hold_drag", true)
}

/// 左鍵點一下的動作：放開後等到確定不是雙擊才執行
pub const TIMER_CLICK: usize = 0x434C;
/// 雙擊的判定時間之外再多等一點，免得和播放核心的判定只差一兩毫秒
const CLICK_MARGIN_MS: u32 = 20;
/// 動作剛執行完、系統才說這是雙擊（點得比較慢的雙擊）：在這段時間內把暫停還原
const CLICK_UNDO_MS: u32 = 700;

/// 滑鼠按鍵可以指定的動作（名稱和快捷鍵設定那張表相同）
pub const MOUSE_ACTIONS: &[&str] = &["pause", "fullscreen", "mute", "prev", "next", "seek_b5", "seek_f5", "chap_prev", "chap_next", "shot", "playlist", "ontop"];

/// 設定值整理成認得的那幾個；認不得的當成預設（照按鍵設定檔）
fn normalize_mouse_action(v: &str) -> &'static str {
    match v {
        "none" => "none",
        _ => MOUSE_ACTIONS.iter().find(|a| **a == v).copied().unwrap_or("conf"),
    }
}

/// 偏好設定裡這顆滑鼠鍵的動作；button＝left（點一下）、mid、back、fwd。
/// conf＝照按鍵設定檔（預設）、none＝不動作，其他是 MOUSE_ACTIONS 裡的動作
pub fn mouse_action(button: &str) -> &'static str {
    normalize_mouse_action(&crate::appcfg::ext(&format!("mouse_{button}"), "conf"))
}

/// 左鍵要不要改綁：回傳要綁給 MBTN_LEFT 的指令，None＝不用動。
/// 偏好設定選了動作（或不動作）時，按鍵設定檔裡寫給左鍵的指令要讓開，不然點一下會做兩件事
/// （設定檔寫 MBTN_LEFT cycle pause、這裡又選「播放／暫停」，就會暫停又馬上繼續）；
/// 改回「照按鍵設定」時（changed）把設定檔寫的綁回去
fn left_binding(act: &str, conf_cmd: Option<&str>, changed: bool) -> Option<String> {
    if act != "conf" {
        Some("ignore".into())
    } else if changed {
        Some(conf_cmd.filter(|c| !c.trim().is_empty()).unwrap_or("ignore").to_string())
    } else {
        None
    }
}

/// 啟動時（changed＝false）和偏好設定改了左鍵的動作之後（changed＝true）呼叫
pub fn apply_left_binding(changed: bool) {
    let conf_cmd = if changed { crate::conf::bound_command("MBTN_LEFT") } else { None };
    if let Some(cmd) = left_binding(mouse_action("left"), conf_cmd.as_deref(), changed) {
        let _ = mpv().command(&["keybind", "MBTN_LEFT", &cmd]);
    }
}

/// 這個設定值是不是一個要由這裡執行的動作（不是「照按鍵設定」也不是「不動作」）
fn is_action(act: &str) -> bool {
    !matches!(act, "conf" | "none")
}

fn run_mouse_action(act: &str) {
    match act {
        "none" | "conf" => {}
        // 和空白鍵、播放鈕同一個動作；直接做，不繞播放核心（核心正忙時才不會慢半拍）
        "pause" => crate::menu::play_pause(),
        _ => {
            if let Some(cmd) = crate::keys::action_command(act) {
                mpv().cmd_str(cmd);
            }
        }
    }
}

/// 放開後還要等多久：從按下算起滿一個雙擊時間（播放核心的雙擊也是從按下開始算）
fn click_wait(dbl_ms: u32, held_ms: u32) -> u32 {
    dbl_ms.saturating_sub(held_ms) + CLICK_MARGIN_MS
}

/// 播放核心判定雙擊的時間（input-doubleclick-time，預設 300 毫秒）。
/// 只問核心一次就記下來：每點一下都問的話，核心正忙時整個介面會跟著等
fn dbl_time() -> u32 {
    static DBL_MS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    match DBL_MS.load(Ordering::Relaxed) {
        0 => {
            let v = mpv().get_f64("input-doubleclick-time").map(|v| v as u32).unwrap_or(300).clamp(100, 900);
            DBL_MS.store(v, Ordering::Relaxed);
            v
        }
        v => v,
    }
}

/// 左鍵「點一下」的進度
#[derive(Clone, Copy)]
struct Click {
    /// 這一次按下有機會算成點一下
    armed: bool,
    /// 已經放開，正在等是不是雙擊
    pending: bool,
    t0: u32,
    x0: i32,
    y0: i32,
    /// 上一次執行「播放／暫停」的時間（0＝沒有）；慢的雙擊用它還原
    fired: u32,
}

thread_local! {
    static CLICK: Cell<Click> = const { Cell::new(Click { armed: false, pending: false, t0: 0, x0: 0, y0: 0, fired: 0 }) };
    /// 中鍵、側鍵按下時由這裡處理了（bit 0＝中鍵、1＝側鍵後、2＝側鍵前）：放開也不送給播放核心
    static MOUSE_OWN: Cell<u8> = const { Cell::new(0) };
}

/// 影片畫面上按下左鍵（dbl_msg＝系統說這一下是雙擊的第二下）。只做記錄，永遠回傳 false
pub fn click_down(x: i32, y: i32, dbl_msg: bool) -> bool {
    let mut c = CLICK.with(|c| c.get());
    let now = unsafe { GetTickCount() };
    if c.pending {
        // 還在等的時候第二下來了：這是雙擊，第一下的動作不做
        unsafe {
            KillTimer(hvideo(), TIMER_CLICK);
        }
        c.pending = false;
        c.armed = false;
    } else if dbl_msg && c.fired != 0 && now.wrapping_sub(c.fired) < CLICK_UNDO_MS {
        // 點得比較慢的雙擊：第一下已經暫停（或繼續）了，還原回去
        c.fired = 0;
        c.armed = false;
        CLICK.with(|s| s.set(c));
        crate::menu::play_pause();
        return false;
    } else {
        c.armed = true;
        c.t0 = now;
        c.x0 = x;
        c.y0 = y;
    }
    CLICK.with(|s| s.set(c));
    false
}

/// 影片畫面上放開左鍵：沒拖動、沒變成手勢才算點一下，等確定不是雙擊再做動作。
/// 要在 button() 之前呼叫（button 會把手勢狀態清掉）
pub fn click_up(x: i32, y: i32) {
    let mut c = CLICK.with(|c| c.get());
    if !c.armed {
        return;
    }
    c.armed = false;
    let g = GEST.with(|g| g.get());
    let plain = hold_still(if g.active { g.kind } else { 0 }, (x - c.x0, y - c.y0), sc(8, dpi_of(hvideo())));
    // 光碟選單開著時左鍵是用來點選單的；同時按著 Ctrl／Shift／Alt 的交給按鍵設定
    if plain && is_action(mouse_action("left")) && mouse_mods().is_empty() && !crate::disc::menu_active() {
        let held = unsafe { GetTickCount() }.wrapping_sub(c.t0);
        unsafe {
            SetTimer(hvideo(), TIMER_CLICK, click_wait(dbl_time(), held), None);
        }
        c.pending = true;
    }
    CLICK.with(|s| s.set(c));
}

/// 這一下變成拖曳視窗了：不算點一下
fn click_cancel() {
    CLICK.with(|s| {
        let mut c = s.get();
        c.armed = false;
        s.set(c);
    });
}

/// 等完了，沒有第二下：執行左鍵點一下的動作
pub fn click_tick() {
    unsafe {
        KillTimer(hvideo(), TIMER_CLICK);
    }
    let mut c = CLICK.with(|c| c.get());
    if !c.pending {
        return;
    }
    c.pending = false;
    let act = mouse_action("left");
    // 等的這段時間影片剛好播完回到待機：不做（不然「播放／暫停」會把它重新播一次）
    let idle = app::is_idle();
    c.fired = if act == "pause" && !idle { unsafe { GetTickCount() }.max(1) } else { 0 };
    CLICK.with(|s| s.set(c));
    if !idle {
        run_mouse_action(act);
    }
}

/// 中鍵、側鍵：偏好設定指定了動作就在這裡處理。回傳 true＝已處理，不要再送給播放核心
pub fn mouse_button(button: &str, pressed: bool) -> bool {
    let bit = match button {
        "mid" => 1u8,
        "back" => 2,
        _ => 4,
    };
    if !pressed {
        // 按下是誰處理的，放開就跟著誰（免得核心只收到一半）
        return MOUSE_OWN.with(|s| {
            let own = s.get() & bit != 0;
            s.set(s.get() & !bit);
            own
        });
    }
    let act = mouse_action(button);
    // 同時按著 Ctrl／Shift／Alt 的交給按鍵設定（例如 Ctrl+中鍵）
    let own = act != "conf" && mouse_mods().is_empty();
    MOUSE_OWN.with(|s| s.set(if own { s.get() | bit } else { s.get() & !bit }));
    if own {
        unsafe {
            SetFocus(hvideo());
        }
        run_mouse_action(act);
    }
    own
}

/// 右鍵是不是由琥珀影音的選單接手（啟動時照按鍵設定決定）
static RIGHT_MENU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_right_menu(on: bool) {
    RIGHT_MENU.store(on, Ordering::Relaxed);
}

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

// ───────────── 輸入法 ─────────────

/// mpv 的主控台、選擇清單開著（它會把 input-ime 設成 yes）：這時候要讓輸入法接手，才能在裡面打中文
static IME_WANTED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// 已經設定過輸入法的視窗和當時的狀態（同一個狀態不重複呼叫）
    static IME_SET: RefCell<Vec<(isize, bool)>> = const { RefCell::new(Vec::new()) };
}

/// 設定：中文輸入法開著時，播放器視窗的快捷鍵不被輸入法攔走（預設開）
pub fn ime_bypass_on() -> bool {
    crate::appcfg::ext_on("ime_bypass", true)
}

/// 播放器視窗現在要不要讓輸入法接手按鍵
fn ime_active() -> bool {
    ime_wanted_now(IME_WANTED.load(Ordering::Relaxed), ime_bypass_on())
}

/// 平常不讓輸入法接手（和 mpv 一樣），不然中文模式下按鍵先被輸入法吃掉，` 、空白鍵這些快捷鍵都沒反應；
/// 主控台開著，或使用者關掉這個設定時才接手
fn ime_wanted_now(console_open: bool, bypass: bool) -> bool {
    console_open || !bypass
}

/// 把這個視窗的輸入法開或關（只影響這一個視窗，輸入框各自的不受影響）
fn ime_apply(h: HWND) {
    if h.is_null() {
        return;
    }
    let on = ime_active();
    let fresh = IME_SET.with(|v| {
        let mut v = v.borrow_mut();
        match v.iter_mut().find(|e| e.0 == h as isize) {
            Some(e) if e.1 == on => false,
            Some(e) => {
                e.1 = on;
                true
            }
            None => {
                v.push((h as isize, on));
                true
            }
        }
    });
    if fresh {
        unsafe {
            ImmAssociateContextEx(h, std::ptr::null_mut(), if on { IACE_DEFAULT } else { 0 });
        }
    }
}

/// 播放器的幾個視窗一起照目前的狀態設定（啟動時、設定改了、主控台開關時）
pub fn ime_sync() {
    for h in [hmain(), hvideo(), app::hbar(), crate::side::hwnd()] {
        ime_apply(h);
    }
}

/// mpv 的 input-ime 變了（主控台、選擇清單開或關）
pub fn set_ime_wanted(on: bool) {
    IME_WANTED.store(on, Ordering::Relaxed);
    ime_sync();
    // 輸入法剛接上這個視窗：位置要重新告訴它一次
    ime_replace();
}

// ───────────── 主控台裡打中文：組字框、選字框的位置 ─────────────
//
// 主控台是 mpv 畫在影片上的，Windows 不知道輸入列在哪裡，組字框和選字框預設會出現在視窗左上角，
// 離正在打字的地方很遠。這裡自己算出輸入列的位置告訴輸入法。
// mpv 沒有公開游標在第幾個字，所以照送進主控台的按鍵自己記「游標前面有多寬」；
// 記不準的時候（叫出歷史記錄、自動完成、貼上）就放在輸入列開頭的上一行，至少不會離太遠也不會蓋住字。

/// 一個字大約多寬，單位是字級的百分之一。主控台用 Consolas（等寬字）：半形字約 0.47 個字級；
/// 中日韓文字是另外找的字型，約 0.8 個字級
fn cell_of(c: char) -> u8 {
    let u = c as u32;
    let wide = (0x1100..=0x115F).contains(&u) || (0x2E80..=0xA4CF).contains(&u) || (0xAC00..=0xD7A3).contains(&u) || (0xF900..=0xFAFF).contains(&u) || (0xFE30..=0xFE6F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0xFFE0..=0xFFE6).contains(&u)
        || (0x1F300..=0x1FAFF).contains(&u)
        || (0x20000..=0x3FFFD).contains(&u);
    if wide {
        80
    } else {
        47
    }
}

/// 主控台輸入列：游標前、後各有哪些字（只記寬度）。None＝不確定
#[derive(Clone, Debug, PartialEq)]
struct ConLine {
    pre: Option<Vec<u8>>,
    post: Option<Vec<u8>>,
}

/// 照主控台的按鍵動作更新
#[derive(Clone, Copy, Debug, PartialEq)]
enum ConKey {
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    /// Ctrl+U：刪到行首
    KillToStart,
    /// Ctrl+K：刪到行尾
    KillToEnd,
    /// Enter、開或關主控台：整行清空
    Reset,
    /// 歷史記錄（上下鍵）：整行換掉，游標在行尾
    History,
    /// 自動完成、貼上、一次刪一個單字…：不知道變成什麼
    Unknown,
}

impl ConLine {
    const fn new() -> ConLine {
        ConLine { pre: Some(Vec::new()), post: Some(Vec::new()) }
    }

    fn apply(&mut self, k: ConKey) {
        match k {
            ConKey::Char(c) => {
                if let Some(p) = self.pre.as_mut() {
                    p.push(cell_of(c));
                }
            }
            ConKey::Backspace => {
                if let Some(p) = self.pre.as_mut() {
                    p.pop();
                }
            }
            ConKey::Delete => {
                if let Some(p) = self.post.as_mut() {
                    if !p.is_empty() {
                        p.remove(0);
                    }
                }
            }
            ConKey::Left => {
                if let Some(c) = self.pre.as_mut().and_then(|p| p.pop()) {
                    if let Some(q) = self.post.as_mut() {
                        q.insert(0, c);
                    }
                }
            }
            ConKey::Right => match self.post.as_mut() {
                Some(q) if !q.is_empty() => {
                    let c = q.remove(0);
                    if let Some(p) = self.pre.as_mut() {
                        p.push(c);
                    }
                }
                Some(_) => {}
                // 後面有什麼不知道：往右移了多寬也就不知道
                None => self.pre = None,
            },
            ConKey::Home => {
                self.post = match (self.pre.take(), self.post.take()) {
                    (Some(mut p), Some(q)) => {
                        p.extend(q);
                        Some(p)
                    }
                    _ => None,
                };
                self.pre = Some(Vec::new());
            }
            ConKey::End => {
                self.pre = match (self.pre.take(), self.post.take()) {
                    (Some(mut p), Some(q)) => {
                        p.extend(q);
                        Some(p)
                    }
                    _ => None,
                };
                self.post = Some(Vec::new());
            }
            ConKey::KillToStart => self.pre = Some(Vec::new()),
            ConKey::KillToEnd => self.post = Some(Vec::new()),
            ConKey::Reset => *self = ConLine::new(),
            ConKey::History => {
                self.pre = None;
                self.post = Some(Vec::new());
            }
            ConKey::Unknown => {
                self.pre = None;
                self.post = None;
            }
        }
    }

    /// 游標前面的寬度（字級的百分之一）；不確定時 None
    fn before(&self) -> Option<u32> {
        self.pre.as_ref().map(|p| p.iter().map(|&c| c as u32).sum())
    }
}

/// 按鍵在主控台裡是什麼動作（只列會改變輸入列的；其他鍵回 None＝輸入列不變）
fn con_key_of(vk: u16, ctrl: bool, alt: bool, shift: bool) -> Option<ConKey> {
    if alt {
        return Some(ConKey::Unknown);
    }
    if ctrl {
        return Some(match vk {
            0x41 => ConKey::Home,        // Ctrl+A
            0x45 => ConKey::End,         // Ctrl+E
            0x55 => ConKey::KillToStart, // Ctrl+U
            0x4B => ConKey::KillToEnd,   // Ctrl+K
            0x42 => ConKey::Left,        // Ctrl+B
            0x46 => ConKey::Right,       // Ctrl+F
            0x48 => ConKey::Backspace,   // Ctrl+H
            0x44 => ConKey::Delete,      // Ctrl+D（空行時是關閉主控台，那時也會收到關閉通知）
            0x4A | 0x4D => ConKey::Reset, // Ctrl+J、Ctrl+M＝Enter
            0x50 | 0x4E => ConKey::History, // Ctrl+P、Ctrl+N
            0x43 => ConKey::Reset,       // Ctrl+C：清掉這一行
            0x4C => return None,         // Ctrl+L：清畫面，輸入列不變
            _ => ConKey::Unknown,
        });
    }
    Some(match vk {
        VK_BACK => ConKey::Backspace,
        VK_DELETE => ConKey::Delete,
        VK_LEFT => ConKey::Left,
        VK_RIGHT => ConKey::Right,
        VK_HOME => ConKey::Home,
        VK_END => ConKey::End,
        VK_RETURN | VK_ESCAPE => ConKey::Reset,
        VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT => ConKey::History,
        VK_TAB => ConKey::Unknown,
        VK_INSERT if shift => ConKey::Unknown, // Shift+Ins 貼上
        VK_INSERT => ConKey::Unknown,          // 切換覆寫模式
        _ => return None,
    })
}

/// 主控台的版面（開啟時讀一次 mpv 的設定）
#[derive(Clone, Copy, Debug)]
struct ConMetrics {
    /// osd-margin-x／osd-margin-y（主控台的單位）
    margin_x: f64,
    margin_y: f64,
    /// 主控台的單位是不是跟著視窗高度縮放（高度 720 為 1）；不是的話用螢幕縮放比例
    by_window: bool,
    hidpi: f64,
}

/// 輸入法的組字框要放哪（影片區的座標）和字要多大
#[derive(Clone, Copy, Debug, PartialEq)]
struct ImeSpot {
    x: i32,
    y: i32,
    /// 輸入列那一行的上下緣（選字框不要蓋住它）
    line_top: i32,
    line_bottom: i32,
    font_px: i32,
}

/// 主控台字級（console.lua 的預設 font_size）
const CON_FONT: f64 = 24.0;
/// 提示字元「> 」佔兩個半形字
const CON_PROMPT: u32 = 2 * 47;

/// 算出輸入列的位置。w、h＝影片區大小；bottom_margin＝下面被懸浮控制列佔去的比例；before＝游標前面的寬度
fn ime_spot(w: i32, h: i32, m: &ConMetrics, bottom_margin: f64, before: Option<u32>) -> Option<ImeSpot> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = if m.by_window { h as f64 / 720.0 } else { m.hidpi.max(0.5) };
    let fs = CON_FONT * scale;
    let line_bottom = h as f64 * (1.0 - bottom_margin) - m.margin_y * scale;
    let line_top = line_bottom - fs;
    let x0 = m.margin_x * scale;
    let (x, y) = match before {
        // 知道游標在哪：組字框直接接在游標的位置
        Some(cells) => (x0 + (CON_PROMPT + cells) as f64 / 100.0 * fs, line_top),
        // 不知道：放在輸入列開頭的上一行
        None => (x0, line_top - fs * 1.25),
    };
    // 太靠右會被切掉：至少留四個字的空間
    let x = x.min(w as f64 - fs * 4.0).max(0.0);
    Some(ImeSpot { x: x.round() as i32, y: y.max(0.0).round() as i32, line_top: line_top.round() as i32, line_bottom: line_bottom.round() as i32, font_px: (fs * 0.86).round().max(12.0) as i32 })
}

thread_local! {
    static CON_LINE: RefCell<ConLine> = const { RefCell::new(ConLine::new()) };
    static CON_METRICS: Cell<Option<ConMetrics>> = const { Cell::new(None) };
    /// 上一次告訴輸入法的位置（一樣就不重設）
    static IME_SPOT: Cell<Option<(isize, ImeSpot)>> = const { Cell::new(None) };
}

/// 主控台開了／關了：輸入列重新算起
pub fn console_changed(open: bool) {
    CON_LINE.with(|l| l.borrow_mut().apply(ConKey::Reset));
    IME_SPOT.with(|s| s.set(None));
    if open {
        let m = mpv();
        CON_METRICS.with(|c| {
            c.set(Some(ConMetrics {
                margin_x: m.get_f64("osd-margin-x").unwrap_or(25.0),
                margin_y: m.get_f64("osd-margin-y").unwrap_or(22.0),
                by_window: m.get_bool("osd-scale-by-window"),
                hidpi: m.get_f64("display-hidpi-scale").unwrap_or(1.0),
            }))
        });
        ime_place();
    } else {
        CON_METRICS.with(|c| c.set(None));
    }
}

/// 把輸入法的組字框、選字框移到主控台輸入列的位置（主控台沒開就不動）
pub fn ime_place() {
    if !app::console_open() {
        return;
    }
    let Some(m) = CON_METRICS.with(|c| c.get()) else { return };
    let hv = hvideo();
    if hv.is_null() {
        return;
    }
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hv, &mut rc);
        let before = CON_LINE.with(|l| l.borrow().before());
        let Some(spot) = ime_spot(rc.right, rc.bottom, &m, app::console_margin(), before) else { return };
        // 輸入法跟著有鍵盤焦點的視窗；座標要換成那個視窗的
        let mut target = GetFocus();
        if target.is_null() || !is_player_window(target) {
            target = hv;
        }
        if IME_SPOT.with(|s| s.get()) == Some((target as isize, spot)) {
            return;
        }
        let himc = ImmGetContext(target);
        if himc.is_null() {
            return;
        }
        let mut pts = [POINT { x: spot.x, y: spot.y }, POINT { x: 0, y: spot.line_top }, POINT { x: rc.right, y: spot.line_bottom }];
        if target != hv {
            MapWindowPoints(hv, target, pts.as_mut_ptr(), pts.len() as u32);
        }
        let cf = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: pts[0], rcArea: std::mem::zeroed() };
        ImmSetCompositionWindow(himc, &cf);
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfHeight = -spot.font_px;
        lf.lfCharSet = 1; // DEFAULT_CHARSET
        ImmSetCompositionFontW(himc, &lf);
        // 選字框：貼著組字的位置，但不要蓋住輸入列那一行
        for i in 0..4 {
            let cand = CANDIDATEFORM { dwIndex: i, dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x: pts[0].x, y: pts[2].y }, rcArea: RECT { left: pts[1].x, top: pts[1].y.min(pts[0].y), right: pts[2].x, bottom: pts[2].y } };
            ImmSetCandidateWindow(himc, &cand);
        }
        ImmReleaseContext(target, himc);
        IME_SPOT.with(|s| s.set(Some((target as isize, spot))));
    }
}

/// 不管上次設過什麼，重新告訴輸入法一次（輸入法剛接上、開始組字的時候）
pub fn ime_replace() {
    IME_SPOT.with(|s| s.set(None));
    ime_place();
}

/// 主控台開著時記下這個按鍵對輸入列的影響，並把輸入法的位置跟上
fn console_track(k: Option<ConKey>) {
    if let Some(k) = k {
        CON_LINE.with(|l| l.borrow_mut().apply(k));
    }
    ime_place();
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
            let mut vk = msg.wParam as u16;
            let extended = (msg.lParam >> 24) & 1 != 0;
            // 這個視窗第一次收到按鍵：照目前的狀態把輸入法關掉（或打開）
            if !in_list {
                ime_apply(msg.hwnd);
            }
            // 輸入法已經先拿走這個鍵（視窗的輸入法剛剛才關）：問出原本按的是哪個鍵，照樣當快捷鍵處理
            let from_ime = vk == VK_PROCESSKEY && !in_list && !ime_active();
            if from_ime {
                vk = unsafe { ImmGetVirtualKey(msg.hwnd) } as u16;
                if vk == 0 || vk == VK_PROCESSKEY {
                    return true;
                }
            }
            if matches!(vk, VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_CAPITAL | VK_NUMLOCK | VK_SCROLL | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU) {
                return msg.message == WM_SYSKEYDOWN; // 單按 Alt 不要觸發系統選單
            }
            // 主控台開著：記下輸入列的變化，輸入法的組字框才跟得上游標
            // （輸入法正在組字時收到的是 VK_PROCESSKEY，那是給輸入法的，輸入列還沒變）
            if !in_list && app::console_open() {
                console_track(if vk == VK_PROCESSKEY { None } else { con_key_of(vk, down(VK_CONTROL), down(VK_MENU), down(VK_SHIFT)) });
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
            if from_ime {
                // 不能交給 TranslateMessage（會變成輸入法的組字）：自己換成字元送出去
                let scan = ((msg.lParam >> 16) & 0xff) as u32;
                if let Some(c) = char_of(vk, scan) {
                    send_key("keypress", &format!("{}{}", mods(false), char_name(c)));
                }
                return true;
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
                // Ctrl／Alt 組合鍵產生的字元不是打進輸入列的字（按鍵那邊已經記過了）
                if app::console_open() && !down(VK_CONTROL) && !down(VK_MENU) {
                    console_track(Some(ConKey::Char(c)));
                }
                send_key("keypress", &format!("{}{}", mods(false), char_name(c)));
            }
            true
        }
        WM_KEYUP | WM_SYSKEYUP => hold_key_up(msg.wParam as u16) || msg.wParam as u16 == VK_MENU || msg.wParam as u16 == VK_F10,
        _ => false,
    }
}

#[cfg(test)]
mod ime_tests {
    use super::*;

    const M: ConMetrics = ConMetrics { margin_x: 25.0, margin_y: 22.0, by_window: true, hidpi: 1.0 };

    fn typed(keys: &[ConKey]) -> ConLine {
        let mut l = ConLine::new();
        for k in keys {
            l.apply(*k);
        }
        l
    }

    #[test]
    fn the_composition_box_follows_the_cursor_on_the_input_line() {
        // 720 高的影片區：字級 24，輸入列在最下面往上 22
        let s = ime_spot(1280, 720, &M, 0.0, Some(0)).unwrap();
        assert_eq!((s.line_bottom, s.line_top), (698, 674));
        assert_eq!(s.y, 674);
        // 空行：接在「> 」後面
        assert_eq!(s.x, (25.0 + 0.94 * 24.0_f64).round() as i32);
        // 打了 set（三個半形字）再打中文：往右三個字寬
        let l = typed(&[ConKey::Char('s'), ConKey::Char('e'), ConKey::Char('t')]);
        let s2 = ime_spot(1280, 720, &M, 0.0, l.before()).unwrap();
        assert_eq!(s2.x, (25.0 + (0.94 + 3.0 * 0.47) * 24.0_f64).round() as i32);
        assert!(s2.x - s.x >= 33);
        // 中文字比較寬
        let l = typed(&[ConKey::Char('我')]);
        assert_eq!(l.before(), Some(80));
    }

    #[test]
    fn the_input_line_sits_above_the_floating_bar() {
        // 懸浮控制列佔下面一成：輸入列跟著往上
        let s = ime_spot(1280, 720, &M, 0.1, Some(0)).unwrap();
        assert_eq!(s.line_bottom, 648 - 22);
        // 視窗放大兩倍：位置、字級都兩倍
        let big = ime_spot(2560, 1440, &M, 0.0, Some(0)).unwrap();
        assert_eq!((big.line_bottom, big.line_top), (1396, 1348));
        // 不跟著視窗縮放的設定：用螢幕縮放比例
        let fixed = ime_spot(1280, 1440, &ConMetrics { by_window: false, hidpi: 1.5, ..M }, 0.0, Some(0)).unwrap();
        assert_eq!(fixed.line_bottom - fixed.line_top, 36);
        assert!(ime_spot(0, 0, &M, 0.0, Some(0)).is_none());
    }

    #[test]
    fn an_unknown_cursor_goes_one_line_above_the_start() {
        // 叫出歷史記錄後不知道那一行多長：放在行首的上一行，不蓋住字
        let l = typed(&[ConKey::Char('a'), ConKey::History]);
        assert_eq!(l.before(), None);
        let s = ime_spot(1280, 720, &M, 0.0, l.before()).unwrap();
        assert_eq!(s.x, 25);
        assert_eq!(s.y, 674 - 30);
        // 很長的一行：不超出右邊
        let s = ime_spot(400, 720, &M, 0.0, Some(100_000)).unwrap();
        assert_eq!(s.x, 400 - 96);
    }

    #[test]
    fn editing_keys_move_the_tracked_cursor() {
        let abc = [ConKey::Char('a'), ConKey::Char('b'), ConKey::Char('c')];
        assert_eq!(typed(&abc).before(), Some(141));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Backspace]).before(), Some(94));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Left, ConKey::Left]).before(), Some(47));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Left, ConKey::Left, ConKey::Right]).before(), Some(94));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Home]).before(), Some(0));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Home, ConKey::End]).before(), Some(141));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Home, ConKey::Delete, ConKey::End]).before(), Some(94));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Left, ConKey::KillToEnd, ConKey::End]).before(), Some(94));
        assert_eq!(typed(&[abc[0], abc[1], abc[2], ConKey::Reset]).before(), Some(0));
        // 空行再按退格、往左：還是在行首
        assert_eq!(typed(&[ConKey::Backspace, ConKey::Left]).before(), Some(0));
    }

    #[test]
    fn the_cursor_is_known_again_once_it_is_back_at_a_known_place() {
        // 自動完成之後不知道；按 Home 或 Ctrl+U 游標回到行首就又知道了
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown]).before(), None);
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown, ConKey::Home]).before(), Some(0));
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown, ConKey::Home, ConKey::Char('x')]).before(), Some(47));
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown, ConKey::KillToStart]).before(), Some(0));
        // 但後面有什麼還是不知道：往右、到行尾就又不確定
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown, ConKey::Home, ConKey::Right]).before(), None);
        assert_eq!(typed(&[ConKey::Char('s'), ConKey::Unknown, ConKey::Home, ConKey::End]).before(), None);
        // 歷史記錄：游標在行尾，往左也不知道；送出（Enter）後重新算
        assert_eq!(typed(&[ConKey::History, ConKey::Left]).before(), None);
        assert_eq!(typed(&[ConKey::History, ConKey::Reset, ConKey::Char('a')]).before(), Some(47));
    }

    #[test]
    fn console_keys_are_read_as_editing_actions() {
        assert_eq!(con_key_of(VK_BACK, false, false, false), Some(ConKey::Backspace));
        assert_eq!(con_key_of(VK_RETURN, false, false, false), Some(ConKey::Reset));
        assert_eq!(con_key_of(VK_UP, false, false, false), Some(ConKey::History));
        assert_eq!(con_key_of(VK_TAB, false, false, false), Some(ConKey::Unknown));
        assert_eq!(con_key_of(0x55, true, false, false), Some(ConKey::KillToStart));
        assert_eq!(con_key_of(0x56, true, false, false), Some(ConKey::Unknown)); // Ctrl+V 貼上
        // 一般字母鍵不在這裡算（等字元訊息），F 鍵之類的不影響輸入列
        assert_eq!(con_key_of(0x41, false, false, false), None);
        assert_eq!(con_key_of(VK_F5, false, false, false), None);
    }

    #[test]
    fn the_ime_only_takes_keys_while_the_console_is_open() {
        // 平常：輸入法不接手，快捷鍵直接給播放器
        assert!(!ime_wanted_now(false, true));
        // 主控台開著：要能打中文
        assert!(ime_wanted_now(true, true));
        // 使用者關掉「不被輸入法攔走」：照 Windows 原本的行為
        assert!(ime_wanted_now(false, false));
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
    // 右鍵是叫出選單時（設定檔沒有把右鍵指給別的功能）：不交給播放核心，放開時直接開選單。
    // 以前按下就交給核心、核心再轉回來開選單：核心正忙時選單會晚一兩秒；選單又是在「按著」的時候打開，
    // 「放開」被選單收走，核心以為右鍵還按著，下一次右鍵的反應就時快時慢。同時按著 Ctrl／Shift／Alt 的照舊交給核心
    if name == "MBTN_RIGHT" && RIGHT_MENU.load(Ordering::Relaxed) && mouse_mods().is_empty() {
        if pressed {
            unsafe {
                SetFocus(hvideo());
            }
        } else {
            // 選單是放開時才開：從這一刻開始算「晚了多久」（按著不放的時間不算）
            crate::menu::note_right_down();
            crate::menu::show_context();
        }
        return;
    }
    if name == "MBTN_LEFT" {
        if pressed && gesture_allowed() {
            GEST.with(|g| g.set(Gest { active: true, x0: x, y0: y, kind: 0, base: 0.0, target: 0.0, lx: x, ly: y }));
            LAST_POS.with(|p| p.set((x, y)));
            // 視窗模式：按住不動一下再拖，改成移動視窗（全螢幕沒有視窗可以移、360° 模式拖曳是轉視角）
            if hold_drag_on() && !app::is_fullscreen() && !crate::feats::vr_active() {
                unsafe {
                    SetTimer(hvideo(), TIMER_HOLD, HOLD_DRAG_MS, None);
                }
            }
        } else if !pressed {
            unsafe {
                KillTimer(hvideo(), TIMER_HOLD);
            }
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
    if name == "MBTN_RIGHT" && pressed {
        crate::menu::note_right_down();
    }
    mpv().cmd(&["mouse", &x.to_string(), &y.to_string()]);
    send_key(if pressed { "keydown" } else { "keyup" }, &format!("{}{name}", mouse_mods()));
}

/// 按住畫面超過 HOLD_DRAG_MS：手勢還沒開始（滑鼠還停在按下的地方）就改成拖曳視窗
pub fn hold_tick() {
    unsafe {
        KillTimer(hvideo(), TIMER_HOLD);
    }
    let g = GEST.with(|g| g.get());
    let (x, y) = LAST_POS.with(|p| p.get());
    if !g.active || !down(VK_LBUTTON) || app::is_fullscreen() || !hold_still(g.kind, (x - g.x0, y - g.y0), sc(8, dpi_of(hvideo()))) {
        return;
    }
    GEST.with(|c| c.set(Gest { active: false, x0: 0, y0: 0, kind: 0, base: 0.0, target: 0.0, lx: 0, ly: 0 }));
    click_cancel();
    unsafe {
        // 游標換成四向箭頭：看得出現在拖的是視窗
        SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_SIZEALL));
        ReleaseCapture();
        // SC_MOVE | HTCAPTION：從這一刻起視窗跟著滑鼠走，放開才回來
        SendMessageW(hmain(), WM_SYSCOMMAND, 0xF012, 0);
    }
    // 拖完 mpv 收不到放開，補一個
    send_key("keyup", "MBTN_LEFT");
}

/// 長按的這段時間算不算「沒動」：手勢還沒決定（kind 0），而且離按下的地方不超過 slop（手抖幾個像素不算）
fn hold_still(kind: u8, moved: (i32, i32), slop: i32) -> bool {
    kind == 0 && moved.0.abs() <= slop && moved.1.abs() <= slop
}

/// 選單是經過播放核心叫出來的（使用者自己把某個滑鼠鍵指給選單）：選單開著時放開的鍵被選單收走，
/// 核心收不到「放開」，這裡補上
pub fn release_mouse_keys() {
    for k in ["MBTN_RIGHT", "MBTN_MID"] {
        send_key("keyup", k);
    }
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
    click_cancel();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_press_only_moves_the_window_while_the_mouse_stays_put() {
        // 還沒開始手勢、幾乎沒動：改成拖曳視窗
        assert!(hold_still(0, (0, 0), 8));
        assert!(hold_still(0, (-8, 5), 8));
        // 已經動了一段，或手勢已經開始（快轉／音量）：照手勢走
        assert!(!hold_still(0, (9, 0), 8));
        assert!(!hold_still(0, (0, -20), 8));
        assert!(!hold_still(1, (0, 0), 8));
        assert!(!hold_still(2, (3, 3), 8));
    }

    #[test]
    fn a_single_click_waits_until_a_double_click_is_no_longer_possible() {
        // 按了 90 毫秒放開：再等 210 毫秒（從按下算起滿 300）加一點餘裕
        assert_eq!(click_wait(300, 90), 210 + CLICK_MARGIN_MS);
        // 按得比雙擊時間還久：不用再等
        assert_eq!(click_wait(300, 300), CLICK_MARGIN_MS);
        assert_eq!(click_wait(300, 5000), CLICK_MARGIN_MS);
    }

    #[test]
    fn mouse_buttons_keep_their_old_behaviour_until_an_action_is_chosen() {
        // 沒設定、或設定檔裡寫了認不得的值：四顆鍵都照按鍵設定檔，和以前一樣
        assert_eq!(normalize_mouse_action("conf"), "conf");
        assert_eq!(normalize_mouse_action(""), "conf");
        assert_eq!(normalize_mouse_action("whatever"), "conf");
        assert_eq!(normalize_mouse_action("none"), "none");
        assert_eq!(normalize_mouse_action("pause"), "pause");
        assert_eq!(normalize_mouse_action("fullscreen"), "fullscreen");
        assert!(is_action("pause") && !is_action("conf") && !is_action("none"));
    }

    #[test]
    fn a_left_click_action_replaces_what_the_key_file_binds_to_the_left_button() {
        // 選了動作：設定檔寫給左鍵的指令讓開（不然設定檔的暫停加上這裡的暫停＝暫停又馬上繼續）
        assert_eq!(left_binding("pause", Some("cycle pause"), false).as_deref(), Some("ignore"));
        assert_eq!(left_binding("pause", None, true).as_deref(), Some("ignore"));
        // 選「不動作」：也讓開，點一下什麼都不做
        assert_eq!(left_binding("none", Some("cycle pause"), true).as_deref(), Some("ignore"));
        // 照按鍵設定：啟動時不去動它；從別的改回來時，把設定檔寫的綁回去（沒寫就是不動作）
        assert_eq!(left_binding("conf", Some("cycle pause"), false), None);
        assert_eq!(left_binding("conf", Some("cycle pause"), true).as_deref(), Some("cycle pause"));
        assert_eq!(left_binding("conf", None, true).as_deref(), Some("ignore"));
    }

    #[test]
    fn every_mouse_action_is_a_known_shortcut_action() {
        for a in MOUSE_ACTIONS {
            assert!(crate::keys::action_command(a).is_some(), "{a}");
        }
        assert!(crate::keys::action_command("no_such_action").is_none());
    }
}
