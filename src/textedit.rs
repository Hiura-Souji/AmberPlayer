//! 內建的文字編輯器：直接改設定檔（mpv.conf、input.conf、idle.ini、字型分類規則）用。
//! 以前是開記事本：主視窗設成「最上層」時記事本會被蓋在下面，存檔後也不會自動套用。
//! 這個視窗屬於主視窗，一定在它上面；存檔後能馬上套用的會直接套用。

use crate::app::hmain;
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, SetFocus, VK_CONTROL, VK_F3, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerTextEdit";
const IDC_EDIT: u32 = 100;
const IDC_FIND: u32 = 101;
const IDC_NEXT: u32 = 102;
const IDC_SAVE: u32 = 103;
const TIMER_POS: usize = 1;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;
const EM_SCROLLCARET: u32 = 0x00B7;
const EM_GETMODIFY: u32 = 0x00B8;
const EM_SETMODIFY: u32 = 0x00B9;
const EM_LINEINDEX: u32 = 0x00BB;
const EM_LINEFROMCHAR: u32 = 0x00C9;
const EM_SETLIMITTEXT: u32 = 0x00C5;
const EM_SETTABSTOPS: u32 = 0x00CB;

/// 編輯的是哪一種檔案：決定上面那行說明，以及存檔後要做什麼
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Mpv,
    Input,
    Idle,
    FontRules,
    /// 自訂主題看板人物的台詞（figure.txt）
    Lines,
}

#[derive(Clone, Copy, PartialEq)]
enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

struct S {
    win: HWND,
    edit: HWND,
    find: HWND,
    status: HWND,
    hint: HWND,
    next: HWND,
    save: HWND,
    close: HWND,
    path: PathBuf,
    kind: Kind,
    enc: Enc,
    /// 原本的檔案是不是只用 LF 換行（存檔時照原樣）
    lf_only: bool,
    font: HFONT,
    small: HFONT,
    mono: HFONT,
    /// 狀態列暫時顯示的訊息（存檔結果、找不到）還要顯示幾次計時
    note_ticks: u32,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}

static HWND_ED: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_ED.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        let cls = w(CLASS);
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    });
}

/// 讀檔：回傳（文字，換行一律是 CRLF；編碼；原本是不是只用 LF）
fn load(path: &Path) -> (String, Enc, bool) {
    let bytes = std::fs::read(path).unwrap_or_default();
    let (text, enc) = decode(&bytes);
    let lf_only = text.contains('\n') && !text.contains("\r\n");
    (text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n"), enc, lf_only)
}

fn decode(bytes: &[u8]) -> (String, Enc) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(rest).into_owned(), Enc::Utf8Bom);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let u: Vec<u16> = rest.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return (String::from_utf16_lossy(&u), Enc::Utf16Le);
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_string(), Enc::Utf8),
        // 不是 UTF-8：當成系統的 ANSI 編碼讀進來，存檔時轉成 UTF-8（mpv 的設定檔要用 UTF-8）
        Err(_) => (ansi_to_string(bytes), Enc::Utf8),
    }
}

fn ansi_to_string(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP};
    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), bytes.len() as i32, null_mut(), 0);
        if n <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut buf = vec![0u16; n as usize];
        MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), bytes.len() as i32, buf.as_mut_ptr(), n);
        String::from_utf16_lossy(&buf)
    }
}

fn encode(text: &str, enc: Enc, lf_only: bool) -> Vec<u8> {
    let t = if lf_only { text.replace("\r\n", "\n") } else { text.to_string() };
    match enc {
        Enc::Utf8 => t.into_bytes(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], t.as_bytes()].concat(),
        Enc::Utf16Le => [0xFF, 0xFE].into_iter().chain(t.encode_utf16().flat_map(|u| u.to_le_bytes())).collect(),
    }
}

/// 開啟編輯器。已經開著同一個檔案就把視窗帶到前面；開著別的檔案會先問要不要存檔
pub fn open(path: &Path, kind: Kind) {
    let old = hwnd();
    if !old.is_null() {
        if with(|s| s.path == path) == Some(true) {
            unsafe {
                ShowWindow(old, SW_RESTORE);
                SetForegroundWindow(old);
            }
            return;
        }
        if !try_close() {
            return;
        }
    }
    register();
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_OVERLAPPEDWINDOW & !WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&trf("te.title", &[&name])).as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, s(780), s(600), hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        HWND_ED.store(win as isize, Ordering::Relaxed);
        let face = crate::theme::font_face(&crate::theme::cur());
        let font = make_font(14, d, face);
        let small = make_font(12, d, face);
        // 等寬字型：設定檔對齊著看比較清楚；大小跟著「介面大小」
        let mono = make_font(15 * ui_font().1.max(70) / 100, d, "Consolas");
        let hint_key = match kind {
            Kind::Mpv => "te.hint_mpv",
            Kind::Input => "te.hint_input",
            Kind::Idle => "te.hint_idle",
            Kind::FontRules => "te.hint_fontrules",
            Kind::Lines => "te.hint_lines",
        };
        let hint = create_ctrl(win, "STATIC", &tr(hint_key).replace("\\n", "\n"), 0x80, 0, 0, small);
        let (text, enc, lf_only) = load(path);
        let edit = create_ctrl(
            win,
            "EDIT",
            "",
            WS_TABSTOP | WS_VSCROLL | WS_HSCROLL | (ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL | ES_WANTRETURN | ES_NOHIDESEL) as u32,
            WS_EX_CLIENTEDGE,
            IDC_EDIT,
            mono,
        );
        // 預設上限只有 3 萬字，設定檔加上註解可能超過
        SendMessageW(edit, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
        let tab: u32 = 16;
        SendMessageW(edit, EM_SETTABSTOPS, 1, &tab as *const u32 as isize);
        set_text(edit, &text);
        SendMessageW(edit, EM_SETMODIFY, 0, 0);
        let find = create_ctrl(win, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, IDC_FIND, font);
        let cue = w(&tr("te.find_cue"));
        SendMessageW(find, windows_sys::Win32::UI::Controls::EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        let next = create_ctrl(win, "BUTTON", &tr("te.find_next"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_NEXT, font);
        let status = create_ctrl(win, "STATIC", "", 0x80 | 0x200 | 0x4000, 0, 0, small);
        let save = create_ctrl(win, "BUTTON", &tr("te.save"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SAVE, font);
        crate::skin::set_kind(save, crate::skin::KIND_PRIMARY);
        let close = create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font);
        ST.with(|c| {
            *c.borrow_mut() = Some(S { win, edit, find, status, hint, next, save, close, path: path.to_path_buf(), kind, enc, lf_only, font, small, mono, note_ticks: 0 });
        });
        layout(win);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        SetTimer(win, TIMER_POS, 200, None);
        SetFocus(edit);
        SendMessageW(edit, EM_SETSEL, 0, 0);
        update_status();
    }
}

unsafe fn layout(win: HWND) {
    let Some((edit, find, status, hint, next, save, close)) = with(|s| (s.edit, s.find, s.status, s.hint, s.next, s.save, s.close)) else { return };
    let d = dpi_of(win);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(win, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    let m = s(12);
    MoveWindow(hint, m, s(10), cw - m * 2, s(36), 1);
    let by = ch - s(44);
    MoveWindow(edit, m, s(52), cw - m * 2, (by - s(52) - s(10)).max(s(40)), 1);
    MoveWindow(find, m, by + s(2), s(190), s(28), 1);
    MoveWindow(next, m + s(196), by, s(104), s(32), 1);
    let right = cw - m;
    MoveWindow(close, right - s(96), by, s(96), s(32), 1);
    MoveWindow(save, right - s(96) * 2 - s(8), by, s(96), s(32), 1);
    let sx = m + s(196) + s(104) + s(12);
    MoveWindow(status, sx, by, (right - s(96) * 2 - s(20) - sx).max(0), s(32), 1);
}

fn modified() -> bool {
    with(|s| unsafe { SendMessageW(s.edit, EM_GETMODIFY, 0, 0) != 0 }).unwrap_or(false)
}

/// 狀態列：目前在第幾行第幾欄、有沒有還沒存的修改
fn update_status() {
    let Some((edit, status)) = with(|s| (s.edit, s.status)) else { return };
    unsafe {
        let mut start: u32 = 0;
        SendMessageW(edit, EM_GETSEL, &mut start as *mut u32 as usize, 0);
        let line = SendMessageW(edit, EM_LINEFROMCHAR, start as usize, 0);
        let col = start as isize - SendMessageW(edit, EM_LINEINDEX, line as usize, 0);
        let mut t = trf("te.pos", &[&(line + 1).to_string(), &(col + 1).to_string()]);
        if modified() {
            t.push_str("　·　");
            t.push_str(&tr("te.modified"));
        }
        if get_text(status) != t {
            set_text(status, &t);
        }
    }
}

/// 狀態列暫時顯示一句話（幾秒後換回行列位置）
fn note(text: &str) {
    if let Some(status) = with(|s| {
        s.note_ticks = 20;
        s.status
    }) {
        set_text(status, text);
    }
}

/// 存檔；成功回傳 true。存檔後依檔案種類套用
fn save() -> bool {
    let Some((edit, path, kind, enc, lf_only, win)) = with(|s| (s.edit, s.path.clone(), s.kind, s.enc, s.lf_only, s.win)) else { return false };
    let text = get_text(edit);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = write_atomic(&path, &encode(&text, enc, lf_only)) {
        msgbox(win, &trf("te.save_fail", &[&e.to_string()]), MB_ICONWARNING);
        return false;
    }
    unsafe {
        SendMessageW(edit, EM_SETMODIFY, 0, 0);
    }
    let msg = match kind {
        // mpv.conf：不在執行中重新載入（音量、字幕等會被設定檔的值蓋回去），下次啟動生效
        Kind::Mpv => {
            crate::prefs::conf_changed();
            tr("te.saved_restart")
        }
        // input.conf：新版 mpv 可以直接重新載入；不行的話下次啟動生效
        Kind::Input => {
            let p = path.to_string_lossy().into_owned();
            if crate::app::mpv().command(&["load-input-conf", &p]).is_ok() {
                tr("te.saved_applied")
            } else {
                tr("te.saved_restart")
            }
        }
        Kind::Idle => {
            crate::idlecfg::file_saved();
            crate::idlecfg::redraw();
            crate::prefs::idle_rebuild();
            tr("te.saved_applied")
        }
        Kind::FontRules => tr("te.saved"),
        // 台詞：重新讀一次，下次點人物就說新的
        Kind::Lines => {
            crate::figure::reload();
            crate::idlecfg::redraw();
            tr("te.saved_applied")
        }
    };
    note(&msg);
    true
}

/// 要關視窗：有還沒存的修改先問。回傳 false＝使用者按了取消，視窗還開著
fn try_close() -> bool {
    let win = hwnd();
    if win.is_null() {
        return true;
    }
    if modified() {
        let name = with(|s| s.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).unwrap_or_default();
        match msgbox(win, &trf("te.ask_save", &[&name]), MB_YESNOCANCEL | MB_ICONQUESTION) {
            IDYES => {
                if !save() {
                    return false;
                }
            }
            IDNO => {}
            _ => return false,
        }
    }
    unsafe {
        DestroyWindow(win);
    }
    true
}

/// 程式要結束了：編輯器開著而且有還沒存的修改就先問。回傳 false＝使用者按了取消，不要結束
pub fn close_for_exit() -> bool {
    try_close()
}

/// 英文字母不分大小寫（一個 UTF-16 單位對一個，位置才對得上編輯框裡的文字）
fn fold(t: &str) -> Vec<u16> {
    t.encode_utf16().map(|u| if (b'A' as u16..=b'Z' as u16).contains(&u) { u + 32 } else { u }).collect()
}

/// 在 hay 裡從 from 開始找 needle（找到最後會從頭再找一次）
fn find_from(hay: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    let at = |start: usize, end: usize| (start..end).find(|i| hay[*i..].starts_with(needle));
    let last = hay.len() - needle.len() + 1;
    at(from.min(last), last).or_else(|| at(0, from.min(last)))
}

fn find_next() {
    let Some((edit, find)) = with(|s| (s.edit, s.find)) else { return };
    let needle = get_text(find);
    if needle.is_empty() {
        unsafe {
            SetFocus(find);
        }
        return;
    }
    unsafe {
        let hay = fold(&get_text(edit));
        let n = fold(&needle);
        let (mut a, mut b) = (0u32, 0u32);
        SendMessageW(edit, EM_GETSEL, &mut a as *mut u32 as usize, &mut b as *mut u32 as isize);
        match find_from(&hay, &n, b as usize) {
            Some(i) => {
                SendMessageW(edit, EM_SETSEL, i, (i + n.len()) as isize);
                SendMessageW(edit, EM_SCROLLCARET, 0, 0);
            }
            None => note(&trf("te.not_found", &[&needle])),
        }
    }
}

/// 主訊息迴圈呼叫：Ctrl+S 存檔、Ctrl+F 找、F3 找下一個，其餘照對話框的方式處理（Tab、Esc）
pub fn pre_translate(msg: &MSG) -> bool {
    let win = hwnd();
    if win.is_null() {
        return false;
    }
    unsafe {
        if msg.hwnd != win && IsChild(win, msg.hwnd) == 0 {
            return false;
        }
        if msg.message == WM_KEYDOWN {
            let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
            let Some((edit, find)) = with(|s| (s.edit, s.find)) else { return false };
            let key = msg.wParam as u16;
            if ctrl && key == b'S' as u16 {
                save();
                return true;
            }
            if ctrl && key == b'F' as u16 {
                SetFocus(find);
                SendMessageW(find, EM_SETSEL, 0, -1);
                return true;
            }
            if ctrl && key == b'A' as u16 && GetFocus() == edit {
                SendMessageW(edit, EM_SETSEL, 0, -1);
                return true;
            }
            if key == VK_F3 || (key == VK_RETURN && GetFocus() == find) {
                find_next();
                return true;
            }
        }
        IsDialogMessageW(win, msg) != 0
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC => {
            // 上面的說明、下面的狀態用次要色
            let r = crate::skin::handle(h, msg, wp, lp).unwrap_or(0);
            if with(|s| lp as HWND == s.hint || lp as HWND == s.status) == Some(true) {
                SetTextColor(wp as HDC, crate::skin::pal().dim);
            }
            return r;
        }
        _ => {
            if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
                return r;
            }
        }
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_SAVE => {
                    save();
                }
                IDC_NEXT => find_next(),
                // Esc、關閉
                2 => {
                    try_close();
                }
                _ => {}
            }
            0
        }
        WM_TIMER if wp == TIMER_POS => {
            // 暫時的訊息顯示夠久了才換回行列位置
            let showing_note = with(|s| {
                if s.note_ticks > 0 {
                    s.note_ticks -= 1;
                }
                s.note_ticks > 0
            })
            .unwrap_or(false);
            if !showing_note {
                update_status();
            }
            0
        }
        WM_SIZE => {
            layout(h);
            0
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(lp as *mut MINMAXINFO);
            let d = dpi_of(h);
            mm.ptMinTrackSize = POINT { x: sc(560, d), y: sc(320, d) };
            0
        }
        WM_CLOSE => {
            try_close();
            0
        }
        WM_DESTROY => {
            KillTimer(h, TIMER_POS);
            HWND_ED.store(0, Ordering::Relaxed);
            if let Some(s) = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                for f in [s.font, s.small, s.mono] {
                    DeleteObject(f as _);
                }
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodings_round_trip() {
        // UTF-8、有 BOM、UTF-16：讀進來再存回去，內容和編碼都不變
        for (bytes, enc) in [
            ("volume=80\r\n# 註解\r\n".as_bytes().to_vec(), Enc::Utf8),
            ([&[0xEF, 0xBB, 0xBF][..], "字幕=開\r\n".as_bytes()].concat(), Enc::Utf8Bom),
            ([0xFF, 0xFE].into_iter().chain("a=b\r\n中".encode_utf16().flat_map(|u| u.to_le_bytes())).collect::<Vec<u8>>(), Enc::Utf16Le),
        ] {
            let (text, e) = decode(&bytes);
            assert!(e == enc);
            assert_eq!(encode(&text, e, false), bytes);
        }
    }

    #[test]
    fn lf_files_stay_lf() {
        // 只用 LF 換行的檔案：編輯框裡是 CRLF，存回去還是 LF
        let src = "a=1\nb=2\n";
        let (t, enc) = decode(src.as_bytes());
        let shown = t.replace("\r\n", "\n").replace('\n', "\r\n");
        assert_eq!(shown, "a=1\r\nb=2\r\n");
        assert_eq!(encode(&shown, enc, true), src.as_bytes());
    }

    #[test]
    fn find_wraps_and_ignores_case() {
        let hay = fold("Volume=80\r\nvolume-max=130");
        let n = fold("VOLUME");
        assert_eq!(find_from(&hay, &n, 0), Some(0));
        assert_eq!(find_from(&hay, &n, 1), Some(11));
        // 後面沒有了：從頭再找
        assert_eq!(find_from(&hay, &n, 12), Some(0));
        assert_eq!(find_from(&hay, &fold("沒有"), 0), None);
        assert_eq!(find_from(&hay, &fold(""), 0), None);
    }
}
