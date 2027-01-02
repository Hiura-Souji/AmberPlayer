//! 偏好設定「待機畫面」頁用的東西：即時預覽、背景圖片的縮圖格、idle.ini 各項的讀寫。
//! 這一頁改了立刻生效（主視窗和預覽一起變）；按「取消」會還原成開啟設定視窗時的樣子。

use crate::gfx::{argb, mix, G};
use crate::idlecfg;
use crate::lang::tr;
use crate::prefs::zs;
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_UP};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TILES_CLASS: &str = "AmberPlayerPrefsTiles";
const TIMER_THUMB: usize = 1;

// ───────────── idle.ini 各項目前的值 ─────────────

/// 「顯示」開關：檔案裡寫 none 就是不顯示
fn shown(key: &str) -> bool {
    !idlecfg::raw(key).eq_ignore_ascii_case("none")
}

/// 文字或路徑（none＝不顯示，設定畫面的輸入框留空）
fn text_of(key: &str) -> String {
    let v = idlecfg::raw(key);
    if v.eq_ignore_ascii_case("none") {
        String::new()
    } else {
        v
    }
}

/// 設定畫面上「idle:xxx」這一項目前的值
pub fn value(key: &str) -> String {
    let yn = |b: bool| if b { "yes" } else { "no" }.to_string();
    let c = idlecfg::get();
    match key {
        "logo_on" => yn(shown("logo")),
        "title_on" => yn(shown("title")),
        "subtitle_on" => yn(shown("subtitle")),
        "hint_on" => yn(shown("hint")),
        "recent" => yn(idlecfg::get().recent),
        "logo" | "title" | "subtitle" | "hint" => text_of(key),
        // 背景圖：琥珀娘主題有它自己的一格
        "background_image" => text_of(&idlecfg::bg_key()),
        "logo_scale" => c.logo_scale.to_string(),
        "title_size" => c.title_size.to_string(),
        "background_dim" => c.background_dim.to_string(),
        // 顏色：空字串＝跟著主題
        "title_color" | "text_color" | "background" => {
            let v = idlecfg::raw(key);
            if crate::theme::hex(&v).is_some() {
                v
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

// ───────────── 即時預覽 ─────────────

/// 把待機畫面畫成一張小圖（先照一般視窗大小畫，再縮小）
pub unsafe fn draw_preview(di: &DRAWITEMSTRUCT) {
    let pl = crate::skin::pal();
    let (dc, r) = (di.hDC, di.rcItem);
    let d = dpi_of(di.hwndItem);
    FillRect(dc, &r, crate::skin::bg_brush());
    let card = crate::prefs::surface_color();
    let frame = rect(r.left, r.top, r.right - 1, r.bottom - 1);
    if let Some(g) = G::new(dc) {
        g.round_rect(&frame, zs(10, d), argb(card, 255));
        g.round_outline(&frame, zs(10, d), argb(pl.line, 255), 1.0);
    }
    // 16:9 置中
    let pad = zs(10, d);
    let h = (r.bottom - r.top - pad * 2).max(1);
    let w = (h * 16 / 9).min(r.right - r.left - pad * 2).max(1);
    let (x, y) = ((r.left + r.right - w) / 2, r.top + pad);
    // 照 1120×630（100% 時）的視窗畫，文字、圖示的比例才會和真的一樣
    let (vw, vh) = (sc(1120, d), sc(630, d));
    let mdc = CreateCompatibleDC(dc);
    let bmp = CreateCompatibleBitmap(dc, vw, vh);
    let ob = SelectObject(mdc, bmp as _);
    crate::idle::paint(mdc, &rect(0, 0, vw, vh), d);
    SetStretchBltMode(dc, HALFTONE);
    SetBrushOrgEx(dc, 0, 0, null_mut());
    StretchBlt(dc, x, y, w, h, mdc, 0, 0, vw, vh, SRCCOPY);
    SelectObject(mdc, ob);
    DeleteObject(bmp as _);
    DeleteDC(mdc);
    let b = CreateSolidBrush(mix(card, pl.text, 0.25));
    FrameRect(dc, &rect(x - 1, y - 1, x + w + 1, y + h + 1), b);
    DeleteObject(b as _);
}

// ───────────── 背景圖片的縮圖格 ─────────────

#[derive(Clone, Copy, PartialEq)]
enum TileKind {
    /// 不用背景圖
    None,
    /// backgrounds 資料夾裡的圖
    Listed,
    /// 使用者另外選的圖（不在資料夾裡）
    Custom,
    /// 「選擇圖片…」
    Pick,
}

struct Tile {
    kind: TileKind,
    name: String,
    path: String,
    /// 縮圖（BGRX、由上到下）；還沒讀或讀不到是空的
    px: Vec<u32>,
    tried: bool,
}

#[derive(Default)]
struct Tiles {
    items: Vec<Tile>,
    sel: usize,
    /// 縮圖的大小（像素）
    tw: i32,
    th: i32,
}

/// 每一格是一個真正的按鈕（背景圖是選項鈕，「選擇圖片…」是一般按鈕），螢幕閱讀程式讀得到名稱、
/// 知道哪一個被選取。按鈕的編號＝這個基數＋第幾格
const TILE_ID: i32 = 2000;

thread_local! {
    static T: RefCell<Tiles> = RefCell::new(Tiles::default());
}

fn same_path(a: &str, b: &str) -> bool {
    a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"))
}

/// 重新列出可以選的背景（設定值改了、換了圖之後呼叫）；已經做好的縮圖留著用
pub fn reload() {
    let cur = idlecfg::background();
    let mut items = vec![Tile { kind: TileKind::None, name: tr("ic.bg_none"), path: String::new(), px: Vec::new(), tried: true }];
    for (name, path) in idlecfg::bg_list() {
        items.push(Tile { kind: TileKind::Listed, name, path, px: Vec::new(), tried: false });
    }
    let mut sel = 0;
    if let Some(c) = &cur {
        match items.iter().position(|t| t.kind == TileKind::Listed && same_path(&t.path, c)) {
            Some(i) => sel = i,
            None => {
                sel = items.len();
                let name = std::path::Path::new(c).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                items.push(Tile { kind: TileKind::Custom, name, path: c.clone(), px: Vec::new(), tried: false });
            }
        }
    }
    items.push(Tile { kind: TileKind::Pick, name: tr("ic.bg_pick"), path: String::new(), px: Vec::new(), tried: true });
    T.with(|t| {
        let mut t = t.borrow_mut();
        // 同一張圖的縮圖沿用
        for it in items.iter_mut() {
            if let Some(old) = t.items.iter_mut().find(|o| !o.px.is_empty() && same_path(&o.path, &it.path)) {
                it.px = std::mem::take(&mut old.px);
                it.tried = true;
            }
        }
        t.items = items;
        t.sel = sel;
    });
}

/// 目前選的背景圖路徑（空字串＝不用背景圖）
pub fn selected() -> String {
    T.with(|t| {
        let t = t.borrow();
        t.items.get(t.sel).filter(|i| matches!(i.kind, TileKind::Listed | TileKind::Custom)).map(|i| i.path.clone()).unwrap_or_default()
    })
}

struct Lay {
    cell_w: i32,
    img_h: i32,
    name_h: i32,
    gap: i32,
    /// 四周留的邊（焦點框畫在圖的外面一圈）
    margin: i32,
    cols: i32,
}

fn lay(width: i32, d: u32) -> Lay {
    let (cell_w, gap, margin) = (zs(112, d), zs(10, d), zs(4, d));
    Lay { cell_w, img_h: zs(63, d), name_h: zs(22, d), gap, margin, cols: ((width - margin * 2 + gap) / (cell_w + gap)).max(1) }
}

/// 寬 width 時整個縮圖格要多高（先呼叫 reload()）
pub fn height(width: i32, d: u32) -> i32 {
    let l = lay(width, d);
    let n = T.with(|t| t.borrow().items.len()) as i32;
    let rows = (n + l.cols - 1) / l.cols;
    rows * (l.img_h + l.name_h + l.gap) - l.gap + l.margin * 2
}

fn tile_rect(l: &Lay, i: usize) -> RECT {
    let (c, r) = (i as i32 % l.cols, i as i32 / l.cols);
    let (x, y) = (l.margin + c * (l.cell_w + l.gap), l.margin + r * (l.img_h + l.name_h + l.gap));
    rect(x, y, x + l.cell_w, y + l.img_h + l.name_h)
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(TILES_CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(tiles_proc),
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

unsafe fn client_width(h: HWND) -> i32 {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    rc.right
}

unsafe fn tile_index(b: HWND) -> usize {
    (GetDlgCtrlID(b) - TILE_ID).max(0) as usize
}

/// 照現在的清單把每一格的按鈕建出來（視窗大小定了之後呼叫）
unsafe fn build_buttons(h: HWND) {
    let mut c = GetWindow(h, GW_CHILD);
    while !c.is_null() {
        let next = GetWindow(c, GW_HWNDNEXT);
        DestroyWindow(c);
        c = next;
    }
    let l = lay(client_width(h), dpi_of(h));
    let font = GetWindowLongPtrW(h, GWLP_USERDATA) as HFONT;
    let (items, sel): (Vec<(TileKind, String)>, usize) = T.with(|t| {
        let t = t.borrow();
        (t.items.iter().map(|x| (x.kind, x.name.clone())).collect(), t.sel)
    });
    for (i, (kind, name)) in items.iter().enumerate() {
        let pick = *kind == TileKind::Pick;
        let mut style = if pick { BS_PUSHBUTTON } else { BS_RADIOBUTTON } as u32;
        // 背景圖是一組選項鈕（Tab 只停在選取的那一個，方向鍵在組內移動）；「選擇圖片…」自己一組
        if i == 0 || pick {
            style |= WS_GROUP;
        }
        if pick || i == sel {
            style |= WS_TABSTOP;
        }
        let b = create_ctrl(h, "BUTTON", name, style, 0, (TILE_ID + i as i32) as u32, font);
        // 按鈕比圖大一圈：焦點框畫在圖的外面
        let r = tile_rect(&l, i);
        MoveWindow(b, r.left - l.margin, r.top - l.margin, r.right - r.left + l.margin * 2, r.bottom - r.top + l.margin * 2, 0);
        crate::skin::set_painter(b, paint_tile);
        SetWindowSubclass(b, Some(tile_keys), 2, 0);
        if !pick && i == sel {
            SendMessageW(b, BM_SETCHECK, 1, 0);
        }
    }
}

/// 選了第 i 格：一般的圖直接換上；「選擇圖片…」先開檔案對話框
unsafe fn activate(h: HWND, i: usize) {
    let kind = T.with(|t| t.borrow().items.get(i).map(|x| x.kind));
    let Some(kind) = kind else { return };
    if kind == TileKind::Pick {
        let Some(p) = idlecfg::pick_image_file(GetAncestor(h, GA_ROOT), "ic.pick_bg") else { return };
        idlecfg::set(&idlecfg::bg_key(), &idlecfg::portable_path(&p));
        // 多了一格「自訂」，高度可能變：請偏好設定整頁重排
        crate::prefs::idle_rebuild();
        return;
    }
    let n = T.with(|t| {
        let mut t = t.borrow_mut();
        t.sel = i;
        t.items.len()
    });
    // 選項鈕的勾選狀態和 Tab 停駐點跟著換（螢幕閱讀程式靠這個知道選的是哪一個）
    for j in 0..n {
        let b = GetDlgItem(h, TILE_ID + j as i32);
        if b.is_null() || T.with(|t| t.borrow().items.get(j).is_some_and(|x| x.kind == TileKind::Pick)) {
            continue;
        }
        SendMessageW(b, BM_SETCHECK, (j == i) as usize, 0);
        let st = GetWindowLongW(b, GWL_STYLE) as u32;
        SetWindowLongW(b, GWL_STYLE, (if j == i { st | WS_TABSTOP } else { st & !WS_TABSTOP }) as i32);
        InvalidateRect(b, null(), 0);
    }
    // 通知偏好設定（和一般控制項一樣用 WM_COMMAND）
    let id = GetDlgCtrlID(h) as usize;
    SendMessageW(GetParent(h), WM_COMMAND, id, h as LPARAM);
}

/// 圖磚按鈕的鍵盤：方向鍵照畫面上的排列移動（上下是換列），Home／End 到頭尾
unsafe extern "system" fn tile_keys(b: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        WM_GETDLGCODE => DefSubclassProc(b, msg, wp, lp) | DLGC_WANTARROWS as LRESULT,
        WM_KEYDOWN => {
            let parent = GetParent(b);
            let l = lay(client_width(parent), dpi_of(b));
            let n = T.with(|t| t.borrow().items.len()) as i32;
            let f = tile_index(b) as i32;
            let to = match wp as u16 {
                VK_LEFT => f - 1,
                VK_RIGHT => f + 1,
                VK_UP => f - l.cols,
                VK_DOWN => f + l.cols,
                VK_HOME => 0,
                VK_END => n - 1,
                _ => return DefSubclassProc(b, msg, wp, lp),
            };
            if to >= 0 && to < n && to != f {
                let target = GetDlgItem(parent, TILE_ID + to);
                if !target.is_null() {
                    SetFocus(target);
                    // 方向鍵移到圖上就直接換（選項鈕的習慣）；「選擇圖片…」要按空白鍵才開
                    if !T.with(|t| t.borrow().items.get(to as usize).is_some_and(|x| x.kind == TileKind::Pick)) {
                        activate(parent, to as usize);
                    }
                }
            }
            0
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(b, Some(tile_keys), 2);
            DefSubclassProc(b, msg, wp, lp)
        }
        _ => DefSubclassProc(b, msg, wp, lp),
    }
}

/// 放圖磚的容器：自己不接焦點，只負責排按鈕、讀縮圖、把按鈕的動作轉給偏好設定
unsafe extern "system" fn tiles_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            SetTimer(h, TIMER_THUMB, 15, None);
            0
        }
        // 自己的視窗類別不會幫忙記字型：存在視窗的使用者資料裡
        WM_SETFONT => {
            SetWindowLongPtrW(h, GWLP_USERDATA, wp as isize);
            let mut c = GetWindow(h, GW_CHILD);
            while !c.is_null() {
                SendMessageW(c, WM_SETFONT, wp, 1);
                c = GetWindow(c, GW_HWNDNEXT);
            }
            0
        }
        WM_GETFONT => GetWindowLongPtrW(h, GWLP_USERDATA),
        WM_SIZE => {
            build_buttons(h);
            0
        }
        // 一次讀一張縮圖：圖很多、很大時不會卡住整個視窗
        WM_TIMER if wp == TIMER_THUMB => {
            let d = dpi_of(h);
            let l = lay(client_width(h), d);
            let next = T.with(|t| {
                let mut t = t.borrow_mut();
                t.tw = l.cell_w;
                t.th = l.img_h;
                let i = t.items.iter().position(|x| !x.tried)?;
                t.items[i].tried = true;
                Some((i, t.items[i].path.clone()))
            });
            match next {
                Some((i, path)) => {
                    let px = crate::gfx::render_image_cover(&path, l.cell_w, l.img_h, 0).unwrap_or_default();
                    T.with(|t| {
                        if let Some(x) = t.borrow_mut().items.get_mut(i) {
                            if same_path(&x.path, &path) {
                                x.px = px;
                            }
                        }
                    });
                    let b = GetDlgItem(h, TILE_ID + i as i32);
                    if !b.is_null() {
                        InvalidateRect(b, null(), 0);
                    }
                }
                None => {
                    KillTimer(h, TIMER_THUMB);
                }
            }
            0
        }
        // 格子之間的空隙：和卡片同色
        WM_ERASEBKGND => {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let b = CreateSolidBrush(crate::prefs::surface_color());
            FillRect(wp as HDC, &rc, b);
            DeleteObject(b as _);
            1
        }
        // 按了某一格（滑鼠或空白鍵）
        WM_COMMAND => {
            let id = (wp & 0xFFFF) as i32;
            if (wp >> 16) & 0xFFFF == 0 && id >= TILE_ID {
                activate(h, (id - TILE_ID) as usize);
            }
            0
        }
        // 有人把焦點給了容器（例如搜尋跳到這一項）：轉給選取的那一格
        WM_SETFOCUS => {
            let b = GetDlgItem(h, TILE_ID + T.with(|t| t.borrow().sel) as i32);
            if !b.is_null() {
                SetFocus(b);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(h, TIMER_THUMB);
            DefWindowProcW(h, msg, wp, lp)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 畫一格：縮圖（或「無」「選擇圖片…」的圖示）、名稱、選取框、焦點框
unsafe fn paint_tile(b: HWND, hdc: HDC) {
    let pl = crate::skin::pal();
    let d = dpi_of(b);
    let i = tile_index(b);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(b, &mut rc);
    let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w_, ht);
    let ob = SelectObject(dc, bmp as _);
    let card = crate::prefs::surface_color();
    let br = CreateSolidBrush(card);
    FillRect(dc, &rc, br);
    DeleteObject(br as _);
    let l = lay(client_width(GetParent(b)), d);
    let m = l.margin;
    let font = SendMessageW(b, WM_GETFONT, 0, 0) as HFONT;
    let of = SelectObject(dc, font as _);
    SetBkMode(dc, TRANSPARENT as _);
    let focused = GetFocus() == b;
    let hot = crate::skin::button_hot(b);
    let radius = zs(8, d);
    T.with(|t| {
        let mut t = t.borrow_mut();
        let (sel, tw, th) = (t.sel, t.tw, t.th);
        let Some(it) = t.items.get_mut(i) else { return };
        let img = rect(m, m, w_ - m, m + l.img_h);
        let on = i == sel && it.kind != TileKind::Pick;
        if let Some(g) = G::new(dc) {
            let drawn = !it.px.is_empty() && tw == l.cell_w && th == l.img_h && g.round_texture(&img, radius, it.px.as_mut_ptr(), tw, th, -img.left, -img.top);
            if !drawn {
                g.round_rect(&img, radius, argb(mix(card, pl.text, if hot { 0.12 } else { 0.07 }), 255));
                let (cx, cy, a) = ((img.left + img.right) / 2, (img.top + img.bottom) / 2, zs(9, d));
                let c = argb(pl.dim, 255);
                let wd = 1.6 * d as f32 / 96.0;
                match it.kind {
                    // 「無」：一個圈加一條斜線
                    TileKind::None => {
                        g.ring(cx, cy, a, c, wd);
                        g.line(cx - a * 7 / 10, cy + a * 7 / 10, cx + a * 7 / 10, cy - a * 7 / 10, c, wd);
                    }
                    // 「選擇圖片…」：加號
                    TileKind::Pick => {
                        g.line(cx - a, cy, cx + a, cy, c, wd);
                        g.line(cx, cy - a, cx, cy + a, c, wd);
                    }
                    _ => {}
                }
            }
            let edge = rect(img.left, img.top, img.right - 1, img.bottom - 1);
            if on {
                g.round_outline(&rect(edge.left + 1, edge.top + 1, edge.right - 1, edge.bottom - 1), radius, argb(pl.accent, 255), 2.5 * d as f32 / 96.0);
            } else {
                g.round_outline(&edge, radius, argb(mix(card, pl.text, if hot { 0.45 } else { 0.18 }), 255), 1.0);
            }
            if focused {
                let o = zs(3, d).min(m);
                g.round_outline(&rect(edge.left - o, edge.top - o, edge.right + o, edge.bottom + o), radius + o, argb(pl.text, 200), 1.0);
            }
        }
        SetTextColor(dc, if on { pl.text } else { mix(pl.dim, pl.text, 0.3) });
        let name: Vec<u16> = it.name.encode_utf16().collect();
        let mut tr_ = rect(m, img.bottom + zs(2, d), w_ - m, ht - m);
        if !name.is_empty() {
            DrawTextW(dc, name.as_ptr(), name.len() as i32, &mut tr_, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
    });
    BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, ob);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

/// 偏好設定視窗關掉時釋放縮圖
pub fn forget() {
    T.with(|t| *t.borrow_mut() = Tiles::default());
}
