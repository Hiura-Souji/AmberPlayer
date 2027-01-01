//! 磨砂玻璃（主題設定 glass=yes 時使用）。
//! 把主視窗的工作區當成一張畫布：清楚的背景圖和「模糊＋半透明底色」兩張各算一次放快取，
//! 待機畫面、控制列、左側工具列、播放清單各自取自己位置的那一塊，接起來就是連續的背景。
//! 不用系統的毛玻璃效果，Windows 7～11 都一樣；重畫時只是貼圖，不會一直重算。

use crate::gfx::{argb, G};
use crate::theme;
use crate::util::*;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

/// 模糊用的縮小倍率（先縮小再模糊，速度快很多，看起來一樣）
const DOWN: usize = 8;

/// 直接存取像素的點陣圖
struct Dib {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
}

impl Dib {
    unsafe fn new(w: i32, h: i32) -> Option<Dib> {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bmp as _);
        Some(Dib { dc, bmp, old, bits: bits as *mut u32, w, h })
    }

    fn px(&mut self) -> &mut [u32] {
        // bits 指向 w*h 個 32 位元像素，跟著 Dib 一起釋放
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp as _);
            DeleteDC(self.dc);
        }
    }
}

struct Canvas {
    key: u64,
    sharp: Dib,
    frost: Dib,
}

thread_local! {
    static CANVAS: RefCell<Option<Canvas>> = const { RefCell::new(None) };
}

/// 背景圖：idle.ini 設定的優先，其次是主題自帶的；空字串＝用主題顏色畫的光暈。
/// 琥珀娘主題有它自己的一格（idlecfg::background 會挑對的那一項），在別的主題選的圖不會跑到她身後
fn picture() -> String {
    crate::idlecfg::background().unwrap_or_else(theme::bg_image)
}

/// 現在的背景圖是不是隨程式附的 name 那一張（只比檔名，不分大小寫）
pub fn picture_is(name: &str) -> bool {
    std::path::Path::new(&picture()).file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(name))
}

/// 有沒有背景圖（有的話初始頁要留位置給它）
pub fn has_picture() -> bool {
    let p = picture();
    !p.is_empty() && std::path::Path::new(&p).is_file()
}

fn main_size() -> (i32, i32) {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(crate::app::hmain(), &mut rc) };
    (rc.right.max(1), rc.bottom.max(1))
}

type Rgb = [f32; 3];

/// COLORREF（BBGGRR）→ [藍, 綠, 紅]，和 DIB 的位元組順序相同
fn rgb(c: COLORREF) -> Rgb {
    [((c >> 16) & 0xff) as f32, ((c >> 8) & 0xff) as f32, (c & 0xff) as f32]
}

fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// 把小圖平滑放大到 out；加一點點抖色，漸層才不會有一圈一圈的色階
fn upscale(small: &[Rgb], sw: usize, sh: usize, out: &mut [u32], w: usize, h: usize) {
    const DITHER: [[f32; 4]; 4] = [[0.03, 0.53, 0.16, 0.66], [0.78, 0.28, 0.91, 0.41], [0.22, 0.72, 0.09, 0.59], [0.97, 0.47, 0.84, 0.34]];
    if sw == 0 || sh == 0 {
        return;
    }
    let at = |p: usize, n: usize| -> (usize, usize, f32) {
        let f = ((p as f32 + 0.5) / DOWN as f32 - 0.5).max(0.0);
        let i = (f as usize).min(n - 1);
        (i, (i + 1).min(n - 1), (f - i as f32).min(1.0))
    };
    let xs: Vec<(usize, usize, f32)> = (0..w).map(|x| at(x, sw)).collect();
    let mut row: Vec<Rgb> = vec![[0.0; 3]; sw];
    for y in 0..h {
        let (y0, y1, ty) = at(y, sh);
        for (x, r) in row.iter_mut().enumerate() {
            *r = lerp(small[y0 * sw + x], small[y1 * sw + x], ty);
        }
        let d = &DITHER[y & 3];
        for ((x, o), (x0, x1, tx)) in out[y * w..(y + 1) * w].iter_mut().enumerate().zip(&xs) {
            let c = lerp(row[*x0], row[*x1], *tx);
            let e = d[x & 3];
            let q = |v: f32| (v + e).clamp(0.0, 255.0) as u32;
            *o = q(c[0]) | q(c[1]) << 8 | q(c[2]) << 16;
        }
    }
}

/// 縮小（每 DOWN×DOWN 取平均）
fn downscale(px: &[u32], w: usize, h: usize, sw: usize, sh: usize) -> Vec<Rgb> {
    let mut v = vec![[0.0; 3]; sw * sh];
    for sy in 0..sh {
        for sx in 0..sw {
            let (mut a, mut n) = ([0u32; 3], 0u32);
            // 隔行取樣就夠了，反正接著要模糊
            for y in (sy * DOWN..((sy + 1) * DOWN).min(h)).step_by(2) {
                for p in &px[y * w + sx * DOWN..y * w + ((sx + 1) * DOWN).min(w)] {
                    a[0] += p & 0xff;
                    a[1] += (p >> 8) & 0xff;
                    a[2] += (p >> 16) & 0xff;
                    n += 1;
                }
            }
            let n = n.max(1) as f32;
            v[sy * sw + sx] = [a[0] as f32 / n, a[1] as f32 / n, a[2] as f32 / n];
        }
    }
    v
}

/// 橫向＋直向方框模糊一次（邊緣重複最後一個像素）
fn blur(v: &mut [Rgb], w: usize, h: usize, r: usize) {
    let pass = |src: &[Rgb], dst: &mut [Rgb], n: usize, lines: usize, step: usize, line: usize| {
        let k = 1.0 / (2 * r + 1) as f32;
        for l in 0..lines {
            let at = |i: isize| src[l * line + i.clamp(0, n as isize - 1) as usize * step];
            let mut s = [0.0f32; 3];
            for i in -(r as isize)..=r as isize {
                let p = at(i);
                (0..3).for_each(|c| s[c] += p[c]);
            }
            for i in 0..n {
                dst[l * line + i * step] = [s[0] * k, s[1] * k, s[2] * k];
                let (a, b) = (at(i as isize + r as isize + 1), at(i as isize - r as isize));
                (0..3).for_each(|c| s[c] += a[c] - b[c]);
            }
        }
    };
    let mut t = v.to_vec();
    pass(v, &mut t, w, h, 1, w);
    pass(&t, v, h, w, w, 1);
}

/// 播音樂時：把封面填滿、加點飽和度，當成整個視窗的背景（之後再模糊）
fn from_cover(c: &crate::music::Cover, sw: usize, sh: usize) -> Vec<Rgb> {
    let k = (c.w as f32 / sw as f32).min(c.h as f32 / sh as f32);
    let (ox, oy) = ((c.w as f32 - sw as f32 * k) / 2.0, (c.h as f32 - sh as f32 * k) / 2.0);
    let mut v = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        let cy = ((oy + (y as f32 + 0.5) * k) as usize).min(c.h - 1);
        for x in 0..sw {
            let p = c.px[cy * c.w + ((ox + (x as f32 + 0.5) * k) as usize).min(c.w - 1)];
            let p = [(p & 0xff) as f32, ((p >> 8) & 0xff) as f32, ((p >> 16) & 0xff) as f32];
            let g = p[0] * 0.114 + p[1] * 0.587 + p[2] * 0.299;
            v.push(p.map(|q| (g + (q - g) * 1.35).clamp(0.0, 255.0)));
        }
    }
    v
}

/// 沒有背景圖時：用主題的三個光暈色畫柔和的漸層；cw＝不含播放清單的寬度
fn aurora(th: &theme::Colors, sw: usize, sh: usize, cw: usize) -> Vec<Rgb> {
    let base = rgb(th.idle_bg);
    let blobs = [(0.12f32, 0.10f32, 0.62f32, th.glow[0]), (0.92, 0.30, 0.55, th.glow[1]), (0.45, 1.05, 0.60, th.glow[2])];
    let asp = cw as f32 / sh.max(1) as f32;
    let mut v = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        let fy = y as f32 / sh.max(1) as f32;
        for x in 0..sw {
            let fx = x as f32 / cw.max(1) as f32;
            let mut c = base;
            for (bx, by, r, col) in blobs {
                let (dx, dy) = ((fx - bx) * asp.max(1.0).sqrt(), (fy - by) / asp.min(1.0).sqrt());
                c = lerp(c, rgb(col), 0.92 * (-(dx * dx + dy * dy) / (r * r) * 1.6).exp());
            }
            v.push(c);
        }
    }
    v
}

/// 光點、星芒、花瓣（位置固定，放大縮小視窗時不會亂跳）
fn sparkle(g: &G, th: &theme::Colors, w: i32, h: i32, dpi: u32) {
    let s = |v: f32| v * dpi as f32 / 96.0;
    // 固定種子的簡單亂數
    let mut seed = 20_261_222u32;
    let mut rnd = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed % 10_000) as f32 / 10_000.0
    };
    let white = 0x00FF_FFFF;
    let k = if th.dark { 1 } else { 2 };
    for _ in 0..26 {
        let (x, y, r) = (rnd() * w as f32, rnd() * h as f32, s(8.0 + rnd() * 46.0));
        g.circle(x as i32, y as i32, r as i32, argb(white, 14 * k));
        g.ring(x as i32, y as i32, r as i32, argb(white, 26 * k), s(1.0));
    }
    // 四角星芒
    for _ in 0..34 {
        let (x, y, r) = (rnd() * w as f32, rnd() * h as f32, s(2.5 + rnd() * 8.0));
        let n = r * 0.16;
        let p = [(0.0, -r), (n, -n), (r, 0.0), (n, n), (0.0, r), (-n, n), (-r, 0.0), (-n, -n)].map(|(a, b)| (x + a, y + b));
        g.polygon_f(&p, argb(white, 150));
    }
    // 花瓣：一頭尖、一頭有缺口
    for i in 0..22 {
        let (x, y, r, a) = (rnd() * w as f32, rnd() * h as f32, s(7.0 + rnd() * 9.0), rnd() * std::f32::consts::TAU);
        let shape = [(0.0f32, 1.0f32), (-0.42, 0.55), (-0.62, 0.0), (-0.5, -0.55), (-0.22, -0.9), (0.0, -0.68), (0.22, -0.9), (0.5, -0.55), (0.62, 0.0), (0.42, 0.55)];
        let (sn, cs) = a.sin_cos();
        let p = shape.map(|(px, py)| (x + (px * cs - py * sn) * r, y + (px * sn + py * cs) * r));
        let c = if i % 3 == 0 { white } else { crate::gfx::mix(th.accent, white, 0.35) };
        g.curve_f(&p, argb(c, if th.dark { 70 } else { 120 }));
    }
}

/// 右邊播放清單底下：把左邊的畫面左右翻轉接過去，顏色才會連續
fn mirror(px: &mut [u32], w: usize, cw: usize) {
    if cw == 0 || cw >= w {
        return;
    }
    for row in px.chunks_exact_mut(w) {
        for x in cw..w {
            row[x] = row[(2 * cw - 1).saturating_sub(x)];
        }
    }
}

/// cw＝不含播放清單的寬度：背景圖只排在這一塊，打開清單時主角才不會被蓋住
#[allow(clippy::too_many_arguments)]
unsafe fn build(key: u64, w: i32, h: i32, cw: i32, th: &theme::Colors, pic: &str, dim: i32, cover: Option<&crate::music::Cover>) -> Option<Canvas> {
    let mut sharp = Dib::new(w, h)?;
    let mut frost = Dib::new(w, h)?;
    let (uw, uh) = (w as usize, h as usize);
    let (sw, sh) = (uw.div_ceil(DOWN), uh.div_ceil(DOWN));
    let rc = rect(0, 0, cw, h);
    let r = (sc(28, dpi_of(crate::app::hmain())) as usize / DOWN).max(1);
    if let Some(c) = cover {
        // 背景本身就是模糊的封面，混入主題底色讓字看得清楚
        let mut v = from_cover(c, sw, sh);
        for _ in 0..3 {
            blur(&mut v, sw, sh, r * 2);
        }
        let bg = rgb(th.idle_bg);
        v.iter_mut().for_each(|p| *p = lerp(*p, bg, if th.dark { 0.45 } else { 0.55 }));
        upscale(&v, sw, sh, sharp.px(), uw, uh);
        let card = rgb(th.idle_card);
        v.iter_mut().for_each(|p| *p = lerp(*p, card, if th.dark { 0.35 } else { 0.45 }));
        upscale(&v, sw, sh, frost.px(), uw, uh);
        return Some(Canvas { key, sharp, frost });
    }
    let g = G::new(sharp.dc);
    let drawn = !pic.is_empty() && g.as_ref().is_some_and(|g| g.image_cover_fast(pic, &rc));
    if drawn {
        if let Some(g) = g.as_ref().filter(|_| dim > 0) {
            g.fill_rect(&rc, argb(th.idle_bg, (dim * 255 / 100) as u8));
        }
    } else {
        upscale(&aurora(th, sw, sh, (cw as usize).div_ceil(DOWN)), sw, sh, sharp.px(), uw, uh);
        if let Some(g) = &g {
            sparkle(g, th, cw, h, dpi_of(crate::app::hmain()));
        }
    }
    drop(g);
    GdiFlush();
    if drawn {
        mirror(sharp.px(), uw, cw as usize);
    }
    let mut v = downscale(sharp.px(), uw, uh, sw, sh);
    for _ in 0..3 {
        blur(&mut v, sw, sh, r);
    }
    let (tint, a) = (rgb(th.idle_card), th.glass_a as f32 / 100.0);
    for p in &mut v {
        *p = lerp(*p, tint, a);
    }
    upscale(&v, sw, sh, frost.px(), uw, uh);
    Some(Canvas { key, sharp, frost })
}

/// 確認快取是最新的，再交給 f 使用
fn with_canvas(f: impl FnOnce(&Canvas)) {
    let th = crate::idlecfg::themed();
    let (w, h) = main_size();
    let cw = (w - crate::app::panel_width(w, dpi_of(crate::app::hmain()))).max(1);
    let pic = picture();
    let dim = crate::idlecfg::get().background_dim;
    let cover = if crate::music::active() { crate::music::cover() } else { None };
    let mut hs = DefaultHasher::new();
    cover.as_ref().map(|c| c.id).hash(&mut hs);
    (w, h, cw, &pic, dim, th.idle_bg, th.idle_card, th.glass_a, th.glow, th.accent, th.dark).hash(&mut hs);
    let key = hs.finish();
    CANVAS.with(|c| {
        let Ok(mut c) = c.try_borrow_mut() else { return };
        if c.as_ref().is_none_or(|x| x.key != key) {
            // 先放掉舊的，不要同時佔兩份記憶體
            *c = None;
            *c = unsafe { build(key, w, h, cw, &th, &pic, dim, cover.as_deref()) };
            // 換了背景：其他區塊也要跟著重畫
            unsafe {
                for x in [crate::app::hvideo(), crate::app::hbar(), crate::side::hwnd(), crate::playlist::hwnd()] {
                    if !x.is_null() {
                        InvalidateRect(x, null(), 0);
                    }
                }
            }
        }
        if let Some(x) = c.as_ref() {
            f(x);
        }
    });
}

/// 沒有使用磨砂主題時釋放快取
pub fn release() {
    CANVAS.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut() {
            *c = None;
        }
    });
}

/// 視窗在畫布上的位置
fn origin(h: HWND) -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    unsafe {
        MapWindowPoints(h, crate::app::hmain(), &mut p, 1);
    }
    (p.x, p.y)
}

/// 把整個視窗的背景貼上清楚的背景圖
pub unsafe fn backdrop(dc: HDC, h: HWND, rc: &RECT) {
    let (ox, oy) = origin(h);
    with_canvas(|c| {
        BitBlt(dc, rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top, c.sharp.dc, ox + rc.left, oy + rc.top, SRCCOPY);
    });
}

/// 背景在視窗 (x, y) 的顏色（文字淡出用）
pub fn color_at(h: HWND, x: i32, y: i32) -> Option<COLORREF> {
    let (ox, oy) = origin(h);
    let mut r = None;
    with_canvas(|c| {
        let (x, y) = ((x + ox).clamp(0, c.sharp.w - 1), (y + oy).clamp(0, c.sharp.h - 1));
        // x、y 已限制在點陣圖範圍內
        let p = unsafe { *c.sharp.bits.add((y * c.sharp.w + x) as usize) };
        r = Some((p & 0xff) << 16 | (p & 0xff00) | (p >> 16) & 0xff);
    });
    r
}

/// 磨砂面板；radius＝0 時是直角（整條控制列、播放清單）
pub unsafe fn card(dc: HDC, g: Option<&G>, h: HWND, r: &RECT, radius: i32) {
    if r.right <= r.left || r.bottom <= r.top {
        return;
    }
    let (ox, oy) = origin(h);
    let th = theme::cur();
    with_canvas(|c| {
        let done = radius > 0
            && g.is_some_and(|g| {
                // 角各留 k×k 給 GDI+ 畫（要反鋸齒），其餘三條直的直接從磨砂圖複製。
                // 整塊都交給 GDI+ 用貼圖筆刷填的話，待機畫面那塊大面板每畫一次要 50 毫秒左右，
                // 看板娘換圖的彈跳動畫每一格都要重畫，就會一頓一頓的
                let k = radius + 1;
                let inside = ox + r.left >= 0 && oy + r.top >= 0 && ox + r.right <= c.frost.w && oy + r.bottom <= c.frost.h;
                if !inside || r.right - r.left < k * 4 || r.bottom - r.top < k * 4 {
                    return g.round_texture(r, radius, c.frost.bits, c.frost.w, c.frost.h, ox, oy);
                }
                g.flush();
                for (x0, y0, x1, y1) in crate::gfx::straight_bands(r, k) {
                    BitBlt(dc, x0, y0, x1 - x0, y1 - y0, c.frost.dc, ox + x0, oy + y0, SRCCOPY);
                }
                g.round_texture_corners(r, radius, k, c.frost.bits, c.frost.w, c.frost.h, ox, oy)
            });
        if !done {
            BitBlt(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, c.frost.dc, ox + r.left, oy + r.top, SRCCOPY);
        }
    });
    if let Some(g) = g.filter(|_| radius > 0) {
        // 亮邊：玻璃的反光
        g.round_outline(r, radius, argb(0x00FF_FFFF, if th.dark { 38 } else { 170 }), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_color_stays_flat() {
        // 純色經過縮小、模糊、放大後還是同一個顏色（邊緣也不能變暗）
        let (w, h) = (101usize, 45usize);
        let (sw, sh) = (w.div_ceil(DOWN), h.div_ceil(DOWN));
        let src = vec![0x0040_80C0u32; w * h];
        let mut v = downscale(&src, w, h, sw, sh);
        blur(&mut v, sw, sh, 3);
        let mut out = vec![0u32; w * h];
        upscale(&v, sw, sh, &mut out, w, h);
        for p in out {
            for s in [0, 8, 16] {
                let (a, b) = ((p >> s) & 0xff, (0x0040_80C0u32 >> s) & 0xff);
                assert!(a.abs_diff(b) <= 1, "{p:06X}");
            }
        }
    }

    #[test]
    fn mirror_fills_panel() {
        let mut v = vec![1, 2, 3, 0, 0, 1, 2, 3, 0, 0];
        mirror(&mut v, 5, 3);
        assert_eq!(v, [1, 2, 3, 3, 2, 1, 2, 3, 3, 2]);
        // 清單比左邊還寬時不能超出範圍
        let mut v = vec![7, 0, 0, 0];
        mirror(&mut v, 4, 1);
        assert_eq!(v, [7, 7, 7, 7]);
    }

    #[test]
    fn blur_handles_tiny_canvas() {
        let mut v = vec![[10.0, 20.0, 30.0]; 1];
        blur(&mut v, 1, 1, 5);
        assert!((v[0][1] - 20.0).abs() < 0.01);
    }

    /// 4K 畫布的運算時間（手動執行：--ignored --nocapture）
    #[test]
    #[ignore]
    fn time_4k() {
        let (w, h) = (3840usize, 2160usize);
        let (sw, sh) = (w.div_ceil(DOWN), h.div_ceil(DOWN));
        let mut px = vec![0x0040_80C0u32; w * h];
        let t = std::time::Instant::now();
        let mut v = downscale(&px, w, h, sw, sh);
        for _ in 0..3 {
            blur(&mut v, sw, sh, 7);
        }
        upscale(&v, sw, sh, &mut px, w, h);
        println!("4K frost: {:?}", t.elapsed());
    }
}
