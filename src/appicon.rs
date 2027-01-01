//! 程式圖示跟著主題換色。
//!
//! 換的是「視窗的圖示」（標題列、工作列上執行中的那一個、Alt+Tab），做法是把內建圖示的琥珀色
//! 轉成主題的強調色；自訂主題的資料夾裡有 `icon.ico` 的話直接用那一個。
//! AmberPlayer.exe 這個檔案本身的圖示寫死在檔案裡，沒辦法跟著變；捷徑可以——
//! 打開「捷徑圖示也跟著換」後，桌面、開始功能表、工作列釘選裡指向這個程式的捷徑（不管是誰建立的）
//! 會一起換成同一個圖示，另外也可以自己加入放在別處的捷徑。

use crate::theme;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 內建圖示主色的色相（度）、飽和度、明度（從 res/app.ico 量出來的）
const BASE_HUE: f32 = 33.5;
const BASE_SAT: f32 = 0.72;
const BASE_VAL: f32 = 0.92;
/// 圖示檔名後面帶的畫法版本（換色的做法有改就加一）
const ICO_VER: &str = "-3";
/// 捷徑用的圖示檔要包含的尺寸
const ICO_SIZES: &[i32] = &[16, 20, 24, 32, 40, 48, 64, 256];

/// 目前套在視窗上的圖示（大、小）；0＝用內建的
static BIG: AtomicIsize = AtomicIsize::new(0);
static SMALL: AtomicIsize = AtomicIsize::new(0);

/// 設定：視窗圖示跟著主題換色（預設開）
pub fn enabled() -> bool {
    crate::appcfg::ext_on("theme_icon", true)
}

/// 設定：捷徑的圖示也跟著換（預設關：會改到程式資料夾以外的檔案）
pub fn shortcuts_on() -> bool {
    crate::appcfg::ext_on("theme_icon_lnk", false)
}

// ───────────── 顏色 ─────────────

fn rgb_to_hsv(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (if h < 0.0 { h + 360.0 } else { h }, if max == 0.0 { 0.0 } else { d / max }, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |t: f32| ((t + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r), f(g), f(b))
}

/// 強調色和內建圖示的琥珀色差得夠多才換（差一點點就維持原樣，免得看起來只是色偏）
pub fn differs(accent: (u8, u8, u8)) -> bool {
    let (h, s, _) = rgb_to_hsv(accent.0, accent.1, accent.2);
    if s < 0.12 {
        return true; // 灰、白、黑的強調色：圖示也褪成同一個調子
    }
    let dh = ((h - BASE_HUE + 540.0) % 360.0 - 180.0).abs();
    dh > 8.0 || (s - BASE_SAT).abs() > 0.25
}

/// 底色換完以後的相對亮度超過這個值，白色的播放鍵就看不清楚了（接近白色、亮黃色的強調色）：播放鍵改成深色
const LIGHT_BODY: f32 = 0.60;
/// 深色播放鍵的顏色
const DARK_PLAY: (u8, u8, u8) = (0x2B, 0x2F, 0x38);

/// 相對亮度（0～1）
fn luminance(r: u8, g: u8, b: u8) -> f32 {
    let f = |c: u8| {
        let x = c as f32 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)
}

/// 琥珀色要怎麼轉成強調色：色相差多少、飽和度和明度各乘多少
#[derive(Clone, Copy)]
struct Shift {
    dh: f32,
    ks: f32,
    kv: f32,
}

fn shift_for(accent: (u8, u8, u8)) -> Shift {
    let (ah, a_s, av) = rgb_to_hsv(accent.0, accent.1, accent.2);
    // 明度下限 0.45：深色的強調色（黑、深藍）圖示也跟著變深，但不會暗到在深色工作列上看不出形狀
    Shift { dh: ah - BASE_HUE, ks: (a_s / BASE_SAT).clamp(0.0, 1.25), kv: (av / BASE_VAL).clamp(0.45, 1.08) }
}

/// 一個點照 Shift 轉色；幾乎沒有顏色的（白色播放鍵、灰黑的邊）不動
fn shift_px(rgb: (u8, u8, u8), sh: &Shift) -> (u8, u8, u8) {
    let (h, s, v) = rgb_to_hsv(rgb.0, rgb.1, rgb.2);
    if s < 0.08 {
        return rgb;
    }
    hsv_to_rgb(h + sh.dh, (s * sh.ks).clamp(0.0, 1.0), (v * sh.kv).clamp(0.0, 1.0))
}

/// 換成這個強調色以後，播放鍵要不要改成深色（底色太亮，白色的看不到）
pub fn dark_play(accent: (u8, u8, u8)) -> bool {
    let sh = shift_for(accent);
    let (r, g, b) = hsv_to_rgb(BASE_HUE + sh.dh, (BASE_SAT * sh.ks).clamp(0.0, 1.0), (BASE_VAL * sh.kv).clamp(0.0, 1.0));
    luminance(r, g, b) > LIGHT_BODY
}

fn rgb_of(p: u32) -> (u8, u8, u8) {
    ((p >> 16) as u8, (p >> 8) as u8, p as u8)
}

/// 播放鍵換深色時，一個點要怎麼處理
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fringe {
    /// 不是播放鍵
    No,
    /// 播放鍵裡面：整個換成深色
    Full,
    /// 播放鍵的邊：白色和這個底色混在一起的點
    Edge((u8, u8, u8)),
}

/// 找出白色播放鍵和它邊緣那一圈半透明的點。
/// 邊緣的點是「白色和底色混在一起」，要知道混了多少才能換成「深色和新底色混在一起」，
/// 所以每個邊緣的點沿著往外的方向、就近找一個確定是底色的點當對照。
/// （以前整列共用一個對照點：底色上半部有一層亮面，亮面邊界那幾列會被誤判，播放鍵兩旁多出一條灰線）
fn play_fringe(px: &[u32], n: usize) -> Option<Vec<Fringe>> {
    let white = |p: u32| {
        let (r, g, b) = rgb_of(p);
        let (_, s, v) = rgb_to_hsv(r, g, b);
        p >> 24 > 128 && s < 0.12 && v > 0.8
    };
    let core: Vec<bool> = px.iter().map(|p| white(*p)).collect();
    if !core.iter().any(|c| *c) {
        return None;
    }
    // 邊緣有多寬：小圖一格，大圖三格
    let m: i32 = if n <= 48 {
        1
    } else if n <= 128 {
        2
    } else {
        3
    };
    let at = |x: i32, y: i32| (x >= 0 && y >= 0 && (x as usize) < n && (y as usize) < n).then(|| y as usize * n + x as usize);
    // 離播放鍵 m 格以內的點（含播放鍵自己）
    let mut near = vec![false; n * n];
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            if core[y as usize * n + x as usize] {
                for dy in -m..=m {
                    for dx in -m..=m {
                        if let Some(i) = at(x + dx, y + dy) {
                            near[i] = true;
                        }
                    }
                }
            }
        }
    }
    // 確定是底色的點：不透明、有顏色、離播放鍵夠遠
    let body = |i: usize| {
        let (r, g, b) = rgb_of(px[i]);
        (px[i] >> 24 == 255 && !near[i] && rgb_to_hsv(r, g, b).1 >= 0.2).then_some((r, g, b))
    };
    let mut out = vec![Fringe::No; n * n];
    for y in 0..n as i32 {
        for x in 0..n as i32 {
            let i = y as usize * n + x as usize;
            if !near[i] {
                continue;
            }
            // 最近的「另一種」點：播放鍵上的點找最近的非播放鍵，邊緣的點找最近的播放鍵；連起來就是往外的方向
            let me = core[i];
            let mut best: Option<(i32, i32, i32)> = None;
            for dy in -m..=m {
                for dx in -m..=m {
                    if at(x + dx, y + dy).is_some_and(|j| core[j] != me) {
                        let d2 = dx * dx + dy * dy;
                        if best.is_none_or(|b| d2 < b.0) {
                            best = Some((d2, dx, dy));
                        }
                    }
                }
            }
            let Some((d2, dx, dy)) = best else {
                // 附近全是播放鍵：在裡面
                out[i] = Fringe::Full;
                continue;
            };
            let (vx, vy) = if me { (dx as f32, dy as f32) } else { (-dx as f32, -dy as f32) };
            let len = (d2 as f32).sqrt();
            let found = (1..=m + 6).find_map(|k| at(x + (vx / len * k as f32).round() as i32, y + (vy / len * k as f32).round() as i32).and_then(body));
            out[i] = match found {
                Some(b) => Fringe::Edge(b),
                None if me => Fringe::Full,
                None => Fringe::No,
            };
        }
    }
    Some(out)
}

/// 把圖示的琥珀色轉成強調色。px＝0xAARRGGBB（沒有預乘、正方形）。灰黑的邊不受影響；
/// 白色的播放鍵平常也不動，底色變得太亮時（接近白色、亮黃色的強調色）換成深色，不然會看不到
pub fn tint(px: &mut [u32], accent: (u8, u8, u8)) {
    let sh = shift_for(accent);
    let n = (px.len() as f64).sqrt().round() as usize;
    let fringe = if dark_play(accent) && n >= 8 && n * n == px.len() { play_fringe(px, n) } else { None };
    for i in 0..px.len() {
        let p = px[i];
        let a = p >> 24;
        if a == 0 {
            continue;
        }
        let rgb = rgb_of(p);
        let mut out = shift_px(rgb, &sh);
        match fringe.as_ref().map_or(Fringe::No, |f| f[i]) {
            Fringe::No => {}
            Fringe::Full => out = DARK_PLAY,
            Fringe::Edge(body) => {
                let sb = rgb_to_hsv(body.0, body.1, body.2).1;
                let s = rgb_to_hsv(rgb.0, rgb.1, rgb.2).1;
                // 這個點有多少是播放鍵（白）：顏色越淡越多。不到一成的當成底色本身的深淺變化，不動
                let t = ((sb - s) / (sb - 0.05).max(0.01)).clamp(0.0, 1.0);
                if t >= 0.1 {
                    let b2 = shift_px(body, &sh);
                    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
                    out = (mix(b2.0, DARK_PLAY.0), mix(b2.1, DARK_PLAY.1), mix(b2.2, DARK_PLAY.2));
                }
            }
        }
        px[i] = a << 24 | (out.0 as u32) << 16 | (out.1 as u32) << 8 | out.2 as u32;
    }
}

/// 圖示像素是不是預乘過的（每個顏色都不超過自己的透明度）
fn looks_premultiplied(px: &[u32]) -> bool {
    let mut translucent = false;
    for p in px {
        let a = *p >> 24;
        let m = ((*p >> 16) & 0xff).max((*p >> 8) & 0xff).max(*p & 0xff);
        if m > a {
            return false;
        }
        translucent |= a > 0 && a < 255;
    }
    translucent
}

fn unpremultiply(px: &mut [u32]) {
    for p in px.iter_mut() {
        let a = *p >> 24;
        if a == 0 || a == 255 {
            continue;
        }
        let f = |c: u32| (c * 255 / a).min(255);
        *p = a << 24 | f((*p >> 16) & 0xff) << 16 | f((*p >> 8) & 0xff) << 8 | f(*p & 0xff);
    }
}

fn premultiply(px: &mut [u32]) {
    for p in px.iter_mut() {
        let a = *p >> 24;
        if a == 255 {
            continue;
        }
        let f = |c: u32| c * a / 255;
        *p = a << 24 | f((*p >> 16) & 0xff) << 16 | f((*p >> 8) & 0xff) << 8 | f(*p & 0xff);
    }
}

// ───────────── 圖示檔（.ico） ─────────────

/// 把幾個尺寸的像素（由上到下、0xAARRGGBB、沒有預乘）寫成 .ico 的內容
pub fn build_ico(images: &[(i32, Vec<u32>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut data: Vec<Vec<u8>> = Vec::new();
    for (size, px) in images {
        let n = *size as usize;
        let mask_row = n.div_ceil(32) * 4;
        let mut d = Vec::with_capacity(40 + n * n * 4 + mask_row * n);
        d.extend_from_slice(&40u32.to_le_bytes());
        d.extend_from_slice(&size.to_le_bytes());
        d.extend_from_slice(&(size * 2).to_le_bytes()); // 高度含遮罩，所以是兩倍
        d.extend_from_slice(&1u16.to_le_bytes());
        d.extend_from_slice(&32u16.to_le_bytes());
        d.extend_from_slice(&[0u8; 24]);
        // 顏色：由下到上
        for y in (0..n).rev() {
            for x in 0..n {
                d.extend_from_slice(&px[y * n + x].to_le_bytes());
            }
        }
        // 遮罩：完全透明的點設 1
        for y in (0..n).rev() {
            let mut row = vec![0u8; mask_row];
            for x in 0..n {
                if px[y * n + x] >> 24 == 0 {
                    row[x / 8] |= 0x80 >> (x % 8);
                }
            }
            d.extend_from_slice(&row);
        }
        data.push(d);
    }
    let mut offset = 6 + 16 * images.len();
    for ((size, _), d) in images.iter().zip(&data) {
        let wh = if *size >= 256 { 0u8 } else { *size as u8 };
        out.extend_from_slice(&[wh, wh, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(d.len() as u32).to_le_bytes());
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        offset += d.len();
    }
    for d in data {
        out.extend_from_slice(&d);
    }
    out
}

/// 把一張圖片（PNG、JPG…）轉成 .ico 的內容，包含捷徑和視窗用得到的各種尺寸。讀不到圖回傳 None
pub fn image_to_ico(path: &str) -> Option<Vec<u8>> {
    let images: Vec<(i32, Vec<u32>)> = ICO_SIZES.iter().filter_map(|&s| crate::gfx::render_image_argb(path, s).map(|px| (s, px))).collect();
    (!images.is_empty()).then(|| build_ico(&images))
}

// ───────────── 讀、做圖示 ─────────────

fn bitmap_info(size: i32) -> BITMAPINFO {
    let mut bi: BITMAPINFO = unsafe { std::mem::zeroed() };
    bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bi.bmiHeader.biWidth = size;
    bi.bmiHeader.biHeight = -size;
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    bi
}

/// 設定：ACG 系主題用貓耳造型的圖示（預設開）
pub fn acg_on() -> bool {
    crate::appcfg::ext_on("theme_icon_acg", true)
}

/// 現在要用哪一個內建圖示當底：1＝一般的方形圖示、2＝貓耳造型（ACG 磨砂、琥珀娘，以及用它們當底的自訂主題）
fn base_icon() -> usize {
    if acg_on() && theme::cur().idle == theme::IDLE_ACG {
        2
    } else {
        1
    }
}

/// 內建圖示（res＝資源編號）某個尺寸的像素（由上到下、0xAARRGGBB、沒有預乘），以及系統給的是不是預乘的
unsafe fn load_pixels(res: usize, size: i32) -> Option<(Vec<u32>, bool)> {
    let icon = LoadImageW(GetModuleHandleW(null()), res as _, IMAGE_ICON, size, size, LR_DEFAULTCOLOR) as HICON;
    if icon.is_null() {
        return None;
    }
    let mut ii: ICONINFO = std::mem::zeroed();
    let mut out = None;
    if GetIconInfo(icon, &mut ii) != 0 {
        if !ii.hbmColor.is_null() {
            let mut px = vec![0u32; (size * size) as usize];
            let mut bi = bitmap_info(size);
            let dc = GetDC(null_mut());
            let got = GetDIBits(dc, ii.hbmColor, 0, size as u32, px.as_mut_ptr() as _, &mut bi, DIB_RGB_COLORS);
            ReleaseDC(null_mut(), dc);
            if got == size {
                let pre = looks_premultiplied(&px);
                if pre {
                    unpremultiply(&mut px);
                }
                out = Some((px, pre));
            }
            DeleteObject(ii.hbmColor as _);
        }
        if !ii.hbmMask.is_null() {
            DeleteObject(ii.hbmMask as _);
        }
    }
    DestroyIcon(icon);
    out
}

/// 用像素做出圖示
unsafe fn make_icon(px: &[u32], size: i32, premultiplied: bool) -> HICON {
    let bi = bitmap_info(size);
    let dc = GetDC(null_mut());
    let mut bits: *mut core::ffi::c_void = null_mut();
    let color = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    ReleaseDC(null_mut(), dc);
    if color.is_null() || bits.is_null() {
        return null_mut();
    }
    let dst = std::slice::from_raw_parts_mut(bits as *mut u32, px.len());
    dst.copy_from_slice(px);
    if premultiplied {
        premultiply(dst);
    }
    let mask = CreateBitmap(size, size, 1, 1, null());
    let ii = ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
    let icon = CreateIconIndirect(&ii);
    DeleteObject(mask as _);
    DeleteObject(color as _);
    icon
}

fn accent_rgb() -> (u8, u8, u8) {
    let c = theme::cur().accent;
    (c as u8, (c >> 8) as u8, (c >> 16) as u8)
}

/// 目前的自訂主題自己帶的圖示（主題資料夾裡的 icon.ico）
fn theme_own_icon() -> Option<PathBuf> {
    let id = theme::cur_id();
    let file = theme::all().into_iter().find(|t| t.id == id)?.file?;
    let dir = file.parent()?;
    // 直接放在 themes 裡的主題沒有自己的資料夾，不認
    if dir == theme::themes_dir() {
        return None;
    }
    let p = dir.join("icon.ico");
    p.is_file().then_some(p)
}

unsafe fn load_file_icon(p: &Path, size: i32) -> HICON {
    let w: Vec<u16> = p.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    LoadImageW(null_mut(), w.as_ptr(), IMAGE_ICON, size, size, LR_LOADFROMFILE) as HICON
}

unsafe fn themed(size: i32) -> HICON {
    if let Some(p) = theme_own_icon() {
        return load_file_icon(&p, size);
    }
    let accent = accent_rgb();
    let res = base_icon();
    // 一般造型、顏色又和內建的一樣：不用另外做，直接用程式本身的圖示
    if res == 1 && !differs(accent) {
        return null_mut();
    }
    match load_pixels(res, size) {
        Some((mut px, pre)) => {
            if differs(accent) {
                tint(&mut px, accent);
            }
            make_icon(&px, size, pre)
        }
        None => null_mut(),
    }
}

// ───────────── 套到視窗 ─────────────

unsafe fn default_icon(big: bool) -> HICON {
    let (w, h) = if big { (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON)) } else { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, w, h, LR_DEFAULTCOLOR | LR_SHARED) as HICON
}

/// 把目前的圖示套到一個視窗上（主視窗，以及每個新開的對話框）
pub fn apply_to(h: HWND) {
    if h.is_null() {
        return;
    }
    unsafe {
        let (big, small) = (BIG.load(Ordering::Relaxed) as HICON, SMALL.load(Ordering::Relaxed) as HICON);
        SendMessageW(h, WM_SETICON, ICON_BIG as usize, if big.is_null() { default_icon(true) } else { big } as isize);
        SendMessageW(h, WM_SETICON, ICON_SMALL as usize, if small.is_null() { default_icon(false) } else { small } as isize);
    }
}

/// 主題、強調色或設定變了：重做圖示，套到主視窗和開著的對話框；捷徑也要換的話在背景處理
pub fn refresh() {
    unsafe {
        let (big, small) = if enabled() { (themed(GetSystemMetrics(SM_CXICON).max(32)), themed(GetSystemMetrics(SM_CXSMICON).max(16))) } else { (null_mut(), null_mut()) };
        let old_big = BIG.swap(big as isize, Ordering::Relaxed) as HICON;
        let old_small = SMALL.swap(small as isize, Ordering::Relaxed) as HICON;
        apply_to(crate::app::hmain());
        for h in crate::skin::open_dialogs() {
            apply_to(h);
        }
        for old in [old_big, old_small] {
            if !old.is_null() {
                DestroyIcon(old);
            }
        }
    }
    sync_shortcuts();
}

// ───────────── 捷徑 ─────────────

/// 捷徑用的圖示檔：portable_config\_cache\appicon\<強調色>[-acg]-<畫法版本>.ico（自訂主題自帶 icon.ico 時直接用它）。
/// 回傳 None＝用程式本身的圖示
fn icon_file() -> Option<PathBuf> {
    if !enabled() {
        return None;
    }
    if let Some(p) = theme_own_icon() {
        return Some(p);
    }
    let accent = accent_rgb();
    let res = base_icon();
    if res == 1 && !differs(accent) {
        return None;
    }
    let shape = if res == 2 { "-acg" } else { "" };
    let dir = crate::util::config_dir().join("_cache").join("appicon");
    // 檔名帶畫法的版本：換色的做法改了以後，舊版畫的（例如淺色底配白色播放鍵、看不到的那種）不再沿用；
    // 檔名不同，Windows 的圖示快取也會跟著換新的
    let file = dir.join(format!("{:02X}{:02X}{:02X}{shape}{ICO_VER}.ico", accent.0, accent.1, accent.2));
    if !file.is_file() {
        // 舊版畫法留下的檔案順手清掉（這個資料夾只放這裡產生的圖示）
        for old in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if old.extension().is_some_and(|e| e.eq_ignore_ascii_case("ico")) && !old.file_stem().is_some_and(|n| n.to_string_lossy().ends_with(ICO_VER)) {
                let _ = std::fs::remove_file(old);
            }
        }
        let mut images = Vec::new();
        for &s in ICO_SIZES {
            if let Some((mut px, _)) = unsafe { load_pixels(res, s) } {
                if differs(accent) {
                    tint(&mut px, accent);
                }
                images.push((s, px));
            }
        }
        if images.is_empty() {
            return None;
        }
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&file, build_ico(&images)).ok()?;
    }
    Some(file)
}

/// 使用者自己加入的捷徑（放在桌面、開始功能表、工作列以外的）
pub fn extra_shortcuts() -> Vec<PathBuf> {
    crate::appcfg::ext("icon_shortcuts", "").split('|').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect()
}

/// 加入一個捷徑到「也要換圖示」的清單
pub fn add_shortcut(path: &str) {
    let mut list = extra_shortcuts();
    let p = PathBuf::from(path);
    if !list.iter().any(|x| same_path(x, &p)) {
        list.push(p);
        let s: Vec<String> = list.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        crate::appcfg::set_ext("icon_shortcuts", &s.join("|"));
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().replace('/', "\\").eq_ignore_ascii_case(&b.to_string_lossy().replace('/', "\\"))
}

fn lnk_files(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                lnk_files(&p, depth - 1, out);
            }
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
            out.push(p);
        }
    }
}

/// 會去找捷徑的地方：桌面、開始功能表、工作列釘選、開始畫面釘選、快速啟動
fn shortcut_dirs() -> Vec<(PathBuf, u32)> {
    let mut v = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE") {
        v.push((PathBuf::from(&home).join("Desktop"), 0));
        v.push((PathBuf::from(&home).join("OneDrive").join("Desktop"), 0));
        v.push((PathBuf::from(&home).join("OneDrive").join("桌面"), 0));
    }
    if let Some(app) = std::env::var_os("APPDATA") {
        let ms = PathBuf::from(&app).join("Microsoft");
        v.push((ms.join("Windows").join("Start Menu"), 3));
        let ql = ms.join("Internet Explorer").join("Quick Launch");
        v.push((ql.clone(), 0));
        v.push((ql.join("User Pinned").join("TaskBar"), 1));
        v.push((ql.join("User Pinned").join("StartMenu"), 1));
        v.push((ql.join("User Pinned").join("ImplicitAppShortcuts"), 2));
    }
    v
}

/// 可能要處理的捷徑：上面那些地方找到的（要再確認是不是指向這個程式），加上使用者自己加入的（一律處理）
fn candidate_shortcuts() -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    for (dir, depth) in shortcut_dirs() {
        lnk_files(&dir, depth, &mut found);
    }
    let mut out: Vec<(PathBuf, bool)> = Vec::new();
    for p in extra_shortcuts() {
        if p.is_file() && !out.iter().any(|x| same_path(&x.0, &p)) {
            out.push((p, true));
        }
    }
    for p in found {
        if !out.iter().any(|x| same_path(&x.0, &p)) {
            out.push((p, false));
        }
    }
    out
}

/// 把一個捷徑的圖示改成 icon（None＝改回程式本身的圖示）。ours＝使用者自己加入的，不用再確認目標；
/// 其他的要指向這個程式才動。已經是那個圖示就不動。回傳有沒有改
fn set_lnk_icon(lnk: &Path, icon: Option<&Path>, exe: &Path, ours: bool) -> bool {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READWRITE};
    use windows::Win32::UI::Shell::{IShellLinkW, SHChangeNotify, ShellLink, SHCNE_UPDATEITEM, SHCNF_PATHW};
    let text = |buf: &[u16]| String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)]);
    unsafe {
        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER) else { return false };
        let Ok(file) = link.cast::<IPersistFile>() else { return false };
        let path = HSTRING::from(lnk.as_os_str());
        if file.Load(PCWSTR(path.as_ptr()), STGM_READWRITE).is_err() {
            return false;
        }
        let mut buf = [0u16; 1024];
        if !ours {
            // 4＝SLGP_RAWPATH：照捷徑裡記的路徑，不去解析環境變數
            if link.GetPath(&mut buf, std::ptr::null_mut(), 4).is_err() || !same_path(Path::new(&text(&buf)), exe) {
                return false;
            }
        }
        let want = icon.unwrap_or(exe);
        let mut index = 0i32;
        buf.fill(0);
        if link.GetIconLocation(&mut buf, &mut index).is_ok() {
            let cur = text(&buf);
            // 沒指定圖示＝用目標程式的圖示
            let cur_is_exe = cur.is_empty() || same_path(Path::new(&cur), exe);
            if (icon.is_none() && cur_is_exe) || (icon.is_some() && same_path(Path::new(&cur), want) && index == 0) {
                return false;
            }
        }
        let w = HSTRING::from(want.as_os_str());
        if link.SetIconLocation(PCWSTR(w.as_ptr()), 0).is_err() || file.Save(PCWSTR(path.as_ptr()), true).is_err() {
            return false;
        }
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(path.as_ptr() as _), None);
        true
    }
}

/// 照目前的設定把捷徑的圖示換好（在背景做）。關掉設定時改回程式本身的圖示
pub fn sync_shortcuts() {
    // 從來沒開過這個功能：什麼都不碰
    if !shortcuts_on() && !crate::appcfg::ext_on("theme_icon_lnk_used", false) {
        return;
    }
    let icon = if shortcuts_on() { icon_file() } else { None };
    if shortcuts_on() {
        crate::appcfg::set_ext("theme_icon_lnk_used", "yes");
    } else {
        crate::appcfg::set_ext("theme_icon_lnk_used", "no");
    }
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
        let Ok(exe) = std::env::current_exe() else { return };
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let mut changed = 0;
            for (lnk, ours) in candidate_shortcuts() {
                if set_lnk_icon(&lnk, icon.as_deref(), &exe, ours) {
                    changed += 1;
                }
            }
            if changed > 0 {
                use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
                SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            }
            if init.is_ok() {
                CoUninitialize();
            }
        }
    });
}

/// 偏好設定的「加入其他捷徑…」
pub fn add_shortcut_dialog(owner: HWND) {
    let name = format!("{} (*.lnk)", crate::lang::tr("ai.lnk_filter"));
    if let Some(p) = crate::util::open_dialog_with(owner, &[&name, "*.lnk"], &crate::lang::tr("pf.theme_icon_add"), true) {
        add_shortcut(&p);
        if !shortcuts_on() {
            crate::appcfg::set_ext("theme_icon_lnk", "yes");
        }
        sync_shortcuts();
        crate::prefs::rebuild_theme_pages();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_round_trips() {
        for c in [(245u8, 166u8, 35u8), (255, 90, 140), (30, 144, 255), (10, 10, 10), (255, 255, 255), (0, 200, 120)] {
            let (h, s, v) = rgb_to_hsv(c.0, c.1, c.2);
            let b = hsv_to_rgb(h, s, v);
            assert!((c.0 as i32 - b.0 as i32).abs() <= 1 && (c.1 as i32 - b.1 as i32).abs() <= 1 && (c.2 as i32 - b.2 as i32).abs() <= 1, "{c:?} → {b:?}");
        }
    }

    #[test]
    fn amber_stays_and_other_accents_change() {
        // 預設的琥珀橘、差一點點的橘：不換
        assert!(!differs((245, 166, 35)) && !differs((240, 150, 40)));
        // 粉紅、藍、紫、灰：換
        assert!(differs((255, 90, 140)) && differs((64, 156, 255)) && differs((150, 110, 255)) && differs((128, 128, 128)));
    }

    #[test]
    fn tint_moves_the_amber_to_the_accent_and_leaves_white_alone() {
        // 一個琥珀色的點、一個白色的點、一個全透明的點
        let mut px = [0xFFF5A623u32, 0xFFFFFFFF, 0x00F5A623];
        tint(&mut px, (64, 156, 255));
        let (h, s, _) = rgb_to_hsv((px[0] >> 16) as u8, (px[0] >> 8) as u8, px[0] as u8);
        let (ah, _, _) = rgb_to_hsv(64, 156, 255);
        assert!((h - ah).abs() < 12.0, "色相 {h} 應該接近 {ah}");
        assert!(s > 0.5);
        assert_eq!(px[1], 0xFFFFFFFF);
        assert_eq!(px[2], 0x00F5A623);
        // 透明度不變
        assert_eq!(px[0] >> 24, 0xFF);
    }

    /// 16×16 的假圖示：琥珀色的底，中間 6×6 的白色播放鍵，四個角透明
    fn fake_icon() -> Vec<u32> {
        let n = 16;
        let mut px = vec![0xFFF5A623u32; n * n];
        for y in 5..11 {
            for x in 5..11 {
                px[y * n + x] = 0xFFFFFBF0;
            }
        }
        for i in [0, n - 1, n * (n - 1), n * n - 1] {
            px[i] = 0;
        }
        px
    }

    #[test]
    fn a_very_light_accent_gets_a_dark_play_button() {
        // 接近白色（仿 IINA 深色的強調色）、亮黃色（仿 PotPlayer）：白色播放鍵會看不到，要換成深色
        for accent in [(0xF2u8, 0xF2u8, 0xF7u8), (0xFA, 0xE1, 0x00), (255, 255, 255)] {
            assert!(dark_play(accent), "{accent:?}");
            let mut px = fake_icon();
            tint(&mut px, accent);
            let (body, play) = (rgb_of(px[16 + 8]), rgb_of(px[8 * 16 + 8]));
            let (lb, lp) = (luminance(body.0, body.1, body.2), luminance(play.0, play.1, play.2));
            assert!(lb > 0.55, "{accent:?} 底色應該是亮的：{body:?}");
            assert!(lp < 0.06, "{accent:?} 播放鍵應該是深色：{play:?}");
            // 對比要夠（至少 7:1）
            assert!((lb + 0.05) / (lp + 0.05) > 7.0, "{accent:?}");
            // 透明的角還是透明
            assert_eq!(px[0], 0);
        }
    }

    #[test]
    fn the_gloss_on_the_body_does_not_leave_a_grey_line_beside_the_dark_play_button() {
        // 底色上半部有一層亮面（和白色混了 18%），亮面的邊界斜斜地穿過播放鍵兩旁
        let n = 64usize;
        let mut px = vec![0u32; n * n];
        for y in 0..n {
            for x in 0..n {
                let gloss = (y as f32) < 30.0 + x as f32 * 0.08;
                let mixw = |c: u32| if gloss { (c * 82 + 255 * 18) / 100 } else { c };
                px[y * n + x] = 0xFF00_0000 | mixw(0xF5) << 16 | mixw(0xA6) << 8 | mixw(0x23);
            }
        }
        for y in 20..44 {
            for x in 24..40 {
                px[y * n + x] = 0xFFFFFBF0;
            }
        }
        tint(&mut px, (0xF2, 0xF2, 0xF7));
        let lum = |x: usize, y: usize| {
            let (r, g, b) = rgb_of(px[y * n + x]);
            luminance(r, g, b)
        };
        // 播放鍵本身是深色
        assert!(lum(32, 32) < 0.06);
        // 播放鍵左右各六格、亮面邊界附近那幾列：都還是亮的底色
        for y in 26..40 {
            for x in (18..24).chain(40..46) {
                assert!(lum(x, y) > 0.55, "({x},{y}) 變暗了：{:08X}", px[y * n + x]);
            }
        }
    }

    #[test]
    fn ordinary_and_dark_accents_keep_the_white_play_button() {
        // 藍、粉紅、綠、原本的琥珀：播放鍵維持白色
        for accent in [(64u8, 156u8, 255u8), (0xF4, 0x8F, 0xB1), (0x4C, 0xC3, 0x8A), (0xF5, 0xA6, 0x23), (0xFF, 0xB3, 0x47)] {
            assert!(!dark_play(accent), "{accent:?}");
            let mut px = fake_icon();
            tint(&mut px, accent);
            assert_eq!(px[8 * 16 + 8], 0xFFFFFBF0, "{accent:?}");
        }
        // 黑色的強調色：底色變深（以前只褪成淺灰，白色播放鍵一樣看不清楚）
        let mut px = fake_icon();
        tint(&mut px, (0x10, 0x10, 0x10));
        let body = rgb_of(px[16 + 8]);
        assert!(luminance(body.0, body.1, body.2) < 0.2, "{body:?}");
        assert_eq!(px[8 * 16 + 8], 0xFFFFFBF0);
    }

    #[test]
    fn premultiplied_pixels_are_recognised_and_round_trip() {
        let straight = [0x80FF8000u32, 0xFFF5A623, 0x00000000];
        assert!(!looks_premultiplied(&straight));
        let mut pre = straight;
        premultiply(&mut pre);
        assert_eq!(pre[0], 0x80804000);
        assert!(looks_premultiplied(&pre));
        unpremultiply(&mut pre);
        assert!(((pre[0] >> 16) & 0xff) >= 0xFD && ((pre[0] >> 8) & 0xff).abs_diff(0x80) <= 2);
    }

    #[test]
    fn ico_file_has_one_entry_per_size_with_the_right_offsets() {
        let images = vec![(16, vec![0xFF112233u32; 256]), (32, vec![0u32; 1024])];
        let ico = build_ico(&images);
        assert_eq!(&ico[..6], &[0, 0, 1, 0, 2, 0]);
        // 第一張：16×16，資料緊接在兩筆目錄後面
        assert_eq!(ico[6], 16);
        let size0 = u32::from_le_bytes(ico[14..18].try_into().unwrap()) as usize;
        let off0 = u32::from_le_bytes(ico[18..22].try_into().unwrap()) as usize;
        assert_eq!(off0, 6 + 32);
        assert_eq!(size0, 40 + 16 * 16 * 4 + 4 * 16);
        let off1 = u32::from_le_bytes(ico[34..38].try_into().unwrap()) as usize;
        assert_eq!(off1, off0 + size0);
        assert_eq!(ico.len(), off1 + 40 + 32 * 32 * 4 + 4 * 32);
        // 點陣圖標頭的高度是兩倍；第一個點是左下角（BGRA）
        assert_eq!(i32::from_le_bytes(ico[off0 + 8..off0 + 12].try_into().unwrap()), 32);
        assert_eq!(&ico[off0 + 40..off0 + 44], &[0x33, 0x22, 0x11, 0xFF]);
        // 全透明的那一張：遮罩全部是 1
        assert!(ico[ico.len() - 4 * 32..].iter().all(|b| *b == 0xFF));
    }

    #[test]
    fn shortcut_paths_compare_without_case_or_slash_direction() {
        assert!(same_path(Path::new(r"C:\Apps\AmberPlayer.exe"), Path::new("c:/apps/amberplayer.EXE")));
        assert!(!same_path(Path::new(r"C:\Apps\AmberPlayer.exe"), Path::new(r"C:\Apps2\AmberPlayer.exe")));
    }
}
