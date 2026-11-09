//! 彈幕：B站、巴哈姆特動畫瘋、niconico、YouTube 聊天室重播，以及本機的彈幕檔（B站 XML 等）。
//! 抓到的彈幕轉成 ASS 字幕（捲動用 \move、頂端／底部固定），當成第二字幕顯示，
//! 所以暫停、跳轉、變速都會自動對上；原本的字幕照常顯示在下方。

use crate::app::mpv;
use crate::appcfg;
use crate::json::Json;
use crate::lang::{tr, trf};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

#[derive(Clone)]
pub struct Dm {
    /// 出現時間（秒）
    t: f64,
    /// 1＝捲動、4＝底部、5＝頂端
    mode: u8,
    /// 字級倍率（1.0＝一般）
    size: f32,
    /// RRGGBB
    color: u32,
    text: String,
}

struct State {
    source: String,
    list: Vec<Dm>,
    ass: PathBuf,
    /// 開彈幕前原本的第二字幕（關掉時還原）
    prev_secondary: Option<i64>,
}

static GEN: AtomicU64 = AtomicU64::new(1);
static STATE: Mutex<Option<State>> = Mutex::new(None);

// ───────────── 設定 ─────────────

pub fn on() -> bool {
    appcfg::ext_on("dm_on", true)
}
pub fn auto_on() -> bool {
    appcfg::ext_on("dm_auto", true)
}
fn num(key: &str, def: i32) -> i32 {
    appcfg::ext(key, &def.to_string()).parse().unwrap_or(def)
}
pub fn opacity() -> i32 {
    num("dm_opacity", 80).clamp(10, 100)
}
pub fn size() -> i32 {
    num("dm_size", 100).clamp(50, 200)
}
/// 捲動彈幕橫越畫面的秒數
pub fn speed() -> i32 {
    num("dm_speed", 8).clamp(4, 16)
}
/// 顯示範圍（畫面高度 %）
pub fn area() -> i32 {
    num("dm_area", 50).clamp(10, 100)
}
/// 流暢模式：彈幕顯示時畫面跟螢幕更新率同步（60Hz 螢幕每秒畫 60 次，而不是跟著影片 24 格跳）
pub fn smooth_on() -> bool {
    appcfg::ext_on("dm_smooth", true)
}

/// 開流暢模式前的原設定（video-sync），關掉彈幕時還原
struct Smooth {
    video_sync: String,
    vf: bool,
}
static SMOOTH_SAVED: Mutex<Option<Smooth>> = Mutex::new(None);
const DM_VF: &str = "@amberdm";

/// mpv 的字幕只在「影片換格」時重畫一次：24 格的動畫，彈幕一秒就只動 24 下，怎麼同步螢幕都會頓。
/// 解法：用 fps 濾鏡把影片格「複製」成螢幕更新率（畫面內容不變、不補幀、不糊），
/// 每一格都有自己的時間，彈幕就能每秒重畫 60 次，跟網站一樣順。
fn smooth_apply() {
    let Ok(mut g) = SMOOTH_SAVED.lock() else { return };
    if g.is_some() {
        return;
    }
    let m = mpv();
    let num = |n: &str| m.get_str(n).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let disp = num("display-fps");
    let disp = if disp >= 23.0 { disp.min(120.0) } else { 60.0 };
    let vfps = num("estimated-vf-fps").max(num("container-fps"));
    let video_sync = m.get_str("video-sync").unwrap_or_else(|| "audio".into());
    // 影片本身已經夠高（60 格的片、或已開補幀）就不用複製
    let need_vf = vfps <= 0.0 || vfps < disp * 0.9;
    let mut vf = false;
    if need_vf {
        let f = format!("{DM_VF}:lavfi=[fps=fps={:.3}]", disp);
        vf = m.command(&["vf", "add", &f]).is_ok();
        diag(&format!("彈幕流暢：影片 {vfps:.2} 格 → {disp:.2} 格 {}", if vf { "成功" } else { "失敗" }));
    }
    *g = Some(Smooth { video_sync, vf });
    // 每一格剛好對上螢幕的一次更新，不會忽快忽慢
    let _ = m.set_prop("video-sync", "display-resample");
}

fn diag(msg: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::util::exe_dir().join("diag.log")) {
        use std::io::Write;
        let _ = f.write_all(format!("{msg}\r\n").as_bytes());
    }
}

fn smooth_restore() {
    let saved = SMOOTH_SAVED.lock().ok().and_then(|mut g| g.take());
    if let Some(sm) = saved {
        let m = mpv();
        if sm.vf {
            m.cmd(&["vf", "remove", DM_VF]);
        }
        let _ = m.set_prop("video-sync", &sm.video_sync);
    }
}

pub fn overlap() -> bool {
    appcfg::ext_on("dm_overlap", false)
}
pub fn hide_top() -> bool {
    appcfg::ext_on("dm_hide_top", false)
}
pub fn hide_bottom() -> bool {
    appcfg::ext_on("dm_hide_bottom", false)
}
pub fn hide_color() -> bool {
    appcfg::ext_on("dm_hide_color", false)
}

pub const OPACITIES: &[i32] = &[100, 80, 60, 40, 25];
pub const SIZES: &[i32] = &[70, 85, 100, 120, 150];
pub const SPEEDS: &[i32] = &[12, 10, 8, 6, 5];
pub const AREAS: &[i32] = &[25, 50, 75, 100];

pub fn set_num(key: &str, v: i32) {
    appcfg::set_ext(key, &v.to_string());
    rebuild();
}

pub fn toggle(key: &str, def: bool) {
    let v = !appcfg::ext_on(key, def);
    appcfg::set_ext(key, if v { "1" } else { "0" });
    if key == "dm_on" {
        if v {
            if count() == 0 {
                on_file_loaded_inner(true);
            } else {
                rebuild();
            }
        } else {
            hide();
        }
        mpv().cmd(&["show-text", &tr(if v { "dm.shown" } else { "dm.hidden" }), "1500"]);
    } else if key != "dm_auto" {
        rebuild();
    }
}

pub fn block_file() -> PathBuf {
    crate::util::config_dir().join("danmaku-block.txt")
}

pub fn edit_block() {
    let p = block_file();
    if !p.exists() {
        let _ = std::fs::write(&p, tr("dm.block_template").replace("\\n", "\r\n"));
    }
    crate::util::shell_open("notepad.exe", Some(&format!("\"{}\"", p.display())));
}

fn block_words() -> Vec<String> {
    std::fs::read_to_string(block_file())
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty() && !l.starts_with(';') && !l.starts_with('#'))
        .collect()
}

pub fn count() -> usize {
    STATE.lock().ok().and_then(|g| g.as_ref().map(|s| s.list.len())).unwrap_or(0)
}

pub fn status() -> Option<String> {
    let g = STATE.lock().ok()?;
    let s = g.as_ref()?;
    Some(trf("dm.status", &[&s.list.len().to_string(), &s.source]))
}

// ───────────── 開檔 ─────────────

pub fn on_start_file() {
    GEN.fetch_add(1, Ordering::AcqRel);
    if let Ok(mut g) = STATE.lock() {
        *g = None;
    }
    smooth_restore();
}

pub fn on_file_loaded() {
    on_file_loaded_inner(false);
}

fn on_file_loaded_inner(manual: bool) {
    if !manual && (!on() || !auto_on()) {
        return;
    }
    let path = mpv().get_str("path").unwrap_or_default();
    if path.is_empty() {
        return;
    }
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        let r = if path.contains("://") { fetch_url(&path) } else { find_local(&path) };
        match r {
            Ok(Some((src, list))) if !list.is_empty() => install(gen, src, list),
            Ok(_) => {
                if manual {
                    mpv().cmd(&["show-text", &tr("dm.none"), "3000"]);
                }
            }
            Err(e) => {
                if manual && GEN.load(Ordering::Acquire) == gen {
                    mpv().cmd(&["show-text", &trf("dm.fail", &[&e]), "5000"]);
                }
            }
        }
    });
}

/// 選單「載入彈幕檔…」
pub fn load_file_dialog() {
    let filter = [&tr("dm.files") as &str, "*.xml;*.json;*.ass"];
    let Some(p) = crate::util::open_dialog(crate::app::hmain(), &filter, &tr("dm.load")) else { return };
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || match read_file(Path::new(&p)) {
        Some(list) if !list.is_empty() => {
            let name = Path::new(&p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            install(gen, name, list);
        }
        _ => {
            mpv().cmd(&["show-text", &tr("dm.none"), "3000"]);
        }
    });
}

/// 重新抓取（選單）
pub fn reload() {
    on_file_loaded_inner(true);
}

fn find_local(path: &str) -> Result<Option<(String, Vec<Dm>)>, String> {
    let p = Path::new(path);
    let (Some(dir), Some(stem)) = (p.parent(), p.file_stem()) else { return Ok(None) };
    let stem = stem.to_string_lossy();
    for suffix in [".xml", ".danmaku.xml", ".danmaku.json", ".live_chat.json", ".comments.json"] {
        let f = dir.join(format!("{stem}{suffix}"));
        if f.exists() {
            if let Some(list) = read_file(&f) {
                if !list.is_empty() {
                    return Ok(Some((f.file_name().unwrap_or_default().to_string_lossy().into_owned(), list)));
                }
            }
        }
    }
    Ok(None)
}

fn read_file(f: &Path) -> Option<Vec<Dm>> {
    let bytes = std::fs::read(f).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let t = text.trim_start_matches('\u{feff}').trim_start();
    if t.starts_with('<') {
        return Some(parse_bili_xml(t));
    }
    let name = f.to_string_lossy().to_lowercase();
    if name.ends_with(".live_chat.json") {
        return Some(parse_live_chat(t));
    }
    Some(parse_json_any(t))
}

// ───────────── 網路來源 ─────────────

fn fetch_url(url: &str) -> Result<Option<(String, Vec<Dm>)>, String> {
    // 巴哈姆特動畫瘋：官方彈幕 API
    if let Some(sn) = crate::bahamut::sn_of(url) {
        let body = crate::bahamut::danmu(&sn)?;
        return Ok(Some((tr("dm.src_ani"), parse_json_any(&body))));
    }
    // 其他網站交給 yt-dlp（B站 danmaku、niconico comments、YouTube live_chat）
    let low = url.to_lowercase();
    let known = ["bilibili.com", "b23.tv", "nicovideo.jp", "nico.ms", "youtube.com", "youtu.be"];
    if !known.iter().any(|k| low.contains(k)) {
        return Ok(None);
    }
    let Some(ytdlp) = crate::update::ytdlp_path() else { return Ok(None) };
    let dir = std::env::temp_dir().join(format!("amber-dm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join("dm.%(ext)s");
    let mut cmd = std::process::Command::new(ytdlp);
    cmd.args(["--skip-download", "--write-subs", "--sub-langs", "danmaku,comments,live_chat", "--no-playlist", "--no-warnings", "-o"]).arg(&out);
    if crate::sites::write_cookie_file() {
        cmd.arg("--cookies").arg(crate::sites::cookie_file());
    }
    if let Some(p) = appcfg::proxy_url() {
        cmd.args(["--proxy", &p]);
    }
    cmd.arg(url);
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.output().map_err(|e| e.to_string())?;
    let mut result = None;
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if let Some(list) = read_file(&p) {
                if !list.is_empty() {
                    let src = if low.contains("bilibili") || low.contains("b23.tv") {
                        tr("dm.src_bili")
                    } else if low.contains("nico") {
                        "niconico".to_string()
                    } else {
                        tr("dm.src_yt")
                    };
                    result = Some((src, list));
                    break;
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok(result)
}

// ───────────── 解析 ─────────────

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// B站 XML：<d p="時間,模式,字級,顏色,...">文字</d>
fn parse_bili_xml(s: &str) -> Vec<Dm> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(i) = rest.find("<d p=\"") {
        rest = &rest[i + 6..];
        let Some(q) = rest.find('"') else { break };
        let p: Vec<&str> = rest[..q].split(',').collect();
        let Some(gt) = rest.find('>') else { break };
        let Some(end) = rest.find("</d>") else { break };
        if gt + 1 > end {
            rest = &rest[end + 4..];
            continue;
        }
        let text = xml_unescape(&rest[gt + 1..end]);
        rest = &rest[end + 4..];
        if p.len() < 4 {
            continue;
        }
        let t: f64 = p[0].parse().unwrap_or(-1.0);
        let mode: u8 = p[1].parse().unwrap_or(1);
        let fs: f32 = p[2].parse().unwrap_or(25.0);
        let color: u32 = p[3].parse().unwrap_or(0xFFFFFF);
        // 7＝高級彈幕、8＝程式彈幕：不支援，略過
        let mode = match mode {
            1..=3 => 1,
            4 => 4,
            5 => 5,
            6 => 1,
            _ => continue,
        };
        if t >= 0.0 {
            out.push(Dm { t, mode, size: (fs / 25.0).clamp(0.6, 1.6), color: color & 0xFFFFFF, text });
        }
    }
    out
}

fn color_name(c: &str) -> Option<u32> {
    Some(match c {
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "pink" => 0xFF8080,
        "orange" => 0xFFC000,
        "yellow" => 0xFFFF00,
        "green" => 0x00FF00,
        "cyan" => 0x00FFFF,
        "blue" => 0x0000FF,
        "purple" => 0xC000FF,
        "black" => 0x000000,
        _ => return None,
    })
}

fn hex_color(s: &str) -> Option<u32> {
    let h = s.trim().trim_start_matches('#');
    if h.len() == 6 {
        u32::from_str_radix(h, 16).ok()
    } else {
        None
    }
}

/// 找出所有物件（遞迴）
fn walk<'a>(j: &'a Json, out: &mut Vec<&'a Json>) {
    match j {
        Json::Obj(v) => {
            out.push(j);
            for (_, c) in v {
                walk(c, out);
            }
        }
        Json::Arr(v) => {
            for c in v {
                walk(c, out);
            }
        }
        _ => {}
    }
}

/// 動畫瘋（text/time/position/color/size）、niconico（body/vposMs/commands）等 JSON
fn parse_json_any(s: &str) -> Vec<Dm> {
    let Some(j) = crate::json::parse(s) else { return Vec::new() };
    let mut objs = Vec::new();
    walk(&j, &mut objs);
    let mut out = Vec::new();
    for o in objs {
        // 動畫瘋：time 單位是 0.1 秒；position 0 捲動、1 頂端、2 底部；size 0 小、1 一般、2 大
        if let (Json::Str(text), Json::Num(time)) = (o.get("text"), o.get("time")) {
            let mode = match o.get("position").num() as i64 {
                1 => 5,
                2 => 4,
                _ => 1,
            };
            let size = match o.get("size").num() as i64 {
                0 => 0.75,
                2 => 1.35,
                _ => 1.0,
            };
            let color = hex_color(&o.get("color").str()).unwrap_or(0xFFFFFF);
            out.push(Dm { t: time / 10.0, mode, size, color, text: text.clone() });
            continue;
        }
        // niconico
        let vpos = match (o.get("vposMs"), o.get("vpos")) {
            (Json::Num(ms), _) => Some(ms / 1000.0),
            (_, Json::Num(cs)) => Some(cs / 100.0),
            _ => None,
        };
        if let Some(t) = vpos {
            let text = match (o.get("body"), o.get("content")) {
                (Json::Str(b), _) => b.clone(),
                (_, Json::Str(c)) => c.clone(),
                _ => continue,
            };
            let cmds: Vec<String> = match o.get("commands") {
                Json::Arr(a) => a.iter().map(|x| x.str()).collect(),
                _ => o.get("mail").str().split_whitespace().map(|x| x.to_string()).collect(),
            };
            let mut d = Dm { t, mode: 1, size: 1.0, color: 0xFFFFFF, text };
            for c in &cmds {
                match c.as_str() {
                    "ue" => d.mode = 5,
                    "shita" => d.mode = 4,
                    "big" => d.size = 1.35,
                    "small" => d.size = 0.75,
                    x => {
                        if let Some(col) = color_name(x).or_else(|| hex_color(x)) {
                            d.color = col;
                        }
                    }
                }
            }
            out.push(d);
        }
    }
    out
}

/// YouTube 聊天室重播（yt-dlp 的 .live_chat.json，一行一個 JSON）
fn parse_live_chat(s: &str) -> Vec<Dm> {
    let mut out = Vec::new();
    for line in s.lines() {
        let Some(j) = crate::json::parse(line) else { continue };
        let r = j.get("replayChatItemAction");
        let t = r.get("videoOffsetTimeMsec").str().parse::<f64>().unwrap_or(-1.0) / 1000.0;
        if t < 0.0 {
            continue;
        }
        for a in r.get("actions").arr() {
            let m = a.path("addChatItemAction/item/liveChatTextMessageRenderer/message/runs");
            let text: String = m
                .arr()
                .iter()
                .map(|run| match run.get("text") {
                    Json::Str(s) => s.clone(),
                    _ => run.path("emoji/shortcuts").arr().first().map(|x| x.str()).unwrap_or_default(),
                })
                .collect();
            if !text.trim().is_empty() {
                out.push(Dm { t, mode: 1, size: 1.0, color: 0xFFFFFF, text });
            }
        }
    }
    out
}

// ───────────── 轉成 ASS ─────────────

const W: f64 = 1920.0;
const H: f64 = 1080.0;

fn text_width(s: &str, fs: f64) -> f64 {
    s.chars().map(|c| if c.is_ascii() { 0.55 } else { 1.0 }).sum::<f64>() * fs
}

fn ts(t: f64) -> String {
    let cs = (t.max(0.0) * 100.0).round() as u64;
    format!("{}:{:02}:{:02}.{:02}", cs / 360_000, cs / 6000 % 60, cs / 100 % 60, cs % 100)
}

fn ass_escape(s: &str) -> String {
    s.replace('\\', "＼").replace('{', "｛").replace('}', "｝").replace(['\r', '\n'], " ")
}

/// 用目前的設定把彈幕清單轉成 ASS 內容
fn build_ass(list: &[Dm]) -> String {
    let base = 48.0 * size() as f64 / 100.0;
    let alpha = 255 - opacity() * 255 / 100;
    let dur = speed() as f64;
    let line_h = base * 1.18;
    let area_h = H * area() as f64 / 100.0;
    let lanes = ((area_h / line_h).floor() as usize).max(1);
    let fixed_lanes = ((H * 0.40 / line_h).floor() as usize).max(1);
    let words = block_words();
    let font = crate::util::ui_font().0;
    let font = if font.is_empty() { "Microsoft JhengHei".to_string() } else { font };
    let mut out = format!(
        "[Script Info]\r\nScriptType: v4.00+\r\nPlayResX: 1920\r\nPlayResY: 1080\r\nWrapStyle: 2\r\nScaledBorderAndShadow: yes\r\n\r\n[V4+ Styles]\r\n\
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\r\n\
Style: DM,{font},{base:.0},&H{alpha:02X}FFFFFF,&H{alpha:02X}FFFFFF,&H{alpha:02X}000000,&H{alpha:02X}000000,1,0,0,0,100,100,0,0,1,1.6,0,7,0,0,0,1\r\n\r\n[Events]\r\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\r\n"
    );
    // 每條捲動軌道上一則的 (開始, 寬度, 速度)；頂端／底部軌道的結束時間
    let mut scroll: Vec<Option<(f64, f64, f64)>> = vec![None; lanes];
    let mut top = vec![0.0f64; fixed_lanes];
    let mut bottom = vec![0.0f64; fixed_lanes];
    let mut sorted: Vec<&Dm> = list.iter().collect();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));
    for d in sorted {
        if (d.mode == 5 && hide_top()) || (d.mode == 4 && hide_bottom()) || (hide_color() && d.color != 0xFFFFFF) {
            continue;
        }
        let low = d.text.to_lowercase();
        if words.iter().any(|w| low.contains(w.as_str())) {
            continue;
        }
        let fs = base * d.size as f64;
        let w = text_width(&d.text, fs);
        let (r, g, b) = ((d.color >> 16) & 0xff, (d.color >> 8) & 0xff, d.color & 0xff);
        let mut tags = String::new();
        if d.color != 0xFFFFFF {
            tags.push_str(&format!("\\c&H{b:02X}{g:02X}{r:02X}&"));
        }
        // 深色彈幕用白色外框才看得到
        if r * 3 + g * 6 + b < 0x30 * 10 {
            tags.push_str("\\3c&HFFFFFF&");
        }
        if (d.size - 1.0).abs() > 0.01 {
            tags.push_str(&format!("\\fs{fs:.0}"));
        }
        let text = ass_escape(&d.text);
        match d.mode {
            5 | 4 => {
                let lanes_v = if d.mode == 5 { &mut top } else { &mut bottom };
                let lane = lanes_v.iter().position(|&end| end <= d.t).or(if overlap() { Some(0) } else { None });
                let Some(lane) = lane else { continue };
                lanes_v[lane] = d.t + 4.0;
                // 底部彈幕放在一般字幕上方，避免蓋住字幕
                let (an, y) = if d.mode == 5 { (8, lane as f64 * line_h) } else { (2, H * 0.84 - lane as f64 * line_h) };
                out.push_str(&format!("Dialogue: 1,{},{},DM,,0,0,0,,{{\\an{an}\\pos(960,{y:.0}){tags}}}{text}\r\n", ts(d.t), ts(d.t + 4.0)));
            }
            _ => {
                let v = (W + w) / dur;
                let ok = |prev: &Option<(f64, f64, f64)>| -> bool {
                    match *prev {
                        None => true,
                        Some((tp, wp, vp)) => {
                            // 前一則已完全進入畫面（多留一點間距），而且不會被追上
                            let entered = d.t - tp >= (wp + fs * 0.6) / vp;
                            let no_catch = v <= vp || (tp + dur - d.t) <= W / v;
                            entered && no_catch
                        }
                    }
                };
                let lane = scroll.iter().position(ok).or_else(|| {
                    if overlap() {
                        // 允許重疊：放在最早空出來的軌道
                        scroll.iter().enumerate().min_by(|a, b| a.1.map(|x| x.0).unwrap_or(0.0).total_cmp(&b.1.map(|x| x.0).unwrap_or(0.0))).map(|x| x.0)
                    } else {
                        None
                    }
                });
                let Some(lane) = lane else { continue };
                scroll[lane] = Some((d.t, w, v));
                let y = lane as f64 * line_h;
                out.push_str(&format!(
                    "Dialogue: 0,{},{},DM,,0,0,0,,{{\\move({:.0},{y:.0},{:.0},{y:.0}){tags}}}{text}\r\n",
                    ts(d.t),
                    ts(d.t + dur),
                    W,
                    -w
                ));
            }
        }
    }
    out
}

// ───────────── 顯示 ─────────────

fn ass_dir() -> PathBuf {
    std::env::temp_dir().join(format!("amber-danmaku-{}", std::process::id()))
}

fn install(gen: u64, source: String, list: Vec<Dm>) {
    if GEN.load(Ordering::Acquire) != gen {
        return;
    }
    let _ = std::fs::create_dir_all(ass_dir());
    let ass = ass_dir().join(format!("{gen}.ass"));
    let prev = mpv().get_i64("secondary-sid").filter(|&v| v > 0);
    let n = list.len();
    if let Ok(mut g) = STATE.lock() {
        *g = Some(State { source: source.clone(), list, ass: ass.clone(), prev_secondary: prev });
    }
    if on() {
        show();
        mpv().cmd(&["show-text", &trf("dm.loaded", &[&n.to_string(), &source]), "2500"]);
    }
}

fn track_id(ass: &Path) -> Option<i64> {
    let want = ass.to_string_lossy().replace('/', "\\").to_lowercase();
    mpv()
        .get_node("track-list")
        .unwrap_or_default()
        .as_array()
        .iter()
        .find(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub") && t.get("external-filename").and_then(|n| n.as_str()).map(|f| f.replace('/', "\\").to_lowercase() == want).unwrap_or(false))
        .and_then(|t| t.get("id").and_then(|n| n.as_i64()))
}

/// 產生 ASS 並設成第二字幕
fn show() {
    let Some((ass, text)) = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| (s.ass.clone(), build_ass(&s.list)))) else { return };
    let m = mpv();
    let old = track_id(&ass);
    if std::fs::write(&ass, text.as_bytes()).is_err() {
        return;
    }
    // 第二字幕預設會拿掉 ASS 樣式，彈幕需要保留位置與動畫
    let _ = m.set_prop("secondary-sub-ass-override", "no");
    let _ = m.set_prop("secondary-sub-visibility", "yes");
    m.cmd(&["sub-add", &ass.to_string_lossy(), "auto", &tr("dm.track")]);
    if let Some(id) = old {
        m.cmd(&["sub-remove", &id.to_string()]);
    }
    if let Some(id) = track_id(&ass) {
        let _ = m.set_prop("secondary-sid", &id.to_string());
    }
    crate::loadlog::mark("彈幕顯示");
    if smooth_on() {
        smooth_apply();
    } else {
        smooth_restore();
    }
}

fn hide() {
    let st = STATE.lock().ok().and_then(|g| g.as_ref().map(|s| (s.ass.clone(), s.prev_secondary)));
    if let Some((ass, prev)) = st {
        if let Some(id) = track_id(&ass) {
            mpv().cmd(&["sub-remove", &id.to_string()]);
        }
        if let Some(p) = prev {
            let _ = mpv().set_prop("secondary-sid", &p.to_string());
        }
    }
    smooth_restore();
}

/// 設定改了：用同一份彈幕重新產生
fn rebuild() {
    if on() && count() > 0 {
        show();
    }
}

pub fn cleanup() {
    let _ = std::fs::remove_dir_all(ass_dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bili() {
        let x = r#"<?xml version="1.0"?><i><d p="12.5,1,25,16777215,0,0,0,0">好耶&amp;</d><d p="3,5,25,16711680,0,0,0,0">頂端</d><d p="4,7,25,0,0,0,0,0">[高級]</d></i>"#;
        let v = parse_bili_xml(x);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "好耶&");
        assert_eq!(v[1].mode, 5);
        assert_eq!(v[1].color, 0xFF0000);
    }

    #[test]
    fn ani() {
        let j = r##"[{"text":"前排","color":"#FF0000","size":1,"position":0,"time":125,"sn":1},{"text":"上","color":"#FFFFFF","size":2,"position":1,"time":10}]"##;
        let v = parse_json_any(j);
        assert_eq!(v.len(), 2);
        assert!((v[0].t - 12.5).abs() < 1e-9);
        assert_eq!(v[1].mode, 5);
    }

    #[test]
    fn nico() {
        let j = r#"[{"fork":"main","comments":[{"body":"wwww","commands":["ue","red"],"vposMs":2500}]}]"#;
        let v = parse_json_any(j);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].mode, 5);
        assert_eq!(v[0].color, 0xFF0000);
    }

    #[test]
    fn live() {
        let l = r#"{"replayChatItemAction":{"actions":[{"addChatItemAction":{"item":{"liveChatTextMessageRenderer":{"message":{"runs":[{"text":"hi "},{"emoji":{"shortcuts":[":smile:"]}}]}}}}}],"videoOffsetTimeMsec":"5000"}}"#;
        let v = parse_live_chat(l);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].text, "hi :smile:");
        assert!((v[0].t - 5.0).abs() < 1e-9);
    }

    #[test]
    fn ass() {
        let v = vec![Dm { t: 1.0, mode: 1, size: 1.0, color: 0xFFFFFF, text: "a{b}".into() }, Dm { t: 1.0, mode: 1, size: 1.0, color: 0xFF0000, text: "同時".into() }];
        let a = build_ass(&v);
        assert_eq!(a.matches("Dialogue:").count(), 2);
        assert!(a.contains("a｛b｝"));
        assert!(a.contains("\\c&H0000FF&"));
    }
}
