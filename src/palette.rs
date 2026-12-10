//! 功能搜尋（F1／Ctrl+K）：把右鍵選單的所有指令攤平，輸入關鍵字即時過濾，Enter 執行。
//! 解決「功能很多但找不到」：不用記得功能放在哪個子選單。
//! 沒輸入時先列出最近用過的指令。

use crate::app::hmain;
use crate::appcfg;
use crate::lang::tr;
use crate::menu::Cmd;
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerPalette";
const IDC_EDIT: i32 = 101;
const IDC_LIST: i32 = 102;
const MAX_ROWS: i32 = 10;
const RECENT_MAX: usize = 8;
/// 清單最後的「在使用說明中搜尋」
const HELP_ROW: usize = usize::MAX;
/// 延後執行（不在控制項的通知裡摧毀視窗）
const WM_RUN: u32 = WM_APP + 41;

struct St {
    win: HWND,
    edit: HWND,
    list: HWND,
    font: HFONT,
    small: HFONT,
    cmds: Vec<Cmd>,
    /// 目前顯示的（cmds 的索引）
    shown: Vec<usize>,
    /// 沒輸入時，最近用過的有幾筆（畫分隔標題用）
    recent_n: usize,
    bg: HBRUSH,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

fn key_of(c: &Cmd) -> String {
    if c.path.is_empty() {
        c.label.clone()
    } else {
        format!("{} › {}", c.path, c.label)
    }
}

fn recent() -> Vec<String> {
    appcfg::ext("palette_recent", "").split('\u{1f}').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

fn remember(c: &Cmd) {
    let k = key_of(c);
    let mut v = recent();
    v.retain(|x| *x != k);
    v.insert(0, k);
    v.truncate(RECENT_MAX);
    appcfg::set_ext("palette_recent", &v.join("\u{1f}"));
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DROPSHADOW,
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

pub fn is_open() -> bool {
    ST.with(|s| s.borrow().is_some())
}

pub fn open() {
    if is_open() {
        close();
    }
    crate::skin::set_app_mode();
    let cmds = crate::menu::commands();
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let ww = s(600).min((pr.right - pr.left - s(40)).max(s(360)));
        let wh = s(48) + s(36) * MAX_ROWS + s(12);
        let x = pr.left + (pr.right - pr.left - ww) / 2;
        let y = pr.top + s(70).min((pr.bottom - pr.top - wh).max(0) / 3);
        let win = CreateWindowExW(WS_EX_TOOLWINDOW, w(CLASS).as_ptr(), w(&tr("pal.menu")).as_ptr(), WS_POPUP | WS_BORDER, x, y, ww, wh, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        let th = crate::theme::cur();
        let face = crate::theme::font_face(&th);
        let font = make_font(16, d, face);
        let small = make_font(12, d, face);
        let edit = CreateWindowExW(0, w("EDIT").as_ptr(), null(), WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32, s(14), s(12), ww - s(28), s(26), win, IDC_EDIT as isize as HMENU, GetModuleHandleW(null()), null());
        SendMessageW(edit, WM_SETFONT, font as usize, 1);
        // 提示文字（Windows 的 cue banner）
        let cue = w(&tr("pal.hint"));
        SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        // LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT | WS_VSCROLL
        let list = CreateWindowExW(0, w("LISTBOX").as_ptr(), null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL | 0x0001 | 0x0010 | 0x0100, s(6), s(46), ww - s(12), wh - s(52), win, IDC_LIST as isize as HMENU, GetModuleHandleW(null()), null());
        SendMessageW(list, WM_SETFONT, font as usize, 0);
        crate::skin::theme_scrollbars(list);
        SetWindowSubclass(edit, Some(edit_proc), 1, 0);
        SetWindowSubclass(list, Some(list_proc), 2, 0);
        let bg = CreateSolidBrush(th.panel_bg);
        ST.with(|c| *c.borrow_mut() = Some(St { win, edit, list, font, small, cmds, shown: Vec::new(), recent_n: 0, bg }));
        refilter();
        crate::skin::apply(win);
        ShowWindow(win, SW_SHOW);
        SetForegroundWindow(win);
        SetFocus(edit);
    }
}

pub fn close() {
    let st = ST.with(|c| c.borrow_mut().take());
    if let Some(st) = st {
        unsafe {
            DestroyWindow(st.win);
            DeleteObject(st.font as _);
            DeleteObject(st.small as _);
            DeleteObject(st.bg as _);
        }
    }
}

/// 依輸入過濾：每個關鍵字都要出現在「名稱＋所在選單」裡；名稱開頭符合的排前面
fn refilter() {
    ST.with(|c| {
        let mut g = c.borrow_mut();
        let Some(st) = g.as_mut() else { return };
        let q = get_text(st.edit).to_lowercase();
        let tokens: Vec<&str> = q.split_whitespace().collect();
        if tokens.is_empty() {
            let rec = recent();
            let mut v: Vec<usize> = rec.iter().filter_map(|k| st.cmds.iter().position(|c| key_of(c) == *k)).collect();
            st.recent_n = v.len();
            let rest: Vec<usize> = (0..st.cmds.len()).filter(|i| !v.contains(i)).collect();
            v.extend(rest);
            st.shown = v;
        } else {
            let mut scored: Vec<(u8, usize)> = st
                .cmds
                .iter()
                .enumerate()
                .filter_map(|(i, c)| {
                    let label = c.label.to_lowercase();
                    let hay = format!("{label} {} {} {}", c.path.to_lowercase(), c.key.to_lowercase(), c.alt.to_lowercase());
                    if !tokens.iter().all(|t| hay.contains(t)) {
                        return None;
                    }
                    let alt = c.alt.to_lowercase();
                    let score = if label.starts_with(tokens[0]) || alt.starts_with(tokens[0]) {
                        0
                    } else if label.contains(tokens[0]) {
                        1
                    } else {
                        2
                    };
                    Some((score, i))
                })
                .collect();
            scored.sort_by_key(|x| x.0);
            st.shown = scored.into_iter().map(|x| x.1).collect();
            st.shown.push(HELP_ROW);
            st.recent_n = 0;
        }
        unsafe {
            SendMessageW(st.list, WM_SETREDRAW, 0, 0);
            SendMessageW(st.list, LB_RESETCONTENT, 0, 0);
            for i in 0..st.shown.len() {
                SendMessageW(st.list, LB_ADDSTRING, 0, i as isize);
            }
            if !st.shown.is_empty() {
                SendMessageW(st.list, LB_SETCURSEL, 0, 0);
            }
            SendMessageW(st.list, WM_SETREDRAW, 1, 0);
            InvalidateRect(st.list, null(), 1);
            // 視窗高度跟著結果數量（1～10 列）
            let d = dpi_of(st.win);
            let rows = (st.shown.len() as i32).clamp(1, MAX_ROWS);
            let mut wr: RECT = std::mem::zeroed();
            GetWindowRect(st.win, &mut wr);
            let wh = sc(48, d) + sc(36, d) * rows + sc(10, d);
            SetWindowPos(st.win, null_mut(), 0, 0, wr.right - wr.left, wh, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let mut cr: RECT = std::mem::zeroed();
            GetClientRect(st.win, &mut cr);
            MoveWindow(st.list, sc(6, d), sc(46, d), cr.right - sc(12, d), cr.bottom - sc(50, d), 1);
        }
    });
}

fn move_sel(delta: i32) {
    ST.with(|c| {
        let g = c.borrow();
        let Some(st) = g.as_ref() else { return };
        unsafe {
            let n = SendMessageW(st.list, LB_GETCOUNT, 0, 0) as i32;
            if n <= 0 {
                return;
            }
            let cur = SendMessageW(st.list, LB_GETCURSEL, 0, 0) as i32;
            let next = (cur.max(0) + delta).clamp(0, n - 1);
            SendMessageW(st.list, LB_SETCURSEL, next as usize, 0);
        }
    });
}

/// 執行選取的指令（先關掉視窗，指令可能會開對話框）
fn run_selected() {
    // 「在使用說明中搜尋」
    let help_q = ST.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let cur = unsafe { SendMessageW(st.list, LB_GETCURSEL, 0, 0) } as i32;
        (st.shown.get(cur.max(0) as usize) == Some(&HELP_ROW)).then(|| get_text(st.edit))
    });
    if let Some(q) = help_q {
        close();
        crate::help::open(Some(&q));
        return;
    }
    let cmd = ST.with(|c| {
        let g = c.borrow();
        let st = g.as_ref()?;
        let cur = unsafe { SendMessageW(st.list, LB_GETCURSEL, 0, 0) } as i32;
        let i = *st.shown.get(cur.max(0) as usize)?;
        let c = &st.cmds[i];
        Some(Cmd { id: c.id, label: c.label.clone(), path: c.path.clone(), key: c.key.clone(), checked: c.checked, alt: String::new() })
    });
    let Some(c) = cmd else { return };
    close();
    remember(&c);
    crate::menu::run(c.id);
}

unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_KEYDOWN => match wp as u16 {
            VK_DOWN => {
                move_sel(1);
                return 0;
            }
            VK_UP => {
                move_sel(-1);
                return 0;
            }
            VK_NEXT => {
                move_sel(MAX_ROWS - 1);
                return 0;
            }
            VK_PRIOR => {
                move_sel(-(MAX_ROWS - 1));
                return 0;
            }
            VK_RETURN => {
                PostMessageW(GetParent(h), WM_RUN, 0, 0);
                return 0;
            }
            VK_ESCAPE => {
                close();
                return 0;
            }
            _ => {}
        },
        // 不要讓 Enter／Esc 發出「叮」聲
        WM_CHAR if wp == 13 || wp == 27 => return 0,
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// 清單：滑鼠移過就高亮、點一下就執行；按鍵交給搜尋框
unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            let r = SendMessageW(h, LB_ITEMFROMPOINT, 0, lp) as u32;
            // 高位元＝1 表示在項目外
            if r >> 16 == 0 {
                let i = (r & 0xffff) as usize;
                if SendMessageW(h, LB_GETCURSEL, 0, 0) as usize != i {
                    SendMessageW(h, LB_SETCURSEL, i, 0);
                }
            }
            return 0;
        }
        WM_LBUTTONDOWN => {
            let r = SendMessageW(h, LB_ITEMFROMPOINT, 0, lp) as u32;
            if r >> 16 == 0 {
                SendMessageW(h, LB_SETCURSEL, (r & 0xffff) as usize, 0);
                PostMessageW(GetParent(h), WM_RUN, 0, 0);
            }
            return 0;
        }
        WM_SETFOCUS => {
            // 焦點一直留在搜尋框，方便繼續打字
            if let Some(e) = ST.with(|c| c.borrow().as_ref().map(|s| s.edit)) {
                SetFocus(e);
            }
            return 0;
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

unsafe fn draw_item(di: &DRAWITEMSTRUCT) {
    ST.with(|c| {
        let g = c.borrow();
        let Some(st) = g.as_ref() else { return };
        let Some(&ci) = st.shown.get(di.itemID as usize) else { return };
        let th = crate::theme::cur();
        let d = dpi_of(st.win);
        let s = |v: i32| sc(v, d);
        let sel = di.itemState & ODS_SELECTED != 0;
        let dc = di.hDC;
        let r = di.rcItem;
        let br = CreateSolidBrush(if sel { th.panel_sel } else { th.panel_bg });
        FillRect(dc, &r, br);
        DeleteObject(br as _);
        SetBkMode(dc, TRANSPARENT as _);
        let txt = |t: &str, rc: RECT, col: COLORREF, fmt: u32| {
            let v: Vec<u16> = t.encode_utf16().collect();
            let mut rc = rc;
            SetTextColor(dc, col);
            if !v.is_empty() {
                DrawTextW(dc, v.as_ptr(), v.len() as i32, &mut rc, fmt | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
            }
        };
        if ci == HELP_ROW {
            SelectObject(dc, st.font as _);
            let q = get_text(st.edit);
            txt(&format!("📖  {}", crate::lang::trf("pal.help_search", &[q.trim()])), rect(r.left + s(10), r.top, r.right - s(10), r.bottom), th.accent, DT_LEFT);
            return;
        }
        let cmd = &st.cmds[ci];
        // 勾選狀態
        let mut x = r.left + s(10);
        if cmd.checked {
            SelectObject(dc, st.font as _);
            txt("✓", rect(x, r.top, x + s(18), r.bottom), th.accent, DT_LEFT);
        }
        x += s(20);
        // 右側：快捷鍵
        SelectObject(dc, st.small as _);
        let kw = if cmd.key.is_empty() { 0 } else { s(110) };
        if kw > 0 {
            txt(&cmd.key, rect(r.right - kw - s(10), r.top, r.right - s(10), r.bottom), th.panel_dim, DT_RIGHT);
        }
        // 名稱＋所在選單
        SelectObject(dc, st.font as _);
        let mut sz: SIZE = std::mem::zeroed();
        let lv: Vec<u16> = cmd.label.encode_utf16().collect();
        GetTextExtentPoint32W(dc, lv.as_ptr(), lv.len() as i32, &mut sz);
        let right = r.right - kw - s(16);
        let lw = sz.cx.min(right - x);
        txt(&cmd.label, rect(x, r.top, x + lw, r.bottom), th.panel_text, DT_LEFT);
        if !cmd.path.is_empty() && x + lw + s(12) < right {
            SelectObject(dc, st.small as _);
            txt(&cmd.path, rect(x + lw + s(12), r.top, right, r.bottom), th.panel_dim, DT_LEFT);
        }
        // 「最近使用」和其他項目之間的分隔線
        if st.recent_n > 0 && di.itemID as usize == st.recent_n - 1 {
            let lb = CreateSolidBrush(th.panel_hover);
            FillRect(dc, &rect(r.left + s(8), r.bottom - 1, r.right - s(8), r.bottom), lb);
            DeleteObject(lb as _);
        }
    });
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let br = CreateSolidBrush(crate::theme::cur().panel_bg);
            FillRect(wp as HDC, &rc, br);
            DeleteObject(br as _);
            1
        }
        WM_MEASUREITEM => {
            let mi = &mut *(lp as *mut MEASUREITEMSTRUCT);
            mi.itemHeight = sc(36, dpi_of(h)) as u32;
            1
        }
        WM_DRAWITEM => {
            draw_item(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let th = crate::theme::cur();
            SetTextColor(wp as HDC, th.panel_text);
            SetBkColor(wp as HDC, th.panel_bg);
            ST.with(|c| c.borrow().as_ref().map(|s| s.bg as LRESULT)).unwrap_or(0)
        }
        WM_COMMAND => {
            let id = (wp & 0xffff) as i32;
            let code = ((wp >> 16) & 0xffff) as u32;
            if id == IDC_EDIT && code == EN_CHANGE {
                refilter();
            }
            0
        }
        WM_RUN => {
            run_selected();
            0
        }
        // 點到別的地方就關閉
        WM_ACTIVATE if (wp & 0xffff) as u32 == WA_INACTIVE => {
            let hw = h as isize;
            // 延後關閉：WM_ACTIVATE 處理中不能直接摧毀自己
            PostMessageW(hw as HWND, WM_CLOSE, 0, 0);
            0
        }
        WM_CLOSE => {
            close();
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
