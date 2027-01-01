//! 開播規格角標的樣式：全部用 ASS 向量圖和文字畫，不放任何廠商的商標圖。
//! - classic：深色圓角底加白字（最早的樣子，在 badge.rs）
//! - pill：雙色膠囊　- plate：規格牌　- sticker：斜角貼紙　- bubble：泡泡標籤
//! - chain：來源 → 實際輸出　- title：片頭字卡
//!
//! 座標系是 720 高；右上角對齊。每種樣式回傳（ASS 事件, 整塊有多寬）。

use crate::badge::{Cat, Item};

pub const STYLES: &[&str] = &["auto", "classic", "pill", "plate", "sticker", "bubble", "chain", "title"];

const RIGHT: f64 = 28.0;
const TOP: f64 = 26.0;
const OK: &str = "6FD3A0";
const WARN: &str = "FFC35A";

pub fn style() -> String {
    let v = crate::appcfg::ext("fmt_badge_style", "auto");
    if STYLES.contains(&v.as_str()) {
        v
    } else {
        "auto".into()
    }
}

pub fn set_style(v: &str) {
    crate::appcfg::set_ext("fmt_badge_style", if STYLES.contains(&v) { v } else { "auto" });
}

/// 「跟著主題」時用哪一種：ACG、琥珀娘（磨砂主題）＝斜角貼紙；琥珀＝片頭字卡；
/// 粉紅、紫色＝泡泡標籤；蘋果風＝規格牌；其他＝雙色膠囊
pub fn auto_for(theme_id: &str, glass: bool) -> &'static str {
    let base = theme_id.strip_suffix("_light").unwrap_or(theme_id);
    match base {
        "acg" | "kohaku" => "sticker",
        "amber" => "title",
        "pink" | "purple" => "bubble",
        "iina" | "apple" | "apple_dark" => "plate",
        // 自訂主題：磨砂玻璃的當成 ACG 系
        _ if glass => "sticker",
        _ => "pill",
    }
}

/// 實際要畫的樣式（auto 已經換成主題對應的那一種）
pub fn resolved() -> &'static str {
    let s = style();
    let pick = if s == "auto" { auto_for(&crate::theme::cur_id(), crate::theme::cur().glass) } else { s.as_str() };
    STYLES.iter().copied().find(|x| *x == pick && *x != "auto").unwrap_or("pill")
}

pub struct Ctx<'a> {
    /// 畫面寬（720 高座標系）
    pub vw: f64,
    /// 一般文字的字型（空的＝用 OSD 字型）
    pub face: &'a str,
    /// 英數規格名稱用的字型（規格牌、片頭字卡）
    pub latin: &'a str,
    /// 主題強調色（RRGGBB）
    pub accent: &'a str,
    /// （字型, 文字, 字級, 粗體）→ 寬度
    pub width: &'a dyn Fn(&str, &str, f64, bool) -> f64,
    /// 補充文字：沒有轉換的 SDR、直通、解碼的完整說法（來源 → 實際輸出用）
    pub as_is: &'a str,
    pub pass_long: &'a str,
    pub decode_long: &'a str,
}

// ───────────── 基本零件 ─────────────

/// RRGGBB → ASS 用的 BBGGRR
fn bgr(rgb: &str) -> String {
    if rgb.len() == 6 && rgb.is_ascii() {
        format!("{}{}{}", &rgb[4..6], &rgb[2..4], &rgb[0..2])
    } else {
        "FFFFFF".into()
    }
}

fn esc(s: &str) -> String {
    s.replace('\\', "＼").replace('{', "｛").replace('}', "｝")
}

fn p(x: f64, y: f64) -> String {
    format!("{:.1} {:.1} ", x, y)
}

/// 一個向量圖形：左上角在 (x, y)，alpha 00＝不透明、FF＝全透明；extra＝額外的 ASS 標籤
fn shape(x: f64, y: f64, rgb: &str, alpha: u8, extra: &str, path: &str) -> String {
    format!(
        "{{\\an7\\pos({x:.1},{y:.1})\\bord0\\shad0\\1c&H{c}&\\1a&H{alpha:02X}&{extra}\\p1}}{path}{{\\p0}}",
        c = bgr(rgb),
        path = path.trim_end()
    )
}

/// 一段文字；an＝對齊方式（4＝靠左置中、5＝正中、6＝靠右置中）
#[allow(clippy::too_many_arguments)]
fn text(an: u8, x: f64, y: f64, face: &str, fs: f64, bold: bool, rgb: &str, extra: &str, s: &str) -> String {
    let fnt = if face.is_empty() { String::new() } else { format!("\\fn{}", esc(face)) };
    format!(
        "{{\\an{an}\\pos({x:.1},{y:.1})\\bord0\\shad0{fnt}\\b{b}\\fs{fs}\\1c&H{c}&{extra}}}{t}",
        b = if bold { 1 } else { 0 },
        c = bgr(rgb),
        t = esc(s)
    )
}

/// 兩段不同大小的文字放在同一個事件裡（中間兩個空白）：不管字寬量得準不準，兩段都不會疊在一起
#[allow(clippy::too_many_arguments)]
fn duo(an: u8, x: f64, y: f64, face: &str, a: &str, fa: f64, ba: bool, ca: &str, b: &str, fb: f64, bb: bool, cb: &str) -> String {
    let first = text(an, x, y, face, fa, ba, ca, "", a);
    if b.is_empty() {
        return first;
    }
    format!("{first}{{\\b{}\\fs{fb}\\1c&H{}&}}  {}", if bb { 1 } else { 0 }, bgr(cb), esc(b))
}

/// duo 畫出來有多寬
#[allow(clippy::too_many_arguments)]
fn duo_w(c: &Ctx, face: &str, a: &str, fa: f64, ba: bool, b: &str, fb: f64, bb: bool) -> f64 {
    (c.width)(face, a, fa, ba) + if b.is_empty() { 0.0 } else { (c.width)(face, &format!("  {b}"), fb, bb) }
}

/// 圓角矩形，左上角在 (x0, y0)；ccw＝逆時針（疊在順時針的外框上就是挖洞）
fn rrect(x0: f64, y0: f64, w: f64, h: f64, r: f64, ccw: bool) -> String {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let (x1, y1) = (x0 + w, y0 + h);
    // 四個角：（進角前的點, 角, 出角後的點），順時針從上緣右端開始
    let tr = (p(x1 - r, y0), p(x1, y0), p(x1, y0 + r));
    let br = (p(x1, y1 - r), p(x1, y1), p(x1 - r, y1));
    let bl = (p(x0 + r, y1), p(x0, y1), p(x0, y1 - r));
    let tl = (p(x0, y0 + r), p(x0, y0), p(x0 + r, y0));
    if ccw {
        // 反方向：每個角從「出」走到「進」
        let c = |k: &(String, String, String)| format!("b {}{}{}", k.1, k.1, k.0);
        format!("m {}{}l {}{}l {}{}l {}{}", tl.2, c(&tl), bl.2, c(&bl), br.2, c(&br), tr.2, c(&tr))
    } else {
        let c = |k: &(String, String, String)| format!("l {}b {}{}{}", k.0, k.1, k.1, k.2);
        format!("m {}{}{}{}{}", tl.2, c(&tr), c(&br), c(&bl), c(&tl))
    }
}

/// 只有框線的圓角矩形（外框順時針＋內框逆時針）
fn frame(w: f64, h: f64, r: f64, t: f64) -> String {
    format!("{}{}", rrect(0.0, 0.0, w, h, r, false), rrect(t, t, w - t * 2.0, h - t * 2.0, (r - t).max(0.0), true))
}

/// 平行四邊形（往右上斜），skew＝上緣比下緣往右多少
fn para(w: f64, h: f64, skew: f64) -> String {
    format!("m {}l {}l {}l {}", p(skew, 0.0), p(w, 0.0), p(w - skew, h), p(0.0, h))
}

fn circle(cx: f64, cy: f64, r: f64) -> String {
    let k = r * 0.5523;
    format!(
        "m {}b {}{}{}b {}{}{}b {}{}{}b {}{}{}",
        p(cx - r, cy),
        p(cx - r, cy - k),
        p(cx - k, cy - r),
        p(cx, cy - r),
        p(cx + k, cy - r),
        p(cx + r, cy - k),
        p(cx + r, cy),
        p(cx + r, cy + k),
        p(cx + k, cy + r),
        p(cx, cy + r),
        p(cx - k, cy + r),
        p(cx - r, cy + k),
        p(cx - r, cy),
    )
}

/// 反方向的圓（疊在 circle 上就是挖洞，變成圓環）
fn circle_ccw(cx: f64, cy: f64, r: f64) -> String {
    let k = r * 0.5523;
    format!(
        "m {}b {}{}{}b {}{}{}b {}{}{}b {}{}{}",
        p(cx - r, cy),
        p(cx - r, cy + k),
        p(cx - k, cy + r),
        p(cx, cy + r),
        p(cx + k, cy + r),
        p(cx + r, cy + k),
        p(cx + r, cy),
        p(cx + r, cy - k),
        p(cx + k, cy - r),
        p(cx, cy - r),
        p(cx - k, cy - r),
        p(cx - r, cy - k),
        p(cx - r, cy),
    )
}

/// 右半圓
fn half_right(cx: f64, cy: f64, r: f64) -> String {
    let k = r * 0.5523;
    format!("m {}b {}{}{}b {}{}{}", p(cx, cy - r), p(cx + k, cy - r), p(cx + r, cy - k), p(cx + r, cy), p(cx + r, cy + k), p(cx + k, cy + r), p(cx, cy + r))
}

/// 一段有粗細的圓弧（角度用度，0＝正右方，順時針）
fn arc_band(cx: f64, cy: f64, r: f64, half: f64, a0: f64, a1: f64) -> String {
    const N: usize = 6;
    let at = |rad: f64, i: usize| {
        let a = (a0 + (a1 - a0) * i as f64 / N as f64).to_radians();
        p(cx + rad * a.cos(), cy + rad * a.sin())
    };
    let mut s = format!("m {}l ", at(r + half, 0));
    for i in 1..=N {
        s.push_str(&at(r + half, i));
    }
    for i in (0..=N).rev() {
        s.push_str(&at(r - half, i));
    }
    s
}

/// 「畫面」圖示：圓環，右半邊塗滿
fn icon_video(out: &mut Vec<String>, cx: f64, cy: f64, fg: &str) {
    let ring = format!("{} {}", circle(cx, cy, 7.5), circle_ccw(cx, cy, 5.6));
    out.push(shape(0.0, 0.0, fg, 0, "", &format!("{ring} {}", half_right(cx, cy, 5.7))));
}

/// 「聲音」圖示：喇叭加兩道聲波
fn icon_audio(out: &mut Vec<String>, cx: f64, cy: f64, fg: &str) {
    let (x, y) = (cx - 8.0, cy);
    let body = format!("m {}l {}{}{}{}{}", p(x, y - 2.6), p(x + 3.4, y - 2.6), p(x + 7.6, y - 6.2), p(x + 7.6, y + 6.2), p(x + 3.4, y + 2.6), p(x, y + 2.6));
    let waves = format!("{} {}", arc_band(x + 7.0, y, 4.8, 0.95, -48.0, 48.0), arc_band(x + 7.0, y, 8.6, 0.95, -50.0, 50.0));
    out.push(shape(0.0, 0.0, fg, 0, "", &format!("{body} {waves}")));
}

/// 四角星
fn icon_star(out: &mut Vec<String>, cx: f64, cy: f64, r: f64, fg: &str) {
    let q = r * 0.26;
    let path = format!(
        "m {}l {}{}{}{}{}{}{}",
        p(cx, cy - r),
        p(cx + q, cy - q),
        p(cx + r, cy),
        p(cx + q, cy + q),
        p(cx, cy + r),
        p(cx - q, cy + q),
        p(cx - r, cy),
        p(cx - q, cy - q),
    );
    out.push(shape(0.0, 0.0, fg, 0, "", &path));
}

/// 八分音符
fn icon_note(out: &mut Vec<String>, cx: f64, cy: f64, s: f64, fg: &str) {
    let (x, y) = (cx - s / 2.0, cy - s / 2.0);
    let head = circle(x + s * 0.36, y + s * 0.80, s * 0.21);
    let stem = format!("m {}l {}{}{}", p(x + s * 0.48, y + s * 0.10), p(x + s * 0.58, y + s * 0.10), p(x + s * 0.58, y + s * 0.80), p(x + s * 0.48, y + s * 0.80));
    let flag = format!("m {}l {}{}{}", p(x + s * 0.58, y + s * 0.10), p(x + s * 0.94, y + s * 0.22), p(x + s * 0.94, y + s * 0.46), p(x + s * 0.58, y + s * 0.34));
    out.push(shape(0.0, 0.0, fg, 0, "", &format!("{head} {stem} {flag}")));
}

/// 往右的箭頭，左端在 (x, cy)，長 26
fn icon_arrow(out: &mut Vec<String>, x: f64, cy: f64, fg: &str) {
    let shaft = format!("m {}l {}{}{}", p(x, cy - 1.1), p(x + 22.0, cy - 1.1), p(x + 22.0, cy + 1.1), p(x, cy + 1.1));
    let head = format!(
        "m {}l {}{}{}{}{}",
        p(x + 17.5, cy - 5.6),
        p(x + 19.2, cy - 7.0),
        p(x + 26.0, cy),
        p(x + 19.2, cy + 7.0),
        p(x + 17.5, cy + 5.6),
        p(x + 22.9, cy),
    );
    out.push(shape(0.0, 0.0, fg, 0, "", &format!("{shaft} {head}")));
}

fn join(a: &str, b: &str) -> String {
    [a, b].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

/// 細節的縮寫（規格牌右邊的小白牌）：Profile 8 → P8
fn short_detail(d: &str) -> String {
    match d.strip_prefix("Profile ") {
        Some(n) => format!("P{n}"),
        None => d.to_string(),
    }
}

// ───────────── 各種樣式 ─────────────

pub fn render(style: &str, items: &[Item], c: &Ctx) -> (String, f64) {
    let (ev, w) = match style {
        "plate" => plate(items, c),
        "sticker" => sticker(items, c),
        "bubble" => bubble(items, c),
        "chain" => chain(items, c),
        "title" => title(items, c),
        _ => pill(items, c),
    };
    (ev.join("\n"), w)
}

/// 雙色膠囊：左邊色塊＋圖示看類別，右邊深色底寫名稱與輸出方式
fn pill(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const H: f64 = 40.0;
    const CAP: f64 = 46.0;
    let mut out = Vec::new();
    let mut block: f64 = 0.0;
    for (n, it) in items.iter().enumerate() {
        let cap = match it.cat {
            Cat::Hdr => "F5A93B",
            Cat::Surround => "58D0C9",
            Cat::Plain => "A4A9B3",
        };
        let rest = join(&it.detail, &it.out);
        let w = (CAP + 13.0 + duo_w(c, c.face, &it.name, 24.0, true, &rest, 19.0, false) + 18.0).ceil();
        let x = (c.vw - RIGHT - w).round();
        let y = TOP + n as f64 * (H + 8.0);
        block = block.max(w);
        let body = rrect(0.0, 0.0, w, H, H / 2.0, false);
        out.push(shape(x, y, "101115", 0x2E, "", &body));
        out.push(shape(x, y, cap, 0, &format!("\\clip({},{},{},{})", x as i64, y as i64, (x + CAP) as i64, (y + H) as i64), &body));
        let (icx, icy) = (x + 4.0 + (CAP - 4.0) / 2.0, y + H / 2.0);
        if it.video {
            icon_video(&mut out, icx, icy, "16171B");
        } else {
            icon_audio(&mut out, icx, icy, "16171B");
        }
        out.push(duo(4, x + CAP + 13.0, y + H / 2.0, c.face, &it.name, 24.0, true, "FFFFFF", &rest, 19.0, false, "D0D2D8"));
    }
    (out, block)
}

/// 規格牌：一條深色底上排一列白框牌子，下面小圓點寫實際輸出
fn plate(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const PH: f64 = 36.0;
    const SP: f64 = 2.6;
    const GAP: f64 = 10.0;
    struct Col {
        w: f64,
        plate_w: f64,
        name: String,
        tag: String,
        tag_w: f64,
        cap_w: f64,
    }
    let cols: Vec<Col> = items
        .iter()
        .map(|it| {
            let name = it.name.to_uppercase();
            let name_w = (c.width)(c.latin, &name, 25.0, true) + name.chars().count() as f64 * SP;
            let tag = short_detail(&it.detail);
            let tag_w = if tag.is_empty() { 0.0 } else { 12.0 + (c.width)(c.latin, &tag, 17.0, true) };
            let plate_w = (13.0 + name_w + if tag.is_empty() { 0.0 } else { 7.0 + tag_w } + 13.0).ceil();
            let cap_w = if it.out.is_empty() { 0.0 } else { 13.0 + (c.width)(c.face, &it.out, 17.0, false) };
            Col { w: plate_w.max(cap_w.ceil()), plate_w, name, tag, tag_w, cap_w }
        })
        .collect();
    let any_cap = items.iter().any(|it| !it.out.is_empty());
    let strip_w = 20.0 + cols.iter().map(|k| k.w).sum::<f64>() + GAP * (cols.len().max(1) - 1) as f64;
    let strip_h = 9.0 + PH + if any_cap { 5.0 + 19.0 } else { 0.0 } + 8.0;
    let x0 = (c.vw - RIGHT - strip_w).round();
    let mut out = vec![shape(x0, TOP, "0A0A0E", 0x5C, "", &rrect(0.0, 0.0, strip_w, strip_h, 10.0, false))];
    let mut x = x0 + 10.0;
    for (it, k) in items.iter().zip(&cols) {
        let px = x + (k.w - k.plate_w) / 2.0;
        let py = TOP + 9.0;
        out.push(shape(px, py, "FFFFFF", 0x14, "", &frame(k.plate_w, PH, 6.0, 2.0)));
        out.push(text(4, px + 13.0, py + PH / 2.0 + 1.0, c.latin, 25.0, true, "FFFFFF", &format!("\\fsp{SP}"), &k.name));
        if !k.tag.is_empty() {
            let tx = px + k.plate_w - 13.0 - k.tag_w;
            out.push(shape(tx, py + 8.0, "FFFFFF", 0, "", &rrect(0.0, 0.0, k.tag_w, 20.0, 3.0, false)));
            out.push(text(5, tx + k.tag_w / 2.0, py + 18.5, c.latin, 17.0, true, "121317", "", &k.tag));
        }
        if !it.out.is_empty() {
            let cx = x + (k.w - k.cap_w) / 2.0;
            let cy = py + PH + 5.0 + 9.5;
            out.push(shape(0.0, 0.0, if it.ok { OK } else { WARN }, 0, "", &circle(cx + 3.5, cy, 3.5)));
            out.push(text(4, cx + 13.0, cy, c.face, 17.0, false, "FFFFFF", "", &it.out));
        }
        x += k.w + GAP;
    }
    (out, strip_w)
}

/// 斜角貼紙：白色粗框＋硬陰影的平行四邊形，黃色小標籤寫實際輸出
fn sticker(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const H: f64 = 42.0;
    const SK: f64 = 9.0;
    let any_out = items.iter().any(|it| !it.out.is_empty());
    let pitch = if any_out { H + 26.0 } else { H + 14.0 };
    let mut out = Vec::new();
    let mut block: f64 = 0.0;
    for (n, it) in items.iter().enumerate() {
        let fill = match it.cat {
            Cat::Hdr => "E4457F",
            Cat::Surround => "1E8FD0",
            Cat::Plain => "6A5FA8",
        };
        let w = (20.0 + 16.0 + 8.0 + duo_w(c, c.face, &it.name, 25.0, true, &it.detail, 20.0, true) + 20.0 + SK).ceil();
        // 右邊多留陰影和白框的位置
        let x = (c.vw - RIGHT - w - 5.0).round();
        let y = TOP + 3.0 + n as f64 * pitch;
        block = block.max(w + 8.0);
        out.push(shape(x, y, fill, 0, "\\bord3\\3c&HFFFFFF&\\shad5\\4c&H541A3A&\\4a&H80&", &para(w, H, SK)));
        let left = x + SK / 2.0 + 20.0;
        if it.video {
            icon_star(&mut out, left + 8.0, y + H / 2.0, 8.5, "FFFFFF");
        } else {
            icon_note(&mut out, left + 8.0, y + H / 2.0, 17.0, "FFFFFF");
        }
        out.push(duo(4, left + 24.0, y + H / 2.0, c.face, &it.name, 25.0, true, "FFFFFF", &it.detail, 20.0, true, "FFF2F7"));
        if !it.out.is_empty() {
            let tw = (10.0 + (c.width)(c.face, &it.out, 17.0, true) + 10.0 + 5.0).ceil();
            let (tx, ty) = (x + w - 16.0 - tw, y + H - 10.0);
            out.push(shape(tx, ty, "FFE066", 0, "\\bord2\\3c&HFFFFFF&\\shad3\\4c&H541A3A&\\4a&H8C&", &para(tw, 24.0, 5.0)));
            out.push(text(5, tx + tw / 2.0, ty + 12.5, c.face, 17.0, true, "4A2A10", "", &it.out));
        }
    }
    (out, block)
}

/// 泡泡標籤：白底圓角加粉彩色框，圓形小圖示，輸出方式放在小色塊裡
fn bubble(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const H: f64 = 44.0;
    let mut out = Vec::new();
    let mut block: f64 = 0.0;
    for (n, it) in items.iter().enumerate() {
        let (edge, chip_bg, chip_fg) = match (it.cat, it.video) {
            (Cat::Plain, _) => ("B9B0D6", "ECE8F7", "5B4E86"),
            (_, true) => ("FF8FBA", "FFE3EF", "A8336C"),
            (_, false) => ("5CCDB6", "DDF7F1", "1B7565"),
        };
        let src_w = duo_w(c, c.face, &it.name, 24.0, true, &it.detail, 19.0, false);
        let chip_tw = if it.out.is_empty() { 0.0 } else { (c.width)(c.face, &it.out, 17.0, true) };
        let chip_w = if it.out.is_empty() { 0.0 } else { 11.0 + chip_tw + 20.0 };
        let w = (8.0 + 30.0 + 9.0 + src_w + chip_w + 17.0).ceil();
        let x = (c.vw - RIGHT - w).round();
        let y = TOP + n as f64 * (H + 11.0);
        block = block.max(w);
        // 白框畫在形狀外面，所以形狀往內縮 3
        let edge_tags = format!("\\bord3\\3c&H{}&\\xshad0\\yshad3\\4c&H6E3C78&\\4a&HB8&", bgr(edge));
        out.push(shape(x + 3.0, y + 3.0, "FFFFFF", 0, &edge_tags, &rrect(0.0, 0.0, w - 6.0, H - 6.0, (H - 6.0) / 2.0, false)));
        let (icx, icy) = (x + 8.0 + 15.0, y + H / 2.0);
        out.push(shape(0.0, 0.0, edge, 0, "", &circle(icx, icy, 15.0)));
        if it.video {
            icon_star(&mut out, icx, icy, 8.0, "FFFFFF");
        } else {
            icon_note(&mut out, icx, icy, 16.0, "FFFFFF");
        }
        out.push(duo(4, x + 8.0 + 30.0 + 9.0, y + H / 2.0, c.face, &it.name, 24.0, true, "45305C", &it.detail, 19.0, false, "6B5A82"));
        if !it.out.is_empty() {
            let cw = chip_tw + 20.0;
            let cx = x + w - 14.0 - cw;
            out.push(shape(cx, y + 10.0, chip_bg, 0, "", &rrect(0.0, 0.0, cw, 24.0, 12.0, false)));
            out.push(text(5, cx + cw / 2.0, y + H / 2.0 + 0.5, c.face, 17.0, true, chip_fg, "", &it.out));
        }
    }
    (out, block)
}

/// 來源 → 實際輸出：一張卡，左邊是影片本身的規格，箭頭右邊是這台電腦實際的輸出
fn chain(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const ROW: f64 = 30.0;
    const RGAP: f64 = 10.0;
    let outs: Vec<String> = items
        .iter()
        .map(|it| {
            if it.video {
                if it.out.is_empty() { c.as_is.to_string() } else { it.out.clone() }
            } else if it.out.is_empty() {
                String::new()
            } else if it.passthrough {
                c.pass_long.to_string()
            } else {
                c.decode_long.to_string()
            }
        })
        .collect();
    // 來源欄後面接箭頭，寬度多抓一點，字寬量得稍微不準也不會壓到箭頭
    let c2 = items.iter().map(|it| duo_w(c, c.face, &it.name, 24.0, true, &it.detail, 19.0, false)).fold(0.0, f64::max) * 1.04 + 2.0;
    let c4 = outs.iter().map(|o| (c.width)(c.face, o, 20.0, true)).fold(0.0, f64::max);
    let has_out = c4 > 0.0;
    let w = (18.0 + 18.0 + 12.0 + c2 + if has_out { 12.0 + 26.0 + 12.0 + c4 } else { 0.0 } + 18.0).ceil();
    let h = 13.0 + items.len() as f64 * ROW + (items.len().max(1) - 1) as f64 * RGAP + 13.0;
    let x = (c.vw - RIGHT - w).round();
    let mut out = vec![shape(x, TOP, "101115", 0x2E, "", &rrect(0.0, 0.0, w, h, 14.0, false)), shape(x, TOP, "FFFFFF", 0xD6, "", &frame(w, h, 14.0, 1.0))];
    for (n, (it, o)) in items.iter().zip(&outs).enumerate() {
        let cy = TOP + 13.0 + n as f64 * (ROW + RGAP) + ROW / 2.0;
        if it.video {
            icon_video(&mut out, x + 18.0 + 9.0, cy, "C9CBD1");
        } else {
            icon_audio(&mut out, x + 18.0 + 9.0, cy, "C9CBD1");
        }
        let sx = x + 18.0 + 18.0 + 12.0;
        out.push(duo(4, sx, cy, c.face, &it.name, 24.0, true, "FFFFFF", &it.detail, 19.0, false, "D0D2D8"));
        if !o.is_empty() {
            let col = if it.ok { OK } else { WARN };
            let ax = sx + c2 + 12.0;
            icon_arrow(&mut out, ax, cy, col);
            out.push(text(4, ax + 26.0 + 12.0, cy, c.face, 20.0, true, col, "", o));
        }
    }
    (out, w)
}

/// 片頭字卡：不畫底框，一條強調色直線加上加寬字距的字；字後面墊一塊柔和的暗影
fn title(items: &[Item], c: &Ctx) -> (Vec<String>, f64) {
    const MAIN: f64 = 31.0;
    const SMALL: f64 = 17.0;
    const SP: f64 = 4.6;
    const SP2: f64 = 1.3;
    struct Row {
        main: String,
        small: String,
        h: f64,
    }
    let rows: Vec<Row> = items
        .iter()
        .map(|it| {
            let d = if it.detail.is_ascii() { it.detail.to_uppercase() } else { it.detail.clone() };
            let small = join(&d, &it.out);
            Row { main: it.name.to_uppercase(), h: 35.0 + if small.is_empty() { 0.0 } else { 21.0 }, small }
        })
        .collect();
    let text_w = rows
        .iter()
        .map(|r| {
            let a = (c.width)(c.latin, &r.main, MAIN, true) + r.main.chars().count() as f64 * SP;
            let b = (c.width)(c.face, &r.small, SMALL, false) + r.small.chars().count() as f64 * SP2;
            a.max(b)
        })
        .fold(0.0, f64::max);
    let total_h = rows.iter().map(|r| r.h).sum::<f64>() + 10.0 * (rows.len().max(1) - 1) as f64;
    let bar_x = c.vw - RIGHT - 4.0;
    let tx = bar_x - 14.0;
    let w = text_w + 18.0;
    // 柔和的暗影：亮的畫面上字才看得清楚
    let mut out = vec![shape(
        tx - text_w - 70.0,
        TOP - 34.0,
        "000000",
        0x78,
        "\\blur26",
        &rrect(0.0, 0.0, text_w + 70.0 + 18.0 + RIGHT + 30.0, total_h + 76.0, 44.0, false),
    )];
    out.push(shape(bar_x, TOP, c.accent, 0, "\\shad1\\4c&H000000&\\4a&H90&", &rrect(0.0, 0.0, 4.0, total_h, 2.0, false)));
    let halo = "\\bord1.2\\3c&H000000&\\3a&H58&\\blur1.2";
    let mut y = TOP;
    for r in &rows {
        out.push(text(6, tx, y + 17.0, c.latin, MAIN, true, "FFFFFF", &format!("{halo}\\fsp{SP}"), &r.main));
        if !r.small.is_empty() {
            out.push(text(6, tx, y + 35.0 + 9.0, c.face, SMALL, false, "ECECF0", &format!("{halo}\\fsp{SP2}"), &r.small));
        }
        y += r.h + 10.0;
    }
    (out, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn est(_: &str, t: &str, fs: f64, _: bool) -> f64 {
        crate::badge::text_width(t, fs)
    }

    fn ctx(w: &dyn Fn(&str, &str, f64, bool) -> f64) -> Ctx<'_> {
        Ctx { vw: 1280.0, face: "", latin: "", accent: "F5A93B", width: w, as_is: "原樣顯示", pass_long: "原碼直通給擴大機", decode_long: "電腦解碼後輸出" }
    }

    fn sample() -> Vec<Item> {
        vec![
            Item { video: true, name: "Dolby Vision".into(), detail: "Profile 8".into(), out: "HDR 輸出".into(), cat: Cat::Hdr, ok: true, passthrough: false },
            Item { video: false, name: "Dolby Atmos · TrueHD".into(), detail: "7.1".into(), out: "原碼直通".into(), cat: Cat::Surround, ok: true, passthrough: true },
        ]
    }

    #[test]
    fn theme_defaults() {
        assert_eq!(auto_for("acg", true), "sticker");
        assert_eq!(auto_for("acg_light", true), "sticker");
        assert_eq!(auto_for("kohaku", true), "sticker");
        assert_eq!(auto_for("kohaku_light", true), "sticker");
        assert_eq!(auto_for("amber", false), "title");
        assert_eq!(auto_for("amber_light", false), "title");
        assert_eq!(auto_for("pink_light", false), "bubble");
        assert_eq!(auto_for("purple", false), "bubble");
        assert_eq!(auto_for("apple_dark", false), "plate");
        assert_eq!(auto_for("iina_light", false), "plate");
        assert_eq!(auto_for("dark", false), "pill");
        assert_eq!(auto_for("bilibili", false), "pill");
        // 自訂主題：磨砂的當 ACG 系，其餘用雙色膠囊
        assert_eq!(auto_for("file:my", true), "sticker");
        assert_eq!(auto_for("file:my", false), "pill");
    }

    /// 每種樣式都畫得出來、大括號成對、不會超出畫面右邊，而且寬度合理
    #[test]
    fn every_style_renders() {
        let w = est;
        let c = ctx(&w);
        for s in STYLES.iter().filter(|s| !["auto", "classic"].contains(s)) {
            let (ass, bw) = render(s, &sample(), &c);
            assert!(!ass.is_empty(), "{s}");
            assert_eq!(ass.matches('{').count(), ass.matches('}').count(), "{s}");
            assert!(bw > 150.0 && bw < 900.0, "{s}: {bw}");
            assert!(ass.contains("Dolby") || ass.contains("DOLBY"), "{s}");
            for line in ass.lines() {
                assert!(line.starts_with("{\\an"), "{s}: {line}");
            }
        }
    }

    #[test]
    fn text_is_escaped() {
        let w = est;
        let c = ctx(&w);
        let mut it = sample();
        it[0].name = "A{\\b1}B".into();
        for s in ["pill", "sticker", "bubble", "chain"] {
            let (ass, _) = render(s, &it, &c);
            assert!(ass.contains("A｛＼b1｝B"), "{s}");
        }
    }

    #[test]
    fn chain_wording() {
        let w = est;
        let c = ctx(&w);
        let mut it = sample();
        let (ass, _) = render("chain", &it, &c);
        assert!(ass.contains("HDR 輸出") && ass.contains("原碼直通給擴大機"));
        // SDR 沒有輸出說明：寫「原樣顯示」；解碼的聲音寫「電腦解碼後輸出」
        it[0] = Item { video: true, name: "SDR".into(), detail: String::new(), out: String::new(), cat: Cat::Plain, ok: true, passthrough: false };
        it[1] = Item { video: false, name: "AAC".into(), detail: "2.0".into(), out: "電腦解碼".into(), cat: Cat::Plain, ok: true, passthrough: false };
        let (ass, _) = render("chain", &it, &c);
        assert!(ass.contains("原樣顯示") && ass.contains("電腦解碼後輸出"));
    }

    #[test]
    fn short_details() {
        assert_eq!(short_detail("Profile 8"), "P8");
        assert_eq!(short_detail("7.1"), "7.1");
        assert_eq!(short_detail(""), "");
    }

    #[test]
    fn colors_are_bgr() {
        assert_eq!(bgr("F5A93B"), "3BA9F5");
        assert_eq!(bgr("oops"), "FFFFFF");
    }
}
