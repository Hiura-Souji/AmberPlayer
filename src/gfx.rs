//! GDI+ 反鋸齒繪圖（圓角矩形、圓形），給控制列和待機畫面用；文字仍用 GDI。

use std::ptr::null_mut;
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;

static TOKEN: OnceLock<usize> = OnceLock::new();

pub fn startup() -> bool {
    *TOKEN.get_or_init(|| {
        let mut token = 0usize;
        let input = GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 0 };
        let st = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if st == 0 {
            token
        } else {
            0
        }
    }) != 0
}

/// COLORREF（0x00BBGGRR）＋透明度 → GDI+ 的 ARGB
pub fn argb(c: COLORREF, a: u8) -> u32 {
    let (r, g, b) = (c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff);
    (a as u32) << 24 | r << 16 | g << 8 | b
}

/// 兩色混合，t=0 → a，t=1 → b
pub fn mix(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let ch = |s: u32| -> u32 {
        let x = ((a >> s) & 0xff) as f32;
        let y = ((b >> s) & 0xff) as f32;
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << s
    };
    ch(0) | ch(8) | ch(16)
}

pub struct G(*mut GpGraphics);

thread_local! {
    /// 待機畫面自訂圖片的快取（路徑, 圖片, 寬, 高）；每次重畫都讀檔太慢（LOGO＋背景，最多留 4 張）
    static IMG: std::cell::RefCell<Vec<(String, usize, u32, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 讀取圖片（PNG、JPG、BMP、GIF、ICO 等，GDI+ 支援的格式），失敗回傳 None
fn image(path: &str) -> Option<(*mut GpImage, u32, u32)> {
    if !startup() {
        return None;
    }
    IMG.with(|c| {
        if let Some((_, img, w, h)) = c.borrow().iter().find(|x| x.0 == path) {
            return if *img == 0 { None } else { Some((*img as *mut GpImage, *w, *h)) };
        }
        unsafe {
            let wp: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            let mut img = null_mut();
            let (mut w, mut h) = (0u32, 0u32);
            if GdipLoadImageFromFile(wp.as_ptr(), &mut img) != 0 || img.is_null() {
                img = null_mut();
            } else {
                GdipGetImageWidth(img, &mut w);
                GdipGetImageHeight(img, &mut h);
            }
            let mut v = c.borrow_mut();
            if v.len() >= 4 {
                let (_, old, _, _) = v.remove(0);
                if old != 0 {
                    GdipDisposeImage(old as *mut GpImage);
                }
            }
            v.push((path.to_string(), img as usize, w, h));
            if img.is_null() || w == 0 || h == 0 {
                None
            } else {
                Some((img, w, h))
            }
        }
    })
}

thread_local! {
    /// 內嵌圖片（節慶裝飾）的快取：(資料位址, 圖片, 寬, 高)；十幾張小圖，載入後就一直留著
    static MEM: std::cell::RefCell<Vec<(usize, usize, u32, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 讀取內嵌在程式裡的圖片（PNG）；轉成預乘透明度的點陣圖，之後每次重畫都不用再解碼
fn image_mem(data: &'static [u8]) -> Option<(*mut GpImage, u32, u32)> {
    if !startup() {
        return None;
    }
    MEM.with(|c| {
        let key = data.as_ptr() as usize;
        if let Some((_, img, w, h)) = c.borrow().iter().find(|x| x.0 == key) {
            return if *img == 0 { None } else { Some((*img as *mut GpImage, *w, *h)) };
        }
        const FMT_32PARGB: i32 = 0x000E_200B;
        let (mut out, mut w, mut h) = (null_mut::<GpBitmap>(), 0u32, 0u32);
        unsafe {
            let st = windows_sys::Win32::UI::Shell::SHCreateMemStream(data.as_ptr(), data.len() as u32);
            if !st.is_null() {
                let mut img = null_mut();
                if GdipLoadImageFromStream(st, &mut img) == 0 && !img.is_null() {
                    GdipGetImageWidth(img, &mut w);
                    GdipGetImageHeight(img, &mut h);
                    if w == 0 || h == 0 || GdipCloneBitmapAreaI(0, 0, w as i32, h as i32, FMT_32PARGB, img as *mut GpBitmap, &mut out) != 0 {
                        out = null_mut();
                    }
                    GdipDisposeImage(img);
                }
                // 複製出來的點陣圖已經不需要串流：IUnknown::Release（虛擬函式表第 3 個）
                let vtbl = *(st as *const *const [usize; 3]);
                let release: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 = std::mem::transmute((*vtbl)[2]);
                release(st);
            }
        }
        c.borrow_mut().push((key, out as usize, w, h));
        if out.is_null() {
            None
        } else {
            Some((out as *mut GpImage, w, h))
        }
    })
}

thread_local! {
    /// 人物插圖（琥珀娘、自訂主題的看板人物）的快取：(路徑, 圖片, 寬, 高)。和待機畫面的圖分開放，才不會互相擠掉。
    /// 最多留 KEEP_MAX 張，滿了丟最久沒用到的。以前只留 6 張、先進先出：節日期間是節慶服裝加六套穿搭共七張輪流，
    /// 每點一下要的那張都剛好被擠掉，每次都得重新讀檔解碼，點了要等一下才換
    static KEEP: std::cell::RefCell<Vec<(String, usize, u32, u32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 讀取帶透明度的圖片檔（PNG），轉成預乘透明度的點陣圖留在記憶體。
/// 轉完就放開檔案，更新程式要換檔時不會被占住；讀不到也記下來，不會每次重畫都再試一次
fn image_keep(path: &str) -> Option<(*mut GpImage, u32, u32)> {
    if !startup() {
        return None;
    }
    KEEP.with(|c| {
        {
            let mut v = c.borrow_mut();
            if let Some(i) = v.iter().position(|x| x.0 == path) {
                // 剛用過的排到最後面（最不會被丟掉）
                let e = v.remove(i);
                let out = if e.1 == 0 { None } else { Some((e.1 as *mut GpImage, e.2, e.3)) };
                v.push(e);
                return out;
            }
        }
        const FMT_32PARGB: i32 = 0x000E_200B;
        let (mut out, mut w, mut h) = (null_mut::<GpBitmap>(), 0u32, 0u32);
        unsafe {
            let wp: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            let mut img = null_mut();
            if GdipLoadImageFromFile(wp.as_ptr(), &mut img) == 0 && !img.is_null() {
                GdipGetImageWidth(img, &mut w);
                GdipGetImageHeight(img, &mut h);
                // 太大的圖不收：使用者換成自己的大圖時不會吃掉一堆記憶體
                if w == 0 || h == 0 || w > 4096 || h > 4096 {
                    out = null_mut();
                } else if h > KEEP_MAX_H {
                    // 比畫面上用得到的大很多（附的圖最高 960）：先縮小再留著，省記憶體，之後每次畫也比較快
                    let (nw, nh) = (((w as u64 * KEEP_MAX_H as u64) / h as u64).max(1) as i32, KEEP_MAX_H as i32);
                    let mut g = null_mut();
                    if GdipCreateBitmapFromScan0(nw, nh, 0, FMT_32PARGB, null_mut(), &mut out) == 0 && !out.is_null() && GdipGetImageGraphicsContext(out as *mut GpImage, &mut g) == 0 {
                        GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
                        GdipDrawImageRectI(g, img, 0, 0, nw, nh);
                        GdipDeleteGraphics(g);
                        (w, h) = (nw as u32, nh as u32);
                    } else {
                        out = null_mut();
                    }
                } else if GdipCloneBitmapAreaI(0, 0, w as i32, h as i32, FMT_32PARGB, img as *mut GpBitmap, &mut out) != 0 {
                    out = null_mut();
                }
                GdipDisposeImage(img);
            }
            let mut v = c.borrow_mut();
            if v.len() >= KEEP_MAX {
                let (_, old, _, _) = v.remove(0);
                if old != 0 {
                    GdipDisposeImage(old as *mut GpImage);
                }
            }
            v.push((path.to_string(), out as usize, w, h));
        }
        if out.is_null() {
            None
        } else {
            Some((out as *mut GpImage, w, h))
        }
    })
}

/// 把圖片等比例縮進 size×size，回傳帶透明度的像素（0xAARRGGBB、沒有預乘、由上到下）；
/// 四周空的地方是透明的。做主題圖示用
pub fn render_image_argb(path: &str, size: i32) -> Option<Vec<u32>> {
    const FMT_32ARGB: i32 = 0x0026_200A;
    if !startup() || size <= 0 {
        return None;
    }
    unsafe {
        let wp: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let mut img = null_mut();
        if GdipLoadImageFromFile(wp.as_ptr(), &mut img) != 0 || img.is_null() {
            return None;
        }
        let (mut iw, mut ih) = (0u32, 0u32);
        GdipGetImageWidth(img, &mut iw);
        GdipGetImageHeight(img, &mut ih);
        let mut out = None;
        let mut bmp = null_mut::<GpBitmap>();
        if iw > 0 && ih > 0 && GdipCreateBitmapFromScan0(size, size, 0, FMT_32ARGB, null_mut(), &mut bmp) == 0 && !bmp.is_null() {
            let mut g = null_mut();
            if GdipGetImageGraphicsContext(bmp as *mut GpImage, &mut g) == 0 {
                let k = (size as f64 / iw as f64).min(size as f64 / ih as f64);
                let (w, h) = (((iw as f64 * k).round() as i32).max(1), ((ih as f64 * k).round() as i32).max(1));
                GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
                GdipDrawImageRectI(g, img, (size - w) / 2, (size - h) / 2, w, h);
                GdipDeleteGraphics(g);
                let rc = Rect { X: 0, Y: 0, Width: size, Height: size };
                let mut data: BitmapData = std::mem::zeroed();
                // 1＝ImageLockModeRead
                if GdipBitmapLockBits(bmp, &rc, 1, FMT_32ARGB, &mut data) == 0 {
                    let mut px = Vec::with_capacity((size * size) as usize);
                    for y in 0..size as isize {
                        let row = (data.Scan0 as *const u8).offset(y * data.Stride as isize) as *const u32;
                        px.extend_from_slice(std::slice::from_raw_parts(row, size as usize));
                    }
                    GdipBitmapUnlockBits(bmp, &mut data);
                    out = Some(px);
                }
            }
            GdipDisposeImage(bmp as *mut GpImage);
        }
        GdipDisposeImage(img);
        out
    }
}

/// 先把一張背景圖讀進記憶體並解碼好（換場景前先準備下一張，換的時候才不用等）
pub fn image_preload(path: &str) {
    if let Some((img, _, _)) = image(path) {
        unsafe {
            GdipImageForceValidation(img);
        }
    }
}

/// 人物插圖的快取最多留幾張
const KEEP_MAX: usize = 16;
/// 人物插圖留在記憶體裡的高度上限（像素）；更高的先縮小
const KEEP_MAX_H: u32 = 1440;

/// 先把一張人物插圖讀進快取（等一下要畫的時候就不用等讀檔）
pub fn keep_preload(path: &str) {
    let _ = image_keep(path);
}

/// 琥珀娘插圖的大小（讀不到回傳 None）
pub fn keep_size(path: &str) -> Option<(u32, u32)> {
    image_keep(path).map(|(_, w, h)| (w, h))
}

/// 把圖片檔等比例縮進 w×h 的點陣（BGRX、由上到下），四周空的地方填 bg；媒體櫃的海報用，可以在背景執行緒呼叫
pub fn render_image_fit(path: &str, w: i32, h: i32, bg: COLORREF) -> Option<Vec<u32>> {
    render_image(path, w, h, bg, false)
}

/// 同上，但把 w×h 填滿（等比例放大、超出的裁掉）；背景圖片的縮圖用
pub fn render_image_cover(path: &str, w: i32, h: i32, bg: COLORREF) -> Option<Vec<u32>> {
    render_image(path, w, h, bg, true)
}

fn render_image(path: &str, w: i32, h: i32, bg: COLORREF, cover: bool) -> Option<Vec<u32>> {
    use windows_sys::Win32::Graphics::Gdi::*;
    if w <= 0 || h <= 0 {
        return None;
    }
    unsafe {
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits: *mut core::ffi::c_void = null_mut();
        let dc = CreateCompatibleDC(null_mut());
        let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bmp.is_null() || bits.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bmp as _);
        let r = RECT { left: 0, top: 0, right: w, bottom: h };
        let b = CreateSolidBrush(bg);
        FillRect(dc, &r, b);
        DeleteObject(b as _);
        let ok = G::new(dc).is_some_and(|g| if cover { g.image_cover(path, &r) } else { g.image_fit(path, &r) });
        GdiFlush();
        let px = ok.then(|| std::slice::from_raw_parts(bits as *const u32, (w * h) as usize).iter().map(|p| p & 0x00FF_FFFF).collect());
        SelectObject(dc, old);
        DeleteObject(bmp as _);
        DeleteDC(dc);
        px
    }
}

/// 內嵌圖片的大小（讀不到回傳 None）
pub fn mem_size(data: &'static [u8]) -> Option<(u32, u32)> {
    image_mem(data).map(|(_, w, h)| (w, h))
}

/// 換圖片後清掉快取
pub fn forget_image() {
    IMG.with(|c| unsafe {
        for (_, old, _, _) in c.borrow_mut().drain(..) {
            if old != 0 {
                GdipDisposeImage(old as *mut GpImage);
            }
        }
    });
}

/// 圓角矩形四個角各 k×k 的小方塊（左上、右上、左下、右下）的左上角座標
pub fn corner_boxes(r: &RECT, k: i32) -> [(i32, i32); 4] {
    [(r.left, r.top), (r.right - k, r.top), (r.left, r.bottom - k), (r.right - k, r.bottom - k)]
}

/// 第 i 個角（順序同 corner_boxes）要畫的形狀：圓弧外框的左上角、圓弧的起始角度，以及圓弧之後順時針接著走的三個點。
/// d＝圓弧的直徑
pub fn corner_shape(r: &RECT, k: i32, d: i32, i: usize) -> (i32, i32, f32, [(i32, i32); 3]) {
    let (l, t, rt, b) = (r.left, r.top, r.right, r.bottom);
    match i {
        // 左上：弧從左邊到上邊，再走 右上 → 右下 → 左下
        0 => (l, t, 180.0, [(l + k, t), (l + k, t + k), (l, t + k)]),
        // 右上：弧從上邊到右邊，再走 右下 → 左下 → 左上
        1 => (rt - d, t, 270.0, [(rt, t + k), (rt - k, t + k), (rt - k, t)]),
        // 左下：弧從下邊到左邊，再走 左上 → 右上 → 右下
        2 => (l, b - d, 90.0, [(l, b - k), (l + k, b - k), (l + k, b)]),
        // 右下：弧從右邊到下邊，再走 左下 → 左上 → 右上
        _ => (rt - d, b - d, 0.0, [(rt - k, b), (rt - k, b - k), (rt, b - k)]),
    }
}

/// 圓角矩形扣掉四個角（各 k×k）以後剩下的三條直的：中間整條、上面那條、下面那條（left, top, right, bottom）
pub fn straight_bands(r: &RECT, k: i32) -> [(i32, i32, i32, i32); 3] {
    [(r.left, r.top + k, r.right, r.bottom - k), (r.left + k, r.top, r.right - k, r.top + k), (r.left + k, r.bottom - k, r.right - k, r.bottom)]
}

impl G {
    pub fn new(dc: HDC) -> Option<G> {
        if !startup() {
            return None;
        }
        let mut g = null_mut();
        unsafe {
            if GdipCreateFromHDC(dc, &mut g) != 0 || g.is_null() {
                return None;
            }
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias8x8);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        }
        Some(G(g))
    }

    unsafe fn path(r: &RECT, radius: i32) -> *mut GpPath {
        let mut p = null_mut();
        GdipCreatePath(FillModeAlternate, &mut p);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let d = (radius * 2).min(w).min(h).max(1);
        GdipAddPathArcI(p, r.left, r.top, d, d, 180.0, 90.0);
        GdipAddPathArcI(p, r.right - d, r.top, d, d, 270.0, 90.0);
        GdipAddPathArcI(p, r.right - d, r.bottom - d, d, d, 0.0, 90.0);
        GdipAddPathArcI(p, r.left, r.bottom - d, d, d, 90.0, 90.0);
        GdipClosePathFigure(p);
        p
    }

    /// 把圖片等比例縮放後置中畫在 r 裡；讀不到圖片回傳 false
    pub fn image_fit(&self, path: &str, r: &RECT) -> bool {
        let Some((img, iw, ih)) = image(path) else { return false };
        let (bw, bh) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        let k = (bw / iw as f64).min(bh / ih as f64);
        let (w, h) = ((iw as f64 * k).round() as i32, (ih as f64 * k).round() as i32);
        let x = r.left + ((bw as i32) - w) / 2;
        let y = r.top + ((bh as i32) - h) / 2;
        unsafe {
            GdipSetInterpolationMode(self.0, InterpolationModeHighQualityBicubic);
            GdipDrawImageRectI(self.0, img, x, y, w, h) == 0
        }
    }

    /// 把圖片填滿 r（等比例放大、超出的部分裁掉）；讀不到圖片回傳 false
    pub fn image_cover(&self, path: &str, r: &RECT) -> bool {
        let Some((img, iw, ih)) = image(path) else { return false };
        let (bw, bh) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        let k = (bw / iw as f64).max(bh / ih as f64);
        let (w, h) = ((iw as f64 * k).round() as i32, (ih as f64 * k).round() as i32);
        let x = r.left + ((bw as i32) - w) / 2;
        let y = r.top + ((bh as i32) - h) / 2;
        unsafe {
            GdipSetClipRectI(self.0, r.left, r.top, r.right - r.left, r.bottom - r.top, CombineModeReplace);
            GdipSetInterpolationMode(self.0, InterpolationModeHighQualityBicubic);
            let ok = GdipDrawImageRectI(self.0, img, x, y, w, h) == 0;
            GdipResetClip(self.0);
            ok
        }
    }

    /// 同 image_cover，但用較快的縮放（磨砂背景在拉動視窗大小時要一直重算）
    pub fn image_cover_fast(&self, path: &str, r: &RECT) -> bool {
        let Some((img, iw, ih)) = image(path) else { return false };
        let (bw, bh) = ((r.right - r.left) as f64, (r.bottom - r.top) as f64);
        let k = (bw / iw as f64).max(bh / ih as f64);
        let (w, h) = ((iw as f64 * k).ceil() as i32, (ih as f64 * k).ceil() as i32);
        let x = r.left + ((bw as i32) - w) / 2;
        let y = r.top + ((bh as i32) - h) / 2;
        unsafe {
            GdipSetInterpolationMode(self.0, if k < 0.6 { InterpolationModeHighQualityBilinear } else { InterpolationModeBilinear });
            GdipDrawImageRectI(self.0, img, x, y, w, h) == 0
        }
    }

    /// 用點陣圖（32 位元、由上到下）填滿圓角矩形；ox、oy＝目前視窗在圖上的位置
    #[allow(clippy::too_many_arguments)]
    pub fn round_texture(&self, r: &RECT, radius: i32, bits: *mut u32, w: i32, h: i32, ox: i32, oy: i32) -> bool {
        // PixelFormat32bppRGB
        const FMT_32RGB: i32 = 0x0002_2009;
        // 只取需要的那一塊
        let (l, t) = ((r.left + ox).max(0), (r.top + oy).max(0));
        let (rr, b) = ((r.right + ox).min(w), (r.bottom + oy).min(h));
        if rr <= l || b <= t || bits.is_null() {
            return false;
        }
        unsafe {
            let mut bmp = null_mut();
            let scan = bits.add((t * w + l) as usize) as *mut u8;
            if GdipCreateBitmapFromScan0(rr - l, b - t, w * 4, FMT_32RGB, scan, &mut bmp) != 0 || bmp.is_null() {
                return false;
            }
            let mut br = null_mut();
            let ok = GdipCreateTexture(bmp as *mut GpImage, WrapModeTileFlipXY, &mut br) == 0 && !br.is_null();
            if ok {
                GdipTranslateTextureTransform(br, (l - ox) as f32, (t - oy) as f32, MatrixOrderPrepend);
                let p = Self::path(r, radius);
                GdipFillPath(self.0, br as *mut GpBrush, p);
                GdipDeletePath(p);
                GdipDeleteBrush(br as *mut GpBrush);
            }
            GdipDisposeImage(bmp as *mut GpImage);
            ok
        }
    }

    /// 同 round_texture，但只畫四個角各 k×k 的那一小塊（k 要比圓角半徑大）。
    /// 大面板整塊用貼圖筆刷填一次要幾十毫秒；中間是直的，呼叫端直接複製就好，只有圓角需要這裡的反鋸齒。
    /// 每個角各用一小塊圖、一條小路徑來畫，花的時間只跟角的大小有關。整塊圖都要在 bits 的範圍裡，不然回傳 false
    #[allow(clippy::too_many_arguments)]
    pub fn round_texture_corners(&self, r: &RECT, radius: i32, k: i32, bits: *mut u32, w: i32, h: i32, ox: i32, oy: i32) -> bool {
        const FMT_32RGB: i32 = 0x0002_2009;
        let (rw, rh) = (r.right - r.left, r.bottom - r.top);
        if bits.is_null() || k <= radius || rw < k * 2 || rh < k * 2 || r.left + ox < 0 || r.top + oy < 0 || r.right + ox > w || r.bottom + oy > h {
            return false;
        }
        let d = (radius * 2).max(1);
        let mut ok = true;
        unsafe {
            for (i, (x, y)) in corner_boxes(r, k).into_iter().enumerate() {
                let mut bmp = null_mut();
                let scan = bits.add(((y + oy) * w + (x + ox)) as usize) as *mut u8;
                if GdipCreateBitmapFromScan0(k, k, w * 4, FMT_32RGB, scan, &mut bmp) != 0 || bmp.is_null() {
                    ok = false;
                    continue;
                }
                let mut br = null_mut();
                if GdipCreateTexture(bmp as *mut GpImage, WrapModeTileFlipXY, &mut br) == 0 && !br.is_null() {
                    GdipTranslateTextureTransform(br, x as f32, y as f32, MatrixOrderPrepend);
                    let mut p = null_mut();
                    GdipCreatePath(FillModeAlternate, &mut p);
                    // 圓弧＋沿著小方塊另外三個角走一圈（順時針）
                    let (ax, ay, start, pts) = corner_shape(r, k, d, i);
                    GdipAddPathArcI(p, ax, ay, d, d, start, 90.0);
                    GdipAddPathLineI(p, pts[0].0, pts[0].1, pts[1].0, pts[1].1);
                    GdipAddPathLineI(p, pts[1].0, pts[1].1, pts[2].0, pts[2].1);
                    GdipClosePathFigure(p);
                    GdipFillPath(self.0, br as *mut GpBrush, p);
                    GdipDeletePath(p);
                    GdipDeleteBrush(br as *mut GpBrush);
                } else {
                    ok = false;
                }
                GdipDisposeImage(bmp as *mut GpImage);
            }
        }
        ok
    }

    /// 把還沒送出去的繪圖送到畫面上（接下來要直接用 GDI 畫同一塊時先呼叫）
    pub fn flush(&self) {
        unsafe {
            GdipFlush(self.0, FlushIntentionSync);
        }
    }

    pub fn ring(&self, cx: i32, cy: i32, r: i32, color: u32, width: f32) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipDrawEllipseI(self.0, pen, cx - r, cy - r, r * 2, r * 2);
            GdipDeletePen(pen);
        }
    }

    pub fn polygon_f(&self, pts: &[(f32, f32)], color: u32) {
        let p: Vec<PointF> = pts.iter().map(|(x, y)| PointF { X: *x, Y: *y }).collect();
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillPolygon(self.0, b as *mut GpBrush, p.as_ptr(), p.len() as i32, FillModeAlternate);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    /// 平滑的封閉曲線（填滿）
    pub fn curve_f(&self, pts: &[(f32, f32)], color: u32) {
        let p: Vec<PointF> = pts.iter().map(|(x, y)| PointF { X: *x, Y: *y }).collect();
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillClosedCurve(self.0, b as *mut GpBrush, p.as_ptr(), p.len() as i32);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    /// 左上到右下的漸層圓角矩形
    pub fn round_gradient(&self, r: &RECT, radius: i32, a: u32, b: u32) {
        unsafe {
            let p1 = Point { X: r.left - 1, Y: r.top - 1 };
            let p2 = Point { X: r.right + 1, Y: r.bottom + 1 };
            let mut br = null_mut();
            if GdipCreateLineBrushI(&p1, &p2, a, b, WrapModeTileFlipXY, &mut br) != 0 {
                return;
            }
            let p = Self::path(r, radius);
            GdipFillPath(self.0, br as *mut GpBrush, p);
            GdipDeletePath(p);
            GdipDeleteBrush(br as *mut GpBrush);
        }
    }

    /// 半透明矩形（背景圖變暗用）
    pub fn fill_rect(&self, r: &RECT, color: u32) {
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillRectangleI(self.0, b as *mut GpBrush, r.left, r.top, r.right - r.left, r.bottom - r.top);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn round_rect(&self, r: &RECT, radius: i32, color: u32) {
        if r.right <= r.left || r.bottom <= r.top {
            return;
        }
        unsafe {
            let p = Self::path(r, radius);
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillPath(self.0, b as *mut GpBrush, p);
            GdipDeleteBrush(b as *mut GpBrush);
            GdipDeletePath(p);
        }
    }

    pub fn round_outline(&self, r: &RECT, radius: i32, color: u32, width: f32) {
        unsafe {
            let p = Self::path(r, radius);
            let mut pen = null_mut();
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipDrawPath(self.0, pen, p);
            GdipDeletePen(pen);
            GdipDeletePath(p);
        }
    }

    pub fn circle(&self, cx: i32, cy: i32, r: i32, color: u32) {
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillEllipseI(self.0, b as *mut GpBrush, cx - r, cy - r, r * 2, r * 2);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }
}

impl G {
    pub fn polygon(&self, pts: &[(i32, i32)], color: u32) {
        let p: Vec<Point> = pts.iter().map(|(x, y)| Point { X: *x, Y: *y }).collect();
        unsafe {
            let mut b = null_mut();
            GdipCreateSolidFill(color, &mut b);
            GdipFillPolygonI(self.0, b as *mut GpBrush, p.as_ptr(), p.len() as i32, FillModeAlternate);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }

    pub fn polygon_outline(&self, pts: &[(i32, i32)], color: u32, width: f32) {
        let p: Vec<Point> = pts.iter().map(|(x, y)| Point { X: *x, Y: *y }).collect();
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipDrawPolygonI(self.0, pen, p.as_ptr(), p.len() as i32);
            GdipDeletePen(pen);
        }
    }

    pub fn line(&self, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width: f32) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(color, width, UnitPixel, &mut pen);
            GdipDrawLineI(self.0, pen, x1, y1, x2, y2);
            GdipDeletePen(pen);
        }
    }

    /// 把內嵌圖片畫到指定位置（拉伸成 w×h）；讀不到圖片回傳 false
    pub fn image_mem(&self, data: &'static [u8], x: f32, y: f32, w: f32, h: f32) -> bool {
        let Some((img, _, _)) = image_mem(data) else { return false };
        unsafe {
            GdipSetInterpolationMode(self.0, InterpolationModeHighQualityBicubic);
            GdipDrawImageRect(self.0, img, x, y, w, h) == 0
        }
    }

    /// 把人物插圖畫到指定位置（拉伸成 w×h）；讀不到圖片回傳 false。
    /// fast＝用比較快的縮放（動畫進行中的那幾格用，停下來的那一格再用高品質的）
    pub fn image_keep_q(&self, path: &str, x: i32, y: i32, w: i32, h: i32, fast: bool) -> bool {
        let Some((img, _, _)) = image_keep(path) else { return false };
        unsafe {
            GdipSetInterpolationMode(self.0, if fast { InterpolationModeBilinear } else { InterpolationModeHighQualityBicubic });
            GdipDrawImageRectI(self.0, img, x, y, w, h) == 0
        }
    }

    /// 上下漸層
    pub fn gradient(&self, r: &RECT, top: u32, bottom: u32) {
        unsafe {
            let p1 = Point { X: r.left, Y: r.top - 1 };
            let p2 = Point { X: r.left, Y: r.bottom + 1 };
            let mut b = null_mut();
            GdipCreateLineBrushI(&p1, &p2, top, bottom, WrapModeTileFlipXY, &mut b);
            GdipFillRectangleI(self.0, b as *mut GpBrush, r.left, r.top, r.right - r.left, r.bottom - r.top);
            GdipDeleteBrush(b as *mut GpBrush);
        }
    }
}

impl Drop for G {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}

#[cfg(test)]
mod band_tests {
    use super::*;

    #[test]
    fn corners_and_bands_cover_the_card_exactly_once() {
        let r = RECT { left: 10, top: 20, right: 210, bottom: 120 };
        let k = 13;
        let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
        let mut hits = vec![0u8; w * h];
        let mut mark = |x0: i32, y0: i32, x1: i32, y1: i32| {
            for y in y0..y1 {
                for x in x0..x1 {
                    hits[(y - r.top) as usize * w + (x - r.left) as usize] += 1;
                }
            }
        };
        for (x0, y0, x1, y1) in straight_bands(&r, k) {
            mark(x0, y0, x1, y1);
        }
        for (x, y) in corner_boxes(&r, k) {
            mark(x, y, x + k, y + k);
        }
        assert!(hits.iter().all(|n| *n == 1));
    }

    #[test]
    fn each_corner_shape_stays_inside_its_own_box() {
        let r = RECT { left: 10, top: 20, right: 210, bottom: 120 };
        let (radius, k) = (12, 13);
        for (i, (x, y)) in corner_boxes(&r, k).into_iter().enumerate() {
            let (ax, ay, start, pts) = corner_shape(&r, k, radius * 2, i);
            // 圓弧那四分之一圈落在小方塊裡
            let (cx, cy) = (ax + radius, ay + radius);
            for deg in [start, start + 45.0, start + 90.0] {
                let (px, py) = (cx as f32 + radius as f32 * deg.to_radians().cos(), cy as f32 + radius as f32 * deg.to_radians().sin());
                assert!(px >= x as f32 - 0.01 && px <= (x + k) as f32 + 0.01 && py >= y as f32 - 0.01 && py <= (y + k) as f32 + 0.01, "角 {i} 的弧跑出去了：{px},{py}");
            }
            // 三個點都是小方塊的角，而且不重複
            for p in pts {
                assert!((p.0 == x || p.0 == x + k) && (p.1 == y || p.1 == y + k), "角 {i}：{p:?}");
            }
            assert!(pts[0] != pts[1] && pts[1] != pts[2] && pts[0] != pts[2]);
        }
    }
}
