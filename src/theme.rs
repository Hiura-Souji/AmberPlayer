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
    /// 主題自帶的背景圖（空白＝沒有）。寫了好幾張（場景）時這裡是第一張
    pub bg: String,
    /// 主題自帶的所有背景圖（場景）：bg_image=一.jpg|二.jpg，待機畫面點一下換下一張
    pub bgs: Vec<String>,
    /// 製作者和他的網址（主題檔的 author=、link=；沒寫就是空的）
    pub author: String,
    pub link: String,
    /// 主題自帶的看板人物：待機畫面上輪流出現的圖、空播放清單上的圖（檔名用 | 隔開，檔案放在主題資料夾裡；空白＝沒有）
    pub fig: String,
    pub fig_list: String,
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

/// 主題設定檔才會有的項目（用來認出「這份 .ini 是主題」；名稱、字型這類別的設定檔也常見的不算）
pub fn is_theme_key(k: &str) -> bool {
    KEYS.contains(&k) || matches!(k, "base" | "glass" | "glass_alpha" | "bg_image" | "glow1" | "glow2" | "glow3" | "track_h" | "knob")
}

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
    let t = |id: &str, v: [&str; 17], dark: bool, l: Look| Theme { id: id.into(), name: tr(&format!("theme.{id}")), c: make(v, dark, l), file: None, bg: String::new(), bgs: Vec::new(), author: String::new(), link: String::new(), fig: String::new(), fig_list: String::new() };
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
        t("amber", ["181C25", "E4E8F0", "F5F7FA", "F5A623", "323B4B", "252C3A", "30394A", "141820", "EEF1F6", "A3ADBD", "243042", "232936", "EEF1F6", "0F1218", "1C212C", "A3ADBD", "0F1218"], true, AMBER),
        t("amber_light", ["F3F3F3", "303030", "202020", "D97A0B", "C8C8C8", "E0E0E0", "D0D0D0", "FAFAFA", "202020", "707070", "FBE6C6", "EBEBEB", "202020", "FFFFFF", "F3F3F3", "707070", "E2E2E5"], false, AMBER),
        t("dark", ["12161D", "E4E8F0", "F5F7FA", "F5A623", "323B4B", "252C3A", "30394A", "141820", "EEF1F6", "A3ADBD", "243042", "232936", "EEF1F6", "0F1218", "1C212C", "A3ADBD", "12161D"], true, DEF),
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
        girl(frost(t("kohaku", ["1E1B2C", "ECE5DE", "FAF5F0", "FFB347", "46405C", "302B45", "3C3656", "181624", "F5F0EB", "B8B0C2", "3D2E28", "2C2840", "F5F0EB", "12101B", "221F32", "B8B0C2", "12101B"], true, ACG), 58, ["5A3A8C", "C96A2B", "2B5C8C"]), "amber-dusk-sky.jpg"),
        girl(frost(t("kohaku_light", ["FFFFFF", "5A4636", "5A4636", "F08C14", "E6D8C6", "F7ECDD", "EFDFCB", "FFFBF5", "46362A", "7E6C5A", "FCE3C0", "F8EEDF", "46362A", "FFF6E9", "FFFFFF", "7A6853", "FFF6E9"], false, ACG), 62, ["F7BE55", "F4A084", "93C7F0"]), "amber-day-sky.jpg"),
    ]
}

/// 自訂主題成對的另一個檔名：X ↔ X_light（X.ini 是深色、X_light.ini 是淺色）
pub fn pair_stem(stem: &str) -> String {
    match stem.strip_suffix("_light") {
        Some(b) => b.to_string(),
        None => format!("{stem}_light"),
    }
}

/// 目前的主題是自己帶背景圖的自訂主題時，回傳它的檔名（不含副檔名）。
/// 這種主題的背景圖另外記一格，才不會被使用者在別的主題選的背景圖蓋掉
pub fn own_bg_stem() -> Option<String> {
    let id = cur_id();
    let stem = id.strip_prefix("file:")?;
    (!bg_image().is_empty()).then(|| stem.to_string())
}

/// 同系列的亮／暗版本（沒有則回傳 None）
pub fn sibling(id: &str) -> Option<String> {
    // 自訂主題：同一個資料夾裡檔名成對的那一個
    if let Some(stem) = id.strip_prefix("file:") {
        let other = format!("file:{}", pair_stem(stem));
        return all().iter().any(|t| t.id == other).then_some(other);
    }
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

/// 自訂主題的設定檔：（檔案, 代號）。themes 資料夾裡直接放的 X.ini，代號是「X」；
/// 放在子資料夾裡的（一個主題一個資料夾，背景圖跟著放在裡面，不會全部散在一起），代號是「資料夾/檔名」。只看一層
pub fn theme_files(dir: &std::path::Path) -> Vec<(PathBuf, String)> {
    let is_ini = |p: &PathBuf| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ini"));
    let list = |d: &std::path::Path| {
        let mut v: Vec<PathBuf> = std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect();
        v.sort();
        v
    };
    let stem = |p: &PathBuf| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let top = list(dir);
    let mut out: Vec<(PathBuf, String)> = top.iter().filter(|p| is_ini(p)).map(|p| (p.clone(), stem(p))).collect();
    for d in top.iter().filter(|p| p.is_dir()) {
        let sub = d.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        out.extend(list(d).iter().filter(|p| is_ini(p)).map(|p| (p.clone(), format!("{sub}/{}", stem(p)))));
    }
    out
}

/// 以前主題檔直接放在 themes 裡（代號「X」），後來整理成一個主題一個資料夾（代號「資料夾/X」）：
/// 舊代號 old 找不到時，candidate 是不是搬進資料夾後的同一個檔（檔名相同）
pub fn moved_to(old: &str, candidate: &str) -> bool {
    match (old.strip_prefix("file:"), candidate.strip_prefix("file:")) {
        (Some(o), Some(c)) => !o.contains('/') && c.rsplit_once('/').is_some_and(|(_, f)| f == o),
        _ => false,
    }
}

/// 主題檔裡的網址只收 http／https 開頭的（主題是別人做的，不能讓它叫程式去開別的東西），太長的也不收
pub fn safe_link(v: &str) -> String {
    let v = v.trim().trim_matches('"');
    let ok = (v.starts_with("https://") || v.starts_with("http://")) && v.len() <= 200 && !v.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"');
    if ok {
        v.to_string()
    } else {
        String::new()
    }
}

/// bg_image= 右邊寫的背景圖清單（用 | 隔開；只寫一張就是一般的背景圖）。最多收 12 張
pub fn scene_names(v: &str) -> Vec<String> {
    v.split('|').map(|s| s.trim().trim_matches('"').trim().to_string()).filter(|s| !s.is_empty()).take(12).collect()
}

/// built＝內建主題（呼叫端準備一次傳進來；每個檔都重新產生一遍的話，主題檔一多，開選單就變慢）
fn parse_file(p: &PathBuf, key: &str, built: &[Theme]) -> Option<Theme> {
    let text = std::fs::read_to_string(p).ok()?;
    let mut c = built[0].c;
    let stem = key.to_string();
    let mut name = p.file_stem()?.to_string_lossy().into_owned();
    let mut bgs: Vec<String> = Vec::new();
    let (mut fig, mut fig_list) = (String::new(), String::new());
    let (mut author, mut link) = (String::new(), String::new());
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
            "作者" | "author" => author = v.chars().filter(|c| !c.is_control()).take(60).collect(),
            "網址" | "link" => link = safe_link(v),
            "figure" => fig = v.to_string(),
            "figure_list" => fig_list = v.to_string(),
            "glow1" | "glow2" | "glow3" => {
                if let Some(x) = hex(v) {
                    c.glow[(k.as_bytes()[4] - b'1') as usize] = x;
                }
            }
            "bg_image" => {
                // 可以寫好幾張（用 | 隔開）當成場景。相對路徑先找主題檔旁邊，再找 portable_config
                bgs = scene_names(v)
                    .iter()
                    .map(|v| {
                        let near = p.parent().map(|d| d.join(v)).filter(|x| x.is_file());
                        near.map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| crate::idlecfg::resolve(v))
                    })
                    .filter(|x| !x.is_empty())
                    .collect();
            }
            "base" => {
                // 以某個內建主題為底，再覆蓋顏色
                if let Some(b) = built.iter().find(|t| t.id == v) {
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
    let bg = bgs.first().cloned().unwrap_or_default();
    Some(Theme { id: format!("file:{stem}"), name, c, file: Some(p.clone()), bg, bgs, author, link, fig, fig_list })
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
         ; author=製作者的名字　link=製作者的網址（https:// 開頭）：會顯示在「自訂主題」選單和「關於這個主題」裡，可以不寫\r\n\
         ; bg_image=背景.jpg＝主題自帶的背景圖；寫好幾張（場景1.jpg|場景2.jpg）就變成可以換的場景，在待機畫面右邊點一下換下一張\r\n\
         ; figure=圖1.png|圖2.png＝主題自己的看板人物（放在主題資料夾裡，點一下換下一張；要搭配 idle=acg）；台詞寫在主題資料夾的 figure.txt，一行一句\r\n\
         ; figure_list=睡著.png|醒來.png＝播放清單是空的時候站在上面的小人物（第二張是被點到時的樣子，可以不寫）\r\n\
         ; bg_image＝背景圖，可寫檔名（放在這個檔案旁邊）；在這個主題下另外選的背景圖優先\r\n; 深色和淺色成對：檔名加 _light 的是淺色版（例如 my.ini 和 my_light.ini），«外觀» 的深色／淺色會在兩個之間切換\r\n; 檔案多的話，可以一個主題放一個子資料夾（例如 themes\\我的主題\\my.ini、my_light.ini 和背景圖都放裡面），一樣會出現在選單\r\n; bar＝播放中控制列：classic／wmp／youtube／gom／bilibili／modern／potplayer／iina／amber／acg（compact=yes 時為單列）\r\n名稱=範例主題\r\nbase=dark\r\ndark=yes\r\n",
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
    let custom: Vec<Theme> = theme_files(&themes_dir()).iter().filter_map(|(p, key)| parse_file(p, key, &v)).collect();
    v.extend(custom);
    v
}

static CUR: RwLock<Option<(String, Colors)>> = RwLock::new(None);
static CUR_BG: RwLock<String> = RwLock::new(String::new());
/// 目前主題的看板人物設定：（主題資料夾, figure=, figure_list=）
static CUR_FIG: RwLock<(String, String, String)> = RwLock::new((String::new(), String::new(), String::new()));

/// 目前主題自帶的看板人物：（主題資料夾, 待機畫面的圖, 空播放清單的圖）。後兩個是用 | 隔開的檔名，空白＝沒有
pub fn figure_raw() -> (String, String, String) {
    CUR_FIG.read().map(|g| g.clone()).unwrap_or_default()
}

/// 目前主題自帶的背景圖（空白＝沒有）；主題有好幾個場景時是現在這一個
pub fn bg_image() -> String {
    CUR_BG.read().map(|g| g.clone()).unwrap_or_default()
}

/// 目前主題的所有場景（背景圖）
static CUR_BGS: RwLock<Vec<String>> = RwLock::new(Vec::new());

pub fn scenes() -> Vec<String> {
    CUR_BGS.read().map(|g| g.clone()).unwrap_or_default()
}

/// 現在是第幾個場景（會記住，下次開程式還是這一個；換主題時回到第一個）
fn scene_step() -> usize {
    crate::appcfg::ext("scene_step", "0").parse().unwrap_or(0)
}

/// 第 n 個場景（超過就從頭輪）；沒有場景回傳空字串
fn scene_at(list: &[String], n: usize) -> String {
    if list.is_empty() {
        String::new()
    } else {
        list[n % list.len()].clone()
    }
}

/// 再換會是哪一張（先讀進記憶體用）；只有一個場景＝None
pub fn scene_peek() -> Option<String> {
    let list = scenes();
    (list.len() > 1).then(|| scene_at(&list, scene_step() + 1))
}

/// 換下一個場景。只有一個場景（或沒有背景圖）時不動，回傳 false
pub fn scene_next() -> bool {
    let list = scenes();
    if list.len() < 2 {
        return false;
    }
    let n = (scene_step() + 1) % list.len();
    crate::appcfg::set_ext("scene_step", &n.to_string());
    if let Ok(mut g) = CUR_BG.write() {
        *g = scene_at(&list, n);
    }
    true
}

/// 換了主題：場景回到第一個（只改記憶體，見 mascot::theme_changed 的說明）
pub fn scene_reset() {
    if crate::appcfg::ext("scene_step", "0") != "0" {
        crate::appcfg::set_ext_mem("scene_step", "0");
    }
    // 只有一張背景圖（或內建主題自己配的那張）不是「場景」，不要動它
    if let Some(first) = first_scene(&scenes()) {
        if let Ok(mut g) = CUR_BG.write() {
            *g = first;
        }
    }
}

/// 有好幾個場景時的第一個；只有一張或沒有＝None
fn first_scene(list: &[String]) -> Option<String> {
    (list.len() > 1).then(|| scene_at(list, 0))
}

pub fn cur() -> Colors {
    CUR.read().ok().and_then(|g| g.as_ref().map(|(_, c)| *c)).unwrap_or_else(|| builtins()[0].c)
}

pub fn cur_id() -> String {
    CUR.read().ok().and_then(|g| g.as_ref().map(|(n, _)| n.clone())).unwrap_or_else(|| DEFAULT_ID.into())
}

/// 相對亮度（WCAG）
fn luminance(c: COLORREF) -> f64 {
    let f = |v: u32| {
        let x = v as f64 / 255.0;
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c & 0xff) + 0.7152 * f((c >> 8) & 0xff) + 0.0722 * f((c >> 16) & 0xff)
}

/// 兩個顏色的對比（1～21）
pub fn contrast(a: COLORREF, b: COLORREF) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// 把 fg 一點一點往 toward 靠，直到和 bg 的對比到 min 為止（本來就夠就原樣回傳）
pub fn lift(fg: COLORREF, bg: COLORREF, toward: COLORREF, min: f64) -> COLORREF {
    for i in 0..=20 {
        let c = blend(toward, fg, i as f32 * 0.05);
        if contrast(c, bg) >= min {
            return c;
        }
    }
    // 連 toward 都不夠：取比較清楚的那一個，至少不會越改越暗
    if contrast(toward, bg) > contrast(fg, bg) {
        toward
    } else {
        fg
    }
}

/// 深色主題的次要文字（說明、路徑、時間）至少要有的對比。
/// 深底配灰字在 12～13 px 的字上筆畫會顯得很細，4:1 左右讀起來吃力
pub const DIM_MIN: f64 = 6.0;

/// 深色主題：次要文字太暗就提亮到 DIM_MIN（含自訂主題）。readable_dim=no 可以關掉
fn readable(c: &mut Colors) {
    if !c.dark || !crate::appcfg::ext_on("readable_dim", true) {
        return;
    }
    // 偏好設定的卡片比面板底色亮一階，用它來算才不會在卡片上不夠清楚
    let card = blend(c.panel_text, c.panel_bg, crate::skin::DARK_CARD);
    c.panel_dim = lift(c.panel_dim, card, c.panel_text, DIM_MIN);
    // 待機畫面：有些主題（仿 PotPlayer、ModernX）故意把待機文字做得很淡，那種不動；
    // 主文字本來就清楚的主題，才把次要文字跟著提亮
    if contrast(c.idle_text, c.idle_card) >= DIM_MIN + 1.0 {
        c.idle_dim = lift(c.idle_dim, c.idle_card, c.idle_text, DIM_MIN);
    }
}

/// 依代號套用，找不到時使用預設主題；有自訂主題色就換掉強調色
pub fn set(id: &str) {
    let list = all();
    let t = list.iter().find(|t| t.id == id).or_else(|| list.iter().find(|t| moved_to(id, &t.id))).unwrap_or(&list[0]);
    let mut c = t.c;
    readable(&mut c);
    if let Some(a) = accent_override() {
        c.accent = a;
        // 清單的選取底色跟著主題色（和底色混合）
        c.panel_sel = blend(a, c.panel_bg, if c.dark { 0.30 } else { 0.22 });
    }
    if let Ok(mut g) = CUR_BGS.write() {
        *g = t.bgs.clone();
    }
    if let Ok(mut g) = CUR_BG.write() {
        *g = if t.bgs.len() > 1 { scene_at(&t.bgs, scene_step()) } else { t.bg.clone() };
    }
    if let Ok(mut g) = CUR_FIG.write() {
        let dir = t.file.as_ref().and_then(|f| f.parent()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        *g = (dir, t.fig.clone(), t.fig_list.clone());
    }
    crate::figure::reload();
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
        crate::figure::theme_changed();
        scene_reset();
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
    fn custom_themes_can_live_in_their_own_folder() {
        let base = std::env::temp_dir().join(format!("amber_themes_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("neko")).unwrap();
        std::fs::create_dir_all(base.join("empty")).unwrap();
        for f in ["flat.ini", "flat_light.ini", "note.txt", "neko/neko.ini", "neko/neko_light.ini", "neko/neko_night.jpg"] {
            std::fs::write(base.join(f), "name=x\r\n").unwrap();
        }
        let keys: Vec<String> = theme_files(&base).into_iter().map(|f| f.1).collect();
        assert_eq!(keys, vec!["flat", "flat_light", "neko/neko", "neko/neko_light"]);
        // 成對的另一個：同一個資料夾裡檔名加／去 _light
        assert_eq!(pair_stem("neko/neko"), "neko/neko_light");
        assert_eq!(pair_stem("neko/neko_light"), "neko/neko");
        // 以前直接放在 themes 裡時存下來的代號，搬進資料夾後還找得到
        assert!(moved_to("file:nekomimi", "file:nekomimi/nekomimi"));
        assert!(moved_to("file:nekomimi_light", "file:nekomimi/nekomimi_light"));
        assert!(!moved_to("file:nekomimi", "file:nekomimi/nekomimi_light"));
        assert!(!moved_to("file:neko/neko", "file:other/neko"));
        assert!(!moved_to("acg", "file:acg/acg"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn contrast_matches_wcag() {
        let (black, white) = (0x0000_0000, 0x00FF_FFFF);
        assert!((contrast(black, white) - 21.0).abs() < 0.01);
        assert!((contrast(white, white) - 1.0).abs() < 0.001);
        // #767676 在白底上剛好是 4.54:1（常見的對照值）
        assert!((contrast(0x0076_7676, white) - 4.54).abs() < 0.02);
    }

    #[test]
    fn lift_only_brightens_as_much_as_needed() {
        let (bg, text) = (hex("292A2D").unwrap(), hex("D8D8DC").unwrap());
        let dim = hex("8A8A92").unwrap();
        assert!(contrast(dim, bg) < DIM_MIN);
        let up = lift(dim, bg, text, DIM_MIN);
        assert!(contrast(up, bg) >= DIM_MIN);
        // 沒有一口氣拉到和主文字一樣亮
        assert!(contrast(up, bg) < DIM_MIN + 1.2);
        // 本來就夠的不動
        assert_eq!(lift(text, bg, text, DIM_MIN), text);
    }

    /// 內建的深色主題：次要文字在偏好設定的卡片上、在待機畫面的卡片上都至少 DIM_MIN
    #[test]
    fn dark_themes_have_readable_secondary_text() {
        for t in builtins().into_iter().filter(|t| t.c.dark) {
            let before = t.c;
            let mut c = t.c;
            // 不經過設定檔，直接算提亮後的結果
            let card = blend(c.panel_text, c.panel_bg, crate::skin::DARK_CARD);
            c.panel_dim = lift(c.panel_dim, card, c.panel_text, DIM_MIN);
            assert!(contrast(c.panel_dim, card) >= DIM_MIN, "{}", t.id);
            if contrast(c.idle_text, c.idle_card) >= DIM_MIN + 1.0 {
                c.idle_dim = lift(c.idle_dim, c.idle_card, c.idle_text, DIM_MIN);
                assert!(contrast(c.idle_dim, c.idle_card) >= DIM_MIN, "{}", t.id);
            }
            // 只會變清楚，不會變暗
            assert!(contrast(c.panel_dim, card) >= contrast(before.panel_dim, card), "{}", t.id);
            assert!(contrast(c.idle_dim, c.idle_card) >= contrast(before.idle_dim, c.idle_card), "{}", t.id);
        }
        // 連目標色都不夠清楚時（仿 PotPlayer 的待機文字故意很淡），不會越改越暗
        let pot = builtins().into_iter().find(|t| t.id == "pot").unwrap().c;
        let same = lift(pot.idle_dim, pot.idle_card, pot.idle_text, DIM_MIN);
        assert!(contrast(same, pot.idle_card) >= contrast(pot.idle_dim, pot.idle_card));
        // 預設主題本身就要夠，不靠自動提亮
        let amber = builtins().into_iter().find(|t| t.id == "amber").unwrap().c;
        assert!(contrast(amber.panel_dim, blend(amber.panel_text, amber.panel_bg, crate::skin::DARK_CARD)) >= DIM_MIN);
    }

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
        // 自訂主題用檔名配對
        assert_eq!(pair_stem("nekomimi"), "nekomimi_light");
        assert_eq!(pair_stem("nekomimi_light"), "nekomimi");
        assert_eq!(pair_stem("貓耳娘"), "貓耳娘_light");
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

#[cfg(test)]
mod link_tests {
    #[test]
    fn a_single_background_is_not_a_scene_list() {
        // 換主題時場景回到第一個；只有一張背景圖（或內建主題沒寫在清單裡的那張）不能被清掉
        assert_eq!(super::first_scene(&[]), None);
        assert_eq!(super::first_scene(&["a.jpg".to_string()]), None);
        assert_eq!(super::first_scene(&["a.jpg".to_string(), "b.jpg".to_string()]), Some("a.jpg".to_string()));
        assert_eq!(super::scene_at(&["a.jpg".to_string(), "b.jpg".to_string()], 3), "b.jpg");
    }

    use super::*;

    #[test]
    fn only_web_links_are_kept() {
        assert_eq!(safe_link(" https://example.com/me "), "https://example.com/me");
        assert_eq!(safe_link("\"http://example.com\""), "http://example.com");
        // 不是網頁的（檔案、指令、其他通訊協定）、有空白的、太長的都不收
        for bad in ["file:///C:/x.exe", "C:\\x.exe", "javascript:alert(1)", "ms-settings:", "https://a b", "ftp://x", ""] {
            assert_eq!(safe_link(bad), "", "{bad}");
        }
        assert_eq!(safe_link(&format!("https://{}", "a".repeat(300))), "");
    }

    #[test]
    fn a_background_list_becomes_scenes() {
        assert_eq!(scene_names("a.jpg"), ["a.jpg"]);
        assert_eq!(scene_names(" a.jpg | \"b c.png\" || d.jpg "), ["a.jpg", "b c.png", "d.jpg"]);
        assert!(scene_names("").is_empty());
        assert_eq!(scene_names(&vec!["x.jpg"; 30].join("|")).len(), 12);
        let list: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(scene_at(&list, 0), "a");
        assert_eq!(scene_at(&list, 4), "b");
        assert_eq!(scene_at(&[], 3), "");
    }
}
