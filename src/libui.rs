//! 媒體櫃的視窗：一格一格的牆面（電影、影集），影集點進去是集數清單。資料和掃描在 library.rs。

use crate::app::hmain;
use crate::gfx::{argb, mix, G};
use crate::lang::{tr, trf};
use crate::library::{self as lib, Item, Progress};
use crate::util::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerLibrary";
const WM_LIB: u32 = WM_APP + 76;
const IDC_SEARCH: u32 = 100;
const IDC_DIRS: u32 = 101;
const CMD_ADD: u32 = 200;
const CMD_RESCAN: u32 = 201;
const CMD_PLAY: u32 = 202;
const CMD_WATCHED: u32 = 203;
const CMD_UNWATCHED: u32 = 204;
const CMD_REVEAL: u32 = 205;
/// 之後是「移除第 n 個資料夾」
const CMD_REMOVE: u32 = 300;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    All,
    Continue,
    Movies,
    Series,
}

const FILTERS: [(Filter, &str); 4] = [(Filter::All, "lib.all"), (Filter::Continue, "lib.continue"), (Filter::Movies, "lib.movies"), (Filter::Series, "lib.series")];

/// 畫面上可以點的東西
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Chip(Filter),
    Back,
    /// 牆面上的第幾格
    Card(usize),
    /// 影集頁的第幾集
    Row(usize),
    PlayNext,
    AddFirst,
}

struct S {
    search: HWND,
    font: HFONT,
    f_title: HFONT,
    f_small: HFONT,
    f_big: HFONT,
    filter: Filter,
    /// 正在看哪一部影集的集數（None＝牆面）
    detail: Option<u64>,
    scroll: i32,
    max_scroll: i32,
    /// 回到牆面時捲回原本的位置
    grid_scroll: i32,
    hover: Option<Hit>,
    sel: Option<usize>,
    query: String,
    shown: Vec<Item>,
    hits: Vec<(RECT, Hit)>,
    gen: u64,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_LIB: AtomicIsize = AtomicIsize::new(0);
static PENDING: AtomicBool = AtomicBool::new(false);

pub fn hwnd() -> HWND {
    HWND_LIB.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// 資料有變（掃描完成、縮圖做好、看到哪裡更新了）：請視窗重畫。可以從任何執行緒呼叫
pub fn notify() {
    let h = hwnd();
    if !h.is_null() && !PENDING.swap(true, Ordering::AcqRel) {
        unsafe {
            if PostMessageW(h, WM_LIB, 0, 0) == 0 {
                PENDING.store(false, Ordering::Release);
            }
        }
    }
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
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

// ───────────── 要顯示哪些 ─────────────

/// 這一格的觀看狀態：（看過幾個, 總共幾個, 接下來要看的那個檔案的位置, 最後播放時間）
fn status(it: &Item, prog: &dyn Fn(&std::path::Path) -> Progress) -> (usize, usize, usize, u64) {
    let p: Vec<Progress> = it.files.iter().map(|e| prog(&e.path)).collect();
    let watched = p.iter().filter(|x| x.watched).count();
    // 接下來要看的：最後看的那一集還沒看完就是它；看完了就是它的下一集；都沒看過就是第一集
    let last = p.iter().enumerate().filter(|(_, x)| x.last > 0).max_by_key(|(_, x)| x.last).map(|(i, _)| i);
    let next = match last {
        Some(i) if !p[i].watched => i,
        Some(i) => (i + 1..p.len()).chain(0..i).find(|j| !p[*j].watched).unwrap_or(i),
        None => 0,
    };
    (watched, p.len(), next, p.iter().map(|x| x.last).max().unwrap_or(0))
}

/// 依分類和搜尋字挑出要顯示的；「繼續觀看」照最後播放的時間排，最近的在前面
fn pick(items: &[Item], filter: Filter, query: &str, prog: &dyn Fn(&std::path::Path) -> Progress) -> Vec<Item> {
    let q = query.trim().to_lowercase();
    let mut v: Vec<(u64, Item)> = items
        .iter()
        .filter(|i| q.is_empty() || i.title.to_lowercase().contains(&q))
        .filter_map(|i| {
            let (watched, total, next, last) = status(i, prog);
            let keep = match filter {
                Filter::All => true,
                Filter::Movies => !i.is_series(),
                Filter::Series => i.is_series(),
                // 看到一半的電影，或還有下一集的影集
                Filter::Continue => last > 0 && watched < total && (i.is_series() || prog(&i.files[next].path).pos > 0.0),
            };
            keep.then(|| (last, i.clone()))
        })
        .collect();
    if filter == Filter::Continue {
        v.sort_by_key(|x| std::cmp::Reverse(x.0));
    }
    v.into_iter().map(|x| x.1).collect()
}

fn refresh_shown() {
    let items = lib::items();
    with(|s| {
        s.shown = pick(&items, s.filter, &s.query, &|p| lib::progress_of(p));
        // 正在看的那部影集被移除了：回牆面
        if s.detail.is_some_and(|id| !items.iter().any(|i| i.id == id)) {
            (s.detail, s.scroll) = (None, s.grid_scroll);
        }
        s.gen = lib::generation();
    });
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            InvalidateRect(h, null(), 0);
        }
    }
}

fn time_text(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn ep_label(e: &lib::Ep, seasons: bool) -> String {
    match (e.num, seasons) {
        (Some(n), true) if e.season == 0 => trf("lib.ep_sp", &[&n.to_string()]),
        (Some(n), true) => trf("lib.ep_season", &[&e.season.to_string(), &n.to_string()]),
        (Some(n), false) => trf("lib.ep", &[&n.to_string()]),
        (None, _) => e.name.clone(),
    }
}

// ───────────── 視窗 ─────────────

pub fn open() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, if IsIconic(existing) != 0 { SW_RESTORE } else { SW_SHOW });
            SetForegroundWindow(existing);
        }
        refresh_shown();
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("lib.title")).as_ptr(), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, CW_USEDEFAULT, CW_USEDEFAULT, s(1060), s(720), hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        HWND_LIB.store(win as isize, Ordering::Relaxed);
        let face = crate::theme::font_face(&crate::theme::cur());
        let font = make_font(14, d, face);
        let search = create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_SEARCH, font);
        let hint = w(&tr("lib.search"));
        SendMessageW(search, windows_sys::Win32::UI::Controls::EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
        create_ctrl(win, "BUTTON", &tr("lib.folders"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_DIRS, font);
        let st = S {
            search,
            font,
            f_title: make_font(15, d, face),
            f_small: make_font(12, d, face),
            f_big: make_font(22, d, face),
            filter: Filter::All,
            detail: None,
            scroll: 0,
            max_scroll: 0,
            grid_scroll: 0,
            hover: None,
            sel: None,
            query: String::new(),
            shown: Vec::new(),
            hits: Vec::new(),
            gen: 0,
        };
        ST.with(|c| *c.borrow_mut() = Some(st));
        layout(win);
        crate::skin::apply(win);
        crate::skin::center_on_main(win);
        ShowWindow(win, SW_SHOWNORMAL);
    }
    lib::rescan();
    refresh_shown();
}

unsafe fn layout(win: HWND) {
    let d = dpi_of(win);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(win, &mut rc);
    if let Some(search) = with(|st| st.search) {
        MoveWindow(search, rc.right - s(16) - s(124) - s(10) - s(200), s(14), s(200), s(28), 1);
        MoveWindow(GetDlgItem(win, IDC_DIRS as i32), rc.right - s(16) - s(124), s(13), s(124), s(30), 1);
    }
}

unsafe fn text(dc: HDC, t: &str, r: &RECT, c: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    let t: Vec<u16> = t.encode_utf16().collect();
    let mut rc = *r;
    SetTextColor(dc, c);
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, fmt | DT_NOPREFIX);
    }
}

unsafe fn text_w(dc: HDC, t: &str) -> i32 {
    let t: Vec<u16> = t.encode_utf16().collect();
    let mut sz = SIZE { cx: 0, cy: 0 };
    GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
    sz.cx
}

/// 把縮圖等比例放進 r 的中間
unsafe fn draw_thumb(dc: HDC, t: &lib::Thumb, r: &RECT) {
    let (bw, bh) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
    let k = (bw / t.w as f64).min(bh / t.h as f64);
    let (dw, dh) = ((t.w as f64 * k).round() as i32, (t.h as f64 * k).round() as i32);
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = t.w as i32;
    bi.bmiHeader.biHeight = -(t.h as i32);
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    SetStretchBltMode(dc, HALFTONE);
    SetBrushOrgEx(dc, 0, 0, null_mut());
    StretchDIBits(dc, r.left + (bw as i32 - dw) / 2, r.top + (bh as i32 - dh) / 2, dw, dh, 0, 0, t.w as i32, t.h as i32, t.px.as_ptr() as _, &bi, DIB_RGB_COLORS, SRCCOPY);
}

unsafe fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    let b = CreateSolidBrush(c);
    FillRect(dc, r, b);
    DeleteObject(b as _);
}

unsafe fn paint(win: HWND, dc: HDC, rc: &RECT) {
    let d = dpi_of(win);
    let s = |v: i32| sc(v, d);
    let th = crate::theme::cur();
    let (bg, card, fg, dim, accent) = (th.idle_bg, th.idle_card, th.idle_text, th.idle_dim, th.accent);
    fill(dc, rc, bg);
    SetBkMode(dc, TRANSPARENT as _);
    let g = G::new(dc);
    let head = s(58);
    let Some((filter, detail, scroll, hover, sel, shown, f_title, f_small, f_big)) = with(|st| (st.filter, st.detail, st.scroll, st.hover, st.sel, st.shown.clone(), st.f_title, st.f_small, st.f_big)) else { return };
    let mut hits: Vec<(RECT, Hit)> = Vec::new();
    let old = SelectObject(dc, f_title as _);
    let one = DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
    let chip = |dc: HDC, label: &str, x: i32, on: bool, hot: bool| -> RECT {
        let wd = text_w(dc, label) + s(26);
        let r = rect(x, s(13), x + wd, s(43));
        if let Some(g) = &g {
            g.round_rect(&r, s(15), argb(if on { accent } else { card }, if on || hot { 255 } else { 200 }));
        }
        text(dc, label, &r, if on { if crate::idle::is_dark(accent) { 0xFFFFFF } else { 0x202020 } } else { fg }, one | DT_CENTER);
        r
    };
    let all_items = lib::items();
    let prog = |p: &std::path::Path| lib::progress_of(p);
    let mut content_h = 0;
    let body = rect(0, head, rc.right, rc.bottom);

    match detail.and_then(|id| all_items.iter().find(|i| i.id == id)) {
        // ── 影集頁：上面是縮圖、片名、播放下一集，下面是集數 ──
        Some(it) => {
            let r = chip(dc, &format!("←　{}", tr("lib.back")), s(16), false, hover == Some(Hit::Back));
            hits.push((r, Hit::Back));
            let (watched, total, next, _) = status(it, &prog);
            let save = SaveDC(dc);
            IntersectClipRect(dc, body.left, body.top, body.right, body.bottom);
            let top = head + s(8) - scroll;
            let img = rect(s(24), top, s(24) + s(256), top + s(144));
            fill(dc, &img, card);
            if let Some(t) = lib::thumb(it) {
                draw_thumb(dc, &t, &img);
            }
            let tx = img.right + s(20);
            SelectObject(dc, f_big as _);
            text(dc, &it.title, &rect(tx, top, rc.right - s(24), top + s(36)), fg, one);
            SelectObject(dc, f_title as _);
            let year = it.year.map(|y| format!("{y}　")).unwrap_or_default();
            text(dc, &format!("{year}{}", trf("lib.count", &[&total.to_string(), &watched.to_string()])), &rect(tx, top + s(40), rc.right - s(24), top + s(64)), dim, one);
            // 播放下一集（看到一半的話從上次的地方）
            let np = prog(&it.files[next].path);
            let seasons = it.files.iter().any(|e| e.season != it.files[0].season);
            let label = if watched >= total {
                tr("lib.replay")
            } else if np.pos > 0.0 {
                format!("▶　{}", trf("lib.resume", &[&ep_label(&it.files[next], seasons), &time_text(np.pos)]))
            } else {
                format!("▶　{}", trf("lib.play_ep", &[&ep_label(&it.files[next], seasons)]))
            };
            let wd = text_w(dc, &label) + s(36);
            let pr = rect(tx, top + s(84), tx + wd, top + s(84) + s(38));
            if let Some(g) = &g {
                g.round_rect(&pr, s(19), argb(if hover == Some(Hit::PlayNext) { mix(accent, 0xFFFFFF, 0.15) } else { accent }, 255));
            }
            text(dc, &label, &pr, if crate::idle::is_dark(accent) { 0xFFFFFF } else { 0x202020 }, one | DT_CENTER);
            hits.push((pr, Hit::PlayNext));
            // 集數
            let rh = s(40);
            let mut y = top + s(144) + s(18);
            for (n, e) in it.files.iter().enumerate() {
                let r = rect(s(24), y, rc.right - s(24), y + rh);
                if r.bottom > body.top && r.top < body.bottom {
                    let p = prog(&e.path);
                    if sel == Some(n) || hover == Some(Hit::Row(n)) {
                        if let Some(g) = &g {
                            g.round_rect(&r, s(8), argb(if sel == Some(n) { mix(card, accent, 0.25) } else { card }, 255));
                        }
                    }
                    if n == next && watched < total {
                        fill(dc, &rect(r.left, r.top + s(8), r.left + s(4), r.bottom - s(8)), accent);
                    }
                    let lab = ep_label(e, seasons);
                    let lw = s(96).max(text_w(dc, &lab) + s(16));
                    text(dc, &lab, &rect(r.left + s(16), r.top, r.left + s(16) + lw, r.bottom), if p.watched { dim } else { fg }, one);
                    let st = if p.watched {
                        format!("✓ {}", tr("lib.watched"))
                    } else if p.pos > 0.0 {
                        format!("{} / {}", time_text(p.pos), time_text(p.dur))
                    } else if p.dur > 0.0 {
                        time_text(p.dur)
                    } else {
                        String::new()
                    };
                    text(dc, &st, &rect(r.right - s(170), r.top, r.right - s(16), r.bottom), if p.watched { dim } else { mix(fg, dim, 0.5) }, one | DT_RIGHT);
                    // 看到一半的：時間下面加一條進度
                    if !p.watched && p.pos > 0.0 && p.dur > 0.0 {
                        let (bl, br, by) = (r.right - s(116), r.right - s(16), r.bottom - s(7));
                        fill(dc, &rect(bl, by, br, by + s(3)), mix(card, fg, 0.22));
                        fill(dc, &rect(bl, by, bl + ((br - bl) as f64 * (p.pos / p.dur).clamp(0.0, 1.0)) as i32, by + s(3)), accent);
                    }
                    if e.num.is_some() {
                        text(dc, &e.name, &rect(r.left + s(16) + lw, r.top, r.right - s(180), r.bottom), if p.watched { dim } else { mix(fg, dim, 0.35) }, one);
                    }
                    hits.push((rect(r.left, r.top.max(body.top), r.right, r.bottom.min(body.bottom)), Hit::Row(n)));
                }
                y += rh;
            }
            content_h = y + scroll - head + s(16);
            RestoreDC(dc, save);
        }
        // ── 牆面 ──
        None => {
            let mut x = s(16);
            for (f, key) in FILTERS {
                let r = chip(dc, &tr(key), x, f == filter, hover == Some(Hit::Chip(f)));
                hits.push((r, Hit::Chip(f)));
                x = r.right + s(8);
            }
            let save = SaveDC(dc);
            IntersectClipRect(dc, body.left, body.top, body.right, body.bottom);
            if shown.is_empty() {
                // 還沒有東西：說明現在是什麼情況
                let none = lib::dirs().is_empty();
                let msg = if none { tr("lib.empty") } else if lib::scanning() { tr("lib.scanning") } else if all_items.is_empty() { tr("lib.no_video") } else { tr("lib.no_match") };
                SelectObject(dc, f_title as _);
                let mid = (body.top + body.bottom) / 2;
                text(dc, &msg, &rect(s(40), mid - s(70), rc.right - s(40), mid - s(10)), dim, DT_CENTER | DT_WORDBREAK);
                if none {
                    let label = format!("＋　{}", tr("lib.add"));
                    let wd = text_w(dc, &label) + s(40);
                    let r = rect((rc.right - wd) / 2, mid, (rc.right + wd) / 2, mid + s(40));
                    if let Some(g) = &g {
                        g.round_rect(&r, s(20), argb(if hover == Some(Hit::AddFirst) { mix(accent, 0xFFFFFF, 0.15) } else { accent }, 255));
                    }
                    text(dc, &label, &r, if crate::idle::is_dark(accent) { 0xFFFFFF } else { 0x202020 }, one | DT_CENTER);
                    hits.push((r, Hit::AddFirst));
                }
            } else {
                let (cw, gap, pad, th_h) = (s(208), s(18), s(22), s(50));
                let ih = cw * 9 / 16;
                let cols = ((rc.right - 2 * pad + gap) / (cw + gap)).max(1);
                let x0 = (rc.right - (cols * cw + (cols - 1) * gap)) / 2;
                for (n, it) in shown.iter().enumerate() {
                    let (col, row) = (n as i32 % cols, n as i32 / cols);
                    let (x, y) = (x0 + col * (cw + gap), head + s(8) + row * (ih + th_h + gap) - scroll);
                    content_h = (row + 1) * (ih + th_h + gap) + s(8);
                    if y + ih + th_h < body.top || y > body.bottom {
                        continue;
                    }
                    let img = rect(x, y, x + cw, y + ih);
                    fill(dc, &img, card);
                    match lib::thumb(it) {
                        Some(t) => draw_thumb(dc, &t, &img),
                        None => {
                            SelectObject(dc, f_big as _);
                            text(dc, if it.is_series() { "▤" } else { "▶" }, &img, mix(dim, card, 0.5), one | DT_CENTER);
                        }
                    }
                    let (watched, total, next, _) = status(it, &prog);
                    let np = prog(&it.files[next].path);
                    // 進度條：電影是看到哪裡，影集是看了幾集
                    let frac = if it.is_series() { watched as f64 / total as f64 } else if np.dur > 0.0 && !np.watched { np.pos / np.dur } else { 0.0 };
                    if frac > 0.0 && watched < total {
                        fill(dc, &rect(img.left, img.bottom - s(4), img.right, img.bottom), mix(card, 0x000000, 0.4));
                        fill(dc, &rect(img.left, img.bottom - s(4), img.left + (cw as f64 * frac.min(1.0)) as i32, img.bottom), accent);
                    }
                    // 右上角：看完打勾；影集還有幾集沒看
                    SelectObject(dc, f_small as _);
                    let badge = if watched >= total { "✓".to_string() } else if it.is_series() { (total - watched).to_string() } else { String::new() };
                    if !badge.is_empty() {
                        let bw = (text_w(dc, &badge) + s(14)).max(s(24));
                        let br = rect(img.right - bw - s(6), img.top + s(6), img.right - s(6), img.top + s(6) + s(22));
                        if let Some(g) = &g {
                            g.round_rect(&br, s(11), argb(if watched >= total { 0x0030_3030 } else { accent }, 235));
                        }
                        text(dc, &badge, &br, if watched < total && !crate::idle::is_dark(accent) { 0x202020 } else { 0xFFFFFF }, one | DT_CENTER);
                    }
                    if hover == Some(Hit::Card(n)) {
                        if let Some(g) = &g {
                            g.round_outline(&rect(img.left - 1, img.top - 1, img.right + 1, img.bottom + 1), s(2), argb(accent, 255), s(2) as f32);
                        }
                    }
                    SelectObject(dc, f_title as _);
                    text(dc, &it.title, &rect(x, img.bottom + s(6), x + cw, img.bottom + s(28)), fg, one);
                    SelectObject(dc, f_small as _);
                    let year = it.year.map(|y| y.to_string());
                    let sub = if it.is_series() {
                        trf("lib.count", &[&total.to_string(), &watched.to_string()])
                    } else if np.pos > 0.0 && !np.watched {
                        trf("lib.at", &[&time_text(np.pos)])
                    } else if np.dur > 0.0 {
                        time_text(np.dur)
                    } else {
                        String::new()
                    };
                    let sub = [year, (!sub.is_empty()).then_some(sub)].into_iter().flatten().collect::<Vec<_>>().join("・");
                    text(dc, &sub, &rect(x, img.bottom + s(27), x + cw, img.bottom + s(46)), dim, one);
                    hits.push((rect(x, y.max(body.top), x + cw, (y + ih + th_h).min(body.bottom)), Hit::Card(n)));
                }
                if lib::scanning() {
                    SelectObject(dc, f_small as _);
                    text(dc, &tr("lib.scanning"), &rect(s(20), rc.bottom - s(26), rc.right - s(20), rc.bottom - s(6)), dim, one | DT_RIGHT);
                }
            }
            RestoreDC(dc, save);
        }
    }
    // 右邊細細的捲動位置
    let max = (content_h - (body.bottom - body.top)).max(0);
    if max > 0 {
        let h = body.bottom - body.top;
        let bar = (h * h / content_h.max(1)).max(s(30));
        let y = body.top + ((h - bar) as i64 * scroll.min(max) as i64 / max as i64) as i32;
        fill(dc, &rect(rc.right - s(5), y, rc.right - s(2), y + bar), mix(dim, bg, 0.5));
    }
    SelectObject(dc, old);
    with(|st| {
        st.hits = hits;
        st.max_scroll = max;
        if st.scroll > max {
            st.scroll = max;
        }
    });
}

fn hit_at(x: i32, y: i32) -> Option<Hit> {
    with(|s| s.hits.iter().rev().find(|(r, _)| pt_in(r, x, y)).map(|(_, h)| *h)).flatten()
}

fn redraw() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            InvalidateRect(h, null(), 0);
        }
    }
}

fn scroll_by(dy: i32) {
    with(|s| s.scroll = (s.scroll + dy).clamp(0, s.max_scroll));
    redraw();
}

/// 播放一個檔案：媒體櫃先收起來，把播放器帶到前面
fn play(path: &std::path::Path) {
    if !path.is_file() {
        msgbox(hwnd(), &trf("lib.missing", &[&path.display().to_string()]), MB_ICONWARNING);
        return;
    }
    crate::app::load_files(&[path.to_string_lossy().into_owned()]);
    unsafe {
        ShowWindow(hwnd(), SW_HIDE);
        SetForegroundWindow(hmain());
    }
}

fn current() -> Option<Item> {
    let id = with(|s| s.detail).flatten()?;
    lib::items().into_iter().find(|i| i.id == id)
}

fn play_next(it: &Item) {
    let (_, _, next, _) = status(it, &|p| lib::progress_of(p));
    play(&it.files[next].path);
}

fn open_detail(id: u64) {
    with(|s| {
        (s.grid_scroll, s.detail, s.scroll, s.sel, s.hover) = (s.scroll, Some(id), 0, None, None);
    });
    redraw();
}

fn back() {
    with(|s| (s.detail, s.scroll, s.sel, s.hover) = (None, s.grid_scroll, None, None));
    redraw();
}

fn add_folder(win: HWND) {
    if let Some(d) = pick_folder(win, &tr("lib.pick")) {
        lib::add_dir(&PathBuf::from(d));
    }
}

fn click(win: HWND, h: Hit, double: bool) {
    match h {
        Hit::Chip(f) => {
            with(|s| (s.filter, s.scroll) = (f, 0));
            refresh_shown();
        }
        Hit::Back => back(),
        Hit::AddFirst => add_folder(win),
        Hit::Card(n) => {
            if let Some(it) = with(|s| s.shown.get(n).cloned()).flatten() {
                if it.is_series() {
                    open_detail(it.id);
                } else {
                    play(&it.files[0].path);
                }
            }
        }
        Hit::PlayNext => {
            if let Some(it) = current() {
                play_next(&it);
            }
        }
        Hit::Row(n) => {
            with(|s| s.sel = Some(n));
            redraw();
            if double {
                if let Some(e) = current().and_then(|it| it.files.get(n).cloned()) {
                    play(&e.path);
                }
            }
        }
    }
}

/// 右鍵點到的那一格／那一集，它包含的檔案
fn target_files(h: Hit) -> Vec<PathBuf> {
    match h {
        Hit::Card(n) => with(|s| s.shown.get(n).map(|i| i.files.iter().map(|e| e.path.clone()).collect())).flatten().unwrap_or_default(),
        Hit::Row(n) => current().and_then(|it| it.files.get(n).map(|e| vec![e.path.clone()])).unwrap_or_default(),
        _ => Vec::new(),
    }
}

unsafe fn popup(win: HWND, items: &[(u32, String)]) -> u32 {
    let m = CreatePopupMenu();
    for (id, label) in items {
        if *id == 0 {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        } else {
            AppendMenuW(m, MF_STRING, *id as usize, w(label).as_ptr());
        }
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let cmd = crate::menu::track(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, win);
    DestroyMenu(m);
    cmd.max(0) as u32
}

unsafe fn context(win: HWND, h: Hit) {
    let files = target_files(h);
    if files.is_empty() {
        return;
    }
    let cmd = popup(win, &[(CMD_PLAY, tr("lib.play")), (0, String::new()), (CMD_WATCHED, tr("lib.mark_watched")), (CMD_UNWATCHED, tr("lib.mark_unwatched")), (0, String::new()), (CMD_REVEAL, tr("lib.reveal"))]);
    match cmd {
        CMD_PLAY => match h {
            Hit::Card(n) => {
                if let Some(it) = with(|s| s.shown.get(n).cloned()).flatten() {
                    play_next(&it);
                }
            }
            _ => play(&files[0]),
        },
        CMD_WATCHED | CMD_UNWATCHED => {
            lib::set_watched(&files, cmd == CMD_WATCHED);
            refresh_shown();
        }
        CMD_REVEAL => shell_open("explorer.exe", Some(&format!("/select,\"{}\"", files[0].display()))),
        _ => {}
    }
}

/// 「資料夾」按鈕：加入、重新掃描、移除
unsafe fn folders_menu(win: HWND) {
    let dirs = lib::dirs();
    let mut items = vec![(CMD_ADD, format!("＋　{}", tr("lib.add"))), (CMD_RESCAN, tr("lib.rescan"))];
    if !dirs.is_empty() {
        items.push((0, String::new()));
        items.extend(dirs.iter().enumerate().map(|(i, d)| (CMD_REMOVE + i as u32, trf("lib.remove", &[&d.display().to_string()]))));
    }
    match popup(win, &items) {
        CMD_ADD => add_folder(win),
        CMD_RESCAN => lib::rescan(),
        c if c >= CMD_REMOVE => {
            if let Some(d) = dirs.get((c - CMD_REMOVE) as usize) {
                if msgbox(win, &trf("lib.remove_ask", &[&d.display().to_string()]), MB_YESNO | MB_ICONQUESTION) == IDYES {
                    lib::remove_dir(d);
                }
            }
        }
        _ => {}
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    let (x, y) = (x_lparam(lp), y_lparam(lp));
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, rc.right.max(1), rc.bottom.max(1));
            let old = SelectObject(dc, bmp as _);
            paint(h, dc, &rc);
            BitBlt(hdc, 0, 0, rc.right, rc.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(bmp as _);
            DeleteDC(dc);
            EndPaint(h, &ps);
            0
        }
        WM_SIZE => {
            layout(h);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LIB => {
            PENDING.store(false, Ordering::Release);
            if with(|s| s.gen != lib::generation()).unwrap_or(false) {
                refresh_shown();
            } else {
                InvalidateRect(h, null(), 0);
            }
            0
        }
        WM_ACTIVATE => {
            // 從播放器回來：看到哪裡可能變了
            if loword(wp) != 0 {
                refresh_shown();
            }
            0
        }
        WM_COMMAND => {
            match (loword(wp), hiword(wp)) {
                (IDC_DIRS, _) => folders_menu(h),
                (IDC_SEARCH, 0x0300) => {
                    // EN_CHANGE
                    let q = with(|s| get_text(s.search)).unwrap_or_default();
                    with(|s| (s.query, s.scroll) = (q, 0));
                    refresh_shown();
                }
                _ => {}
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wp) as u16 as i16 as i32;
            scroll_by(-delta * sc(96, dpi_of(h)) / 120);
            0
        }
        WM_MOUSEMOVE => {
            let hit = hit_at(x, y);
            if with(|s| std::mem::replace(&mut s.hover, hit) != hit).unwrap_or(false) {
                InvalidateRect(h, null(), 0);
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                TrackMouseEvent(&mut t);
            }
            0
        }
        // WM_MOUSELEAVE
        0x02A3 => {
            if with(|s| s.hover.take().is_some()).unwrap_or(false) {
                InvalidateRect(h, null(), 0);
            }
            0
        }
        WM_SETCURSOR if loword(lp as usize) == HTCLIENT => {
            let hand = with(|s| s.hover.is_some()).unwrap_or(false);
            SetCursor(LoadCursorW(null_mut(), if hand { IDC_HAND } else { IDC_ARROW }));
            1
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            SetFocus(h);
            if let Some(hit) = hit_at(x, y) {
                click(h, hit, msg == WM_LBUTTONDBLCLK);
            }
            0
        }
        WM_RBUTTONUP => {
            if let Some(hit) = hit_at(x, y) {
                context(h, hit);
            }
            0
        }
        // 滑鼠的「上一頁」鍵
        WM_XBUTTONUP => {
            if with(|s| s.detail.is_some()).unwrap_or(false) {
                back();
            }
            1
        }
        WM_KEYDOWN => {
            let page = {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(h, &mut rc);
                rc.bottom - sc(120, dpi_of(h))
            };
            match wp as u16 {
                VK_ESCAPE | VK_BACK => {
                    if with(|s| s.detail.is_some()).unwrap_or(false) {
                        back();
                    } else if wp as u16 == VK_ESCAPE {
                        ShowWindow(h, SW_HIDE);
                    }
                }
                VK_NEXT => scroll_by(page),
                VK_PRIOR => scroll_by(-page),
                VK_DOWN => scroll_by(sc(60, dpi_of(h))),
                VK_UP => scroll_by(-sc(60, dpi_of(h))),
                VK_HOME => scroll_by(-1_000_000),
                VK_END => scroll_by(1_000_000),
                VK_F5 => lib::rescan(),
                VK_RETURN => {
                    if let Some(it) = current() {
                        match with(|s| s.sel).flatten().and_then(|n| it.files.get(n)) {
                            Some(e) => play(&e.path),
                            None => play_next(&it),
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            // 關閉只是收起來，下次開啟還在原本的位置
            ShowWindow(h, SW_HIDE);
            0
        }
        WM_DESTROY => {
            HWND_LIB.store(0, Ordering::Relaxed);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                for f in [s.font, s.f_title, s.f_small, s.f_big] {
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
    use std::collections::HashMap;
    use std::path::Path;

    fn item(id: u64, title: &str, n: usize) -> Item {
        Item { id, title: title.into(), year: None, poster: None, files: (0..n).map(|i| lib::Ep { path: PathBuf::from(format!(r"D:\{title}\{i}.mkv")), name: format!("{i}"), season: 1, num: (n > 1).then_some(i as u32 + 1) }).collect() }
    }

    #[test]
    fn next_episode_and_continue_list() {
        let (movie, show, fresh) = (item(1, "Movie", 1), item(2, "Show", 4), item(3, "New", 3));
        let mut p: HashMap<PathBuf, Progress> = HashMap::new();
        p.insert(movie.files[0].path.clone(), Progress { pos: 600.0, dur: 7200.0, watched: false, last: 50 });
        p.insert(show.files[0].path.clone(), Progress { pos: 0.0, dur: 1440.0, watched: true, last: 90 });
        p.insert(show.files[1].path.clone(), Progress { pos: 0.0, dur: 1440.0, watched: true, last: 100 });
        let prog = |x: &Path| p.get(x).copied().unwrap_or_default();
        // 看完第 2 集：接下來是第 3 集
        assert_eq!(status(&show, &prog), (2, 4, 2, 100));
        // 沒看過的從第 1 集開始
        assert_eq!(status(&fresh, &prog).2, 0);
        let all = [movie.clone(), show.clone(), fresh.clone()];
        // 繼續觀看：只有看到一半的，最近看的排前面
        let v = pick(&all, Filter::Continue, "", &prog);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>(), [2, 1]);
        assert_eq!(pick(&all, Filter::Movies, "", &prog).len(), 1);
        assert_eq!(pick(&all, Filter::Series, "", &prog).len(), 2);
        assert_eq!(pick(&all, Filter::All, " sho ", &prog).iter().map(|i| i.id).collect::<Vec<_>>(), [2]);
        // 看到一半的那一集優先，不是跳到下一集
        p.insert(show.files[2].path.clone(), Progress { pos: 300.0, dur: 1440.0, watched: false, last: 200 });
        let prog = |x: &Path| p.get(x).copied().unwrap_or_default();
        assert_eq!(status(&show, &prog).2, 2);
        // 全部看完就不在繼續觀看裡
        for e in &show.files {
            p.insert(e.path.clone(), Progress { pos: 0.0, dur: 1440.0, watched: true, last: 300 });
        }
        let prog = |x: &Path| p.get(x).copied().unwrap_or_default();
        assert_eq!(pick(&all, Filter::Continue, "", &prog).iter().map(|i| i.id).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn times() {
        assert_eq!((time_text(0.0), time_text(75.4), time_text(3725.0)), ("0:00".into(), "1:15".into(), "1:02:05".into()));
    }
}
