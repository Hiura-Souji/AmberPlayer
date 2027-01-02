//! 快捷鍵設定（PotPlayer 式）：列出常用功能與目前按鍵，雙擊後直接按下新按鍵即可。
//! 結果寫回 input.conf（保留其他行與註解），並用 keybind 指令立即生效，不必重開。

use crate::app::{hmain, mpv};
use crate::conf;
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// （語言鍵, mpv 指令）
const ACTIONS: &[(&str, &str)] = &[
    ("key.pause", "script-message rs-playpause"),
    ("key.stop", "stop"),
    ("key.fullscreen", "cycle fullscreen"),
    ("key.exit_fs", "set fullscreen no"),
    ("key.seek_b5", "osd-msg-bar seek -5"),
    ("key.seek_f5", "osd-msg-bar seek 5"),
    ("key.seek_b30", "osd-msg-bar seek -30"),
    ("key.seek_f30", "osd-msg-bar seek 30"),
    ("key.vol_up", "no-osd add volume 5"),
    ("key.vol_dn", "no-osd add volume -5"),
    ("key.mute", "no-osd cycle mute"),
    ("key.prev", "playlist-prev"),
    ("key.next", "playlist-next"),
    ("key.chap_prev", "osd-msg add chapter -1"),
    ("key.chap_next", "osd-msg add chapter 1"),
    ("key.frame_next", "frame-step"),
    ("key.frame_prev", "frame-back-step"),
    ("key.speed_up", "osd-msg add speed 0.1"),
    ("key.speed_dn", "osd-msg add speed -0.1"),
    ("key.speed_reset", "osd-msg set speed 1"),
    ("key.ab", "ab-loop"),
    ("key.sub_cycle", "cycle sub"),
    ("key.audio_cycle", "cycle audio"),
    ("key.sub_vis", "cycle sub-visibility"),
    ("key.sdelay_up", "osd-msg add sub-delay 0.1"),
    ("key.sdelay_dn", "osd-msg add sub-delay -0.1"),
    ("key.adelay_up", "osd-msg add audio-delay 0.1"),
    ("key.adelay_dn", "osd-msg add audio-delay -0.1"),
    ("key.shot", "screenshot"),
    ("key.shot_video", "screenshot video"),
    ("key.ontop", "cycle ontop"),
    ("key.zoom_in", "add video-zoom 0.1"),
    ("key.zoom_out", "add video-zoom -0.1"),
    ("key.rotate", "cycle-values video-rotate 90 180 270 0"),
    ("key.open", "script-message rs-open"),
    ("key.open_url", "script-message rs-open-url"),
    ("key.settings", "script-message rs-settings"),
    ("key.playlist", "script-message rs-playlist"),
    ("key.adjust", "script-message rs-adjust"),
    ("key.mini", "script-message rs-mini"),
    ("key.jump", "script-message rs-jump"),
    ("key.bookmark", "script-message rs-bookmark"),
    ("key.menu", "script-message rs-menu"),
    ("key.info", "script-message rs-stats"),
    ("key.mediainfo", "script-message rs-info"),
    ("key.shot_clip", "script-message rs-shot-clip"),
    ("key.skip_secs", "script-message rs-skip"),
    ("key.karaoke", "script-message rs-karaoke"),
    ("key.ai_karaoke", "script-message rs-ai-karaoke"),
    ("key.palette", "script-message rs-palette"),
    ("key.help", "script-message rs-help"),
    ("key.translate", "script-message rs-translate"),
    ("key.quit", "quit"),
];

/// 動作名稱（key. 後面那一段，例如 pause）→ mpv 指令；滑鼠按鍵的動作設定和快捷鍵用同一張表
pub fn action_command(id: &str) -> Option<&'static str> {
    ACTIONS.iter().find(|(k, _)| k.strip_prefix("key.") == Some(id)).map(|(_, c)| *c)
}

/// 琥珀影音內建（沒寫在 input.conf 也有效）的按鍵
const BUILTIN: &[(&str, &str)] = &[
    ("F5", "script-message rs-settings"),
    ("F6", "script-message rs-playlist"),
    ("Ctrl+o", "script-message rs-open"),
    ("Ctrl+u", "script-message rs-open-url"),
    ("F7", "script-message rs-adjust"),
    ("Ctrl+m", "script-message rs-mini"),
    ("Ctrl+g", "script-message rs-jump"),
    ("Ctrl+i", "script-message rs-info"),
    ("Ctrl+b", "script-message rs-bookmark"),
    ("F1", "script-message rs-palette"),
    ("Ctrl+k", "script-message rs-palette"),
    ("Shift+F1", "script-message rs-help"),
    (".", "frame-step"),
    (",", "frame-back-step"),
];

fn norm_cmd(c: &str) -> String {
    c.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// input.conf：（按鍵, 指令）
fn read_binds() -> Vec<(String, String)> {
    let text = std::fs::read_to_string(conf::input_conf_path()).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let t = l.trim().trim_start_matches('\u{feff}');
            if t.is_empty() || t.starts_with('#') {
                return None;
            }
            let (k, c) = t.split_once(char::is_whitespace)?;
            let c = c.split(" #").next().unwrap_or(c).trim();
            Some((k.to_string(), c.to_string()))
        })
        .collect()
}

/// 某功能目前的按鍵
fn keys_for(cmd: &str, binds: &[(String, String)]) -> Vec<String> {
    let n = norm_cmd(cmd);
    let mut v: Vec<String> = binds.iter().filter(|(_, c)| norm_cmd(c) == n).map(|(k, _)| k.clone()).collect();
    // 沒載入 uosc 時，指向 uosc 的按鍵等於沒定義（和實際綁定按鍵時同一個規則）
    let dead = crate::app::no_uosc();
    let bound: Vec<String> = binds.iter().filter(|(_, c)| !(dead && conf::is_uosc_cmd(c))).map(|(k, _)| conf::normalize_key(k)).collect();
    for (k, c) in BUILTIN {
        if norm_cmd(c) == n && !bound.contains(&conf::normalize_key(k)) && !v.iter().any(|x| conf::normalize_key(x) == conf::normalize_key(k)) {
            v.push(k.to_string());
        }
    }
    v
}

/// 寫回 input.conf：移除此功能原本的按鍵與新按鍵原本的用途，再加上新的
fn save_bind(cmd: &str, new_keys: &[String]) -> Result<(), String> {
    let path = conf::input_conf_path();
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let n = norm_cmd(cmd);
    let newn: Vec<String> = new_keys.iter().map(|k| conf::normalize_key(k)).collect();
    let mut out: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    for l in text.lines() {
        let t = l.trim().trim_start_matches('\u{feff}');
        if !t.is_empty() && !t.starts_with('#') {
            if let Some((k, c)) = t.split_once(char::is_whitespace) {
                let c = c.split(" #").next().unwrap_or(c).trim();
                if norm_cmd(c) == n || newn.contains(&conf::normalize_key(k)) {
                    removed.push(k.to_string());
                    continue;
                }
            }
        }
        out.push(l.to_string());
    }
    for k in new_keys {
        out.push(format!("{k:<15} {cmd}"));
    }
    // 內建按鍵被拿掉時，用 ignore 蓋掉，避免琥珀影音下次啟動又加回去
    for (k, c) in BUILTIN {
        if norm_cmd(c) == n && !newn.contains(&conf::normalize_key(k)) {
            out.push(format!("{k:<15} ignore"));
            removed.push(k.to_string());
        }
    }
    std::fs::write(&path, out.join("\r\n") + "\r\n").map_err(|e| e.to_string())?;
    let m = mpv();
    for k in &removed {
        let _ = m.command(&["keybind", k, "ignore"]);
    }
    for k in new_keys {
        let _ = m.command(&["keybind", k, cmd]);
    }
    Ok(())
}

// ───────────── 按鍵名稱（mpv 格式） ─────────────

fn vk_name(vk: u32, shift: bool) -> Option<String> {
    let s = match vk {
        0x08 => "BS",
        0x09 => "TAB",
        0x0D => "ENTER",
        0x1B => "ESC",
        0x20 => "SPACE",
        0x21 => "PGUP",
        0x22 => "PGDWN",
        0x23 => "END",
        0x24 => "HOME",
        0x25 => "LEFT",
        0x26 => "UP",
        0x27 => "RIGHT",
        0x28 => "DOWN",
        0x2D => "INS",
        0x2E => "DEL",
        0x60..=0x69 => return Some(format!("KP{}", vk - 0x60)),
        0x6A => "KP_MULTIPLY",
        0x6B => "KP_ADD",
        0x6D => "KP_SUBTRACT",
        0x6E => "KP_DEC",
        0x6F => "KP_DIVIDE",
        0x70..=0x87 => return Some(format!("F{}", vk - 0x6F)),
        0xB0 => "NEXT",
        0xB1 => "PREV",
        0xB2 => "STOP",
        0xB3 => "PLAYPAUSE",
        0xAD => "MUTE",
        0xAE => "VOLUME_DOWN",
        0xAF => "VOLUME_UP",
        0x30..=0x39 | 0x41..=0x5A => {
            let c = char::from_u32(vk)?;
            return Some(if vk >= 0x41 && !shift { c.to_ascii_lowercase().to_string() } else { c.to_string() });
        }
        _ => {
            // 標點：依目前鍵盤配置取得字元（含 Shift）
            let mut state = [0u8; 256];
            if shift {
                state[0x10] = 0x80;
            }
            let mut buf = [0u16; 4];
            let sc = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) };
            let n = unsafe { ToUnicode(vk, sc, state.as_ptr(), buf.as_mut_ptr(), 4, 0) };
            if n == 1 {
                let c = char::from_u32(buf[0] as u32)?;
                if c.is_ascii_graphic() {
                    return Some(match c {
                        '#' => "SHARP".into(),
                        _ => c.to_string(),
                    });
                }
            }
            return None;
        }
    };
    Some(s.to_string())
}

fn combo(vk: u32) -> Option<String> {
    if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0..=0xA5) {
        return None;
    }
    let down = |k: i32| unsafe { GetKeyState(k) as u16 & 0x8000 != 0 };
    let (ctrl, alt, shift) = (down(0x11), down(0x12), down(0x10));
    let letter_or_char = (0x41..=0x5A).contains(&vk) || !(matches!(vk, 0x08..=0x2E | 0x60..=0x87 | 0xAD..=0xB3) || (0x30..=0x39).contains(&vk));
    let base = vk_name(vk, shift)?;
    let mut s = String::new();
    if ctrl {
        s.push_str("Ctrl+");
    }
    if alt {
        s.push_str("Alt+");
    }
    // 字母與標點的 Shift 已反映在字元上（A、>），其他鍵才加 Shift+
    if shift && !letter_or_char {
        s.push_str("Shift+");
    }
    s.push_str(&base);
    Some(s)
}

// ───────────── 視窗 ─────────────

const CLASS: &str = "AmberPlayerKeys";
const IDC_LIST: u32 = 100;
const IDC_SET: u32 = 101;
const IDC_ADD: u32 = 102;
const IDC_CLEAR: u32 = 103;
const IDC_EDIT_FILE: u32 = 104;
const IDC_HINT: u32 = 105;

struct K {
    list: HWND,
    hint: HWND,
    font: HFONT,
    /// 等待按鍵：（列, 是否追加）
    capture: Option<(usize, bool)>,
}

thread_local! {
    static ST: RefCell<Option<K>> = const { RefCell::new(None) };
}
static HWND_KEYS: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_KEYS.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut K) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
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
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn open() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(620), bottom: s(560) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("key.title")).as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_KEYS.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let hint = put(create_ctrl(win, "STATIC", &tr("key.hint"), 0x80, 0, IDC_HINT, font), 16, 10, 588, 40);
        let list = put(
            create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS | LVS_SINGLESEL, WS_EX_CLIENTEDGE, IDC_LIST, font),
            16,
            54,
            588,
            440,
        );
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("key.col_action", 330), ("key.col_key", 230)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = s(*wd);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        put(create_ctrl(win, "BUTTON", &tr("key.set"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SET, font), 16, 508, 110, 34);
        put(create_ctrl(win, "BUTTON", &tr("key.add"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_ADD, font), 132, 508, 110, 34);
        put(create_ctrl(win, "BUTTON", &tr("key.clear"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_CLEAR, font), 248, 508, 100, 34);
        put(create_ctrl(win, "BUTTON", &tr("key.edit_file"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_EDIT_FILE, font), 354, 508, 140, 34);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 504, 508, 100, 34);
        ST.with(|c| *c.borrow_mut() = Some(K { list, hint, font, capture: None }));
        fill();
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn fill() {
    let Some(list) = with(|k| k.list) else { return };
    let binds = read_binds();
    unsafe {
        let top = SendMessageW(list, LVM_GETTOPINDEX, 0, 0);
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        for (i, (name, cmd)) in ACTIONS.iter().enumerate() {
            let t = w(&tr(name));
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.iItem = i as i32;
            it.pszText = t.as_ptr() as *mut u16;
            let r = SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize) as usize;
            let keys = keys_for(cmd, &binds).join("、");
            let k = w(&keys);
            let mut sub: LVITEMW = std::mem::zeroed();
            sub.iSubItem = 1;
            sub.pszText = k.as_ptr() as *mut u16;
            SendMessageW(list, LVM_SETITEMTEXTW, r, &sub as *const _ as isize);
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        SendMessageW(list, LVM_ENSUREVISIBLE, (top as usize + 10).min(ACTIONS.len() - 1), 0);
        SendMessageW(list, LVM_ENSUREVISIBLE, top as usize, 0);
        InvalidateRect(list, null(), 1);
    }
}

fn selected() -> Option<usize> {
    let list = with(|k| k.list)?;
    let i = unsafe { SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) };
    usize::try_from(i).ok()
}

fn start_capture(append: bool) {
    let Some(i) = selected() else { return };
    let Some((hint, list)) = with(|k| {
        k.capture = Some((i, append));
        (k.hint, k.list)
    }) else {
        return;
    };
    set_text(hint, &trf("key.press", &[&tr(ACTIONS[i].0)]));
    unsafe {
        SetFocus(list);
    }
}

fn end_capture() {
    if let Some(hint) = with(|k| {
        k.capture = None;
        k.hint
    }) {
        set_text(hint, &tr("key.hint"));
    }
}

/// 擷取中的按鍵（list 的子類別程序轉來）
fn on_key(vk: u32) -> bool {
    let Some(Some((i, append))) = with(|k| k.capture) else { return false };
    let Some(key) = combo(vk) else { return true };
    end_capture();
    let (_, cmd) = ACTIONS[i];
    let binds = read_binds();
    // 已被別的功能使用：確認後改過來
    let nk = conf::normalize_key(&key);
    if let Some((_, other)) = binds.iter().find(|(k, c)| conf::normalize_key(k) == nk && norm_cmd(c) != norm_cmd(cmd)) {
        let name = ACTIONS.iter().find(|(_, c)| norm_cmd(c) == norm_cmd(other)).map(|(n, _)| tr(n)).unwrap_or_else(|| other.clone());
        if msgbox(hwnd(), &trf("key.conflict", &[&key, &name]), MB_YESNO | MB_ICONQUESTION) != IDYES {
            return true;
        }
    }
    let mut keys = if append { keys_for(cmd, &binds) } else { Vec::new() };
    if !keys.iter().any(|k| conf::normalize_key(k) == nk) {
        keys.push(key);
    }
    if let Err(e) = save_bind(cmd, &keys) {
        msgbox(hwnd(), &e, MB_ICONWARNING);
    }
    fill();
    true
}

fn clear_selected() {
    let Some(i) = selected() else { return };
    if let Err(e) = save_bind(ACTIONS[i].1, &[]) {
        msgbox(hwnd(), &e, MB_ICONWARNING);
    }
    fill();
}

/// 主訊息迴圈呼叫：擷取按鍵時攔下鍵盤訊息
pub fn pre_translate(msg: &MSG) -> bool {
    let h = hwnd();
    if h.is_null() || !matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        return false;
    }
    if msg.hwnd != h && unsafe { GetParent(msg.hwnd) } != h {
        return false;
    }
    if with(|k| k.capture.is_some()) != Some(true) {
        // 不在擷取：Enter＝設定、Delete＝清除
        match msg.wParam as u32 {
            0x0D => {
                start_capture(false);
                return true;
            }
            0x2E => {
                clear_selected();
                return true;
            }
            _ => return false,
        }
    }
    on_key(msg.wParam as u32)
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_SET => start_capture(false),
                IDC_ADD => start_capture(true),
                IDC_CLEAR => clear_selected(),
                IDC_EDIT_FILE => crate::textedit::open(&conf::input_conf_path(), crate::textedit::Kind::Input),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom as u32 == IDC_LIST && hdr.code == NM_DBLCLK {
                start_capture(false);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_KEYS.store(0, Ordering::Relaxed);
            if let Some(k) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(k.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
