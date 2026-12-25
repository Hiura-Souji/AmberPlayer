//! 節慶標誌：節日期間，待機畫面的標誌整張換成節慶版（戴聖誕帽、掛燈籠、抱著南瓜燈……）。
//!
//! 每一種主題的標誌（琥珀方塊、PotPlayer 的圓、Modern X 的三角形、標題列的小圖示……）各有一套
//! 畫好的節慶版，內嵌在主程式裡（res/festival/*.png，對齊資料在 festival_art.rs）。
//! 畫的時候把圖裡「原本的標誌」對齊到平常標誌的位置，所以版面不會跳。
//! 有自訂 LOGO 或隱藏 LOGO 時不換。偏好設定 › 外觀可以選：自動（依節日）、不顯示、或指定某一個節日。
//! 設定存在 ext 的 festival_logo：auto／off／節日代號。測試日期用 festival_test（例如 2027-02-06）。

use crate::festival_art::ART;
use crate::gfx::G;
use windows_sys::Win32::Foundation::{COLORREF, RECT};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fest {
    NewYear,
    Cny,
    Lantern,
    Valentine,
    DragonBoat,
    MidAutumn,
    Halloween,
    Xmas,
}

/// 哪一種主題的標誌
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// 程式圖示（琥珀色方塊）
    Icon,
    /// PotPlayer 風格的圓（深色、淺色主題各一套）
    Pot,
    /// GOM 風格的橘色圓
    Gom,
    /// Modern X 的線條三角形
    ModernX,
    /// ACG 標題列的小方塊
    Acg,
    /// YouTube 風格的紅色小方塊
    Youtube,
    /// B 站風格的小電視
    Bili,
}

/// 節日代號（設定檔、圖檔檔名都用這個），順序和 festival_art.rs 的 ART 一樣
pub const KEYS: [(&str, Fest); 8] = [
    ("newyear", Fest::NewYear),
    ("cny", Fest::Cny),
    ("lantern", Fest::Lantern),
    ("valentine", Fest::Valentine),
    ("dragonboat", Fest::DragonBoat),
    ("midautumn", Fest::MidAutumn),
    ("halloween", Fest::Halloween),
    ("xmas", Fest::Xmas),
];

/// 農曆節日的國曆日期：(春節月, 日, 端午月, 日, 中秋月, 日)，從 LUNAR_FIRST 年開始一年一列。
/// 除夕＝春節前一天、元宵＝春節後 14 天。表以外的年份只剩國曆節日。
const LUNAR_FIRST: i32 = 2025;
#[rustfmt::skip]
const LUNAR: &[(u32, u32, u32, u32, u32, u32)] = &[
    (1, 29, 5, 31, 10, 6), // 2025
    (2, 17, 6, 19, 9, 25), // 2026
    (2, 6, 6, 9, 9, 15), // 2027
    (1, 26, 5, 28, 10, 3), // 2028
    (2, 13, 6, 16, 9, 22), // 2029
    (2, 3, 6, 5, 9, 12), // 2030
    (1, 23, 6, 24, 10, 1), // 2031
    (2, 11, 6, 12, 9, 19), // 2032
    (1, 31, 6, 1, 9, 8), // 2033
    (2, 19, 6, 20, 9, 27), // 2034
    (2, 8, 6, 10, 9, 16), // 2035
    (1, 28, 5, 30, 10, 4), // 2036
    (2, 15, 6, 18, 9, 24), // 2037
    (2, 4, 6, 7, 9, 13), // 2038
    (1, 24, 5, 27, 10, 2), // 2039
    (2, 12, 6, 14, 9, 20), // 2040
    (2, 1, 6, 3, 9, 10), // 2041
    (1, 22, 6, 22, 9, 28), // 2042
    (2, 10, 6, 11, 9, 17), // 2043
    (1, 30, 5, 31, 10, 5), // 2044
    (2, 17, 6, 19, 9, 25), // 2045
    (2, 6, 6, 8, 9, 15), // 2046
    (1, 26, 5, 29, 10, 4), // 2047
    (2, 14, 6, 15, 9, 22), // 2048
    (2, 2, 6, 4, 9, 11), // 2049
    (1, 23, 6, 23, 9, 30), // 2050
    (2, 11, 6, 13, 9, 19), // 2051
    (2, 1, 6, 1, 9, 7), // 2052
    (2, 19, 6, 20, 9, 26), // 2053
    (2, 8, 6, 10, 9, 16), // 2054
    (1, 28, 5, 30, 10, 5), // 2055
    (2, 15, 6, 17, 9, 24), // 2056
    (2, 4, 6, 6, 9, 13), // 2057
    (1, 24, 6, 25, 10, 2), // 2058
    (2, 12, 6, 14, 9, 21), // 2059
    (2, 2, 6, 3, 9, 9), // 2060
];

/// 從西元 1970-01-01 起算的天數
fn days(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 這一天是哪個節日（沒有就 None）
///
/// 春節：除夕～初五；元宵、情人節、端午、中秋：當天和前一天；
/// 萬聖節：10/29～10/31；聖誕節：12/20～12/25；跨年／元旦：12/30～1/1。
/// 撞期時農曆節日優先（例如春節期間的情人節還是顯示春節）。
pub fn on(y: i32, m: u32, d: u32) -> Option<Fest> {
    let t = days(y, m, d);
    // 春節最早是 1/21，除夕不會跨到前一年，所以只看當年那一列
    if let Some(&(cm, cd, dm, dd, mm, md)) = usize::try_from(y - LUNAR_FIRST).ok().and_then(|i| LUNAR.get(i)) {
        let cny = days(y, cm, cd);
        if (cny - 1..=cny + 4).contains(&t) {
            return Some(Fest::Cny);
        }
        if (cny + 13..=cny + 14).contains(&t) {
            return Some(Fest::Lantern);
        }
        let db = days(y, dm, dd);
        if (db - 1..=db).contains(&t) {
            return Some(Fest::DragonBoat);
        }
        let ma = days(y, mm, md);
        if (ma - 1..=ma).contains(&t) {
            return Some(Fest::MidAutumn);
        }
    }
    match (m, d) {
        (12, 30..=31) | (1, 1) => Some(Fest::NewYear),
        (2, 13..=14) => Some(Fest::Valentine),
        (10, 29..=31) => Some(Fest::Halloween),
        (12, 20..=25) => Some(Fest::Xmas),
        _ => None,
    }
}

fn parse_date(s: &str) -> Option<(i32, u32, u32)> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some((y, m, d))
}

/// 設定值：auto（依節日）、off（不顯示）、或節日代號（一直顯示那一個）。舊版存的 yes／no 也認得
pub fn mode() -> String {
    match crate::appcfg::ext("festival_logo", "auto").as_str() {
        "no" | "off" => "off".into(),
        k if KEYS.iter().any(|(n, _)| *n == k) => k.to_string(),
        _ => "auto".into(),
    }
}

pub fn set_mode(v: &str) {
    crate::appcfg::set_ext("festival_logo", v);
}

fn today() -> (i32, u32, u32) {
    unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        (t.wYear as i32, t.wMonth as u32, t.wDay as u32)
    }
}

/// 現在要顯示哪個節日的標誌
pub fn active() -> Option<Fest> {
    let m = mode();
    match m.as_str() {
        "off" => None,
        "auto" => {
            let (y, mo, d) = parse_date(&crate::appcfg::ext("festival_test", "")).unwrap_or_else(today);
            on(y, mo, d)
        }
        k => KEYS.iter().find(|(n, _)| *n == k).map(|(_, f)| *f),
    }
}

/// 0xRRGGBB → COLORREF
const fn rgb(v: u32) -> COLORREF {
    ((v & 0xFF) << 16) | (v & 0xFF00) | (v >> 16)
}

/// 這個樣式要用 ART 的哪一列；None＝這個主題現在的顏色和畫好的圖不一樣（改過主題色），維持原本的標誌
fn art_row(style: Style) -> Option<usize> {
    let th = crate::idlecfg::themed();
    let accent_is = |list: &[u32]| list.iter().any(|c| rgb(*c) == th.accent);
    match style {
        Style::Icon => Some(0),
        // 圓的顏色是主題的文字色：深色主題是深灰圓，淺色主題是淺灰圓
        Style::Pot => Some(if crate::idle::is_dark(th.idle_text) { 1 } else { 2 }),
        Style::Gom => accent_is(&[0xFF8A1F, 0xF07800]).then_some(3),
        Style::ModernX => accent_is(&[0x4FA3F7, 0x1E88E5]).then_some(4),
        Style::Acg => accent_is(&[0xFF8FBA, 0xEE5F95]).then_some(5),
        Style::Youtube => accent_is(&[0xFF0000]).then_some(6),
        Style::Bili => Some(7),
    }
}

/// 節日期間把標誌整張換成節慶版。r＝平常標誌的外框。
/// 回傳 true＝已經畫了，呼叫的人就不用再畫內建標誌。
pub fn logo(g: Option<&G>, r: &RECT, style: Style) -> bool {
    let Some(g) = g else { return false };
    // 有自訂或隱藏 LOGO 時不換
    if crate::idlecfg::get().logo.is_some() {
        return false;
    }
    let Some(f) = active() else { return false };
    let Some(row) = art_row(style) else { return false };
    let a = &ART[row][f as usize];
    // 寬度 0＝這張沒有圖
    if a.w <= 0.0 {
        return false;
    }
    let Some((iw, ih)) = crate::gfx::mem_size(a.png) else { return false };
    // 圖裡的標誌外框（a.x、a.y、a.w、a.h）對齊到 r
    let k = (r.right - r.left) as f32 / a.w;
    let ky = (r.bottom - r.top) as f32 / a.h;
    let k = (k + ky) / 2.0;
    let (cx, cy) = ((r.left + r.right) as f32 / 2.0, (r.top + r.bottom) as f32 / 2.0);
    g.image_mem(a.png, cx - (a.x + a.w / 2.0) * k, cy - (a.y + a.h / 2.0) * k, iw as f32 * k, ih as f32 * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_days() {
        assert_eq!(on(2026, 12, 19), None);
        assert_eq!(on(2026, 12, 20), Some(Fest::Xmas));
        assert_eq!(on(2026, 12, 25), Some(Fest::Xmas));
        assert_eq!(on(2026, 12, 26), None);
        assert_eq!(on(2026, 12, 29), None);
        assert_eq!(on(2026, 12, 30), Some(Fest::NewYear));
        assert_eq!(on(2027, 1, 1), Some(Fest::NewYear));
        assert_eq!(on(2027, 1, 2), None);
        assert_eq!(on(2027, 2, 14), Some(Fest::Valentine));
        assert_eq!(on(2027, 10, 28), None);
        assert_eq!(on(2027, 10, 31), Some(Fest::Halloween));
        assert_eq!(on(2027, 11, 1), None);
    }

    #[test]
    fn lunar_days() {
        // 2027：春節 2/6、元宵 2/20、端午 6/9、中秋 9/15
        assert_eq!(on(2027, 2, 4), None);
        assert_eq!(on(2027, 2, 5), Some(Fest::Cny)); // 除夕
        assert_eq!(on(2027, 2, 10), Some(Fest::Cny)); // 初五
        assert_eq!(on(2027, 2, 11), None);
        assert_eq!(on(2027, 2, 19), Some(Fest::Lantern));
        assert_eq!(on(2027, 2, 20), Some(Fest::Lantern));
        assert_eq!(on(2027, 2, 21), None);
        assert_eq!(on(2027, 6, 8), Some(Fest::DragonBoat));
        assert_eq!(on(2027, 6, 9), Some(Fest::DragonBoat));
        assert_eq!(on(2027, 6, 10), None);
        assert_eq!(on(2027, 9, 15), Some(Fest::MidAutumn));
        assert_eq!(on(2027, 9, 16), None);
        // 2028：春節 1/26（除夕 1/25）
        assert_eq!(on(2028, 1, 25), Some(Fest::Cny));
    }

    #[test]
    fn overlap_and_range() {
        // 2029 春節 2/13：情人節落在初二，顯示春節
        assert_eq!(on(2029, 2, 14), Some(Fest::Cny));
        // 表以外的年份只剩國曆節日
        assert_eq!(on(2024, 2, 10), None);
        assert_eq!(on(2024, 12, 25), Some(Fest::Xmas));
        assert_eq!(on(2090, 12, 25), Some(Fest::Xmas));
        // 表的每一列都是合理的日期，而且依序是春節 < 端午 < 中秋
        for (i, &(cm, cd, dm, dd, mm, md)) in LUNAR.iter().enumerate() {
            let y = LUNAR_FIRST + i as i32;
            assert!((1..=2).contains(&cm) && (5..=6).contains(&dm) && (9..=10).contains(&mm), "{y}");
            assert!(days(y, cm, cd) >= days(y, 1, 21) && days(y, cm, cd) <= days(y, 2, 20), "{y}");
            assert!(days(y, dm, dd) - days(y, cm, cd) > 100 && days(y, mm, md) - days(y, dm, dd) > 90, "{y}");
        }
    }

    #[test]
    fn day_number() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2000, 3, 1), 11017);
        assert_eq!(days(2027, 1, 1) - days(2026, 12, 31), 1);
        assert_eq!(days(2028, 3, 1) - days(2028, 2, 28), 2);
    }

    #[test]
    fn test_date_key() {
        assert_eq!(parse_date("2027-02-06"), Some((2027, 2, 6)));
        assert_eq!(parse_date("xmas"), None);
        assert_eq!(parse_date("2027-13-01"), None);
        assert_eq!(parse_date(""), None);
    }

    #[test]
    fn keys_match_art_order() {
        // ART 的欄位順序就是 KEYS 的順序，也是 Fest 的數值
        for (i, (_, f)) in KEYS.iter().enumerate() {
            assert_eq!(*f as usize, i);
        }
        assert_eq!(ART.len(), 8);
        assert!(ART.iter().all(|row| row.len() == KEYS.len()));
        assert_eq!(rgb(0xFF8A1F), 0x001F_8AFF);
    }
}
