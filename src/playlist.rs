//! 右側停駐的播放清單面板（PotPlayer 風格）。
//! 雙擊播放、Delete 移除、拖曳排序、拖曳左緣調整寬度、F6 顯示／隱藏。

use crate::app::{self, mpv};
use crate::util::*;
use crate::lang::{tr, trf};
use crate::{appcfg, mpv::Node, theme};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::{SetScrollInfo, WM_MOUSELEAVE};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerPlaylist";

static PANEL: AtomicIsize = AtomicIsize::new(0);
static VISIBLE: AtomicBool = AtomicBool::new(false);

pub fn hwnd() -> HWND {
    PANEL.load(Ordering::Relaxed) as HWND
}

pub fn visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}

struct Item {
    title: String,
    /// 檔案路徑或網址
    path: String,
    current: bool,
}

#[derive(Default)]
struct Pl {
    items: Vec<Item>,
    top: usize,
    hover: Option<usize>,
    sel: Option<usize>,
    drag_from: Option<usize>,
    drag_to: Option<usize>,
    drag_active: bool,
    down_y: i32,
    resizing: bool,
    tracking: bool,
}

thread_local! {
    static PL: RefCell<Pl> = RefCell::new(Pl::default());
}

fn with<R>(f: impl FnOnce(&mut Pl) -> R) -> Option<R> {
    PL.with(|c| c.try_borrow_mut().ok().map(|mut g| f(&mut g)))
}

fn header_h(d: u32) -> i32 {
    sc(34, d)
}
fn row_h(d: u32) -> i32 {
    sc(26, d)
}
fn grip_w(d: u32) -> i32 {
    sc(5, d)
}

/// 目前寬度（實際像素）
pub fn width(dpi: u32) -> i32 {
    sc(appcfg::get().playlist_width, dpi)
}

/// 只改顯示狀態，不調整視窗、不寫設定（迷你模式用）
pub fn set_visible_temp(v: bool) {
    VISIBLE.store(v, Ordering::Relaxed);
}

pub fn init_visible() {
    VISIBLE.store(appcfg::get().playlist, Ordering::Relaxed);
}

/// 開關播放清單。視窗模式下改變視窗寬度（像 PotPlayer），影片區大小不變，mpv 不用重建畫面
pub fn toggle() {
    let v = !visible();
    VISIBLE.store(v, Ordering::Relaxed);
    if !app::resize_for_panel(v) {
        app::layout();
    }
    appcfg::update(|c| c.playlist = v);
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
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

pub fn create(parent: HWND, hinst: HINSTANCE) -> HWND {
    let cls = w(CLASS);
    let h = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            WS_CHILD | WS_CLIPSIBLINGS | WS_VSCROLL,
            0,
            0,
            10,
            10,
            parent,
            null_mut(),
            hinst,
            null(),
        )
    };
    PANEL.store(h as isize, Ordering::Relaxed);
    crate::skin::theme_scrollbars(h);
    h
}

fn base_name(f: &str) -> String {
    if f.contains("://") {
        return crate::live::mask(f);
    }
    std::path::Path::new(f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.to_string())
}

/// 收到 mpv 的 playlist 屬性變化
/// 標題來源（例如動畫瘋）更新後重新讀一次清單
pub fn refresh_titles() {
    if let Some(n) = crate::app::mpv_ready().and_then(|m| m.get_node("playlist")) {
        set_items(&n);
    }
}

pub fn set_items(v: &Node) {
    let items: Vec<Item> = v
        .as_array()
        .iter()
        .map(|e| {
            let title = e
                .get("title")
                .and_then(|n| n.as_str())
                .map(|s| s.to_string())
                .or_else(|| e.get("filename").and_then(|n| n.as_str()).and_then(crate::bahamut::title_for))
                .unwrap_or_else(|| base_name(e.get("filename").and_then(|n| n.as_str()).unwrap_or("")));
            let current = e.get("current").and_then(|n| n.as_bool()).unwrap_or(false);
            let path = e.get("filename").and_then(|n| n.as_str()).unwrap_or("").to_string();
            Item { title, path, current }
        })
        .collect();
    let cur = items.iter().position(|i| i.current);
    let prev_cur = with(|p| p.items.iter().position(|i| i.current)).flatten();
    with(|p| {
        let n = items.len();
        p.items = items;
        if p.sel.is_some_and(|s| s >= n) {
            p.sel = if n > 0 { Some(n - 1) } else { None };
        }
        p.hover = None;
        p.top = p.top.min(n.saturating_sub(1));
    });
    refresh();
    // 播放項目改變時，清單自動捲到正在播放的那一項（置中）
    if let Some(c) = cur {
        if prev_cur != Some(c) {
            let h = hwnd();
            if !h.is_null() {
                let rows = visible_rows(h);
                scroll_to(h, c as isize - (rows / 2) as isize);
            }
        }
    }
}

fn visible_rows(h: HWND) -> usize {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h, &mut rc) };
    let d = dpi_of(h);
    ((rc.bottom - header_h(d)).max(0) / row_h(d)).max(1) as usize
}

/// 更新捲軸並重繪
pub fn refresh() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let rows = visible_rows(h);
    let Some((n, top)) = with(|p| {
        let n = p.items.len();
        p.top = p.top.min(n.saturating_sub(rows));
        (n, p.top)
    }) else {
        return;
    };
    unsafe {
        let si = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMin: 0,
            nMax: n.saturating_sub(1) as i32,
            nPage: rows as u32,
            nPos: top as i32,
            nTrackPos: 0,
        };
        SetScrollInfo(h, SB_VERT as _, &si, 1);
        InvalidateRect(h, null(), 0);
    }
}

fn row_at(h: HWND, y: i32) -> Option<usize> {
    let d = dpi_of(h);
    if y < header_h(d) {
        return None;
    }
    let i = with(|p| {
        let i = p.top + ((y - header_h(d)) / row_h(d)) as usize;
        (i < p.items.len()).then_some(i)
    });
    i.flatten()
}

/// 拖曳時的插入位置（0..=n）
fn insert_at(h: HWND, y: i32) -> usize {
    let d = dpi_of(h);
    with(|p| {
        let rel = (y - header_h(d) + row_h(d) / 2).max(0) / row_h(d);
        (p.top + rel as usize).min(p.items.len())
    })
    .unwrap_or(0)
}

unsafe fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    let b = CreateSolidBrush(c);
    FillRect(dc, r, b);
    DeleteObject(b as _);
}

unsafe fn text(dc: HDC, s: &str, r: &RECT, c: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    let t: Vec<u16> = s.encode_utf16().collect();
    let mut rc = *r;
    SetTextColor(dc, c);
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, fmt | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
    }
}

unsafe fn paint(h: HWND) {
    crate::app::step("playlist_paint");
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(h, &mut ps);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (w, ht) = (rc.right, rc.bottom);
    let d = dpi_of(h);
    let th = theme::cur();
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w.max(1), ht.max(1));
    let ob = SelectObject(dc, bmp as _);
    let face = theme::font_face(&th);
    let font = make_font(13, d, face);
    let bold = make_font(14, d, face);
    let g = crate::gfx::G::new(dc);
    let rad = sc(th.radius.min(8), d);
    SetBkMode(dc, TRANSPARENT as _);
    fill(dc, &rc, th.panel_bg);
    if th.glass {
        crate::app::step("playlist_glass");
        crate::glass::card(dc, None, h, &rc, 0);
        crate::app::step("playlist_paint");
    }
    // 左側拖曳調整寬度的分隔線
    fill(dc, &rect(0, 0, sc(1, d).max(1), ht), th.track);

    PL.with(|c| {
        let Ok(p) = c.try_borrow() else { return };
        let hh = header_h(d);
        let rh = row_h(d);
        let pad = sc(10, d);
        SelectObject(dc, bold as _);
        text(dc, &tr("pl.title"), &rect(pad, 0, w - pad, hh), th.panel_text, DT_LEFT);
        SelectObject(dc, font as _);
        text(dc, &trf("pl.count", &[&p.items.len().to_string()]), &rect(pad, 0, w - pad, hh), th.panel_dim, DT_RIGHT);
        fill(dc, &rect(pad, hh - 1, w - pad, hh), th.track);
        let num_w = sc(34, d);
        let mut y = hh;
        let mut i = p.top;
        while i < p.items.len() && y < ht {
            let it = &p.items[i];
            let r = if rad > 0 { rect(sc(6, d), y + sc(1, d), w - sc(6, d), y + rh - sc(1, d)) } else { rect(sc(2, d), y, w, y + rh) };
            let bg = if p.sel == Some(i) {
                Some(th.panel_sel)
            } else if p.hover == Some(i) && !p.drag_active {
                Some(th.panel_hover)
            } else {
                None
            };
            if let Some(c) = bg {
                match (&g, rad > 0) {
                    (Some(g), true) if th.glass => g.round_rect(&r, rad, crate::gfx::argb(th.accent, if p.sel == Some(i) { 60 } else { 28 })),
                    (Some(g), true) => g.round_rect(&r, rad, crate::gfx::argb(c, 255)),
                    _ => fill(dc, &r, c),
                }
            }
            // 目前播放項目：左側強調條
            if it.current && rad > 0 {
                let bar = rect(sc(6, d), y + rh / 4, sc(9, d), y + rh - rh / 4);
                match &g {
                    Some(g) => g.round_rect(&bar, sc(2, d), crate::gfx::argb(th.accent, 255)),
                    None => fill(dc, &bar, th.accent),
                }
            }
            let col = if it.current { th.accent } else { th.panel_text };
            let num = if it.current { "▶".to_string() } else { (i + 1).to_string() };
            text(dc, &num, &rect(pad - sc(4, d), y, pad + num_w - sc(8, d), y + rh), if it.current { th.accent } else { th.panel_dim }, DT_RIGHT);
            text(dc, &it.title, &rect(pad + num_w, y, w - pad, y + rh), col, DT_LEFT | DT_END_ELLIPSIS);
            y += rh;
            i += 1;
        }
        if !p.items.is_empty() {
            MASCOT_BOX.with(|c| c.set(rect(0, 0, 0, 0)));
        }
        if p.items.is_empty() {
            // 空的清單：想睡的琥珀娘（關掉看板娘、沒有圖檔、面板太矮時只有文字）。彩蛋：點她會醒來幾秒
            let side = sc(132, d).min(w - pad * 4);
            let mut ty = hh;
            let mut girl = rect(0, 0, 0, 0);
            if side >= sc(72, d) && ht - hh >= side + rh * 4 {
                let box_ = rect((w - side) / 2, hh + rh, (w + side) / 2, hh + rh + side);
                crate::app::step("playlist_mascot");
                if g.as_ref().is_some_and(|g| crate::mascot::draw_playlist(g, &box_)) {
                    ty = box_.bottom - rh / 2;
                    girl = box_;
                }
                crate::app::step("playlist_paint");
            }
            MASCOT_BOX.with(|c| c.set(girl));
            text(dc, &tr("pl.empty"), &rect(0, ty, w, ty + rh * 3), th.panel_dim, DT_CENTER);
        }
        // 拖曳排序的插入線
        if let (true, Some(to)) = (p.drag_active, p.drag_to) {
            if to >= p.top {
                let yy = hh + (to - p.top) as i32 * rh;
                fill(dc, &rect(pad, yy - sc(1, d), w - pad, yy + sc(1, d)), th.accent);
            }
        }
    });

    drop(g);
    BitBlt(hdc, 0, 0, w, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteObject(font as _);
    DeleteObject(bold as _);
    DeleteDC(dc);
    EndPaint(h, &ps);
    crate::app::step("playlist_done");
}

fn scroll_to(h: HWND, top: isize) {
    let rows = visible_rows(h);
    with(|p| {
        let max = p.items.len().saturating_sub(rows) as isize;
        p.top = top.clamp(0, max.max(0)) as usize;
    });
    refresh();
}

fn ensure_visible(h: HWND, i: usize) {
    let rows = visible_rows(h);
    let top = with(|p| p.top).unwrap_or(0);
    if i < top {
        scroll_to(h, i as isize);
    } else if i >= top + rows {
        scroll_to(h, (i + 1 - rows) as isize);
    }
}

fn play(i: usize) {
    mpv().cmd(&["set", "playlist-pos", &i.to_string()]);
}

fn remove(i: usize) {
    mpv().cmd(&["playlist-remove", &i.to_string()]);
}

const PM_PLAY: u32 = 1;
const PM_REMOVE: u32 = 2;
const PM_ADD: u32 = 3;
const PM_SHUFFLE: u32 = 4;
const PM_CLEAR: u32 = 5;
const PM_HIDE: u32 = 6;
const PM_UNSHUFFLE: u32 = 7;
const PM_ADD_FOLDER: u32 = 8;
const PM_ADD_URL: u32 = 9;
const PM_EXPLORER: u32 = 10;
const PM_COPY: u32 = 11;
const PM_SORT_NAME: u32 = 12;
const PM_SORT_NAME_DESC: u32 = 13;
const PM_SORT_PATH: u32 = 14;
const PM_REVERSE: u32 = 15;
const PM_DEDUP: u32 = 16;
const PM_MISSING: u32 = 17;
const PM_SAVE: u32 = 18;
const PM_OPEN_LIST: u32 = 19;
const PM_SORT_DATE: u32 = 40;
const PM_SORT_SIZE: u32 = 41;
const PM_FIND: u32 = 42;

pub fn items() -> Vec<(String, String)> {
    with(|p| p.items.iter().map(|i| (i.title.clone(), i.path.clone())).collect()).unwrap_or_default()
}

/// 自然排序用：數字部分當成數字比（第 2 集 < 第 10 集）
fn natural_key(s: &str) -> Vec<(u8, u64, String)> {
    let mut out = Vec::new();
    let mut num = String::new();
    let mut txt = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_digit() {
            if !txt.is_empty() {
                out.push((1, 0, std::mem::take(&mut txt)));
            }
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((0, num.parse().unwrap_or(u64::MAX), String::new()));
                num.clear();
            }
            txt.push(c);
        }
    }
    if !num.is_empty() {
        out.push((0, num.parse().unwrap_or(u64::MAX), String::new()));
    }
    if !txt.is_empty() {
        out.push((1, 0, txt));
    }
    out
}

/// 依新的順序重排 mpv 的播放清單（order[i]＝新位置 i 要放原本第幾個）
fn reorder(order: &[usize]) {
    let mut cur: Vec<usize> = (0..order.len()).collect();
    for (i, want) in order.iter().enumerate() {
        let Some(j) = cur.iter().position(|x| x == want) else { continue };
        if j != i {
            mpv().cmd(&["playlist-move", &j.to_string(), &i.to_string()]);
            let v = cur.remove(j);
            cur.insert(i, v);
        }
    }
}

fn sort_by(key: impl Fn(&(String, String)) -> Vec<(u8, u64, String)>, desc: bool) {
    let list = items();
    let mut order: Vec<usize> = (0..list.len()).collect();
    order.sort_by(|a, b| key(&list[*a]).cmp(&key(&list[*b])));
    if desc {
        order.reverse();
    }
    reorder(&order);
}

/// （修改時間, 大小）
fn file_meta(p: &str) -> (u64, u64) {
    std::fs::metadata(p)
        .map(|m| (m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0), m.len()))
        .unwrap_or((0, 0))
}

thread_local! {
    static FIND: RefCell<String> = const { RefCell::new(String::new()) };
    /// 空清單上那隻琥珀娘畫在哪裡（沒畫＝空矩形），點擊判定用
    static MASCOT_BOX: std::cell::Cell<RECT> = const { std::cell::Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
}

/// 琥珀娘醒來之後，時間到重畫回睡著的計時器
const TIMER_MASCOT: usize = 0x4D43;

fn find_dialog() {
    let cur = FIND.with(|f| f.borrow().clone());
    crate::more::input_box(&tr("pl.find"), &tr("pl.find_prompt"), &cur, |q| {
        FIND.with(|f| *f.borrow_mut() = q);
        with(|p| p.sel = None);
        find_next();
    });
}

/// 從目前選取的下一項開始找（標題或路徑包含關鍵字）
fn find_next() {
    let q = FIND.with(|f| f.borrow().to_lowercase());
    if q.is_empty() {
        return;
    }
    let list = items();
    let start = with(|p| p.sel.map(|s| s + 1).unwrap_or(0)).unwrap_or(0);
    let n = list.len();
    for k in 0..n {
        let i = (start + k) % n;
        let (t, p) = &list[i];
        if t.to_lowercase().contains(&q) || p.to_lowercase().contains(&q) {
            with(|pl| pl.sel = Some(i));
            let h = hwnd();
            if !h.is_null() {
                ensure_visible(h, i);
                unsafe {
                    InvalidateRect(h, null(), 0);
                }
            }
            return;
        }
    }
    mpv().cmd(&["show-text", &tr("pl.find_none"), "1500"]);
}

/// 從後面往前移除，索引才不會跑掉
fn remove_where(pred: impl Fn(usize, &(String, String)) -> bool) {
    let list = items();
    for i in (0..list.len()).rev() {
        if pred(i, &list[i]) {
            remove(i);
        }
    }
}

fn save_list(h: HWND) {
    let list = items();
    if list.is_empty() {
        return;
    }
    let Some(path) = save_dialog(h, &[&tr("pl.m3u_filter"), "*.m3u8;*.m3u", ""], "playlist.m3u8", "m3u8") else { return };
    let mut s = String::from("#EXTM3U\r\n");
    for (title, p) in &list {
        s.push_str(&format!("#EXTINF:-1,{}\r\n{}\r\n", title.replace(['\r', '\n'], " "), p));
    }
    if std::fs::write(&path, s).is_err() {
        msgbox(h, &trf("pl.save_fail", &[&path]), MB_ICONWARNING);
    }
}

fn context_menu(h: HWND, row: Option<usize>) {
    unsafe {
        let m = CreatePopupMenu();
        let add = |id: u32, t: &str, en: bool| {
            let s = w(t);
            AppendMenuW(m, MF_STRING | if en { 0 } else { MF_GRAYED }, id as usize, s.as_ptr());
        };
        add(PM_PLAY, &format!("{}\tEnter", tr("pl.play")), row.is_some());
        add(PM_REMOVE, &format!("{}\tDel", tr("pl.remove")), row.is_some());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        let local = row.and_then(|r| items().get(r).map(|(_, p)| !p.contains("://"))).unwrap_or(false);
        add(PM_EXPLORER, &tr("pl.explorer"), local);
        add(PM_COPY, &tr("pl.copy"), row.is_some());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(PM_ADD, &tr("pl.add"), true);
        add(PM_ADD_FOLDER, &tr("pl.add_folder"), true);
        add(PM_ADD_URL, &format!("{}\tCtrl+U", tr("pl.add_url")), true);
        add(PM_OPEN_LIST, &tr("pl.open_list"), true);
        add(PM_SAVE, &tr("pl.save"), !items().is_empty());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        let sort = CreatePopupMenu();
        for (id, k) in [(PM_SORT_NAME, "pl.sort_name"), (PM_SORT_NAME_DESC, "pl.sort_name_desc"), (PM_SORT_PATH, "pl.sort_path"), (PM_SORT_DATE, "pl.sort_date"), (PM_SORT_SIZE, "pl.sort_size"), (PM_REVERSE, "pl.reverse")] {
            let t = w(&tr(k));
            AppendMenuW(sort, MF_STRING, id as usize, t.as_ptr());
        }
        AppendMenuW(sort, MF_SEPARATOR, 0, null());
        for (id, k) in [(PM_SHUFFLE, "pl.shuffle"), (PM_UNSHUFFLE, "pl.unshuffle")] {
            let t = w(&tr(k));
            AppendMenuW(sort, MF_STRING, id as usize, t.as_ptr());
        }
        let st = w(&tr("pl.sort"));
        AppendMenuW(m, MF_POPUP, sort as usize, st.as_ptr());
        add(PM_FIND, &format!("{}\tCtrl+F", tr("pl.find")), !items().is_empty());
        add(PM_DEDUP, &tr("pl.dedup"), true);
        add(PM_MISSING, &tr("pl.missing"), true);
        add(PM_CLEAR, &tr("pl.clear"), true);
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        add(PM_HIDE, &format!("{}\tF6", tr("pl.hide")), true);
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        let cmd = crate::menu::track(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, h) as u32;
        DestroyMenu(m);
        match cmd {
            PM_PLAY => row.into_iter().for_each(play),
            PM_REMOVE => row.into_iter().for_each(remove),
            PM_ADD => app::open_dialog_append(),
            PM_SHUFFLE => mpv().cmd(&["playlist-shuffle"]),
            PM_UNSHUFFLE => mpv().cmd(&["playlist-unshuffle"]),
            PM_CLEAR => mpv().cmd(&["playlist-clear"]),
            PM_HIDE => toggle(),
            PM_ADD_FOLDER => {
                if let Some(dir) = pick_folder(h, &tr("pl.add_folder")) {
                    mpv().cmd(&["loadfile", &dir, "append-play"]);
                }
            }
            PM_ADD_URL => crate::netui::open_url_dialog(),
            PM_OPEN_LIST => app::open_dialog_append(),
            PM_SAVE => save_list(h),
            PM_EXPLORER => {
                if let Some((_, p)) = row.and_then(|r| items().get(r).cloned()) {
                    shell_open("explorer.exe", Some(&format!("/select,\"{p}\"")));
                }
            }
            PM_COPY => {
                if let Some((_, p)) = row.and_then(|r| items().get(r).cloned()) {
                    set_clipboard_text(h, &p);
                }
            }
            PM_SORT_NAME => sort_by(|(t, p)| natural_key(if t.is_empty() { p } else { t }), false),
            PM_SORT_NAME_DESC => sort_by(|(t, p)| natural_key(if t.is_empty() { p } else { t }), true),
            PM_SORT_PATH => sort_by(|(_, p)| natural_key(p), false),
            PM_SORT_DATE => sort_by(|(_, p)| vec![(0, file_meta(p).0, String::new())], true),
            PM_SORT_SIZE => sort_by(|(_, p)| vec![(0, file_meta(p).1, String::new())], true),
            PM_FIND => find_dialog(),
            PM_REVERSE => {
                let n = items().len();
                reorder(&(0..n).rev().collect::<Vec<_>>());
            }
            PM_DEDUP => {
                let list = items();
                remove_where(|i, (_, p)| list[..i].iter().any(|(_, q)| q.eq_ignore_ascii_case(p)));
            }
            PM_MISSING => remove_where(|_, (_, p)| !p.contains("://") && !std::path::Path::new(p).exists()),
            _ => {}
        }
    }
}

/// 清單自己要用的按鍵。其餘的（F1 搜尋功能、空白鍵暫停、快轉…）照樣交給播放器，
/// 不會因為焦點在清單上就沒反應
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum ListKey {
    Remove(usize),
    Play(usize),
    Select(usize),
    Toggle,
    Find,
    FindNext,
}

/// vk：按鍵；ctrl：Ctrl 是否按著；sel：目前選到第幾項；n：清單有幾項
fn list_key(vk: u16, ctrl: bool, sel: Option<usize>, n: usize) -> Option<ListKey> {
    match (vk, sel) {
        (VK_DELETE, Some(s)) => Some(ListKey::Remove(s)),
        (VK_RETURN, Some(s)) => Some(ListKey::Play(s)),
        (VK_UP, s) if n > 0 => Some(ListKey::Select(s.map_or(0, |s| s.saturating_sub(1)))),
        (VK_DOWN, s) if n > 0 => Some(ListKey::Select(s.map_or(0, |s| (s + 1).min(n - 1)))),
        (VK_F6, _) => Some(ListKey::Toggle),
        (0x46, _) if ctrl => Some(ListKey::Find),
        (VK_F3, _) => Some(ListKey::FindNext),
        _ => None,
    }
}

fn ctrl_down() -> bool {
    unsafe { GetKeyState(VK_CONTROL as i32) < 0 }
}

/// 訊息迴圈用：這個按鍵是不是清單自己要處理的（是的話不要轉給播放器）。
/// 只看「按下」：放開和產生的字元（Enter、Ctrl+F 都是控制字元）播放器那邊本來就不會當成按鍵
pub fn takes_key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN || !owns(msg.hwnd) {
        return false;
    }
    let (sel, n) = with(|p| (p.sel, p.items.len())).unwrap_or((None, 0));
    list_key(msg.wParam as u16, ctrl_down(), sel, n).is_some()
}

/// 正在播的那一項是不是網址（關閉逾時的記錄用；只回傳種類，不碰檔名）
pub fn current_is_url() -> Option<bool> {
    with(|p| p.items.iter().find(|i| i.current).map(|i| i.path.contains("://"))).flatten()
}

/// 訊息的視窗是不是播放清單面板（或它裡面的東西）
pub fn owns(h: HWND) -> bool {
    let pl = hwnd();
    !pl.is_null() && (h == pl || unsafe { IsChild(pl, h) } != 0)
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => match crate::app::child_nchittest(lp) {
            Some(r) => r,
            None => DefWindowProcW(h, msg, wp, lp),
        },
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_SIZE => {
            refresh();
            0
        }
        WM_SETCURSOR => {
            let mut pt: POINT = std::mem::zeroed();
            GetCursorPos(&mut pt);
            ScreenToClient(h, &mut pt);
            if pt.x < grip_w(dpi_of(h)) || with(|p| p.resizing).unwrap_or(false) {
                SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
                return 1;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wp) as u16 as i16 as i32;
            let top = with(|p| p.top).unwrap_or(0) as isize;
            scroll_to(h, top - (delta / 120 * 3) as isize);
            0
        }
        WM_VSCROLL => {
            let rows = visible_rows(h) as isize;
            let top = with(|p| p.top).unwrap_or(0) as isize;
            let new = match loword(wp) as i32 {
                x if x == SB_LINEUP => top - 1,
                x if x == SB_LINEDOWN => top + 1,
                x if x == SB_PAGEUP => top - rows,
                x if x == SB_PAGEDOWN => top + rows,
                x if x == SB_THUMBTRACK || x == SB_THUMBPOSITION => {
                    let mut si: SCROLLINFO = std::mem::zeroed();
                    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
                    si.fMask = SIF_TRACKPOS;
                    GetScrollInfo(h, SB_VERT as _, &mut si);
                    si.nTrackPos as isize
                }
                x if x == SB_TOP => 0,
                x if x == SB_BOTTOM => isize::MAX / 2,
                _ => top,
            };
            scroll_to(h, new);
            0
        }
        WM_TIMER if wp == TIMER_MASCOT => {
            KillTimer(h, TIMER_MASCOT);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = (x_lparam(lp), y_lparam(lp));
            SetFocus(h);
            // 彩蛋：空清單上那隻琥珀娘被點到，醒來幾秒
            if pt_in(&MASCOT_BOX.with(|c| c.get()), x, y) {
                crate::mascot::wake();
                SetTimer(h, TIMER_MASCOT, crate::mascot::AWAKE_MS + 50, None);
                InvalidateRect(h, null(), 0);
                return 0;
            }
            if x < grip_w(dpi_of(h)) {
                with(|p| p.resizing = true);
            } else {
                let r = row_at(h, y);
                with(|p| {
                    p.sel = r;
                    p.drag_from = r;
                    p.drag_to = None;
                    p.drag_active = false;
                    p.down_y = y;
                });
            }
            SetCapture(h);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let y = y_lparam(lp);
            let resizing = with(|p| p.resizing).unwrap_or(false);
            if resizing {
                // 以主視窗座標計算新寬度
                let mut pt: POINT = std::mem::zeroed();
                GetCursorPos(&mut pt);
                ScreenToClient(app::hmain(), &mut pt);
                let mut mrc: RECT = std::mem::zeroed();
                GetClientRect(app::hmain(), &mut mrc);
                let d = dpi_of(h);
                let px = (mrc.right - pt.x).clamp(sc(160, d), (mrc.right - sc(240, d)).max(sc(160, d)));
                appcfg::update_mem(|c| c.playlist_width = px * 96 / d as i32);
                app::layout();
                return 0;
            }
            let hover = row_at(h, y);
            let to = insert_at(h, y);
            let need_track = with(|p| {
                p.hover = hover;
                if p.drag_from.is_some() && (y - p.down_y).abs() > sc(4, dpi_of(h)) {
                    p.drag_active = true;
                    p.drag_to = Some(to);
                }
                !std::mem::replace(&mut p.tracking, true)
            })
            .unwrap_or(false);
            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
            }
            InvalidateRect(h, null(), 0);
            0
        }
        WM_MOUSELEAVE => {
            with(|p| {
                p.tracking = false;
                p.hover = None;
            });
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            if with(|p| std::mem::replace(&mut p.resizing, false)).unwrap_or(false) {
                appcfg::save();
            }
            let mv = with(|p| {
                let r = match (p.drag_active, p.drag_from, p.drag_to) {
                    (true, Some(f), Some(t)) if t != f && t != f + 1 => Some((f, t)),
                    _ => None,
                };
                p.drag_from = None;
                p.drag_to = None;
                p.drag_active = false;
                r
            })
            .flatten();
            if let Some((f, t)) = mv {
                // mpv 的 playlist-move：把 f 移到 t 項之前
                mpv().cmd(&["playlist-move", &f.to_string(), &t.to_string()]);
                with(|p| p.sel = Some(if t > f { t - 1 } else { t }));
            }
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONDBLCLK => {
            if let Some(r) = row_at(h, y_lparam(lp)) {
                play(r);
            }
            0
        }
        WM_RBUTTONUP => {
            let r = row_at(h, y_lparam(lp));
            with(|p| p.sel = r);
            InvalidateRect(h, null(), 0);
            context_menu(h, r);
            0
        }
        WM_GETDLGCODE => DLGC_WANTARROWS as isize,
        WM_KEYDOWN => {
            let (sel, n) = with(|p| (p.sel, p.items.len())).unwrap_or((None, 0));
            match list_key(wp as u16, ctrl_down(), sel, n) {
                Some(ListKey::Remove(s)) => remove(s),
                Some(ListKey::Play(s)) => play(s),
                Some(ListKey::Select(i)) => {
                    with(|p| p.sel = Some(i));
                    ensure_visible(h, i);
                }
                Some(ListKey::Toggle) => toggle(),
                Some(ListKey::Find) => find_dialog(),
                Some(ListKey::FindNext) => find_next(),
                None => return DefWindowProcW(h, msg, wp, lp),
            }
            InvalidateRect(h, null(), 0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn list_keeps_only_its_own_keys() {
        // 有選到東西：Delete 移除、Enter 播放
        assert_eq!(list_key(VK_DELETE, false, Some(2), 5), Some(ListKey::Remove(2)));
        assert_eq!(list_key(VK_RETURN, false, Some(2), 5), Some(ListKey::Play(2)));
        // 上下移動選取，到頭就停
        assert_eq!(list_key(VK_UP, false, Some(0), 5), Some(ListKey::Select(0)));
        assert_eq!(list_key(VK_UP, false, Some(3), 5), Some(ListKey::Select(2)));
        assert_eq!(list_key(VK_DOWN, false, Some(4), 5), Some(ListKey::Select(4)));
        assert_eq!(list_key(VK_DOWN, false, None, 5), Some(ListKey::Select(0)));
        assert_eq!(list_key(VK_F6, false, None, 0), Some(ListKey::Toggle));
        assert_eq!(list_key(VK_F3, false, None, 0), Some(ListKey::FindNext));
        assert_eq!(list_key(0x46, true, None, 0), Some(ListKey::Find));
    }

    #[test]
    fn everything_else_goes_to_the_player() {
        // F1（搜尋功能）、空白鍵、方向鍵左右、字母：清單不攔
        for vk in [VK_F1, VK_SPACE, VK_LEFT, VK_RIGHT, VK_ESCAPE, VK_F5, 0x4D] {
            assert_eq!(list_key(vk, false, Some(1), 3), None, "vk {vk:#x}");
        }
        // F 沒有按 Ctrl 就只是一般字母
        assert_eq!(list_key(0x46, false, Some(1), 3), None);
        // 沒選到東西時 Enter、Delete 清單用不到；空清單的上下也用不到
        assert_eq!(list_key(VK_RETURN, false, None, 3), None);
        assert_eq!(list_key(VK_DELETE, false, None, 3), None);
        assert_eq!(list_key(VK_UP, false, None, 0), None);
        assert_eq!(list_key(VK_DOWN, false, None, 0), None);
    }
}
