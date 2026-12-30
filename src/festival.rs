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
    Children,
    Mothers,
    Teachers,
    DoubleNinth,
    Setsubun,
    Hinamatsuri,
    Tanabata,
    Natsumatsuri,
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
pub const KEYS: [(&str, Fest); 16] = [
    ("newyear", Fest::NewYear),
    ("cny", Fest::Cny),
    ("lantern", Fest::Lantern),
    ("valentine", Fest::Valentine),
    ("dragonboat", Fest::DragonBoat),
    ("midautumn", Fest::MidAutumn),
    ("halloween", Fest::Halloween),
    ("xmas", Fest::Xmas),
    ("children", Fest::Children),
    ("mothers", Fest::Mothers),
    ("teachers", Fest::Teachers),
    ("doubleninth", Fest::DoubleNinth),
    ("setsubun", Fest::Setsubun),
    ("hinamatsuri", Fest::Hinamatsuri),
    ("tanabata", Fest::Tanabata),
    ("natsumatsuri", Fest::Natsumatsuri),
];

/// 農曆節日的國曆日期：[春節月, 日, 端午月, 日, 中秋月, 日, 重陽月, 日]，從 LUNAR_FIRST 年開始一年一列。
/// 除夕＝春節前一天、元宵＝春節後 14 天。表以外的年份只剩國曆節日。
const LUNAR_FIRST: i32 = 2025;
#[rustfmt::skip]
const LUNAR: &[[u32; 8]] = &[
    [1, 29, 5, 31, 10, 6, 10, 29], // 2025
    [2, 17, 6, 19, 9, 25, 10, 18], // 2026
    [2, 6, 6, 9, 9, 15, 10, 8], // 2027
    [1, 26, 5, 28, 10, 3, 10, 26], // 2028
    [2, 13, 6, 16, 9, 22, 10, 16], // 2029
    [2, 3, 6, 5, 9, 12, 10, 5], // 2030
    [1, 23, 6, 24, 10, 1, 10, 24], // 2031
    [2, 11, 6, 12, 9, 19, 10, 12], // 2032
    [1, 31, 6, 1, 9, 8, 10, 1], // 2033
    [2, 19, 6, 20, 9, 27, 10, 20], // 2034
    [2, 8, 6, 10, 9, 16, 10, 9], // 2035
    [1, 28, 5, 30, 10, 4, 10, 27], // 2036
    [2, 15, 6, 18, 9, 24, 10, 17], // 2037
    [2, 4, 6, 7, 9, 13, 10, 7], // 2038
    [1, 24, 5, 27, 10, 2, 10, 26], // 2039
    [2, 12, 6, 14, 9, 20, 10, 14], // 2040
    [2, 1, 6, 3, 9, 10, 10, 3], // 2041
    [1, 22, 6, 22, 9, 28, 10, 22], // 2042
    [2, 10, 6, 11, 9, 17, 10, 11], // 2043
    [1, 30, 5, 31, 10, 5, 10, 29], // 2044
    [2, 17, 6, 19, 9, 25, 10, 18], // 2045
    [2, 6, 6, 8, 9, 15, 10, 8], // 2046
    [1, 26, 5, 29, 10, 4, 10, 27], // 2047
    [2, 14, 6, 15, 9, 22, 10, 16], // 2048
    [2, 2, 6, 4, 9, 11, 10, 5], // 2049
    [1, 23, 6, 23, 9, 30, 10, 24], // 2050
    [2, 11, 6, 13, 9, 19, 10, 13], // 2051
    [2, 1, 6, 1, 9, 7, 10, 30], // 2052
    [2, 19, 6, 20, 9, 26, 10, 20], // 2053
    [2, 8, 6, 10, 9, 16, 10, 9], // 2054
    [1, 28, 5, 30, 10, 5, 10, 28], // 2055
    [2, 15, 6, 17, 9, 24, 10, 17], // 2056
    [2, 4, 6, 6, 9, 13, 10, 6], // 2057
    [1, 24, 6, 25, 10, 2, 10, 25], // 2058
    [2, 12, 6, 14, 9, 21, 10, 14], // 2059
    [2, 2, 6, 3, 9, 9, 10, 2], // 2060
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

/// 國曆節日照哪個地區的日子：兒童節、教師節、母親節各地不同天
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Region {
    /// 臺灣：兒童節 4/4、教師節 9/28
    Tw,
    /// 中國大陸：兒童節 6/1、教師節 9/10（4/4 常常是清明，不適合放節慶圖）
    Cn,
    /// 日本：正月到 1/3、節分、ひな祭り 3/3、こどもの日 5/5、七夕 7/7、夏祭り（お盆 8/13～16）、十五夜（＝中秋）；
    /// 元宵、端午（農曆）、重陽、教師節在日本不過，不顯示
    Jp,
    /// 英國、愛爾蘭：和「國際」一樣，只有母親節是四旬期第四個星期日（復活節前三週，三月前後）
    Uk,
    /// 其他地方：聯合國的世界兒童日 11/20、世界教師日 10/5；母親節五月第二個星期日（美、加、澳、紐等）；
    /// 農曆節日只留春節（元宵、端午、中秋、重陽不顯示）。英國、愛爾蘭也一樣
    Intl,
}

/// 設定檔的地區代號（ext festival_region；auto＝自動判斷）
pub const REGION_KEYS: [(&str, Region); 5] = [("tw", Region::Tw), ("cn", Region::Cn), ("jp", Region::Jp), ("uk", Region::Uk), ("intl", Region::Intl)];

/// 自動判斷地區：正體中文、簡體中文、日文介面各自對應臺灣、中國大陸、日本；
/// 其他語言（英文）看 Windows 的國家／地區，認不出來的算「國際」。
/// country＝兩個字母的國家代碼（TW、GB……），沒有就給空字串
pub fn region_of(lang: &str, country: &str) -> Region {
    match lang {
        "zh-TW" => Region::Tw,
        "zh-CN" => Region::Cn,
        "ja" => Region::Jp,
        _ => match country {
            "TW" => Region::Tw,
            "CN" => Region::Cn,
            "JP" => Region::Jp,
            "GB" | "IE" => Region::Uk,
            _ => Region::Intl,
        },
    }
}

/// 從 Windows 的地區設定名稱（en-GB、zh-Hant-TW……）取出國家代碼
fn country_of(locale: &str) -> &str {
    locale.rsplit('-').next().filter(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())).unwrap_or("")
}

/// Windows 使用者的地區設定名稱
fn system_locale() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..(n.max(1) as usize - 1).min(buf.len())])
}

/// 設定值：auto 或 REGION_KEYS 的代號
pub fn region_mode() -> String {
    let v = crate::appcfg::ext("festival_region", "auto");
    if REGION_KEYS.iter().any(|(k, _)| *k == v) {
        v
    } else {
        "auto".into()
    }
}

pub fn set_region_mode(v: &str) {
    crate::appcfg::set_ext("festival_region", v);
}

/// 現在用哪個地區的日子
pub fn region() -> Region {
    let m = region_mode();
    match REGION_KEYS.iter().find(|(k, _)| *k == m) {
        Some((_, r)) => *r,
        None => region_of(&crate::lang::code(), country_of(&system_locale())),
    }
}

/// 復活節是幾月幾號（西曆；Meeus／Jones／Butcher 演算法）
fn easter(y: i32) -> (u32, u32) {
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let (d, e) = (b / 4, b % 4);
    let f = (b + 8) / 25;
    let g = (b - f + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let (i, k) = (c / 4, c % 4);
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let n = h + l - 7 * m + 114;
    ((n / 31) as u32, (n % 31 + 1) as u32)
}

/// 母親節是五月的第幾號（五月第二個星期日，一定在 8～14 號）
fn mothers_day(y: i32) -> u32 {
    // 1970-01-01 是星期四：(天數 + 4) % 7，0＝星期日
    let wd = (days(y, 5, 1) + 4).rem_euclid(7) as u32;
    8 + (7 - wd) % 7
}

/// 這一天是哪個節日（沒有就 None），兒童節、教師節用臺灣的日子（測試用；程式走 on_in）
#[cfg(test)]
fn on(y: i32, m: u32, d: u32) -> Option<Fest> {
    on_in(Region::Tw, y, m, d)
}

/// 節分是二月幾號（立春的前一天）。立春大多是 2/4；2025～2057 年除以 4 餘 1 的年、2058～2088 年餘 1 或 2 的年是 2/3
fn setsubun_day(y: i32) -> u32 {
    let early = ((2025..=2057).contains(&y) && y % 4 == 1) || ((2058..=2088).contains(&y) && matches!(y % 4, 1 | 2));
    if early {
        2
    } else {
        3
    }
}

/// 這一天是哪個節日（沒有就 None）
///
/// 春節：除夕～初五；其他單日的節日：當天和前一天；
/// 萬聖節：10/29～10/31；聖誕節：12/20～12/25；跨年／元旦：12/30～1/1（日本的正月到 1/3）；夏祭り：8/13～8/16。
/// 各地區只顯示當地會過的：元宵、端午、重陽只有臺灣、中國大陸；中秋多一個日本（十五夜）；
/// 節分、ひな祭り、七夕、夏祭り只有日本；日本沒有教師節。
/// 撞期時農曆節日優先（例如春節期間的情人節還是顯示春節、重陽碰到萬聖節顯示重陽）；
/// 日本過的是國曆，反過來國曆的節日優先。
pub fn on_in(region: Region, y: i32, m: u32, d: u32) -> Option<Fest> {
    let t = days(y, m, d);
    let around = |day: i64| (day - 1..=day).contains(&t);
    let eve_or_day = |fm: u32, fd: u32| around(days(y, fm, fd));
    let chinese = matches!(region, Region::Tw | Region::Cn);
    // 農曆節日。春節最早是 1/21，除夕不會跨到前一年，所以只看當年那一列
    let lunar = || {
        let &[cm, cd, dm, dd, mm, md, nm, nd] = usize::try_from(y - LUNAR_FIRST).ok().and_then(|i| LUNAR.get(i))?;
        let cny = days(y, cm, cd);
        if (cny - 1..=cny + 4).contains(&t) {
            return Some(Fest::Cny);
        }
        if chinese && (cny + 13..=cny + 14).contains(&t) {
            return Some(Fest::Lantern);
        }
        if chinese && eve_or_day(dm, dd) {
            return Some(Fest::DragonBoat);
        }
        if (chinese || region == Region::Jp) && eve_or_day(mm, md) {
            return Some(Fest::MidAutumn);
        }
        if chinese && eve_or_day(nm, nd) {
            return Some(Fest::DoubleNinth);
        }
        None
    };
    // 國曆節日
    let solar = || {
        let children = match region {
            Region::Tw => (4, 4),
            Region::Cn => (6, 1),
            Region::Jp => (5, 5),
            Region::Uk | Region::Intl => (11, 20),
        };
        if eve_or_day(children.0, children.1) {
            return Some(Fest::Children);
        }
        let mothers = if region == Region::Uk {
            let (em, ed) = easter(y);
            days(y, em, ed) - 21
        } else {
            days(y, 5, mothers_day(y))
        };
        if around(mothers) {
            return Some(Fest::Mothers);
        }
        let teachers = match region {
            Region::Cn => Some((9, 10)),
            Region::Tw => Some((9, 28)),
            Region::Uk | Region::Intl => Some((10, 5)),
            Region::Jp => None,
        };
        if teachers.is_some_and(|(fm, fd)| eve_or_day(fm, fd)) {
            return Some(Fest::Teachers);
        }
        if region == Region::Jp {
            if eve_or_day(2, setsubun_day(y)) {
                return Some(Fest::Setsubun);
            }
            match (m, d) {
                (1, 2..=3) => return Some(Fest::NewYear),
                (3, 2..=3) => return Some(Fest::Hinamatsuri),
                (7, 6..=7) => return Some(Fest::Tanabata),
                (8, 13..=16) => return Some(Fest::Natsumatsuri),
                _ => {}
            }
        }
        match (m, d) {
            (12, 30..=31) | (1, 1) => Some(Fest::NewYear),
            (2, 13..=14) => Some(Fest::Valentine),
            (10, 29..=31) => Some(Fest::Halloween),
            (12, 20..=25) => Some(Fest::Xmas),
            _ => None,
        }
    };
    if region == Region::Jp {
        solar().or_else(lunar)
    } else {
        lunar().or_else(solar)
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
            on_in(region(), y, mo, d)
        }
        k => KEYS.iter().find(|(n, _)| *n == k).map(|(_, f)| *f),
    }
}

/// 0xRRGGBB → COLORREF
const fn rgb(v: u32) -> COLORREF {
    ((v & 0xFF) << 16) | (v & 0xFF00) | (v >> 16)
}

/// 琥珀娘主題深色、淺色的主題色（和 theme.rs 的 kohaku、kohaku_light 一樣；有測試盯著）
const KOHAKU_ACCENTS: [u32; 2] = [0xFFB347, 0xF08C14];

/// ACG 版面標題列的小方塊用哪一列：粉紅（ACG 磨砂）有自己的一套，琥珀色（琥珀娘主題）用程式圖示那一套，其他顏色不換
fn acg_row(pink: bool, amber: bool) -> Option<usize> {
    if pink {
        Some(5)
    } else if amber {
        Some(0)
    } else {
        None
    }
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
        // 琥珀娘主題用的是同一種版面，不過標誌是琥珀色的：節慶版借用程式圖示（琥珀色方塊）那一套
        Style::Acg => acg_row(accent_is(&[0xFF8FBA, 0xEE5F95]), accent_is(&KOHAKU_ACCENTS)),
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
    fn acg_layout_logo_follows_the_theme_colour() {
        assert_eq!(acg_row(true, false), Some(5));
        assert_eq!(acg_row(false, true), Some(0));
        assert_eq!(acg_row(false, false), None);
        // 琥珀娘主題的主題色改了，這裡要跟著改，不然節日時標誌不會換
        for id in ["kohaku", "kohaku_light"] {
            let t = crate::theme::all().into_iter().find(|t| t.id == id).unwrap();
            assert!(KOHAKU_ACCENTS.iter().any(|c| rgb(*c) == t.c.accent), "{id} {:06X}", t.c.accent);
        }
        // 每個節日，程式圖示那一套都有圖
        for (_, f) in KEYS {
            assert!(ART[0][f as usize].w > 0.0);
        }
    }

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
        for (i, &[cm, cd, dm, dd, mm, md, nm, nd]) in LUNAR.iter().enumerate() {
            let y = LUNAR_FIRST + i as i32;
            assert!((1..=2).contains(&cm) && (5..=6).contains(&dm) && (9..=10).contains(&mm) && nm == 10, "{y}");
            assert!(days(y, cm, cd) >= days(y, 1, 21) && days(y, cm, cd) <= days(y, 2, 20), "{y}");
            assert!(days(y, dm, dd) - days(y, cm, cd) > 100 && days(y, mm, md) - days(y, dm, dd) > 90, "{y}");
            // 重陽（九月初九）在中秋（八月十五）之後 23 或 24 天；中間有閏八月的那一年（2052）多一個月
            let gap = days(y, nm, nd) - days(y, mm, md);
            assert!(matches!(gap, 23 | 24) || (y == 2052 && gap == 53), "{y} {gap}");
        }
    }

    #[test]
    fn new_festivals() {
        // 兒童節 4/4（前一天也算）
        assert_eq!(on(2027, 4, 2), None);
        assert_eq!(on(2027, 4, 3), Some(Fest::Children));
        assert_eq!(on(2027, 4, 4), Some(Fest::Children));
        assert_eq!(on(2027, 4, 5), None);
        // 母親節：五月第二個星期日。2026 是 5/10、2027 是 5/9、2028 是 5/14
        assert_eq!((mothers_day(2026), mothers_day(2027), mothers_day(2028)), (10, 9, 14));
        assert_eq!(on(2027, 5, 7), None);
        assert_eq!(on(2027, 5, 8), Some(Fest::Mothers));
        assert_eq!(on(2027, 5, 9), Some(Fest::Mothers));
        assert_eq!(on(2027, 5, 10), None);
        for y in 2025..2100 {
            let d = mothers_day(y);
            assert!((8..=14).contains(&d) && (days(y, 5, d) + 4).rem_euclid(7) == 0, "{y} {d}");
        }
        // 教師節 9/28
        assert_eq!(on(2027, 9, 26), None);
        assert_eq!(on(2027, 9, 27), Some(Fest::Teachers));
        assert_eq!(on(2027, 9, 28), Some(Fest::Teachers));
        assert_eq!(on(2027, 9, 29), None);
        // 2042 的中秋剛好是 9/28：農曆節日優先
        assert_eq!(on(2042, 9, 28), Some(Fest::MidAutumn));
        // 重陽：2026 是 10/18、2027 是 10/8
        assert_eq!(on(2026, 10, 16), None);
        assert_eq!(on(2026, 10, 17), Some(Fest::DoubleNinth));
        assert_eq!(on(2026, 10, 18), Some(Fest::DoubleNinth));
        assert_eq!(on(2026, 10, 19), None);
        assert_eq!(on(2027, 10, 8), Some(Fest::DoubleNinth));
        // 2025 的重陽是 10/29，碰到萬聖節：那兩天顯示重陽，之後才是萬聖節
        assert_eq!(on(2025, 10, 29), Some(Fest::DoubleNinth));
        assert_eq!(on(2025, 10, 30), Some(Fest::Halloween));
        // 表以外的年份：國曆的三個還在，重陽沒有
        assert_eq!(on(2090, 4, 4), Some(Fest::Children));
        assert_eq!(on(2090, 9, 28), Some(Fest::Teachers));
    }

    #[test]
    fn dates_follow_the_region() {
        // 中文、日文介面：語言決定；英文介面看 Windows 的國家，認不出來算國際
        assert_eq!(region_of("zh-TW", "US"), Region::Tw);
        assert_eq!(region_of("zh-CN", "TW"), Region::Cn);
        assert_eq!(region_of("ja", ""), Region::Jp);
        assert_eq!(region_of("en", "TW"), Region::Tw);
        assert_eq!(region_of("en", "GB"), Region::Uk);
        assert_eq!(region_of("en", "IE"), Region::Uk);
        assert_eq!(region_of("en", "US"), Region::Intl);
        assert_eq!(region_of("en", ""), Region::Intl);
        assert_eq!((country_of("en-GB"), country_of("zh-Hant-TW"), country_of("en"), country_of("es-419"), country_of("")), ("GB", "TW", "", "", ""));
        // 簡體中文：兒童節 6/1、教師節 9/10；4/4（清明前後）和 9/28 不顯示
        assert_eq!(on_in(Region::Cn, 2027, 4, 4), None);
        assert_eq!(on_in(Region::Cn, 2027, 5, 31), Some(Fest::Children));
        assert_eq!(on_in(Region::Cn, 2027, 6, 1), Some(Fest::Children));
        assert_eq!(on_in(Region::Cn, 2027, 9, 10), Some(Fest::Teachers));
        assert_eq!(on_in(Region::Cn, 2027, 9, 28), None);
        // 日文：こどもの日 5/5
        assert_eq!(on_in(Region::Jp, 2027, 4, 4), None);
        assert_eq!(on_in(Region::Jp, 2027, 5, 5), Some(Fest::Children));
        // 國際（英文介面）：世界兒童日 11/20、世界教師日 10/5；臺灣的 4/4、9/28 不顯示
        assert_eq!(on_in(Region::Intl, 2027, 4, 4), None);
        assert_eq!(on_in(Region::Intl, 2027, 9, 28), None);
        assert_eq!(on_in(Region::Intl, 2027, 11, 18), None);
        assert_eq!(on_in(Region::Intl, 2027, 11, 19), Some(Fest::Children));
        assert_eq!(on_in(Region::Intl, 2027, 11, 20), Some(Fest::Children));
        assert_eq!(on_in(Region::Intl, 2027, 11, 21), None);
        assert_eq!(on_in(Region::Intl, 2027, 10, 4), Some(Fest::Teachers));
        assert_eq!(on_in(Region::Intl, 2027, 10, 5), Some(Fest::Teachers));
        assert_eq!(on_in(Region::Intl, 2027, 10, 6), None);
        assert_eq!(on_in(Region::Intl, 2027, 5, 9), Some(Fest::Mothers));
        // 英國、愛爾蘭：母親節是復活節前三週（2026 是 3/15、2027 是 3/7、2028 是 3/26），五月那一天不顯示
        assert_eq!((easter(2026), easter(2027), easter(2028), easter(2038)), ((4, 5), (3, 28), (4, 16), (4, 25)));
        assert_eq!(on_in(Region::Uk, 2026, 3, 15), Some(Fest::Mothers));
        assert_eq!(on_in(Region::Uk, 2027, 3, 6), Some(Fest::Mothers));
        assert_eq!(on_in(Region::Uk, 2027, 3, 7), Some(Fest::Mothers));
        assert_eq!(on_in(Region::Uk, 2027, 3, 8), None);
        assert_eq!(on_in(Region::Uk, 2028, 3, 26), Some(Fest::Mothers));
        assert_eq!(on_in(Region::Uk, 2027, 5, 9), None);
        assert_eq!(on_in(Region::Uk, 2027, 11, 20), Some(Fest::Children));
        assert_eq!(on_in(Region::Uk, 2027, 10, 5), Some(Fest::Teachers));
        // 這幾個各地區都一樣
        for r in [Region::Tw, Region::Cn, Region::Jp, Region::Uk, Region::Intl] {
            assert_eq!(on_in(r, 2027, 2, 6), Some(Fest::Cny));
            assert_eq!(on_in(r, 2027, 2, 14), Some(Fest::Valentine));
            assert_eq!(on_in(r, 2027, 10, 31), Some(Fest::Halloween));
            assert_eq!(on_in(r, 2027, 12, 25), Some(Fest::Xmas));
            assert_eq!(on_in(r, 2026, 12, 31), Some(Fest::NewYear));
            if r != Region::Uk {
                assert_eq!(on_in(r, 2027, 5, 9), Some(Fest::Mothers));
            }
        }
        // 設定檔的代號沒有重複
        for (i, (k, r)) in REGION_KEYS.iter().enumerate() {
            assert!(REGION_KEYS.iter().skip(i + 1).all(|(k2, r2)| k2 != k && r2 != r));
        }
    }

    #[test]
    fn each_region_shows_only_its_own_festivals() {
        // 2027：元宵 2/20、端午 6/9、中秋 9/15、重陽 10/8
        for r in [Region::Tw, Region::Cn] {
            assert_eq!(on_in(r, 2027, 2, 20), Some(Fest::Lantern));
            assert_eq!(on_in(r, 2027, 6, 9), Some(Fest::DragonBoat));
            assert_eq!(on_in(r, 2027, 9, 15), Some(Fest::MidAutumn));
            assert_eq!(on_in(r, 2027, 10, 8), Some(Fest::DoubleNinth));
            // 日本的節日在這裡不會自動出現
            for (m, d) in [(1, 3), (2, 3), (3, 3), (7, 7), (8, 15)] {
                assert_eq!(on_in(r, 2027, m, d), None, "{r:?} {m}/{d}");
            }
        }
        // 國際、英國：農曆的只留春節
        for r in [Region::Intl, Region::Uk] {
            assert_eq!(on_in(r, 2027, 2, 5), Some(Fest::Cny));
            for (m, d) in [(2, 20), (6, 9), (9, 15), (10, 8), (3, 3), (7, 7), (8, 15)] {
                assert_eq!(on_in(r, 2027, m, d), None, "{r:?} {m}/{d}");
            }
        }
        // 日本：中秋（十五夜）還在；元宵、端午（農曆）、重陽、教師節沒有
        assert_eq!(on_in(Region::Jp, 2027, 9, 15), Some(Fest::MidAutumn));
        for (m, d) in [(2, 20), (6, 9), (10, 8), (9, 28), (10, 5)] {
            assert_eq!(on_in(Region::Jp, 2027, m, d), None, "{m}/{d}");
        }
    }

    #[test]
    fn japanese_festivals() {
        let jp = |y, m, d| on_in(Region::Jp, y, m, d);
        // 正月到 1/3（三が日）
        assert_eq!(jp(2026, 12, 30), Some(Fest::NewYear));
        assert_eq!(jp(2027, 1, 3), Some(Fest::NewYear));
        assert_eq!(jp(2027, 1, 4), None);
        // 節分：立春的前一天。2026、2027 是 2/3；2025、2029 是 2/2
        assert_eq!((setsubun_day(2024), setsubun_day(2025), setsubun_day(2026), setsubun_day(2029), setsubun_day(2054), setsubun_day(2058)), (3, 2, 3, 2, 3, 2));
        assert_eq!(jp(2027, 2, 1), None);
        assert_eq!(jp(2027, 2, 2), Some(Fest::Setsubun));
        assert_eq!(jp(2027, 2, 3), Some(Fest::Setsubun));
        assert_eq!(jp(2027, 2, 4), None);
        assert_eq!(jp(2029, 2, 1), Some(Fest::Setsubun));
        assert_eq!(jp(2029, 2, 2), Some(Fest::Setsubun));
        assert_eq!(jp(2029, 2, 3), None);
        // ひな祭り 3/3、七夕 7/7（當天和前一天）、夏祭り 8/13～8/16
        assert_eq!((jp(2027, 3, 1), jp(2027, 3, 2), jp(2027, 3, 3), jp(2027, 3, 4)), (None, Some(Fest::Hinamatsuri), Some(Fest::Hinamatsuri), None));
        assert_eq!((jp(2027, 7, 5), jp(2027, 7, 6), jp(2027, 7, 7), jp(2027, 7, 8)), (None, Some(Fest::Tanabata), Some(Fest::Tanabata), None));
        assert_eq!((jp(2027, 8, 12), jp(2027, 8, 13), jp(2027, 8, 16), jp(2027, 8, 17)), (None, Some(Fest::Natsumatsuri), Some(Fest::Natsumatsuri), None));
        // 日本過國曆：春節碰到節分、情人節時顯示節分、情人節（2030 春節 2/3、2029 春節 2/13）
        assert_eq!(jp(2030, 2, 3), Some(Fest::Setsubun));
        assert_eq!(jp(2030, 2, 5), Some(Fest::Cny));
        assert_eq!(jp(2029, 2, 14), Some(Fest::Valentine));
        assert_eq!(on(2029, 2, 14), Some(Fest::Cny));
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
