//! 常見播放器功能：音訊輸出裝置、第二字幕、畫面旋轉／翻轉／縮放、書籤、跳至時間、
//! 播放完畢後動作與睡眠計時、開啟 DVD／藍光資料夾、逐格播放。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ───────────── 音訊輸出裝置 ─────────────

/// （裝置名稱, 顯示名稱, 是否目前使用）
/// 音訊裝置清單（名稱, 說明）的快取：向播放核心問這份清單有時要一兩秒（它會把每一種輸出方式都問一遍），
/// 右鍵選單每次都問就會頓住。改成用上次問到的，並在背景更新
static ADEVS: std::sync::Mutex<AdevCache> = std::sync::Mutex::new((None, Vec::new()));
/// （上次問到的時間, 裝置（名稱, 說明））
type AdevCache = (Option<std::time::Instant>, Vec<(String, String)>);
static ADEVS_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 快取超過這麼久就在背景重新問一次
const ADEVS_TTL_MS: u128 = 3000;

fn fetch_audio_devices() -> Vec<(String, String)> {
    let list = mpv().get_node("audio-device-list").unwrap_or_default();
    list.as_array()
        .iter()
        .filter_map(|d| {
            let name = d.get("name")?.as_str()?.to_string();
            let desc = d.get("description").and_then(|n| n.as_str()).unwrap_or(&name).to_string();
            Some((name, desc))
        })
        .collect()
}

fn refresh_audio_devices_bg() {
    use std::sync::atomic::Ordering;
    if ADEVS_BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    let spawned = std::thread::Builder::new().name("adevs".into()).spawn(|| {
        let t0 = std::time::Instant::now();
        let v = fetch_audio_devices();
        // 問一次要多久：太久的話記下來（以前右鍵選單每次都在等這個）
        crate::menu::slow_note("向播放核心問音訊輸出裝置清單（背景）", t0.elapsed().as_millis() as u64);
        if let Ok(mut g) = ADEVS.lock() {
            *g = (Some(std::time::Instant::now()), v);
        }
        ADEVS_BUSY.store(false, Ordering::Relaxed);
    });
    if spawned.is_err() {
        ADEVS_BUSY.store(false, Ordering::Relaxed);
    }
}

/// 啟動後先在背景問一次，第一次開選單就不用等
pub fn warm_audio_devices() {
    refresh_audio_devices_bg();
}

/// 快取要不要更新：（還沒問過, 太舊了）
fn adevs_state(age_ms: Option<u128>) -> (bool, bool) {
    (age_ms.is_none(), age_ms.is_some_and(|a| a >= ADEVS_TTL_MS))
}

pub fn audio_devices() -> Vec<(String, String, bool)> {
    let cur = mpv().get_str("audio-device").unwrap_or_default();
    let (age, mut list) = ADEVS.lock().map(|g| (g.0.map(|t| t.elapsed().as_millis()), g.1.clone())).unwrap_or((None, Vec::new()));
    let (never, stale) = adevs_state(age);
    if never && !ADEVS_BUSY.load(std::sync::atomic::Ordering::Relaxed) {
        // 還沒問過（背景那一次也還沒開始）：只好等這一次
        list = fetch_audio_devices();
        if let Ok(mut g) = ADEVS.lock() {
            *g = (Some(std::time::Instant::now()), list.clone());
        }
    } else if stale || never {
        refresh_audio_devices_bg();
    }
    list.into_iter()
        .map(|(name, desc)| {
            let label = if name == "auto" { tr("ext.adev_auto") } else { desc };
            let on = name == cur;
            (name, label, on)
        })
        .collect()
}

pub fn set_audio_device(name: &str) {
    let _ = mpv().set_prop("audio-device", name);
    let label = audio_devices().into_iter().find(|d| d.0 == name).map(|d| d.1).unwrap_or_default();
    mpv().cmd(&["show-text", &trf("ext.adev_set", &[&label])]);
}

// ───────────── 第二字幕 ─────────────

pub fn set_secondary_sub(id: i64) {
    let m = mpv();
    if id <= 0 {
        let _ = m.set_prop("secondary-sid", "no");
        m.cmd(&["show-text", &tr("ext.sub2_off")]);
    } else {
        let _ = m.set_prop("secondary-sid", &id.to_string());
        m.cmd(&["show-text", &trf("ext.sub2_on", &[&id.to_string()])]);
    }
}

pub fn secondary_sid() -> i64 {
    mpv().get_i64("secondary-sid").unwrap_or(0)
}

// ───────────── 畫面旋轉／翻轉／縮放 ─────────────

pub fn rotate(delta: i64) {
    let m = mpv();
    let cur = m.get_i64("video-rotate").unwrap_or(0);
    let v = (cur + delta).rem_euclid(360);
    let _ = m.set_prop("video-rotate", &v.to_string());
    m.cmd(&["show-text", &trf("ext.rotate", &[&v.to_string()])]);
}

pub fn flip_active(label: &str) -> bool {
    mpv().get_str("vf").is_some_and(|v| v.contains(label))
}

pub fn flip(horizontal: bool) {
    let (label, f) = if horizontal { ("@rshflip", "hflip") } else { ("@rsvflip", "vflip") };
    let m = mpv();
    m.cmd(&["vf", "toggle", &format!("{label}:lavfi=[{f}]")]);
    let on = flip_active(label);
    let key = match (horizontal, on) {
        (true, true) => "ext.hflip_on",
        (true, false) => "ext.hflip_off",
        (false, true) => "ext.vflip_on",
        (false, false) => "ext.vflip_off",
    };
    m.cmd(&["show-text", &tr(key)]);
}

pub fn zoom(step: f64) {
    let m = mpv();
    if step == 0.0 {
        let _ = m.set_prop("video-zoom", "0");
        let _ = m.set_prop("video-pan-x", "0");
        let _ = m.set_prop("video-pan-y", "0");
        let _ = m.set_prop("panscan", "0");
        let _ = m.set_prop("video-rotate", "0");
        m.cmd(&["vf", "remove", "@rshflip"]);
        m.cmd(&["vf", "remove", "@rsvflip"]);
        m.cmd(&["show-text", &tr("ext.view_reset")]);
        return;
    }
    let z = m.get_f64("video-zoom").unwrap_or(0.0) + step;
    let _ = m.set_prop("video-zoom", &format!("{z:.2}"));
    m.cmd(&["show-text", &trf("ext.zoom", &[&format!("{:.0}", 2f64.powf(z) * 100.0)])]);
}

/// 填滿視窗（裁掉上下或左右黑邊）
pub fn toggle_panscan() {
    let m = mpv();
    let on = m.get_f64("panscan").unwrap_or(0.0) > 0.5;
    let _ = m.set_prop("panscan", if on { "0" } else { "1" });
    m.cmd(&["show-text", &tr(if on { "ext.panscan_off" } else { "ext.panscan_on" })]);
}

pub fn panscan_on() -> bool {
    mpv().get_f64("panscan").unwrap_or(0.0) > 0.5
}

// ───────────── 書籤（portable_config\bookmarks.txt：路徑\t秒數\t說明） ─────────────

fn bm_path() -> std::path::PathBuf {
    config_dir().join("bookmarks.txt")
}

fn bm_all() -> Vec<(String, f64, String)> {
    std::fs::read_to_string(bm_path())
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut p = l.splitn(3, '\t');
            let path = p.next()?.to_string();
            let t = p.next()?.parse().ok()?;
            Some((path, t, p.next().unwrap_or("").to_string()))
        })
        .collect()
}

fn bm_save(all: &[(String, f64, String)]) {
    let s: String = all.iter().map(|(p, t, n)| format!("{p}\t{t:.3}\t{n}\r\n")).collect();
    let _ = std::fs::write(bm_path(), s);
}

fn cur_path() -> Option<String> {
    let m = mpv();
    if m.get_bool("idle-active") {
        return None;
    }
    m.get_str("path").filter(|p| !p.is_empty())
}

/// 目前檔案的書籤（時間排序）
pub fn bookmarks() -> Vec<(f64, String)> {
    let Some(p) = cur_path() else { return Vec::new() };
    let mut v: Vec<(f64, String)> = bm_all().into_iter().filter(|b| b.0 == p).map(|b| (b.1, b.2)).collect();
    v.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    v
}

pub fn bookmark_add() {
    let Some(p) = cur_path() else { return };
    let t = mpv().get_f64("time-pos").unwrap_or(0.0);
    let mut all = bm_all();
    if all.iter().any(|b| b.0 == p && (b.1 - t).abs() < 1.0) {
        return;
    }
    let n = all.iter().filter(|b| b.0 == p).count() + 1;
    all.push((p, t, trf("ext.bm_name", &[&n.to_string()])));
    bm_save(&all);
    mpv().cmd(&["show-text", &trf("ext.bm_added", &[&fmt_time(t)])]);
}

pub fn bookmark_go(i: usize) {
    if let Some((t, _)) = bookmarks().get(i) {
        mpv().cmd(&["seek", &format!("{t:.3}"), "absolute"]);
    }
}

pub fn bookmark_delete(i: usize) {
    let Some(p) = cur_path() else { return };
    let Some((t, _)) = bookmarks().get(i).cloned() else { return };
    let all: Vec<_> = bm_all().into_iter().filter(|b| !(b.0 == p && (b.1 - t).abs() < 0.001)).collect();
    bm_save(&all);
}

pub fn bookmark_rename(i: usize, name: &str) {
    let Some(p) = cur_path() else { return };
    let Some((t, _)) = bookmarks().get(i).cloned() else { return };
    let mut all = bm_all();
    for b in all.iter_mut() {
        if b.0 == p && (b.1 - t).abs() < 0.001 {
            b.2 = name.replace(['\t', '\r', '\n'], " ");
        }
    }
    bm_save(&all);
}

pub fn bookmark_clear() {
    let Some(p) = cur_path() else { return };
    let all: Vec<_> = bm_all().into_iter().filter(|b| b.0 != p).collect();
    bm_save(&all);
    mpv().cmd(&["show-text", &tr("ext.bm_cleared")]);
}

// ───────────── 播放完畢後動作、睡眠計時 ─────────────

/// 0＝不動作 1＝暫停 2＝關閉播放器 3＝睡眠 4＝休眠 5＝關機
pub const ACTIONS: &[&str] = &["ext.act_none", "ext.act_pause", "ext.act_quit", "ext.act_sleep", "ext.act_hibernate", "ext.act_shutdown"];
static AFTER: AtomicU32 = AtomicU32::new(0);
static TIMER_ACT: AtomicU32 = AtomicU32::new(0);
/// 睡眠計時的世代編號（重新設定時讓舊的計時失效）
static TIMER_GEN: AtomicU64 = AtomicU64::new(0);
static TIMER_END: AtomicU64 = AtomicU64::new(0);
pub const TIMER_MINUTES: &[u64] = &[15, 30, 45, 60, 90, 120];
pub const WM_APP_ACTION: u32 = WM_APP + 60;

pub fn after_action() -> u32 {
    AFTER.load(Ordering::Relaxed)
}

pub fn set_after_action(a: u32) {
    AFTER.store(a, Ordering::Relaxed);
    mpv().cmd(&["show-text", &trf("ext.after_set", &[&tr(ACTIONS[a as usize])])]);
}

/// 剩餘分鐘數（沒有計時時 None）
pub fn timer_left() -> Option<u64> {
    let end = TIMER_END.load(Ordering::Relaxed);
    if end == 0 {
        return None;
    }
    let now = now_secs();
    Some(end.saturating_sub(now).div_ceil(60))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 睡眠計時：minutes＝0 取消；時間到執行 action（預設暫停）
pub fn set_timer(minutes: u64, action: u32) {
    let gen = TIMER_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    if minutes == 0 {
        TIMER_END.store(0, Ordering::Relaxed);
        mpv().cmd(&["show-text", &tr("ext.timer_off")]);
        return;
    }
    TIMER_ACT.store(action, Ordering::Relaxed);
    TIMER_END.store(now_secs() + minutes * 60, Ordering::Relaxed);
    mpv().cmd(&["show-text", &trf("ext.timer_set", &[&minutes.to_string(), &tr(ACTIONS[action as usize])])]);
    let h = hmain() as isize;
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if TIMER_GEN.load(Ordering::Acquire) != gen {
            return;
        }
        if now_secs() >= TIMER_END.load(Ordering::Relaxed) {
            TIMER_END.store(0, Ordering::Relaxed);
            unsafe {
                PostMessageW(h as HWND, WM_APP_ACTION, TIMER_ACT.load(Ordering::Relaxed) as usize, 0);
            }
            return;
        }
    });
}

/// 播放清單播完（app.rs 偵測到 eof-reached 且是最後一個項目）
pub fn on_playlist_end() {
    let a = AFTER.load(Ordering::Relaxed);
    if a != 0 {
        unsafe {
            PostMessageW(hmain(), WM_APP_ACTION, a as usize, 0);
        }
    }
}

/// 在 UI 執行緒執行動作（WM_APP_ACTION）
pub fn run_action(a: u32) {
    let m = mpv();
    match a {
        1 => {
            let _ = m.set_prop("pause", "yes");
        }
        2 => m.cmd(&["quit"]),
        3 | 4 => {
            let _ = m.set_prop("pause", "yes");
            unsafe {
                windows_sys::Win32::System::Power::SetSuspendState(a == 4, false, false);
            }
        }
        5 => {
            let _ = m.set_prop("pause", "yes");
            // 留 60 秒，期間可執行 shutdown /a 取消
            let _ = std::process::Command::new("shutdown").args(["/s", "/t", "60"]).spawn();
            m.cmd(&["show-text", &tr("ext.shutdown_notice"), "15000"]);
        }
        _ => {}
    }
}

// ───────────── 開啟 DVD／藍光資料夾 ─────────────

pub fn open_disc() {
    let Some(dir) = pick_folder(hmain(), &tr("ext.disc_pick")) else { return };
    let p = std::path::PathBuf::from(&dir);
    let name = p.file_name().map(|n| n.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
    let m = mpv();
    if p.join("BDMV").is_dir() || name == "BDMV" {
        let root = if name == "BDMV" { p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone()) } else { p.clone() };
        let _ = m.set_prop("bluray-device", &root.to_string_lossy());
        m.cmd(&["loadfile", "bd://"]);
    } else if p.join("VIDEO_TS").is_dir() || name == "VIDEO_TS" {
        let root = if name == "VIDEO_TS" { p.parent().map(|x| x.to_path_buf()).unwrap_or(p.clone()) } else { p.clone() };
        let _ = m.set_prop("dvd-device", &root.to_string_lossy());
        m.cmd(&["loadfile", "dvd://"]);
    } else {
        // 一般資料夾：整個資料夾放進播放清單
        m.cmd(&["loadfile", &dir]);
    }
}

// ───────────── 跳至時間（Ctrl+G） ─────────────

const JUMP_CLASS: &str = "AmberPlayerJump";
static JUMP: AtomicIsize = AtomicIsize::new(0);
thread_local! {
    static JST: RefCell<Option<(HWND, HFONT)>> = const { RefCell::new(None) };
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(JUMP_CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(jump_proc),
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

/// 解析「1:23:45」「23:45」「90」（秒）「1h2m3s」「-10」（相對）等格式
pub fn parse_time(s: &str) -> Option<(f64, bool)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let (rel, body) = match s.chars().next() {
        Some('+') | Some('-') => (true, &s[1..]),
        _ => (false, s),
    };
    let neg = s.starts_with('-');
    let secs = if body.contains(':') {
        let mut t = 0.0;
        for part in body.split(':') {
            t = t * 60.0 + part.trim().parse::<f64>().ok()?;
        }
        t
    } else if body.chars().any(|c| matches!(c, 'h' | 'm' | 's' | 'H' | 'M' | 'S')) {
        let mut t = 0.0;
        let mut num = String::new();
        for c in body.chars() {
            match c.to_ascii_lowercase() {
                'h' => t += num.parse::<f64>().ok()? * 3600.0,
                'm' => t += num.parse::<f64>().ok()? * 60.0,
                's' => t += num.parse::<f64>().ok()?,
                c if c.is_ascii_digit() || c == '.' => {
                    num.push(c);
                    continue;
                }
                _ => return None,
            }
            num.clear();
        }
        if !num.is_empty() {
            t += num.parse::<f64>().ok()?;
        }
        t
    } else {
        body.parse::<f64>().ok()?
    };
    Some((if neg { -secs } else { secs }, rel))
}

pub fn open_jump() {
    let existing = JUMP.load(Ordering::Relaxed) as HWND;
    if !existing.is_null() {
        unsafe {
            SetForegroundWindow(existing);
        }
        return;
    }
    if mpv().get_bool("idle-active") {
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU;
        let mut rc = RECT { left: 0, top: 0, right: s(360), bottom: s(132) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let win = CreateWindowExW(
            0,
            w(JUMP_CLASS).as_ptr(),
            w(&tr("ext.jump_title")).as_ptr(),
            style,
            (pr.left + pr.right - ww) / 2,
            (pr.top + pr.bottom - wh) / 2,
            ww,
            wh,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        JUMP.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let m = mpv();
        let (t, dur) = (m.get_f64("time-pos").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0));
        put(create_ctrl(win, "STATIC", &trf("ext.jump_hint", &[&fmt_time(dur)]), 0, 0, 0, font), 16, 12, 330, 22);
        let edit = put(create_ctrl(win, "EDIT", &fmt_time(t), WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, 100, font), 16, 40, 328, 28);
        put(create_ctrl(win, "BUTTON", &tr("ext.jump_go"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 1, font), 160, 84, 88, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 256, 84, 88, 32);
        JST.with(|c| *c.borrow_mut() = Some((edit, font)));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(edit);
        SendMessageW(edit, 0x00B1, 0, -1); // EM_SETSEL 全選
    }
}

fn jump_submit(h: HWND) {
    let Some((edit, _)) = JST.with(|c| *c.borrow()) else { return };
    let text = get_text(edit);
    match parse_time(&text) {
        Some((t, rel)) => {
            mpv().cmd(&["seek", &format!("{t:.3}"), if rel { "relative" } else { "absolute" }]);
            unsafe {
                DestroyWindow(h);
            }
        }
        None => {
            msgbox(h, &tr("ext.jump_bad"), MB_ICONINFORMATION);
        }
    }
}

unsafe extern "system" fn jump_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                1 => jump_submit(h),
                2 => {
                    DestroyWindow(h);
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
            JUMP.store(0, Ordering::Relaxed);
            if let Some((_, f)) = JST.with(|c| c.borrow_mut().take()) {
                DeleteObject(f as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 對話框的 Enter／Esc（主訊息迴圈呼叫 IsDialogMessage 時用）
pub fn jump_hwnd() -> HWND {
    JUMP.load(Ordering::Relaxed) as HWND
}

#[cfg(test)]
mod adev_tests {
    use super::*;

    #[test]
    fn audio_device_cache_refresh_rules() {
        // 還沒問過：要問；問過不久：直接用；太舊：先用舊的、背景更新
        assert_eq!(adevs_state(None), (true, false));
        assert_eq!(adevs_state(Some(100)), (false, false));
        assert_eq!(adevs_state(Some(ADEVS_TTL_MS)), (false, true));
    }
}
