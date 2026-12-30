//! 佈景主題：內建數款，另可放在 portable_config\themes\*.ini 自訂。

use crate::lang::tr;
use crate::util::config_dir;
use std::path::PathBuf;
use std::sync::RwLock;
use windows_sys::Win32::Foundation::COLORREF;

#[derive(Clone, Copy)]
pub struct Colors {
    pub bar_bg: COLORREF,
    pub bar_text: COLORREF,
    pub bar_icon: COLORREF,
    pub accent: COLORREF,
    pub track: COLORREF,
    pub hover: COLORREF,
    pub press: COLORREF,
    pub panel_bg: COLORREF,
    pub panel_text: COLORREF,
    pub panel_dim: COLORREF,
    pub panel_sel: COLORREF,
    pub panel_hover: COLORREF,
    pub idle_text: COLORREF,
    /// 待機畫面背景、卡片、次要文字
    pub idle_bg: COLORREF,
    pub idle_card: COLORREF,
    pub idle_dim: COLORREF,
    /// 浮動控制列外圍的顏色
    pub outer: COLORREF,
    /// 標題列使用深色模式
    pub dark: bool,
    /// 單列控制列（IINA／蘋果風格：按鈕、進度條、時間同一列）
    pub compact: bool,
    /// 控制列做成浮動圓角面板
    pub float: bool,
    /// 圓角半徑（96 DPI 下的像素）
    pub radius: i32,
    /// 進度條粗細
    pub track_h: i32,
    /// 進度條圓點：0＝滑過時、1＝一直顯示
    pub knob: u8,
    /// 字型：0＝微軟正黑體 UI、1＝Segoe UI、2＝微軟雅黑 UI
    pub font: u8,
    /// 待機畫面：true＝歡迎畫面（最近播放）、false＝只有標誌
    pub welcome: bool,
    /// 待機畫面風格：IDLE_* 常數
    pub idle: u8,
    /// 播放中控制列版型：BAR_* 常數（compact 為 IINA／蘋果單列，優先）
    pub bar: u8,
    /// 磨砂玻璃：背景圖（或光暈）＋模糊的半透明面板
    pub glass: bool,
    /// 磨砂面板的底色濃度（%），越大越不透明
    pub glass_a: u8,
    /// 沒有背景圖時的三個光暈色
    pub glow: [COLORREF; 3],
    /// 琥珀娘主題：待機畫面右邊站著看板娘（可以點），背景用主題自己配的那一張
    pub mascot: bool,
}

pub const BAR_CLASSIC: u8 = 0;
pub const BAR_WMP: u8 = 1;
pub const BAR_YT: u8 = 2;
pub const BAR_GOM: u8 = 3;
pub const BAR_BILI: u8 = 4;
pub const BAR_MODERN: u8 = 5;
/// PotPlayer 預設外觀：上列進度條＋音量，下列 ▶ ■ ⏮ ⏭ ⏏ 時間 … 清單 設定
pub const BAR_POT: u8 = 6;
/// IINA：置中的浮動半透明面板，上排音量／⏪ ▶ ⏩／設定・清單，下排時間夾著進度條
pub const BAR_IINA: u8 = 7;
/// 琥珀（預設）：借鏡 IINA 的置中排列，按鈕齊全、左右填滿（不浮動）
pub const BAR_AMBER: u8 = 8;
/// ACG 磨砂：浮動圓角面板，上緣細進度條，左邊標題、中間播放鍵、右邊其他按鈕
pub const BAR_ACG: u8 = 9;
pub const BAR_KEYS: &[&str] = &["classic", "wmp", "youtube", "gom", "bilibili", "modern", "potplayer", "iina", "amber", "acg"];

pub const IDLE_LOGO: u8 = 0;
pub const IDLE_IINA: u8 = 1;
pub const IDLE_POT: u8 = 2;
pub const IDLE_WMP: u8 = 3;
pub const IDLE_KMP: u8 = 4;
pub const IDLE_GOM: u8 = 5;
pub const IDLE_YT: u8 = 6;
pub const IDLE_BILI: u8 = 7;
/// Modern X：左側直排工具列＋中央播放三角形
pub const IDLE_MODERNX: u8 = 8;
/// ACG 磨砂：左側工具列＋磨砂卡片的最近播放，右邊留給背景圖
pub const IDLE_ACG: u8 = 9;
pub const IDLE_KEYS: &[&str] = &["logo", "iina", "pot", "wmp", "kmp", "gom", "youtube", "bilibili", "modernx", "acg"];
/// B 站品牌粉紅（標誌、搜尋鈕）
pub const BILI_PINK: COLORREF = 0x9972FB;

#[derive(Clone)]
pub struct Theme {
    /// 內建主題為固定代號，自訂主題為「file:檔名」
    pub id: String,
    pub name: String,
    pub c: Colors,
    pub file: Option<PathBuf>,
    /// 主題自帶的背景圖（空白＝沒有）
    pub bg: String,
}

pub fn hex(s: &str) -> Option<COLORREF> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    let (r, g, b) = ((v >> 16) & 0xff, (v >> 8) & 0xff, v & 0xff);
    Some(r | g << 8 | b << 16)
}

fn to_hex(c: COLORREF) -> String {
    format!("#{:02X}{:02X}{:02X}", c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff)
}

const KEYS: &[&str] = &[
    "bar_bg", "bar_text", "bar_icon", "accent", "track", "hover", "press", "panel_bg", "panel_text", "panel_dim",
    "panel_sel", "panel_hover", "idle_text", "idle_bg", "idle_card", "idle_dim", "outer",
];

pub const FONTS: &[&str] = &["Microsoft JhengHei UI", "Segoe UI", "Microsoft YaHei UI"];
const FONT_KEYS: &[&str] = &["jhenghei", "segoe", "yahei"];

pub fn font_face(c: &Colors) -> &'static str {
    FONTS.get(c.font as usize).copied().unwrap_or(FONTS[0])
}

fn slot(c: &mut Colors, i: usize) -> &mut COLORREF {
    match i {
        0 => &mut c.bar_bg,
        1 => &mut c.bar_text,
        2 => &mut c.bar_icon,
        3 => &mut c.accent,
        4 => &mut c.track,
        5 => &mut c.hover,
        6 => &mut c.press,
        7 => &mut c.panel_bg,
        8 => &mut c.panel_text,
        9 => &mut c.panel_dim,
        10 => &mut c.panel_sel,
        11 => &mut c.panel_hover,
        12 => &mut c.idle_text,
        13 => &mut c.idle_bg,
        14 => &mut c.idle_card,
        15 => &mut c.idle_dim,
        _ => &mut c.outer,
    }
}

pub const DEFAULT_ID: &str = "amber";

/// 外觀（顏色以外的部分）
#[derive(Clone, Copy)]
struct Look {
    compact: bool,
    float: bool,
    radius: i32,
    track_h: i32,
    knob: u8,
    font: u8,
    idle: u8,
    bar: u8,
}

const CLASSIC: Look = Look { compact: false, float: false, radius: 0, track_h: 4, knob: 0, font: 0, idle: IDLE_LOGO, bar: BAR_CLASSIC };

fn make(v: [&str; 17], dark: bool, l: Look) -> Colors {
    let h = |i: usize| hex(v[i]).unwrap_or(0);
    Colors {
        bar_bg: h(0),
        bar_text: h(1),
        bar_icon: h(2),
        accent: h(3),
        track: h(4),
        hover: h(5),
        press: h(6),
        panel_bg: h(7),
        panel_text: h(8),
        panel_dim: h(9),
        panel_sel: h(10),
        panel_hover: h(11),
        idle_text: h(12),
        idle_bg: h(13),
        idle_card: h(14),
        idle_dim: h(15),
        outer: h(16),
        dark,
        compact: l.compact,
        float: l.float,
        radius: l.radius,
        track_h: l.track_h,
        knob: l.knob,
        font: l.font,
        welcome: l.idle != IDLE_LOGO,
        idle: l.idle,
        bar: l.bar,
        glass: false,
        glass_a: 60,
        glow: [h(3), h(13), h(14)],
        mascot: false,
    }
}

fn builtins() -> Vec<Theme> {
    let t = |id: &str, v: [&str; 17], dark: bool, l: Look| Theme { id: id.into(), name: tr(&format!("theme.{id}")), c: make(v, dark, l), file: None, bg: String::new() };
    //  順序：bar_bg bar_text bar_icon accent track hover press panel_bg panel_text panel_dim panel_sel panel_hover
    //        idle_text idle_bg idle_card idle_dim outer
    const IINA: Look = Look { compact: false, float: true, radius: 10, track_h: 3, knob: 1, font: 1, idle: IDLE_IINA, bar: BAR_IINA };
    const APPLE: Look = Look { compact: true, float: true, radius: 14, track_h: 5, knob: 1, font: 1, idle: IDLE_IINA, bar: BAR_CLASSIC };
    // PotPlayer 預設外觀：炭灰底、黃色強調、方角細進度條
    const POT: Look = Look { compact: false, float: false, radius: 0, track_h: 4, knob: 0, font: 0, idle: IDLE_POT, bar: BAR_POT };
    // Modern X（mpv／PotPlayer 的 Modern X 外觀）：大標題、細進度條、按鈕置中
    const MODERNX: Look = Look { compact: false, float: false, radius: 6, track_h: 3, knob: 1, font: 1, idle: IDLE_MODERNX, bar: BAR_MODERN };
    const WMP: Look = Look { compact: false, float: false, radius: 8, track_h: 4, knob: 1, font: 0, idle: IDLE_WMP, bar: BAR_WMP };
    const KMP: Look = Look { compact: false, float: false, radius: 3, track_h: 3, knob: 1, font: 0, idle: IDLE_KMP, bar: BAR_CLASSIC };
    const GOM: Look = Look { compact: false, float: false, radius: 4, track_h: 4, knob: 0, font: 0, idle: IDLE_GOM, bar: BAR_GOM };
    const YT: Look = Look { compact: false, float: false, radius: 12, track_h: 3, knob: 0, font: 0, idle: IDLE_YT, bar: BAR_YT };
    const BILI: Look = Look { compact: false, float: false, radius: 6, track_h: 3, knob: 0, font: 0, idle: IDLE_BILI, bar: BAR_BILI };
    const DEF: Look = Look { radius: 6, track_h: 4, idle: IDLE_IINA, ..CLASSIC };
    // 「預設」：借鏡 IINA 的置中排列，按鈕齊全、左右填滿，標題列維持 Windows 樣式
    const AMBER: Look = Look { compact: false, float: false, radius: 6, track_h: 3, knob: 1, font: 0, idle: IDLE_IINA, bar: BAR_AMBER };
    const PURPLE: Look = Look { compact: true, float: true, radius: 8, track_h: 4, knob: 0, font: 0, idle: IDLE_IINA, bar: BAR_CLASSIC };
    const PINK: Look = Look { compact: true, float: true, radius: 18, track_h: 6, knob: 1, font: 0, idle: IDLE_IINA, bar: BAR_CLASSIC };
    const GREEN: Look = Look { radius: 2, track_h: 3, knob: 1, idle: IDLE_IINA, ..CLASSIC };
    const ACG: Look = Look { compact: false, float: true, radius: 16, track_h: 4, knob: 0, font: 0, idle: IDLE_ACG, bar: BAR_ACG };
    // 磨砂主題：a＝底色濃度（%），glow＝沒有背景圖時的光暈顏色
    let frost = |mut t: Theme, a: u8, glow: [&str; 3]| {
        t.c.glass = true;
        t.c.glass_a = a;
        t.c.glow = glow.map(|x| hex(x).unwrap_or(0));
        t
    };
    // 琥珀娘主題：磨砂主題＋看板娘站在待機畫面右邊；bg＝主題自己配的背景（放在 backgrounds 資料夾）
    let girl = |mut t: Theme, bg: &str| {
        t.c.mascot = true;
        t.bg = crate::idlecfg::bg_dir().join(bg).to_string_lossy().into_owned();
        t
    };
    vec![
        // 預設：強調色配合程式圖示的琥珀色
        t("amber", ["26262A", "CDCDD2", "E4E4E8", "F5A623", "48484E", "34343A", "46464E", "202024", "D8D8DC", "8A8A92", "4A3920", "2A2A30", "E4E4E8", "141416", "202024", "8A8A92", "141416"], true, AMBER),
        t("amber_light", ["F3F3F3", "303030", "202020", "D97A0B", "C8C8C8", "E0E0E0", "D0D0D0", "FAFAFA", "202020", "707070", "FBE6C6", "EBEBEB", "202020", "FFFFFF", "F3F3F3", "707070", "E2E2E5"], false, AMBER),
        t("dark", ["1C1C1F", "CDCDD2", "E4E4E8", "F5A623", "48484E", "34343A", "46464E", "202024", "D8D8DC", "8A8A92", "4A3920", "2A2A30", "E4E4E8", "141416", "202024", "8A8A92", "1C1C1F"], true, DEF),
        t("light", ["F3F3F3", "303030", "202020", "D97A0B", "C8C8C8", "E0E0E0", "D0D0D0", "FAFAFA", "202020", "707070", "FBE6C6", "EBEBEB", "202020", "FFFFFF", "F3F3F3", "707070", "F3F3F3"], false, Look { radius: 4, ..DEF }),
        t("pot", ["202129", "EAEAEA", "EDEFF4", "FAE100", "131318", "2A2B33", "2E2F37", "191A20", "EAEAEA", "8B8B8C", "3A3818", "25262F", "3C3D47", "1A1A20", "202129", "4D5060", "202129"], true, POT),
        t("pot_light", ["EDEEF2", "26272E", "26272E", "E0A800", "C9CBD3", "DCDDE3", "CFD1D8", "F7F7F9", "202129", "717481", "FBF0C2", "E9EAEE", "C4C6CE", "F4F5F7", "FFFFFF", "8B8B8C", "EDEEF2"], false, POT),
        t("modernx", ["101114", "C8CCD4", "D0D4DC", "4FA3F7", "33363C", "252830", "30343C", "15171B", "C8CCD4", "7A808A", "1E3550", "1E2128", "8A909A", "0A0A0C", "15171B", "5A5E66", "101114"], true, MODERNX),
        t("modernx_light", ["F2F3F5", "202226", "202226", "1E88E5", "C8CCD2", "E2E4E8", "D4D7DC", "FAFAFB", "202226", "6E737B", "D4E7FA", "ECEDF0", "202226", "F7F8FA", "FFFFFF", "6E737B", "F2F3F5"], false, MODERNX),
        t("iina", ["2C2C2E", "E5E5EA", "F2F2F7", "F2F2F7", "5A5A5E", "3A3A3C", "48484A", "1C1C1E", "E5E5EA", "98989D", "3A3A3C", "2C2C2E", "F2F2F7", "1C1C1E", "2C2C2E", "98989D", "000000"], true, IINA),
        t("iina_light", ["F2F2F2", "1C1C1E", "1C1C1E", "1A6FE0", "C7C7CC", "E0E0E5", "D1D1D6", "FFFFFF", "1C1C1E", "8E8E93", "E5E5EA", "F2F2F7", "1C1C1E", "ECECEC", "FFFFFF", "8E8E93", "D1D1D6"], false, IINA),
        t("apple_dark", ["2C2C2E", "F2F2F7", "F2F2F7", "0A84FF", "48484A", "3A3A3C", "48484A", "1C1C1E", "F2F2F7", "8E8E93", "0A3D73", "2C2C2E", "F2F2F7", "1C1C1E", "2C2C2E", "8E8E93", "000000"], true, APPLE),
        t("apple", ["FFFFFF", "1C1C1E", "1C1C1E", "007AFF", "D1D1D6", "E9E9EE", "DADADF", "F5F5F7", "1C1C1E", "8E8E93", "D6E8FF", "EBEBF0", "1C1C1E", "F5F5F7", "FFFFFF", "8E8E93", "E5E5EA"], false, APPLE),
        t("wmp", ["2C2C2C", "E8E8E8", "FFFFFF", "4CC2FF", "5A5A5A", "383838", "444444", "202020", "FFFFFF", "A0A0A0", "3A3A3A", "2D2D2D", "FFFFFF", "202020", "2C2C2C", "A0A0A0", "202020"], true, WMP),
        t("wmp_light", ["FBFBFB", "1A1A1A", "1A1A1A", "005FB8", "C4C4C4", "EAEAEA", "DEDEDE", "F3F3F3", "1A1A1A", "616161", "E0EBF7", "EAEAEA", "1A1A1A", "F3F3F3", "FFFFFF", "616161", "F3F3F3"], false, WMP),
        t("kmp", ["1E2024", "C8CDD4", "E0E4EA", "2DB2FF", "3A3E45", "2C3036", "383C44", "1A1C20", "D0D4DA", "7C828C", "1D3A52", "24272C", "E8ECF2", "141619", "1E2126", "7C828C", "1E2024"], true, KMP),
        t("kmp_light", ["E9ECF0", "2A2E35", "2A2E35", "0090E0", "C2C8D0", "DDE1E6", "D0D5DB", "F5F7FA", "22262C", "707782", "D2E9F8", "E8ECF0", "22262C", "F5F7FA", "FFFFFF", "707782", "E9ECF0"], false, KMP),
        t("gom", ["151515", "C8C8C8", "E6E6E6", "FF8A1F", "3A3A3A", "262626", "323232", "1A1A1A", "D6D6D6", "7E7E7E", "4A3016", "232323", "EDEDED", "0E0E0E", "1E1E1E", "7E7E7E", "151515"], true, GOM),
        t("gom_light", ["F0F0F0", "333333", "333333", "F07800", "CCCCCC", "E2E2E2", "D6D6D6", "FAFAFA", "222222", "777777", "FCE3C8", "EEEEEE", "222222", "FAFAFA", "FFFFFF", "777777", "F0F0F0"], false, GOM),
        t("youtube", ["0F0F0F", "F1F1F1", "FFFFFF", "FF0000", "4D4D4D", "272727", "3F3F3F", "0F0F0F", "F1F1F1", "AAAAAA", "3F3F3F", "272727", "F1F1F1", "0F0F0F", "272727", "AAAAAA", "0F0F0F"], true, YT),
        t("youtube_light", ["FFFFFF", "0F0F0F", "0F0F0F", "FF0000", "CCCCCC", "F2F2F2", "E5E5E5", "FFFFFF", "0F0F0F", "606060", "F2F2F2", "F2F2F2", "0F0F0F", "FFFFFF", "F2F2F2", "606060", "FFFFFF"], false, YT),
        t("bilibili", ["17181A", "E3E5E7", "F1F2F3", "00AEEC", "3A3B3E", "2A2B2E", "333438", "17181A", "E3E5E7", "9499A0", "0E3A4A", "222326", "E3E5E7", "17181A", "232527", "9499A0", "17181A"], true, BILI),
        t("bilibili_light", ["F1F2F3", "18191C", "18191C", "00AEEC", "D9DADC", "E3E5E7", "C9CCD0", "FFFFFF", "18191C", "9499A0", "DFF6FD", "F1F2F3", "18191C", "FFFFFF", "F1F2F3", "9499A0", "F1F2F3"], false, BILI),
        t("purple", ["241E33", "D2CCE0", "E2DCF0", "A77BF3", "3E3650", "332B48", "3F3558", "1E1A2A", "DAD4E8", "8C849E", "3A2E5A", "2A2438", "E2DCF0", "15121E", "241E33", "8C849E", "15121E"], true, PURPLE),
        t("purple_light", ["F3EEFB", "3A2E58", "3A2E58", "8A5CF6", "D6CCEB", "E8E0F6", "DDD2F0", "FAF7FE", "2E2445", "8A7FA3", "E6DBFB", "F0EAFA", "2E2445", "F6F2FD", "FFFFFF", "8A7FA3", "EDE6F8"], false, PURPLE),
        t("pink", ["3A2830", "F2E2E8", "F8ECF0", "F48FB1", "5E4652", "4A343E", "56404A", "2E2228", "EEDCE4", "A08C96", "5A3446", "3A2C33", "F8ECF0", "211A1E", "3A2830", "A08C96", "211A1E"], true, PINK),
        t("pink_light", ["FDEFF4", "5A2E40", "5A2E40", "E8679A", "F2C9D8", "FAE0EA", "F5D0DE", "FFF8FB", "4A2434", "A07888", "FADBE7", "FCEEF3", "4A2434", "FFF5F8", "FFFFFF", "A07888", "F8E1EA"], false, PINK),
        t("green", ["17201B", "CCDDD2", "DCEADF", "4CC38A", "36463C", "26322B", "304036", "1A231E", "D4E4DA", "84968A", "234A36", "232E27", "DCEADF", "101612", "1A231E", "84968A", "17201B"], true, GREEN),
        t("green_light", ["EEF5F0", "24382C", "24382C", "2E9E6A", "C6DBCD", "DFECE3", "D2E3D7", "F7FBF8", "1E3026", "728A7A", "D4EEDF", "EAF3ED", "1E3026", "F4F9F5", "FFFFFF", "728A7A", "EEF5F0"], false, GREEN),
        frost(t("acg", ["1F1E38", "D9D5EC", "F0EDFC", "FF8FBA", "4B4870", "35335A", "454270", "1C1B32", "E6E2F6", "9A95BC", "533358", "2B2A4A", "F0EDFC", "15142A", "1F1E38", "A9A4CA", "15142A"], true, ACG), 58, ["3B3590", "8C3E7C", "1E6A92"]),
        frost(t("acg_light", ["FFFFFF", "4A4463", "4A4463", "EE5F95", "D6D0E4", "F1EAF6", "E6DCF0", "FCF9FE", "3B3553", "857E9E", "FBDDE9", "F3EDF8", "3B3553", "EDF4FF", "FFFFFF", "716A8C", "EDF4FF"], false, ACG), 62, ["9AD4FF", "FFB3D3", "CDBBFF"]),
        // 琥珀娘：以 ACG 磨砂為底，黃昏的深紫藍配琥珀色；淺色是清晨的奶油色。
        // 淺色的強調色要夠亮（idle::is_dark 判成「不暗」），按鈕上才會配深色字；配白字對比只有 2.75:1
        girl(frost(t("kohaku", ["211B2E", "EADFD2", "FBF1E4", "FFB347", "4E4258", "382E45", "483B58", "1D1828", "F3E9DC", "A99B93", "5A3E22", "2E2538", "FBF1E4", "17121F", "211B2E", "B5A69C", "17121F"], true, ACG), 58, ["5A3A8C", "C96A2B", "2B5C8C"]), "amber-dusk-sky.jpg"),
        girl(frost(t("kohaku_light", ["FFFFFF", "5A4636", "5A4636", "F08C14", "E6D8C6", "F7ECDD", "EFDFCB", "FFFBF5", "46362A", "7E6C5A", "FCE3C0", "F8EEDF", "46362A", "FFF6E9", "FFFFFF", "7A6853", "FFF6E9"], false, ACG), 62, ["F7BE55", "F4A084", "93C7F0"]), "amber-day-sky.jpg"),
    ]
}

/// 同系列的亮／暗版本（沒有則回傳 None）
pub fn sibling(id: &str) -> Option<String> {
    let other = match id.strip_suffix("_light") {
        Some(b) => b.to_string(),
        None => match id {
            "dark" => "light".into(),
            "light" => "dark".into(),
            "apple" => "apple_dark".into(),
            "apple_dark" => "apple".into(),
            x => format!("{x}_light"),
        },
    };
    builtins().iter().any(|t| t.id == other).then_some(other)
}

fn parse_file(p: &PathBuf) -> Option<Theme> {
    let text = std::fs::read_to_string(p).ok()?;
    let mut c = builtins()[0].c;
    let stem = p.file_stem()?.to_string_lossy().into_owned();
    let mut name = stem.clone();
    let mut bg = String::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        let Some((k, v)) = t.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "名稱" | "name" => name = v.to_string(),
            "dark" | "深色標題列" => c.dark = v == "yes",
            "compact" => c.compact = v == "yes",
            "float" => c.float = v == "yes",
            "welcome" => {
                c.welcome = v == "yes";
                c.idle = if c.welcome { IDLE_IINA } else { IDLE_LOGO };
            }
            "bar" => c.bar = BAR_KEYS.iter().position(|k| *k == v).unwrap_or(0) as u8,
            "idle" => {
                c.idle = IDLE_KEYS.iter().position(|k| *k == v).unwrap_or(0) as u8;
                c.welcome = c.idle != IDLE_LOGO;
            }
            "radius" => c.radius = v.parse().unwrap_or(c.radius).clamp(0, 40),
            "track_h" => c.track_h = v.parse().unwrap_or(c.track_h).clamp(1, 16),
            "knob" => c.knob = (v == "always" || v == "1") as u8,
            "font" => c.font = FONT_KEYS.iter().position(|k| *k == v).unwrap_or(0) as u8,
            "glass" => c.glass = v == "yes",
            "glass_alpha" => c.glass_a = v.parse().unwrap_or(c.glass_a).clamp(0, 100),
            "mascot" => c.mascot = v == "yes",
            "glow1" | "glow2" | "glow3" => {
                if let Some(x) = hex(v) {
                    c.glow[(k.as_bytes()[4] - b'1') as usize] = x;
                }
            }
            "bg_image" => {
                // 相對路徑先找主題檔旁邊，再找 portable_config
                let v = v.trim_matches('"');
                let near = p.parent().map(|d| d.join(v)).filter(|x| !v.is_empty() && x.is_file());
                bg = near.map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| crate::idlecfg::resolve(v));
            }
            "base" => {
                // 以某個內建主題為底，再覆蓋顏色
                if let Some(b) = builtins().into_iter().find(|t| t.id == v) {
                    c = b.c;
                }
            }
            _ => {
                if let (Some(i), Some(col)) = (KEYS.iter().position(|x| *x == k), hex(v)) {
                    *slot(&mut c, i) = col;
                }
            }
        }
    }
    Some(Theme { id: format!("file:{stem}"), name, c, file: Some(p.clone()), bg })
}

pub fn themes_dir() -> PathBuf {
    config_dir().join("themes")
}

/// 第一次執行時寫出範例主題，讓使用者知道格式
pub fn ensure_sample() {
    let dir = themes_dir();
    let _ = std::fs::create_dir_all(&dir);
    let p = dir.join("範例主題.ini");
    if p.exists() {
        return;
    }
    let c = builtins()[0].c;
    let mut s = String::from(
        "; 琥珀影音自訂佈景主題\r\n; 複製這個檔案改名後修改顏色（#RRGGBB），右鍵選單「佈景主題 → 自訂主題」就會出現。\r\n\
         ; bar_*＝控制列　panel_*＝播放清單　accent＝強調色（進度條、目前播放項目）　idle_*＝待機畫面　outer＝浮動控制列外圍\r\n\
         ; base＝以內建主題為底（dark、light、pot、pot_light、modernx、modernx_light、iina、iina_light、apple、apple_dark、wmp、wmp_light、kmp、kmp_light、
;       gom、gom_light、youtube、youtube_light、purple、pink、green、acg 等，加 _light 為淺色），只寫要改的項目即可\r\n\
         ; compact＝單列控制列　float＝浮動圓角控制列　radius＝圓角　track_h＝進度條粗細　knob＝hover／always\r\n\
         ; font＝jhenghei／segoe／yahei　idle＝待機畫面風格：logo／iina／pot／wmp／kmp／gom／youtube／bilibili／modernx／acg\r\n\
         ; glass=yes＝磨砂玻璃（可搭配 base=acg 或 acg_light）　glass_alpha＝磨砂底色濃度 0～100　glow1～glow3＝沒有背景圖時的光暈顏色\r\n\
         ; mascot=yes＝待機畫面右邊顯示看板娘「琥珀娘」（要搭配 idle=acg；base=kohaku 或 kohaku_light 就是內建的琥珀娘主題）\r\n\
         ; bg_image＝背景圖，可寫檔名（放在這個檔案旁邊）；使用者在「待機畫面」選的背景圖優先\r\n; bar＝播放中控制列：classic／wmp／youtube／gom／bilibili／modern／potplayer／iina／amber／acg（compact=yes 時為單列）\r\n名稱=範例主題\r\nbase=dark\r\ndark=yes\r\n",
    );
    let mut cc = c;
    for (i, k) in KEYS.iter().enumerate() {
        s.push_str(&format!("{k}={}\r\n", to_hex(*slot(&mut cc, i))));
    }
    s.push_str(&format!(
        "compact={}\r\nfloat={}\r\nradius={}\r\ntrack_h={}\r\nknob={}\r\nfont={}\r\nidle={}\r\nbar={}\r\n",
        if c.compact { "yes" } else { "no" },
        if c.float { "yes" } else { "no" },
        c.radius,
        c.track_h,
        if c.knob == 1 { "always" } else { "hover" },
        FONT_KEYS[c.font as usize],
        IDLE_KEYS[c.idle as usize],
        BAR_KEYS[c.bar as usize]
    ));
    let _ = std::fs::write(p, s);
}

pub fn all() -> Vec<Theme> {
    let mut v = builtins();
    if let Ok(rd) = std::fs::read_dir(themes_dir()) {
        let mut files: Vec<PathBuf> = rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini")))
            .collect();
        files.sort();
        v.extend(files.iter().filter_map(parse_file));
    }
    v
}

static CUR: RwLock<Option<(String, Colors)>> = RwLock::new(None);
static CUR_BG: RwLock<String> = RwLock::new(String::new());

/// 目前主題自帶的背景圖（空白＝沒有）
pub fn bg_image() -> String {
    CUR_BG.read().map(|g| g.clone()).unwrap_or_default()
}

pub fn cur() -> Colors {
    CUR.read().ok().and_then(|g| g.as_ref().map(|(_, c)| *c)).unwrap_or_else(|| builtins()[0].c)
}

pub fn cur_id() -> String {
    CUR.read().ok().and_then(|g| g.as_ref().map(|(n, _)| n.clone())).unwrap_or_else(|| DEFAULT_ID.into())
}

/// 依代號套用，找不到時使用預設主題；有自訂主題色就換掉強調色
pub fn set(id: &str) {
    let list = all();
    let t = list.iter().find(|t| t.id == id).unwrap_or(&list[0]);
    let mut c = t.c;
    if let Some(a) = accent_override() {
        c.accent = a;
        // 清單的選取底色跟著主題色（和底色混合）
        c.panel_sel = blend(a, c.panel_bg, if c.dark { 0.30 } else { 0.22 });
    }
    if let Ok(mut g) = CUR_BG.write() {
        *g = t.bg.clone();
    }
    // 換了主題（不是啟動時第一次套用、也不是同一個主題重套）：主畫面的琥珀娘換回這個主題配的穿搭。
    // 比較和寫入在同一次上鎖裡做完，通知等放開鎖之後再發（theme_changed 會去讀設定）
    let switched = match CUR.write() {
        Ok(mut g) => {
            let sw = g.as_ref().is_some_and(|(old, _)| *old != t.id);
            *g = Some((t.id.clone(), c));
            sw
        }
        Err(_) => false,
    };
    if switched {
        crate::mascot::theme_changed();
    }
}

/// 兩個顏色混合（t＝第一個顏色的比例）
pub fn blend(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let ch = |c: COLORREF, sh: u32| ((c >> sh) & 0xff) as f32;
    let mix = |sh: u32| ((ch(a, sh) * t + ch(b, sh) * (1.0 - t)).round() as u32).min(255) << sh;
    mix(0) | mix(8) | mix(16)
}

/// 使用者自訂的主題色（ext accent＝RRGGBB；空白＝跟隨主題）
pub fn accent_override() -> Option<COLORREF> {
    hex(&crate::appcfg::ext("accent", ""))
}

/// 主題色預設選項（RRGGBB）
pub const ACCENTS: &[&str] = &["F5A623", "FF3B30", "FF2D92", "AF52DE", "0A84FF", "32ADE6", "34C759", "FFD60A"];

/// 同一系列（例如 amber、amber_light 都是 amber；dark、light 是 dark；apple、apple_dark 是 apple）
pub fn family_of(id: &str) -> String {
    let f = id.trim_end_matches("_light").trim_end_matches("_dark");
    if f == "light" {
        "dark".to_string()
    } else {
        f.to_string()
    }
}

/// 某系列的深色或淺色版本（沒有就回傳 None）
pub fn variant(family: &str, dark: bool) -> Option<String> {
    builtins().into_iter().find(|t| family_of(&t.id) == family && t.c.dark == dark).map(|t| t.id)
}

/// 內建主題的系列（依選單順序）
pub const FAMILIES: &[&str] = &["amber", "dark", "pot", "modernx", "iina", "apple", "wmp", "kmp", "gom", "youtube", "bilibili", "purple", "pink", "green", "acg", "kohaku"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kohaku_is_a_frosted_mascot_theme_with_its_own_backdrop() {
        for (id, dark) in [("kohaku", true), ("kohaku_light", false)] {
            let t = builtins().into_iter().find(|t| t.id == id).unwrap();
            assert!(t.c.mascot && t.c.glass && t.c.float, "{id}");
            assert_eq!(t.c.dark, dark, "{id}");
            assert_eq!(t.c.idle, IDLE_ACG, "{id}");
            // 背景是隨程式附的圖（少了會自動補下載）
            let file = std::path::Path::new(&t.bg).file_name().unwrap().to_string_lossy().into_owned();
            assert!(crate::update::BUNDLED_BG.contains(&file.as_str()), "{file}");
        }
        assert_eq!(variant("kohaku", true).as_deref(), Some("kohaku"));
        assert_eq!(variant("kohaku", false).as_deref(), Some("kohaku_light"));
        assert_eq!(family_of("kohaku_light"), "kohaku");
        assert_eq!(sibling("kohaku").as_deref(), Some("kohaku_light"));
        assert_eq!(sibling("kohaku_light").as_deref(), Some("kohaku"));
        // 只有這兩個內建主題有看板娘站在主畫面上
        assert_eq!(builtins().iter().filter(|t| t.c.mascot).count(), 2);
    }

    #[test]
    fn every_family_has_both_variants_or_is_listed_once() {
        // 選單和歡迎畫面照 FAMILIES 列：每個系列至少要找得到一個主題，而且不重複
        for (i, fam) in FAMILIES.iter().enumerate() {
            assert!(variant(fam, true).or_else(|| variant(fam, false)).is_some(), "{fam}");
            assert!(!FAMILIES[..i].contains(fam), "{fam}");
        }
        // 內建主題都屬於某個列出來的系列
        for t in builtins() {
            assert!(FAMILIES.contains(&family_of(&t.id).as_str()), "{}", t.id);
        }
    }
}
