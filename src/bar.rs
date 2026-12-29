//! PotPlayer 風格的控制列（自繪、雙緩衝）。

use crate::app::{self, mpv, with_state, STATE};
use crate::{menu, theme};
use crate::gfx::{argb, G};
use crate::util::*;
use std::cell::Cell;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerBar";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Btn {
    Open,
    Prev,
    Play,
    Stop,
    Next,
    Mute,
    List,
    Settings,
    Full,
    Menu,
    Sub,
    Audio,
    Speed,
    Loop,
    Shuffle,
    Shot,
    /// 下載目前播放的網路影片（左鍵影片、右鍵音樂、中鍵下載視窗）
    Dl,
    Info,
    Mini,
    Chapters,
    Rew,
    Ff,
    Back5,
    Fwd5,
    /// 彈幕開關
    Danmaku,
    /// 「⋯」：列出沒有顯示在控制列上的按鈕
    More,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Elem {
    #[default]
    None,
    Seek,
    Vol,
    Time,
    Btn(Btn),
}

#[derive(Default, Clone)]
pub struct BarUi {
    pub hover: Elem,
    pub press: Elem,
    pub drag_seek: Option<f64>,
    pub drag_vol: bool,
    pub last_seek: u32,
    pub hover_time: Option<f64>,
    pub tracking: bool,
    pub thumb_shown: bool,
}

thread_local! {
    static FONTS: Cell<(HFONT, HFONT, HFONT, u32, u8)> = const { Cell::new((null_mut(), null_mut(), null_mut(), 0, 255)) };
}

/// （文字字型, 圖示字型, 大圖示字型），依 DPI 和主題字型快取
fn fonts(dpi: u32) -> (HFONT, HFONT, HFONT) {
    let th = cur_theme();
    FONTS.with(|c| {
        let (t, i, b, d, f) = c.get();
        if d == font_key(dpi) && f == th.font && !t.is_null() {
            return (t, i, b);
        }
        unsafe {
            for x in [t, i, b] {
                if !x.is_null() {
                    DeleteObject(x as _);
                }
            }
        }
        let face = theme::font_face(&th);
        let t = make_font(13, dpi, face);
        let icon = icon_font();
        let i = make_font(16, dpi, icon);
        let b = make_font(22, dpi, icon);
        c.set((t, i, b, font_key(dpi), th.font));
        (t, i, b)
    })
}

/// Windows 11 有 Segoe Fluent Icons，比 MDL2 圓潤
pub fn icon_font() -> &'static str {
    if font_exists("Segoe Fluent Icons") {
        "Segoe Fluent Icons"
    } else {
        "Segoe MDL2 Assets"
    }
}

pub fn on_dpi_changed() {
    app::invalidate_bar();
}

/// 控制列懸浮在影片上（半透明獨立視窗）
static OVERLAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_overlay_flag(on: bool) {
    OVERLAY.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn overlay() -> bool {
    OVERLAY.load(std::sync::atomic::Ordering::Relaxed)
}

/// 停駐模式的高度（浮動主題含外圍留白）
pub fn height(dpi: u32) -> i32 {
    let th = cur_theme();
    let extra = if th.float { 12 } else { 0 };
    sc(
        match (th.compact, th.float) {
            (true, true) => 60,
            (true, false) => 46,
            _ => style_h(th.bar) + extra,
        },
        dpi,
    )
}

/// 各版型的控制列高度（96 DPI）
fn style_h(bar: u8) -> i32 {
    match bar {
        theme::BAR_WMP => 86,
        theme::BAR_YT => 54,
        theme::BAR_BILI => 56,
        theme::BAR_MODERN => 118,
        theme::BAR_POT => 60,
        theme::BAR_ACG => 74,
        theme::BAR_IINA | theme::BAR_AMBER => 80,
        _ => 62,
    }
}

/// 懸浮模式的高度（沒有外圍留白）
pub fn overlay_height(dpi: u32) -> i32 {
    let th = cur_theme();
    sc(if th.compact { 48 } else { style_h(th.bar) }, dpi)
}

/// 控制列上的一格：按鈕或音量條
#[derive(Clone, Copy, PartialEq)]
enum Slot {
    B(Btn),
    Vol,
    VolText,
}

struct Layout {
    panel: RECT,
    seek: RECT,
    track: RECT,
    btns: Vec<(Btn, RECT)>,
    time: RECT,
    /// 單列模式右側的總長度
    time2: Option<RECT>,
    vol: RECT,
    vol_track: RECT,
    vol_text: Option<RECT>,
    compact: bool,
    /// 顯示影片標題的位置（Windows 媒體播放器版型）
    title: Option<RECT>,
    /// 播放鈕畫成強調色圓形
    play_circle: bool,
    /// 現代樣式：大標題、大播放鈕、時間靠兩側
    modern: bool,
    /// PotPlayer 樣式：滑過按鈕時圖示變強調色（不畫底色）、音量鈕在進度條同一列
    pot: bool,
    /// IINA 樣式：大播放鈕、時間用強調色置中在進度條兩端
    iina: bool,
    /// ACG 磨砂：標題左邊的漸層小圖示
    art: Option<RECT>,
}

fn is_iina(bar: u8) -> bool {
    bar == theme::BAR_IINA || bar == theme::BAR_AMBER
}

fn slot_w(s: Slot, dpi: u32) -> i32 {
    let bar = cur_theme().bar;
    match s {
        Slot::B(Btn::Speed) => sc(48, dpi),
        Slot::B(Btn::Play) if bar == theme::BAR_WMP => sc(56, dpi),
        Slot::B(Btn::Play) if bar == theme::BAR_GOM => sc(46, dpi),
        Slot::B(Btn::Play) if bar == theme::BAR_ACG => sc(56, dpi),
        Slot::B(Btn::Play) if bar == theme::BAR_MODERN => sc(64, dpi),
        Slot::B(_) if bar == theme::BAR_MODERN => sc(48, dpi),
        Slot::B(_) if bar == theme::BAR_POT => sc(30, dpi),
        Slot::B(Btn::Play) if is_iina(bar) => sc(56, dpi),
        Slot::B(Btn::Mute) if is_iina(bar) => sc(32, dpi),
        Slot::B(b) if is_iina(bar) && IINA_CENTER.contains(&b) => sc(44, dpi),
        Slot::B(_) if bar == theme::BAR_AMBER => sc(36, dpi),
        Slot::B(_) if bar == theme::BAR_IINA => sc(44, dpi),
        Slot::Vol if is_iina(bar) => sc(96, dpi),
        Slot::Vol if bar == theme::BAR_POT => sc(64, dpi),
        Slot::B(Btn::Play) => sc(40, dpi),
        Slot::B(_) => sc(34, dpi),
        Slot::Vol if bar == theme::BAR_ACG => sc(52, dpi),
        Slot::VolText if bar == theme::BAR_ACG => sc(38, dpi),
        Slot::Vol => sc(80, dpi),
        Slot::VolText => sc(44, dpi),
    }
}

// ───────────── 控制列樣式（可以不跟主題）與按鈕顯示 ─────────────

/// 255＝跟著主題、254＝精簡、其他＝BAR_*
static BAR_OVERRIDE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(255);
static HIDDEN: std::sync::Mutex<Vec<Btn>> = std::sync::Mutex::new(Vec::new());

/// 選單用：（設定值, 語言鍵）
pub const BAR_STYLES: &[(&str, &str)] = &[
    ("theme", "bs.theme"),
    ("classic", "bs.classic"),
    ("compact", "bs.compact"),
    ("modern", "bs.modern"),
    ("potplayer", "bs.potplayer"),
    ("iina", "bs.iina"),
    ("amber", "bs.amber"),
    ("acg", "bs.acg"),
    ("wmp", "bs.wmp"),
    ("youtube", "bs.youtube"),
    ("bilibili", "bs.bilibili"),
    ("gom", "bs.gom"),
];

/// 可以隱藏的按鈕（選單用）
pub const ALL_BTNS: &[Btn] = &[
    Btn::Open, Btn::Prev, Btn::Rew, Btn::Back5, Btn::Stop, Btn::Play, Btn::Fwd5, Btn::Ff, Btn::Next, Btn::Chapters, Btn::Info, Btn::Shot, Btn::Dl, Btn::Sub, Btn::Danmaku,
    Btn::Audio, Btn::Speed, Btn::Loop, Btn::Shuffle, Btn::Mute, Btn::List, Btn::Mini, Btn::Settings, Btn::More, Btn::Menu, Btn::Full,
];

pub fn load_bar_prefs() {
    let v = crate::appcfg::ext("bar_style", "theme");
    let o = match v.as_str() {
        "compact" => 254,
        "theme" | "" => 255,
        k => theme::BAR_KEYS.iter().position(|x| *x == k).map(|i| i as u8).unwrap_or(255),
    };
    BAR_OVERRIDE.store(o, std::sync::atomic::Ordering::Relaxed);
    // 全新安裝：只顯示常用的按鈕，其餘到「外觀 › 自訂控制列按鈕」再打開。
    // 舊版升級上來的不動（以前沒有這個設定＝全部顯示）
    if crate::appcfg::is_first_run() && crate::appcfg::ext("bar_hide", "\u{1}") == "\u{1}" {
        crate::appcfg::set_ext_mem("bar_hide", DEFAULT_HIDE);
    }
    let hide = crate::appcfg::ext("bar_hide", "");
    let list: Vec<Btn> = ALL_BTNS.iter().copied().filter(|b| hide.split(',').any(|h| h == btn_key(*b))).collect();
    if let Ok(mut g) = HIDDEN.lock() {
        *g = list;
    }
}

/// 全新安裝時預設不顯示的按鈕（btn_key 的寫法，逗號分隔）：
/// 留下上一個、倒轉 5 秒、播放、快轉 5 秒、下一個、影片資訊、截圖、下載、字幕、速度、靜音、播放清單、選單、全螢幕共 14 顆
pub const DEFAULT_HIDE: &str = "open,rew,ff,stop,chapters,audio,loop,shuffle,mini,settings";

/// 一次設定要隱藏哪些按鈕（「自訂控制列按鈕」視窗的恢復預設、全部顯示）
pub fn set_hidden(list: &str) {
    crate::appcfg::set_ext("bar_hide", list);
    load_bar_prefs();
    app::layout();
}

pub fn btn_key(b: Btn) -> String {
    format!("{b:?}").to_lowercase()
}

pub fn bar_style_key() -> String {
    crate::appcfg::ext("bar_style", "theme")
}

pub fn set_bar_style(k: &str) {
    crate::appcfg::set_ext("bar_style", k);
    load_bar_prefs();
    app::layout();
}

pub fn btn_hidden(b: Btn) -> bool {
    HIDDEN.lock().map(|g| g.contains(&b)).unwrap_or(false)
}

/// 這次排版因為寬度不夠被拿掉的按鈕
static DROPPED: std::sync::Mutex<Vec<Btn>> = std::sync::Mutex::new(Vec::new());

/// 使用者自己隱藏的按鈕（「⋯」本身不算）
fn user_hidden() -> Vec<Btn> {
    HIDDEN.lock().map(|g| g.iter().copied().filter(|b| *b != Btn::More).collect()).unwrap_or_default()
}

/// 沒有顯示在控制列上的按鈕：使用者隱藏的，加上版面太窄被擠掉的。給「⋯」選單列出來
pub fn hidden_list() -> Vec<Btn> {
    let hidden = user_hidden();
    let dropped = DROPPED.lock().map(|g| g.clone()).unwrap_or_default();
    ALL_BTNS.iter().copied().filter(|b| *b != Btn::More && (hidden.contains(b) || dropped.contains(b))).filter(|b| *b != Btn::Chapters || has_chapters()).collect()
}

/// 按鈕的短名稱（提示文字「；」之前的部分）
pub fn btn_short(b: Btn) -> String {
    let full = btn_label(b);
    let cut = full.find(['；', ';']).unwrap_or(full.len());
    full[..cut].trim().to_string()
}

/// 等同按下控制列上的這個按鈕
pub fn press(b: Btn) {
    press_btn(b);
}

pub fn toggle_btn(b: Btn) {
    let mut list: Vec<String> = ALL_BTNS.iter().filter(|x| btn_hidden(**x)).map(|x| btn_key(*x)).collect();
    let k = btn_key(b);
    if let Some(i) = list.iter().position(|x| *x == k) {
        list.remove(i);
    } else {
        list.push(k);
    }
    crate::appcfg::set_ext("bar_hide", &list.join(","));
    load_bar_prefs();
    app::layout();
}

pub fn btn_label(b: Btn) -> String {
    crate::lang::tr(tip_key(b))
}

/// 目前的主題配色，控制列樣式套用使用者的選擇
pub fn cur_theme() -> theme::Colors {
    let mut th = theme::cur();
    match BAR_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed) {
        255 => {}
        254 => th.compact = true,
        b => {
            th.compact = false;
            th.bar = b;
            if b == theme::BAR_MODERN || b == theme::BAR_POT || b == theme::BAR_AMBER {
                th.float = false;
            }
            if b == theme::BAR_IINA || b == theme::BAR_ACG {
                th.float = true;
                th.radius = th.radius.max(8);
            }
        }
    }
    th
}

/// 時間顯示模式（0 正計時、1 已播放／剩餘、2 倒計時）
pub fn time_mode() -> u32 {
    let v = crate::appcfg::ext("time_mode", "");
    match v.parse::<u32>() {
        Ok(n) => n.min(2),
        Err(_) => crate::appcfg::get().time_remaining as u32,
    }
}

pub fn set_time_mode(m: u32) {
    crate::appcfg::set_ext("time_mode", &m.min(2).to_string());
}

static CHAPTERS: std::sync::Mutex<Vec<f64>> = std::sync::Mutex::new(Vec::new());

/// 章節清單改變（chapter-list 屬性）
pub fn set_chapters(v: &crate::mpv::Node) {
    let list: Vec<f64> = v.as_array().iter().filter_map(|c| c.get("time").and_then(|n| n.as_f64())).collect();
    if let Ok(mut g) = CHAPTERS.lock() {
        *g = list;
    }
    unsafe {
        InvalidateRect(app::hbar(), null(), 0);
    }
}

fn chapter_marks() -> Vec<f64> {
    CHAPTERS.lock().map(|g| g.clone()).unwrap_or_default()
}

fn has_chapters() -> bool {
    CHAPTERS.lock().map(|g| g.len() > 1).unwrap_or(false)
}

/// 目前播的是不是可以下載的網路影片
static NET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 換檔時呼叫；回傳有沒有變（有變就要重排控制列）
pub fn set_net(on: bool) -> bool {
    NET.swap(on, std::sync::atomic::Ordering::Relaxed) != on
}

/// 這次排版用的拿掉順序：看網路影片時下載按鈕才有用，留久一點（排在「資訊」之後才拿掉）
fn drop_order() -> Vec<Btn> {
    let net = NET.load(std::sync::atomic::Ordering::Relaxed);
    // 彈幕按鈕：看線上影片、或已經有彈幕時才值得佔位置
    order_for(net, net || crate::danmaku::count() > 0)
}

fn order_for(net: bool, danmaku: bool) -> Vec<Btn> {
    let mut v = DROP_ORDER.to_vec();
    let before_shot = |v: &mut Vec<Btn>, b: Btn| {
        v.retain(|x| *x != b);
        let i = v.iter().position(|x| *x == Btn::Shot).unwrap_or(v.len());
        v.insert(i, b);
    };
    if net {
        before_shot(&mut v, Btn::Dl);
    }
    if danmaku {
        before_shot(&mut v, Btn::Danmaku);
    }
    v
}

/// 依順序拿掉按鈕直到總寬度 ≤ avail；回傳被拿掉的按鈕
fn drop_until_fit(sides: &mut [&mut Vec<Slot>], avail: i32, dpi: u32) -> Vec<Btn> {
    let total = |sides: &[&mut Vec<Slot>]| sides.iter().flat_map(|v| v.iter()).map(|s| slot_w(*s, dpi)).sum::<i32>();
    let mut dropped = Vec::new();
    for b in &drop_order() {
        if total(sides) <= avail {
            break;
        }
        for v in sides.iter_mut() {
            if v.contains(&Slot::B(*b)) {
                v.retain(|s| *s != Slot::B(*b));
                dropped.push(*b);
            }
        }
    }
    dropped
}

/// 「⋯」只在有按鈕沒顯示出來時才佔位置：先當作沒有它排一次，
/// 有按鈕被使用者隱藏、或排不下被擠掉，才把它放進來重排（它自己不會被擠掉）
fn fit_with_more(sides: &mut [&mut Vec<Slot>], avail: i32, dpi: u32) {
    let more = Slot::B(Btn::More);
    let has_more = sides.iter().any(|v| v.contains(&more));
    let mut plain: Vec<Vec<Slot>> = sides.iter().map(|v| v.iter().copied().filter(|s| *s != more).collect()).collect();
    let d0 = {
        let mut refs: Vec<&mut Vec<Slot>> = plain.iter_mut().collect();
        drop_until_fit(&mut refs, avail, dpi)
    };
    let earlier = DROPPED.lock().map(|g| !g.is_empty()).unwrap_or(false);
    let dropped = if has_more && (!d0.is_empty() || earlier || !user_hidden().is_empty()) {
        drop_until_fit(sides, avail, dpi)
    } else {
        for (v, p) in sides.iter_mut().zip(plain) {
            **v = p;
        }
        d0
    };
    if let Ok(mut g) = DROPPED.lock() {
        for b in dropped {
            if !g.contains(&b) {
                g.push(b);
            }
        }
    }
}

/// 版面太窄時依序拿掉的按鈕（越前面越先拿掉）
const DROP_ORDER: &[Btn] = &[Btn::Danmaku, Btn::Chapters, Btn::Shuffle, Btn::Mini, Btn::Loop, Btn::Dl, Btn::Audio, Btn::Speed, Btn::Info, Btn::Shot, Btn::Sub, Btn::Rew, Btn::Ff, Btn::Menu, Btn::Stop, Btn::Open, Btn::Settings, Btn::List];

/// 從 slots 中拿掉按鈕直到總寬度 ≤ avail
fn fit(mut left: Vec<Slot>, mut right: Vec<Slot>, avail: i32, dpi: u32) -> (Vec<Slot>, Vec<Slot>) {
    if !has_chapters() {
        left.retain(|s| *s != Slot::B(Btn::Chapters));
        right.retain(|s| *s != Slot::B(Btn::Chapters));
    }
    if let Ok(h) = HIDDEN.lock() {
        left.retain(|s| !matches!(s, Slot::B(b) if h.contains(b)));
        right.retain(|s| !matches!(s, Slot::B(b) if h.contains(b) && *b != Btn::Mute) && !(matches!(s, Slot::Vol | Slot::VolText) && h.contains(&Btn::Mute)));
    }
    fit_with_more(&mut [&mut left, &mut right], avail, dpi);
    let total = |l: &Vec<Slot>, r: &Vec<Slot>| l.iter().chain(r.iter()).map(|s| slot_w(*s, dpi)).sum::<i32>();
    if total(&left, &right) > avail {
        right.retain(|s| *s != Slot::VolText);
    }
    (left, right)
}

fn layout(w: i32, h: i32, dpi: u32) -> Layout {
    // 重新排版：被擠掉的按鈕重新算
    if let Ok(mut g) = DROPPED.lock() {
        g.clear();
    }
    let th = cur_theme();
    let s = |v: i32| sc(v, dpi);
    let panel = if th.float && !overlay() { rect(s(10), s(6), w - s(10), h - s(8)) } else { rect(0, 0, w, h) };
    let th_h = s(th.track_h).max(2);
    if th.compact {
        return layout_compact(panel, dpi, th_h);
    }
    match th.bar {
        theme::BAR_WMP => return layout_wmp(panel, dpi, th_h),
        theme::BAR_YT | theme::BAR_BILI => return layout_yt(panel, dpi, th_h, th.bar == theme::BAR_BILI),
        theme::BAR_MODERN => return layout_modern(panel, dpi, th_h),
        theme::BAR_POT => return layout_pot(panel, dpi, th_h),
        theme::BAR_IINA => return layout_iina(panel, dpi, th_h, false),
        theme::BAR_AMBER => return layout_iina(panel, dpi, th_h, true),
        theme::BAR_ACG => return layout_acg(panel, dpi, th_h, s(th.radius)),
        _ => {}
    }
    let pad = s(10);
    let (px, py) = (panel.left, panel.top);
    let pw = panel.right - panel.left;
    let seek = rect(px + pad, py + s(2), px + pw - pad, py + s(22));
    let cy = (seek.top + seek.bottom) / 2;
    let track = rect(seek.left, cy - th_h / 2, seek.right, cy - th_h / 2 + th_h);
    let y0 = py + s(24);
    let y1 = (y0 + s(34)).min(panel.bottom);
    let left = vec![Slot::B(Btn::Open), Slot::B(Btn::Prev), Slot::B(Btn::Rew), Slot::B(Btn::Stop), Slot::B(Btn::Play), Slot::B(Btn::Ff), Slot::B(Btn::Next)];
    let right = vec![
        Slot::B(Btn::Info),
        Slot::B(Btn::Chapters),
        Slot::B(Btn::Shot), Slot::B(Btn::Dl),
        Slot::B(Btn::Sub), Slot::B(Btn::Danmaku),
        Slot::B(Btn::Audio),
        Slot::B(Btn::Speed),
        Slot::B(Btn::Loop),
        Slot::B(Btn::Shuffle),
        Slot::B(Btn::Mute),
        Slot::Vol,
        Slot::VolText,
        Slot::B(Btn::List),
        Slot::B(Btn::Settings),
        Slot::B(Btn::More), Slot::B(Btn::Full),
    ];
    let (left, right) = fit(left, right, pw - pad * 2 - s(160), dpi);
    let mut l = Layout { panel, seek, track, btns: Vec::new(), time: rect(0, 0, 0, 0), time2: None, vol: rect(0, 0, 0, 0), vol_track: rect(0, 0, 0, 0), vol_text: None, compact: false, title: None, play_circle: th.bar == theme::BAR_GOM, modern: false, pot: false, iina: false, art: None };
    let mut x = px + pad - s(4);
    for sl in &left {
        let wd = slot_w(*sl, dpi);
        if let Slot::B(b) = sl {
            l.btns.push((*b, rect(x, y0, x + wd, y1)));
        }
        x += wd;
    }
    let time_left = x + s(8);
    let mut rx = panel.right - pad + s(4);
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        let r = rect(rx - wd, y0, rx, y1);
        place(&mut l, *sl, r, th_h);
        rx -= wd;
    }
    l.time = rect(time_left, y0, rx.max(time_left), y1);
    l
}

fn place(l: &mut Layout, sl: Slot, r: RECT, th_h: i32) {
    match sl {
        Slot::B(b) => l.btns.push((b, r)),
        Slot::Vol => {
            let vy = (r.top + r.bottom) / 2;
            l.vol = r;
            l.vol_track = rect(r.left + 2, vy - th_h / 2, r.right - 4, vy - th_h / 2 + th_h);
        }
        Slot::VolText => l.vol_text = Some(r),
    }
}

/// IINA／蘋果風格：☰ ⏮ ▶ ⏭  00:00 ━━━━━ 1:23:45  📷 字 音 1.0x 🔁 🔀 🔊 ━━  ☰ ⛶
fn layout_compact(panel: RECT, dpi: u32, th_h: i32) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let pad = s(8);
    let bsz = s(34);
    let cy = (panel.top + panel.bottom) / 2;
    let (y0, y1) = (cy - bsz / 2, cy + bsz / 2);
    let left = vec![Slot::B(Btn::Menu), Slot::B(Btn::Prev), Slot::B(Btn::Rew), Slot::B(Btn::Play), Slot::B(Btn::Ff), Slot::B(Btn::Next)];
    let right = vec![
        Slot::B(Btn::Chapters),
        Slot::B(Btn::Shot), Slot::B(Btn::Dl),
        Slot::B(Btn::Sub), Slot::B(Btn::Danmaku),
        Slot::B(Btn::Audio),
        Slot::B(Btn::Speed),
        Slot::B(Btn::Loop),
        Slot::B(Btn::Shuffle),
        Slot::B(Btn::Mute),
        Slot::Vol,
        Slot::B(Btn::List),
        Slot::B(Btn::More), Slot::B(Btn::Full),
    ];
    let pw = panel.right - panel.left;
    let (left, right) = fit(left, right, pw - pad * 2 - s(150) - s(140), dpi);
    let mut l = Layout { panel, seek: rect(0, 0, 0, 0), track: rect(0, 0, 0, 0), btns: Vec::new(), time: rect(0, 0, 0, 0), time2: None, vol: rect(0, 0, 0, 0), vol_track: rect(0, 0, 0, 0), vol_text: None, compact: true, title: None, play_circle: false, modern: false, pot: false, iina: false, art: None };
    let mut x = panel.left + pad;
    for sl in &left {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), th_h);
        x += wd;
    }
    l.time = rect(x + s(6), y0, x + s(70), y1);
    let mut rx = panel.right - pad;
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(rx - wd, y0, rx, y1), th_h);
        rx -= wd;
    }
    rx -= s(6);
    let time2 = rect(rx - s(64), y0, rx, y1);
    l.seek = rect(l.time.right + s(4), panel.top, time2.left - s(8), panel.bottom);
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right.max(l.seek.left + 1), cy - th_h / 2 + th_h);
    l.time2 = Some(time2);
    l
}

fn empty(panel: RECT, play_circle: bool) -> Layout {
    let z = rect(0, 0, 0, 0);
    Layout { panel, seek: z, track: z, btns: Vec::new(), time: z, time2: None, vol: z, vol_track: z, vol_text: None, compact: false, title: None, play_circle, modern: false, pot: false, iina: false, art: None }
}

/// Windows 媒體播放器：上排「時間 ━━━━ 總長」，下排左邊標題、中間大圓形播放鈕、右邊音量等
fn layout_wmp(panel: RECT, dpi: u32, th_h: i32) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let pad = s(14);
    let mut l = empty(panel, true);
    let (px, pw) = (panel.left, panel.right - panel.left);
    let sy = panel.top + s(4);
    l.time = rect(px + pad, sy, px + pad + s(60), sy + s(22));
    let t2 = rect(panel.right - pad - s(60), sy, panel.right - pad, sy + s(22));
    l.time2 = Some(t2);
    l.seek = rect(l.time.right + s(8), sy, t2.left - s(8), sy + s(22));
    let cy = (l.seek.top + l.seek.bottom) / 2;
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right, cy - th_h / 2 + th_h);
    let y0 = sy + s(26);
    let y1 = (y0 + s(52)).min(panel.bottom - s(2));
    let center = vec![Slot::B(Btn::Shuffle), Slot::B(Btn::Stop), Slot::B(Btn::Prev), Slot::B(Btn::Rew), Slot::B(Btn::Play), Slot::B(Btn::Ff), Slot::B(Btn::Next), Slot::B(Btn::Loop)];
    let right = vec![Slot::B(Btn::Chapters), Slot::B(Btn::Info), Slot::B(Btn::Shot), Slot::B(Btn::Dl), Slot::B(Btn::Sub), Slot::B(Btn::Danmaku), Slot::B(Btn::Audio), Slot::B(Btn::Mute), Slot::Vol, Slot::B(Btn::List), Slot::B(Btn::Mini), Slot::B(Btn::More), Slot::B(Btn::Full)];
    let cw: i32 = center.iter().map(|x| slot_w(*x, dpi)).sum();
    let (_, right) = fit(Vec::new(), right, (pw / 2 - cw / 2 - pad).max(s(80)), dpi);
    let mut x = px + (pw - cw) / 2;
    for sl in &center {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), th_h);
        x += wd;
    }
    let mut rx = panel.right - pad;
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(rx - wd, y0 + s(8), rx, y1 - s(8)), th_h);
        rx -= wd;
    }
    let tl = px + pad;
    let tr_ = px + (pw - cw) / 2 - s(12);
    if tr_ > tl + s(60) {
        l.title = Some(rect(tl, y0, tr_, y1));
    }
    l
}

/// YouTube／B 站：上方細進度條，下排左邊播放、下一個、音量、時間，右邊字幕、速度、設定、迷你、全螢幕
fn layout_yt(panel: RECT, dpi: u32, th_h: i32, bili: bool) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let pad = s(12);
    let mut l = empty(panel, false);
    let (px, pw) = (panel.left, panel.right - panel.left);
    l.seek = rect(px + pad, panel.top, panel.right - pad, panel.top + s(14));
    let cy = (l.seek.top + l.seek.bottom) / 2;
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right, cy - th_h / 2 + th_h);
    let y0 = panel.top + s(14);
    let y1 = (y0 + s(38)).min(panel.bottom);
    let (left, right) = if bili {
        (
            vec![Slot::B(Btn::Play), Slot::B(Btn::Rew), Slot::B(Btn::Ff), Slot::B(Btn::Next)],
            vec![Slot::B(Btn::Chapters), Slot::B(Btn::Speed), Slot::B(Btn::Shot), Slot::B(Btn::Dl), Slot::B(Btn::Sub), Slot::B(Btn::Danmaku), Slot::B(Btn::Mute), Slot::Vol, Slot::B(Btn::Settings), Slot::B(Btn::List), Slot::B(Btn::Mini), Slot::B(Btn::More), Slot::B(Btn::Full)],
        )
    } else {
        (
            vec![Slot::B(Btn::Prev), Slot::B(Btn::Rew), Slot::B(Btn::Play), Slot::B(Btn::Ff), Slot::B(Btn::Next), Slot::B(Btn::Mute), Slot::Vol],
            vec![Slot::B(Btn::Chapters), Slot::B(Btn::Shot), Slot::B(Btn::Dl), Slot::B(Btn::Sub), Slot::B(Btn::Danmaku), Slot::B(Btn::Speed), Slot::B(Btn::Settings), Slot::B(Btn::List), Slot::B(Btn::Mini), Slot::B(Btn::More), Slot::B(Btn::Full)],
        )
    };
    let (left, right) = fit(left, right, pw - pad * 2 - s(120), dpi);
    let mut x = px + pad - s(4);
    for sl in &left {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), th_h);
        x += wd;
    }
    let mut rx = panel.right - pad + s(4);
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(rx - wd, y0, rx, y1), th_h);
        rx -= wd;
    }
    l.time = rect(x + s(10), y0, rx.max(x + s(10)), y1);
    l
}

/// 現代樣式：大標題／細進度條（章節標記）／兩側時間／左：音軌字幕　中：播放控制　右：資訊全螢幕
fn layout_modern(panel: RECT, dpi: u32, th_h: i32) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let pad = s(18);
    let mut l = empty(panel, false);
    l.modern = true;
    let (px, pw) = (panel.left, panel.right - panel.left);
    let top = panel.top + s(4);
    l.title = Some(rect(px + pad, top, panel.right - pad, top + s(34)));
    let sy = top + s(36);
    l.seek = rect(px + pad, sy, panel.right - pad, sy + s(16));
    let cy = (l.seek.top + l.seek.bottom) / 2;
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right, cy - th_h / 2 + th_h);
    let ty = sy + s(16);
    l.time = rect(px + pad, ty, px + pad + s(160), ty + s(20));
    l.time2 = Some(rect(panel.right - pad - s(160), ty, panel.right - pad, ty + s(20)));
    let y0 = ty + s(22);
    let y1 = (y0 + s(40)).min(panel.bottom);
    let mut center = vec![Slot::B(Btn::Prev), Slot::B(Btn::Rew), Slot::B(Btn::Back5), Slot::B(Btn::Play), Slot::B(Btn::Fwd5), Slot::B(Btn::Ff), Slot::B(Btn::Next)];
    if let Ok(h) = HIDDEN.lock() {
        center.retain(|s| !matches!(s, Slot::B(b) if h.contains(b) && *b != Btn::Play));
    }
    let cw: i32 = center.iter().map(|x| slot_w(*x, dpi)).sum();
    // 左右兩側各自用中間以外的空間
    let side = (pw - cw) / 2 - pad - s(4);
    let left = fit_side(vec![Slot::B(Btn::Audio), Slot::B(Btn::Sub), Slot::B(Btn::Danmaku), Slot::B(Btn::Mute), Slot::Vol], side, dpi);
    let right = fit_side([Btn::Chapters, Btn::Shot, Btn::Dl, Btn::Info, Btn::List, Btn::Settings, Btn::More, Btn::Full].into_iter().map(Slot::B).collect(), side, dpi);
    let mut x = px + (pw - cw) / 2;
    for sl in &center {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), th_h);
        x += wd;
    }
    let mut lx = px + pad - s(6);
    for sl in &left {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(lx, y0, lx + wd, y1), th_h);
        lx += wd;
    }
    let mut rx = panel.right - pad + s(6);
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(rx - wd, y0, rx, y1), th_h);
        rx -= wd;
    }
    l
}

/// PotPlayer 預設外觀
/// 第一列：━━━━━━━━━━ 進度條 ━━━━━━━━━━  🔊 ━━●
/// 第二列：▶ ■ ⏮ ⏭ ⏏  00:01:23 / 00:24:00          字 音 📷 1.0x 🔁 ☰ ⚙ ⛶
fn layout_pot(panel: RECT, dpi: u32, th_h: i32) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let pad = s(8);
    let mut l = empty(panel, false);
    l.pot = true;
    let (px, pw) = (panel.left, panel.right - panel.left);
    // 第一列：音量在右邊
    let r1 = (panel.top + s(2), panel.top + s(24));
    let mut rx = panel.right - pad;
    let hide_vol = btn_hidden(Btn::Mute);
    if !hide_vol {
        let vw = slot_w(Slot::Vol, dpi);
        place(&mut l, Slot::Vol, rect(rx - vw, r1.0, rx, r1.1), th_h.min(s(3)).max(2));
        rx -= vw + s(2);
        let mw = s(26);
        l.btns.push((Btn::Mute, rect(rx - mw, r1.0, rx, r1.1)));
        rx -= mw + s(10);
    }
    l.seek = rect(px + pad, r1.0, rx, r1.1);
    let cy = (r1.0 + r1.1) / 2;
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right, cy - th_h / 2 + th_h);
    // 第二列
    let y0 = r1.1 + s(2);
    let y1 = (y0 + s(32)).min(panel.bottom);
    let (left, right) = fit(
        vec![Slot::B(Btn::Play), Slot::B(Btn::Stop), Slot::B(Btn::Prev), Slot::B(Btn::Next), Slot::B(Btn::Open)],
        vec![
            Slot::B(Btn::Chapters),
            Slot::B(Btn::Sub), Slot::B(Btn::Danmaku),
            Slot::B(Btn::Audio),
            Slot::B(Btn::Shot), Slot::B(Btn::Dl),
            Slot::B(Btn::Speed),
            Slot::B(Btn::Loop),
            Slot::B(Btn::Info),
            Slot::B(Btn::List),
            Slot::B(Btn::Settings),
            Slot::B(Btn::More), Slot::B(Btn::Full),
        ],
        pw - pad * 2 - s(170),
        dpi,
    );
    let mut x = px + pad - s(4);
    for sl in &left {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), th_h);
        x += wd;
    }
    let time_left = x + s(8);
    let mut rx = panel.right - pad + s(4);
    for sl in right.iter().rev() {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(rx - wd, y0, rx, y1), th_h);
        rx -= wd;
    }
    l.time = rect(time_left, y0, rx.max(time_left), y1);
    l
}

/// IINA 中間那組（固定置中）
const IINA_CENTER: &[Btn] = &[Btn::Prev, Btn::Rew, Btn::Play, Btn::Ff, Btn::Next];

/// 一側的按鈕放不下時，依 DROP_ORDER 拿掉，直到寬度 ≤ avail
fn fit_side(mut v: Vec<Slot>, avail: i32, dpi: u32) -> Vec<Slot> {
    if !has_chapters() {
        v.retain(|s| *s != Slot::B(Btn::Chapters));
    }
    v.retain(|s| match s {
        Slot::B(Btn::Mute) => true,
        Slot::B(b) => !btn_hidden(*b),
        Slot::Vol | Slot::VolText => !btn_hidden(Btn::Mute),
    });
    if btn_hidden(Btn::Mute) {
        v.retain(|s| *s != Slot::B(Btn::Mute));
    }
    let total = |v: &Vec<Slot>| v.iter().map(|s| slot_w(*s, dpi)).sum::<i32>();
    fit_with_more(&mut [&mut v], avail, dpi);
    if total(&v) > avail {
        v.retain(|s| *s != Slot::VolText);
    }
    if total(&v) > avail {
        v.retain(|s| *s != Slot::Vol);
    }
    v
}

/// IINA（置中樣式，所有按鈕都在，寬度拉滿）：
/// 第一列：📂 ⏹ ⓘ ≡ 📷 🔊 ━━●      ⏮ ⏪  ▶  ⏩ ⏭      字 音 1.0x 🔁 🔀 ☰ ⚙ ⛶
/// 第二列：00:24:24 ━━━━━━━━━━━━━━━━━━━━━━━━━━━━━ 00:00:03
/// full＝琥珀（預設）版：所有按鈕；否則是 IINA 原本的精簡按鈕（音量｜⏪ ▶ ⏩｜設定 清單 全螢幕）
fn layout_iina(panel: RECT, dpi: u32, th_h: i32, full: bool) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let mut l = empty(panel, false);
    l.iina = true;
    let pad = s(16);
    let cx = (panel.left + panel.right) / 2;
    let y0 = panel.top + s(8);
    let y1 = y0 + s(42);
    let vth = th_h.min(s(3)).max(2);
    // 中間：⏮ ⏪ ▶ ⏩ ⏭（播放鍵一定在）
    let center_btns: &[Btn] = if full { IINA_CENTER } else { &[Btn::Rew, Btn::Play, Btn::Ff] };
    let center: Vec<Slot> = center_btns.iter().copied().filter(|b| *b == Btn::Play || !btn_hidden(*b)).map(Slot::B).collect();
    let cw: i32 = center.iter().map(|x| slot_w(*x, dpi)).sum();
    let mut x = cx - cw / 2;
    for sl in &center {
        let wd = slot_w(*sl, dpi);
        place(&mut l, *sl, rect(x, y0, x + wd, y1), vth);
        x += wd;
    }
    let side = ((panel.right - panel.left) - cw) / 2 - pad - s(8);
    // 左邊：開啟、停止、資訊、章節、截圖、音量（左右分配差不多寬，原本預設版型的按鈕才都放得下）
    let left_v = if full {
        vec![Slot::B(Btn::Open), Slot::B(Btn::Stop), Slot::B(Btn::Info), Slot::B(Btn::Chapters), Slot::B(Btn::Shot), Slot::B(Btn::Mute), Slot::Vol, Slot::VolText]
    } else {
        vec![Slot::B(Btn::Mute), Slot::Vol]
    };
    let left = fit_side(left_v, side, dpi);
    let mut lx = panel.left + pad - s(6);
    for sl in left {
        let wd = slot_w(sl, dpi);
        place(&mut l, sl, rect(lx, y0, lx + wd, y1), vth);
        lx += wd;
    }
    // 右邊：下載、字幕、音軌、速度、循環、隨機、清單、設定、全螢幕
    // （下載放右邊：左邊有音量滑桿，視窗不夠寬時它會第一個被擠掉）
    let right_b: Vec<Btn> = if full {
        vec![Btn::Dl, Btn::Sub, Btn::Danmaku, Btn::Audio, Btn::Speed, Btn::Loop, Btn::Shuffle, Btn::List, Btn::Settings, Btn::More, Btn::Full]
    } else {
        vec![Btn::Shot, Btn::Dl, Btn::Settings, Btn::List, Btn::More, Btn::Full]
    };
    let right = fit_side(right_b.into_iter().map(Slot::B).collect(), side, dpi);
    let mut rx = panel.right - pad + s(6);
    for sl in right.into_iter().rev() {
        let wd = slot_w(sl, dpi);
        place(&mut l, sl, rect(rx - wd, y0, rx, y1), vth);
        rx -= wd;
    }
    // 第二列：時間＋進度條
    let ty0 = y1 + s(2);
    let ty1 = (ty0 + s(22)).min(panel.bottom - s(4));
    let tw = s(78);
    l.time = rect(panel.left + pad - s(4), ty0, panel.left + pad - s(4) + tw, ty1);
    l.time2 = Some(rect(panel.right - pad + s(4) - tw, ty0, panel.right - pad + s(4), ty1));
    l.seek = rect(l.time.right + s(6), ty0, l.time2.unwrap().left - s(6), ty1);
    let cy = (ty0 + ty1) / 2;
    l.track = rect(l.seek.left, cy - th_h / 2, l.seek.right, cy - th_h / 2 + th_h);
    l
}

/// ACG 磨砂（浮動圓角面板）
/// 上緣：細進度條
/// 下面：[圖示] 標題／時間        🔀 ⏹ ⏮ ⏪ (▶) ⏩ ⏭ 🔁        字 音 1.0x 🔊 ━━ ☰ ⚙ ⛶
fn layout_acg(panel: RECT, dpi: u32, th_h: i32, rad: i32) -> Layout {
    let s = |v: i32| sc(v, dpi);
    let mut l = empty(panel, true);
    let pad = s(14);
    let inset = rad.max(s(8));
    l.seek = rect(panel.left + inset, panel.top, panel.right - inset, panel.top + s(16));
    let ty = panel.top + s(7);
    l.track = rect(l.seek.left, ty, l.seek.right, ty + th_h);
    let y0 = panel.top + s(16);
    let y1 = (y0 + s(50)).min(panel.bottom - s(4));
    let center: Vec<Slot> = [Btn::Shuffle, Btn::Stop, Btn::Prev, Btn::Rew, Btn::Play, Btn::Ff, Btn::Next, Btn::Loop].into_iter().filter(|b| *b == Btn::Play || !btn_hidden(*b)).map(Slot::B).collect();
    // 視窗很窄時中間只留基本按鈕
    let pw = panel.right - panel.left;
    let center = if pw < s(620) { center.into_iter().filter(|x| matches!(x, Slot::B(Btn::Prev | Btn::Play | Btn::Next))).collect() } else { center };
    let cw: i32 = center.iter().map(|x| slot_w(*x, dpi)).sum();
    let cx0 = panel.left + (pw - cw) / 2;
    let mut x = cx0;
    for sl in &center {
        let wd = slot_w(*sl, dpi);
        let r = if *sl == Slot::B(Btn::Play) { rect(x, y0, x + wd, y1) } else { rect(x, y0 + s(8), x + wd, y1 - s(8)) };
        place(&mut l, *sl, r, th_h);
        x += wd;
    }
    let right = [Btn::Chapters, Btn::Info, Btn::Shot, Btn::Dl, Btn::Sub, Btn::Danmaku, Btn::Audio, Btn::Speed, Btn::Mute].into_iter().map(Slot::B).chain([Slot::Vol, Slot::VolText]).chain([Btn::List, Btn::Settings, Btn::Mini, Btn::More, Btn::Full].into_iter().map(Slot::B)).collect();
    let mut rx = panel.right - pad + s(6);
    for sl in fit_side(right, rx - x - s(2), dpi).into_iter().rev() {
        let wd = slot_w(sl, dpi);
        place(&mut l, sl, rect(rx - wd, y0 + s(8), rx, y1 - s(8)), th_h.min(s(4)));
        rx -= wd;
    }
    // 左邊：小圖示、標題、時間
    let avail = cx0 - s(10) - (panel.left + pad);
    let mut tl = panel.left + pad;
    if avail >= s(140) {
        let a = s(42);
        let ay = (y0 + y1 - a) / 2;
        l.art = Some(rect(tl, ay, tl + a, ay + a));
        tl += a + s(10);
    }
    let mid = (y0 + y1) / 2;
    if cx0 - s(10) - tl >= s(60) {
        l.title = Some(rect(tl, mid - s(20), cx0 - s(10), mid));
        l.time = rect(tl, mid, cx0 - s(10), mid + s(20));
    }
    l
}

fn client(h: HWND) -> (i32, i32) {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h, &mut rc) };
    (rc.right, rc.bottom)
}

fn hit(l: &Layout, x: i32, y: i32) -> Elem {
    if pt_in(&l.seek, x, y) {
        // 直播不能拖進度
        if crate::live::active() {
            return Elem::None;
        }
        return Elem::Seek;
    }
    if pt_in(&l.vol, x, y) {
        return Elem::Vol;
    }
    if pt_in(&l.time, x, y) || l.time2.as_ref().is_some_and(|r| pt_in(r, x, y)) {
        return Elem::Time;
    }
    for (b, r) in &l.btns {
        if pt_in(r, x, y) {
            return Elem::Btn(*b);
        }
    }
    Elem::None
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(bar_proc),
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
    unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            10,
            10,
            parent,
            null_mut(),
            hinst,
            null(),
        )
    }
}

unsafe fn fill(dc: HDC, r: &RECT, c: COLORREF) {
    let b = CreateSolidBrush(c);
    FillRect(dc, r, b);
    DeleteObject(b as _);
}

/// 畫一行文字。省略號自己算（DrawTextW 的 DT_END_ELLIPSIS 在部分系統／字型下會當掉）
unsafe fn text(dc: HDC, s: &str, r: &RECT, c: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    let mut t: Vec<u16> = s.chars().filter(|ch| !ch.is_control()).take(400).collect::<String>().encode_utf16().collect();
    let avail = r.right - r.left;
    if t.is_empty() || avail <= 0 {
        return;
    }
    if fmt & DT_END_ELLIPSIS != 0 {
        let width = |v: &[u16]| {
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, v.as_ptr(), v.len() as i32, &mut sz);
            sz.cx
        };
        if !t.is_empty() && width(&t) > avail {
            let dots: [u16; 1] = [0x2026];
            let (mut lo, mut hi) = (0usize, t.len());
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                let mut v = t[..mid].to_vec();
                v.extend_from_slice(&dots);
                if width(&v) <= avail {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            // 不要切在代理對中間
            let mut cut = lo;
            if cut > 0 && (0xD800..0xDC00).contains(&t[cut - 1]) {
                cut -= 1;
            }
            t.truncate(cut);
            t.push(0x2026);
        }
    }
    let mut rc = *r;
    SetTextColor(dc, c);
    t.push(0);
    let f = (fmt & !DT_END_ELLIPSIS & !DT_PATH_ELLIPSIS & !DT_WORD_ELLIPSIS) | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX;
    DrawTextW(dc, t.as_ptr(), (t.len() - 1) as i32, &mut rc, f);
}

/// 圓角主題用 GDI+ 畫反鋸齒圓角，其餘直接填色
fn shape(g: Option<&G>, dc: HDC, r: &RECT, radius: i32, c: COLORREF) {
    match g {
        Some(g) if radius > 0 => g.round_rect(r, radius, argb(c, 255)),
        _ => unsafe { fill(dc, r, c) },
    }
}

/// 繪製用的狀態快照
struct Snap {
    duration: f64,
    time: f64,
    title: String,
    speed: f64,
    loop_file: bool,
    loop_list: bool,
    volume: f64,
    mute: bool,
    paused: bool,
    idle: bool,
    bar: BarUi,
}

unsafe fn paint(h: HWND) {
    crate::app::step("bar_paint");
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(h, &mut ps);
    let (w, ht) = client(h);
    let dpi = dpi_of(h);
    let dc = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w.max(1), ht.max(1));
    let oldb = SelectObject(dc, bmp as _);
    crate::app::step("bar_fonts");
    let (tf, icf, big) = fonts(dpi);
    crate::app::step("bar_draw");
    SetBkMode(dc, TRANSPARENT as _);

    let th = cur_theme();
    let l = layout(w, ht, dpi);
    let rad = sc(th.radius, dpi);
    let ov = overlay();
    fill(dc, &rect(0, 0, w, ht), if th.float && !ov { th.outer } else { th.bar_bg });
    if th.glass && th.float && !ov {
        crate::glass::backdrop(dc, h, &rect(0, 0, w, ht));
    }
    {
        let g = G::new(dc);
        let g = g.as_ref();
        if th.glass {
            // 懸浮在影片上時視窗本身已經切成圓角，整塊貼滿
            crate::glass::card(dc, g, h, &l.panel, if th.float && !ov { rad.max(1) } else { 0 });
        } else if th.float && !ov {
            shape(g, dc, &l.panel, rad.max(1), th.bar_bg);
            if let Some(g) = g {
                // 細邊框讓面板在同色背景上也看得出來
                g.round_outline(&l.panel, rad.max(1), argb(th.hover, 255), 1.0);
            }
        }
        let track_rad = if th.radius > 0 { (l.track.bottom - l.track.top) / 2 } else { 0 };
        let btn_rad = rad.min(sc(17, dpi));

        // 先複製一份狀態再畫：畫字時系統可能處理其他訊息（重入），不能一直借用 STATE
        let snap = STATE.with(|s| {
            s.try_borrow().ok().map(|s| Snap {
                duration: s.duration,
                time: s.time,
                title: s.title.clone(),
                speed: s.speed,
                loop_file: s.loop_file,
                loop_list: s.loop_list,
                volume: s.volume,
                mute: s.mute,
                paused: s.paused,
                idle: s.idle,
                bar: s.bar.clone(),
            })
        });
        (|| {
            let Some(s) = snap.as_ref() else { return };
            let ui = &s.bar;
            // 進度條
            shape(g, dc, &l.track, track_rad, th.track);
            if crate::live::active() {
                // 直播：進度條整條填滿，不顯示會一直跑的進度點
                shape(g, dc, &l.track, track_rad, th.accent);
            } else if s.duration > 0.0 {
                let t = ui.drag_seek.unwrap_or(s.time);
                let frac = (t / s.duration).clamp(0.0, 1.0);
                let px = l.track.left + ((l.track.right - l.track.left) as f64 * frac) as i32;
                let mut played = l.track;
                played.right = px.max(played.left + track_rad * 2);
                if px > l.track.left {
                    shape(g, dc, &played, track_rad, th.accent);
                }
                // 缺少的區段（下載到一半或受損的檔案）
                let holes = crate::partial::holes();
                if !holes.is_empty() {
                    let tw = (l.track.right - l.track.left) as f64;
                    let c = crate::gfx::mix(th.bar_bg, 0x0048_48E6, 0.8);
                    for (a, b) in holes {
                        let x0 = l.track.left + (tw * a) as i32;
                        let x1 = (l.track.left + (tw * b) as i32).max(x0 + sc(2, dpi)).min(l.track.right);
                        fill(dc, &rect(x0, l.track.top, x1, l.track.bottom), c);
                    }
                }
                // 章節分段標記
                let marks = chapter_marks();
                if marks.len() > 1 {
                    let tw = (l.track.right - l.track.left) as f64;
                    let mw = sc(2, dpi).max(2);
                    let ext = sc(2, dpi);
                    for t in marks.iter().skip(1) {
                        if *t <= 0.0 || *t >= s.duration {
                            continue;
                        }
                        let x = l.track.left + (tw * t / s.duration) as i32;
                        fill(dc, &rect(x - mw / 2, l.track.top - ext, x - mw / 2 + mw, l.track.bottom + ext), th.bar_bg);
                    }
                }
                let show_knob = th.knob == 1 || ui.hover == Elem::Seek || ui.drag_seek.is_some();
                if show_knob {
                    let r = sc(6, dpi).max((l.track.bottom - l.track.top) + sc(2, dpi));
                    let cy = (l.track.top + l.track.bottom) / 2;
                    match g {
                        Some(g) => {
                            g.circle(px, cy + 1, r + 1, argb(0, 40));
                            g.circle(px, cy, r, argb(if th.knob == 1 { th.accent } else { th.bar_icon }, 255));
                        }
                        None => {
                            let br = CreateSolidBrush(th.bar_icon);
                            let ob = SelectObject(dc, br as _);
                            let op = SelectObject(dc, GetStockObject(NULL_PEN));
                            Ellipse(dc, px - r, cy - r, px + r, cy + r);
                            SelectObject(dc, op);
                            SelectObject(dc, ob);
                            DeleteObject(br as _);
                        }
                    }
                }
            }
            // 標題左邊的漸層小圖示
            let music = crate::music::active();
            let cover = if music { crate::music::cover() } else { None };
            if let (Some(a), Some(g), Some(c)) = (l.art, g, &cover) {
                crate::music::draw_cover(g, c, &a, sc(10, dpi));
            } else if let (Some(a), Some(g)) = (l.art, g) {
                g.round_gradient(&a, sc(10, dpi), argb(crate::gfx::mix(th.accent, 0x00FF_FFFF, 0.25), 255), argb(crate::gfx::mix(th.accent, th.glow[2], 0.7), 255));
                SelectObject(dc, big as _);
                text(dc, if music { "\u{E8D6}" } else { "\u{E8B2}" }, &a, 0x00FF_FFFF, DT_CENTER);
            }
            // 標題（Windows 媒體播放器版型）
            if let Some(tr_) = l.title {
                if l.modern {
                    let tfont = make_font(24, dpi, theme::font_face(&th));
                    SelectObject(dc, tfont as _);
                    text(dc, &s.title, &tr_, th.bar_text, DT_LEFT | DT_END_ELLIPSIS);
                    SelectObject(dc, tf as _);
                    DeleteObject(tfont as _);
                } else {
                    SelectObject(dc, tf as _);
                    // ACG：待機時顯示程式名稱，左邊才不會空一塊
                    let name = if l.art.is_some() && s.title.is_empty() { app_name() } else { crate::music::bar_title().filter(|_| l.art.is_some()).unwrap_or_else(|| s.title.clone()) };
                    text(dc, &name, &tr_, th.bar_text, DT_LEFT | DT_END_ELLIPSIS);
                }
            }
            // 按鈕
            for (b, r) in &l.btns {
                if l.play_circle && *b == Btn::Play {
                    // 強調色圓形播放鈕
                    let (cx, cy) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                    let rr = ((r.right - r.left).min(r.bottom - r.top) / 2 - sc(3, dpi)).max(sc(10, dpi));
                    let c = if ui.hover == Elem::Btn(*b) { crate::gfx::mix(th.accent, th.bar_text, 0.18) } else { th.accent };
                    if let Some(g) = g {
                        g.circle(cx, cy, rr, argb(c, 255));
                    }
                    let glyph = if s.paused || s.idle { "\u{E768}" } else { "\u{E769}" };
                    let lum = (c & 0xff) as f32 * 0.299 + ((c >> 8) & 0xff) as f32 * 0.587 + ((c >> 16) & 0xff) as f32 * 0.114;
                    SelectObject(dc, big as _);
                    text(dc, glyph, r, if lum < 150.0 { 0xFFFFFF } else { 0x000000 }, DT_CENTER);
                    continue;
                }
                let hov = ui.hover == Elem::Btn(*b);
                if hov && !l.pot {
                    let c = if ui.press == Elem::Btn(*b) { th.press } else { th.hover };
                    let mut hr = *r;
                    if l.compact {
                        let d = sc(3, dpi);
                        hr = rect(r.left + d, r.top + d, r.right - d, r.bottom - d);
                    }
                    match g.filter(|_| th.glass) {
                        // 磨砂底上用半透明的按鈕底色
                        Some(g) => g.round_rect(&hr, btn_rad, argb(th.accent, if ui.press == Elem::Btn(*b) { 80 } else { 46 })),
                        None => shape(g, dc, &hr, btn_rad, c),
                    }
                }
                let glyph = match b {
                    Btn::Open => "\u{E8E5}",
                    Btn::Prev => "\u{E892}",
                    Btn::Play if s.paused || s.idle => "\u{E768}",
                    Btn::Play => "\u{E769}",
                    Btn::Stop => "\u{E71A}",
                    Btn::Next => "\u{E893}",
                    Btn::Mute if s.mute => "\u{E74F}",
                    Btn::Mute => "\u{E767}",
                    Btn::List => "\u{E8FD}",
                    Btn::Settings => "\u{E713}",
                    Btn::Full if crate::app::is_fullscreen() => "\u{E73F}",
                    Btn::Full => "\u{E740}",
                    Btn::Menu => "\u{E700}",
                    Btn::Sub => "\u{E7F0}",
                    Btn::Danmaku => "\u{E8BD}",
                    Btn::More => "\u{E712}",
                    Btn::Audio => "\u{E8D6}",
                    Btn::Speed => "",
                    Btn::Loop if s.loop_file => "\u{E8ED}",
                    Btn::Loop => "\u{E8EE}",
                    Btn::Shuffle => "\u{E8B1}",
                    Btn::Shot => "\u{E722}",
                    Btn::Dl => "\u{E896}",
                    Btn::Info => "\u{E946}",
                    Btn::Mini => "\u{E8A7}",
                    Btn::Chapters => "\u{E8FD}",
                    Btn::Rew => "\u{EB9E}",
                    Btn::Back5 => "\u{E7A7}",
                    Btn::Fwd5 => "\u{E7A6}",
                    Btn::Ff => "\u{EB9D}",
                };
                if *b == Btn::Speed {
                    SelectObject(dc, tf as _);
                    let sp = if (s.speed - s.speed.round()).abs() < 0.001 { format!("{:.1}x", s.speed) } else { format!("{}x", (s.speed * 100.0).round() / 100.0) };
                    text(dc, &sp, r, if (s.speed - 1.0).abs() > 0.001 { th.accent } else { th.bar_icon }, DT_CENTER);
                    continue;
                }
                SelectObject(dc, if (l.compact || l.modern || l.iina) && *b == Btn::Play { big } else { icf } as _);
                let on = (*b == Btn::List && crate::playlist::visible())
                    || (*b == Btn::Loop && (s.loop_file || s.loop_list))
                    || (*b == Btn::Shuffle && SHUFFLED.load(std::sync::atomic::Ordering::Relaxed))
                    || (*b == Btn::Danmaku && crate::danmaku::on() && crate::danmaku::count() > 0);
                text(dc, glyph, r, if on || (l.pot && hov) { th.accent } else { th.bar_icon }, DT_CENTER);
            }
            // 時間
            SelectObject(dc, tf as _);
            let shown = ui.drag_seek.or(ui.hover_time);
            // 點時間切換：0＝正計時（已播放／總長）、1＝已播放／剩餘、2＝倒計時（剩餘／總長）
            let live = crate::live::active();
            let mode = if s.duration > 0.0 && !live { time_mode() } else { 0 };
            let cur_t = shown.unwrap_or(s.time);
            let rem = format!("-{}", fmt_time((s.duration - cur_t).max(0.0)));
            let (ta, tb) = match mode {
                1 => (fmt_time(cur_t), rem),
                2 => (rem, fmt_time(s.duration)),
                _ => (fmt_time(cur_t), if live { crate::lang::tr("live.badge") } else { fmt_time(s.duration) }),
            };
            match l.time2 {
                Some(t2) => {
                    if l.iina {
                        let ta = if mode == 0 { fmt_time_full(cur_t) } else { ta.clone() };
                        let tb = if mode == 0 && !live { fmt_time_full(s.duration) } else { tb.clone() };
                        text(dc, &ta, &l.time, th.accent, DT_CENTER);
                        text(dc, &tb, &t2, th.accent, DT_CENTER);
                    } else {
                        text(dc, &ta, &l.time, th.bar_text, if l.modern { DT_LEFT } else { DT_RIGHT });
                        text(dc, &tb, &t2, th.bar_text, if l.modern { DT_RIGHT } else { DT_LEFT });
                    }
                }
                None => {
                    let first = match mode {
                        2 => format!("-{}", fmt_time((s.duration - s.time).max(0.0))),
                        _ => fmt_time(s.time),
                    };
                    if l.pot {
                        // PotPlayer：目前時間亮色、「/ 總長」暗色
                        let a = match ui.hover_time {
                            Some(ht) => fmt_time_full(ht),
                            None if mode == 2 => format!("-{}", fmt_time_full((s.duration - s.time).max(0.0))),
                            None => fmt_time_full(s.time),
                        };
                        let b = format!(" / {}", if live { crate::lang::tr("live.badge") } else if mode == 1 { format!("-{}", fmt_time_full((s.duration - s.time).max(0.0))) } else { fmt_time_full(s.duration) });
                        let aw = text_w(dc, &a);
                        text(dc, &a, &l.time, if ui.hover_time.is_some() { th.accent } else { th.bar_text }, DT_LEFT);
                        let mut r2 = l.time;
                        r2.left += aw;
                        text(dc, &b, &r2, th.panel_dim, DT_LEFT);
                    } else {
                        let mut t = format!("{first} / {tb}");
                        if let Some(ht) = ui.hover_time {
                            t.push_str(&format!("　→ {}", fmt_time(ht)));
                        }
                        text(dc, &t, &l.time, th.bar_text, DT_LEFT);
                    }
                }
            }
            // 音量
            let vr_rad = if th.radius > 0 { (l.vol_track.bottom - l.vol_track.top) / 2 } else { 0 };
            shape(g, dc, &l.vol_track, vr_rad, th.track);
            let vf = (s.volume / 100.0).clamp(0.0, 1.0);
            let mut vr = l.vol_track;
            vr.right = vr.left + ((vr.right - vr.left) as f64 * vf) as i32;
            if vr.right > vr.left + vr_rad * 2 || vr_rad == 0 {
                shape(g, dc, &vr, vr_rad, if s.mute { th.panel_dim } else { th.accent });
            }
            if l.pot && l.vol_track.right > l.vol_track.left {
                // PotPlayer：音量條末端白色圓點
                if let Some(g) = g {
                    let cy = (l.vol_track.top + l.vol_track.bottom) / 2;
                    let x = l.vol_track.left + ((l.vol_track.right - l.vol_track.left) as f64 * vf) as i32;
                    g.circle(x, cy, sc(4, dpi), argb(th.bar_icon, 255));
                }
            }
            if let Some(vt) = l.vol_text {
                text(dc, &format!("{:.0}%", s.volume), &vt, th.bar_text, DT_LEFT);
            }
        })();
    }

    BitBlt(hdc, 0, 0, w, ht, dc, 0, 0, SRCCOPY);
    SelectObject(dc, oldb);
    DeleteObject(bmp as _);
    DeleteDC(dc);
    EndPaint(h, &ps);
}

fn seek_time(l: &Layout, x: i32, dur: f64) -> f64 {
    let w = (l.track.right - l.track.left).max(1) as f64;
    ((x - l.track.left) as f64 / w).clamp(0.0, 1.0) * dur
}

fn vol_at(l: &Layout, x: i32) -> f64 {
    let w = (l.vol_track.right - l.vol_track.left).max(1) as f64;
    (((x - l.vol_track.left) as f64 / w).clamp(0.0, 1.0) * 100.0).round()
}

/// 滑過進度條時在影片上方顯示縮圖（內建縮圖）
fn show_thumb(h: HWND, l: &Layout) {
    if !crate::appcfg::get().builtin_thumbs {
        return;
    }
    let (t, dur) = STATE.with(|s| {
        s.try_borrow()
            .map(|s| (s.bar.drag_seek.or(s.bar.hover_time), s.duration))
            .unwrap_or((None, 0.0))
    });
    let info = crate::thumb::info();
    let Some(t) = t.filter(|_| dur > 0.0 && !info.disabled) else {
        hide_thumb();
        return;
    };
    let mut vr: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(app::hvideo(), &mut vr) };
    let px = l.track.left + ((l.track.right - l.track.left) as f64 * (t / dur).clamp(0.0, 1.0)) as i32;
    let tx = (px as i64 - info.w / 2).clamp(0, (vr.right as i64 - info.w).max(0));
    // 控制列浮在影片上（全螢幕／懸浮）時，縮圖要放在控制列上方，不然會被蓋住
    let mut bottom = vr.bottom;
    unsafe {
        let hb = app::hbar();
        if IsWindowVisible(hb) != 0 {
            let mut br: RECT = std::mem::zeroed();
            GetWindowRect(hb, &mut br);
            let mut p = POINT { x: br.left, y: br.top };
            ScreenToClient(app::hvideo(), &mut p);
            if p.y > 0 && p.y < bottom {
                bottom = p.y;
            }
        }
    }
    let ty = (bottom as i64 - info.h - sc(10, dpi_of(h)) as i64).max(0);
    crate::thumb::request(t, tx, ty);
    with_state(|s| s.bar.thumb_shown = true);
}

fn hide_thumb() {
    let shown = STATE.with(|s| s.try_borrow_mut().map(|mut s| std::mem::replace(&mut s.bar.thumb_shown, false)).unwrap_or(false));
    if shown {
        crate::thumb::clear();
    }
}

static SHUFFLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 按下按鈕
fn press_btn(b: Btn) {
    let m = mpv();
    match b {
        Btn::Open => menu::run(menu::ID_OPEN),
        Btn::Prev => menu::run(menu::ID_PREV),
        Btn::Play => menu::run(menu::ID_PLAYPAUSE),
        Btn::Stop => menu::run(menu::ID_STOP),
        Btn::Next => menu::run(menu::ID_NEXT),
        Btn::Mute => menu::run(menu::ID_MUTE),
        Btn::List => menu::run(menu::ID_PLAYLIST),
        Btn::Settings => menu::run(menu::ID_SETTINGS),
        Btn::Full => menu::run(menu::ID_FULL),
        Btn::Menu => menu::show_context(),
        Btn::Sub => menu::show_tracks("sub"),
        Btn::Danmaku => crate::danmaku::toggle("dm_on", true),
        Btn::More => menu::show_bar_more(),
        Btn::Audio => menu::show_tracks("audio"),
        Btn::Speed => menu::show_speed(),
        Btn::Loop => {
            // 不循環 → 單曲循環 → 清單循環 → 不循環
            // 直接問 mpv 現在的值（不靠畫面用的快取，連按也不會亂）
            let on = |k: &str| m.get_str(k).is_some_and(|v| v != "no");
            let (lf, ll) = (on("loop-file"), on("loop-playlist"));
            let (nf, nl, key) = match (lf, ll) {
                (false, false) => ("inf", "no", "bar.loop_file"),
                (true, _) => ("no", "inf", "bar.loop_list"),
                (false, true) => ("no", "no", "bar.loop_off"),
            };
            m.cmd(&["set", "loop-file", nf]);
            m.cmd(&["set", "loop-playlist", nl]);
            m.cmd(&["show-text", &crate::lang::tr(key)]);
        }
        Btn::Shuffle => {
            let on = !SHUFFLED.load(std::sync::atomic::Ordering::Relaxed);
            SHUFFLED.store(on, std::sync::atomic::Ordering::Relaxed);
            m.cmd(&[if on { "playlist-shuffle" } else { "playlist-unshuffle" }]);
            m.cmd(&["show-text", &crate::lang::tr(if on { "bar.shuffle_on" } else { "bar.shuffle_off" })]);
        }
        Btn::Shot => crate::media::shot(true),
        Btn::Dl => crate::dl::quick(true),
        Btn::Info => crate::feats::show_media_info(),
        Btn::Chapters => menu::show_chapters(),
        Btn::Rew => m.cmd_str("osd-msg-bar seek -10"),
        Btn::Back5 => m.cmd_str("osd-msg-bar seek -5"),
        Btn::Fwd5 => m.cmd_str("osd-msg-bar seek 5"),
        Btn::Ff => m.cmd_str("osd-msg-bar seek 10"),
        Btn::Mini => app::toggle_mini(),
    }
}

thread_local! {
    static TIP: Cell<(HWND, Option<Btn>)> = const { Cell::new((null_mut(), None)) };
}

/// 滑過按鈕時顯示提示（追蹤式 tooltip，放在按鈕上方）
unsafe fn update_tip(h: HWND, l: &Layout, e: Elem) {
    let (mut tip, cur) = TIP.with(|t| t.get());
    let want = if let Elem::Btn(b) = e { Some(b) } else { None };
    if want == cur {
        return;
    }
    if tip.is_null() {
        tip = CreateWindowExW(
            WS_EX_TOPMOST,
            windows_sys::Win32::UI::Controls::TOOLTIPS_CLASSW,
            null(),
            WS_POPUP | windows_sys::Win32::UI::Controls::TTS_NOPREFIX | windows_sys::Win32::UI::Controls::TTS_ALWAYSTIP,
            0,
            0,
            0,
            0,
            h,
            null_mut(),
            null_mut(),
            null(),
        );
        let mut ti: windows_sys::Win32::UI::Controls::TTTOOLINFOW = std::mem::zeroed();
        ti.cbSize = std::mem::size_of::<windows_sys::Win32::UI::Controls::TTTOOLINFOW>() as u32;
        ti.uFlags = windows_sys::Win32::UI::Controls::TTF_TRACK | windows_sys::Win32::UI::Controls::TTF_ABSOLUTE;
        ti.hwnd = h;
        ti.uId = 1;
        let empty = w(" ");
        ti.lpszText = empty.as_ptr() as *mut u16;
        SendMessageW(tip, windows_sys::Win32::UI::Controls::TTM_ADDTOOLW, 0, &ti as *const _ as isize);
        crate::skin::skin_control(tip);
    }
    TIP.with(|t| t.set((tip, want)));
    let mut ti: windows_sys::Win32::UI::Controls::TTTOOLINFOW = std::mem::zeroed();
    ti.cbSize = std::mem::size_of::<windows_sys::Win32::UI::Controls::TTTOOLINFOW>() as u32;
    ti.hwnd = h;
    ti.uId = 1;
    let Some(b) = want else {
        SendMessageW(tip, windows_sys::Win32::UI::Controls::TTM_TRACKACTIVATE, 0, &ti as *const _ as isize);
        return;
    };
    let text = w(&crate::lang::tr(tip_key(b)));
    ti.lpszText = text.as_ptr() as *mut u16;
    SendMessageW(tip, windows_sys::Win32::UI::Controls::TTM_UPDATETIPTEXTW, 0, &ti as *const _ as isize);
    if let Some((_, r)) = l.btns.iter().find(|(x, _)| *x == b) {
        let mut pt = POINT { x: r.left, y: r.top };
        ClientToScreen(h, &mut pt);
        let y = (pt.y - sc(30, dpi_of(h))).max(0);
        SendMessageW(tip, windows_sys::Win32::UI::Controls::TTM_TRACKPOSITION, 0, ((y as u16 as isize) << 16) | (pt.x as u16 as isize));
    }
    SendMessageW(tip, windows_sys::Win32::UI::Controls::TTM_TRACKACTIVATE, 1, &ti as *const _ as isize);
}

/// 滑鼠移到按鈕上的提示文字
fn tip_key(b: Btn) -> &'static str {
    match b {
        Btn::Open => "bar.tip.open",
        Btn::Prev => "bar.tip.prev",
        Btn::Play => "bar.tip.play",
        Btn::Stop => "bar.tip.stop",
        Btn::Next => "bar.tip.next",
        Btn::Mute => "bar.tip.mute",
        Btn::List => "bar.tip.list",
        Btn::Settings => "bar.tip.settings",
        Btn::Full => "bar.tip.full",
        Btn::Menu => "bar.tip.menu",
        Btn::Sub => "bar.tip.sub",
        Btn::Danmaku => "bar.tip.danmaku",
        Btn::More => "bar.tip.more",
        Btn::Audio => "bar.tip.audio",
        Btn::Speed => "bar.tip.speed",
        Btn::Loop => "bar.tip.loop",
        Btn::Shuffle => "bar.tip.shuffle",
        Btn::Shot => "bar.tip.shot",
        Btn::Dl => "bar.tip.dl",
        Btn::Info => "bar.tip.info",
        Btn::Mini => "bar.tip.mini",
        Btn::Chapters => "bar.tip.chapters",
        Btn::Rew => "bar.tip.rew",
        Btn::Back5 => "bar.tip.back5",
        Btn::Fwd5 => "bar.tip.fwd5",
        Btn::Ff => "bar.tip.ff",
    }
}

unsafe extern "system" fn bar_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => match app::child_nchittest(lp) {
            Some(r) => r,
            None => DefWindowProcW(h, msg, wp, lp),
        },
        WM_PAINT => {
            paint(h);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            let (x, y) = (x_lparam(lp), y_lparam(lp));
            let (cw, chh) = client(h);
            let l = layout(cw, chh, dpi_of(h));
            let e = hit(&l, x, y);
            let need_track = with_state(|s| {
                let dur = s.duration;
                let ui = &mut s.bar;
                ui.hover = e;
                ui.hover_time = if e == Elem::Seek && dur > 0.0 { Some(seek_time(&l, x, dur)) } else { None };
                if ui.drag_seek.is_some() && dur > 0.0 {
                    let t = seek_time(&l, x, dur);
                    ui.drag_seek = Some(t);
                    let now = GetTickCount();
                    if now.wrapping_sub(ui.last_seek) > 60 {
                        ui.last_seek = now;
                        mpv().command_async(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
                    }
                }
                if ui.drag_vol {
                    mpv().command_async(&["set", "volume", &vol_at(&l, x).to_string()]);
                }
                !std::mem::replace(&mut ui.tracking, true)
            });
            show_thumb(h, &l);
            update_tip(h, &l, e);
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
            hide_thumb();
            {
                let (cw, chh) = client(h);
                update_tip(h, &layout(cw, chh, dpi_of(h)), Elem::None);
            }
            with_state(|s| {
                s.bar.tracking = false;
                s.bar.hover = Elem::None;
                s.bar.hover_time = None;
            });
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            let (x, y) = (x_lparam(lp), y_lparam(lp));
            let (cw, chh) = client(h);
            let l = layout(cw, chh, dpi_of(h));
            let e = hit(&l, x, y);
            with_state(|s| {
                let dur = s.duration;
                s.bar.press = e;
                match e {
                    Elem::Seek if dur > 0.0 => {
                        let t = seek_time(&l, x, dur);
                        s.bar.drag_seek = Some(t);
                        mpv().command_async(&["seek", &format!("{t:.3}"), "absolute+keyframes"]);
                    }
                    Elem::Time if msg == WM_LBUTTONDOWN => {
                        set_time_mode((time_mode() + 1) % 3);
                    }
                    Elem::Vol => {
                        s.bar.drag_vol = true;
                        mpv().command_async(&["set", "volume", &vol_at(&l, x).to_string()]);
                    }
                    _ => {}
                }
            });
            // 控制列空白處：拖曳視窗（PotPlayer 也可以這樣拖）
            if e == Elem::None && msg == WM_LBUTTONDOWN {
                crate::input::drag_window_now();
                return 0;
            }
            if e == Elem::None && msg == WM_LBUTTONDBLCLK {
                menu::run(menu::ID_FULL);
                return 0;
            }
            SetCapture(h);
            InvalidateRect(h, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = (x_lparam(lp), y_lparam(lp));
            let (cw, chh) = client(h);
            let l = layout(cw, chh, dpi_of(h));
            let e = hit(&l, x, y);
            let (press, drag) = with_state(|s| {
                let p = std::mem::take(&mut s.bar.press);
                let d = s.bar.drag_seek.take();
                s.bar.drag_vol = false;
                (p, d)
            });
            ReleaseCapture();
            if let Some(t) = drag {
                // 放開時做精準跳轉
                mpv().cmd(&["seek", &format!("{t:.3}"), "absolute"]);
            }
            if let (Elem::Btn(b), true) = (press, press == e) {
                press_btn(b);
            }
            InvalidateRect(h, null(), 0);
            0
        }
        WM_RBUTTONUP => {
            // 資訊按鈕按右鍵：mpv 的統計資訊（畫面上的清單）；截圖按鈕：開啟存檔資料夾；其他地方：右鍵選單
            match STATE.with(|s| s.try_borrow().map(|s| s.bar.hover).unwrap_or(Elem::None)) {
                Elem::Btn(Btn::Info) => crate::feats::toggle_stats(),
                Elem::Btn(Btn::Shot) => crate::media::open_shot_dir(),
                // 下載按鈕：右鍵只下載聲音
                Elem::Btn(Btn::Dl) => crate::dl::quick(false),
                _ => menu::show_context(),
            }
            0
        }
        WM_MBUTTONUP => {
            // 下載按鈕按中鍵：開啟下載視窗（進度和設定）
            if STATE.with(|s| s.try_borrow().map(|s| s.bar.hover == Elem::Btn(Btn::Dl)).unwrap_or(false)) {
                crate::dl::open();
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = hiword(wp) as u16 as i16;
            let hovering_speed = STATE.with(|s| s.try_borrow().map(|s| s.bar.hover == Elem::Btn(Btn::Speed)).unwrap_or(false));
            if hovering_speed {
                mpv().cmd_str(if delta > 0 { "osd-msg add speed 0.1" } else { "osd-msg add speed -0.1" });
            } else {
                mpv().cmd_str(if delta > 0 { "no-osd add volume 5" } else { "no-osd add volume -5" });
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// PotPlayer 的時間格式：一律 時:分:秒（00:01:23）
fn fmt_time_full(t: f64) -> String {
    if !t.is_finite() || t < 0.0 {
        return "00:00:00".into();
    }
    let s = t as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
}

/// 文字寬度（像素）
unsafe fn text_w(dc: HDC, s: &str) -> i32 {
    let v: Vec<u16> = s.encode_utf16().collect();
    let mut sz: SIZE = std::mem::zeroed();
    GetTextExtentPoint32W(dc, v.as_ptr(), v.len() as i32, &mut sz);
    sz.cx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_button_stays_longer_for_network_video() {
        let pos = |v: &[Btn], b: Btn| v.iter().position(|x| *x == b).unwrap();
        // 本機影片：下載按鈕很早就讓位
        let local = order_for(false, false);
        assert!(pos(&local, Btn::Dl) < pos(&local, Btn::Audio));
        // 網路影片：音軌、速度、資訊都先拿掉，才輪到下載
        let net = order_for(true, true);
        assert!(pos(&net, Btn::Dl) > pos(&net, Btn::Info));
        assert!(pos(&net, Btn::Dl) < pos(&net, Btn::Shot));
        assert_eq!(net.len(), local.len());
    }

    #[test]
    fn danmaku_button_priority_follows_content() {
        let pos = |v: &[Btn], b: Btn| v.iter().position(|x| *x == b).unwrap();
        // 本機影片、沒有彈幕：最先讓位
        assert_eq!(pos(&order_for(false, false), Btn::Danmaku), 0);
        // 有彈幕時留到「資訊」之後
        let v = order_for(false, true);
        assert!(pos(&v, Btn::Danmaku) > pos(&v, Btn::Info));
        assert!(pos(&v, Btn::Danmaku) < pos(&v, Btn::Shot));
        // 「⋯」和播放鍵永遠不會被擠掉
        for v in [order_for(false, false), order_for(true, true)] {
            assert!(!v.contains(&Btn::More));
            assert!(!v.contains(&Btn::Play));
        }
    }
}
