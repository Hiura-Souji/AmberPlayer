//! 兩個小視窗，取代原本「用記事本開文字檔」的做法：
//! 彈幕遮蔽關鍵字（一個個標籤，可以加、可以按 × 移除）、區網常用資料夾（清單＋名稱、路徑欄位）。
//! 按「確定」才寫回檔案；檔案開頭的註解行會保留。

use crate::app::hmain;
use crate::gfx::{argb, mix, G};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::SetScrollInfo;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_UP};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WORDS_CLASS: &str = "AmberPlayerWords";
const CHIPS_CLASS: &str = "AmberPlayerChips";
const PLACES_CLASS: &str = "AmberPlayerPlaces";
const IDC_CHIPS: u32 = 100;
const IDC_INPUT: u32 = 101;
const IDC_ADD: u32 = 102;
const IDC_LIST: u32 = 110;
const IDC_NAME: u32 = 111;
const IDC_PATH: u32 = 112;
const IDC_BROWSE: u32 = 113;
const IDC_NEW: u32 = 114;
const IDC_REMOVE: u32 = 115;
const IDC_UP: u32 = 116;
const IDC_DOWN: u32 = 117;
/// 標籤那一塊告訴視窗「內容變了」
const WM_CHIPS_CHANGED: u32 = WM_APP + 1;
/// 給標籤容器：拿掉第 wParam 個（按鈕自己還在處理訊息時不能當場把它銷毀，所以用排隊的）
const WM_CHIPS_REMOVE: u32 = WM_APP + 2;
/// 每個標籤是一個真正的按鈕（螢幕閱讀程式讀得到「移除 某某」），編號＝這個基數＋第幾個
const CHIP_ID: i32 = 3000;

static HWND_WORDS: AtomicIsize = AtomicIsize::new(0);
static HWND_PLACES: AtomicIsize = AtomicIsize::new(0);

pub fn words_hwnd() -> HWND {
    HWND_WORDS.load(Ordering::Relaxed) as HWND
}

pub fn places_hwnd() -> HWND {
    HWND_PLACES.load(Ordering::Relaxed) as HWND
}

/// 檔案開頭到第一個非註解行之前的註解（; 或 # 開頭）和空行：存檔時原樣寫回去
fn header_of(text: &str) -> String {
    let mut out = String::new();
    for l in text.lines() {
        let t = l.trim().trim_start_matches('\u{feff}');
        if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
            out.push_str(l.trim_end());
            out.push_str("\r\n");
        } else {
            break;
        }
    }
    out
}

fn register(class: &str, proc_: WNDPROC) {
    unsafe {
        let cls = w(class);
        let hinst = GetModuleHandleW(null());
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: proc_,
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
        // 重複註冊會失敗，沒關係
        RegisterClassExW(&wc);
    }
}

/// 建立置中在主視窗上的對話框（內容大小 cw×ch，100% 時的像素）
unsafe fn make_window(class: &str, title: &str, cw: i32, ch: i32) -> HWND {
    let d = dpi_of(hmain());
    let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
    let mut rc = RECT { left: 0, top: 0, right: sc(cw, d), bottom: sc(ch, d) };
    windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
    CreateWindowExW(0, w(class).as_ptr(), w(title).as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, rc.right - rc.left, rc.bottom - rc.top, hmain(), null_mut(), GetModuleHandleW(null()), null())
}

// ───────────── 彈幕遮蔽關鍵字 ─────────────

struct Words {
    chips: HWND,
    input: HWND,
    count: HWND,
    hint: HWND,
    font: HFONT,
    small: HFONT,
    path: PathBuf,
    on_saved: fn(),
}

/// 標籤那一塊的狀態（一次只會開一個）
#[derive(Default)]
struct Chips {
    words: Vec<String>,
    /// 每個標籤的位置（整塊的座標，沒扣掉捲動）
    rects: Vec<RECT>,
    /// 上次焦點在哪一個（按 Tab 進來時停在這裡）
    focus: usize,
    scroll: i32,
    content_h: i32,
}

thread_local! {
    static WORDS: RefCell<Option<Words>> = const { RefCell::new(None) };
    static CHIPS: RefCell<Chips> = RefCell::new(Chips::default());
}

/// 關鍵字清單（檔案裡註解以外的每一行；去掉重複和空白）
fn parse_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in text.lines() {
        let t = l.trim().trim_start_matches('\u{feff}');
        if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if !out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            out.push(t.to_string());
        }
    }
    out
}

/// 開啟「遮蔽關鍵字」視窗。path＝關鍵字檔（一行一個）；template＝檔案不存在時開頭要寫的說明；
/// on_saved＝按確定、寫好檔案之後要做的事（重新整理彈幕）
pub fn open_words(path: &Path, template: &str, on_saved: fn()) {
    let old = words_hwnd();
    if !old.is_null() {
        unsafe {
            ShowWindow(old, SW_RESTORE);
            SetForegroundWindow(old);
        }
        return;
    }
    register(WORDS_CLASS, Some(words_proc));
    register(CHIPS_CLASS, Some(chips_proc));
    unsafe {
        let win = make_window(WORDS_CLASS, &tr("dm.block_title"), 520, 430);
        if win.is_null() {
            return;
        }
        HWND_WORDS.store(win as isize, Ordering::Relaxed);
        let d = dpi_of(win);
        let s = |v: i32| sc(v, d);
        let face = crate::theme::font_face(&crate::theme::cur());
        let font = make_font(14, d, face);
        let small = make_font(12, d, face);
        let text = std::fs::read_to_string(path).unwrap_or_else(|_| template.to_string());
        CHIPS.with(|c| *c.borrow_mut() = Chips { words: parse_words(&text), ..Default::default() });
        let hint = create_ctrl(win, "STATIC", &tr("dm.block_hint"), 0x80, 0, 0, small);
        MoveWindow(hint, s(16), s(12), s(488), s(34), 0);
        // 容器自己不接焦點；裡面每個關鍵字是一個按鈕
        let chips = create_ctrl(win, CHIPS_CLASS, &tr("dm.block_title"), WS_VSCROLL | WS_CLIPCHILDREN, WS_EX_CONTROLPARENT | WS_EX_CLIENTEDGE, IDC_CHIPS, font);
        MoveWindow(chips, s(16), s(52), s(488), s(264), 0);
        let input = create_ctrl(win, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, IDC_INPUT, font);
        MoveWindow(input, s(16), s(328), s(384), s(28), 0);
        let cue = w(&tr("dm.block_cue"));
        SendMessageW(input, windows_sys::Win32::UI::Controls::EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        let add = create_ctrl(win, "BUTTON", &tr("dm.block_add"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_ADD, font);
        MoveWindow(add, s(408), s(326), s(96), s(32), 0);
        let count = create_ctrl(win, "STATIC", "", 0x80 | 0x200, 0, 0, small);
        MoveWindow(count, s(16), s(382), s(260), s(32), 0);
        let ok = create_ctrl(win, "BUTTON", &tr("pf.ok"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 1, font);
        MoveWindow(ok, s(304), s(382), s(96), s(32), 0);
        let cancel = create_ctrl(win, "BUTTON", &tr("pf.cancel"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font);
        MoveWindow(cancel, s(408), s(382), s(96), s(32), 0);
        WORDS.with(|c| *c.borrow_mut() = Some(Words { chips, input, count, hint, font, small, path: path.to_path_buf(), on_saved }));
        chips_layout(chips);
        words_count();
        crate::skin::apply(win);
        crate::skin::frame_like_edit(chips);
        crate::skin::theme_scrollbars(chips);
        crate::skin::show_ready(win);
        SetFocus(input);
    }
}

fn words_count() {
    let n = CHIPS.with(|c| c.borrow().words.len());
    if let Some(h) = WORDS.with(|c| c.borrow().as_ref().map(|x| x.count)) {
        set_text(h, &trf("dm.block_count", &[&n.to_string()]));
    }
}

/// 把輸入框裡的字加進去（用逗號、頓號、空白分開的可以一次加好幾個）
unsafe fn words_add() {
    let Some((chips, input)) = WORDS.with(|c| c.borrow().as_ref().map(|x| (x.chips, x.input))) else { return };
    let text = get_text(input);
    let mut added = false;
    CHIPS.with(|c| {
        let mut c = c.borrow_mut();
        for part in text.split([',', '，', '、', '\n']) {
            let t = part.trim();
            if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
                continue;
            }
            if !c.words.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                c.words.push(t.to_string());
                added = true;
            }
        }
        if added {
            c.focus = c.words.len() - 1;
        }
    });
    set_text(input, "");
    SetFocus(input);
    if added {
        chips_layout(chips);
        // 新加的在最後面：捲到看得到
        let (h, total) = (client_h(chips), CHIPS.with(|c| c.borrow().content_h));
        chips_scroll_to(chips, total - h);
        InvalidateRect(chips, null(), 0);
        words_count();
    }
}

unsafe fn words_save() -> bool {
    let Some((path, on_saved)) = WORDS.with(|c| c.borrow().as_ref().map(|x| (x.path.clone(), x.on_saved))) else { return false };
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut text = header_of(&old);
    if text.is_empty() {
        text = tr("dm.block_template").replace("\\n", "\r\n");
    }
    for wd in CHIPS.with(|c| c.borrow().words.clone()) {
        text.push_str(&wd);
        text.push_str("\r\n");
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = write_atomic(&path, text.as_bytes()) {
        msgbox(words_hwnd(), &trf("te.save_fail", &[&e.to_string()]), MB_ICONWARNING);
        return false;
    }
    on_saved();
    true
}

unsafe extern "system" fn words_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC => {
            let r = crate::skin::handle(h, msg, wp, lp).unwrap_or(0);
            if WORDS.with(|c| c.borrow().as_ref().is_some_and(|x| lp as HWND == x.hint || lp as HWND == x.count)) {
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
                IDC_ADD => words_add(),
                // Enter：輸入框裡有字就是「加入」，沒有才是「確定」
                1 => {
                    let input = WORDS.with(|c| c.borrow().as_ref().map(|x| x.input)).unwrap_or(null_mut());
                    if !get_text(input).trim().is_empty() {
                        words_add();
                    } else if words_save() {
                        DestroyWindow(h);
                    }
                }
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_CHIPS_CHANGED => {
            words_count();
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_WORDS.store(0, Ordering::Relaxed);
            if let Some(x) = WORDS.with(|c| c.borrow_mut().take()) {
                DeleteObject(x.font as _);
                DeleteObject(x.small as _);
            }
            CHIPS.with(|c| *c.borrow_mut() = Chips::default());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe fn client_h(h: HWND) -> i32 {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    rc.bottom
}

/// 把標籤由左到右排，放不下就換行；算出每個的位置和整塊的高度，再把按鈕照樣建出來
unsafe fn chips_layout(h: HWND) {
    let d = dpi_of(h);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let dc = GetDC(h);
    let of = SelectObject(dc, SendMessageW(h, WM_GETFONT, 0, 0) as HGDIOBJ);
    let (pad, gap, ch) = (s(10), s(8), s(30));
    // 每個標籤：左邊留白＋文字＋×
    let (mut x, mut y) = (pad, pad);
    let words = CHIPS.with(|c| c.borrow().words.clone());
    let mut rects = Vec::with_capacity(words.len());
    for wd in &words {
        let u: Vec<u16> = wd.encode_utf16().collect();
        let mut sz = SIZE { cx: 0, cy: 0 };
        GetTextExtentPoint32W(dc, u.as_ptr(), u.len() as i32, &mut sz);
        let cw = (sz.cx + s(12) + s(28)).min(rc.right - pad * 2);
        if x + cw > rc.right - pad && x > pad {
            x = pad;
            y += ch + gap;
        }
        rects.push(rect(x, y, x + cw, y + ch));
        x += cw + gap;
    }
    SelectObject(dc, of);
    ReleaseDC(h, dc);
    let total = if rects.is_empty() { 0 } else { y + ch + pad };
    let pos = CHIPS.with(|c| {
        let mut c = c.borrow_mut();
        c.rects = rects;
        c.content_h = total;
        c.focus = c.focus.min(c.words.len().saturating_sub(1));
        c.scroll = c.scroll.clamp(0, (total - rc.bottom).max(0));
        c.scroll
    });
    let si = SCROLLINFO { cbSize: std::mem::size_of::<SCROLLINFO>() as u32, fMask: SIF_RANGE | SIF_PAGE | SIF_POS, nMin: 0, nMax: (total - 1).max(0), nPage: rc.bottom.max(1) as u32, nPos: pos, nTrackPos: 0 };
    SetScrollInfo(h, SB_VERT, &si, 1);
    chips_build(h);
}

/// 每個關鍵字建一個按鈕。名稱是「移除 某某」（給螢幕閱讀程式），畫面上只畫關鍵字和 ×
unsafe fn chips_build(h: HWND) {
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        let next = GetWindow(c, GW_HWNDNEXT);
        DestroyWindow(c);
        c = next;
    }
    let font = GetWindowLongPtrW(h, GWLP_USERDATA) as HFONT;
    let (words, focus) = CHIPS.with(|c| {
        let c = c.borrow();
        (c.words.clone(), c.focus)
    });
    for (i, wd) in words.iter().enumerate() {
        // 整組只有一個 Tab 停駐點（上次有焦點的那個），組內用方向鍵移動
        let mut style = BS_PUSHBUTTON as u32;
        if i == 0 {
            style |= WS_GROUP;
        }
        if i == focus {
            style |= WS_TABSTOP;
        }
        let b = create_ctrl(h, "BUTTON", &trf("dm.block_remove", &[wd]), style, 0, (CHIP_ID + i as i32) as u32, font);
        crate::skin::set_painter(b, paint_chip);
        SetWindowSubclass(b, Some(chip_keys), 2, 0);
    }
    chips_place(h);
    InvalidateRect(h, null(), 1);
}

/// 照目前捲動的位置擺好每個按鈕
unsafe fn chips_place(h: HWND) {
    let (rects, scroll) = CHIPS.with(|c| {
        let c = c.borrow();
        (c.rects.clone(), c.scroll)
    });
    for (i, r) in rects.iter().enumerate() {
        let b = GetDlgItem(h, CHIP_ID + i as i32);
        if !b.is_null() {
            MoveWindow(b, r.left, r.top - scroll, r.right - r.left, r.bottom - r.top, 1);
        }
    }
}

unsafe fn chips_scroll_to(h: HWND, pos: i32) {
    let total = CHIPS.with(|c| c.borrow().content_h);
    let np = pos.clamp(0, (total - client_h(h)).max(0));
    let moved = CHIPS.with(|c| std::mem::replace(&mut c.borrow_mut().scroll, np) != np);
    let si = SCROLLINFO { cbSize: std::mem::size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nMin: 0, nMax: 0, nPage: 0, nPos: np, nTrackPos: 0 };
    SetScrollInfo(h, SB_VERT, &si, 1);
    if moved {
        chips_place(h);
        InvalidateRect(h, null(), 1);
    }
}

/// × 那一小塊（標籤的右邊）
fn close_rect(r: &RECT, d: u32) -> RECT {
    rect(r.right - sc(28, d), r.top, r.right, r.bottom)
}

unsafe fn chips_remove(h: HWND, i: usize) {
    // 焦點原本在標籤上的話，拿掉以後要還在標籤區（下一個；沒有了就回輸入框）
    let had_focus = GetParent(GetFocus()) == h;
    let left = CHIPS.with(|c| {
        let mut c = c.borrow_mut();
        if i < c.words.len() {
            c.words.remove(i);
            c.focus = i.min(c.words.len().saturating_sub(1));
            Some(c.words.len())
        } else {
            None
        }
    });
    let Some(left) = left else { return };
    chips_layout(h);
    SendMessageW(GetParent(h), WM_CHIPS_CHANGED, 0, 0);
    if had_focus {
        if left > 0 {
            SetFocus(GetDlgItem(h, CHIP_ID + i.min(left - 1) as i32));
        } else if let Some(input) = WORDS.with(|c| c.borrow().as_ref().map(|x| x.input)) {
            SetFocus(input);
        }
    }
}

/// 標籤按鈕的鍵盤和滑鼠：方向鍵在標籤之間移動，Delete／Backspace／空白鍵移除；滑鼠要點在 × 上才移除
unsafe extern "system" fn chip_keys(b: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    let parent = GetParent(b);
    let i = (GetDlgCtrlID(b) - CHIP_ID).max(0) as usize;
    match msg {
        // 不回報自己是「可以當預設按鈕的按鈕」：焦點在標籤上按 Enter 仍然是對話框的「確定」，不會誤刪
        WM_GETDLGCODE => (DLGC_BUTTON | DLGC_WANTARROWS) as LRESULT,
        WM_KEYDOWN => {
            let n = CHIPS.with(|c| c.borrow().words.len()) as i32;
            let to = match wp as u16 {
                VK_LEFT | VK_UP => i as i32 - 1,
                VK_RIGHT | VK_DOWN => i as i32 + 1,
                VK_HOME => 0,
                VK_END => n - 1,
                VK_DELETE | VK_BACK => {
                    PostMessageW(parent, WM_CHIPS_REMOVE, i, 0);
                    return 0;
                }
                _ => return DefSubclassProc(b, msg, wp, lp),
            }
            .clamp(0, (n - 1).max(0));
            let target = GetDlgItem(parent, CHIP_ID + to);
            if !target.is_null() && target != b {
                SetFocus(target);
            }
            0
        }
        WM_SETFOCUS => {
            // 記住焦點在哪一個（Tab 停駐點跟著它），並捲到看得到
            let n = CHIPS.with(|c| {
                let mut c = c.borrow_mut();
                c.focus = i;
                c.words.len()
            });
            for j in 0..n {
                let o = GetDlgItem(parent, CHIP_ID + j as i32);
                if !o.is_null() {
                    let st = GetWindowLongW(o, GWL_STYLE) as u32;
                    SetWindowLongW(o, GWL_STYLE, (if j == i { st | WS_TABSTOP } else { st & !WS_TABSTOP }) as i32);
                }
            }
            if let Some((top, bottom, pos)) = CHIPS.with(|c| {
                let c = c.borrow();
                c.rects.get(i).map(|r| (r.top, r.bottom, c.scroll))
            }) {
                let (page, m) = (client_h(parent), sc(10, dpi_of(b)));
                if top - m < pos {
                    chips_scroll_to(parent, top - m);
                } else if bottom + m > pos + page {
                    chips_scroll_to(parent, bottom + m - page);
                }
            }
            DefSubclassProc(b, msg, wp, lp)
        }
        // 點在關鍵字上只是選到它；點在 × 上才是按下去
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(b, &mut rc);
            if pt_in(&close_rect(&rc, dpi_of(b)), x_lparam(lp), y_lparam(lp)) {
                DefSubclassProc(b, msg, wp, lp)
            } else {
                SetFocus(b);
                0
            }
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(b, Some(chip_keys), 2);
            DefSubclassProc(b, msg, wp, lp)
        }
        _ => DefSubclassProc(b, msg, wp, lp),
    }
}

/// 放標籤的容器：自己不接焦點，只負責排按鈕、捲動、畫底
unsafe extern "system" fn chips_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // 自己的視窗類別不會幫忙記字型：存在視窗的使用者資料裡
        WM_SETFONT => {
            SetWindowLongPtrW(h, GWLP_USERDATA, wp as isize);
            0
        }
        WM_GETFONT => GetWindowLongPtrW(h, GWLP_USERDATA),
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(h, &mut ps);
            chips_paint(h, hdc);
            EndPaint(h, &ps);
            0
        }
        // 按了某個標籤（空白鍵，或滑鼠點它的 ×）
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            if (wp >> 16) & 0xFFFF == 0 && id >= CHIP_ID {
                PostMessageW(h, WM_CHIPS_REMOVE, (id - CHIP_ID) as usize, 0);
            }
            0
        }
        WM_CHIPS_REMOVE => {
            chips_remove(h, wp);
            0
        }
        // 有人把焦點給了容器：轉給上次有焦點的那個標籤
        WM_SETFOCUS => {
            let b = GetDlgItem(h, CHIP_ID + CHIPS.with(|c| c.borrow().focus) as i32);
            if !b.is_null() {
                SetFocus(b);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xffff) as u16 as i16 as i32;
            let pos = CHIPS.with(|c| c.borrow().scroll);
            chips_scroll_to(h, pos - delta * sc(38, dpi_of(h)) / 120);
            0
        }
        WM_VSCROLL => {
            let pos = CHIPS.with(|c| c.borrow().scroll);
            let page = client_h(h);
            let line = sc(38, dpi_of(h));
            let to = match loword(wp) as i32 {
                SB_LINEUP => pos - line,
                SB_LINEDOWN => pos + line,
                SB_PAGEUP => pos - page,
                SB_PAGEDOWN => pos + page,
                SB_THUMBTRACK | SB_THUMBPOSITION => {
                    let mut si: SCROLLINFO = std::mem::zeroed();
                    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
                    si.fMask = SIF_TRACKPOS;
                    GetScrollInfo(h, SB_VERT, &mut si);
                    si.nTrackPos
                }
                _ => pos,
            };
            chips_scroll_to(h, to);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 標籤區的底色（和輸入框一樣）
fn well_color() -> COLORREF {
    crate::skin::pal().ctl
}

/// 容器只畫底；還沒有關鍵字時中間寫一句說明
unsafe fn chips_paint(h: HWND, hdc: HDC) {
    let pl = crate::skin::pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let b = CreateSolidBrush(well_color());
    FillRect(hdc, &rc, b);
    DeleteObject(b as _);
    if CHIPS.with(|c| c.borrow().words.is_empty()) {
        let of = SelectObject(hdc, SendMessageW(h, WM_GETFONT, 0, 0) as HGDIOBJ);
        SetBkMode(hdc, TRANSPARENT as _);
        SetTextColor(hdc, mix(pl.dim, pl.text, 0.2));
        let t: Vec<u16> = tr("dm.block_empty").encode_utf16().collect();
        DrawTextW(hdc, t.as_ptr(), t.len() as i32, &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(hdc, of);
    }
}

/// 畫一個標籤：圓角底、關鍵字、右邊的 ×；有焦點時加強調色外框
unsafe fn paint_chip(b: HWND, hdc: HDC) {
    let pl = crate::skin::pal();
    let d = dpi_of(b);
    let s = |v: i32| sc(v, d);
    let i = (GetDlgCtrlID(b) - CHIP_ID).max(0) as usize;
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(b, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let well = well_color();
    let br = CreateSolidBrush(well);
    FillRect(dc, &rc, br);
    DeleteObject(br as _);
    let xr = close_rect(&rc, d);
    let hot = crate::skin::button_hot(b);
    if let Some(g) = G::new(dc) {
        let pill = rect(0, 0, w_ - 1, ht - 1);
        g.round_rect(&pill, ht / 2, argb(mix(well, pl.text, if pl.dark { 0.13 } else { 0.09 }), 255));
        if GetFocus() == b {
            g.round_outline(&pill, ht / 2, argb(pl.accent, 255), 1.5);
        }
        // ×：滑鼠移上來時底下出現一個圓
        let (cx, cy, a) = ((xr.left + xr.right) / 2 - s(2), (xr.top + xr.bottom) / 2, s(4));
        if hot {
            g.circle(cx, cy, s(10), argb(mix(well, pl.text, 0.3), 255));
        }
        let col = argb(if hot { pl.text } else { pl.dim }, 255);
        let wd_ = 1.5 * d as f32 / 96.0;
        g.line(cx - a, cy - a, cx + a, cy + a, col, wd_);
        g.line(cx - a, cy + a, cx + a, cy - a, col, wd_);
    }
    let of = SelectObject(dc, SendMessageW(b, WM_GETFONT, 0, 0) as HGDIOBJ);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, pl.text);
    let word = CHIPS.with(|c| c.borrow().words.get(i).cloned()).unwrap_or_default();
    let u: Vec<u16> = word.encode_utf16().collect();
    let mut tr_ = rect(s(12), 0, xr.left, ht);
    if !u.is_empty() {
        DrawTextW(dc, u.as_ptr(), u.len() as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

// ───────────── 區網常用資料夾 ─────────────

struct Places {
    list: HWND,
    name: HWND,
    path_edit: HWND,
    hint: HWND,
    font: HFONT,
    small: HFONT,
    file: PathBuf,
    items: Vec<(String, String)>,
    /// 正在把清單選的那一項填進欄位：這時欄位的「內容變了」不要寫回清單
    filling: bool,
}

thread_local! {
    static PLACES: RefCell<Option<Places>> = const { RefCell::new(None) };
}

fn places_with<R>(f: impl FnOnce(&mut Places) -> R) -> Option<R> {
    PLACES.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// 清單上顯示的一列：名稱　路徑
fn place_line(name: &str, path: &str) -> String {
    if name.is_empty() {
        path.to_string()
    } else {
        format!("{name}　—　{path}")
    }
}

/// 開啟「區網常用資料夾」視窗。file＝清單檔（一行一個：名稱|路徑）；items＝目前的內容
pub fn open_places(file: &Path, items: Vec<(String, String)>) {
    let old = places_hwnd();
    if !old.is_null() {
        unsafe {
            ShowWindow(old, SW_RESTORE);
            SetForegroundWindow(old);
        }
        return;
    }
    register(PLACES_CLASS, Some(places_proc));
    unsafe {
        let win = make_window(PLACES_CLASS, &tr("lan.edit_title"), 600, 452);
        if win.is_null() {
            return;
        }
        HWND_PLACES.store(win as isize, Ordering::Relaxed);
        let d = dpi_of(win);
        let s = |v: i32| sc(v, d);
        let face = crate::theme::font_face(&crate::theme::cur());
        let font = make_font(14, d, face);
        let small = make_font(12, d, face);
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let hint = put(create_ctrl(win, "STATIC", &tr("lan.edit_hint"), 0x80, 0, 0, small), 16, 12, 568, 34);
        let list = put(
            create_ctrl(win, "LISTBOX", "", WS_TABSTOP | WS_VSCROLL | WS_BORDER | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | crate::skin::OWN_LIST_STYLE, 0, IDC_LIST, font),
            16,
            52,
            568,
            208,
        );
        crate::skin::own_list(list);
        SendMessageW(list, LB_SETITEMHEIGHT, 0, s(28) as isize);
        // 清單下面一排：新增、移除、上移、下移
        put(create_ctrl(win, "BUTTON", &tr("lan.edit_new"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_NEW, font), 16, 268, 150, 32);
        put(create_ctrl(win, "BUTTON", &tr("lan.edit_remove"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_REMOVE, font), 174, 268, 96, 32);
        put(create_ctrl(win, "BUTTON", &tr("lan.edit_up"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_UP, font), 392, 268, 92, 32);
        put(create_ctrl(win, "BUTTON", &tr("lan.edit_down"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_DOWN, font), 492, 268, 92, 32);
        // 選取那一項的名稱、路徑
        put(create_ctrl(win, "STATIC", &tr("lan.edit_name"), 0x80 | 0x200, 0, 0, font), 16, 316, 84, 28);
        let name = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, IDC_NAME, font), 104, 316, 480, 28);
        put(create_ctrl(win, "STATIC", &tr("lan.edit_path"), 0x80 | 0x200, 0, 0, font), 16, 354, 84, 28);
        let path_edit = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, IDC_PATH, font), 104, 354, 434, 28);
        put(create_ctrl(win, "BUTTON", "…", WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_BROWSE, font), 546, 354, 38, 28);
        put(create_ctrl(win, "BUTTON", &tr("pf.ok"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 1, font), 384, 404, 96, 32);
        put(create_ctrl(win, "BUTTON", &tr("pf.cancel"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 488, 404, 96, 32);
        PLACES.with(|c| *c.borrow_mut() = Some(Places { list, name, path_edit, hint, font, small, file: file.to_path_buf(), items, filling: false }));
        places_refill(0);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        SetFocus(list);
    }
}

/// 重新填清單並選第 sel 項
unsafe fn places_refill(sel: usize) {
    let Some((list, items)) = places_with(|p| (p.list, p.items.clone())) else { return };
    SendMessageW(list, WM_SETREDRAW, 0, 0);
    SendMessageW(list, LB_RESETCONTENT, 0, 0);
    for (n, p) in &items {
        let t = w(&place_line(n, p));
        SendMessageW(list, LB_ADDSTRING, 0, t.as_ptr() as isize);
    }
    if !items.is_empty() {
        SendMessageW(list, LB_SETCURSEL, sel.min(items.len() - 1), 0);
    }
    SendMessageW(list, WM_SETREDRAW, 1, 0);
    InvalidateRect(list, null(), 1);
    places_show_sel();
}

unsafe fn places_sel() -> Option<usize> {
    let list = places_with(|p| p.list)?;
    usize::try_from(SendMessageW(list, LB_GETCURSEL, 0, 0)).ok()
}

/// 把清單選的那一項填進下面的欄位（沒有選就清空、不能打字）
unsafe fn places_show_sel() {
    let sel = places_sel();
    let Some((name, path_edit, item)) = places_with(|p| {
        p.filling = true;
        (p.name, p.path_edit, sel.and_then(|i| p.items.get(i).cloned()))
    }) else {
        return;
    };
    let (n, pth) = item.clone().unwrap_or_default();
    set_text(name, &n);
    set_text(path_edit, &pth);
    for h in [name, path_edit] {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(h, item.is_some() as i32);
    }
    places_with(|p| p.filling = false);
}

/// 欄位裡的字改了：寫回清單選的那一項
unsafe fn places_field_changed() {
    let Some(i) = places_sel() else { return };
    let Some((list, line)) = places_with(|p| {
        if p.filling {
            return None;
        }
        let (n, pth) = (get_text(p.name).trim().to_string(), get_text(p.path_edit).trim().to_string());
        let it = p.items.get_mut(i)?;
        if it.0 == n && it.1 == pth {
            return None;
        }
        *it = (n.clone(), pth.clone());
        Some((p.list, place_line(&n, &pth)))
    })
    .flatten() else {
        return;
    };
    // 清單那一列的文字換掉（刪掉再插回同一個位置）
    SendMessageW(list, WM_SETREDRAW, 0, 0);
    SendMessageW(list, LB_DELETESTRING, i, 0);
    let t = w(&line);
    SendMessageW(list, LB_INSERTSTRING, i, t.as_ptr() as isize);
    SendMessageW(list, LB_SETCURSEL, i, 0);
    SendMessageW(list, WM_SETREDRAW, 1, 0);
    InvalidateRect(list, null(), 1);
}

unsafe fn places_save() -> bool {
    let Some((file, items)) = places_with(|p| (p.file.clone(), p.items.clone())) else { return false };
    let old = std::fs::read_to_string(&file).unwrap_or_default();
    let mut text = header_of(&old);
    for (n, p) in items.iter().filter(|(_, p)| !p.trim().is_empty()) {
        // 名稱留空：用資料夾名稱
        let name = if n.trim().is_empty() { Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone()) } else { n.replace('|', " ") };
        text.push_str(&format!("{name}|{p}\r\n"));
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = write_atomic(&file, text.as_bytes()) {
        msgbox(places_hwnd(), &trf("te.save_fail", &[&e.to_string()]), MB_ICONWARNING);
        return false;
    }
    true
}

unsafe extern "system" fn places_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CTLCOLORSTATIC => {
            let r = crate::skin::handle(h, msg, wp, lp).unwrap_or(0);
            if PLACES.with(|c| c.try_borrow().ok().is_some_and(|g| g.as_ref().is_some_and(|x| lp as HWND == x.hint))) {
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
            let code = hiword(wp);
            match loword(wp) {
                IDC_LIST if code == LBN_SELCHANGE => places_show_sel(),
                IDC_NAME | IDC_PATH if code == EN_CHANGE => places_field_changed(),
                IDC_NEW => {
                    if let Some(dir) = pick_folder(h, &tr("lan.pick")) {
                        let name = Path::new(&dir).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| dir.clone());
                        let n = places_with(|p| {
                            p.items.push((name, dir));
                            p.items.len()
                        })
                        .unwrap_or(1);
                        places_refill(n - 1);
                    }
                }
                IDC_BROWSE => {
                    if places_sel().is_some() {
                        if let Some(dir) = pick_folder(h, &tr("lan.pick")) {
                            if let Some(e) = places_with(|p| p.path_edit) {
                                set_text(e, &dir);
                            }
                        }
                    }
                }
                IDC_REMOVE => {
                    if let Some(i) = places_sel() {
                        places_with(|p| {
                            if i < p.items.len() {
                                p.items.remove(i);
                            }
                        });
                        places_refill(i);
                    }
                }
                IDC_UP | IDC_DOWN => {
                    if let Some(i) = places_sel() {
                        let up = loword(wp) == IDC_UP;
                        let to = places_with(|p| {
                            let j = if up { i.checked_sub(1)? } else { i + 1 };
                            if j >= p.items.len() {
                                return None;
                            }
                            p.items.swap(i, j);
                            Some(j)
                        })
                        .flatten();
                        if let Some(j) = to {
                            places_refill(j);
                        }
                    }
                }
                1 => {
                    if places_save() {
                        DestroyWindow(h);
                    }
                }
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
            HWND_PLACES.store(0, Ordering::Relaxed);
            if let Some(x) = PLACES.with(|c| c.borrow_mut().take()) {
                DeleteObject(x.font as _);
                DeleteObject(x.small as _);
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
    fn header_keeps_leading_comments_only() {
        let t = "; 說明一\r\n# 說明二\r\n\r\n廣告\r\n; 中間的註解\r\n洗版\r\n";
        assert_eq!(header_of(t), "; 說明一\r\n# 說明二\r\n\r\n");
        assert_eq!(header_of("廣告\r\n"), "");
    }

    #[test]
    fn words_skip_comments_and_duplicates() {
        let t = "; 說明\r\n廣告\r\n  洗版  \r\n\r\n# x\r\nABC\r\nabc\r\n廣告\r\n";
        assert_eq!(parse_words(t), vec!["廣告", "洗版", "ABC"]);
    }

    #[test]
    fn place_line_shows_name_and_path() {
        assert_eq!(place_line("NAS 動畫", r"\\NAS\Video"), "NAS 動畫　—　\\\\NAS\\Video");
        assert_eq!(place_line("", r"D:\Video"), r"D:\Video");
    }
}
