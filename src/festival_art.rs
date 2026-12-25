//! 節慶標誌的圖和對齊資料。這個檔案由 tools/festival_art.py 產生，不要手改。
//! 每一筆：內嵌的 PNG、原本的標誌外框在這張圖裡的位置（x, y, 寬, 高，單位是圖的像素）。
//! 寬度 0 表示這張還沒有圖，程式會維持原本的標誌。

pub struct Art {
    pub png: &'static [u8],
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

macro_rules! art {
    ($n:literal, $x:literal, $y:literal, $w:literal, $h:literal) => {
        Art { png: include_bytes!(concat!("../res/festival/", $n, ".png")), x: $x, y: $y, w: $w, h: $h }
    };
}

/// 依序：樣式（icon、potd、potl、gom、mx、acg、yt、bili）× 節日（跨年、春節、元宵、情人節、端午、中秋、萬聖節、聖誕節）
#[rustfmt::skip]
pub static ART: [[Art; 8]; 8] = [
    [
        art!("icon_newyear", 32.25, 58.12, 192.00, 192.00),
        art!("icon_cny", 15.00, 0.00, 192.00, 192.00),
        art!("icon_lantern", 0.00, 0.00, 192.00, 192.00),
        art!("icon_valentine", 13.50, 30.75, 192.00, 192.00),
        art!("icon_dragonboat", 10.50, 19.12, 192.00, 192.00),
        art!("icon_midautumn", 0.00, 33.00, 192.00, 192.00),
        art!("icon_halloween", 12.75, 32.62, 192.00, 192.00),
        art!("icon_xmas", 31.12, 24.38, 192.00, 192.00),
    ],
    [
        art!("potd_newyear", 28.50, 60.00, 192.00, 192.00),
        art!("potd_cny", 11.62, 4.50, 192.00, 192.00),
        art!("potd_lantern", 2.62, 0.38, 192.00, 192.00),
        art!("potd_valentine", 7.12, 25.88, 192.00, 192.00),
        art!("potd_dragonboat", 9.00, 9.00, 192.00, 192.00),
        art!("potd_midautumn", 0.38, 51.38, 192.00, 192.00),
        art!("potd_halloween", 5.25, 37.50, 192.00, 192.00),
        art!("potd_xmas", 26.62, 22.12, 192.00, 192.00),
    ],
    [
        art!("potl_newyear", 31.50, 57.38, 192.00, 192.00),
        art!("potl_cny", 9.38, 4.12, 192.00, 192.00),
        art!("potl_lantern", 0.38, 5.25, 192.00, 192.00),
        art!("potl_valentine", 15.38, 33.00, 192.00, 192.00),
        art!("potl_dragonboat", 22.12, 6.75, 192.00, 192.00),
        art!("potl_midautumn", 0.38, 36.00, 192.00, 192.00),
        art!("potl_halloween", 6.00, 40.50, 192.00, 192.00),
        art!("potl_xmas", 40.88, 26.25, 192.00, 192.00),
    ],
    [
        art!("gom_newyear", 26.25, 46.12, 192.00, 192.00),
        art!("gom_cny", 20.62, 16.12, 192.00, 192.00),
        art!("gom_lantern", 16.12, 16.12, 192.00, 192.00),
        art!("gom_valentine", 16.12, 21.38, 192.00, 192.00),
        art!("gom_dragonboat", 16.12, 34.12, 192.00, 192.00),
        art!("gom_midautumn", 16.12, 37.50, 192.00, 192.00),
        art!("gom_halloween", 16.12, 30.00, 192.00, 192.00),
        art!("gom_xmas", 35.62, 30.00, 192.00, 192.00),
    ],
    [
        art!("mx_newyear", 61.22, 54.94, 160.00, 198.09),
        art!("mx_cny", 31.43, 42.17, 160.00, 198.09),
        art!("mx_lantern", 25.62, 4.26, 160.00, 198.09),
        art!("mx_valentine", 36.07, 34.05, 160.00, 198.09),
        art!("mx_dragonboat", 4.73, 24.76, 160.00, 198.09),
        art!("mx_midautumn", 11.70, 49.91, 160.00, 198.09),
        art!("mx_halloween", 29.11, 40.62, 160.00, 198.09),
        art!("mx_xmas", 70.12, 45.65, 160.00, 198.09),
    ],
    [
        art!("acg_newyear", 8.62, 24.00, 96.00, 96.00),
        art!("acg_cny", 0.19, 3.00, 96.00, 96.00),
        art!("acg_lantern", 0.19, 0.38, 96.00, 96.00),
        art!("acg_valentine", 2.06, 5.06, 96.00, 96.00),
        art!("acg_dragonboat", 3.56, 3.00, 96.00, 96.00),
        art!("acg_midautumn", 0.19, 14.62, 96.00, 96.00),
        art!("acg_halloween", 3.56, 19.31, 96.00, 96.00),
        art!("acg_xmas", 21.00, 14.25, 96.00, 96.00),
    ],
    [
        art!("yt_newyear", 10.50, 27.94, 96.00, 72.00),
        art!("yt_cny", 2.25, 3.00, 96.00, 72.00),
        art!("yt_lantern", 7.88, 11.62, 96.00, 72.00),
        art!("yt_valentine", 8.06, 10.12, 96.00, 72.00),
        art!("yt_dragonboat", 1.31, 8.44, 96.00, 72.00),
        art!("yt_midautumn", 0.19, 23.44, 96.00, 72.00),
        art!("yt_halloween", 6.75, 16.69, 96.00, 72.00),
        art!("yt_xmas", 20.06, 16.12, 96.00, 72.00),
    ],
    [
        art!("bili_newyear", 5.06, 9.62, 96.00, 67.76),
        art!("bili_cny", 1.69, 2.30, 96.00, 67.76),
        art!("bili_lantern", 5.06, 2.30, 96.00, 67.76),
        art!("bili_valentine", 5.25, 2.30, 96.00, 67.76),
        art!("bili_dragonboat", 9.75, 2.30, 96.00, 67.76),
        art!("bili_midautumn", 0.19, 2.30, 96.00, 67.76),
        art!("bili_halloween", 10.50, 2.30, 96.00, 67.76),
        art!("bili_xmas", 18.19, 2.30, 96.00, 67.76),
    ],
];
