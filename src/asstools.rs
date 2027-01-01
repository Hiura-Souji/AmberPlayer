//! 字幕檔處理：讀寫（UTF-8／UTF-16／Big5／GBK／Shift-JIS）、ASS 用到的字型與文字、時間平移、FPS 轉換、合併。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

// ───────────── 編碼 ─────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Enc {
    Utf8Bom,
    Utf8,
    Utf16Le,
    /// ANSI 字碼頁（950＝Big5、936＝GBK、932＝Shift-JIS）
    Cp(u32),
}

fn mb_to_wide(cp: u32, data: &[u8], strict: bool) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, MB_ERR_INVALID_CHARS};
    if data.is_empty() {
        return Some(String::new());
    }
    let flags = if strict { MB_ERR_INVALID_CHARS } else { 0 };
    unsafe {
        let n = MultiByteToWideChar(cp, flags, data.as_ptr(), data.len() as i32, std::ptr::null_mut(), 0);
        if n <= 0 {
            return None;
        }
        let mut buf = vec![0u16; n as usize];
        MultiByteToWideChar(cp, flags, data.as_ptr(), data.len() as i32, buf.as_mut_ptr(), n);
        Some(String::from_utf16_lossy(&buf))
    }
}

/// 照系統的文字編碼（ANSI 字碼頁）解碼；有解不出來的位元組就回傳 None
pub fn decode_ansi(data: &[u8]) -> Option<String> {
    mb_to_wide(0, data, true)
}

fn wide_to_mb(cp: u32, s: &str) -> Vec<u8> {
    use windows_sys::Win32::Globalization::WideCharToMultiByte;
    let w: Vec<u16> = s.encode_utf16().collect();
    if w.is_empty() {
        return Vec::new();
    }
    unsafe {
        let n = WideCharToMultiByte(cp, 0, w.as_ptr(), w.len() as i32, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null_mut());
        let mut buf = vec![0u8; n.max(0) as usize];
        WideCharToMultiByte(cp, 0, w.as_ptr(), w.len() as i32, buf.as_mut_ptr(), n, std::ptr::null(), std::ptr::null_mut());
        buf
    }
}

pub fn decode(data: &[u8]) -> (String, Enc) {
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(&data[3..]).to_string(), Enc::Utf8Bom);
    }
    if data.starts_with(&[0xFF, 0xFE]) {
        let u: Vec<u16> = data[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return (String::from_utf16_lossy(&u), Enc::Utf16Le);
    }
    if let Ok(s) = std::str::from_utf8(data) {
        return (s.to_string(), Enc::Utf8);
    }
    // ANSI：Big5、GBK、Shift-JIS 都試，取最像的
    let big5 = mb_to_wide(950, data, true);
    let gbk = mb_to_wide(936, data, true);
    let sjis = mb_to_wide(932, data, true);
    match pick_ansi(big5.as_deref(), gbk.as_deref(), sjis.as_deref()) {
        Some(950) => (big5.unwrap_or_default(), Enc::Cp(950)),
        Some(936) => (gbk.unwrap_or_default(), Enc::Cp(936)),
        Some(932) => (sjis.unwrap_or_default(), Enc::Cp(932)),
        _ => (mb_to_wide(950, data, false).unwrap_or_default(), Enc::Cp(950)),
    }
}

/// 同一份位元組用三種字碼頁解出來的文字（解不出來的是 None），判斷哪一種才對；回傳字碼頁。
/// 日文一定有假名，中文字誤當成 Shift-JIS 則會變成一堆半形片假名，所以假名夠多、又比中文常用字多才算日文
fn pick_ansi(big5: Option<&str>, gbk: Option<&str>, sjis: Option<&str>) -> Option<u32> {
    // 常用字比例高的較可能正確
    let common = |s: &str| s.chars().filter(|c| "的一是不了人我在有他這个们來來說说時时們會会".contains(*c)).count();
    let kana = |s: &str| s.chars().filter(|c| matches!(*c, '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}')).count();
    let half = |s: &str| s.chars().filter(|c| matches!(*c, '\u{FF61}'..='\u{FF9F}')).count();
    let (b, g) = (big5.map(common), gbk.map(common));
    if let Some(j) = sjis {
        let k = kana(j);
        if k > 0 && k > half(j) && k > b.unwrap_or(0).max(g.unwrap_or(0)) {
            return Some(932);
        }
    }
    match (b, g) {
        (Some(_), None) => Some(950),
        (None, Some(_)) => Some(936),
        // 兩種都合法時，常用字多的較可能正確
        (Some(b), Some(g)) => Some(if g > b { 936 } else { 950 }),
        // Big5、GBK 都解不出來，只有 Shift-JIS 可以
        (None, None) => sjis.map(|_| 932),
    }
}

pub fn encode(s: &str, enc: Enc) -> Vec<u8> {
    match enc {
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], s.as_bytes()].concat(),
        Enc::Utf8 => s.as_bytes().to_vec(),
        Enc::Utf16Le => {
            let mut v = vec![0xFF, 0xFE];
            for u in s.encode_utf16() {
                v.extend_from_slice(&u.to_le_bytes());
            }
            v
        }
        Enc::Cp(cp) => wide_to_mb(cp, s),
    }
}

pub fn read(path: &Path) -> Result<(String, Enc), String> {
    let d = std::fs::read(path).map_err(|e| format!("{}：{e}", path.display()))?;
    Ok(decode(&d))
}

fn kind(path: &Path) -> &'static str {
    match path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
        Some("srt") => "srt",
        Some("ass") | Some("ssa") => "ass",
        _ => "",
    }
}

// ───────────── ASS 用到的字型 ─────────────

#[derive(Default, Debug)]
pub struct FontUse {
    /// 字型名稱（去掉 @）→ 用到的字
    pub fonts: BTreeMap<String, String>,
    /// 內嵌在 [Fonts] 區段的字型檔名
    pub embedded: Vec<String>,
    /// 用直排（@字型名）的字型
    pub vertical: Vec<String>,
    /// 樣式的（字型, Encoding）
    pub encodings: Vec<(String, i64)>,
    /// 字型子集：（子集名稱, 原字型名）
    pub subsets: Vec<(String, String)>,
}

fn field_index(format: &str, name: &str) -> Option<usize> {
    format.split(',').position(|f| f.trim().eq_ignore_ascii_case(name))
}

/// 解析 .ass／.ssa 用到哪些字型、每個字型用到哪些字
pub fn fonts_used(text: &str) -> FontUse {
    let mut out = FontUse::default();
    let mut section = String::new();
    let mut style_fmt = String::new();
    let mut ev_fmt = String::new();
    let mut styles: Vec<(String, String)> = Vec::new();
    let add = |out: &mut FontUse, font: &str, s: &str| {
        if font.trim().starts_with('@') {
            let v = font.trim().trim_start_matches('@').to_string();
            if !out.vertical.contains(&v) {
                out.vertical.push(v);
            }
        }
        let f = font.trim().trim_start_matches('@').to_string();
        if f.is_empty() {
            return;
        }
        let e = out.fonts.entry(f).or_default();
        for c in s.chars() {
            if !c.is_whitespace() && !e.contains(c) {
                e.push(c);
            }
        }
    };
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            section = l.to_ascii_lowercase();
            continue;
        }
        // 字型子集工具留下的註解：; Font Subset: ABCDEFGH - 原字型名
        if let Some(r) = l.strip_prefix("; Font Subset:") {
            if let Some((a, b)) = r.split_once(" - ") {
                out.subsets.push((a.trim().to_string(), b.trim().to_string()));
            }
            continue;
        }
        if section == "[fonts]" {
            if let Some(n) = l.strip_prefix("fontname:") {
                out.embedded.push(n.trim().to_string());
            }
            continue;
        }
        let Some((key, val)) = l.split_once(':') else { continue };
        let key = key.trim().to_ascii_lowercase();
        if section.contains("styles") {
            if key == "format" {
                style_fmt = val.to_string();
            } else if key == "style" {
                let fi = field_index(&style_fmt, "Fontname").unwrap_or(1);
                let parts: Vec<&str> = val.splitn(fi + 2, ',').collect();
                if parts.len() > fi {
                    styles.push((parts[0].trim().to_string(), parts[fi].trim().to_string()));
                    if let Some(ei) = field_index(&style_fmt, "Encoding") {
                        let all: Vec<&str> = val.split(',').collect();
                        if let Some(e) = all.get(ei).and_then(|x| x.trim().parse::<i64>().ok()) {
                            out.encodings.push((parts[fi].trim().trim_start_matches('@').to_string(), e));
                        }
                    }
                    if parts[fi].trim().starts_with('@') {
                        let v = parts[fi].trim().trim_start_matches('@').to_string();
                        if !out.vertical.contains(&v) {
                            out.vertical.push(v);
                        }
                    }
                }
            }
        } else if section == "[events]" {
            if key == "format" {
                ev_fmt = val.to_string();
            } else if key == "dialogue" {
                let n = ev_fmt.split(',').count().max(10);
                let parts: Vec<&str> = val.splitn(n, ',').collect();
                let si = field_index(&ev_fmt, "Style").unwrap_or(3);
                let ti = n - 1;
                let style = parts.get(si).map(|s| s.trim().trim_start_matches('*')).unwrap_or("Default");
                let base = styles.iter().find(|(n, _)| n.eq_ignore_ascii_case(style)).or_else(|| styles.iter().find(|(n, _)| n.eq_ignore_ascii_case("Default"))).map(|(_, f)| f.clone()).unwrap_or_default();
                let Some(t) = parts.get(ti) else { continue };
                let mut font = base.clone();
                let mut rest = *t;
                while !rest.is_empty() {
                    if let Some(i) = rest.find('{') {
                        add(&mut out, &font, &clean(&rest[..i]));
                        let end = rest[i..].find('}').map(|j| i + j).unwrap_or(rest.len() - 1);
                        let tags = &rest[i + 1..end.max(i + 1)];
                        for tag in tags.split('\\').skip(1) {
                            if let Some(f) = tag.strip_prefix("fn") {
                                font = if f.trim().is_empty() { base.clone() } else { f.trim().to_string() };
                            } else if let Some(r) = tag.strip_prefix('r') {
                                let r = r.trim();
                                font = if r.is_empty() { base.clone() } else { styles.iter().find(|(n, _)| n == r).map(|(_, f)| f.clone()).unwrap_or(base.clone()) };
                            }
                        }
                        rest = if end < rest.len() { &rest[end + 1..] } else { "" };
                    } else {
                        add(&mut out, &font, &clean(rest));
                        break;
                    }
                }
            }
        }
    }
    // 樣式定義了但沒有對白用到的字型也記一下（沒有字）
    for (_, f) in styles {
        out.fonts.entry(f.trim_start_matches('@').to_string()).or_default();
    }
    out
}

fn clean(s: &str) -> String {
    s.replace("\\N", "").replace("\\n", "").replace("\\h", " ")
}

// ───────────── 時間 ─────────────

/// 解析 h:mm:ss.cc、hh:mm:ss,mmm、mm:ss → 毫秒；沒有冒號的數字視為毫秒
pub fn parse_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    let neg = s.starts_with('-');
    let s = s.trim_start_matches(['-', '+']);
    if !s.contains(':') {
        let v = s.replace(',', ".").parse::<f64>().ok()?.round() as i64;
        return Some(if neg { -v } else { v });
    }
    let parts: Vec<&str> = s.split(':').collect();
    let mut ms = 0f64;
    for (i, p) in parts.iter().enumerate() {
        let v: f64 = p.replace(',', ".").parse().ok()?;
        ms = if i == 0 { v } else { ms * 60.0 + v };
    }
    let v = (ms * 1000.0).round() as i64;
    Some(if neg { -v } else { v })
}

fn fmt_ass(ms: i64) -> String {
    let ms = ms.max(0);
    let cs = (ms + 5) / 10;
    format!("{}:{:02}:{:02}.{:02}", cs / 360000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

fn fmt_srt(ms: i64) -> String {
    let ms = ms.max(0);
    format!("{:02}:{:02}:{:02},{:03}", ms / 3600000, ms / 60000 % 60, ms / 1000 % 60, ms % 1000)
}

/// 常見 FPS 換成精確值（23.976 → 24000/1001）
pub fn exact_fps(v: f64) -> f64 {
    for base in [24.0, 30.0, 60.0, 48.0, 120.0] {
        let ntsc = base * 1000.0 / 1001.0;
        if (v - ntsc).abs() < 0.006 {
            return ntsc;
        }
    }
    v
}

/// 每個時間要怎麼變：after 之後的時間 t → t*scale + shift
#[derive(Clone, Copy)]
pub struct Xform {
    pub shift: i64,
    pub scale: f64,
    pub after: i64,
}

impl Xform {
    fn apply(&self, t: i64) -> i64 {
        if t < self.after {
            t
        } else {
            (t as f64 * self.scale).round() as i64 + self.shift
        }
    }
}

/// 轉換一行 Dialogue／Comment 的時間；不是事件行回傳 None
fn xform_event(t: &str, ev_fmt: &str, x: Xform) -> Option<String> {
    let (kind, v) = t.split_once(':').filter(|(k, _)| matches!(k.trim(), "Dialogue" | "Comment"))?;
    let si = field_index(ev_fmt, "Start").unwrap_or(1);
    let ei = field_index(ev_fmt, "End").unwrap_or(2);
    let n = ev_fmt.split(',').count().max(10);
    let mut parts: Vec<String> = v.splitn(n, ',').map(|s| s.to_string()).collect();
    let (s, e) = (parts.get(si).and_then(|s| parse_ms(s))?, parts.get(ei).and_then(|s| parse_ms(s))?);
    parts[si] = fmt_ass(x.apply(s));
    parts[ei] = fmt_ass(x.apply(e));
    let lead = if v.starts_with(' ') { " " } else { "" };
    Some(format!("{kind}:{lead}{}", parts.join(",").trim_start()))
}

/// 對整個字幕檔套用時間轉換
pub fn transform(text: &str, k: &str, x: Xform) -> String {
    let mut out = String::with_capacity(text.len());
    let mut ev_fmt = String::new();
    let mut in_events = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let eol = &line[body.len()..];
        if k == "srt" {
            if let Some((a, b)) = body.split_once("-->") {
                if let (Some(s), Some(e)) = (parse_ms(a), parse_ms(b.split_whitespace().next().unwrap_or(""))) {
                    let tail: String = b.trim_start().split_once(' ').map(|(_, r)| format!(" {r}")).unwrap_or_default();
                    out.push_str(&format!("{} --> {}{tail}{eol}", fmt_srt(x.apply(s)), fmt_srt(x.apply(e))));
                    continue;
                }
            }
            out.push_str(line);
            continue;
        }
        let t = body.trim_start();
        if t.starts_with('[') {
            in_events = t.eq_ignore_ascii_case("[events]");
        }
        if in_events {
            if let Some(v) = t.strip_prefix("Format:") {
                ev_fmt = v.to_string();
            } else if let Some(nl) = xform_event(t, &ev_fmt, x) {
                out.push_str(&nl);
                out.push_str(eol);
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

fn tag_name(path: &Path, tag: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut p = path.with_file_name(format!("{stem}.{tag}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = path.with_file_name(format!("{stem}.{tag} ({i}).{ext}"));
        i += 1;
    }
    p
}

/// 調整一個字幕檔，存成新檔（原檔不動），回傳新檔路徑
pub fn adjust_file(path: &Path, x: Xform, tag: &str) -> Result<PathBuf, String> {
    let k = kind(path);
    if k.is_empty() {
        return Err(format!("{}：只支援 .ass／.ssa／.srt", path.display()));
    }
    let (text, enc) = read(path)?;
    let out = transform(&text, k, x);
    let dst = tag_name(path, tag);
    std::fs::write(&dst, encode(&out, enc)).map_err(|e| e.to_string())?;
    Ok(dst)
}

/// 依 alass 區塊調整一個字幕檔
pub fn adjust_file_blocks(path: &Path, blocks: &[(usize, i64)]) -> Result<PathBuf, String> {
    let k = kind(path);
    if k.is_empty() {
        return Err(format!("{}：只支援 .ass／.ssa／.srt", path.display()));
    }
    let (text, enc) = read(path)?;
    let out = transform_blocks(&text, k, blocks);
    let dst = tag_name(path, "alass");
    std::fs::write(&dst, encode(&out, enc)).map_err(|e| e.to_string())?;
    Ok(dst)
}

/// 移除字型子集，另存「原檔名.NoSubset.ass」
pub fn remove_subsets_file(path: &Path) -> Result<Option<PathBuf>, String> {
    let (text, enc) = read(path)?;
    let Some(out) = remove_subsets(&text) else { return Ok(None) };
    let dst = tag_name(path, "NoSubset");
    std::fs::write(&dst, encode(&out, enc)).map_err(|e| e.to_string())?;
    Ok(Some(dst))
}

// ───────────── 合併 ─────────────

/// 依序合併字幕（每個檔案的起始時間 starts[i]，毫秒），同格式才能合併
pub fn merge(files: &[PathBuf], starts: &[i64], dst: &Path) -> Result<(), String> {
    let first = files.first().ok_or("no file")?;
    let k = kind(first);
    if files.iter().any(|f| kind(f) != k) || k.is_empty() {
        return Err("合併的字幕格式必須相同（全部 .ass 或全部 .srt）".into());
    }
    let (_, enc) = read(first)?;
    let x = |i: usize| Xform { shift: starts.get(i).copied().unwrap_or(0), scale: 1.0, after: i64::MIN };
    if k == "srt" {
        let mut out = String::new();
        let mut n = 1;
        for (i, f) in files.iter().enumerate() {
            let (t, _) = read(f)?;
            let t = transform(&t.replace("\r\n", "\n"), "srt", x(i));
            for block in t.split("\n\n").filter(|b| b.contains("-->")) {
                let lines: Vec<&str> = block.trim().lines().collect();
                let start = lines.iter().position(|l| l.contains("-->")).unwrap_or(0);
                out.push_str(&format!("{n}\r\n{}\r\n\r\n", lines[start..].join("\r\n")));
                n += 1;
            }
        }
        return std::fs::write(dst, encode(&out, enc)).map_err(|e| e.to_string());
    }
    // ASS：第一個檔的檔頭與樣式；其他檔的樣式名稱不重複就加入，事件依時間平移
    let (t0, _) = read(first)?;
    let t0 = transform(&t0, "ass", x(0));
    let mut head = String::new();
    let mut events = String::new();
    let mut in_ev = false;
    let mut style_names: Vec<String> = Vec::new();
    for line in t0.lines() {
        let tl = line.trim();
        if tl.starts_with('[') {
            in_ev = tl.eq_ignore_ascii_case("[events]");
        }
        if let Some(v) = tl.strip_prefix("Style:") {
            style_names.push(v.split(',').next().unwrap_or("").trim().to_string());
        }
        if in_ev {
            events.push_str(line);
            events.push_str("\r\n");
        } else {
            head.push_str(line);
            head.push_str("\r\n");
        }
    }
    let mut extra_styles = String::new();
    let (rx0, ry0) = play_res(&t0);
    for (i, f) in files.iter().enumerate().skip(1) {
        let (t, _) = read(f)?;
        // 解析度不同：換算座標、字型大小、邊界（\\blur 不調整）
        let (rx, ry) = play_res(&t);
        let t = if (rx - rx0).abs() > 0.5 || (ry - ry0).abs() > 0.5 { rescale(&t, rx0 / rx, ry0 / ry) } else { t };
        let t = transform(&t, "ass", x(i));
        let mut in_ev = false;
        for line in t.lines() {
            let tl = line.trim();
            if tl.starts_with('[') {
                in_ev = tl.eq_ignore_ascii_case("[events]");
                continue;
            }
            if let Some(v) = tl.strip_prefix("Style:") {
                let name = v.split(',').next().unwrap_or("").trim().to_string();
                if !style_names.contains(&name) {
                    style_names.push(name);
                    extra_styles.push_str(line);
                    extra_styles.push_str("\r\n");
                }
            } else if in_ev && (tl.starts_with("Dialogue:") || tl.starts_with("Comment:")) {
                events.push_str(line);
                events.push_str("\r\n");
            }
        }
    }
    // 新樣式插在第一個檔的最後一個 Style 行後面
    if !extra_styles.is_empty() {
        if let Some(pos) = head.rfind("\nStyle:").and_then(|p| head[p + 1..].find('\n').map(|q| p + 1 + q + 1)) {
            head.insert_str(pos, &extra_styles);
        }
    }
    std::fs::write(dst, encode(&(head + &events), enc)).map_err(|e| e.to_string())
}

// ───────────── 字型子集、錯誤檢查 ─────────────

/// 把字型子集名稱換回原字型名，並移除子集註解；沒有子集回傳 None
pub fn remove_subsets(text: &str) -> Option<String> {
    let subs = fonts_used(text).subsets;
    if subs.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("; Font Subset:") {
            continue;
        }
        let mut l = line.to_string();
        let t = l.trim_start();
        if t.starts_with("Style:") || t.starts_with("Dialogue:") || t.starts_with("Comment:") {
            for (a, b) in &subs {
                // 樣式欄位（,名稱,）與 \fn名稱
                l = l.replace(&format!(",{a},"), &format!(",{b},")).replace(&format!(",@{a},"), &format!(",@{b},"));
                l = l.replace(&format!("\\fn{a}"), &format!("\\fn{b}")).replace(&format!("\\fn@{a}"), &format!("\\fn@{b}"));
            }
        }
        out.push_str(&l);
    }
    Some(out)
}

/// 常見的字幕錯誤（類似 ListAssFonts 的 Error.txt）
pub fn lint(text: &str) -> Vec<String> {
    let mut errs = Vec::new();
    let mut section = String::new();
    let mut ev_fmt = String::new();
    let mut styles: Vec<String> = Vec::new();
    for (no, line) in text.lines().enumerate() {
        let l = line.trim();
        if l.starts_with('[') && l.ends_with(']') {
            section = l.to_ascii_lowercase();
            continue;
        }
        if section.contains("styles") {
            if let Some(v) = l.strip_prefix("Style:") {
                styles.push(v.split(',').next().unwrap_or("").trim().to_string());
            }
            continue;
        }
        if section != "[events]" {
            continue;
        }
        if let Some(v) = l.strip_prefix("Format:") {
            ev_fmt = v.to_string();
            continue;
        }
        let Some(v) = l.strip_prefix("Dialogue:") else { continue };
        let n = ev_fmt.split(',').count().max(10);
        let parts: Vec<&str> = v.splitn(n, ',').collect();
        let ln = no + 1;
        if parts.len() < n {
            errs.push(format!("{ln}: illegal line（欄位不足）"));
            continue;
        }
        let (si, ei, sti) = (field_index(&ev_fmt, "Start").unwrap_or(1), field_index(&ev_fmt, "End").unwrap_or(2), field_index(&ev_fmt, "Style").unwrap_or(3));
        match (parse_ms(parts[si]), parse_ms(parts[ei])) {
            (Some(a), Some(b)) if b < a => errs.push(format!("{ln}: illegal Start/End time（結束早於開始）")),
            (None, _) | (_, None) => errs.push(format!("{ln}: illegal Start/End time")),
            _ => {}
        }
        let st = parts[sti].trim().trim_start_matches('*');
        if !styles.is_empty() && !styles.iter().any(|s| s.eq_ignore_ascii_case(st)) {
            errs.push(format!("{ln}: style \"{st}\" undefined（樣式未定義）"));
        }
        // 特效標籤裡的全形字元（\fn、\r 後面的名稱除外）
        let text = parts[n - 1];
        let mut rest = text;
        while let Some(i) = rest.find('{') {
            let end = rest[i..].find('}').map(|j| i + j).unwrap_or(rest.len());
            for tag in rest[i + 1..end].split('\\').skip(1) {
                if tag.starts_with("fn") || tag.starts_with('r') || tag.starts_with('p') {
                    continue;
                }
                if tag.chars().any(|c| ('\u{FF00}'..='\u{FFEF}').contains(&c) || ('\u{3000}'..='\u{303F}').contains(&c)) {
                    errs.push(format!("{ln}: full-width chars in override codes（特效標籤含全形字元）：\\{tag}"));
                }
            }
            rest = if end < rest.len() { &rest[end + 1..] } else { "" };
        }
        if text.contains("<i>") || text.contains("<b>") || text.contains("<font") {
            errs.push(format!("{ln}: srt override codes（使用了 SRT 的標籤）"));
        }
    }
    errs
}

// ───────────── alass 時間資訊 ─────────────

/// 解析 alass 的輸出：「shifted block of 1090 subtitles with length 1:26:12.672 by -0:00:09.013」
pub fn alass_blocks(text: &str) -> Vec<(usize, i64)> {
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            let rest = l.split("shifted block of ").nth(1)?;
            let count: usize = rest.split_whitespace().next()?.parse().ok()?;
            let by = rest.rsplit(" by ").next()?.trim();
            Some((count, parse_ms(by)?))
        })
        .collect()
}

/// 字幕裡每一句：（行號, 開始, 結束），毫秒；Comment 不算
pub fn events(text: &str, k: &str) -> Vec<(usize, i64, i64)> {
    let mut out = Vec::new();
    let mut ev_fmt = String::new();
    let mut in_ev = false;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let t = line.trim();
        if k == "srt" {
            if let Some((a, b)) = t.split_once("-->") {
                if let (Some(s), Some(e)) = (parse_ms(a), parse_ms(b.split_whitespace().next().unwrap_or(""))) {
                    out.push((i, s, e));
                }
            }
            continue;
        }
        if t.starts_with('[') {
            in_ev = t.eq_ignore_ascii_case("[events]");
        }
        if in_ev {
            if let Some(v) = t.strip_prefix("Format:") {
                ev_fmt = v.to_string();
            } else if let Some(v) = t.strip_prefix("Dialogue:") {
                let si = field_index(&ev_fmt, "Start").unwrap_or(1);
                let ei = field_index(&ev_fmt, "End").unwrap_or(2);
                let p: Vec<&str> = v.split(',').collect();
                if let (Some(s), Some(e)) = (p.get(si).and_then(|x| parse_ms(x)), p.get(ei).and_then(|x| parse_ms(x))) {
                    out.push((i, s, e));
                }
            }
        }
    }
    out
}

/// 每一行各自平移（行號 → 位移毫秒）
pub fn apply_shifts(text: &str, k: &str, shift_of: &std::collections::HashMap<usize, i64>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fmt = String::new();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let body = line.trim_end_matches(['\r', '\n']);
        let eol = &line[body.len()..];
        if let Some(v) = body.trim_start().strip_prefix("Format:") {
            fmt = v.to_string();
        }
        match shift_of.get(&i) {
            Some(by) if *by != 0 => {
                let x = Xform { shift: *by, scale: 1.0, after: i64::MIN };
                if k == "srt" {
                    out.push_str(&transform(line, "srt", x));
                } else {
                    match xform_event(body.trim_start(), &fmt, x) {
                        Some(nl) => {
                            out.push_str(&nl);
                            out.push_str(eol);
                        }
                        None => out.push_str(line),
                    }
                }
            }
            _ => out.push_str(line),
        }
    }
    out
}

/// 依 alass 的區塊平移：字幕依開始時間排序後，前 N 句用第一個位移，以此類推
pub fn transform_blocks(text: &str, k: &str, blocks: &[(usize, i64)]) -> String {
    let mut starts: Vec<(i64, usize)> = events(text, k).into_iter().map(|(i, s, _)| (s, i)).collect();
    starts.sort();
    let mut shift_of: std::collections::HashMap<usize, i64> = Default::default();
    let mut it = starts.iter();
    for (count, by) in blocks {
        for _ in 0..*count {
            if let Some((_, li)) = it.next() {
                shift_of.insert(*li, *by);
            }
        }
    }
    let last = blocks.last().map(|b| b.1).unwrap_or(0);
    for (_, li) in it {
        shift_of.insert(*li, last);
    }
    apply_shifts(text, k, &shift_of)
}

pub fn kind_of(path: &Path) -> &'static str {
    kind(path)
}

pub fn tagged_path(path: &Path, tag: &str) -> PathBuf {
    tag_name(path, tag)
}

// ───────────── 合併時的解析度縮放 ─────────────

fn play_res(text: &str) -> (f64, f64) {
    let mut x = 0.0;
    let mut y = 0.0;
    for l in text.lines() {
        let t = l.trim();
        if let Some(v) = t.strip_prefix("PlayResX:") {
            x = v.trim().parse().unwrap_or(0.0);
        } else if let Some(v) = t.strip_prefix("PlayResY:") {
            y = v.trim().parse().unwrap_or(0.0);
        }
    }
    // libass 的預設
    match (x > 0.0, y > 0.0) {
        (true, true) => (x, y),
        (true, false) => (x, if x == 1280.0 { 1024.0 } else { x * 3.0 / 4.0 }),
        (false, true) => (if y == 1024.0 { 1280.0 } else { y * 4.0 / 3.0 }, y),
        _ => (384.0, 288.0),
    }
}

fn scale_num(s: &str, k: f64) -> String {
    match s.trim().parse::<f64>() {
        Ok(v) => {
            let r = v * k;
            if (r - r.round()).abs() < 1e-6 {
                format!("{}", r.round() as i64)
            } else {
                format!("{:.2}", r).trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
        Err(_) => s.to_string(),
    }
}

/// 把一個 ASS 的座標、字型大小等換算到另一個解析度
fn rescale(text: &str, sx: f64, sy: f64) -> String {
    let mut out = String::with_capacity(text.len());
    let mut style_fmt = String::new();
    let mut ev_fmt = String::new();
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let eol = &line[body.len()..];
        let t = body.trim_start();
        if let Some(v) = t.strip_prefix("Format:") {
            if v.contains("Fontname") {
                style_fmt = v.to_string();
            } else {
                ev_fmt = v.to_string();
            }
            out.push_str(line);
            continue;
        }
        if let Some(v) = t.strip_prefix("Style:") {
            let mut p: Vec<String> = v.split(',').map(|x| x.to_string()).collect();
            for (name, k) in [("Fontsize", sy), ("Outline", sy), ("Shadow", sy), ("MarginV", sy), ("MarginL", sx), ("MarginR", sx), ("Spacing", sx)] {
                if let Some(i) = field_index(&style_fmt, name) {
                    if let Some(x) = p.get_mut(i) {
                        *x = scale_num(x, k);
                    }
                }
            }
            out.push_str(&format!("Style:{}{eol}", p.join(",")));
            continue;
        }
        if let Some((kind, v)) = t.split_once(':').filter(|(k, _)| matches!(*k, "Dialogue" | "Comment")) {
            let n = ev_fmt.split(',').count().max(10);
            let mut p: Vec<String> = v.splitn(n, ',').map(|x| x.to_string()).collect();
            for (name, k) in [("MarginL", sx), ("MarginR", sx), ("MarginV", sy)] {
                if let Some(i) = field_index(&ev_fmt, name) {
                    if let Some(x) = p.get_mut(i) {
                        if x.trim() != "0" {
                            *x = scale_num(x, k);
                        }
                    }
                }
            }
            if let Some(last) = p.last_mut() {
                *last = rescale_tags(last, sx, sy);
            }
            out.push_str(&format!("{kind}:{}{eol}", p.join(",")));
            continue;
        }
        out.push_str(line);
    }
    out
}

/// 特效標籤裡的座標與大小
fn rescale_tags(text: &str, sx: f64, sy: f64) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let end = rest[i..].find('}').map(|j| i + j).unwrap_or(rest.len() - 1);
        let block = &rest[i + 1..end];
        let mut nb = String::new();
        for (j, tag) in block.split('\\').enumerate() {
            if j == 0 {
                nb.push_str(tag);
                continue;
            }
            nb.push('\\');
            let num_tag = |prefix: &str, k: f64| tag.strip_prefix(prefix).filter(|r| r.trim().parse::<f64>().is_ok()).map(|r| format!("{prefix}{}", scale_num(r, k)));
            let paren = |prefix: &str| -> Option<String> {
                let r = tag.strip_prefix(prefix)?.strip_prefix('(')?;
                let (inner, tail) = r.split_once(')').unwrap_or((r, ""));
                let nums: Vec<&str> = inner.split(',').collect();
                // 繪圖向量（\clip(m ...)）不處理
                if nums.iter().any(|x| x.trim().parse::<f64>().is_err()) {
                    return None;
                }
                let scaled: Vec<String> = nums
                    .iter()
                    .enumerate()
                    .map(|(k, x)| {
                        // \move 的第 5、6 個是時間
                        if prefix == "move" && k >= 4 {
                            x.trim().to_string()
                        } else {
                            scale_num(x, if k % 2 == 0 { sx } else { sy })
                        }
                    })
                    .collect();
                Some(format!("{prefix}({}){tail}", scaled.join(",")))
            };
            let r = paren("pos")
                .or_else(|| paren("move"))
                .or_else(|| paren("org"))
                .or_else(|| paren("clip"))
                .or_else(|| paren("iclip"))
                .or_else(|| num_tag("fs", sy).filter(|_| !tag.starts_with("fsp") && !tag.starts_with("fscx") && !tag.starts_with("fscy")))
                .or_else(|| num_tag("fsp", sx))
                .or_else(|| num_tag("xbord", sx))
                .or_else(|| num_tag("ybord", sy))
                .or_else(|| num_tag("bord", sy))
                .or_else(|| num_tag("xshad", sx))
                .or_else(|| num_tag("yshad", sy))
                .or_else(|| num_tag("shad", sy));
            nb.push_str(&r.unwrap_or_else(|| tag.to_string()));
        }
        out.push('{');
        out.push_str(&nb);
        out.push('}');
        rest = if end < rest.len() { &rest[end + 1..] } else { "" };
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_encodings_are_told_apart() {
        let ja = "[ti:琥珀色のおやすみ]\n[00:11.43]夕暮れの風が窓辺を通り過ぎて\n[00:17.14]猫があくびをひとつ\n";
        let ja_kata = "[00:01.00]ラララ ミュージック スタート\n";
        let tw = "[00:11.43]傍晚的風吹過窗台\n[00:17.14]貓咪打了一個哈欠，我在這裡\n";
        let cn = "[00:11.43]傍晚的风吹过窗台\n[00:17.14]猫咪打了一个哈欠，我在这里\n";
        for (text, cp) in [(ja, 932u32), (ja_kata, 932), (tw, 950), (cn, 936)] {
            let bytes = wide_to_mb(cp, text);
            assert!(!bytes.is_empty() && std::str::from_utf8(&bytes).is_err(), "{text}");
            let (got, enc) = decode(&bytes);
            assert_eq!(enc, Enc::Cp(cp), "{text}");
            assert_eq!(got, text);
            assert_eq!(encode(&got, enc), bytes);
        }
        // UTF-8 的日文不受影響
        assert_eq!(decode(ja.as_bytes()), (ja.to_string(), Enc::Utf8));
    }

    #[test]
    fn shift_jis_needs_real_kana() {
        // 中文誤當成 Shift-JIS 會變成半形片假名：不算日文
        assert_eq!(pick_ansi(Some("我在這裡"), None, Some("ｱｲｳｴｵｶｷｸ")), Some(950));
        assert_eq!(pick_ansi(Some("一二三"), Some("一二三"), Some("漢字だけｱｲｳ")), Some(950));
        // 假名比中文常用字多才算
        assert_eq!(pick_ansi(Some("的的的的"), Some("乱码"), Some("のは")), Some(950));
        assert_eq!(pick_ansi(Some("亂碼"), Some("乱码"), Some("夕暮れの風が")), Some(932));
        // 其他兩種都解不出來
        assert_eq!(pick_ansi(None, None, Some("abc")), Some(932));
        assert_eq!(pick_ansi(None, None, None), None);
        // 原本 Big5／GBK 的判斷不變
        assert_eq!(pick_ansi(Some("x"), Some("这个们"), None), Some(936));
        assert_eq!(pick_ansi(Some("x"), Some("y"), None), Some(950));
    }
}
