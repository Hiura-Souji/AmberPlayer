//! 卡片式的資訊視窗：硬體資訊與建議（最上面先講結論）、媒體資訊（一張張卡片）。
//! 畫面是自己畫的卡片，「複製報告」複製的仍然是純文字，方便貼給別人看。

use crate::gfx::{argb, mix, G};
use crate::lang::tr;
use crate::skin;
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{SetScrollInfo, SetScrollPos};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// 左邊名稱、右邊內容
    Pair(String, String),
    /// 一整行文字
    Line(String),
    /// 打勾（可以）或打叉（不行）的一行
    Mark(bool, String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub title: String,
    pub rows: Vec<Row>,
    /// 佔滿整列（內容長的卡片）
    pub wide: bool,
}

/// 最上面的結論區：大字的等級、三段量表、這台電腦開得動什麼
#[derive(Clone, Debug, Default)]
pub struct Hero {
    pub label: String,
    pub value: String,
    pub note: String,
    /// 目前在第幾級（0 起算）
    pub level: usize,
    pub levels: Vec<String>,
    pub checks_title: String,
    pub checks: Vec<(bool, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub title: String,
    pub hero: Option<Hero>,
    /// 標題列：（大標題, 小標籤）
    pub head: Option<(String, Vec<String>)>,
    pub cards: Vec<Card>,
    /// 「複製報告」複製的純文字
    pub plain: String,
}

/// 把純文字報告拆成卡片：「■ 標題」或「【標題】」開一張新卡片，「名稱<Tab>內容」是左右兩欄，其餘是一整行
pub fn from_text(body: &str) -> Vec<Card> {
    let mut cards: Vec<Card> = Vec::new();
    for raw in body.lines() {
        let t = raw.trim();
        if t.is_empty() {
            continue;
        }
        let title = if let Some(r) = t.strip_prefix("■ ") {
            Some(r.trim().to_string())
        } else if let Some(r) = t.strip_prefix('【') {
            r.split_once('】').map(|(name, rest)| if rest.trim().is_empty() { name.to_string() } else { format!("{name}　{}", rest.trim()) })
        } else {
            None
        };
        if let Some(title) = title {
            cards.push(Card { title, ..Default::default() });
            continue;
        }
        if cards.is_empty() {
            cards.push(Card::default());
        }
        if let Some(c) = cards.last_mut() {
            c.rows.push(match raw.split_once('\t') {
                Some((k, v)) => Row::Pair(k.trim().to_string(), v.trim().to_string()),
                None => Row::Line(t.to_string()),
            });
        }
    }
    // 有長句子的卡片（音軌清單、中繼資料）佔滿整列，不然會折成很多行
    for c in &mut cards {
        c.wide = c.rows.iter().any(|r| match r {
            Row::Line(s) => s.chars().count() > 34,
            Row::Pair(_, v) => v.chars().count() > 60,
            Row::Mark(..) => false,
        });
    }
    cards
}

const CLASS: &str = "AmberPlayerInfoCard";
const ID_COPY: u32 = 1;
const ID_CLOSE: u32 = 2;
static WIN: AtomicIsize = AtomicIsize::new(0);

struct St {
    rep: Report,
    normal: HFONT,
    small: HFONT,
    bold: HFONT,
    title: HFONT,
    big: HFONT,
    scroll: i32,
    content_h: i32,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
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
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn hwnd() -> HWND {
    WIN.load(Ordering::Relaxed) as HWND
}

unsafe fn weighted(px: i32, d: u32, face: &str, weight: i32) -> HFONT {
    let f = make_font(px, d, face);
    let mut lf: LOGFONTW = std::mem::zeroed();
    GetObjectW(f as _, std::mem::size_of::<LOGFONTW>() as i32, &mut lf as *mut _ as *mut _);
    lf.lfWeight = weight;
    let b = CreateFontIndirectW(&lf);
    DeleteObject(f as _);
    b
}

/// 開啟（已經開著就換內容）
pub fn show(rep: Report) {
    unsafe {
        let old = hwnd();
        if !old.is_null() {
            SetWindowTextW(old, w(&rep.title).as_ptr());
            ST.with(|c| {
                if let Some(st) = c.borrow_mut().as_mut() {
                    st.rep = rep;
                    st.scroll = 0;
                }
            });
            relayout(old);
            InvalidateRect(old, null(), 0);
            SetForegroundWindow(old);
            return;
        }
        let main = crate::app::hmain();
        let d = dpi_of(main);
        let s = |v: i32| sc(v, d);
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(main, &mut pr);
        let (ww, wh) = (s(if rep.hero.is_some() { 800 } else { 760 }), s(640));
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&rep.title).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_VSCROLL,
            (pr.left + pr.right - ww) / 2,
            (pr.top + pr.bottom - wh) / 2,
            ww,
            wh,
            main,
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        WIN.store(win as isize, Ordering::Relaxed);
        let face = crate::theme::font_face(&crate::theme::cur());
        let normal = make_font(14, d, face);
        let st = St { rep, normal, small: make_font(12, d, face), bold: weighted(14, d, face, 600), title: weighted(17, d, face, 600), big: weighted(34, d, face, 700), scroll: 0, content_h: 0 };
        ST.with(|c| *c.borrow_mut() = Some(st));
        create_ctrl(win, "BUTTON", &tr("ic.copy"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, ID_COPY, normal);
        create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, ID_CLOSE, normal);
        place_buttons(win);
        skin::apply(win);
        // 視窗自己的捲軸也跟著深色／淺色
        skin::theme_scrollbars(win);
        relayout(win);
        skin::show_ready(win);
        SetFocus(GetDlgItem(win, ID_CLOSE as i32));
    }
}

fn bar_h(d: u32) -> i32 {
    sc(60, d)
}

unsafe fn place_buttons(h: HWND) {
    let d = dpi_of(h);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let y = rc.bottom - bar_h(d) + s(13);
    MoveWindow(GetDlgItem(h, ID_COPY as i32), rc.right - s(20) - s(100) - s(10) - s(120), y, s(120), s(34), 1);
    MoveWindow(GetDlgItem(h, ID_CLOSE as i32), rc.right - s(20) - s(100), y, s(100), s(34), 1);
}

/// 重新算內容高度、設定捲軸
unsafe fn relayout(h: HWND) {
    let d = dpi_of(h);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let view = (rc.bottom - bar_h(d)).max(1);
    let dc = GetDC(h);
    let total = ST.with(|c| c.borrow().as_ref().map(|st| layout(dc, st, d, rc.right, 0, false)).unwrap_or(0));
    ReleaseDC(h, dc);
    let pos = ST.with(|c| {
        let mut g = c.borrow_mut();
        match g.as_mut() {
            Some(st) => {
                st.content_h = total;
                st.scroll = st.scroll.clamp(0, (total - view).max(0));
                st.scroll
            }
            None => 0,
        }
    });
    let mut si: SCROLLINFO = std::mem::zeroed();
    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
    si.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
    si.nMin = 0;
    si.nMax = (total - 1).max(0);
    si.nPage = view as u32;
    si.nPos = pos;
    SetScrollInfo(h, SB_VERT, &si, 1);
}

unsafe fn scroll_to(h: HWND, to: i32) {
    let d = dpi_of(h);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let view = (rc.bottom - bar_h(d)).max(1);
    let changed = ST.with(|c| {
        let mut g = c.borrow_mut();
        match g.as_mut() {
            Some(st) => {
                let n = to.clamp(0, (st.content_h - view).max(0));
                let ch = n != st.scroll;
                st.scroll = n;
                ch.then_some(n)
            }
            None => None,
        }
    });
    if let Some(n) = changed {
        SetScrollPos(h, SB_VERT, n, 1);
        InvalidateRect(h, null(), 0);
    }
}

// ───────────── 畫面 ─────────────

const WRAP: u32 = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;

unsafe fn text_size(dc: HDC, font: HFONT, s: &str, width: i32) -> (i32, i32) {
    if s.is_empty() {
        return (0, 0);
    }
    let of = SelectObject(dc, font as _);
    let t: Vec<u16> = s.encode_utf16().collect();
    let mut r = rect(0, 0, width.max(1), 0);
    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r, WRAP | DT_CALCRECT);
    SelectObject(dc, of);
    (r.right - r.left, r.bottom - r.top)
}

unsafe fn put(dc: HDC, font: HFONT, color: COLORREF, s: &str, mut r: RECT, flags: u32) {
    if s.is_empty() {
        return;
    }
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, color);
    let t: Vec<u16> = s.encode_utf16().collect();
    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r, flags);
    SelectObject(dc, of);
}

struct Look {
    text: COLORREF,
    dim: COLORREF,
    accent: COLORREF,
    card: COLORREF,
    edge: COLORREF,
    soft: COLORREF,
    good: COLORREF,
}

fn look() -> Look {
    let p = skin::pal();
    let card = skin::card_color();
    Look {
        text: p.text,
        dim: p.dim,
        accent: p.accent,
        card,
        edge: mix(card, p.text, 0.14),
        soft: mix(card, p.text, 0.11),
        // 綠色：深色主題用亮的，淺色主題用暗的
        good: if p.dark { 0x00A0_D36F } else { 0x004E_8F2E },
    }
}

/// 打勾或打叉的小圓圖示，左上角在 (x, y)，邊長 sz
unsafe fn mark(dc: HDC, g: Option<&G>, lk: &Look, ok: bool, x: i32, y: i32, sz: i32) {
    let Some(g) = g else { return };
    let r = sz / 2;
    g.circle(x + r, y + r, r, argb(if ok { lk.good } else { lk.soft }, 255));
    let pen = CreatePen(PS_SOLID as _, (sz / 9).max(2), if ok { lk.card } else { lk.dim });
    let op = SelectObject(dc, pen as _);
    let at = |fx: i32, fy: i32| (x + sz * fx / 100, y + sz * fy / 100);
    if ok {
        let (a, b, c) = (at(28, 52), at(44, 68), at(73, 35));
        MoveToEx(dc, a.0, a.1, null_mut());
        LineTo(dc, b.0, b.1);
        LineTo(dc, c.0, c.1);
    } else {
        let (a, b, c, e) = (at(34, 34), at(67, 67), at(66, 34), at(33, 67));
        MoveToEx(dc, a.0, a.1, null_mut());
        LineTo(dc, b.0, b.1);
        MoveToEx(dc, c.0, c.1, null_mut());
        LineTo(dc, e.0, e.1);
    }
    SelectObject(dc, op);
    DeleteObject(pen as _);
}

/// 一列資料的高度；draw＝順便畫出來
#[allow(clippy::too_many_arguments)]
unsafe fn row(dc: HDC, g: Option<&G>, st: &St, lk: &Look, d: u32, r: &Row, x: i32, y: i32, w_: i32, key_w: i32, draw: bool) -> i32 {
    let s = |v: i32| sc(v, d);
    match r {
        Row::Pair(k, v) => {
            let vx = x + key_w + s(14);
            let vw = (w_ - key_w - s(14)).max(s(60));
            let (_, kh) = text_size(dc, st.normal, k, key_w);
            let (_, vh) = text_size(dc, st.normal, v, vw);
            let h = kh.max(vh);
            if draw {
                put(dc, st.normal, lk.dim, k, rect(x, y, x + key_w, y + h), WRAP);
                put(dc, st.normal, lk.text, v, rect(vx, y, vx + vw, y + h), WRAP);
            }
            h
        }
        Row::Line(t) => {
            // 正在播放的那一軌（▶ 開頭）用強調色
            let sel = t.starts_with('▶');
            let (_, h) = text_size(dc, st.normal, t, w_);
            if draw {
                put(dc, st.normal, if sel { lk.accent } else { lk.text }, t, rect(x, y, x + w_, y + h), WRAP);
            }
            h
        }
        Row::Mark(ok, t) => {
            let ic = s(18);
            let tw = (w_ - ic - s(10)).max(s(60));
            let (_, th) = text_size(dc, st.normal, t, tw);
            let h = th.max(ic);
            if draw {
                mark(dc, g, lk, *ok, x, y + (h.min(s(22)) - ic) / 2, ic);
                put(dc, st.normal, if *ok { lk.text } else { lk.dim }, t, rect(x + ic + s(10), y + (h - th) / 2, x + ic + s(10) + tw, y + h), WRAP);
            }
            h
        }
    }
}

/// 一張卡片的高度；draw＝順便畫出來
#[allow(clippy::too_many_arguments)]
unsafe fn card(dc: HDC, g: Option<&G>, st: &St, lk: &Look, d: u32, c: &Card, x: i32, y: i32, w_: i32, draw: bool) -> i32 {
    let s = |v: i32| sc(v, d);
    let pad = s(16);
    let inner = w_ - pad * 2;
    // 名稱欄：最長的名稱有多寬就多寬，但不超過四成
    let mut key_w = 0;
    for r in &c.rows {
        if let Row::Pair(k, _) = r {
            key_w = key_w.max(text_size(dc, st.normal, k, inner).0);
        }
    }
    let key_w = key_w.min(inner * 40 / 100);
    let mut h = pad;
    if !c.title.is_empty() {
        h += text_size(dc, st.bold, &c.title, inner).1 + s(10);
    }
    for (i, r) in c.rows.iter().enumerate() {
        if i > 0 {
            h += s(7);
        }
        h += row(dc, g, st, lk, d, r, 0, 0, inner, key_w, false);
    }
    h += pad;
    if draw {
        if let Some(g) = g {
            let rc = rect(x, y, x + w_ - 1, y + h - 1);
            g.round_rect(&rc, s(12), argb(lk.card, 255));
            g.round_outline(&rc, s(12), argb(lk.edge, 255), 1.0);
        }
        let mut cy = y + pad;
        if !c.title.is_empty() {
            let th = text_size(dc, st.bold, &c.title, inner).1;
            put(dc, st.bold, lk.text, &c.title, rect(x + pad, cy, x + pad + inner, cy + th), WRAP);
            cy += th + s(10);
        }
        for (i, r) in c.rows.iter().enumerate() {
            if i > 0 {
                cy += s(7);
            }
            cy += row(dc, g, st, lk, d, r, x + pad, cy, inner, key_w, true);
        }
    }
    h
}

/// 結論區的高度；draw＝順便畫出來
#[allow(clippy::too_many_arguments)]
unsafe fn hero(dc: HDC, g: Option<&G>, st: &St, lk: &Look, d: u32, hr: &Hero, x: i32, y: i32, w_: i32, draw: bool) -> i32 {
    let s = |v: i32| sc(v, d);
    let pad = s(22);
    let inner = w_ - pad * 2;
    let two = inner >= s(560);
    let lw = if two { s(250) } else { inner };
    let rw = if two { inner - lw - s(49) } else { inner };
    // 左邊：小標、大字、量表、說明
    let label_h = text_size(dc, st.small, &hr.label, lw).1;
    let big_h = text_size(dc, st.big, &hr.value, lw).1;
    let note_h = text_size(dc, st.normal, &hr.note, lw).1;
    let lvl_h = hr.levels.iter().map(|l| text_size(dc, st.small, l, lw).1).max().unwrap_or(0);
    let left_h = label_h + s(4) + big_h + s(12) + s(8) + s(5) + lvl_h + s(12) + note_h;
    // 右邊：開得動什麼
    let ct_h = text_size(dc, st.small, &hr.checks_title, rw).1;
    let mut right_h = ct_h + s(10);
    let mut tmp = Vec::new();
    for (i, (ok, t)) in hr.checks.iter().enumerate() {
        let r = Row::Mark(*ok, t.clone());
        let h = row(dc, g, st, lk, d, &r, 0, 0, rw, 0, false);
        right_h += h + if i > 0 { s(9) } else { 0 };
        tmp.push((r, h));
    }
    let body = if two { left_h.max(right_h) } else { left_h + s(20) + right_h };
    let h = body + pad * 2;
    if !draw {
        return h;
    }
    if let Some(g) = g {
        let rc = rect(x, y, x + w_ - 1, y + h - 1);
        g.round_rect(&rc, s(14), argb(lk.card, 255));
        g.round_outline(&rc, s(14), argb(lk.edge, 255), 1.0);
    }
    let (lx, mut cy) = (x + pad, y + pad);
    put(dc, st.small, lk.dim, &hr.label, rect(lx, cy, lx + lw, cy + label_h), WRAP);
    cy += label_h + s(4);
    put(dc, st.big, lk.accent, &hr.value, rect(lx, cy, lx + lw, cy + big_h), WRAP);
    cy += big_h + s(12);
    let n = hr.levels.len().max(1) as i32;
    let seg = (lw - s(6) * (n - 1)) / n;
    for (i, name) in hr.levels.iter().enumerate() {
        let sx = lx + (seg + s(6)) * i as i32;
        // 到目前這一級為止越來越亮，之後的是灰的
        let col = if i > hr.level {
            lk.soft
        } else if i == hr.level {
            lk.accent
        } else {
            mix(lk.card, lk.accent, 0.45 + 0.2 * i as f32)
        };
        if let Some(g) = g {
            g.round_rect(&rect(sx, cy, sx + seg, cy + s(8)), s(4), argb(col, 255));
        }
        let cur = i == hr.level;
        put(dc, if cur { st.bold } else { st.small }, if cur { lk.text } else { lk.dim }, name, rect(sx, cy + s(8) + s(5), sx + seg, cy + s(8) + s(5) + lvl_h + s(4)), DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
    cy += s(8) + s(5) + lvl_h + s(12);
    put(dc, st.normal, lk.text, &hr.note, rect(lx, cy, lx + lw, cy + note_h), WRAP);
    // 右邊
    let (rx, mut ry) = if two { (lx + lw + s(49), y + pad) } else { (lx, y + pad + left_h + s(20)) };
    if two {
        let line = CreateSolidBrush(lk.edge);
        FillRect(dc, &rect(lx + lw + s(24), y + pad, lx + lw + s(25), y + h - pad), line);
        DeleteObject(line as _);
    }
    put(dc, st.small, lk.dim, &hr.checks_title, rect(rx, ry, rx + rw, ry + ct_h), WRAP);
    ry += ct_h + s(10);
    for (i, (r, rh)) in tmp.iter().enumerate() {
        if i > 0 {
            ry += s(9);
        }
        row(dc, g, st, lk, d, r, rx, ry, rw, 0, true);
        ry += rh;
    }
    h
}

/// 標題列（大標題＋小標籤）的高度；draw＝順便畫出來
#[allow(clippy::too_many_arguments)]
unsafe fn head(dc: HDC, g: Option<&G>, st: &St, lk: &Look, d: u32, title: &str, chips: &[String], x: i32, y: i32, w_: i32, draw: bool) -> i32 {
    let s = |v: i32| sc(v, d);
    let pad = s(18);
    let inner = w_ - pad * 2;
    let th = text_size(dc, st.title, title, inner).1.min(s(52));
    // 小標籤一個個排，排不下就換行
    let (ch, gap) = (s(26), s(8));
    let mut pos = Vec::new();
    let (mut cx, mut cy) = (0, 0);
    for c in chips {
        let cw = text_size(dc, st.small, c, inner).0 + s(22);
        if cx > 0 && cx + cw > inner {
            cx = 0;
            cy += ch + gap;
        }
        pos.push((cx, cy, cw));
        cx += cw + gap;
    }
    let chips_h = if chips.is_empty() { 0 } else { cy + ch + s(12) };
    let h = pad + th + chips_h + pad;
    if !draw {
        return h;
    }
    if let Some(g) = g {
        let rc = rect(x, y, x + w_ - 1, y + h - 1);
        g.round_rect(&rc, s(12), argb(lk.card, 255));
        g.round_outline(&rc, s(12), argb(lk.edge, 255), 1.0);
    }
    put(dc, st.title, lk.text, title, rect(x + pad, y + pad, x + pad + inner, y + pad + th), WRAP | DT_END_ELLIPSIS);
    for (c, (px, py, cw)) in chips.iter().zip(&pos) {
        let r = rect(x + pad + px, y + pad + th + s(12) + py, x + pad + px + cw, y + pad + th + s(12) + py + ch);
        if let Some(g) = g {
            g.round_rect(&r, ch / 2, argb(lk.soft, 255));
        }
        put(dc, st.small, lk.text, c, r, DT_SINGLELINE | DT_NOPREFIX | DT_CENTER | DT_VCENTER);
    }
    h
}

/// 排整個內容；回傳內容總高度。draw＝畫出來（y 已經扣掉捲動量）
unsafe fn layout(dc: HDC, st: &St, d: u32, cw: i32, scroll: i32, draw: bool) -> i32 {
    let s = |v: i32| sc(v, d);
    let lk = look();
    let gh = if draw { G::new(dc) } else { None };
    let g = gh.as_ref();
    let (m, gap) = (s(20), s(14));
    let w_ = (cw - m * 2).max(s(200));
    let mut y = m - scroll;
    if let Some(hr) = &st.rep.hero {
        y += hero(dc, g, st, &lk, d, hr, m, y, w_, draw) + gap;
    }
    if let Some((t, chips)) = &st.rep.head {
        y += head(dc, g, st, &lk, d, t, chips, m, y, w_, draw) + gap;
    }
    let cols = if w_ >= s(640) { 2 } else { 1 };
    let colw = (w_ - gap * (cols - 1)) / cols;
    let mut col_y = [y, y];
    for c in &st.rep.cards {
        if c.wide || cols == 1 {
            let top = col_y[0].max(col_y[1]);
            let h = card(dc, g, st, &lk, d, c, m, top, w_, draw);
            col_y = [top + h + gap, top + h + gap];
        } else {
            let i = if col_y[1] < col_y[0] { 1 } else { 0 };
            let h = card(dc, g, st, &lk, d, c, m + (colw + gap) * i as i32, col_y[i], colw, draw);
            col_y[i] += h + gap;
        }
    }
    col_y[0].max(col_y[1]) - gap + m + scroll
}

unsafe fn paint(h: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(h, &mut ps);
    let d = dpi_of(h);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, rc.right.max(1), rc.bottom.max(1));
    let ob = SelectObject(mem, bmp as _);
    let p = skin::pal();
    let bg = CreateSolidBrush(p.bg);
    FillRect(mem, &rc, bg);
    ST.with(|c| {
        if let Some(st) = c.borrow().as_ref() {
            layout(mem, st, d, rc.right, st.scroll, true);
        }
    });
    // 底下的按鈕列不跟著捲：蓋掉捲到這裡的內容，上緣畫一條線
    let bar = rect(0, rc.bottom - bar_h(d), rc.right, rc.bottom);
    FillRect(mem, &bar, bg);
    let line = CreateSolidBrush(mix(p.bg, p.text, 0.14));
    FillRect(mem, &rect(0, bar.top, rc.right, bar.top + 1), line);
    DeleteObject(line as _);
    DeleteObject(bg as _);
    BitBlt(hdc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
    SelectObject(mem, ob);
    DeleteObject(bmp as _);
    DeleteDC(mem);
    EndPaint(h, &ps);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 自己整張重畫，不用先擦背景（會閃）
    if msg == WM_ERASEBKGND {
        return 1;
    }
    if let Some(r) = skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_PAINT => {
            paint(h);
            0
        }
        WM_SIZE => {
            place_buttons(h);
            relayout(h);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_GETMINMAXINFO => {
            let d = dpi_of(h);
            let mm = lp as *mut MINMAXINFO;
            (*mm).ptMinTrackSize.x = sc(420, d);
            (*mm).ptMinTrackSize.y = sc(320, d);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xffff) as u16 as i16 as i32;
            let cur = ST.with(|c| c.borrow().as_ref().map(|s| s.scroll).unwrap_or(0));
            scroll_to(h, cur - delta * sc(72, dpi_of(h)) / 120);
            0
        }
        WM_VSCROLL => {
            let d = dpi_of(h);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let page = (rc.bottom - bar_h(d)).max(1);
            let (cur, total) = ST.with(|c| c.borrow().as_ref().map(|s| (s.scroll, s.content_h)).unwrap_or((0, 0)));
            let to = match loword(wp) as i32 {
                SB_LINEUP => cur - sc(48, d),
                SB_LINEDOWN => cur + sc(48, d),
                SB_PAGEUP => cur - page,
                SB_PAGEDOWN => cur + page,
                SB_TOP => 0,
                SB_BOTTOM => total,
                SB_THUMBTRACK | SB_THUMBPOSITION => {
                    let mut si: SCROLLINFO = std::mem::zeroed();
                    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
                    si.fMask = SIF_TRACKPOS;
                    GetScrollInfo(h, SB_VERT, &mut si);
                    si.nTrackPos
                }
                _ => cur,
            };
            scroll_to(h, to);
            0
        }
        WM_COMMAND => {
            match loword(wp) {
                ID_COPY => {
                    let text = ST.with(|c| c.borrow().as_ref().map(|s| s.rep.plain.clone()).unwrap_or_default());
                    set_clipboard_text(h, &text.replace("\r\n", "\n").replace('\n', "\r\n"));
                }
                ID_CLOSE => {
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
            WIN.store(0, Ordering::Relaxed);
            if let Some(st) = ST.with(|c| c.borrow_mut().take()) {
                for f in [st.normal, st.small, st.bold, st.title, st.big] {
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
    fn text_becomes_cards() {
        let body = "■ 一般\n標題\t海邊的貓\n容器格式\tmatroska\n\n■ 音訊 (2)\n▶ #1  ·  flac  ·  jpn  ·  2.0  ·  48000 Hz  ·  預設\n   #2  ·  aac  ·  jpn  ·  評論音軌\n";
        let c = from_text(body);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].title, "一般");
        assert_eq!(c[0].rows, vec![Row::Pair("標題".into(), "海邊的貓".into()), Row::Pair("容器格式".into(), "matroska".into())]);
        assert!(!c[0].wide);
        assert_eq!(c[1].title, "音訊 (2)");
        assert_eq!(c[1].rows.len(), 2);
        assert!(matches!(&c[1].rows[0], Row::Line(s) if s.starts_with('▶')));
        // 長句子的卡片佔滿整列
        assert!(c[1].wide);
    }

    #[test]
    fn bracket_titles_and_loose_lines() {
        let c = from_text("開頭的一行\n【已自動調整】開\n・hwdec=auto-safe　硬體解碼\n【提醒】\n");
        assert_eq!(c.len(), 3);
        assert_eq!(c[0].title, "");
        assert_eq!(c[0].rows, vec![Row::Line("開頭的一行".into())]);
        assert_eq!(c[1].title, "已自動調整　開");
        assert_eq!(c[2].title, "提醒");
        assert!(c[2].rows.is_empty());
    }

    #[test]
    fn empty_text_has_no_cards() {
        assert!(from_text("").is_empty());
        assert!(from_text("\n\n  \n").is_empty());
    }
}
