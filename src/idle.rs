//! 待機畫面（沒有播放時顯示在影片區）。
//! 依主題有不同風格：IINA（左邊動作、右邊最近播放）、PotPlayer（左側工具列＋中央播放圖示）、
//! Windows 媒體播放器（左側導覽＋最近媒體方塊）、KMPlayer（漸層＋大標誌）、GOM（圓形播放鈕）、
//! YouTube（上方搜尋列＋影片卡片）、ACG（磨砂卡片，右邊留給背景圖）；視窗太小或主題設定 idle=logo 時只顯示標誌。

use crate::app::{self, hvideo, mpv};
use crate::festival::{self, Style};
use crate::gfx::{argb, mix, G};
use crate::lang::tr;
use crate::theme;
use crate::util::*;
use std::cell::Cell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const RECENT_SHOWN: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Item {
    Open,
    Url,
    Dlna,
    Resume,
    Recent(usize),
    /// 中央的播放圖示（開啟檔案）
    Logo,
    Menu,
    Settings,
    Audio,
    Sub,
    Playlist,
    Folder,
    Home,
    /// 最近播放標題旁的「清除」小字
    ClearRecent,
    /// 琥珀娘主題：站在右邊的看板娘（點了換穿搭、說一句話）
    Girl,
}

thread_local! {
    /// 待機畫面用的字型（標題, 內文, 小字, 圖示），依 DPI 和主題字型快取
    static FONTS: Cell<([HFONT; 4], u32, u8)> = const { Cell::new(([null_mut(); 4], 0, 255)) };
    static ICON: Cell<(HICON, i32)> = const { Cell::new((null_mut(), 0)) };
    static HOVER: Cell<Option<Item>> = const { Cell::new(None) };
    static PRESS: Cell<Option<Item>> = const { Cell::new(None) };
    /// 只有圖示的項目的提示（提示視窗, 目前項目）
    static TIP: Cell<(HWND, Option<Item>)> = const { Cell::new((null_mut(), None)) };
    static TRACKING: Cell<bool> = const { Cell::new(false) };
}

struct Lay {
    style: u8,
    /// 側邊欄／上方列（POT、WMP、YT）
    side: RECT,
    welcome: bool,
    icon: RECT,
    title: RECT,
    sub: RECT,
    hint: RECT,
    card: RECT,
    card_title: RECT,
    items: Vec<(Item, RECT)>,
    /// 琥珀娘站的位置（沒有＝空矩形）和她頭上對話框的位置
    girl: RECT,
    bubble: RECT,
}

const Z0: RECT = RECT { left: 0, top: 0, right: 0, bottom: 0 };

/// ACG：視窗大（最大化、全螢幕）時整頁跟著放大，不然字小、下面又空一大片
fn page_dpi(rc: &RECT, dpi: u32) -> u32 {
    if theme::cur().idle != theme::IDLE_ACG {
        return dpi;
    }
    let k = (rc.right as f32 / sc(1280, dpi) as f32).min(rc.bottom as f32 / sc(760, dpi) as f32).clamp(1.0, 1.3);
    // 每 10% 一級，拉視窗時不用一直重建字型
    (dpi as f32 * (k * 10.0).floor() / 10.0) as u32
}

/// 待機畫面要列出來的最近播放：偏好設定關掉「顯示最近播放」時是空的（紀錄本身還在，右鍵選單看得到）
fn shown_recent() -> Vec<(String, String)> {
    if crate::idlecfg::get().recent {
        crate::recent::list()
    } else {
        Vec::new()
    }
}

/// 清單是空的時候那一行字：真的沒有紀錄，或是設定成不顯示
fn no_recent_key() -> &'static str {
    if crate::idlecfg::get().recent {
        "idle.no_recent"
    } else {
        "idle.recent_hidden"
    }
}

fn layout(rc: &RECT, dpi: u32, recent: usize) -> Lay {
    // 控制列懸浮時會蓋住下面一條，項目都排在它上面
    let full = rc.bottom;
    let rc = &rect(rc.left, rc.top, rc.right, (rc.bottom - app::overlay_reserve()).max(rc.top + 1));
    let mut l = layout_in(rc, dpi, recent);
    if matches!(l.style, theme::IDLE_MODERNX | theme::IDLE_WMP) && l.side.right > 0 {
        // 貼邊的側欄底色還是畫到最下面
        l.side.bottom = full;
    }
    l
}

fn layout_in(rc: &RECT, dpi: u32, recent: usize) -> Lay {
    let th = theme::cur();
    if th.idle >= theme::IDLE_POT {
        if let Some(l) = layout_style(rc, dpi, recent, th.idle) {
            return l;
        }
    }
    let s = |v: i32| sc(v, dpi);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let welcome = th.welcome && w >= s(620) && h >= s(330);
    let mut items = Vec::new();
    if !welcome {
        let icon_sz = s(96).min(h / 3).max(s(32));
        let cx = w / 2;
        let top = (h - icon_sz - s(90)) / 2;
        let icon = rect(cx - icon_sz / 2, top, cx + icon_sz / 2, top + icon_sz);
        let title = rect(0, icon.bottom + s(10), w, icon.bottom + s(46));
        let sub = rect(0, title.bottom, w, title.bottom + s(24));
        let hint = rect(0, sub.bottom + s(6), w, sub.bottom + s(30));
        let z = rect(0, 0, 0, 0);
        return Lay { style: theme::IDLE_LOGO, side: z, welcome, icon, title, sub, hint, card: z, card_title: z, items, girl: Z0, bubble: Z0 };
    }
    let total_w = s(860).min(w - s(48));
    let total_h = s(400).min(h - s(40));
    let x0 = (w - total_w) / 2;
    let y0 = (h - total_h) / 2;
    let left_w = s(280);
    let lx = x0;
    let icon_sz = s(88);
    let icon = rect(lx + (left_w - icon_sz) / 2, y0 + s(4), lx + (left_w + icon_sz) / 2, y0 + s(4) + icon_sz);
    let title = rect(lx, icon.bottom + s(8), lx + left_w, icon.bottom + s(44));
    let sub = rect(lx, title.bottom, lx + left_w, title.bottom + s(22));
    let mut by = sub.bottom + s(16);
    let bh = s(36);
    let mut acts = vec![Item::Open, Item::Url, Item::Dlna];
    if recent > 0 {
        acts.insert(0, Item::Resume);
    }
    for it in acts {
        if by + bh > y0 + total_h {
            break;
        }
        items.push((it, rect(lx + s(20), by, lx + left_w - s(20), by + bh)));
        by += bh + s(8);
    }
    let card = rect(lx + left_w + s(28), y0, x0 + total_w, y0 + total_h);
    let card_title = rect(card.left + s(18), card.top + s(10), card.right - s(18), card.top + s(44));
    let row = s(40);
    let mut ry = card_title.bottom + s(2);
    for i in 0..recent.min(RECENT_SHOWN) {
        if ry + row > card.bottom - s(8) {
            break;
        }
        items.push((Item::Recent(i), rect(card.left + s(8), ry, card.right - s(8), ry + row)));
        ry += row;
    }
    if recent > 0 {
        items.push((Item::ClearRecent, clear_rect(&card_title, dpi)));
    }
    let hint = rect(card.left, card.bottom - s(30), card.right, card.bottom - s(6));
    Lay { style: theme::IDLE_IINA, side: rect(0, 0, 0, 0), welcome, icon, title, sub, hint, card, card_title, items, girl: Z0, bubble: Z0 }
}


/// Modern X 左側工具列的項目（第 3、6 個後面有分隔線）
const SIDE_ITEMS: &[Item] = &[Item::Open, Item::Menu, Item::Settings, Item::Audio, Item::Sub, Item::Playlist, Item::Url, Item::Dlna];

/// 各主題風格的版面
fn layout_style(rc: &RECT, dpi: u32, recent: usize, style: u8) -> Option<Lay> {
    let s = |v: i32| sc(v, dpi);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    let z = rect(0, 0, 0, 0);
    let mut items = Vec::new();
    match style {
        theme::IDLE_MODERNX if w >= s(360) && h >= s(300) => {
            // Modern X：左側直排工具列＋中央三角形（工具列已經停靠在左邊時就不再畫一份）
            let side = if crate::side::docked() || !crate::side::wanted() { rect(0, 0, 0, h) } else { rect(0, 0, s(70), h) };
            let mut y = s(10);
            for (i, it) in SIDE_ITEMS.iter().enumerate().filter(|_| side.right > 0) {
                if i == 3 || i == 6 {
                    y += s(14);
                }
                if y + s(52) > h {
                    break;
                }
                items.push((*it, rect(s(8), y, s(62), y + s(52))));
                y += s(56);
            }
            let cx = side.right + (w - side.right) / 2;
            let cy = h / 2 - s(30);
            let icon = rect(cx - s(40), cy - s(52), cx + s(44), cy + s(52));
            items.push((Item::Logo, icon));
            let title = rect(side.right, icon.bottom + s(12), w, icon.bottom + s(56));
            let hint = rect(side.right, title.bottom, w, title.bottom + s(26));
            Some(Lay { style, side, welcome: true, icon, title, sub: z, hint, card: z, card_title: z, items, girl: Z0, bubble: Z0 })
        }
        theme::IDLE_ACG if w >= s(420) && h >= s(300) => {
            // ACG：左側磨砂工具列、上方標題與網址列、下方最近播放卡片；寬的時候右邊留給背景圖
            // 外圍留白不跟著放大，才會和控制列左右對齊
            let m = sc(10, dpi_of(hvideo()));
            let side = if crate::side::docked() || !crate::side::wanted() { z } else { rect(m, m, m + s(56), h - m) };
            let mut y = side.top + s(8);
            for (i, it) in SIDE_ITEMS.iter().enumerate().filter(|_| side.right > 0) {
                if i == 3 || i == 6 {
                    y += s(12);
                }
                if y + s(44) > side.bottom {
                    break;
                }
                items.push((*it, rect(side.left + s(6), y, side.right - s(6), y + s(44))));
                y += s(46);
            }
            let x0 = if side.right > 0 { side.right + s(12) } else if crate::side::docked() { s(8) } else { m };
            let full = w - m - x0;
            // 有背景圖才在右邊留位置給它；沒有的話卡片拉滿，不然右邊空一大片
            let girl_on = crate::mascot::main_wanted();
            let scene_on = !girl_on && crate::mascot::scene_wanted();
            let cw = if full >= s(820) && (crate::glass::has_picture() || girl_on) { (full * 64 / 100).max(s(600)).min(s(980)) } else { full };
            // 標題列：圖示、名稱、版本、網址框
            let head = rect(x0, m, x0 + cw, m + s(52));
            let icon = rect(head.left + s(12), head.top + s(8), head.left + s(48), head.top + s(44));
            let sw = (cw * 42 / 100).clamp(s(150), s(320));
            items.push((Item::Url, rect(head.right - s(10) - sw, head.top + s(9), head.right - s(10), head.bottom - s(9))));
            let tx1 = head.right - sw - s(20);
            let title = rect(icon.right + s(10), head.top + s(6), tx1, head.top + s(30));
            let sub = rect(title.left, title.bottom - s(1), tx1, head.bottom - s(6));
            let mut card = rect(x0, head.bottom + m, x0 + cw, h - s(4));
            // 動作按鈕
            let mut acts = vec![Item::Open, Item::Folder, Item::Dlna];
            if recent > 0 {
                acts.insert(0, Item::Resume);
            }
            let n = acts.len() as i32;
            let bw = ((cw - s(28) - (n - 1) * s(8)) / n).min(s(168));
            let mut bx = card.left + s(14);
            for it in acts {
                items.push((it, rect(bx, card.top + s(14), bx + bw, card.top + s(48))));
                bx += bw + s(8);
            }
            let card_title = rect(card.left + s(18), card.top + s(54), card.right - s(18), card.top + s(80));
            let mut ry = card_title.bottom + s(2);
            // 夠寬就排兩欄（先左右、再往下，最新的在最上面）
            let cols = if cw >= s(700) { 2 } else { 1 };
            let colw = (cw - s(16) - (cols - 1) * s(8)) / cols;
            // 有多的高度先把列拉高一點，還有剩就讓卡片貼合內容，露出背景
            let foot = s(34);
            let rows = (recent as i32 + cols - 1) / cols;
            let avail = (card.bottom - foot - ry).max(0);
            let row = (avail / rows.max(1)).clamp(s(48), s(60));
            let fit = ry + if rows == 0 { s(110) } else { row * rows.min(avail / row) } + foot;
            if card.bottom - fit > s(80) {
                card.bottom = fit;
            }
            let hint = rect(card.left + s(14), card.bottom - s(28), card.right - s(14), card.bottom - s(6));
            for i in 0..recent {
                if ry + row > hint.top {
                    break;
                }
                let c = i as i32 % cols;
                let x = card.left + s(8) + c * (colw + s(8));
                items.push((Item::Recent(i), rect(x, ry, x + colw, ry + row)));
                if c == cols - 1 {
                    ry += row;
                }
            }
            if recent > 0 {
                items.push((Item::ClearRecent, clear_rect(&card_title, dpi)));
            }
            // 琥珀娘主題（或主題自己帶的人物）：她站在卡片右邊空出來的那一塊，頭上留一條給對話框；視窗太窄沒有空位就不出現
            let (mut girl, mut bubble) = (Z0, Z0);
            if girl_on && cw < full {
                let (rx0, rx1) = (x0 + cw + m, w - m);
                let say_h = s(56);
                if let Some(r) = crate::mascot::main_box(rx0, m + say_h + s(6), rx1, h, dpi) {
                    girl = r;
                    bubble = rect(rx0, m, rx1, m + say_h);
                    items.push((Item::Girl, r));
                }
            } else if scene_on && cw < full {
                // 人物畫在背景圖裡、有好幾個場景的主題：右邊整塊都可以點來換場景
                let (rx0, rx1) = (x0 + cw + m, w - m);
                let say_h = s(56);
                let r = rect(rx0, m + say_h + s(6), rx1, h);
                if r.right - r.left >= s(90) && r.bottom - r.top >= s(160) {
                    bubble = rect(rx0, m, rx1, m + say_h);
                    items.push((Item::Girl, r));
                }
            }
            Some(Lay { style, side, welcome: true, icon, title, sub, hint, card, card_title, items, girl, bubble })
        }
        theme::IDLE_POT if w >= s(240) && h >= s(220) => {
            // PotPlayer：中央灰色大圓＋播放三角形，下方程式名稱
            let d = s(140).min(h * 2 / 5).max(s(60));
            let cx = w / 2;
            let cy = h / 2 - s(24);
            let icon = rect(cx - d / 2, cy - d / 2, cx + d / 2, cy + d / 2);
            items.push((Item::Logo, icon));
            let title = rect(0, icon.bottom + s(14), w, icon.bottom + s(70));
            let hint = rect(0, title.bottom + s(4), w, title.bottom + s(30));
            Some(Lay { style, side: z, welcome: true, icon, title, sub: z, hint, card: z, card_title: z, items, girl: Z0, bubble: Z0 })
        }
        theme::IDLE_WMP if w >= s(620) && h >= s(360) => {
            // 左側導覽（首頁、開啟…）＋右邊「最近的媒體」方塊
            let side = rect(0, 0, s(230), h);
            let mut y = s(64);
            for it in [Item::Home, Item::Open, Item::Folder, Item::Url, Item::Dlna, Item::Playlist] {
                items.push((it, rect(s(8), y, side.right - s(8), y + s(40))));
                y += s(44);
            }
            let x0 = side.right + s(36);
            let title = rect(x0, s(24), w - s(24), s(70));
            let card_title = rect(x0, s(84), w - s(24), s(112));
            let (tw, th_) = (s(196), s(168));
            let cols = ((w - x0 - s(24)) / (tw + s(16))).max(1);
            let rows = ((h - s(124) - s(20)) / (th_ + s(16))).max(0);
            for i in 0..recent.min((cols * rows) as usize).min(24) {
                let (c, r) = (i as i32 % cols, i as i32 / cols);
                let x = x0 + c * (tw + s(16));
                let y = s(124) + r * (th_ + s(16));
                items.push((Item::Recent(i), rect(x, y, x + tw, y + th_)));
            }
            if recent == 0 {
                items.push((Item::Logo, rect(x0, s(130), x0 + s(180), s(170))));
            } else {
                items.push((Item::ClearRecent, clear_rect(&card_title, dpi)));
            }
            let icon = rect(s(16), s(16), s(48), s(48));
            Some(Lay { style, side, welcome: true, icon, title, sub: z, hint: z, card: z, card_title, items, girl: Z0, bubble: Z0 })
        }
        theme::IDLE_YT | theme::IDLE_BILI if w >= s(560) && h >= s(320) => {
            // 上方列（標誌、網址框、按鈕）＋影片卡片
            let side = rect(0, 0, w, s(56));
            let icon = rect(s(16), s(16), s(48), s(40));
            let sw = (w - s(420)).clamp(s(200), s(600));
            let search = rect((w - sw) / 2, s(10), (w + sw) / 2, s(46));
            items.push((Item::Url, search));
            items.push((Item::Open, rect(w - s(100), s(8), w - s(60), s(48))));
            items.push((Item::Settings, rect(w - s(54), s(8), w - s(14), s(48))));
            let card_title = rect(s(24), s(66), w - s(24), s(96));
            let cw = s(220);
            let cols = ((w - s(48) + s(16)) / (cw + s(16))).max(1);
            let cw = (w - s(48) - (cols - 1) * s(16)) / cols;
            let ch = cw * 9 / 16 + s(66);
            let rows = ((h - s(104)) / (ch + s(12))).max(0);
            for i in 0..recent.min((cols * rows) as usize).min(24) {
                let (c, r) = (i as i32 % cols, i as i32 / cols);
                let x = s(24) + c * (cw + s(16));
                let y = s(104) + r * (ch + s(12));
                items.push((Item::Recent(i), rect(x, y, x + cw, y + ch)));
            }
            if recent > 0 {
                items.push((Item::ClearRecent, clear_rect(&card_title, dpi)));
            }
            let hint = rect(0, s(104), w, h);
            Some(Lay { style, side, welcome: true, icon, title: z, sub: z, hint, card: z, card_title, items, girl: Z0, bubble: Z0 })
        }
        theme::IDLE_KMP | theme::IDLE_GOM if w >= s(420) && h >= s(300) => {
            let cx = w / 2;
            let cy = h / 2 - s(50);
            let icon = if style == theme::IDLE_GOM { rect(cx - s(48), cy - s(48), cx + s(48), cy + s(48)) } else { rect(cx - s(200), cy - s(40), cx + s(200), cy + s(40)) };
            if style == theme::IDLE_GOM {
                items.push((Item::Logo, icon));
            }
            let title = rect(0, icon.bottom + s(10), w, icon.bottom + s(50));
            let sub = rect(0, title.bottom, w, title.bottom + s(24));
            let by = sub.bottom + s(18);
            let acts = if recent > 0 { vec![Item::Resume, Item::Open, Item::Url, Item::Dlna] } else { vec![Item::Open, Item::Url, Item::Dlna] };
            let bw = s(150).min((w - s(40)) / acts.len() as i32 - s(10));
            let total = acts.len() as i32 * (bw + s(10)) - s(10);
            let mut x = cx - total / 2;
            for it in acts {
                items.push((it, rect(x, by, x + bw, by + s(38))));
                x += bw + s(10);
            }
            let hint = rect(0, by + s(52), w, by + s(76));
            Some(Lay { style, side: z, welcome: true, icon, title, sub, hint, card: z, card_title: z, items, girl: Z0, bubble: Z0 })
        }
        _ => None,
    }
}

fn client() -> RECT {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(hvideo(), &mut rc) };
    rc
}

unsafe fn text(dc: HDC, s: &str, r: &RECT, c: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    let t: Vec<u16> = s.encode_utf16().collect();
    let mut rc = *r;
    SetTextColor(dc, c);
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, fmt | DT_NOPREFIX);
    }
}

fn label(it: Item, recent: &[(String, String)]) -> (String, String) {
    match it {
        Item::Open => ("\u{E8E5}".into(), format!("{}\tCtrl+O", tr("idle.open"))),
        Item::Url => ("\u{E774}".into(), format!("{}\tCtrl+U", tr("idle.url"))),
        Item::Dlna => ("\u{E968}".into(), tr("idle.dlna")),
        Item::ClearRecent => (String::new(), tr("idle.clear_recent")),
        Item::Resume => ("\u{E768}".into(), join_label(&tr("idle.resume"), recent.first().map(|(_, n)| n.as_str()).unwrap_or(""))),
        Item::Recent(i) => recent.get(i).map(|(p, n)| (n.clone(), p.clone())).unwrap_or_default(),
        Item::Logo => ("\u{E768}".into(), tr("idle.open")),
        Item::Girl => (String::new(), tr("mascot.name")),
        Item::Menu => ("\u{E700}".into(), tr("idle.menu")),
        Item::Settings => ("\u{E713}".into(), tr("idle.settings")),
        Item::Audio => ("\u{E8D6}".into(), tr("idle.audio")),
        Item::Sub => ("\u{E7F0}".into(), tr("idle.sub")),
        Item::Playlist => ("\u{E8FD}".into(), tr("idle.playlist")),
        Item::Folder => ("\u{E8B7}".into(), tr("idle.folder")),
        Item::Home => ("\u{E80F}".into(), tr("idle.home")),
    }
}

/// 有自訂 LOGO 時畫出來（隱藏時什麼都不畫），回傳 true＝已處理，不用畫內建圖案
fn draw_custom_logo(g: Option<&G>, r: &RECT) -> bool {
    let c = crate::idlecfg::get();
    match c.logo {
        None => false,
        Some(p) if p.is_empty() => true,
        // 圖片讀不到就畫回內建圖案
        Some(p) => g.is_some_and(|g| g.image_fit(&p, &scaled(r, c.logo_scale))),
    }
}

/// 以中心縮放矩形（%）
fn scaled(r: &RECT, pct: i32) -> RECT {
    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let (hw, hh) = ((r.right - r.left) * pct / 200, (r.bottom - r.top) * pct / 200);
    rect(cx - hw, cy - hh, cx + hw, cy + hh)
}

/// 標題：自訂文字、顏色、字級（字級另外建字型）
unsafe fn draw_title(dc: HDC, font: HFONT, r: &RECT, color: COLORREF, flags: u32) {
    let c = crate::idlecfg::get();
    let t = crate::idlecfg::title();
    if t.is_empty() {
        return;
    }
    let color = c.title_color.unwrap_or(color);
    if c.title_size == 100 {
        let old = SelectObject(dc, font as _);
        text(dc, &t, r, color, flags);
        SelectObject(dc, old);
        return;
    }
    let mut lf: LOGFONTW = std::mem::zeroed();
    GetObjectW(font as _, std::mem::size_of::<LOGFONTW>() as i32, &mut lf as *mut _ as *mut _);
    lf.lfHeight = lf.lfHeight * c.title_size / 100;
    let f = CreateFontIndirectW(&lf);
    let old = SelectObject(dc, f as _);
    // 字變大時文字區也往上下擴大
    let extra = ((r.bottom - r.top) * (c.title_size - 100) / 200).max(0);
    let rr = rect(r.left, r.top - extra, r.right, r.bottom + extra / 2);
    text(dc, &t, &rr, color, flags);
    SelectObject(dc, old);
    DeleteObject(f as _);
}

/// 背景：自訂背景圖（填滿＋變暗）
unsafe fn draw_background(g: Option<&G>, rc: &RECT, bg: COLORREF) {
    if theme::cur().glass {
        return;
    }
    let c = crate::idlecfg::get();
    if let (Some(p), Some(g)) = (crate::idlecfg::background(), g) {
        if g.image_cover(&p, rc) && c.background_dim > 0 {
            g.fill_rect(rc, argb(bg, (c.background_dim * 255 / 100) as u8));
        }
    }
}

// ── 啟動時先把字準備好 ────────────────────────────────────────────────────────
// 實測（使用者的電腦，ACG 磨砂版面、最近播放 20 筆）：第一次畫待機畫面，文字那一段隔幾分鐘沒開就要
// 0.5～0.6 秒，剛開過只要 0.08 秒。差別在 Windows 手上有沒有這些字型、這些字的點陣（一段時間沒用就會丟掉）。
// 所以程式一開始、還在載入播放核心的時候，就在背景用一樣的字型把一樣的字畫一次（畫在記憶體裡，看不到），
// 等真的要畫待機畫面時 Windows 手上已經有了。畫錯大小（視窗大小估得不準）只是白做，不影響畫面。
// 實測加了以後文字那一段 0.6 → 0.3 秒（Windows 的字型引擎一次只做一件事，背景先做掉多少就省多少）。
// 試過「字還沒好就先顯示沒有字的版面」：沒有比較快，控制列、播放清單的字一樣卡在字型引擎上等，所以沒有採用。

/// 一組要先準備的字：（字級, 字型名稱, 要畫的文字）
type WarmSet = (i32, String, Vec<String>);

/// 待機畫面會用到的字，依字型分組。recent：（路徑, 名稱）
fn warm_sets(face: &str, icon_face: &str, recent: &[(String, String)], labels: &[String], title: &str, small: &[String]) -> Vec<WarmSet> {
    let names: Vec<String> = recent.iter().map(|(_, n)| n.clone()).chain(labels.iter().cloned()).collect();
    let paths: Vec<String> = recent.iter().map(|(p, _)| folder_of(p)).chain(small.iter().cloned()).collect();
    // 圖示字型的字：待機畫面各種風格用到的那些
    let icons: Vec<String> = vec!["\u{E8E5}\u{E774}\u{E968}\u{E768}\u{E8D6}\u{E8B2}\u{E700}\u{E713}\u{E7F0}\u{E8FD}\u{E8B7}\u{E80F}\u{E714}".to_string()];
    vec![
        (14, face.to_string(), names),
        (12, face.to_string(), paths),
        (20, face.to_string(), vec![title.to_string()]),
        (28, face.to_string(), vec![title.to_string()]),
        (16, icon_face.to_string(), icons.clone()),
        (24, icon_face.to_string(), icons),
    ]
}

/// 還沒有視窗時，估計待機畫面的大小和 DPI：用上次記住的視窗位置
fn warm_guess() -> (RECT, u32) {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForSystem, MDT_EFFECTIVE_DPI};
    let c = crate::appcfg::get();
    let v: Vec<i32> = c.window.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    unsafe {
        let sys = GetDpiForSystem();
        if v.len() < 5 || v[2] < 200 || v[3] < 150 {
            // 第一次執行：預設大小
            return (rect(0, 0, sc(960, sys), sc(600, sys)), sys);
        }
        let win = rect(v[0], v[1], v[0] + v[2], v[1] + v[3]);
        let mon = MonitorFromRect(&win, MONITOR_DEFAULTTOPRIMARY);
        let (mut dx, mut dy) = (0u32, 0u32);
        let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) == 0 && dx > 0 { dx } else { sys };
        let (mut w, mut h) = (v[2], v[3]);
        if v[4] == 1 {
            // 最大化：整個工作區
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(mon, &mut mi) != 0 {
                (w, h) = (mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top);
            }
        }
        // 扣掉播放清單和標題列（大概就好：只有剛好在放大級距邊緣時才會估錯）
        if c.playlist {
            w -= sc(c.playlist_width, dpi);
        }
        (rect(0, 0, w.max(1), (h - sc(40, dpi)).max(1)), dpi)
    }
}

/// 啟動時呼叫一次（介面語言、字型、主題都設定好之後）
pub fn prewarm() {
    if !crate::appcfg::ext_on("prewarm_text", true) {
        return;
    }
    let th = crate::idlecfg::themed();
    let (rc, dpi) = warm_guess();
    let dpi = page_dpi(&rc, dpi);
    let recent = shown_recent();
    let labels: Vec<String> = ["idle.open", "idle.url", "idle.dlna", "idle.dlna_short", "idle.resume_short", "idle.recent", "idle.clear_recent", "idle.folder", "idle.no_recent", "idle.recent_hidden"].iter().map(|k| tr(k)).collect();
    let small = vec![crate::idlecfg::hint(&tr("idle.drop_hint")), format!("v{} · mpv 0123456789.-", env!("CARGO_PKG_VERSION"))];
    let sets = warm_sets(theme::font_face(&th), crate::bar::icon_font(), &recent, &labels, &crate::idlecfg::title(), &small);
    // 字多的那兩組各自一條執行緒，其餘的合在一條
    let mut groups: Vec<Vec<WarmSet>> = vec![Vec::new(), Vec::new(), Vec::new()];
    for (i, set) in sets.into_iter().enumerate() {
        groups[i.min(2)].push(set);
    }
    for g in groups {
        let _ = std::thread::Builder::new().name("prewarm".into()).spawn(move || unsafe { warm_draw(&g, dpi) });
    }
}

/// 把字畫在記憶體的點陣圖上（看不到）。字型用和待機畫面一樣的方式建立，Windows 才會當成同一個
unsafe fn warm_draw(sets: &[WarmSet], dpi: u32) {
    const W: i32 = 4096;
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    let bmp = CreateCompatibleBitmap(screen, W, 96);
    ReleaseDC(null_mut(), screen);
    if dc.is_null() || bmp.is_null() {
        return;
    }
    let old_bmp = SelectObject(dc, bmp as _);
    SetBkMode(dc, TRANSPARENT as _);
    for (px, face, texts) in sets {
        let f = make_font(*px, dpi, face);
        if f.is_null() {
            continue;
        }
        let old = SelectObject(dc, f as _);
        for t in texts {
            text(dc, t, &rect(0, 0, W, 96), 0xFFFFFF, DT_LEFT | DT_SINGLELINE);
        }
        SelectObject(dc, old);
        DeleteObject(f as _);
    }
    SelectObject(dc, old_bmp);
    DeleteObject(bmp as _);
    DeleteDC(dc);
}

/// 在 dc 上畫待機畫面（dc 為影片區的記憶體 DC）
pub unsafe fn paint(dc: HDC, rc: &RECT, dpi: u32) {
    crate::app::step("idle_paint");
    let th = crate::idlecfg::themed();
    let s = |v: i32| sc(v, dpi);
    let b = CreateSolidBrush(th.idle_bg);
    FillRect(dc, rc, b);
    DeleteObject(b as _);
    crate::app::step("idle_recent");
    let recent = shown_recent();
    crate::app::step("idle_layout");
    let dpi = page_dpi(rc, dpi);
    let l = layout(rc, dpi, recent.len());
    crate::app::step("idle_canvas");
    if th.glass {
        crate::glass::backdrop(dc, hvideo(), rc);
    }
    crate::app::step("idle_gdip");
    let g = G::new(dc);
    draw_background(g.as_ref(), rc, th.idle_bg);
    crate::app::step("idle_fonts");
    let [f_title, f_text, f_small, f_icon] = fonts(dpi, &th);
    SetBkMode(dc, TRANSPARENT as _);
    if l.style >= theme::IDLE_POT {
        crate::app::step("idle_style");
        paint_style(dc, rc, dpi, &l, &recent, g.as_ref());
        crate::app::step("idle_done");
        return;
    }

    // 程式圖示（快取）
    let isz = l.icon.right - l.icon.left;
    let hicon = ICON.with(|c| {
        let (h, s) = c.get();
        if s == isz && !h.is_null() {
            return h;
        }
        if !h.is_null() {
            DestroyIcon(h);
        }
        let n = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as _, IMAGE_ICON, isz, isz, LR_DEFAULTCOLOR) as HICON;
        c.set((n, isz));
        n
    });
    if !draw_custom_logo(g.as_ref(), &l.icon) && !festival::logo(g.as_ref(), &l.icon, Style::Icon) && !hicon.is_null() {
        DrawIconEx(dc, l.icon.left, l.icon.top, hicon, isz, isz, 0, null_mut(), DI_NORMAL);
    }
    let old = SelectObject(dc, f_title as _);
    draw_title(dc, f_title, &l.title, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, f_small as _);
    let ver = mpv_version();
    text(dc, &crate::idlecfg::subtitle(&format!("v{}　{}", env!("CARGO_PKG_VERSION"), ver), &ver), &l.sub, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

    let hover = HOVER.with(|h| h.get());
    if !l.welcome {
        SelectObject(dc, f_text as _);
        text(dc, &crate::idlecfg::hint(&tr("app.idle")), &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    } else {
        let rad = s(th.radius.max(4));
        // 右側最近播放卡片
        match &g {
            g if th.glass => crate::glass::card(dc, g.as_ref(), hvideo(), &l.card, rad),
            Some(g) => g.round_rect(&l.card, rad, argb(th.idle_card, 255)),
            None => {
                let b = CreateSolidBrush(th.idle_card);
                FillRect(dc, &l.card, b);
                DeleteObject(b as _);
            }
        }
        SelectObject(dc, f_text as _);
        text(dc, &tr("idle.recent"), &l.card_title, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        if recent.is_empty() {
            let mut r = l.card;
            r.top = l.card_title.bottom;
            r.bottom -= s(30);
            text(dc, &tr(no_recent_key()), &r, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        }
        SelectObject(dc, f_small as _);
        text(dc, &crate::idlecfg::hint(&tr("idle.drop_hint")), &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);

        for (it, r) in &l.items {
            if *it == Item::ClearRecent {
                draw_clear(dc, r, hover == Some(*it), fonts(dpi, &theme::cur())[2]);
                continue;
            }
            let on = hover == Some(*it);
            let (a, b) = label(*it, &recent);
            match it {
                Item::Recent(_) => {
                    if on {
                        let c = mix(th.idle_card, th.idle_text, 0.08);
                        match &g {
                            Some(g) => g.round_rect(r, rad.min(s(8)), argb(c, 255)),
                            None => {
                                let br = CreateSolidBrush(c);
                                FillRect(dc, r, br);
                                DeleteObject(br as _);
                            }
                        }
                    }
                    let pad = s(12);
                    let top = rect(r.left + pad, r.top + s(3), r.right - pad, r.top + s(22));
                    let bot = rect(r.left + pad, r.top + s(21), r.right - pad, r.bottom - s(2));
                    SelectObject(dc, f_text as _);
                    text(dc, &a, &top, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                    SelectObject(dc, f_small as _);
                    let dir = if b.contains("://") {
                        crate::live::mask(&b)
                    } else {
                        std::path::Path::new(&b).parent().map(|p| p.display().to_string()).unwrap_or_default()
                    };
                    text(dc, &dir, &bot, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS);
                }
                _ => {
                    let primary = *it == Item::Resume;
                    let bg = if primary {
                        th.accent
                    } else if on {
                        mix(th.idle_card, th.idle_text, 0.10)
                    } else {
                        th.idle_card
                    };
                    let bg = if primary && on { mix(th.accent, th.idle_bg, 0.15) } else { bg };
                    let fg = if primary { if is_dark(th.accent) { 0xFFFFFF } else { 0x000000 } } else { th.idle_text };
                    match &g {
                        Some(g) => g.round_rect(r, rad.min(r.bottom - r.top) / 2 + s(2), argb(bg, 255)),
                        None => {
                            let br = CreateSolidBrush(bg);
                            FillRect(dc, r, br);
                            DeleteObject(br as _);
                        }
                    }
                    let ir = rect(r.left + s(12), r.top, r.left + s(40), r.bottom);
                    SelectObject(dc, f_icon as _);
                    text(dc, &a, &ir, fg, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                    SelectObject(dc, f_text as _);
                    let (name, key) = b.split_once('\t').map(|(x, y)| (x.to_string(), y.to_string())).unwrap_or((b.clone(), String::new()));
                    let tr_ = rect(r.left + s(44), r.top, r.right - s(12), r.bottom);
                    text(dc, &name, &tr_, fg, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                    if !key.is_empty() {
                        SelectObject(dc, f_small as _);
                        text(dc, &key, &tr_, if primary { fg } else { th.idle_dim }, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
                    }
                }
            }
        }
    }
    SelectObject(dc, old);
    drop(g);
}

fn fonts(dpi: u32, th: &theme::Colors) -> [HFONT; 4] {
    FONTS.with(|c| {
        let (f, d, k) = c.get();
        if d == crate::util::font_key(dpi) && k == th.font && !f[0].is_null() {
            return f;
        }
        for x in f {
            if !x.is_null() {
                unsafe { DeleteObject(x as _) };
            }
        }
        let face = theme::font_face(th);
        let n = [make_font(28, dpi, face), make_font(14, dpi, face), make_font(12, dpi, face), make_font(16, dpi, crate::bar::icon_font())];
        c.set((n, crate::util::font_key(dpi), th.font));
        n
    })
}

/// mpv 版本只查一次（WM_PAINT 裡不要同步呼叫 mpv）
fn mpv_version() -> String {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| mpv().get_str("mpv-version").unwrap_or_default()).clone()
}

pub(crate) fn is_dark(c: COLORREF) -> bool {
    let (r, g, b) = ((c & 0xff) as f32, ((c >> 8) & 0xff) as f32, ((c >> 16) & 0xff) as f32);
    0.299 * r + 0.587 * g + 0.114 * b < 150.0
}

/// 「清除」小字的位置：最近播放標題列的右端
fn clear_rect(title: &RECT, dpi: u32) -> RECT {
    let w = sc(64, dpi);
    rect(title.right - w, title.top, title.right, title.bottom)
}

/// 畫「清除」小字（滑鼠移上去變成主題色）
unsafe fn draw_clear(dc: HDC, r: &RECT, on: bool, font: HFONT) {
    let th = crate::idlecfg::themed();
    let old = SelectObject(dc, font as _);
    text(dc, &tr("idle.clear_recent"), r, if on { th.accent } else { th.idle_dim }, DT_RIGHT | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, old);
}

fn hit(x: i32, y: i32) -> Option<Item> {
    let rc = client();
    let n = shown_recent().len();
    layout(&rc, page_dpi(&rc, dpi_of(hvideo())), n).items.into_iter().find(|(_, r)| pt_in(r, x, y)).map(|(i, _)| i)
}

pub fn invalidate() {
    unsafe {
        InvalidateRect(hvideo(), std::ptr::null(), 0);
    }
}

/// 滑到只有圖示的項目（左側工具列、右上角按鈕）時顯示名稱
fn update_tip(want: Option<Item>) {
    let (tw, cur) = TIP.with(|t| t.get());
    // 同一個圖示不用重算
    if want == cur {
        return;
    }
    let show = want.and_then(|it| {
        let l = layout(&client(), page_dpi(&client(), dpi_of(hvideo())), shown_recent().len());
        let (_, r) = *l.items.iter().find(|(x, _)| *x == it)?;
        let icon_only = match l.style {
            theme::IDLE_MODERNX | theme::IDLE_ACG => r.right <= l.side.right,
            theme::IDLE_YT | theme::IDLE_BILI => matches!(it, Item::Open | Item::Settings),
            _ => false,
        };
        icon_only.then(|| (label(it, &[]).1.replace('\t', "  "), r))
    });
    let tw = unsafe { crate::side::track_tip(tw, hvideo(), show) };
    TIP.with(|t| t.set((tw, want)));
}

/// 收起提示（開始播放時初始頁消失，收不到滑鼠離開）
pub fn hide_tip() {
    update_tip(None);
}

pub fn mouse_move(x: i32, y: i32) {
    let h = hit(x, y);
    update_tip(h);
    if HOVER.with(|c| c.replace(h)) != h {
        invalidate();
    }
    if !TRACKING.with(|t| t.replace(true)) {
        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hvideo(), dwHoverTime: 0 };
        unsafe {
            TrackMouseEvent(&mut tme);
        }
    }
}

pub fn mouse_leave() {
    TRACKING.with(|t| t.set(false));
    update_tip(None);
    if HOVER.with(|c| c.replace(None)).is_some() {
        invalidate();
    }
}

pub fn set_cursor() -> bool {
    if HOVER.with(|c| c.get()).is_some() {
        unsafe {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
        }
        return true;
    }
    false
}

thread_local! {
    /// 播放失敗提示的位置（點一下關閉）
    static BANNER_RC: Cell<RECT> = const { Cell::new(RECT { left: 0, top: 0, right: 0, bottom: 0 }) };
}

/// 網址解析中（yt-dlp 還沒回來、還沒有畫面）：黑底中央顯示「正在解析網址…」與已等候秒數
pub unsafe fn paint_loading(dc: HDC, rc: &RECT, dpi: u32, secs: u64) {
    let th = theme::cur();
    let [_, f_text, f_small, _] = fonts(dpi, &th);
    SetBkMode(dc, TRANSPARENT as _);
    let old = SelectObject(dc, f_text as _);
    let cy = (rc.top + rc.bottom) / 2;
    let dots = ["◐", "◓", "◑", "◒"];
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let spin = dots[((t / 150) % dots.len() as u128) as usize];
    let r1 = RECT { left: rc.left, top: cy - sc(24, dpi), right: rc.right, bottom: cy + sc(4, dpi) };
    text(dc, &format!("{spin}  {}", tr("app.url_loading")), &r1, 0x00E0E0E0, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, f_small as _);
    let r2 = RECT { left: rc.left, top: cy + sc(8, dpi), right: rc.right, bottom: cy + sc(32, dpi) };
    text(dc, &crate::lang::trf("app.url_wait", &[&secs.to_string()]), &r2, 0x00909090, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, old);
}

/// 待機畫面上方的「無法播放」提示
pub unsafe fn paint_error_banner(dc: HDC, rc: &RECT, dpi: u32) {
    let Some((reason, hint)) = crate::playerr::banner() else {
        BANNER_RC.with(|c| c.set(RECT { left: 0, top: 0, right: 0, bottom: 0 }));
        return;
    };
    let th = theme::cur();
    let s = |v: i32| sc(v, dpi);
    let w = (rc.right - rc.left - s(40)).min(s(760)).max(s(200));
    let lines = 1 + hint.lines().count() as i32;
    let h = s(22) * lines + s(26);
    let x = rc.left + (rc.right - rc.left - w) / 2;
    let r = RECT { left: x, top: rc.top + s(16), right: x + w, bottom: rc.top + s(16) + h };
    BANNER_RC.with(|c| c.set(r));
    // 琥珀色警示
    let amber: COLORREF = 0x0023A6F5;
    let g = G::new(dc);
    fill(dc, g.as_ref(), &r, s(10), mix(th.idle_card, amber, 0.22));
    if let Some(g) = g.as_ref() {
        g.round_outline(&r, s(10), argb(amber, 255), 1.5);
    }
    let [_, f_text, f_small, _] = fonts(dpi, &th);
    SetBkMode(dc, TRANSPARENT as _);
    let old = SelectObject(dc, f_text as _);
    let t1 = RECT { left: r.left + s(16), top: r.top + s(12), right: r.right - s(36), bottom: r.top + s(36) };
    text(dc, &reason, &t1, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    SelectObject(dc, f_small as _);
    let t2 = RECT { left: r.left + s(38), top: t1.bottom, right: r.right - s(16), bottom: r.bottom - s(8) };
    text(dc, &hint, &t2, mix(th.idle_text, th.idle_dim, 0.4), DT_LEFT | DT_WORDBREAK);
    let xr = RECT { left: r.right - s(32), top: r.top + s(8), right: r.right - s(8), bottom: r.top + s(32) };
    text(dc, "✕", &xr, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, old);
}

/// (x, y) 是不是在某個可以點的項目上
pub fn over_item(x: i32, y: i32) -> bool {
    hit(x, y).is_some()
}

pub fn lbutton_down(x: i32, y: i32) {
    let br = BANNER_RC.with(|c| c.get());
    if br.right > br.left && x >= br.left && x < br.right && y >= br.top && y < br.bottom {
        crate::playerr::dismiss();
        unsafe {
            InvalidateRect(hvideo(), std::ptr::null(), 0);
        }
        return;
    }
    let h = hit(x, y);
    PRESS.with(|p| p.set(h));
    if h.is_none() {
        crate::input::drag_window_now();
    }
}

pub fn lbutton_up(x: i32, y: i32) {
    let p = PRESS.with(|p| p.take());
    let Some(it) = p.filter(|p| hit(x, y) == Some(*p)) else { return };
    HOVER.with(|c| c.set(None));
    update_tip(None);
    match it {
        Item::Open => app::open_dialog(),
        Item::Url => crate::netui::open_url_dialog(),
        Item::Dlna => crate::dlna::open(),
        Item::ClearRecent => {
            if crate::util::msgbox(crate::app::hmain(), &tr("idle.clear_recent_q"), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                crate::recent::clear();
            }
        }
        Item::Logo | Item::Home => app::open_dialog(),
        Item::Girl => crate::mascot::main_click(),
        Item::Menu => crate::menu::show_context(),
        Item::Settings => crate::prefs::open(),
        Item::Audio => crate::menu::show_tracks("audio"),
        Item::Sub => crate::menu::show_tracks("sub"),
        Item::Playlist => crate::playlist::toggle(),
        Item::Folder => crate::extras::open_disc(),
        Item::Resume | Item::Recent(_) => {
            let i = if let Item::Recent(i) = it { i } else { 0 };
            if let Some((path, _)) = shown_recent().get(i) {
                app::load_files(std::slice::from_ref(path));
            }
        }
    }
    invalidate();
}

unsafe fn fill(dc: HDC, g: Option<&G>, r: &RECT, radius: i32, c: COLORREF) {
    match g {
        Some(g) if radius > 0 => g.round_rect(r, radius, argb(c, 255)),
        _ => {
            let b = CreateSolidBrush(c);
            FillRect(dc, r, b);
            DeleteObject(b as _);
        }
    }
}

thread_local! {
    /// 大字型（標誌用）與 24px 圖示字型
    static BIG: Cell<([HFONT; 3], u32, u8)> = const { Cell::new(([null_mut(); 3], 0, 255)) };
}

fn big_fonts(dpi: u32, th: &theme::Colors) -> [HFONT; 3] {
    BIG.with(|c| {
        let (f, d, k) = c.get();
        if d == crate::util::font_key(dpi) && k == th.font && !f[0].is_null() {
            return f;
        }
        for x in f {
            if !x.is_null() {
                unsafe { DeleteObject(x as _) };
            }
        }
        let face = theme::font_face(th);
        let n = [make_font(46, dpi, face), make_font(24, dpi, crate::bar::icon_font()), make_font(20, dpi, face)];
        c.set((n, crate::util::font_key(dpi), th.font));
        n
    })
}

/// 播放三角形（填滿或外框）
unsafe fn triangle(g: Option<&G>, r: &RECT, c: COLORREF, outline: f32) {
    let Some(g) = g else { return };
    let pts = [(r.left, r.top), (r.right, (r.top + r.bottom) / 2), (r.left, r.bottom)];
    if outline > 0.0 {
        g.polygon_outline(&pts, argb(c, 255), outline);
    } else {
        g.polygon(&pts, argb(c, 255));
    }
}

fn folder_of(p: &str) -> String {
    if p.contains("://") {
        crate::live::mask(p)
    } else {
        std::path::Path::new(p).parent().map(|x| x.display().to_string()).unwrap_or_default()
    }
}

fn is_audio(path: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    ["mp3", "flac", "m4a", "aac", "ogg", "opus", "wav", "wma", "ape", "wv", "tta", "alac", "aiff", "dsf", "dff", "mka"].contains(&ext.as_str())
}

/// ACG 磨砂
unsafe fn paint_acg(dc: HDC, dpi: u32, l: &Lay, recent: &[(String, String)], g: Option<&G>, th: &theme::Colors) {
    let s = |v: i32| sc(v, dpi);
    let [_, f_text, f_small, f_icon] = fonts(dpi, th);
    let [_, f_icon24, f_head] = big_fonts(dpi, th);
    let hover = HOVER.with(|h| h.get());
    let on_accent = if is_dark(th.accent) { 0xFFFFFF } else { 0x000000 };
    let rad = s(th.radius.max(8));
    let panel = |r: &RECT| {
        if th.glass {
            crate::glass::card(dc, g, hvideo(), r, rad);
        } else {
            fill(dc, g, r, rad, th.idle_card);
        }
    };
    // 半透明的小底板（磨砂上才看得出層次）
    let soft = |r: &RECT, radius: i32, c: COLORREF, a: u8| match g {
        Some(g) => g.round_rect(r, radius, argb(c, a)),
        None => fill(dc, None, r, 0, mix(th.idle_card, c, a as f32 / 255.0)),
    };
    if l.side.right > 0 {
        panel(&l.side);
    }
    // 琥珀娘主題：看板娘站在右邊，正在說話時頭上有一塊對話框（換場景的主題只有對話框，人物在背景圖裡）
    if l.girl.right > l.girl.left || l.bubble.right > l.bubble.left {
        if let (Some(g), true) = (g, l.girl.right > l.girl.left) {
            crate::app::step("idle_mascot");
            crate::mascot::draw_main(g, &l.girl);
            crate::app::step("idle_items");
        }
        if let Some(line) = crate::mascot::main_text() {
            SelectObject(dc, f_text as _);
            // 先量高度：比較長的句子（例如英文）就把對話框往下撐高，最多到 2.2 倍；再長就裁掉，不會畫到框外
            let mut need = rect(l.bubble.left + s(12), 0, l.bubble.right - s(12), 0);
            DrawTextW(dc, w(&line).as_ptr(), -1, &mut need, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_CALCRECT);
            let base = l.bubble.bottom - l.bubble.top;
            let bh = (need.bottom - need.top + s(16)).clamp(base, base * 22 / 10);
            let b = rect(l.bubble.left, l.bubble.top, l.bubble.right, l.bubble.top + bh);
            panel(&b);
            // 朝下的小尾巴，指向她（換場景的主題：指向右邊那一塊的中間）
            if let Some(g) = g {
                let cx = if l.girl.right > l.girl.left { (l.girl.left + l.girl.right) / 2 } else { (l.bubble.left + l.bubble.right) / 2 };
                g.polygon(&[(cx - s(8), b.bottom - 1), (cx + s(8), b.bottom - 1), (cx, b.bottom + s(9))], argb(th.idle_card, if th.dark { 150 } else { 200 }));
            }
            let top = b.top + (bh - (need.bottom - need.top)).max(0) / 2;
            let saved = SaveDC(dc);
            IntersectClipRect(dc, b.left + s(8), b.top + s(4), b.right - s(8), b.bottom - s(4));
            text(dc, &line, &rect(b.left + s(12), top, b.right - s(12), b.bottom), th.idle_text, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX);
            RestoreDC(dc, saved);
        }
    }
    crate::app::step("idle_cards");
    panel(&rect(l.card.left, l.icon.top - s(8), l.card.right, l.icon.top + s(44)));
    panel(&l.card);
    // 標題列
    crate::app::step("idle_logo");
    if !draw_custom_logo(g, &l.icon) && !festival::logo(g, &l.icon, Style::Acg) {
        if let Some(g) = g {
            g.round_gradient(&l.icon, s(10), argb(mix(th.accent, 0xFFFFFF, 0.25), 255), argb(mix(th.accent, th.glow[2], 0.7), 255));
        }
        let (cx, cy) = ((l.icon.left + l.icon.right) / 2, (l.icon.top + l.icon.bottom) / 2);
        triangle(g, &rect(cx - s(5), cy - s(8), cx + s(9), cy + s(8)), 0xFFFFFF, 0.0);
    }
    crate::app::step("idle_title");
    draw_title(dc, f_head, &l.title, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    SelectObject(dc, f_small as _);
    crate::app::step("idle_mpvver");
    let ver = mpv_version();
    crate::app::step("idle_text");
    text(dc, &crate::idlecfg::subtitle(&format!("v{}", env!("CARGO_PKG_VERSION")), &ver), &l.sub, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    // 最近播放標題
    SelectObject(dc, f_text as _);
    text(dc, &tr("idle.recent"), &l.card_title, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
    if recent.is_empty() {
        let r = rect(l.card.left, l.card_title.bottom, l.card.right, l.hint.top);
        text(dc, &tr(no_recent_key()), &r, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    }
    SelectObject(dc, f_small as _);
    text(dc, &crate::idlecfg::hint(&tr("idle.drop_hint")), &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);

    crate::app::step("idle_list");
    let mut prev_bottom = 0;
    for (it, r) in &l.items {
        let on = hover == Some(*it);
        // 左側工具列（沒有停靠時由待機畫面自己畫）
        if l.side.right > 0 && r.right <= l.side.right {
            if prev_bottom > 0 && r.top - prev_bottom > s(8) {
                if let Some(g) = g {
                    let y = prev_bottom + (r.top - prev_bottom) / 2;
                    g.line(r.left + s(6), y, r.right - s(6), y, argb(th.idle_dim, 110), 1.0);
                }
            }
            prev_bottom = r.bottom;
            if on {
                soft(r, s(10), th.accent, 46);
            }
            SelectObject(dc, f_icon24 as _);
            text(dc, &label(*it, recent).0, r, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            continue;
        }
        match it {
            // 看板娘在前面已經畫了（要在卡片下面），這裡不畫按鈕底色和文字
            Item::Girl => {}
            Item::ClearRecent => draw_clear(dc, r, on, f_small),
            Item::Url => {
                soft(r, (r.bottom - r.top) / 2, if on { th.accent } else { th.idle_dim }, if on { 46 } else { 34 });
                SelectObject(dc, f_icon as _);
                text(dc, "\u{E774}", &rect(r.left + s(8), r.top, r.left + s(34), r.bottom), th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                SelectObject(dc, f_text as _);
                let (_, name) = label(*it, recent);
                text(dc, name.split('\t').next().unwrap_or(""), &rect(r.left + s(38), r.top, r.right - s(12), r.bottom), th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            }
            Item::Recent(i) => {
                let (name, path) = recent.get(*i).cloned().map(|(p, n)| (n, p)).unwrap_or_default();
                if on {
                    soft(r, s(12), th.accent, 40);
                }
                // 小圖示：主題的四個顏色輪流
                let r = &rect(r.left, r.top + (r.bottom - r.top - s(48)) / 2, r.right, r.top + (r.bottom - r.top - s(48)) / 2 + s(48));
                let tile = rect(r.left + s(10), r.top + s(6), r.left + s(46), r.top + s(42));
                let c = [th.accent, th.glow[0], th.glow[1], th.glow[2]][i % 4];
                if let Some(g) = g {
                    g.round_gradient(&tile, s(9), argb(mix(c, 0xFFFFFF, 0.18), 255), argb(mix(c, th.accent, 0.35), 255));
                }
                SelectObject(dc, f_icon as _);
                let glyph = if on { "\u{E768}" } else if path.contains("://") { "\u{E774}" } else if is_audio(&path) { "\u{E8D6}" } else { "\u{E8B2}" };
                text(dc, glyph, &tile, 0xFFFFFF, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                let (x, x1) = (tile.right + s(12), r.right - s(12));
                SelectObject(dc, f_text as _);
                text(dc, &name, &rect(x, r.top + s(5), x1, r.top + s(26)), if on { mix(th.accent, th.idle_text, 0.25) } else { th.idle_text }, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                SelectObject(dc, f_small as _);
                text(dc, &folder_of(&path), &rect(x, r.top + s(25), x1, r.bottom - s(4)), th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS);
            }
            _ => {
                let primary = *it == Item::Resume;
                let half = (r.bottom - r.top) / 2;
                if primary {
                    soft(r, half, if on { mix(th.accent, th.idle_text, 0.15) } else { th.accent }, 255);
                } else {
                    soft(r, half, if on { th.accent } else { th.idle_dim }, if on { 60 } else { 34 });
                }
                let fg = if primary { on_accent } else { th.idle_text };
                let (icon, name) = label(*it, recent);
                let mut name = if primary { tr("idle.resume_short") } else { name.split('\t').next().unwrap_or("").to_string() };
                SelectObject(dc, f_icon as _);
                text(dc, &icon, &rect(r.left + s(10), r.top, r.left + s(34), r.bottom), fg, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                SelectObject(dc, f_text as _);
                let tr_ = rect(r.left + s(38), r.top, r.right - s(10), r.bottom);
                // 視窗窄的時候「DLNA 媒體伺服器…」放不下：改用短的名稱，不要被截成「DLNA 媒體伺…」
                if *it == Item::Dlna {
                    let mut need = tr_;
                    DrawTextW(dc, w(&name).as_ptr(), -1, &mut need, DT_LEFT | DT_SINGLELINE | DT_NOPREFIX | DT_CALCRECT);
                    if need.right > tr_.right {
                        name = tr("idle.dlna_short");
                    }
                }
                text(dc, &name, &tr_, fg, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            }
        }
    }
}

/// PotPlayer、Windows 媒體播放器、KMPlayer、GOM、YouTube 風格
unsafe fn paint_style(dc: HDC, rc: &RECT, dpi: u32, l: &Lay, recent: &[(String, String)], g: Option<&G>) {
    let th = crate::idlecfg::themed();
    let s = |v: i32| sc(v, dpi);
    let [f_title, f_text, f_small, f_icon] = fonts(dpi, &th);
    let [f_big, f_icon24, f_head] = big_fonts(dpi, &th);
    let hover = HOVER.with(|h| h.get());
    let old = SelectObject(dc, f_text as _);
    let on_accent = if is_dark(th.accent) { 0xFFFFFF } else { 0x000000 };
    let hov = |c: COLORREF| mix(c, th.idle_text, 0.08);
    let (w, h) = (rc.right - rc.left, rc.bottom - rc.top);
    match l.style {
        theme::IDLE_MODERNX => {
            fill(dc, g, &l.side, 0, th.idle_card);
            let mut prev_bottom = 0;
            for (it, r) in &l.items {
            if *it == Item::ClearRecent {
                draw_clear(dc, r, hover == Some(*it), fonts(dpi, &theme::cur())[2]);
                continue;
            }
                if *it == Item::Logo {
                    continue;
                }
                // 分隔線（第 3、6 個後面）
                if prev_bottom > 0 && r.top - prev_bottom > s(8) {
                    if let Some(g) = g {
                        let y = prev_bottom + (r.top - prev_bottom) / 2;
                        g.line(r.left + s(4), y, r.right - s(4), y, argb(th.idle_dim, 160), 1.0);
                    }
                }
                prev_bottom = r.bottom;
                if hover == Some(*it) {
                    fill(dc, g, r, s(4), hov(th.idle_card));
                }
                let (icon, _) = label(*it, recent);
                SelectObject(dc, f_icon24 as _);
                text(dc, &icon, r, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
            let c = if hover == Some(Item::Logo) { mix(th.accent, th.idle_text, 0.25) } else { th.accent };
            if !draw_custom_logo(g, &l.icon) && !festival::logo(g, &l.icon, Style::ModernX) {
                triangle(g, &l.icon, c, s(2) as f32);
            }
            draw_title(dc, f_head, &l.title, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            SelectObject(dc, f_small as _);
            text(dc, &crate::idlecfg::hint(&tr("idle.drop_hint")), &l.hint, mix(th.idle_dim, th.idle_bg, 0.3), DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        }
        theme::IDLE_ACG => paint_acg(dc, dpi, l, recent, g, &th),
        theme::IDLE_POT => {
            let hov_logo = hover == Some(Item::Logo);
            let circle = if hov_logo { mix(th.idle_text, th.accent, 0.35) } else { th.idle_text };
            if draw_custom_logo(g, &l.icon) || festival::logo(g, &l.icon, Style::Pot) {
            } else if let Some(g) = g {
                let r = &l.icon;
                let d = r.right - r.left;
                g.circle((r.left + r.right) / 2, (r.top + r.bottom) / 2, d / 2, argb(circle, 255));
                // 三角形（底色挖空），重心稍微往右
                let t = d * 30 / 100;
                let (cx, cy) = ((r.left + r.right) / 2 + d / 20, (r.top + r.bottom) / 2);
                let tri = rect(cx - t * 7 / 10, cy - t * 4 / 5, cx + t, cy + t * 4 / 5);
                triangle(Some(g), &tri, th.idle_bg, 0.0);
            }
            draw_title(dc, f_big, &l.title, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            SelectObject(dc, f_small as _);
            text(dc, &crate::idlecfg::hint(&tr("idle.drop_hint")), &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
        }
        theme::IDLE_WMP => {
            fill(dc, g, &l.side, 0, mix(th.idle_bg, th.idle_card, 0.5));
            SelectObject(dc, f_text as _);
            let app = rect(s(20), s(16), l.side.right, s(48));
            text(dc, &tr("idle.wmp_app"), &app, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            for (it, r) in &l.items {
            if *it == Item::ClearRecent {
                draw_clear(dc, r, hover == Some(*it), fonts(dpi, &theme::cur())[2]);
                continue;
            }
                match it {
                    Item::Recent(i) => {
                        let (name, path) = recent.get(*i).cloned().map(|(p, n)| (n, p)).unwrap_or_default();
                        let thumb = rect(r.left, r.top, r.right, r.top + (r.right - r.left) * 9 / 16);
                        let bg = if hover == Some(*it) { mix(th.idle_card, th.accent, 0.22) } else { mix(th.idle_card, th.accent, 0.10) };
                        fill(dc, g, &thumb, s(6), bg);
                        SelectObject(dc, f_icon24 as _);
                        text(dc, "\u{E714}", &thumb, th.accent, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                        SelectObject(dc, f_text as _);
                        let t1 = rect(r.left + s(2), thumb.bottom + s(6), r.right, thumb.bottom + s(28));
                        text(dc, &name, &t1, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                        SelectObject(dc, f_small as _);
                        let t2 = rect(r.left + s(2), t1.bottom, r.right, t1.bottom + s(20));
                        text(dc, &folder_of(&path), &t2, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS);
                    }
                    Item::Logo => {
                        fill(dc, g, r, s(4), if hover == Some(*it) { mix(th.accent, th.idle_bg, 0.15) } else { th.accent });
                        SelectObject(dc, f_text as _);
                        text(dc, &tr("idle.open"), r, on_accent, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                    }
                    _ => {
                        let sel = *it == Item::Home;
                        if sel || hover == Some(*it) {
                            fill(dc, g, r, s(4), if sel { th.idle_card } else { hov(mix(th.idle_bg, th.idle_card, 0.5)) });
                        }
                        if sel {
                            fill(dc, g, &rect(r.left, r.top + s(12), r.left + s(3), r.bottom - s(12)), s(2), th.accent);
                        }
                        let (icon, name) = label(*it, recent);
                        SelectObject(dc, f_icon as _);
                        text(dc, &icon, &rect(r.left + s(12), r.top, r.left + s(40), r.bottom), th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                        SelectObject(dc, f_text as _);
                        let name = name.split('\t').next().unwrap_or("").to_string();
                        text(dc, &name, &rect(r.left + s(48), r.top, r.right, r.bottom), th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                    }
                }
            }
            SelectObject(dc, f_title as _);
            text(dc, &tr("idle.home"), &l.title, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            SelectObject(dc, f_text as _);
            text(dc, &tr(if recent.is_empty() { no_recent_key() } else { "idle.recent_media" }), &l.card_title, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
        }
        theme::IDLE_YT | theme::IDLE_BILI => {
            let bili = l.style == theme::IDLE_BILI;
            // 卡片圓角：B 站較小
            let rad = if bili { s(6) } else { s(12) };
            if bili {
                // 標誌：粉紅小電視外框＋粉紅字
                let tv = rect(l.icon.left, l.icon.top + s(4), l.icon.left + s(34), l.icon.bottom - s(2));
                if festival::logo(g, &rect(tv.left, tv.top - s(6), tv.right, tv.bottom), Style::Bili) {
                } else if let Some(g) = g {
                    g.round_outline(&tv, s(6), argb(theme::BILI_PINK, 255), 2.5);
                    g.line(tv.left + s(9), tv.top - s(6), tv.left + s(14), tv.top, argb(theme::BILI_PINK, 255), 2.5);
                    g.line(tv.right - s(9), tv.top - s(6), tv.right - s(14), tv.top, argb(theme::BILI_PINK, 255), 2.5);
                    g.circle(tv.left + s(11), (tv.top + tv.bottom) / 2, s(2), argb(theme::BILI_PINK, 255));
                    g.circle(tv.right - s(11), (tv.top + tv.bottom) / 2, s(2), argb(theme::BILI_PINK, 255));
                }
                SelectObject(dc, f_head as _);
                text(dc, &crate::idlecfg::title(), &rect(tv.right + s(8), 0, tv.right + s(170), l.side.bottom), theme::BILI_PINK, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            } else {
                // 標誌：紅色圓角矩形＋白色三角形
                let logo = rect(l.icon.left, l.icon.top, l.icon.left + s(32), l.icon.bottom);
                if !festival::logo(g, &logo, Style::Youtube) {
                    fill(dc, g, &logo, s(6), th.accent);
                    triangle(g, &rect(logo.left + s(12), logo.top + s(6), logo.left + s(22), logo.bottom - s(6)), 0xFFFFFF, 0.0);
                }
                SelectObject(dc, f_head as _);
                text(dc, &crate::idlecfg::title(), &rect(logo.right + s(6), 0, logo.right + s(160), l.side.bottom), th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            }
            for (it, r) in &l.items {
            if *it == Item::ClearRecent {
                draw_clear(dc, r, hover == Some(*it), fonts(dpi, &theme::cur())[2]);
                continue;
            }
                match it {
                    Item::Url => {
                        if bili {
                            // 灰底膠囊搜尋框
                            let bg = if hover == Some(*it) { hov(th.idle_card) } else { th.idle_card };
                            fill(dc, g, r, s(8), bg);
                        } else {
                            let bg = if hover == Some(*it) { hov(th.idle_bg) } else { th.idle_bg };
                            fill(dc, g, r, (r.bottom - r.top) / 2, bg);
                            if let Some(g) = g {
                                g.round_outline(r, (r.bottom - r.top) / 2, argb(th.idle_card, 255), 1.5);
                            }
                        }
                        SelectObject(dc, f_icon as _);
                        text(dc, "\u{E721}", &rect(r.right - s(46), r.top, r.right - s(10), r.bottom), th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                        SelectObject(dc, f_text as _);
                        text(dc, &tr("idle.yt_search"), &rect(r.left + s(18), r.top, r.right - s(50), r.bottom), th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
                    }
                    Item::Open | Item::Settings => {
                        if hover == Some(*it) {
                            if let Some(g) = g {
                                g.circle((r.left + r.right) / 2, (r.top + r.bottom) / 2, (r.right - r.left) / 2, argb(th.idle_card, 255));
                            }
                        }
                        let (icon, _) = label(*it, recent);
                        SelectObject(dc, f_icon as _);
                        text(dc, &icon, r, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                    }
                    Item::Recent(i) => {
                        let (name, path) = recent.get(*i).cloned().map(|(p, n)| (n, p)).unwrap_or_default();
                        let thumb = rect(r.left, r.top, r.right, r.top + (r.right - r.left) * 9 / 16);
                        fill(dc, g, &thumb, rad, if hover == Some(*it) { mix(th.idle_card, th.idle_text, 0.10) } else { th.idle_card });
                        // 中央播放鈕
                        let (cx, cy) = ((thumb.left + thumb.right) / 2, (thumb.top + thumb.bottom) / 2);
                        if hover == Some(*it) && bili {
                            if let Some(g) = g {
                                g.circle(cx, cy, s(22), argb(theme::BILI_PINK, 255));
                            }
                            triangle(g, &rect(cx - s(6), cy - s(9), cx + s(10), cy + s(9)), 0xFFFFFF, 0.0);
                        } else if hover == Some(*it) {
                            fill(dc, g, &rect(cx - s(30), cy - s(21), cx + s(30), cy + s(21)), s(12), th.accent);
                            triangle(g, &rect(cx - s(7), cy - s(9), cx + s(10), cy + s(9)), 0xFFFFFF, 0.0);
                        } else {
                            triangle(g, &rect(cx - s(9), cy - s(12), cx + s(13), cy + s(12)), th.idle_dim, 0.0);
                        }
                        SelectObject(dc, f_text as _);
                        let mut t1 = rect(r.left + s(2), thumb.bottom + s(8), r.right - s(4), thumb.bottom + s(46));
                        let tt: Vec<u16> = name.encode_utf16().collect();
                        SetTextColor(dc, th.idle_text);
                        if !tt.is_empty() {
                            DrawTextW(dc, tt.as_ptr(), tt.len() as i32, &mut t1, DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX | DT_EDITCONTROL);
                        }
                        SelectObject(dc, f_small as _);
                        let t2 = rect(r.left + s(2), thumb.bottom + s(46), r.right, r.bottom);
                        text(dc, &folder_of(&path), &t2, th.idle_dim, DT_LEFT | DT_SINGLELINE | DT_TOP | DT_PATH_ELLIPSIS);
                    }
                    _ => {}
                }
            }
            SelectObject(dc, f_text as _);
            if recent.is_empty() {
                text(dc, &tr(if crate::idlecfg::get().recent { "idle.yt_empty" } else { "idle.recent_hidden" }), &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            } else {
                SelectObject(dc, f_head as _);
                text(dc, &tr("idle.yt_history"), &l.card_title, th.idle_text, DT_LEFT | DT_SINGLELINE | DT_VCENTER);
            }
        }
        _ => {
            // KMPlayer：漸層背景＋大標誌；GOM：圓形播放鈕
            if l.style == theme::IDLE_KMP {
                if let Some(g) = g {
                    g.gradient(&rect(0, 0, w, h), argb(mix(th.idle_bg, th.accent, 0.22), 255), argb(th.idle_bg, 255));
                }
                SelectObject(dc, f_big as _);
                // 「Amber」用強調色、「Player」用文字色
                let rs: Vec<u16> = "Amber".encode_utf16().collect();
                let pl: Vec<u16> = "Player".encode_utf16().collect();
                let mut a: SIZE = std::mem::zeroed();
                let mut b: SIZE = std::mem::zeroed();
                GetTextExtentPoint32W(dc, rs.as_ptr(), rs.len() as i32, &mut a);
                GetTextExtentPoint32W(dc, pl.as_ptr(), pl.len() as i32, &mut b);
                let x = (w - a.cx - b.cx) / 2;
                let cy = (l.icon.top + l.icon.bottom) / 2;
                text(dc, "Amber", &rect(x, cy - a.cy / 2, x + a.cx + s(2), cy + a.cy / 2 + s(4)), th.accent, DT_LEFT | DT_SINGLELINE | DT_TOP);
                text(dc, "Player", &rect(x + a.cx, cy - b.cy / 2, x + a.cx + b.cx + s(2), cy + b.cy / 2 + s(4)), th.idle_text, DT_LEFT | DT_SINGLELINE | DT_TOP);
                if let Some(g) = g {
                    let y = cy + a.cy / 2 + s(8);
                    g.line(x, y, x + a.cx + b.cx, y, argb(th.accent, 200), s(2) as f32);
                }
                // 這個風格平常只有文字；節日期間在文字上方放節慶版的程式圖示（上面有空位才放）
                let isz = s(72);
                let top = cy - a.cy / 2 - s(14) - isz;
                if top >= s(40) {
                    festival::logo(g, &rect(w / 2 - isz / 2, top, w / 2 + isz / 2, top + isz), Style::Icon);
                }
            } else {
                let on = hover == Some(Item::Logo);
                let (cx, cy, r) = ((l.icon.left + l.icon.right) / 2, (l.icon.top + l.icon.bottom) / 2, (l.icon.right - l.icon.left) / 2);
                if !festival::logo(g, &l.icon, Style::Gom) {
                    if let Some(g) = g {
                        g.circle(cx, cy, r + s(8), argb(th.accent, 40));
                        g.circle(cx, cy, r, argb(if on { mix(th.accent, th.idle_text, 0.2) } else { th.accent }, 255));
                    }
                    triangle(g, &rect(cx - s(14), cy - s(20), cx + s(22), cy + s(20)), on_accent, 0.0);
                }
                SelectObject(dc, f_title as _);
                draw_title(dc, f_title, &l.title, th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
            }
            SelectObject(dc, f_small as _);
            text(dc, &crate::idlecfg::subtitle(&format!("v{}　{}", env!("CARGO_PKG_VERSION"), mpv_version()), &mpv_version()), &l.sub, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            for (it, r) in &l.items {
            if *it == Item::ClearRecent {
                draw_clear(dc, r, hover == Some(*it), fonts(dpi, &theme::cur())[2]);
                continue;
            }
                if *it == Item::Logo {
                    continue;
                }
                let primary = *it == Item::Resume;
                let on = hover == Some(*it);
                let bg = if primary { th.accent } else if on { hov(th.idle_card) } else { th.idle_card };
                let fg = if primary { on_accent } else { th.idle_text };
                if l.style == theme::IDLE_KMP && !primary {
                    // KMP：外框按鈕
                    if on {
                        fill(dc, g, r, s(3), mix(th.idle_bg, th.accent, 0.18));
                    }
                    if let Some(g) = g {
                        g.round_outline(r, s(3), argb(mix(th.idle_dim, th.accent, 0.5), 255), 1.0);
                    }
                } else {
                    fill(dc, g, r, if l.style == theme::IDLE_GOM { s(4) } else { s(3) }, bg);
                }
                let (icon, name) = label(*it, recent);
                let name = if primary { tr("idle.resume_short") } else { name.split('\t').next().unwrap_or("").to_string() };
                SelectObject(dc, f_icon as _);
                text(dc, &icon, &rect(r.left + s(8), r.top, r.left + s(34), r.bottom), fg, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                SelectObject(dc, f_text as _);
                text(dc, &name, &rect(r.left + s(36), r.top, r.right - s(6), r.bottom), fg, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
            }
            SelectObject(dc, f_small as _);
            let hint = match recent.first() {
                Some((_, n)) => join_label(&tr("idle.resume"), n),
                None => crate::idlecfg::hint(&tr("idle.drop_hint")),
            };
            text(dc, &hint, &l.hint, th.idle_dim, DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
        }
    }
    SelectObject(dc, old);
}

/// 「繼續播放：片名」這類「標籤＋內容」。語言檔的值前後空白會被去掉，
/// 所以英文的「Resume:」後面要自己補一個空格（中文、日文用全形冒號，不用補）
fn join_label(label: &str, name: &str) -> String {
    if label.ends_with(':') {
        format!("{label} {name}")
    } else {
        format!("{label}{name}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn warm_sets_cover_names_paths_and_icons() {
        let recent = vec![("D:\\影片\\第 1 集.mkv".to_string(), "第 1 集.mkv".to_string()), ("https://example.com/live".to_string(), "直播".to_string())];
        let sets = super::warm_sets("Microsoft JhengHei UI", "Segoe Fluent Icons", &recent, &["開啟檔案".to_string()], "琥珀影音", &["拖放提示".to_string()]);
        // 名稱和按鈕用內文字級，資料夾和提示用小字
        let names = &sets.iter().find(|s| s.0 == 14).unwrap().2;
        assert!(names.contains(&"第 1 集.mkv".to_string()) && names.contains(&"直播".to_string()) && names.contains(&"開啟檔案".to_string()));
        let small = &sets.iter().find(|s| s.0 == 12).unwrap().2;
        assert!(small.contains(&"D:\\影片".to_string()) && small.contains(&"拖放提示".to_string()), "{small:?}");
        // 圖示用圖示字型，兩種大小都要
        assert_eq!(sets.iter().filter(|s| s.1 == "Segoe Fluent Icons").map(|s| s.0).collect::<Vec<_>>(), vec![16, 24]);
        assert!(sets.iter().any(|s| s.0 == 20 && s.2 == vec!["琥珀影音".to_string()]));
    }

    #[test]
    fn label_gets_a_space_after_ascii_colon() {
        assert_eq!(super::join_label("Resume:", "Movie"), "Resume: Movie");
        assert_eq!(super::join_label("繼續播放：", "電影"), "繼續播放：電影");
    }
}
