//! 琥珀娘（看板娘）：歡迎設定、「關於」視窗、空的播放清單上出現的插圖。
//! 圖檔是發行包附的，放在程式資料夾的 mascot\ 裡；使用者在偏好設定關掉、或圖檔不在，就什麼都不畫。
//! 全身立繪的穿搭跟著佈景主題的強調色換（琥珀、黃、藍、粉紅、綠），深色／淺色主題各有一套。
//! 節日期間（跟「節慶標誌」同一個設定）全身立繪換成節慶服裝：圖檔是 mascot\fest-<節日代號>.png，沒有那張圖就照平常的。

use crate::gfx::G;
use crate::util::*;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const VIEW_CLASS: &str = "AmberPlayerMascot";

/// 哪一張圖
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pose {
    /// 全身立繪（穿搭跟著主題）
    Full = 0,
    /// 半身、揮手
    Bust = 1,
    /// Q 版：比讚
    Ok = 2,
    /// Q 版：疑惑
    Ask = 3,
    /// Q 版：修理中
    Fix = 4,
    /// Q 版：想睡
    Sleep = 5,
}

impl Pose {
    fn from(v: isize) -> Pose {
        match v {
            1 => Pose::Bust,
            2 => Pose::Ok,
            3 => Pose::Ask,
            4 => Pose::Fix,
            5 => Pose::Sleep,
            _ => Pose::Full,
        }
    }
}

/// 使用者有沒有開（偏好設定→外觀與視窗）
pub fn on() -> bool {
    crate::appcfg::ext_on("mascot", true)
}

pub fn set_on(v: bool) {
    crate::appcfg::set_ext("mascot", if v { "yes" } else { "no" });
    repaint();
}

/// 主視窗上有畫琥珀娘的地方重畫（開關變了、圖檔補上了）；可以從背景執行緒呼叫
pub fn repaint() {
    let h = crate::playlist::hwnd();
    if !h.is_null() {
        unsafe { InvalidateRect(h, null(), 0) };
    }
}

/// 對話框換主題後：裡面的琥珀娘重畫（底色、穿搭都會變）
pub unsafe fn refresh(dialog: HWND) {
    let v = FindWindowExW(dialog, null_mut(), w(VIEW_CLASS).as_ptr(), null());
    if !v.is_null() {
        // 全身立繪被點過換了穿搭的話，回到主題配的那一套
        if Pose::from(GetWindowLongPtrW(v, GWLP_USERDATA)) == Pose::Full {
            RemovePropW(v, w("clicks").as_ptr());
        }
        InvalidateRect(v, null(), 0);
    }
}

pub fn dir() -> PathBuf {
    exe_dir().join("mascot")
}

/// 圖檔有沒有跟著程式（太舊的版本只換 exe 更新上來的話會沒有）
pub fn installed() -> bool {
    dir().join("bust.png").is_file()
}

/// 顏色的色相（0–360 度）和飽和度（0–1）。COLORREF 是 0x00BBGGRR
fn hue_sat(c: COLORREF) -> (f32, f32) {
    let (r, g, b) = ((c & 0xFF) as f32 / 255.0, ((c >> 8) & 0xFF) as f32 / 255.0, ((c >> 16) & 0xFF) as f32 / 255.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    if d < 1e-4 {
        return (0.0, 0.0);
    }
    let h = if mx == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if mx == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, d / mx)
}

/// 全身立繪穿哪一套：看主題的強調色。琥珀／橘色和沒有明顯色彩的主題用原設定（深色主題黑外套、淺色主題白外套）
fn outfit_for(accent: COLORREF, dark: bool) -> &'static str {
    let base = if dark { "full-dark" } else { "full-light" };
    let (h, s) = hue_sat(accent);
    if s < 0.25 {
        return base;
    }
    match h as i32 {
        42..=70 => "outfit-gray",
        71..=170 => "outfit-green",
        171..=262 => "outfit-blue",
        // 紫色沒有專屬的一套，用原設定
        263..=292 => base,
        293..=360 | 0..=12 => "outfit-pink",
        _ => base,
    }
}

fn stem(p: Pose) -> &'static str {
    match p {
        Pose::Full => {
            let pl = crate::skin::pal();
            outfit_for(pl.accent, pl.dark)
        }
        Pose::Bust => "bust",
        Pose::Ok => "chibi-ok",
        Pose::Ask => "chibi-ask",
        Pose::Fix => "chibi-fix",
        Pose::Sleep => "chibi-sleep",
    }
}

// ───────────── 彩蛋：點她會有反應 ─────────────

/// 對話框裡那張琥珀娘的控制項代號：被點的時候會送 WM_COMMAND 給對話框
pub const VIEW_ID: u32 = 190;
/// 被點之後縮一下再彈回來的時間（毫秒）
const POKE_MS: u64 = 260;

/// 全身立繪的六套穿搭（點一下換下一套）
const OUTFITS: [&str; 6] = ["full-dark", "full-light", "outfit-gray", "outfit-blue", "outfit-pink", "outfit-green"];

/// 「關於」視窗的半身像：點第 n 下之後是什麼樣子、說哪一句（語言鍵；None＝還沒點過，顯示原本的說明）
pub fn bust_step(clicks: usize) -> (Pose, Option<&'static str>) {
    const STEPS: [(Pose, &str); 5] = [(Pose::Bust, "about.say_hi"), (Pose::Ok, "about.say_ok"), (Pose::Ask, "about.say_ask"), (Pose::Fix, "about.say_fix"), (Pose::Sleep, "about.say_sleep")];
    if clicks == 0 {
        return (Pose::Bust, None);
    }
    let (p, key) = STEPS[clicks % STEPS.len()];
    (p, Some(key))
}

/// 全身立繪點了 n 下之後穿哪一套：從主題配的那一套開始往後輪
fn outfit_step(theme_stem: &'static str, clicks: usize) -> &'static str {
    let start = OUTFITS.iter().position(|o| *o == theme_stem).unwrap_or(0);
    OUTFITS[(start + clicks) % OUTFITS.len()]
}

// ───────────── 節慶服裝 ─────────────

/// 節慶問候的語言鍵，順序和 festival::KEYS 一樣
#[rustfmt::skip]
const FEST_LINES: [&str; 16] = [
    "mascot.fest_newyear", "mascot.fest_cny", "mascot.fest_lantern", "mascot.fest_valentine", "mascot.fest_dragonboat", "mascot.fest_midautumn",
    "mascot.fest_halloween", "mascot.fest_xmas", "mascot.fest_children", "mascot.fest_mothers", "mascot.fest_teachers", "mascot.fest_doubleninth",
    "mascot.fest_setsubun", "mascot.fest_hinamatsuri", "mascot.fest_tanabata", "mascot.fest_natsumatsuri",
];

/// 現在的節日有沒有節慶服裝可以穿：回傳（節日代號, 第幾個節日, 圖檔）。看板娘關掉、節慶設定是「不顯示」、或那張圖不在＝沒有
fn fest_now() -> Option<(&'static str, usize, String)> {
    if !on() {
        return None;
    }
    let f = crate::festival::active()?;
    let (i, (key, _)) = crate::festival::KEYS.iter().enumerate().find(|(_, (_, x))| *x == f)?;
    let p = dir().join(format!("fest-{key}.png"));
    p.is_file().then(|| (*key, i, p.to_string_lossy().into_owned()))
}

/// 對話框裡的全身立繪（歡迎設定）點了 n 下之後穿什麼：有節慶服裝時第 0 步是節慶服裝，之後才是平常的六套
#[derive(PartialEq, Debug)]
enum Wear {
    Fest,
    Outfit(&'static str),
}

fn wear_at(theme_stem: &'static str, clicks: usize, fest: bool) -> Wear {
    let s = clicks % (OUTFITS.len() + fest as usize);
    match (fest, s) {
        (true, 0) => Wear::Fest,
        (true, n) => Wear::Outfit(outfit_step(theme_stem, n - 1)),
        (false, n) => Wear::Outfit(outfit_step(theme_stem, n)),
    }
}

/// 主畫面上的她點一下之後的變化（純計算，方便測試）
#[derive(Clone, Copy, PartialEq, Debug)]
struct MainState {
    /// 現在的節日有節慶服裝
    fest: bool,
    /// 正穿著節慶服裝
    wearing: bool,
    /// 這次開程式已經說過節慶問候
    greeted: bool,
    /// 平常的六套裡現在是第幾套（0＝主題配的那一套）
    step: usize,
    /// 脫下節慶服裝之後又點了幾下
    since: usize,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Say {
    /// 節慶問候
    Fest,
    /// 平常的話，輪流說
    Next,
}

/// 順序：節慶服裝（第一下只問候、不換）→ 平常的六套一套一套換 → 回到節慶服裝。沒有節慶服裝時就是六套輪流
fn main_next(s: MainState) -> (MainState, Say) {
    let n = OUTFITS.len();
    if s.fest && s.wearing {
        if !s.greeted {
            return (MainState { greeted: true, ..s }, Say::Fest);
        }
        // 換回平常的：先穿原本選的那一套，不往下跳
        return (MainState { wearing: false, since: 0, ..s }, Say::Next);
    }
    if s.fest && s.since + 1 >= n {
        return (MainState { wearing: true, greeted: true, since: 0, ..s }, Say::Fest);
    }
    (MainState { step: (s.step + 1) % n, since: s.since + 1, ..s }, Say::Next)
}

/// 被點之後的大小比例（1.0＝原本大小）：先縮到 94% 再彈回來
fn poke_scale(elapsed_ms: u64) -> f64 {
    if elapsed_ms >= POKE_MS {
        return 1.0;
    }
    1.0 - 0.06 * (std::f64::consts::PI * elapsed_ms as f64 / POKE_MS as f64).sin()
}

// ───────────── 琥珀娘主題：站在待機畫面上的那一位 ─────────────

/// 這一張背景圖裡已經畫了她
const IN_PICTURE: &str = "amber-girl-dusk.jpg";
/// 全身立繪的寬高比（平常的六套都差不多）；圖檔還讀不到大小時版面先用這個比例留位置
const FULL_ASPECT: f64 = 0.46;
/// 對話框顯示多久（毫秒）
const SAY_MS: u64 = 4200;
/// 她會說的話（語言鍵），每點一下換下一句
const MAIN_LINES: [&str; 7] = ["mascot.say_outfit", "about.say_hi", "mascot.say_drop", "about.say_ask", "about.say_fix", "about.say_sleep", "about.say_ok"];

/// 現在說的是不是節慶問候（存「第幾個節日＋1」，0＝平常的話）
static MAIN_FEST_LINE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static FEST_GREETED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 脫下節慶服裝之後又點了幾下（六套都看過就換回節慶服裝）
static FEST_SINCE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static MAIN_POKE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MAIN_SAY_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MAIN_CLICKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// 圖檔在不在的快取：(上次檢查的時間, 結果)。版面每次滑鼠移動都會問，不要每次都去看磁碟
static MAIN_OK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 待機畫面要不要畫她：琥珀娘主題（或自訂主題寫了 mascot=yes）、看板娘開著、圖檔在。
/// 背景選了「琥珀娘（黃昏天台）」那一張時不畫：圖裡已經有她了，再站一個會疊在一起
pub fn main_wanted() -> bool {
    // 主題自己帶了人物圖：畫它的（不看 mascot=yes，也不用檢查內建的圖檔在不在）
    if crate::figure::main_active() {
        return on();
    }
    if !crate::theme::cur().mascot || !on() || crate::glass::picture_is(IN_PICTURE) {
        return false;
    }
    // 低 1 位元＝結果，其餘＝檢查時間（每 2 秒重看一次）
    let (now, v) = (now_ms(), MAIN_OK.load(std::sync::atomic::Ordering::Relaxed));
    if v != 0 && now.saturating_sub(v >> 1) < 2000 {
        return v & 1 == 1;
    }
    let ok = installed();
    MAIN_OK.store((now.max(1) << 1) | ok as u64, std::sync::atomic::Ordering::Relaxed);
    ok
}

/// 她現在穿第幾套（0＝主題配的那一套；點一下加一，六套輪完回到 0）。會記住，下次開程式還是這一套
fn main_step() -> usize {
    crate::appcfg::ext("mascot_step", "0").parse::<usize>().unwrap_or(0) % OUTFITS.len()
}

/// 使用者在這個節日把節慶服裝換掉了沒（ext mascot_fest_skip 記的是節日代號；換了節日就不算）
fn fest_skipped(key: &str) -> bool {
    crate::appcfg::ext("mascot_fest_skip", "") == key
}

/// 待機畫面右邊整塊可以點來換場景（人物畫在背景圖裡、有好幾個場景的主題）
pub fn scene_wanted() -> bool {
    on() && crate::figure::scene_mode()
}

/// 主畫面上的她現在要畫哪一張圖
fn main_file() -> Option<String> {
    if crate::figure::main_active() {
        return crate::figure::main_file();
    }
    if let Some((key, _, file)) = fest_now() {
        if !fest_skipped(key) {
            return Some(file);
        }
    }
    path_step(Pose::Full, main_step())
}

/// 換了主題：穿搭回到新主題配的那一套（點出來的穿搭只在同一個主題裡記著）。
/// 這裡只改記憶體：換主題一定是經過 app::set_theme()，它在 theme::set() 之後會馬上 appcfg::update() 把整份設定寫回去。
/// 以後如果有別的地方直接呼叫 theme::set() 換主題，要記得自己存檔
pub fn theme_changed() {
    if crate::appcfg::ext("mascot_step", "0") != "0" {
        crate::appcfg::set_ext_mem("mascot_step", "0");
    }
    // 節日期間的預設是節慶服裝：換主題也回到預設
    if !crate::appcfg::ext("mascot_fest_skip", "").is_empty() {
        crate::appcfg::set_ext_mem("mascot_fest_skip", "");
    }
    MAIN_SAY_UNTIL.store(0, std::sync::atomic::Ordering::Relaxed);
}

/// 主畫面上現在這張圖的寬高比。節慶服裝有的手上拿著燈籠、仙女棒，圖比平常的寬；
/// 位置照實際的比例留，她才會一樣高，不會因為圖比較寬就被縮小
fn main_aspect() -> f64 {
    main_file().and_then(|f| crate::gfx::keep_size(&f)).map_or(FULL_ASPECT, |(w_, h_)| aspect_of(w_, h_))
}

/// 圖的寬高比，限制在 0.3～0.75（壞掉的圖不要把版面撐爆）
fn aspect_of(w_: u32, h_: u32) -> f64 {
    if h_ == 0 {
        return FULL_ASPECT;
    }
    (w_ as f64 / h_ as f64).clamp(0.3, 0.75)
}

/// 在 (x0, top)–(x1, bottom) 這一塊裡，她要站的位置：靠下、左右置中；太窄太矮（小於 90×200）就不出現
pub fn main_box(x0: i32, top: i32, x1: i32, bottom: i32, dpi: u32) -> Option<RECT> {
    box_for(main_aspect(), x0, top, x1, bottom, dpi)
}

fn box_for(aspect: f64, x0: i32, top: i32, x1: i32, bottom: i32, dpi: u32) -> Option<RECT> {
    let (aw, ah) = ((x1 - x0) as f64, (bottom - top) as f64);
    let h = ah.min(aw / aspect);
    let w_ = h * aspect;
    if w_ < sc(90, dpi) as f64 || h < sc(200, dpi) as f64 {
        return None;
    }
    let cx = (x0 + x1) / 2;
    Some(rect(cx - (w_ / 2.0) as i32, bottom - h as i32, cx + (w_ / 2.0) as i32, bottom))
}

/// 把她畫進 r（剛被點到時縮一下再彈回來）
pub fn draw_main(g: &G, r: &RECT) -> bool {
    let Some(file) = main_file() else { return false };
    let t0 = MAIN_POKE.load(std::sync::atomic::Ordering::Relaxed);
    let k = if t0 == 0 { 1.0 } else { poke_scale(now_ms().saturating_sub(t0)) };
    let (w_, h_) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
    let (dw, dh) = ((w_ * (1.0 - k) / 2.0).round() as i32, (h_ * (1.0 - k)).round() as i32);
    // 彈跳動畫的那幾格用快的縮放（每格都重畫，高品質縮放會拖慢），停下來的那一格才用高品質
    draw_file_q(g, &file, &rect(r.left + dw, r.top + dh, r.right - dw, r.bottom), t0 != 0)
}

/// 下一次點她會換成哪一張圖（先讀進記憶體，點的時候才不用等讀檔）
fn main_next_file() -> Option<String> {
    use std::sync::atomic::Ordering::Relaxed;
    if crate::figure::active() {
        return crate::figure::next_main();
    }
    let fest = fest_now();
    let now = MainState {
        fest: fest.is_some(),
        wearing: fest.as_ref().is_some_and(|(key, ..)| !fest_skipped(key)),
        greeted: FEST_GREETED.load(Relaxed),
        step: main_step(),
        since: FEST_SINCE.load(Relaxed),
    };
    let (after, _) = main_next(now);
    if after.wearing {
        return fest.map(|(_, _, file)| file);
    }
    path_step(Pose::Full, after.step)
}

/// 把下一張圖（人物，或下一個場景的背景）先讀好：點的時候就不用等讀檔、解碼
fn preload_next() {
    if !on() {
        return;
    }
    if let Some(f) = main_next_file() {
        crate::gfx::keep_preload(&f);
    }
    if crate::figure::scene_mode() {
        if let Some(f) = crate::theme::scene_peek() {
            crate::gfx::image_preload(&f);
        }
    }
}

/// 過 ms 毫秒後把下一張圖先讀好（待機畫面出現時、每次點完動畫播完之後）。
/// 排在後面做：現在這一下的畫面先出來，不要被「準備下一張」拖到
pub fn schedule_preload(ms: u32) {
    unsafe extern "system" fn tick(h: HWND, _: u32, id: usize, _: u32) {
        KillTimer(h, id);
        if crate::app::idle_screen() {
            preload_next();
        }
    }
    let h = crate::app::hvideo();
    if !h.is_null() {
        unsafe {
            SetTimer(h, TIMER_PRELOAD, ms, Some(tick));
        }
    }
}

/// 現在對話框裡要顯示的那句話（已經是目前語言的文字）；沒有在說回傳 None
pub fn main_text() -> Option<String> {
    if crate::figure::active() {
        if now_ms() >= MAIN_SAY_UNTIL.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        return crate::figure::line();
    }
    main_line().map(crate::lang::tr)
}

/// 她現在在說的話（語言鍵）；沒有在說回傳 None
pub fn main_line() -> Option<&'static str> {
    if now_ms() >= MAIN_SAY_UNTIL.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    match MAIN_FEST_LINE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => {
            let n = MAIN_CLICKS.load(std::sync::atomic::Ordering::Relaxed);
            Some(MAIN_LINES[n.saturating_sub(1) % MAIN_LINES.len()])
        }
        f => FEST_LINES.get(f - 1).copied(),
    }
}

/// 待機畫面上的她被點到：換下一套穿搭、說一句話，縮一下再彈回來
pub fn main_click() {
    use std::sync::atomic::Ordering::Relaxed;
    // 主題自己的人物／場景：換下一張，有台詞就說一句
    if crate::figure::active() {
        let say = crate::figure::click();
        main_animate(crate::figure::main_active(), say);
        return;
    }
    let fest = fest_now();
    let before = MainState {
        fest: fest.is_some(),
        wearing: fest.as_ref().is_some_and(|(key, ..)| !fest_skipped(key)),
        greeted: FEST_GREETED.load(Relaxed),
        step: main_step(),
        since: FEST_SINCE.load(Relaxed),
    };
    let (after, say) = main_next(before);
    FEST_GREETED.store(after.greeted, Relaxed);
    FEST_SINCE.store(after.since, Relaxed);
    if after.step != before.step {
        crate::appcfg::set_ext("mascot_step", &after.step.to_string());
    }
    if after.wearing != before.wearing {
        // 換掉節慶服裝會記到這個節日結束（重開程式還是穿自己選的那一套）
        let key = fest.as_ref().map_or("", |(key, ..)| *key);
        crate::appcfg::set_ext("mascot_fest_skip", if after.wearing { "" } else { key });
    }
    match say {
        Say::Fest => MAIN_FEST_LINE.store(fest.as_ref().map_or(0, |(_, i, _)| i + 1), Relaxed),
        Say::Next => {
            MAIN_FEST_LINE.store(0, Relaxed);
            MAIN_CLICKS.fetch_add(1, Relaxed);
        }
    }
    main_animate(true, true);
}

/// 被點到之後的動畫：poke＝人物縮一下再彈回來、say＝對話框出現幾秒
fn main_animate(poke: bool, say: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    let now = now_ms();
    MAIN_POKE.store(if poke { now } else { 0 }, Relaxed);
    MAIN_SAY_UNTIL.store(if say { now + SAY_MS } else { 0 }, Relaxed);
    schedule_preload(POKE_MS as u32 + 140);
    unsafe extern "system" fn tick(h: HWND, _: u32, id: usize, _: u32) {
        use std::sync::atomic::Ordering::Relaxed;
        // 已經開始播放（待機畫面不在了）：不用再重畫，計時器收掉
        if !crate::app::idle_screen() {
            MAIN_POKE.store(0, Relaxed);
            MAIN_SAY_UNTIL.store(0, Relaxed);
            KillTimer(h, id);
            return;
        }
        let now = now_ms();
        let poking = now.saturating_sub(MAIN_POKE.load(Relaxed)) < POKE_MS;
        if !poking {
            MAIN_POKE.store(0, Relaxed);
            let until = MAIN_SAY_UNTIL.load(Relaxed);
            if now >= until {
                KillTimer(h, id);
            } else {
                // 動畫播完了：改成等對話框到時間再來一次
                SetTimer(h, id, (until - now) as u32 + 20, Some(tick));
            }
        }
        InvalidateRect(h, null(), 0);
    }
    unsafe {
        let h = crate::app::hvideo();
        SetTimer(h, TIMER_MAIN, 15, Some(tick));
        InvalidateRect(h, null(), 0);
    }
}

/// 影片區上，主畫面琥珀娘用的計時器代號
const TIMER_MAIN: usize = 0x4B48;
/// 「先讀下一張圖」用的計時器代號
const TIMER_PRELOAD: usize = 0x4B49;

/// 這個姿勢點了 n 下之後要畫的圖檔路徑；沒開、或檔案不在回傳 None
fn path_step(p: Pose, clicks: usize) -> Option<String> {
    match p {
        Pose::Bust => path(bust_step(clicks).0),
        Pose::Full if clicks > 0 => {
            if !on() {
                return None;
            }
            let f = dir().join(format!("{}.png", outfit_step(stem(Pose::Full), clicks)));
            // 那一套的圖檔不在：維持主題配的那一套
            if f.is_file() {
                Some(f.to_string_lossy().into_owned())
            } else {
                path(p)
            }
        }
        _ => path(p),
    }
}

/// 對話框（歡迎設定）裡的全身立繪點了 n 下之後的圖檔：節日期間先是節慶服裝，再來才是平常的六套
fn dialog_full(clicks: usize) -> Option<String> {
    let fest = fest_now();
    match wear_at(stem(Pose::Full), clicks, fest.is_some()) {
        Wear::Fest => fest.map(|(_, _, f)| f),
        Wear::Outfit(o) => {
            let n = OUTFITS.iter().position(|x| *x == o).unwrap_or(0);
            let start = OUTFITS.iter().position(|x| *x == stem(Pose::Full)).unwrap_or(0);
            path_step(Pose::Full, (n + OUTFITS.len() - start) % OUTFITS.len())
        }
    }
}

/// 對話框裡那張琥珀娘被點了幾下
pub unsafe fn clicks_of(view: HWND) -> usize {
    GetPropW(view, w("clicks").as_ptr()) as usize
}

// 空的播放清單上那隻：被點到會醒來幾秒
static AWAKE_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 醒著多久（毫秒）
pub const AWAKE_MS: u32 = 2600;

fn now_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// 播放清單上那隻被點到了
pub fn wake() {
    AWAKE_UNTIL.store(now_ms() + AWAKE_MS as u64, std::sync::atomic::Ordering::Relaxed);
}

/// 空的播放清單現在要畫哪一張：平常在睡，被點醒的幾秒鐘是比讚
pub fn playlist_pose() -> Pose {
    if now_ms() < AWAKE_UNTIL.load(std::sync::atomic::Ordering::Relaxed) {
        Pose::Ok
    } else {
        Pose::Sleep
    }
}

/// 空的播放清單上那隻：主題自己帶了就畫主題的，不然是琥珀娘（平常在睡，被點醒的幾秒是比讚）。
/// 畫不出來（看板娘關掉、沒有圖）回傳 false
pub fn draw_playlist(g: &G, r: &RECT) -> bool {
    let awake = now_ms() < AWAKE_UNTIL.load(std::sync::atomic::Ordering::Relaxed);
    if let Some(f) = crate::figure::list_file(awake).filter(|_| on()) {
        return draw_file(g, &f, r);
    }
    draw(g, playlist_pose(), r)
}

/// 這個姿勢的圖檔路徑；沒開、或檔案不在回傳 None
pub fn path(p: Pose) -> Option<String> {
    if !on() {
        return None;
    }
    let d = dir();
    let f = d.join(format!("{}.png", stem(p)));
    if f.is_file() {
        return Some(f.to_string_lossy().into_owned());
    }
    // 換裝的那一套不在：退回原設定
    if p == Pose::Full {
        let f = d.join(if crate::skin::pal().dark { "full-dark.png" } else { "full-light.png" });
        if f.is_file() {
            return Some(f.to_string_lossy().into_owned());
        }
    }
    None
}

/// 把圖畫進 r：等比例縮到放得下，水平置中、貼齊底部。畫不出來（沒開、沒有檔案）回傳 false
pub fn draw(g: &G, p: Pose, r: &RECT) -> bool {
    let Some(file) = path(p) else { return false };
    draw_file(g, &file, r)
}

pub fn draw_file(g: &G, file: &str, r: &RECT) -> bool {
    draw_file_q(g, file, r, false)
}

fn draw_file_q(g: &G, file: &str, r: &RECT, fast: bool) -> bool {
    let Some((iw, ih)) = crate::gfx::keep_size(file) else { return false };
    let (bw, bh) = ((r.right - r.left).max(1) as f64, (r.bottom - r.top).max(1) as f64);
    let k = (bw / iw as f64).min(bh / ih as f64);
    let (w_, h_) = ((iw as f64 * k).round() as i32, (ih as f64 * k).round() as i32);
    let x = r.left + ((r.right - r.left) - w_) / 2;
    g.image_keep_q(file, x, r.bottom - h_, w_, h_, fast)
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(VIEW_CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(view_proc),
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

/// 在對話框裡放一張琥珀娘。沒開、或圖檔不在就不建立（回傳空的），呼叫的人照沒有圖的版面排
pub unsafe fn view(parent: HWND, p: Pose, x: i32, y: i32, w_: i32, h_: i32) -> HWND {
    if path(p).is_none() {
        return null_mut();
    }
    // 視窗文字給螢幕閱讀程式念。可以用滑鼠點（彩蛋），但不是 Tab 停駐點，鍵盤操作不會經過
    let name = w(&crate::lang::tr("mascot.name"));
    let h = CreateWindowExW(0, w(VIEW_CLASS).as_ptr(), name.as_ptr(), WS_CHILD | WS_VISIBLE, x, y, w_, h_, parent, VIEW_ID as usize as HMENU, windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()), null());
    if !h.is_null() {
        SetWindowLongPtrW(h, GWLP_USERDATA, p as isize);
    }
    h
}

unsafe extern "system" fn view_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let (w_, ht) = (rc.right.max(1), rc.bottom.max(1));
            // 先畫在記憶體裡再一次貼上去，換主題重畫時不會閃
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w_, ht);
            let ob = SelectObject(dc, bmp as _);
            let b = CreateSolidBrush(crate::skin::pal().bg);
            FillRect(dc, &rc, b);
            DeleteObject(b as _);
            if let Some(g) = G::new(dc) {
                let pose = Pose::from(GetWindowLongPtrW(h, GWLP_USERDATA));
                let file = if pose == Pose::Full { dialog_full(clicks_of(h)) } else { path_step(pose, clicks_of(h)) };
                if let Some(file) = file {
                    // 剛被點到：以底部中央為準縮一下再彈回來
                    let t0 = GetPropW(h, w("poke").as_ptr()) as u64;
                    let k = if t0 == 0 { 1.0 } else { poke_scale(now_ms().saturating_sub(t0)) };
                    let (dw, dh) = ((w_ as f64 * (1.0 - k) / 2.0).round() as i32, (ht as f64 * (1.0 - k)).round() as i32);
                    draw_file(&g, &file, &rect(dw, dh, w_ - dw, ht));
                }
            }
            BitBlt(hdc, 0, 0, w_, ht, dc, 0, 0, SRCCOPY);
            SelectObject(dc, ob);
            DeleteObject(bmp as _);
            DeleteDC(dc);
            EndPaint(h, &ps);
            0
        }
        // 彩蛋：點她一下，換下一個樣子（半身像換表情、全身立繪換穿搭），並告訴對話框
        WM_LBUTTONDOWN => {
            SetPropW(h, w("clicks").as_ptr(), (clicks_of(h) + 1) as HANDLE);
            SetPropW(h, w("poke").as_ptr(), now_ms() as usize as HANDLE);
            SetTimer(h, 1, 15, None);
            InvalidateRect(h, null(), 0);
            SendMessageW(GetParent(h), WM_COMMAND, VIEW_ID as usize, h as LPARAM);
            0
        }
        WM_TIMER => {
            let t0 = GetPropW(h, w("poke").as_ptr()) as u64;
            if t0 == 0 || now_ms().saturating_sub(t0) >= POKE_MS {
                KillTimer(h, 1);
                RemovePropW(h, w("poke").as_ptr());
            }
            InvalidateRect(h, null(), 0);
            0
        }
        WM_DESTROY => {
            KillTimer(h, 1);
            RemovePropW(h, w("clicks").as_ptr());
            RemovePropW(h, w("poke").as_ptr());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0xRRGGBB → COLORREF
    fn c(rgb: u32) -> COLORREF {
        ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | (rgb >> 16)
    }

    #[test]
    fn outfit_follows_the_accent_colour() {
        // 琥珀色：原設定，深色／淺色主題各一套
        assert_eq!(outfit_for(c(0xF5A623), true), "full-dark");
        assert_eq!(outfit_for(c(0xF5A623), false), "full-light");
        // 黃、藍、粉紅、綠各有一套（不分深淺）
        assert_eq!(outfit_for(c(0xFFD400), true), "outfit-gray");
        assert_eq!(outfit_for(c(0x3D8BFF), true), "outfit-blue");
        assert_eq!(outfit_for(c(0x00A1D6), false), "outfit-blue");
        assert_eq!(outfit_for(c(0xFF6FA5), true), "outfit-pink");
        assert_eq!(outfit_for(c(0xE91E63), false), "outfit-pink");
        assert_eq!(outfit_for(c(0x2ECC71), true), "outfit-green");
        // 紅色歸在粉紅那一套；紫色、灰色用原設定
        assert_eq!(outfit_for(c(0xFF0000), true), "outfit-pink");
        assert_eq!(outfit_for(c(0x8E5BD9), true), "full-dark");
        assert_eq!(outfit_for(c(0x808080), false), "full-light");
    }

    #[test]
    fn poking_the_bust_cycles_poses_and_lines() {
        // 還沒點：半身像、顯示原本的說明
        assert_eq!(bust_step(0), (Pose::Bust, None));
        // 點一下換一個樣子，每個樣子有自己的一句話
        assert_eq!(bust_step(1), (Pose::Ok, Some("about.say_ok")));
        assert_eq!(bust_step(2), (Pose::Ask, Some("about.say_ask")));
        assert_eq!(bust_step(3), (Pose::Fix, Some("about.say_fix")));
        assert_eq!(bust_step(4), (Pose::Sleep, Some("about.say_sleep")));
        // 轉回半身像時是打招呼，不是原本的說明；之後照樣輪
        assert_eq!(bust_step(5), (Pose::Bust, Some("about.say_hi")));
        assert_eq!(bust_step(6), (Pose::Ok, Some("about.say_ok")));
    }

    #[test]
    fn poking_the_full_body_cycles_outfits_from_the_theme_one() {
        assert_eq!(outfit_step("outfit-pink", 0), "outfit-pink");
        assert_eq!(outfit_step("outfit-pink", 1), "outfit-green");
        // 輪到最後一套就回到第一套
        assert_eq!(outfit_step("outfit-pink", 2), "full-dark");
        assert_eq!(outfit_step("full-dark", 6), "full-dark");
        assert_eq!(outfit_step("full-light", 5), "full-dark");
    }

    #[test]
    fn festival_outfit_comes_first_then_the_six_regular_ones() {
        // 沒有節慶服裝：六套輪流，從主題配的那一套開始
        assert_eq!(wear_at("full-dark", 0, false), Wear::Outfit("full-dark"));
        assert_eq!(wear_at("full-dark", 1, false), Wear::Outfit("full-light"));
        assert_eq!(wear_at("full-dark", 6, false), Wear::Outfit("full-dark"));
        // 有節慶服裝：先是節慶服裝，接著才是主題配的那一套，七步一輪
        assert_eq!(wear_at("full-light", 0, true), Wear::Fest);
        assert_eq!(wear_at("full-light", 1, true), Wear::Outfit("full-light"));
        assert_eq!(wear_at("full-light", 2, true), Wear::Outfit("outfit-gray"));
        assert_eq!(wear_at("full-light", 6, true), Wear::Outfit("full-dark"));
        assert_eq!(wear_at("full-light", 7, true), Wear::Fest);
        // 每個節日都有問候的句子
        assert_eq!(FEST_LINES.len(), crate::festival::KEYS.len());
        for ((key, _), line) in crate::festival::KEYS.iter().zip(FEST_LINES) {
            assert_eq!(line, format!("mascot.fest_{key}"));
        }
    }

    #[test]
    fn clicking_the_main_figure_during_a_festival() {
        let start = MainState { fest: true, wearing: true, greeted: false, step: 3, since: 0 };
        // 第一下：只說節慶問候，衣服不換
        let (s, say) = main_next(start);
        assert_eq!((s.wearing, s.step, say), (true, 3, Say::Fest));
        // 第二下：換回原本選的那一套（第 3 套），不往下跳
        let (s, say) = main_next(s);
        assert_eq!((s.wearing, s.step, s.since, say), (false, 3, 0, Say::Next));
        // 接著五下：把另外五套看完
        let mut s = s;
        let mut seen = vec![s.step];
        for _ in 0..5 {
            let (n, say) = main_next(s);
            assert_eq!((n.wearing, say), (false, Say::Next));
            seen.push(n.step);
            s = n;
        }
        seen.sort();
        assert_eq!(seen, vec![0, 1, 2, 3, 4, 5]);
        // 再一下：回到節慶服裝、說節慶問候；選的那一套留在最後看到的位置
        let (s2, say) = main_next(s);
        assert_eq!((s2.wearing, s2.step, say), (true, s.step, Say::Fest));
        // 之後再點就直接換（這次開程式已經問候過了）
        let (s3, say) = main_next(s2);
        assert_eq!((s3.wearing, say), (false, Say::Next));
    }

    #[test]
    fn clicking_the_main_figure_on_an_ordinary_day() {
        let mut s = MainState { fest: false, wearing: false, greeted: false, step: 4, since: 0 };
        for want in [5, 0, 1, 2, 3, 4, 5] {
            let (n, say) = main_next(s);
            assert_eq!((n.step, n.wearing, say), (want, false, Say::Next));
            s = n;
        }
    }

    #[test]
    fn the_picture_she_is_already_in_ships_with_the_app() {
        assert!(crate::update::BUNDLED_BG.contains(&IN_PICTURE));
    }

    #[test]
    fn main_figure_fits_the_free_area() {
        let main_box = |x0, top, x1, bottom, dpi| box_for(FULL_ASPECT, x0, top, x1, bottom, dpi);
        // 夠高的窄區塊：寬度用滿，靠下、左右置中
        let r = main_box(600, 60, 900, 760, 96).unwrap();
        assert_eq!((r.bottom, (r.left + r.right) / 2), (760, 750));
        assert!((r.right - r.left - 300).abs() <= 1, "{}", r.right - r.left);
        assert!((r.bottom - r.top - 652).abs() <= 2, "{}", r.bottom - r.top);
        // 夠寬的矮區塊：高度用滿
        let r = main_box(600, 60, 1400, 560, 96).unwrap();
        assert_eq!((r.top, r.bottom), (60, 560));
        assert!((r.right - r.left - 230).abs() <= 1);
        // 太窄或太矮：不出現
        assert!(main_box(600, 60, 680, 760, 96).is_none());
        assert!(main_box(600, 60, 900, 240, 96).is_none());
        // 高 DPI 的門檻跟著放大
        assert!(main_box(0, 0, 150, 400, 96).is_some());
        assert!(main_box(0, 0, 150, 400, 192).is_none());
    }

    #[test]
    fn a_wider_picture_keeps_her_height() {
        // 拿著燈籠的那張比平常的寬（587×960）：空位夠寬的時候一樣站滿高度，只是佔的寬度多一點
        let wide = aspect_of(587, 960);
        let (a, b) = (box_for(FULL_ASPECT, 600, 60, 1400, 560, 96).unwrap(), box_for(wide, 600, 60, 1400, 560, 96).unwrap());
        assert_eq!((a.top, a.bottom), (b.top, b.bottom));
        assert!(b.right - b.left > a.right - a.left);
        assert_eq!((a.left + a.right) / 2, (b.left + b.right) / 2);
        // 空位不夠寬才會變矮，而且不會超出去
        let c = box_for(wide, 600, 60, 900, 760, 96).unwrap();
        assert!(c.left >= 600 && c.right <= 900 && c.bottom - c.top < 652);
        // 雙手抱著東西的那張比較窄（328×960）
        let slim = box_for(aspect_of(328, 960), 600, 60, 1400, 560, 96).unwrap();
        assert!(slim.right - slim.left < a.right - a.left && (slim.top, slim.bottom) == (a.top, a.bottom));
        // 壞掉的圖：比例有上下限，高度 0 用預設
        assert_eq!(aspect_of(5000, 10), 0.75);
        assert_eq!(aspect_of(10, 5000), 0.3);
        assert_eq!(aspect_of(10, 0), FULL_ASPECT);
    }

    #[test]
    fn poke_shrinks_then_returns() {
        assert_eq!(poke_scale(0), 1.0);
        assert!((poke_scale(POKE_MS / 2) - 0.94).abs() < 1e-6);
        assert!(poke_scale(POKE_MS / 4) < 1.0 && poke_scale(POKE_MS / 4) > 0.94);
        assert_eq!(poke_scale(POKE_MS), 1.0);
        assert_eq!(poke_scale(POKE_MS + 500), 1.0);
    }

    #[test]
    fn hue_of_primaries() {
        assert_eq!(hue_sat(c(0xFF0000)).0.round() as i32, 0);
        assert_eq!(hue_sat(c(0x00FF00)).0.round() as i32, 120);
        assert_eq!(hue_sat(c(0x0000FF)).0.round() as i32, 240);
        assert_eq!(hue_sat(c(0x777777)).1, 0.0);
    }
}
