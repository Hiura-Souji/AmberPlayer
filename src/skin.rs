//! 讓所有對話框（偏好設定、進階設定、檔案關聯、開啟網址、DLNA、影像調整）和右鍵選單跟著佈景主題配色。
//! 深色主題：啟用 Windows 的深色模式（標題列、選單、捲軸、按鈕、下拉選單），背景與文字顏色用主題的 panel_* 色。
//! 勾選框、選項鈕、群組框的文字在深色模式下 Windows 仍畫成黑色，所以這三種自己畫。

use crate::gfx::{argb, mix, G};
use crate::theme;
use crate::util::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, GetFocus, IsWindowEnabled, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// （背景, 控制項背景）筆刷與建立時的顏色
thread_local! {
    static BRUSHES: Cell<(HBRUSH, HBRUSH, COLORREF, COLORREF)> = const { Cell::new((null_mut(), null_mut(), 0, 0)) };
}

pub struct Pal {
    pub bg: COLORREF,
    pub ctl: COLORREF,
    pub text: COLORREF,
    pub dim: COLORREF,
    pub line: COLORREF,
    pub accent: COLORREF,
    pub sel: COLORREF,
    pub dark: bool,
}

/// 深色主題的層級：視窗底色 → 卡片 → 輸入框、下拉選單 → 一般按鈕，每一階都要看得出來。
/// 以前是 5%／8%／11%，幾乎是同一塊深灰，找不到區塊的邊界
pub const DARK_CARD: f32 = 0.085;
const DARK_CTL: f32 = 0.14;
const DARK_BTN: f32 = 0.18;

pub fn pal() -> Pal {
    let t = theme::cur();
    Pal {
        bg: t.panel_bg,
        ctl: mix(t.panel_bg, t.panel_text, if t.dark { DARK_CTL } else { 0.03 }),
        text: t.panel_text,
        dim: t.panel_dim,
        line: mix(t.panel_bg, t.panel_text, 0.25),
        accent: t.accent,
        sel: t.panel_sel,
        dark: t.dark,
    }
}

fn brushes() -> (HBRUSH, HBRUSH) {
    let p = pal();
    BRUSHES.with(|c| {
        let (b, k, cb, ck) = c.get();
        if !b.is_null() && cb == p.bg && ck == p.ctl {
            return (b, k);
        }
        unsafe {
            if !b.is_null() {
                DeleteObject(b as _);
                DeleteObject(k as _);
            }
            let nb = CreateSolidBrush(p.bg);
            let nk = CreateSolidBrush(p.ctl);
            c.set((nb, nk, p.bg, p.ctl));
            (nb, nk)
        }
    })
}

/// 視窗背景色的筆刷
pub fn bg_brush() -> HBRUSH {
    brushes().0
}

type FnPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
type FnAllowDark = unsafe extern "system" fn(HWND, i32) -> i32;
type FnFlush = unsafe extern "system" fn();

fn uxtheme_ord(ord: usize) -> Option<unsafe extern "system" fn() -> isize> {
    unsafe {
        let m = LoadLibraryW(w("uxtheme.dll").as_ptr());
        if m.is_null() {
            return None;
        }
        GetProcAddress(m, ord as *const u8)
    }
}

/// 整個程式的深色模式（影響右鍵選單、捲軸等）；啟動與換主題時呼叫
pub fn set_app_mode() {
    let dark = theme::cur().dark;
    unsafe {
        // 135：SetPreferredAppMode（1＝允許深色、2＝強制深色、3＝強制淺色），136：FlushMenuThemes
        if let Some(f) = uxtheme_ord(135) {
            let f: FnPreferredAppMode = std::mem::transmute(f);
            f(if dark { 2 } else { 3 });
        }
        if let Some(f) = uxtheme_ord(136) {
            let f: FnFlush = std::mem::transmute(f);
            f();
        }
    }
}

fn allow_dark(h: HWND, dark: bool) {
    unsafe {
        // 133：AllowDarkModeForWindow
        if let Some(f) = uxtheme_ord(133) {
            let f: FnAllowDark = std::mem::transmute(f);
            f(h, dark as i32);
        }
    }
}

/// 標題列配色
pub fn title_bar(h: HWND) {
    let t = theme::cur();
    unsafe {
        let dark: i32 = t.dark as i32;
        DwmSetWindowAttribute(h, 20, &dark as *const _ as *const _, 4);
        let cap: u32 = t.panel_bg;
        DwmSetWindowAttribute(h, 35, &cap as *const _ as *const _, 4);
        let txt: u32 = t.panel_text;
        DwmSetWindowAttribute(h, 36, &txt as *const _ as *const _, 4);
    }
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(h, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize]).to_ascii_lowercase()
}

unsafe extern "system" fn enum_child(h: HWND, _: LPARAM) -> windows_sys::core::BOOL {
    skin_control(h);
    // 群組框放到最底層：雙緩衝合成（WS_EX_COMPOSITED）時才不會蓋住框裡的控制項
    if class_of(h) == "button" && GetWindowLongW(h, GWL_STYLE) as u32 & 0xF == 7 {
        // 再加上 WS_CLIPSIBLINGS：群組框重畫時會避開框裡（在它上層）的控制項
        let st = GetWindowLongW(h, GWL_STYLE) as u32;
        SetWindowLongW(h, GWL_STYLE, (st | WS_CLIPSIBLINGS) as i32);
        SetWindowPos(h, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    1
}

/// 自繪視窗的系統捲軸跟著主題深／淺（播放清單等）
pub fn theme_scrollbars(h: HWND) {
    let p = pal();
    allow_dark(h, p.dark);
    unsafe {
        SetWindowTheme(h, w(if p.dark { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null());
        SendMessageW(h, WM_THEMECHANGED, 0, 0);
    }
}

/// 套用到單一控制項
pub fn skin_control(h: HWND) {
    let p = pal();
    let cls = class_of(h);
    let theme_name = |dark: &str, light: &str| w(if p.dark { dark } else { light });
    allow_dark(h, p.dark);
    unsafe {
        match cls.as_str() {
            "button" => {
                let style = GetWindowLongW(h, GWL_STYLE) as u32 & 0xF;
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
                let full = GetWindowLongW(h, GWL_STYLE) as u32;
                // 勾選框、選項鈕、群組框、一般按鈕都自己畫（放圖示或點陣圖的按鈕照系統的）
                // 一般按鈕：現代樣式時自己畫；傳統樣式只畫視窗特別指定外觀的那幾個（分頁標籤、文字按鈕…）
                let push = style <= 1 && full & (BS_ICON | BS_BITMAP) as u32 == 0 && (modern() || kind_of(h) != 0);
                if matches!(style, 2 | 3 | 4 | 5 | 6 | 9 | 7) || push {
                    // 對話框一開始指定的預設按鈕＝主要按鈕（之後焦點移到別的按鈕，強調色也不跟著跑）
                    if style == 1 && kind_of(h) == 0 {
                        set_kind(h, KIND_PRIMARY);
                    }
                    SetWindowSubclass(h, Some(button_proc), 1, 0);
                }
            }
            "edit" if GetWindowLongW(h, GWL_STYLE) as u32 & (WS_VSCROLL | WS_HSCROLL) != 0 => {
                // 多行編輯框：捲軸跟著主題深／淺
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
                if modern() {
                    SetWindowSubclass(h, Some(edit_proc), 4, 0);
                }
            }
            "combobox" | "edit" => {
                SetWindowTheme(h, theme_name("DarkMode_CFD", "CFD").as_ptr(), null());
                let st = GetWindowLongW(h, GWL_STYLE) as u32;
                if !modern() {
                    // 傳統樣式：照系統主題畫
                } else if cls == "combobox" {
                    // 只能選不能打字的下拉選單：整個自己畫（圓角、箭頭）
                    if st & 3 == CBS_DROPDOWNLIST as u32 && st & (CBS_OWNERDRAWFIXED | CBS_OWNERDRAWVARIABLE) as u32 == 0 {
                        SetWindowSubclass(h, Some(combo_proc), 3, 0);
                    }
                } else {
                    // 有邊框的輸入框：邊框改成圓角，有焦點時用強調色
                    SetWindowSubclass(h, Some(edit_proc), 4, 0);
                }
            }
            "listbox" | "scrollbar" | "msctls_trackbar32" => {
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
            }
            "syslistview32" => {
                SetWindowTheme(h, theme_name("DarkMode_Explorer", "Explorer").as_ptr(), null());
                SendMessageW(h, LVM_SETBKCOLOR, 0, p.ctl as isize);
                SendMessageW(h, LVM_SETTEXTBKCOLOR, 0, p.ctl as isize);
                SendMessageW(h, LVM_SETTEXTCOLOR, 0, p.text as isize);
                let header = SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND;
                if !header.is_null() {
                    allow_dark(header, p.dark);
                    SetWindowTheme(header, theme_name("DarkMode_ItemsView", "ItemsView").as_ptr(), null());
                    // 欄位標題的字系統一律畫成黑色，深色主題下幾乎看不到：改用主題的文字顏色
                    SetWindowSubclass(h, Some(list_proc), 2, 0);
                }
            }
            _ => {}
        }
        SendMessageW(h, WM_THEMECHANGED, 0, 0);
    }
}

/// 對話框建立完控制項後呼叫：標題列＋所有子控制項
pub fn apply(win: HWND) {
    title_bar(win);
    crate::macframe::attach(win, win == crate::app::hmain());
    allow_dark(win, pal().dark);
    unsafe {
        EnumChildWindows(win, Some(enum_child), 0);
        InvalidateRect(win, null(), 1);
    }
}

/// 顯示對話框：先用 DWM 隱藏（cloak），整個視窗含所有控制項都畫好後再一次顯示，
/// 不會看到控制項一個一個出現的閃爍；並開啟雙緩衝合成，之後的重畫也不閃
/// 對話框置中在主視窗上（主視窗縮到最小或看不到時，置中在螢幕上），並保持在工作區內
pub fn center_on_main(win: HWND) {
    let main = crate::app::hmain();
    if win.is_null() || win == main {
        return;
    }
    unsafe {
        let mut wr: RECT = std::mem::zeroed();
        GetWindowRect(win, &mut wr);
        let (ww, wh) = (wr.right - wr.left, wr.bottom - wr.top);
        let mon = windows_sys::Win32::Graphics::Gdi::MonitorFromWindow(if main.is_null() { win } else { main }, 2);
        let mut mi: windows_sys::Win32::Graphics::Gdi::MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::MONITORINFO>() as u32;
        windows_sys::Win32::Graphics::Gdi::GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let mut anchor = wa;
        if !main.is_null() && IsWindowVisible(main) != 0 && IsIconic(main) == 0 {
            GetWindowRect(main, &mut anchor);
        }
        let x = ((anchor.left + anchor.right) / 2 - ww / 2).clamp(wa.left, (wa.right - ww).max(wa.left));
        let y = ((anchor.top + anchor.bottom) / 2 - wh / 2).clamp(wa.top, (wa.bottom - wh).max(wa.top));
        SetWindowPos(win, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 用 show_ready 顯示過、現在還開著的對話框（決定新視窗要疊在誰上面用）
static DIALOGS: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// 新開的對話框要疊在誰上面：從哪個視窗開的就疊在它上面（它是主視窗，或是我們自己還開著的對話框），
/// 其餘情況疊在主視窗上。純判斷，方便測試：active＝開啟當下的作用中視窗，known＝還開著的對話框
pub fn pick_owner(win: isize, active: isize, main: isize, known: &[isize]) -> isize {
    if active != 0 && active != win && (active == main || known.contains(&active)) {
        active
    } else if main != win {
        main
    } else {
        0
    }
}

/// 訊息視窗、選檔案／資料夾／顏色／字型的系統視窗要疊在誰上面：呼叫的地方給的是主視窗（或沒給），
/// 但現在作用中的是我們自己開著的對話框時，改疊在那個對話框上。
/// 不然它們會和對話框平起平坐，點一下對話框就被蓋住，而它們又在等人回答，看起來像程式卡住
pub fn top_owner(owner: HWND) -> HWND {
    unsafe {
        let main = crate::app::hmain();
        if !owner.is_null() && owner != main {
            return owner;
        }
        let active = GetActiveWindow();
        if active.is_null() || active == main {
            return owner;
        }
        let known = DIALOGS.lock().map(|g| g.contains(&(active as isize))).unwrap_or(false);
        if known && IsWindowVisible(active) != 0 {
            active
        } else {
            owner
        }
    }
}

/// 讓 win 永遠疊在「開它的那個視窗」上面：點到下面那一層時，不會被蓋掉。
/// Windows 對有擁有者的視窗會保證這個順序；擁有者關掉時它也會跟著關
fn adopt(win: HWND) {
    unsafe {
        let main = crate::app::hmain();
        let active = GetActiveWindow();
        let known: Vec<isize> = match DIALOGS.lock() {
            Ok(mut g) => {
                g.retain(|h| *h != win as isize && IsWindow(*h as HWND) != 0 && IsWindowVisible(*h as HWND) != 0);
                g.clone()
            }
            Err(_) => Vec::new(),
        };
        let mut owner = pick_owner(win as isize, active as isize, main as isize, &known) as HWND;
        // 不能繞成一圈：要當擁有者的視窗如果本來就疊在 win 上面，改疊在主視窗上
        let mut up = owner;
        for _ in 0..16 {
            if up.is_null() {
                break;
            }
            if up == win {
                owner = if main == win { null_mut() } else { main };
                break;
            }
            up = GetWindow(up, GW_OWNER);
        }
        if !owner.is_null() && GetWindow(win, GW_OWNER) != owner {
            // -8＝GWLP_HWNDPARENT：對最上層視窗來說就是設定擁有者
            SetWindowLongPtrW(win, -8, owner as isize);
        }
        if let Ok(mut g) = DIALOGS.lock() {
            g.push(win as isize);
        }
        SetWindowSubclass(win, Some(owner_proc), OWNER_SUB_ID, 0);
    }
}

const OWNER_SUB_ID: usize = 0x4F574E;

/// 對話框要關了（或藏起來）：從它開出去的視窗改疊回主視窗上，不要跟著一起被關掉
/// （例如從偏好設定開了「檢查更新」，關掉偏好設定後更新視窗要留著）
unsafe fn release_owned(h: HWND) {
    let main = crate::app::hmain();
    let list: Vec<isize> = DIALOGS.lock().map(|g| g.clone()).unwrap_or_default();
    for d in list {
        let d = d as HWND;
        if d != h && IsWindow(d) != 0 && GetWindow(d, GW_OWNER) == h {
            SetWindowLongPtrW(d, -8, if main == h { 0 } else { main as isize });
        }
    }
}

unsafe extern "system" fn owner_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        // 視窗被關掉時，系統會先把它藏起來，再關掉疊在它上面的視窗：趁藏起來這一步先把它們移走
        WM_WINDOWPOSCHANGING => {
            let p = lp as *const WINDOWPOS;
            if !p.is_null() && (*p).flags & SWP_HIDEWINDOW != 0 {
                release_owned(h);
            }
        }
        WM_SHOWWINDOW if wp == 0 => release_owned(h),
        WM_NCDESTROY => {
            if let Ok(mut g) = DIALOGS.lock() {
                g.retain(|x| *x != h as isize);
            }
            RemoveWindowSubclass(h, Some(owner_proc), OWNER_SUB_ID);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// 還開著的對話框
pub fn open_dialogs() -> Vec<HWND> {
    DIALOGS.lock().map(|g| g.iter().map(|h| *h as HWND).collect()).unwrap_or_default()
}

pub fn show_ready(win: HWND) {
    center_on_main(win);
    adopt(win);
    crate::appicon::apply_to(win);
    unsafe {
        // 有清單檢視（ListView）的視窗不開合成，捲動才不會出問題
        let mut has_list = false;
        let mut c = GetWindow(win, GW_CHILD);
        while !c.is_null() {
            if class_of(c) == "syslistview32" {
                has_list = true;
                break;
            }
            c = GetWindow(c, GW_HWNDNEXT);
        }
        if !has_list {
            let ex = GetWindowLongW(win, GWL_EXSTYLE) as u32;
            SetWindowLongW(win, GWL_EXSTYLE, (ex | WS_EX_COMPOSITED) as i32);
        }
        let on: i32 = 1;
        // 3＝DWMWA_TRANSITIONS_FORCEDISABLED：關掉開窗的縮放淡入動畫（動畫期間會看到殘影）
        DwmSetWindowAttribute(win, 3, &on as *const _ as *const _, 4);
        // 13＝DWMWA_CLOAK
        DwmSetWindowAttribute(win, 13, &on as *const _ as *const _, 4);
        ShowWindow(win, SW_SHOWNORMAL);
        reveal_later(win);
    }
}

/// 計時器代號：畫好後再解除隱藏
pub const TIMER_REVEAL: usize = 0x5EED;

/// 把所有子視窗畫完、等 DWM 合成一次之後，再解除隱藏（立即解除時 DWM 可能還沒拿到畫好的內容）
pub fn reveal_later(win: HWND) {
    unsafe {
        crate::app::step("reveal_redraw");
        RedrawWindow(win, null(), null_mut(), RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        crate::app::step("reveal_gdiflush");
        GdiFlush();
        crate::app::step("reveal_dwmflush");
        windows_sys::Win32::Graphics::Dwm::DwmFlush();
        crate::app::step("reveal_done");
        SetTimer(win, TIMER_REVEAL, 40, None);
    }
}

/// WM_TIMER 收到 TIMER_REVEAL 時呼叫
pub fn reveal_now(win: HWND) {
    unsafe {
        KillTimer(win, TIMER_REVEAL);
        RedrawWindow(win, null(), null_mut(), RDW_ALLCHILDREN | RDW_UPDATENOW);
        let off: i32 = 0;
        DwmSetWindowAttribute(win, 13, &off as *const _ as *const _, 4);
    }
}

/// 對話框視窗程序開頭呼叫：處理背景與控制項配色
pub fn handle(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
    let p = pal();
    let (bg, ctl) = brushes();
    unsafe {
        match msg {
            WM_TIMER if wp == TIMER_REVEAL => {
                reveal_now(h);
                Some(0)
            }
            WM_ERASEBKGND => {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(h, &mut rc);
                FillRect(wp as HDC, &rc, bg);
                Some(1)
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORDLG => {
                let dc = wp as HDC;
                // 唯讀的編輯框也會送 CTLCOLORSTATIC
                let is_edit = class_of(lp as HWND) == "edit";
                SetTextColor(dc, if IsWindowEnabled(lp as HWND) != 0 { p.text } else { p.dim });
                SetBkColor(dc, if is_edit { p.ctl } else { p.bg });
                Some(if is_edit { ctl } else { bg } as LRESULT)
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                let dc = wp as HDC;
                SetTextColor(dc, p.text);
                SetBkColor(dc, p.ctl);
                Some(ctl as LRESULT)
            }
            WM_NOTIFY if lp != 0 => {
                let hdr = &*(lp as *const NMHDR);
                if hdr.code == NM_CUSTOMDRAW && modern() && class_of(hdr.hwndFrom) == "msctls_trackbar32" {
                    Some(draw_trackbar(&*(lp as *const NMCUSTOMDRAW)))
                } else {
                    None
                }
            }
            WM_DRAWITEM if lp != 0 => {
                let di = &*(lp as *const DRAWITEMSTRUCT);
                let mark = if di.CtlType == ODT_LISTBOX { GetWindowLongPtrW(di.hwndItem, GWLP_USERDATA) } else { 0 };
                if mark == OWN_LIST_MARK || mark == OWN_LIST_PATHS {
                    draw_list_item(di, mark == OWN_LIST_PATHS);
                    Some(1)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

/// 一般清單方塊（LISTBOX）建立時要加上的樣式：每一列由我們自己畫。
/// 系統畫的選取列在深色模式下會變成整條白底白字（字看不到），而且顏色不跟主題走；
/// 自己畫的話選取列和偏好設定左側的分頁清單同一個樣子，各版 Windows 也一致
pub const OWN_LIST_STYLE: u32 = (LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32;

/// 標記在清單方塊的 GWLP_USERDATA 上：WM_DRAWITEM 時認得是要自己畫的清單
/// （偏好設定、F1 搜尋各自處理的自繪清單沒有標記，不會被這裡接走）
const OWN_LIST_MARK: isize = 0x414D_4C42;
/// 同上，但每一列是檔案路徑：放不下時省略中間的資料夾，保留最後的檔名
const OWN_LIST_PATHS: isize = 0x414D_4C50;

/// 清單方塊建立（並設好字型）後呼叫：標記成自己畫，列高依字型決定。
/// 之後如果換了清單的字型，要再呼叫一次重算列高
pub fn own_list(h: HWND) {
    own_list_as(h, OWN_LIST_MARK);
}

/// 每一列是檔案路徑的清單（太長時保留檔名）
pub fn own_list_paths(h: HWND) {
    own_list_as(h, OWN_LIST_PATHS);
}

fn own_list_as(h: HWND, mark: isize) {
    if h.is_null() {
        return;
    }
    unsafe {
        SetWindowLongPtrW(h, GWLP_USERDATA, mark);
        let d = dpi_of(h);
        // 字高；拿不到 DC 時維持 0，改用下面的最小列高
        let mut text_h = 0;
        let dc = GetDC(h);
        if !dc.is_null() {
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            let old = if font.is_null() { null_mut() } else { SelectObject(dc, font as _) };
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            if GetTextMetricsW(dc, &mut tm) != 0 {
                text_h = tm.tmHeight;
            }
            if !old.is_null() {
                SelectObject(dc, old);
            }
            ReleaseDC(h, dc);
        }
        let row = (text_h + sc(6, d)).max(sc(18, d));
        SendMessageW(h, LB_SETITEMHEIGHT, 0, row as isize);
        // 一列放不下的字：滑鼠移上去用提示顯示完整的
        SetWindowSubclass(h, Some(list_tip_proc), LIST_TIP_SUBCLASS, 0);
    }
}

// ───────────── 清單：一列放不下的字，滑鼠移上去用提示顯示完整的 ─────────────

/// 清單每一列的字左右各留多少（96 DPI 的像素）；畫的時候和判斷「放不下」都用這兩個數字
const LIST_PAD_L: i32 = 9;
const LIST_PAD_R: i32 = 4;
const LIST_TIP_SUBCLASS: usize = 0x4C54;

thread_local! {
    /// 清單 → （提示視窗, 現在處理到第幾列；-1＝不在任何一列上）
    static LIST_TIPS: std::cell::RefCell<std::collections::HashMap<isize, (isize, i32)>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// 寬 row_w 的一列，字有多少空間可以畫
fn list_text_room(row_w: i32, dpi: u32) -> i32 {
    row_w - sc(LIST_PAD_L, dpi) - sc(LIST_PAD_R, dpi)
}

/// 這一列的字是不是被切掉了（畫的時候結尾變成「…」）：是的話回傳完整的字和這一列的位置
unsafe fn list_row_cut(h: HWND, row: usize) -> Option<(String, RECT)> {
    let cap = SendMessageW(h, LB_GETTEXTLEN, row, 0);
    if cap <= 0 {
        return None;
    }
    let mut buf = vec![0u16; cap as usize + 1];
    let n = SendMessageW(h, LB_GETTEXT, row, buf.as_mut_ptr() as isize).min(cap);
    let mut r: RECT = std::mem::zeroed();
    if n <= 0 || SendMessageW(h, LB_GETITEMRECT, row, &mut r as *mut _ as isize) == LB_ERR as isize {
        return None;
    }
    let dc = GetDC(h);
    if dc.is_null() {
        return None;
    }
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let old = if font.is_null() { null_mut() } else { SelectObject(dc, font as _) };
    let mut m = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    DrawTextW(dc, buf.as_ptr(), n as i32, &mut m, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
    if !old.is_null() {
        SelectObject(dc, old);
    }
    ReleaseDC(h, dc);
    (m.right - m.left > list_text_room(r.right - r.left, dpi_of(h))).then(|| (String::from_utf16_lossy(&buf[..n as usize]), r))
}

/// 顯示（或收起）清單的提示，放在那一列的正下方、對齊文字。回傳提示視窗（第一次用到才建立）
unsafe fn list_tip_track(mut tw: HWND, h: HWND, show: Option<(String, RECT)>) -> HWND {
    if tw.is_null() {
        if show.is_none() {
            return tw;
        }
        tw = CreateWindowExW(WS_EX_TOPMOST, TOOLTIPS_CLASSW, null(), WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP, 0, 0, 0, 0, h, null_mut(), null_mut(), null());
        let mut ti: TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
        // TTF_TRANSPARENT：提示蓋到下面幾列時，滑鼠訊息照樣交給清單，不會被提示擋住
        ti.uFlags = TTF_TRACK | TTF_ABSOLUTE | TTF_TRANSPARENT;
        ti.hwnd = h;
        ti.uId = 1;
        let empty = w(" ");
        ti.lpszText = empty.as_ptr() as *mut u16;
        SendMessageW(tw, TTM_ADDTOOLW, 0, &ti as *const _ as isize);
        // 非常長的字：超過這個寬度就換行，不會一行拉到螢幕外面
        SendMessageW(tw, TTM_SETMAXTIPWIDTH, 0, sc(460, dpi_of(h)) as isize);
        skin_control(tw);
        // 深色主題時提示也用深色（不指定的話是系統預設的淺色底）
        SetWindowTheme(tw, w(if pal().dark { "DarkMode_Explorer" } else { "Explorer" }).as_ptr(), null());
        // 用清單自己的字型：字的樣子和清單一致，清單顯示得出來的字提示也一定顯示得出來
        let font = SendMessageW(h, WM_GETFONT, 0, 0);
        if font != 0 {
            SendMessageW(tw, WM_SETFONT, font as usize, 1);
        }
    }
    let mut ti: TTTOOLINFOW = std::mem::zeroed();
    ti.cbSize = std::mem::size_of::<TTTOOLINFOW>() as u32;
    ti.hwnd = h;
    ti.uId = 1;
    let Some((label, r)) = show else {
        SendMessageW(tw, TTM_TRACKACTIVATE, 0, &ti as *const _ as isize);
        return tw;
    };
    let text = w(&label);
    ti.lpszText = text.as_ptr() as *mut u16;
    SendMessageW(tw, TTM_UPDATETIPTEXTW, 0, &ti as *const _ as isize);
    let d = dpi_of(h);
    let mut pt = POINT { x: r.left + sc(LIST_PAD_L - 3, d), y: r.bottom + sc(2, d) };
    ClientToScreen(h, &mut pt);
    SendMessageW(tw, TTM_TRACKPOSITION, 0, ((pt.y as u16 as isize) << 16) | (pt.x as u16 as isize));
    SendMessageW(tw, TTM_TRACKACTIVATE, 1, &ti as *const _ as isize);
    tw
}

/// 滑鼠現在在第 row 列（-1＝不在任何一列上）：換了一列才重新判斷要不要顯示提示
unsafe fn list_tip_at(h: HWND, row: i32) {
    let (tip, last) = LIST_TIPS.with(|m| m.borrow().get(&(h as isize)).copied()).unwrap_or((0, -2));
    if row == last {
        return;
    }
    let show = if row >= 0 { list_row_cut(h, row as usize) } else { None };
    let tip = list_tip_track(tip as HWND, h, show);
    LIST_TIPS.with(|m| m.borrow_mut().insert(h as isize, (tip as isize, row)));
}

/// 先收起來（點了、捲了、按了鍵）：滑鼠還在同一列的話不再跳出來，換一列才會
unsafe fn list_tip_hide(h: HWND) {
    if let Some((tip, row)) = LIST_TIPS.with(|m| m.borrow().get(&(h as isize)).copied()) {
        let tip = list_tip_track(tip as HWND, h, None);
        LIST_TIPS.with(|m| m.borrow_mut().insert(h as isize, (tip as isize, row)));
    }
}

unsafe extern "system" fn list_tip_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_MOUSEMOVE => {
            // 高位字不是 0＝游標不在任何一列上（清單下面的空白）
            let hit = SendMessageW(h, LB_ITEMFROMPOINT, 0, lp) as u32;
            list_tip_at(h, if hit >> 16 == 0 { (hit & 0xffff) as i32 } else { -1 });
            let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
        }
        WM_MOUSELEAVE => list_tip_at(h, -1),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MOUSEWHEEL | WM_VSCROLL | WM_KEYDOWN => list_tip_hide(h),
        WM_NCDESTROY => {
            if let Some((tip, _)) = LIST_TIPS.with(|m| m.borrow_mut().remove(&(h as isize))) {
                if tip != 0 {
                    DestroyWindow(tip as HWND);
                }
            }
            RemoveWindowSubclass(h, Some(list_tip_proc), LIST_TIP_SUBCLASS);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// 自己畫清單方塊的一列：選取列用主題的選取底色（圓角）加左側強調色細條。
/// 不管是哪一種重畫原因（整列、選取改變、焦點改變）都整列重畫，所以焦點框不必用 XOR 的方式切換
unsafe fn draw_list_item(di: &DRAWITEMSTRUCT, paths: bool) {
    // 空清單取得焦點時也會送來（itemID＝-1），沒有東西要畫
    if di.itemID == u32::MAX {
        return;
    }
    let p = pal();
    let (_, ctl) = brushes();
    let dc = di.hDC;
    let r = di.rcItem;
    FillRect(dc, &r, ctl);
    let d = dpi_of(di.hwndItem);
    let sel = di.itemState & ODS_SELECTED != 0;
    // 用鍵盤操作時（系統要求顯示焦點框）才標出焦點在哪一列；用滑鼠點的時候不畫
    let focus = di.itemState & ODS_FOCUS != 0 && di.itemState & ODS_NOFOCUSRECT == 0;
    let inner = RECT { left: r.left + sc(2, d), top: r.top + sc(1, d), right: r.right - sc(2, d), bottom: r.bottom - sc(1, d) };
    if sel || focus {
        if let Some(g) = crate::gfx::G::new(dc) {
            if sel {
                g.round_rect(&inner, sc(4, d), crate::gfx::argb(p.sel, 255));
                let bar = RECT { left: inner.left, top: inner.top + sc(4, d), right: inner.left + sc(3, d), bottom: inner.bottom - sc(4, d) };
                g.round_rect(&bar, sc(2, d), crate::gfx::argb(p.accent, 255));
            }
            if focus {
                let line = RECT { left: inner.left, top: inner.top, right: inner.right - 1, bottom: inner.bottom - 1 };
                g.round_outline(&line, sc(4, d), crate::gfx::argb(p.accent, 255), sc(1, d).max(1) as f32);
            }
        } else {
            if sel {
                let b = CreateSolidBrush(p.sel);
                FillRect(dc, &inner, b);
                DeleteObject(b as _);
            }
            if focus {
                DrawFocusRect(dc, &inner);
            }
        }
    }
    let cap = SendMessageW(di.hwndItem, LB_GETTEXTLEN, di.itemID as usize, 0);
    if cap <= 0 {
        return;
    }
    let mut buf = vec![0u16; cap as usize + 1];
    // 實際寫進緩衝區的字數以 LB_GETTEXT 的回傳值為準
    let n = SendMessageW(di.hwndItem, LB_GETTEXT, di.itemID as usize, buf.as_mut_ptr() as isize).min(cap);
    if n <= 0 {
        return;
    }
    let mut tr_ = RECT { left: r.left + sc(LIST_PAD_L, d), top: r.top, right: r.right - sc(LIST_PAD_R, d), bottom: r.bottom };
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, if di.itemState & ODS_DISABLED != 0 { p.dim } else { p.text });
    // 路徑清單：放不下時省略中間的資料夾、保留檔名；其他清單省略結尾
    let cut = if paths { DT_PATH_ELLIPSIS } else { DT_END_ELLIPSIS };
    DrawTextW(dc, buf.as_ptr(), n as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | cut);
}

/// 清單：欄位標題自己畫（標題列是清單的子視窗，它的自繪通知送到清單這裡）。
/// 系統畫的標題文字一律是黑色，深色主題下幾乎看不到；自己畫的話各版 Windows 看起來也一致
unsafe extern "system" fn list_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_NOTIFY && lp != 0 {
        let hdr = &*(lp as *const NMHDR);
        if hdr.code == NM_CUSTOMDRAW && hdr.hwndFrom == SendMessageW(h, LVM_GETHEADER, 0, 0) as HWND {
            let cd = &*(lp as *const NMCUSTOMDRAW);
            match cd.dwDrawStage {
                CDDS_PREPAINT => return (CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT) as LRESULT,
                CDDS_POSTPAINT => {
                    // 最後一欄右邊剩下的空白也補上同樣的底色（舊版 Windows 那裡會是白的）
                    let p = pal();
                    let n = SendMessageW(hdr.hwndFrom, HDM_GETITEMCOUNT, 0, 0);
                    let mut last: RECT = std::mem::zeroed();
                    if n > 0 {
                        SendMessageW(hdr.hwndFrom, HDM_GETITEMRECT, (n - 1) as usize, &mut last as *mut _ as isize);
                    }
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(hdr.hwndFrom, &mut rc);
                    if last.right < rc.right {
                        let br = CreateSolidBrush(mix(p.ctl, p.text, 0.08));
                        FillRect(cd.hdc, &RECT { left: last.right, top: rc.top, right: rc.right, bottom: rc.bottom }, br);
                        DeleteObject(br);
                        let line = CreateSolidBrush(mix(p.ctl, p.text, 0.22));
                        FillRect(cd.hdc, &RECT { left: last.right, top: rc.bottom - 1, right: rc.right, bottom: rc.bottom }, line);
                        DeleteObject(line);
                    }
                    return CDRF_DODEFAULT as LRESULT;
                }
                CDDS_ITEMPREPAINT => {
                    let p = pal();
                    let mut buf = [0u16; 128];
                    let mut it: HDITEMW = std::mem::zeroed();
                    it.mask = HDI_TEXT | HDI_FORMAT;
                    it.pszText = buf.as_mut_ptr();
                    it.cchTextMax = buf.len() as i32;
                    SendMessageW(hdr.hwndFrom, HDM_GETITEMW, cd.dwItemSpec, &mut it as *mut _ as isize);
                    let n = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
                    let pressed = cd.uItemState & CDIS_SELECTED != 0;
                    let bg = mix(p.ctl, p.text, if pressed { 0.16 } else { 0.08 });
                    let br = CreateSolidBrush(bg);
                    FillRect(cd.hdc, &cd.rc, br);
                    DeleteObject(br);
                    // 欄與欄之間、標題和內容之間各一條細線
                    let line = CreateSolidBrush(mix(p.ctl, p.text, 0.22));
                    FillRect(cd.hdc, &RECT { left: cd.rc.right - 1, top: cd.rc.top + 3, right: cd.rc.right, bottom: cd.rc.bottom - 3 }, line);
                    FillRect(cd.hdc, &RECT { left: cd.rc.left, top: cd.rc.bottom - 1, right: cd.rc.right, bottom: cd.rc.bottom }, line);
                    DeleteObject(line);
                    let pad = (cd.rc.bottom - cd.rc.top) / 3;
                    let mut r = RECT { left: cd.rc.left + pad, top: cd.rc.top, right: cd.rc.right - pad, bottom: cd.rc.bottom };
                    let align = if it.fmt & HDF_RIGHT != 0 {
                        DT_RIGHT
                    } else if it.fmt & HDF_CENTER != 0 {
                        DT_CENTER
                    } else {
                        DT_LEFT
                    };
                    SetBkMode(cd.hdc, TRANSPARENT as _);
                    SetTextColor(cd.hdc, p.text);
                    DrawTextW(cd.hdc, buf.as_ptr(), n as i32, &mut r, align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX);
                    return CDRF_SKIPDEFAULT as LRESULT;
                }
                _ => {}
            }
        }
    }
    DefSubclassProc(h, msg, wp, lp)
}

/// 勾選框／選項鈕／群組框：框用系統主題畫，文字用主題色
unsafe extern "system" fn button_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            paint_button(h, dc);
            EndPaint(h, &ps);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PRINTCLIENT => {
            paint_button(h, wp as HDC);
            0
        }
        WM_NCDESTROY => {
            RemovePropW(h, w(KIND_PROP).as_ptr());
            RemovePropW(h, w(PAINT_PROP).as_ptr());
            RemoveWindowSubclass(h, Some(button_proc), 1);
            DefSubclassProc(h, msg, wp, lp)
        }
        // 狀態改變時預設程序會直接畫，改成整個重畫
        BM_SETCHECK | BM_SETSTATE | BM_SETSTYLE | WM_ENABLE | WM_SETTEXT | WM_SETFOCUS | WM_KILLFOCUS | WM_MOUSELEAVE | WM_LBUTTONUP | WM_LBUTTONDOWN | WM_KEYDOWN | WM_KEYUP => {
            let r = DefSubclassProc(h, msg, wp, lp);
            InvalidateRect(h, null(), 0);
            r
        }
        WM_UPDATEUISTATE => {
            let r = DefSubclassProc(h, msg, wp, lp);
            InvalidateRect(h, null(), 0);
            r
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

/// 群組框：只畫框線和標題，不塗滿內部（內部是其他控制項）
unsafe fn paint_group(h: HWND, dc: HDC) {
    let p = pal();
    let (bg, _) = brushes();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    FillRect(dc, &rc, bg);
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    let d = dpi_of(h);
    let mut tm: TEXTMETRICW = std::mem::zeroed();
    GetTextMetricsW(dc, &mut tm);
    let top = tm.tmHeight / 2;
    if modern() {
        if let Some(g) = G::new(dc) {
            g.round_outline(&rect(0, top, rc.right - 1, rc.bottom - 1), sc(8, d), argb(p.line, 255), 1.0);
        }
    } else {
        let br = CreateSolidBrush(p.line);
        FrameRect(dc, &rect(0, top, rc.right, rc.bottom), br);
        DeleteObject(br as _);
    }
    let text = get_text(h);
    let t: Vec<u16> = text.encode_utf16().collect();
    if !t.is_empty() {
        let mut sz: SIZE = std::mem::zeroed();
        GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
        let tr_ = rect(sc(8, d), 0, sc(8, d) + sz.cx + sc(8, d), tm.tmHeight);
        FillRect(dc, &tr_, bg);
        let mut r2 = rect(tr_.left + sc(4, d), 0, tr_.right, tm.tmHeight);
        SetTextColor(dc, p.dim);
        if !t.is_empty() {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r2, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
        }
    }
    SelectObject(dc, of);
}

unsafe fn paint_button(h: HWND, hdc: HDC) {
    if let Some(f) = painter_of(h) {
        f(h, hdc);
        return;
    }
    if GetWindowLongW(h, GWL_STYLE) as u32 & 0xF == 7 {
        paint_group(h, hdc);
        return;
    }
    if GetWindowLongW(h, GWL_STYLE) as u32 & 0xF <= 1 {
        paint_push(h, hdc);
        return;
    }
    let p = pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let (bg, _) = brushes();
    FillRect(dc, &rc, bg);
    // 父視窗的背景（放在卡片上時，四周才會是卡片的顏色）
    DrawThemeParentBackground(h, dc, &rc);
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    let style = GetWindowLongW(h, GWL_STYLE) as u32 & 0xF;
    let enabled = IsWindowEnabled(h) != 0;
    let text = get_text(h);
    let t: Vec<u16> = text.encode_utf16().collect();
    let d = dpi_of(h);
    if style == 7 {
        // 群組框：細框線＋左上角標題
        let mut tm: TEXTMETRICW = std::mem::zeroed();
        GetTextMetricsW(dc, &mut tm);
        let top = tm.tmHeight / 2;
        let frame = rect(0, top, w_, ht);
        let br = CreateSolidBrush(p.line);
        FrameRect(dc, &frame, br);
        DeleteObject(br as _);
        if !t.is_empty() {
            let mut sz: SIZE = std::mem::zeroed();
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            let tr_ = rect(sc(8, d), 0, sc(8, d) + sz.cx + sc(8, d), tm.tmHeight);
            FillRect(dc, &tr_, bg);
            let mut r2 = rect(tr_.left + sc(4, d), 0, tr_.right, tm.tmHeight);
            SetTextColor(dc, p.dim);
            if !t.is_empty() {
                DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r2, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX);
            }
        }
    } else {
        let radio = matches!(style, 4 | 9);
        let checked = SendMessageW(h, BM_GETCHECK, 0, 0) == BST_CHECKED as isize;
        let state = SendMessageW(h, BM_GETSTATE, 0, 0) as u32;
        let pressed = state & BST_PUSHED != 0;
        let hot = state & BST_HOT != 0;
        let switch = kind_of(h) == KIND_SWITCH;
        let mark = if modern() || switch {
            draw_check(dc, d, ht, w_, radio, switch, checked, SendMessageW(h, BM_GETCHECK, 0, 0) == BST_INDETERMINATE as isize, enabled, hot, pressed, &p)
        } else {
            // 傳統樣式：系統主題的勾選框、選項鈕
            let base = if !enabled { 4 } else if pressed { 3 } else if hot { 2 } else { 1 };
            let st = base + if checked { 4 } else { 0 };
            let part = if radio { 2 } else { 3 }; // BP_RADIOBUTTON／BP_CHECKBOX
            let box_sz = sc(13, d);
            let by = (ht - box_sz) / 2;
            let br = rect(0, by, box_sz, by + box_sz);
            let cls = w(if p.dark { "DarkMode_Explorer::Button" } else { "Button" });
            let mut th = OpenThemeData(h, cls.as_ptr());
            if th == 0 {
                th = OpenThemeData(h, w("Button").as_ptr());
            }
            if th != 0 {
                DrawThemeBackground(th, dc, part, st, &br, null());
                CloseThemeData(th);
            } else {
                let mut r = br;
                DrawFrameControl(dc, &mut r, DFC_BUTTON, if radio { DFCS_BUTTONRADIO } else { DFCS_BUTTONCHECK } | if checked { DFCS_CHECKED } else { 0 });
            }
            box_sz - sc(2, d)
        };
        let mut tr_ = rect(mark + sc(8, d), 0, w_, ht);
        SetTextColor(dc, if enabled { p.text } else { p.dim });
        if !t.is_empty() && !switch {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
        let focus = GetFocus() == h && SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
        if focus && switch {
            if let Some(g) = G::new(dc) {
                g.round_outline(&rect(w_ - mark - sc(3, d), (ht - sc(20, d)) / 2 - sc(3, d), w_ - 1, (ht + sc(20, d)) / 2 + sc(2, d)), sc(13, d), argb(p.accent, 255), 1.5);
            }
        }
        if focus && !switch && !t.is_empty() {
            let mut sz: SIZE = std::mem::zeroed();
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            let fr = rect(tr_.left - 2, (ht - sz.cy) / 2 - 1, tr_.left + sz.cx + 2, (ht + sz.cy) / 2 + 1);
            DrawFocusRect(dc, &fr);
        }
    }
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

// ───────────── 現代樣式：圓角按鈕、勾選框、開關、下拉、輸入框、滑桿 ─────────────
// 使用者可以在「偏好設定 › 外觀」切回傳統樣式（系統主題畫的控制項）。
// 切換後新開的視窗才會換；已經開著的視窗維持原樣。

/// 控制項樣式的設定值：modern（預設）或 classic
pub fn style_mode() -> String {
    let v = crate::appcfg::ext("ctl_style", "modern");
    if v == "classic" {
        v
    } else {
        "modern".into()
    }
}

/// 0＝還沒讀設定、1＝現代、2＝傳統（重畫時一直會問，不要每次都去讀設定）
static STYLE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 現在是不是現代樣式
pub fn modern() -> bool {
    match STYLE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => true,
        2 => false,
        _ => {
            let m = style_mode() != "classic";
            STYLE.store(if m { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
            m
        }
    }
}

/// 設定改了：下次再問時重新讀
pub fn style_changed() {
    STYLE.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// 視窗建立之後才加的控制項（偏好設定換頁時的標籤）：補套一次外觀
pub fn apply_control(h: HWND) {
    skin_control(h);
}

/// 外觀完全交給別處畫的按鈕（待機畫面的背景圖磚、關鍵字小方塊）。它還是一個系統按鈕：鍵盤操作、
/// 給螢幕閱讀程式的名稱（視窗文字）和狀態（有沒有選取、焦點在不在）都照舊，只有畫面由登記的函式畫
pub type Painter = unsafe fn(HWND, HDC);
const PAINT_PROP: &str = "AmberPaint";

pub fn set_painter(h: HWND, f: Painter) {
    unsafe {
        SetPropW(h, w(PAINT_PROP).as_ptr(), f as usize as HANDLE);
        SetWindowSubclass(h, Some(button_proc), 1, 0);
    }
}

fn painter_of(h: HWND) -> Option<Painter> {
    let p = unsafe { GetPropW(h, w(PAINT_PROP).as_ptr()) } as usize;
    // 這個屬性只有 set_painter 會寫，裡面一定是它收到的那個函式
    (p != 0).then(|| unsafe { std::mem::transmute::<usize, Painter>(p) })
}

/// 滑鼠是不是正停在這個按鈕上（給自己畫外觀的按鈕用）
pub fn button_hot(h: HWND) -> bool {
    unsafe { SendMessageW(h, BM_GETSTATE, 0, 0) as u32 & BST_HOT != 0 }
}

/// 讓自己的容器視窗（要有 WS_EX_CLIENTEDGE）有和輸入框一樣的圓角外框
pub fn frame_like_edit(h: HWND) {
    if modern() {
        unsafe {
            SetWindowSubclass(h, Some(edit_proc), 4, 0);
        }
    }
}

/// 控制項的外觀種類，記在視窗屬性上（對話框自己指定；沒指定就看控制項的樣式）
const KIND_PROP: &str = "AmberKind";
/// 主要按鈕（強調色）
pub const KIND_PRIMARY: isize = 1;
/// 分頁標籤（沒選中的）
pub const KIND_TAB: isize = 2;
/// 分頁標籤（選中的）
pub const KIND_TAB_ON: isize = 3;
/// 開關（勾選框畫成開關，靠右，不畫文字；文字留給螢幕閱讀程式）
pub const KIND_SWITCH: isize = 4;
/// 沒有底色的文字按鈕
pub const KIND_GHOST: isize = 5;
/// 分頁標籤（沒選中、但裡面有符合搜尋的項目）：文字用強調色
pub const KIND_TAB_HIT: isize = 6;
/// 清除／關閉用的小按鈕：畫一個 ×，不畫文字（文字留給螢幕閱讀程式）
pub const KIND_CLOSE: isize = 7;

pub fn set_kind(h: HWND, kind: isize) {
    unsafe {
        SetPropW(h, w(KIND_PROP).as_ptr(), kind as HANDLE);
        InvalidateRect(h, null(), 0);
    }
}

fn kind_of(h: HWND) -> isize {
    unsafe { GetPropW(h, w(KIND_PROP).as_ptr()) as isize }
}

/// 顏色的亮度（0～1）
fn luma(c: COLORREF) -> f32 {
    ((c & 0xFF) as f32 * 0.299 + ((c >> 8) & 0xFF) as f32 * 0.587 + ((c >> 16) & 0xFF) as f32 * 0.114) / 255.0
}

/// 放在強調色上面的文字顏色：強調色亮就用深色字，暗就用白字
pub fn on_accent(accent: COLORREF) -> COLORREF {
    if luma(accent) > 0.55 {
        mix(accent, 0x000000, 0.78)
    } else {
        0x00FF_FFFF
    }
}

/// 卡片（偏好設定裡一組設定的底）的顏色
pub fn card_color() -> COLORREF {
    let p = pal();
    if p.dark {
        mix(p.bg, p.text, DARK_CARD)
    } else {
        mix(p.bg, 0x00FF_FFFF, 0.6)
    }
}

/// 畫勾選框、選項鈕或開關，回傳圖形佔的寬度。開關靠右，其他靠左
#[allow(clippy::too_many_arguments)]
unsafe fn draw_check(dc: HDC, d: u32, ht: i32, w_: i32, radio: bool, switch: bool, checked: bool, mixed: bool, enabled: bool, hot: bool, pressed: bool, p: &Pal) -> i32 {
    let Some(g) = G::new(dc) else { return sc(16, d) };
    let on = if enabled { p.accent } else { mix(p.bg, p.text, 0.3) };
    let on = if pressed { mix(on, p.bg, 0.2) } else if hot && enabled { mix(on, 0x00FF_FFFF, 0.12) } else { on };
    let edge = mix(p.bg, p.text, if !enabled { 0.25 } else if hot { 0.75 } else { 0.5 });
    if switch {
        let (tw, th) = (sc(38, d), sc(20, d));
        let (x, y) = (w_ - tw - 1, (ht - th) / 2);
        let track = rect(x, y, x + tw, y + th);
        if checked {
            g.round_rect(&track, th / 2, argb(on, 255));
        } else {
            g.round_rect(&track, th / 2, argb(mix(p.bg, p.text, if hot { 0.34 } else { 0.26 }), 255));
        }
        let r = th / 2 - sc(3, d);
        let cx = if checked { x + tw - th / 2 } else { x + th / 2 };
        g.circle(cx, y + th / 2, r, argb(if checked { on_accent(on) } else { mix(p.bg, p.text, 0.92) }, 255));
        return tw;
    }
    let sz = sc(16, d);
    let y = (ht - sz) / 2;
    let b = rect(0, y, sz, y + sz);
    if radio {
        let (cx, cy, r) = (sz / 2, y + sz / 2, sz / 2);
        if checked {
            g.circle(cx, cy, r, argb(on, 255));
            g.circle(cx, cy, (r * 2 / 5).max(2), argb(on_accent(on), 255));
        } else {
            g.ring(cx, cy, r - 1, argb(edge, 255), 1.5);
        }
    } else if checked || mixed {
        g.round_rect(&b, sc(4, d), argb(on, 255));
        let c = argb(on_accent(on), 255);
        let u = sz as f32 / 16.0;
        let pt = |x: f32, yy: f32| ((x * u).round() as i32, y + (yy * u).round() as i32);
        if mixed && !checked {
            let (a, e) = (pt(4.0, 8.0), pt(12.0, 8.0));
            g.line(a.0, a.1, e.0, e.1, c, 1.8 * u);
        } else {
            let (a, m, e) = (pt(3.6, 8.4), pt(6.6, 11.3), pt(12.4, 4.9));
            g.line(a.0, a.1, m.0, m.1, c, 1.8 * u);
            g.line(m.0, m.1, e.0, e.1, c, 1.8 * u);
        }
    } else {
        g.round_outline(&rect(0, y, sz - 1, y + sz - 1), sc(4, d), argb(edge, 255), 1.5);
    }
    sz
}

/// 一般按鈕：圓角；主要按鈕用強調色；分頁標籤是膠囊形
unsafe fn paint_push(h: HWND, hdc: HDC) {
    let p = pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let (bg, _) = brushes();
    FillRect(dc, &rc, bg);
    DrawThemeParentBackground(h, dc, &rc);
    let d = dpi_of(h);
    let kind = kind_of(h);
    let enabled = IsWindowEnabled(h) != 0;
    let state = SendMessageW(h, BM_GETSTATE, 0, 0) as u32;
    let (pressed, hot) = (state & BST_PUSHED != 0, state & BST_HOT != 0 && enabled);
    let focus = GetFocus() == h && SendMessageW(h, WM_QUERYUISTATE, 0, 0) as u32 & UISF_HIDEFOCUS == 0;
    // （底色, 框線, 文字）；None＝不畫
    let plain = mix(p.bg, p.text, if p.dark { DARK_BTN } else { 0.05 });
    let (fill, edge, text) = match kind {
        KIND_PRIMARY if enabled => {
            let a = if pressed { mix(p.accent, p.bg, 0.2) } else if hot { mix(p.accent, 0x00FF_FFFF, 0.14) } else { p.accent };
            (Some(a), None, on_accent(a))
        }
        KIND_TAB_ON => (Some(p.sel), None, p.text),
        KIND_TAB | KIND_GHOST | KIND_TAB_HIT | KIND_CLOSE => {
            // 深色主題的卡片本身已經比底色亮，滑過的底色要再亮一階才看得出來
            let (hot_t, down_t) = if p.dark { (0.15, 0.20) } else { (0.09, 0.14) };
            let f = if pressed { Some(mix(p.bg, p.text, down_t)) } else if hot { Some(mix(p.bg, p.text, hot_t)) } else { None };
            let t = if kind == KIND_TAB_HIT {
                p.accent
            } else if hot || kind == KIND_GHOST {
                p.text
            } else {
                p.dim
            };
            (f, None, t)
        }
        _ => {
            let f = if !enabled { mix(p.bg, p.text, if p.dark { 0.105 } else { 0.05 }) } else if pressed { mix(plain, p.bg, 0.35) } else if hot { mix(plain, p.text, 0.08) } else { plain };
            // 框線比按鈕底色再亮一點，按鈕的邊界才清楚
            (Some(f), Some(mix(p.bg, p.text, if p.dark { 0.29 } else { 0.18 })), if enabled { p.text } else { p.dim })
        }
    };
    let radius = if matches!(kind, KIND_TAB | KIND_TAB_ON | KIND_TAB_HIT) { ht / 2 } else { sc(7, d) };
    if let Some(g) = G::new(dc) {
        if let Some(f) = fill {
            g.round_rect(&rc, radius, argb(f, 255));
        }
        if let Some(e) = edge {
            g.round_outline(&rect(0, 0, w_ - 1, ht - 1), radius, argb(e, 255), 1.0);
        }
        if focus {
            g.round_outline(&rect(1, 1, w_ - 2, ht - 2), (radius - 1).max(1), argb(if kind == KIND_PRIMARY { on_accent(p.accent) } else { p.accent }, 255), 1.5);
        }
        if kind == KIND_CLOSE {
            // 畫在正中間的 ×
            let (cx, cy, a) = (w_ / 2, ht / 2, sc(4, d));
            let c = argb(text, 255);
            g.line(cx - a, cy - a, cx + a, cy + a, c, 1.6);
            g.line(cx - a, cy + a, cx + a, cy - a, c, 1.6);
        }
    }
    let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, text);
    let t: Vec<u16> = get_text(h).encode_utf16().collect();
    if !t.is_empty() && kind != KIND_CLOSE {
        let st = GetWindowLongW(h, GWL_STYLE) as u32;
        let pad = sc(6, d);
        let mut tr_ = rect(pad, 0, w_ - pad, ht);
        let align = match st & 0x300 {
            0x100 => DT_LEFT,
            0x200 => DT_RIGHT,
            _ => DT_CENTER,
        };
        // 分頁標籤的文字是分頁名稱，裡面的 & 就是 &（一般按鈕的 & 是快速鍵記號）
        let align = if matches!(kind, KIND_TAB | KIND_TAB_ON | KIND_TAB_HIT) { align | DT_NOPREFIX } else { align };
        if st & BS_MULTILINE as u32 != 0 {
            // 多行：先量高度再垂直置中
            let mut m = tr_;
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut m, align | DT_WORDBREAK | DT_CALCRECT);
            let hh = m.bottom - m.top;
            tr_.top = ((ht - hh) / 2).max(0);
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, align | DT_WORDBREAK);
        } else {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
    }
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

/// 下拉選單（只能選的那種）：資料 bit0＝滑鼠在上面
unsafe extern "system" fn combo_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, data: usize) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            paint_combo(h, dc, data & 1 != 0);
            EndPaint(h, &ps);
            0
        }
        WM_PRINTCLIENT => {
            paint_combo(h, wp as HDC, false);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            if data & 1 == 0 {
                SetWindowSubclass(h, Some(combo_proc), 3, 1);
                let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut tme);
                InvalidateRect(h, null(), 0);
            }
            DefSubclassProc(h, msg, wp, lp)
        }
        WM_MOUSELEAVE => {
            SetWindowSubclass(h, Some(combo_proc), 3, 0);
            InvalidateRect(h, null(), 0);
            DefSubclassProc(h, msg, wp, lp)
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(h, Some(combo_proc), 3);
            DefSubclassProc(h, msg, wp, lp)
        }
        // 這些會改變外觀：系統處理完後整個重畫
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_MOUSEWHEEL | WM_SETTEXT | WM_CAPTURECHANGED | WM_COMMAND | CB_SETCURSEL | CB_SHOWDROPDOWN
        | CB_RESETCONTENT | CB_ADDSTRING | CB_DELETESTRING | CB_INSERTSTRING | CB_SELECTSTRING => {
            let r = DefSubclassProc(h, msg, wp, lp);
            InvalidateRect(h, null(), 0);
            r
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

unsafe fn paint_combo(h: HWND, hdc: HDC, hot: bool) {
    let p = pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let (bg, _) = brushes();
    FillRect(dc, &rc, bg);
    DrawThemeParentBackground(h, dc, &rc);
    let d = dpi_of(h);
    let enabled = IsWindowEnabled(h) != 0;
    let open = SendMessageW(h, CB_GETDROPPEDSTATE, 0, 0) != 0;
    let focus = GetFocus() == h;
    let fill = if !enabled { mix(p.bg, p.text, 0.04) } else if hot || open { mix(p.ctl, p.text, 0.06) } else { p.ctl };
    let edge = if (focus || open) && enabled { p.accent } else { mix(p.bg, p.text, if hot { 0.4 } else { 0.25 }) };
    if let Some(g) = G::new(dc) {
        g.round_rect(&rc, sc(7, d), argb(fill, 255));
        g.round_outline(&rect(0, 0, w_ - 1, ht - 1), sc(7, d), argb(edge, 255), 1.0);
        // 箭頭
        let (cx, cy, a) = (w_ - sc(15, d), ht / 2, sc(4, d));
        let c = argb(if enabled { mix(p.dim, p.text, if hot { 0.7 } else { 0.2 }) } else { p.dim }, 255);
        let wd = 1.5 * d as f32 / 96.0;
        g.line(cx - a, cy - a / 2, cx, cy + a / 2, c, wd);
        g.line(cx, cy + a / 2, cx + a, cy - a / 2, c, wd);
    }
    let cur = SendMessageW(h, CB_GETCURSEL, 0, 0);
    if cur >= 0 {
        let len = SendMessageW(h, CB_GETLBTEXTLEN, cur as usize, 0);
        if len > 0 {
            let mut buf = vec![0u16; len as usize + 1];
            SendMessageW(h, CB_GETLBTEXT, cur as usize, buf.as_mut_ptr() as isize);
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            let of = SelectObject(dc, font as _);
            SetBkMode(dc, TRANSPARENT as _);
            SetTextColor(dc, if enabled { p.text } else { p.dim });
            let mut tr_ = rect(sc(10, d), 0, w_ - sc(28, d), ht);
            DrawTextW(dc, buf.as_ptr(), len as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(dc, of);
        }
    }
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

thread_local! {
    /// 輸入框沒填時顯示的提示文字（視窗代碼 → 文字）。系統內建的提示在深色主題下太暗、看不清楚，所以自己畫
    static CUES: std::cell::RefCell<std::collections::HashMap<isize, Vec<u16>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// 設定輸入框沒填時顯示的提示文字。現代樣式自己畫（顏色跟著主題的次要文字色）；傳統樣式用系統內建的
pub fn set_cue(h: HWND, text: &str) {
    if h.is_null() {
        return;
    }
    if modern() {
        CUES.with(|c| c.borrow_mut().insert(h as isize, text.encode_utf16().collect()));
        unsafe {
            // 提示是 edit_proc 畫的：還沒套用外觀的輸入框先裝上（重複裝沒有影響）
            SetWindowSubclass(h, Some(edit_proc), 4, 0);
            InvalidateRect(h, null(), 1);
        }
    } else {
        let t = w(text);
        unsafe {
            SendMessageW(h, EM_SETCUEBANNER, 1, t.as_ptr() as isize);
        }
    }
}

/// 輸入框是空的而且有提示文字：畫上去
unsafe fn paint_cue(h: HWND) {
    if GetWindowTextLengthW(h) != 0 {
        return;
    }
    let Some(t) = CUES.with(|c| c.borrow().get(&(h as isize)).cloned()) else { return };
    if t.is_empty() {
        return;
    }
    let p = pal();
    let dc = GetDC(h);
    if dc.is_null() {
        return;
    }
    // 文字要畫在輸入框自己排字的那個範圍裡
    let mut r: RECT = std::mem::zeroed();
    SendMessageW(h, EM_GETRECT, 0, &mut r as *mut RECT as isize);
    let of = SelectObject(dc, SendMessageW(h, WM_GETFONT, 0, 0) as HGDIOBJ);
    SetBkMode(dc, TRANSPARENT as _);
    // 比次要文字再亮一點：深色主題下對比約 4.8:1，看得清楚，又和真正輸入的字分得出來
    SetTextColor(dc, mix(p.dim, p.text, 0.2));
    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r, DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    SelectObject(dc, of);
    ReleaseDC(h, dc);
}

/// 輸入框：系統畫完邊框後，把邊框那一圈改畫成圓角（有焦點時用強調色）；沒填時畫提示文字
unsafe extern "system" fn edit_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_NCPAINT => {
            let r = DefSubclassProc(h, msg, wp, lp);
            paint_edit_frame(h);
            r
        }
        WM_PAINT => {
            let r = DefSubclassProc(h, msg, wp, lp);
            paint_cue(h);
            r
        }
        WM_SETFOCUS | WM_KILLFOCUS | WM_ENABLE => {
            let r = DefSubclassProc(h, msg, wp, lp);
            RedrawWindow(h, null(), null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_NOCHILDREN);
            r
        }
        // 內容從有變沒有、從沒有變有時，輸入框自己只重畫文字那一小塊：整個重畫，提示文字才會出現或清乾淨
        WM_CHAR | WM_KEYDOWN | WM_SETTEXT | WM_CUT | WM_PASTE | WM_CLEAR | WM_UNDO => {
            let before = GetWindowTextLengthW(h);
            let r = DefSubclassProc(h, msg, wp, lp);
            if (before == 0) != (GetWindowTextLengthW(h) == 0) && CUES.with(|c| c.borrow().contains_key(&(h as isize))) {
                InvalidateRect(h, null(), 1);
            }
            r
        }
        WM_NCDESTROY => {
            CUES.with(|c| c.borrow_mut().remove(&(h as isize)));
            RemoveWindowSubclass(h, Some(edit_proc), 4);
            DefSubclassProc(h, msg, wp, lp)
        }
        _ => DefSubclassProc(h, msg, wp, lp),
    }
}

unsafe fn paint_edit_frame(h: HWND) {
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let (w_, ht) = (wr.right - wr.left, wr.bottom - wr.top);
    let mut pt = POINT { x: 0, y: 0 };
    ClientToScreen(h, &mut pt);
    // 邊框有多粗：看工作區離視窗左上角多遠（沒有邊框的輸入框不用畫）。
    // 捲軸在左邊的輸入框，左邊量到的會多一個捲軸的寬度，所以取左、上兩個裡小的那個
    let b = (pt.x - wr.left).min(pt.y - wr.top);
    if b <= 0 || w_ <= b * 2 || ht <= b * 2 {
        return;
    }
    let (bx, by) = (b, b);
    let p = pal();
    let d = dpi_of(h);
    let dc = GetWindowDC(h);
    if dc.is_null() {
        return;
    }
    // 只畫最外面那一圈邊框；圈裡面（文字和捲軸都在這個範圍裡）整塊排除，不會畫到
    ExcludeClipRect(dc, bx, by, w_ - bx, ht - by);
    let full = rect(0, 0, w_, ht);
    let (bg, _) = brushes();
    FillRect(dc, &full, bg);
    // DrawThemeParentBackground 把 DC 的原點當成「工作區」的左上角；這個 DC 是整個視窗的，
    // 先把原點移到工作區再呼叫，父視窗的底（卡片、側欄的顏色）才不會偏掉一個邊框的寬度
    let mut old = POINT { x: 0, y: 0 };
    SetViewportOrgEx(dc, bx, by, &mut old);
    DrawThemeParentBackground(h, dc, &rect(-bx, -by, w_ - bx, ht - by));
    SetViewportOrgEx(dc, old.x, old.y, null_mut());
    let focus = GetFocus() == h && IsWindowEnabled(h) != 0;
    if let Some(g) = G::new(dc) {
        let r = sc(5, d).min(bx.min(by) * 3);
        g.round_rect(&full, r, argb(p.ctl, 255));
        g.round_outline(&rect(0, 0, w_ - 1, ht - 1), r, argb(if focus { p.accent } else { mix(p.bg, p.text, 0.25) }, 255), 1.0);
    }
    ReleaseDC(h, dc);
}

/// 滑桿：軌道是一條圓角線（左邊到圓鈕塗強調色），圓鈕是實心圓
unsafe fn draw_trackbar(cd: &NMCUSTOMDRAW) -> LRESULT {
    const TBCD_THUMB: usize = 2;
    const TBCD_CHANNEL: usize = 3;
    const TBM_GETTHUMBRECT: u32 = WM_USER + 25;
    match cd.dwDrawStage {
        CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW as LRESULT,
        CDDS_ITEMPREPAINT => {
            let h = cd.hdr.hwndFrom;
            let p = pal();
            let d = dpi_of(h);
            let enabled = IsWindowEnabled(h) != 0;
            let vertical = GetWindowLongW(h, GWL_STYLE) as u32 & TBS_VERT != 0;
            let Some(g) = G::new(cd.hdc) else { return CDRF_DODEFAULT as LRESULT };
            let accent = if enabled { p.accent } else { mix(p.bg, p.text, 0.35) };
            match cd.dwItemSpec {
                TBCD_CHANNEL => {
                    let mut th: RECT = std::mem::zeroed();
                    SendMessageW(h, TBM_GETTHUMBRECT, 0, &mut th as *mut RECT as isize);
                    let t = sc(4, d);
                    let track = argb(mix(p.bg, p.text, 0.24), 255);
                    // 範圍跨過 0 的滑桿（亮度 -100～100、等化器）：從 0 的位置塗到圓鈕；其他的從最小值那一頭塗起
                    let (min, max) = (SendMessageW(h, TBM_GETRANGEMIN, 0, 0) as i32, SendMessageW(h, TBM_GETRANGEMAX, 0, 0) as i32);
                    let zero = (min < 0 && max > 0).then(|| (-min) as f32 / (max - min) as f32);
                    if vertical {
                        let cx = (cd.rc.left + cd.rc.right) / 2;
                        let r = rect(cx - t / 2, cd.rc.top, cx - t / 2 + t, cd.rc.bottom);
                        g.round_rect(&r, t / 2, track);
                        if let Some(z) = zero {
                            let zy = r.top + ((r.bottom - r.top) as f32 * z) as i32;
                            let mid = ((th.top + th.bottom) / 2).clamp(r.top, r.bottom);
                            if (mid - zy).abs() > t / 2 {
                                g.round_rect(&rect(r.left, zy.min(mid), r.right, zy.max(mid)), t / 2, argb(accent, 255));
                            }
                        }
                    } else {
                        let cy = (cd.rc.top + cd.rc.bottom) / 2;
                        let r = rect(cd.rc.left, cy - t / 2, cd.rc.right, cy - t / 2 + t);
                        g.round_rect(&r, t / 2, track);
                        let mid = ((th.left + th.right) / 2).clamp(r.left, r.right);
                        let from = zero.map_or(r.left, |z| r.left + ((r.right - r.left) as f32 * z) as i32);
                        if (mid - from).abs() > t / 2 || zero.is_none() {
                            g.round_rect(&rect(from.min(mid), r.top, from.max(mid), r.bottom), t / 2, argb(accent, 255));
                        }
                    }
                    CDRF_SKIPDEFAULT as LRESULT
                }
                TBCD_THUMB => {
                    let (cx, cy) = ((cd.rc.left + cd.rc.right) / 2, (cd.rc.top + cd.rc.bottom) / 2);
                    let r = ((cd.rc.right - cd.rc.left).min(cd.rc.bottom - cd.rc.top) / 2).clamp(sc(5, d), sc(9, d));
                    let c = if cd.uItemState & (CDIS_SELECTED | CDIS_HOT) != 0 { mix(accent, 0x00FF_FFFF, 0.18) } else { accent };
                    g.circle(cx, cy, r, argb(c, 255));
                    CDRF_SKIPDEFAULT as LRESULT
                }
                _ => CDRF_DODEFAULT as LRESULT,
            }
        }
        _ => CDRF_DODEFAULT as LRESULT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_rows_leave_the_same_margins_when_drawn_and_when_measured() {
        // 250 寬的一列（96 DPI）：左邊 9、右邊 4，字有 237 可以用；剛好 237 不算被切掉，多 1 就算
        assert_eq!(list_text_room(250, 96), 237);
        // 放大到 200%：留白跟著放大
        assert_eq!(list_text_room(500, 192), 500 - 18 - 8);
        // 很窄的清單不會算出比列寬還大的空間
        assert!(list_text_room(10, 96) < 10);
    }

    #[test]
    fn new_dialogs_stack_on_the_window_that_opened_them() {
        let (main, prefs, assoc, other) = (10isize, 20, 30, 99);
        // 從主視窗開：疊在主視窗上
        assert_eq!(pick_owner(prefs, main, main, &[]), main);
        // 從偏好設定開子視窗：疊在偏好設定上
        assert_eq!(pick_owner(assoc, prefs, main, &[prefs]), prefs);
        // 作用中的是別的程式、選單、或不認識的視窗：疊在主視窗上
        assert_eq!(pick_owner(prefs, other, main, &[]), main);
        assert_eq!(pick_owner(prefs, 0, main, &[]), main);
        // 自己就是作用中視窗（重複顯示）：疊在主視窗上
        assert_eq!(pick_owner(prefs, prefs, main, &[prefs]), main);
        // 主視窗自己不設擁有者
        assert_eq!(pick_owner(main, main, main, &[]), 0);
    }
}
