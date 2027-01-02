//! 其他播放器常見功能：
//! 跳過片頭片尾、卡拉 OK 去人聲、音樂視覺效果、字幕放黑邊、360°／VR、
//! 全螢幕顯示器選擇、字幕機器翻譯、媒體資訊視窗。

use crate::app::{self, hmain, mpv};
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::mpv::Node;
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn osd(s: &str) {
    mpv().cmd(&["show-text", s]);
}

// ───────────── 跳過片頭／片尾（依章節名稱） ─────────────

/// 章節名稱是不是片頭／片尾
pub fn is_oped(title: &str) -> bool {
    let t = title.trim().to_lowercase();
    let alnum: String = t.chars().filter(|c| c.is_alphanumeric()).collect();
    // OP、ED、OP1、ED2、NCOP…
    for k in ["op", "ed", "ncop", "nced"] {
        if let Some(rest) = alnum.strip_prefix(k) {
            if rest.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    ["opening", "ending", "intro", "outro", "credits", "片頭", "片尾", "片头", "オープニング", "エンディング", "主題歌", "主题曲", "主題曲"]
        .iter()
        .any(|k| t.contains(k))
}

pub fn skip_oped_on() -> bool {
    appcfg::ext_on("skip_oped", false)
}

pub fn toggle_skip_oped() {
    let on = !skip_oped_on();
    appcfg::set_ext("skip_oped", if on { "yes" } else { "no" });
    osd(&tr(if on { "ft.skip_on" } else { "ft.skip_off" }));
    if on {
        on_chapter();
    }
}

/// 章節改變時：進入片頭／片尾章節就跳到下一章
pub fn on_chapter() {
    if !skip_oped_on() {
        return;
    }
    let m = mpv();
    let Some(cur) = m.get_i64("chapter") else { return };
    if cur < 0 {
        return;
    }
    let list = m.get_node("chapter-list").unwrap_or_default();
    let chs = list.as_array();
    let Some(c) = chs.get(cur as usize) else { return };
    let title = c.get("title").and_then(|n| n.as_str()).unwrap_or("");
    if !is_oped(title) {
        return;
    }
    if (cur as usize) + 1 < chs.len() {
        m.cmd(&["set", "chapter", &(cur + 1).to_string()]);
    } else {
        // 最後一章是片尾：直接下一個檔案（沒有下一個就跳到結尾）
        let pos = m.get_i64("playlist-pos").unwrap_or(0);
        let count = m.get_i64("playlist-count").unwrap_or(0);
        if pos + 1 < count {
            m.cmd_str("playlist-next");
        } else {
            m.cmd(&["seek", "100", "absolute-percent"]);
        }
    }
    osd(&trf("ft.skipped", &[title]));
}

/// 手動略過固定秒數（沒有章節的片頭）
pub fn skip_seconds() {
    let secs = appcfg::ext("skip_secs", "85");
    mpv().cmd(&["osd-msg-bar", "seek", &secs]);
}

// ───────────── 卡拉 OK 去人聲 ─────────────

const KARAOKE: &str = "@rskaraoke:lavfi=[asplit[a][b];[a]lowpass=f=180[lo];[b]pan=stereo|c0=c0-c1|c1=c1-c0,highpass=f=180[hi];[lo][hi]amix=inputs=2:normalize=0]";

fn has_label(prop: &str, label: &str) -> bool {
    mpv().get_node(prop).unwrap_or_default().as_array().iter().any(|f| f.get("label").and_then(|n| n.as_str()) == Some(label))
}

pub fn karaoke_on() -> bool {
    has_label("af", "rskaraoke")
}

pub fn toggle_karaoke() {
    let m = mpv();
    if karaoke_on() {
        m.cmd(&["af", "remove", "@rskaraoke"]);
        osd(&tr("ft.karaoke_off"));
        return;
    }
    let ch = m.get_node("audio-params").and_then(|n| n.get("channel-count").and_then(|c| c.as_i64())).unwrap_or(2);
    if ch < 2 {
        osd(&tr("ft.karaoke_mono"));
        return;
    }
    // 先轉成立體聲再消除中置聲道（人聲通常在中間）
    let f = if ch > 2 { KARAOKE.replace("[asplit", "[aformat=channel_layouts=stereo,asplit") } else { KARAOKE.to_string() };
    match m.command(&["af", "add", &f]) {
        Ok(_) => osd(&tr("ft.karaoke_on")),
        Err(e) => osd(&format!("{}: {e}", tr("ft.karaoke"))),
    }
}

// ───────────── 音樂模式：視覺效果 ─────────────

pub const VIZ: &[(&str, &str)] = &[
    ("off", ""),
    // 自動：對白類（有字幕、Podcast、有聲書）用波形，音樂用音階頻譜
    ("auto", ""),
    // 不畫音名刻度（Windows 上找不到 mpv 的預設字型，只會畫出粗糙的紅字），長條調亮
    ("cqt", "showcqt=s=1280x720:fps=30:axis=0:bar_g=2:bar_v=26:sono_g=3:sono_v=13"),
    ("bars", "showfreqs=s=1280x720:mode=bar:fscale=log:ascale=sqrt:win_size=2048:colors=0x00AEEC|0xFB7299"),
    ("spectrum", "showspectrum=s=1280x720:slide=scroll:mode=combined:color=intensity:scale=cbrt"),
    ("waves", "showwaves=s=1280x720:mode=cline:rate=30:colors=0x00AEEC|0xFB7299"),
    ("scope", "avectorscope=s=720x720:zoom=1.5:draw=line:rc=0:gc=174:bc=236"),
];

static VIZ_ACTIVE: AtomicBool = AtomicBool::new(false);

pub fn viz_mode() -> String {
    appcfg::ext("viz", "auto")
}

/// 「自動」實際要用哪一種：對白類用波形，其他用音階頻譜
fn resolve_viz(mode: &str) -> &str {
    if mode != "auto" {
        return mode;
    }
    let m = mpv();
    let has_sub = m.get_node("track-list").unwrap_or_default().as_array().iter().any(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub"));
    let path = m.get_str("path").unwrap_or_default().to_lowercase();
    let speech = ["podcast", "audiobook", "有聲書", "有声书", "廣播", "广播", "講座", "讲座", "lecture", "drama", "廣播劇", "广播剧", "朗讀", "朗读"];
    if has_sub || speech.iter().any(|k| path.contains(k)) {
        "waves"
    } else {
        "cqt"
    }
}

/// 目前檔案是否只有聲音（沒有影片，也沒有封面）
pub fn audio_only(with_cover_ok: bool) -> (bool, bool) {
    let tracks = mpv().get_node("track-list").unwrap_or_default();
    let mut video = false;
    let mut cover = false;
    let mut audio = false;
    for t in tracks.as_array() {
        match t.get("type").and_then(|n| n.as_str()) {
            Some("video") => {
                if t.get("albumart").and_then(|n| n.as_bool()).unwrap_or(false) || t.get("image").and_then(|n| n.as_bool()).unwrap_or(false) {
                    cover = true;
                } else {
                    video = true;
                }
            }
            Some("audio") => audio = true,
            _ => {}
        }
    }
    (audio && !video && (with_cover_ok || !cover), cover)
}

fn set_viz(mode: &str) -> bool {
    let m = mpv();
    let mode = resolve_viz(mode);
    let Some((_, f)) = VIZ.iter().find(|(k, _)| *k == mode) else { return false };
    if f.is_empty() {
        if VIZ_ACTIVE.swap(false, Ordering::Relaxed) {
            let _ = m.set_prop("lavfi-complex", "");
        }
        return true;
    }
    let aid = m.get_i64("current-tracks/audio/id").or_else(|| m.get_i64("aid")).unwrap_or(1);
    let graph = format!("[aid{aid}]asplit[ao][v0];[v0]{f},format=yuv420p[vo]");
    let ok = m.set_prop("lavfi-complex", &graph).is_ok();
    VIZ_ACTIVE.store(ok, Ordering::Relaxed);
    ok
}

/// 選擇視覺效果（只對純音訊檔案作用）
pub fn choose_viz(mode: &str) {
    appcfg::set_ext("viz", mode);
    // 視覺效果和音樂播放頁只能顯示一個：選了效果就關掉播放頁
    if mode != "off" && crate::music::enabled() {
        crate::music::set_enabled(false);
    }
    if mpv().get_bool("idle-active") {
        return;
    }
    let (only, _) = audio_only(!appcfg::ext_on("cover_first", true));
    if mode == "off" || only {
        set_viz(mode);
    } else {
        osd(&tr("ft.viz_audio_only"));
    }
}

pub fn cover_first() -> bool {
    appcfg::ext_on("cover_first", true)
}

pub fn toggle_cover_first() {
    appcfg::set_ext("cover_first", if cover_first() { "no" } else { "yes" });
    on_file_loaded();
}

/// 開始播下一個檔案前先拿掉視覺效果，避免影片檔被蓋掉
pub fn on_start_file() {
    if COVER_SCALED.swap(false, Ordering::Relaxed) {
        let _ = mpv().command(&["vf", "remove", "@amber_cover"]);
    }
    if VIZ_ACTIVE.swap(false, Ordering::Relaxed) {
        let _ = mpv().set_prop("lavfi-complex", "");
    }
    vr_reset();
}

/// 封面／圖片超過這個邊長就先在 CPU 縮小再交給顯示卡
const COVER_MAX: i64 = 4096;

/// 音樂檔內嵌的封面（或直接開的圖片）太大時先縮小：
/// 有些顯示卡單張貼圖上限只有 8192 或 16384 像素，超過就整片黑；縮成 4096 以內畫面上看不出差別
fn fit_cover() {
    let m = mpv();
    let Some(v) = m.get_node("current-tracks/video") else { return };
    let pic = v.get("albumart").and_then(|n| n.as_bool()).unwrap_or(false) || v.get("image").and_then(|n| n.as_bool()).unwrap_or(false);
    if !pic {
        return;
    }
    let w = v.get("demux-w").and_then(|n| n.as_i64()).unwrap_or(0);
    let h = v.get("demux-h").and_then(|n| n.as_i64()).unwrap_or(0);
    if w > COVER_MAX || h > COVER_MAX {
        crate::loadlog::mark(&format!("封面 {w}x{h} 太大，縮小到 {COVER_MAX} 以內"));
        match m.command(&["vf", "add", &format!("@amber_cover:scale=w={COVER_MAX}:h={COVER_MAX}:force_original_aspect_ratio=decrease")]) {
            Ok(()) => COVER_SCALED.store(true, Ordering::Relaxed),
            Err(e) => crate::loadlog::mark(&format!("封面縮小失敗：{e}")),
        }
    }
}

static COVER_SCALED: AtomicBool = AtomicBool::new(false);

pub fn on_file_loaded() {
    crate::menu::note_loaded_pos();
    fit_cover();
    vol_quiet();
    apply_viz();
}

/// 依設定開關視覺效果；顯示音樂播放頁時不用
pub fn apply_viz() {
    let mode = if crate::music::enabled() { "off".to_string() } else { viz_mode() };
    let (only, _) = audio_only(!cover_first());
    if only && mode != "off" {
        set_viz(&mode);
    } else if VIZ_ACTIVE.load(Ordering::Relaxed) {
        set_viz("off");
    }
}

// ───────────── 字幕放在黑邊 ─────────────

pub const MARGIN_MODES: &[&str] = &["off", "bars", "reserve"];

pub fn margin_mode() -> String {
    appcfg::ext("sub_margin", "off")
}

pub fn apply_margin() {
    let m = mpv();
    let mode = margin_mode();
    let on = mode != "off";
    let _ = m.set_prop("sub-use-margins", "yes");
    let _ = m.set_prop("sub-ass-use-margins", if on { "yes" } else { "no" });
    let _ = m.set_prop("video-margin-ratio-bottom", if mode == "reserve" { "0.12" } else { "0" });
}

pub fn set_margin(mode: &str) {
    appcfg::set_ext("sub_margin", mode);
    apply_margin();
    osd(&tr(&format!("ft.margin_{mode}")));
}

// ───────────── 字幕大小（直接選） ─────────────

/// 可以直接選的字幕大小：mpv 的 sub-font-size（以 720 行高的畫面為基準），隨附設定的預設是 44
pub const SUB_SIZES: &[i32] = &[28, 36, 44, 52, 60, 72];

/// 每個大小的名稱（語言鍵）
fn sub_size_name(v: i32) -> &'static str {
    match v {
        ..=31 => "ss.tiny",
        32..=39 => "ss.small",
        40..=47 => "ss.std",
        48..=55 => "ss.large",
        56..=65 => "ss.xlarge",
        _ => "ss.huge",
    }
}

/// 清單上的文字，例如「44（標準）」
pub fn sub_size_label(v: i32) -> String {
    trf("ss.item", &[&v.to_string(), &tr(sub_size_name(v))])
}

/// mpv.conf 裡寫的字幕大小（沒寫＝0）。右鍵選單打勾用：不問播放核心，核心正忙時選單才不會晚出現
pub fn sub_size() -> i32 {
    let conf = crate::conf::ConfFile::load(crate::conf::mpv_conf_path()).map();
    conf.get("sub-font-size").and_then(|v| v.trim().parse::<f64>().ok()).map(|v| v.round() as i32).unwrap_or(0)
}

/// 換字幕大小：馬上生效，並寫進 mpv.conf（和偏好設定 › 字幕樣式的「字型大小」是同一項）
pub fn set_sub_size(v: i32) {
    let s = v.to_string();
    let _ = mpv().set_prop("options/sub-font-size", &s);
    let mut c = crate::conf::ConfFile::load(crate::conf::mpv_conf_path());
    c.set("sub-font-size", &s);
    let _ = c.save();
    osd(&trf("ss.osd", &[&sub_size_label(v)]));
}

// ───────────── 360°／VR ─────────────

/// （名稱鍵, v360 輸入參數）
pub const VR_MODES: &[(&str, &str)] = &[
    ("ft.vr_360", "input=e"),
    ("ft.vr_180sbs", "input=hequirect:in_stereo=sbs"),
    ("ft.vr_360tb", "input=e:in_stereo=tb"),
    ("ft.vr_fisheye", "input=fisheye:ih_fov=190:iv_fov=190"),
];

/// 360°／VR：（模式, 偏航, 俯仰, 視角, 原本的 hwdec）
type VrState = (usize, f64, f64, f64, String);

thread_local! {
    /// （模式, 偏航, 俯仰, 視角, 原本的 hwdec）
    static VR: RefCell<Option<VrState>> = const { RefCell::new(None) };
}

pub fn vr_mode() -> Option<usize> {
    VR.with(|v| v.borrow().as_ref().map(|x| x.0))
}

pub fn vr_active() -> bool {
    vr_mode().is_some()
}

fn vr_filter(mode: usize, yaw: f64, pitch: f64, fov: f64) -> String {
    let vfov = fov * 9.0 / 16.0;
    format!(
        "@rsvr:lavfi=[v360={}:output=flat:out_stereo=2d:h_fov={fov:.1}:v_fov={vfov:.1}:yaw={yaw:.1}:pitch={pitch:.1}:w=1920:h=1080:interp=linear]",
        VR_MODES[mode].1
    )
}

pub fn set_vr(mode: Option<usize>) {
    let m = mpv();
    let prev = VR.with(|v| v.borrow_mut().take());
    if let Some((_, _, _, _, hw)) = &prev {
        m.cmd(&["vf", "remove", "@rsvr"]);
        let _ = m.set_prop("hwdec", hw);
    }
    let Some(i) = mode else {
        if prev.is_some() {
            osd(&tr("ft.vr_off"));
        }
        return;
    };
    // 軟體濾鏡需要能讀回畫面的硬體解碼
    let hw = m.get_str("hwdec").unwrap_or_else(|| "auto".into());
    if hw != "no" && !hw.ends_with("-copy") {
        let _ = m.set_prop("hwdec", "auto-copy");
    }
    match m.command(&["vf", "add", &vr_filter(i, 0.0, 0.0, 100.0)]) {
        Ok(_) => {
            VR.with(|v| *v.borrow_mut() = Some((i, 0.0, 0.0, 100.0, hw)));
            osd(&trf("ft.vr_on", &[&tr(VR_MODES[i].0)]));
        }
        Err(e) => {
            let _ = m.set_prop("hwdec", &hw);
            osd(&format!("VR: {e}"));
        }
    }
}

fn vr_reset() {
    if vr_active() {
        let mode = vr_mode();
        set_vr(None);
        // 新檔案沿用模式
        set_vr(mode);
    }
}

/// 拖曳轉動視角（dx, dy 為畫面寬高的比例）
pub fn vr_drag(dx: f64, dy: f64) {
    let m = mpv();
    VR.with(|v| {
        if let Some((_, yaw, pitch, fov, _)) = v.borrow_mut().as_mut() {
            *yaw = (*yaw - dx * *fov).rem_euclid(360.0);
            if *yaw > 180.0 {
                *yaw -= 360.0;
            }
            *pitch = (*pitch + dy * *fov * 9.0 / 16.0).clamp(-90.0, 90.0);
            m.cmd(&["vf-command", "rsvr", "yaw", &format!("{:.1}", yaw)]);
            m.cmd(&["vf-command", "rsvr", "pitch", &format!("{:.1}", pitch)]);
        }
    });
}

/// 滾輪縮放視角
pub fn vr_zoom(steps: i32) {
    let m = mpv();
    VR.with(|v| {
        if let Some((_, _, _, fov, _)) = v.borrow_mut().as_mut() {
            *fov = (*fov - steps as f64 * 5.0).clamp(40.0, 150.0);
            m.cmd(&["vf-command", "rsvr", "h_fov", &format!("{:.1}", fov)]);
            m.cmd(&["vf-command", "rsvr", "v_fov", &format!("{:.1}", *fov * 9.0 / 16.0)]);
            m.cmd(&["show-text", &format!("FOV {:.0}°", fov), "800"]);
        }
    });
}

// ───────────── 全螢幕顯示器 ─────────────

pub struct Monitor {
    pub handle: HMONITOR,
    pub rect: RECT,
    pub primary: bool,
}

unsafe extern "system" fn enum_mon(h: HMONITOR, _: HDC, _: *mut RECT, lp: LPARAM) -> windows_sys::core::BOOL {
    let v = &mut *(lp as *mut Vec<Monitor>);
    let mut mi: MONITORINFOEXW = std::mem::zeroed();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO) != 0 {
        v.push(Monitor {
            handle: h,
            rect: mi.monitorInfo.rcMonitor,
            primary: mi.monitorInfo.dwFlags & 1 != 0,
        });
    }
    1
}

pub fn monitors() -> Vec<Monitor> {
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(enum_mon), &mut v as *mut _ as LPARAM);
    }
    v
}

/// 0＝視窗所在的螢幕，1..＝第 n 個螢幕
pub fn fs_monitor_index() -> usize {
    appcfg::ext("fs_monitor", "0").parse().unwrap_or(0)
}

pub fn set_fs_monitor(i: usize) {
    appcfg::set_ext("fs_monitor", &i.to_string());
}

/// 全螢幕要用的螢幕（沒指定或找不到就回傳 None）
pub fn fs_monitor() -> Option<HMONITOR> {
    let i = fs_monitor_index();
    if i == 0 {
        return None;
    }
    monitors().into_iter().nth(i - 1).map(|m| m.handle)
}

// ───────────── 字幕機器翻譯 ─────────────

pub const TR_LANGS: &[(&str, &str)] = &[
    ("zh-TW", "繁體中文"),
    ("zh-CN", "简体中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("ko", "한국어"),
];
const TR_OVERLAY: &str = "61";

static TR_GEN: AtomicU64 = AtomicU64::new(0);
static TR_CACHE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
static TR_CUR: Mutex<String> = Mutex::new(String::new());

pub fn translate_on() -> bool {
    appcfg::ext_on("sub_translate", false)
}

pub fn translate_lang() -> String {
    appcfg::ext("sub_translate_lang", "zh-TW")
}

pub fn toggle_translate() {
    let on = !translate_on();
    appcfg::set_ext("sub_translate", if on { "yes" } else { "no" });
    if on {
        osd(&tr("ft.tr_on"));
        let t = mpv().get_str("sub-text").unwrap_or_default();
        on_sub_text(&t);
    } else {
        clear_translation();
        osd(&tr("ft.tr_off"));
    }
}

pub fn set_translate_lang(l: &str) {
    appcfg::set_ext("sub_translate_lang", l);
    if let Ok(mut g) = TR_CACHE.lock() {
        *g = None;
    }
    if !translate_on() {
        toggle_translate();
    } else {
        let t = mpv().get_str("sub-text").unwrap_or_default();
        on_sub_text(&t);
    }
}

fn clear_translation() {
    mpv().cmd(&["osd-overlay", TR_OVERLAY, "none", ""]);
}

fn ass_escape(s: &str) -> String {
    s.replace('\\', "\u{29F5}").replace('{', "｛").replace('}', "｝").replace("\r\n", "\\N").replace('\n', "\\N")
}

fn show_translation(text: &str) {
    let data = format!("{{\\an8\\fs34\\bord2.5\\shad0\\1c&HFFFFFF&\\3c&H000000&}}{}", ass_escape(text));
    mpv().cmd(&["osd-overlay", TR_OVERLAY, "ass-events", &data, "0", "720", "0", "no", "no"]);
}

/// Google 翻譯（免金鑰的公開端點）：回傳每一段的（譯文, 原文）
fn google_segments(text: &str, target: &str) -> Result<Vec<(String, String)>, String> {
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto&tl={}&dt=t&q={}",
        crate::http::url_encode(target),
        crate::http::url_encode(text)
    );
    let mut jar = crate::http::Jar::default();
    let r = crate::http::request("GET", &url, &[], None, &mut jar)?;
    if r.status != 200 {
        return Err(format!("HTTP {}", r.status));
    }
    let j = crate::json::parse(&r.body).ok_or("bad json")?;
    let segs: Vec<(String, String)> = j
        .arr()
        .first()
        .map(|a| a.arr())
        .unwrap_or(&[])
        .iter()
        .map(|seg| {
            let a = seg.arr();
            (a.first().map(|s| s.str()).unwrap_or_default(), a.get(1).map(|s| s.str()).unwrap_or_default())
        })
        .collect();
    if segs.iter().all(|(t, _)| t.trim().is_empty()) {
        return Err("empty".into());
    }
    Ok(segs)
}

/// Google 翻譯，回傳譯文（翻成正體中文時再修成台灣用語）
pub fn translate(text: &str, target: &str) -> Result<String, String> {
    let out: String = google_segments(text, target)?.into_iter().map(|(t, _)| t).collect();
    Ok(polish(&out, target))
}

/// 帶上一句當前文翻譯（代名詞、人名、語氣比較連貫），只取目前這句的譯文。
/// Google 會逐句回傳（譯文, 原文），用原文的長度判斷哪些段落屬於目前這句。
fn translate_with_context(prev: &str, cur: &str, target: &str) -> Result<String, String> {
    if prev.is_empty() {
        return translate(cur, target);
    }
    let prev1 = prev.replace(['\r', '\n'], " ");
    let segs = google_segments(&format!("{prev1}\n{cur}"), target)?;
    // 通常整段一起回來、保留換行：前文一行，後面幾行就是目前這句
    let full: String = segs.iter().map(|(t, _)| t.as_str()).collect();
    let lines: Vec<&str> = full.split('\n').collect();
    let n = cur.split('\n').count();
    if lines.len() == n + 1 {
        let out = lines[1..].join("\n");
        if !out.trim().is_empty() {
            return Ok(polish(out.trim(), target));
        }
    }
    // 分成多段回來時：用原文長度判斷哪些段落屬於目前這句
    let prev = prev1.as_str();
    let prev_len = prev.chars().filter(|c| !c.is_whitespace()).count();
    let mut seen = 0usize;
    let mut out = String::new();
    for (t, o) in &segs {
        if seen >= prev_len {
            out.push_str(t);
        }
        seen += o.chars().filter(|c| !c.is_whitespace()).count();
    }
    if out.trim().is_empty() {
        return translate(cur, target);
    }
    Ok(polish(out.trim(), target))
}

/// 譯文有沒有漏掉原文的關鍵資訊：數字、否定（「不去」被翻成「去」是最常見也最糟的錯）
fn keeps_facts(src: &str, dst: &str) -> bool {
    fn digits(s: &str) -> Vec<String> {
        let norm: String = s.chars().map(|c| if ('０'..='９').contains(&c) { char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c) } else { c }).collect();
        let mut v = Vec::new();
        let mut cur = String::new();
        for c in norm.chars() {
            if c.is_ascii_digit() {
                cur.push(c);
            } else if !cur.is_empty() {
                v.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            v.push(cur);
        }
        v
    }
    let d = digits(dst);
    if digits(src).iter().any(|n| !d.contains(n)) {
        return false;
    }
    // 日文否定 → 中文譯文要有否定字
    let ja_neg = ["ない", "ません", "なかった", "ず", "ぬ", "無理", "だめ", "ダメ", "いや", "嫌"];
    let zh_neg = ['不', '沒', '没', '無', '无', '別', '别', '未', '非', '莫', '勿', '甭', '休'];
    let target_zh = dst.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
    if target_zh && ja_neg.iter().any(|n| src.contains(n)) && !dst.chars().any(|c| zh_neg.contains(&c)) {
        return false;
    }
    // 英文否定
    let low = src.to_ascii_lowercase();
    let en_neg = [" not ", "n't", " never ", " no ", "nothing", "nobody", "none"];
    if target_zh && en_neg.iter().any(|n| format!(" {low} ").contains(n)) && !dst.chars().any(|c| zh_neg.contains(&c)) {
        return false;
    }
    true
}

/// 翻成正體中文時，把 Google 常留下的大陸用語換成台灣用語（只換不會誤傷的詞）
fn polish(text: &str, target: &str) -> String {
    if !target.eq_ignore_ascii_case("zh-TW") {
        return text.to_string();
    }
    const TW: &[(&str, &str)] = &[
        ("視頻", "影片"), ("軟件", "軟體"), ("硬件", "硬體"), ("網絡", "網路"), ("信息", "資訊"), ("質量", "品質"),
        ("默認", "預設"), ("內存", "記憶體"), ("屏幕", "螢幕"), ("鼠標", "滑鼠"), ("菜單", "選單"), ("打印", "列印"),
        ("服務器", "伺服器"), ("硬盤", "硬碟"), ("文件夾", "資料夾"), ("博客", "部落格"), ("短信", "簡訊"),
        ("出租車", "計程車"), ("土豆", "馬鈴薯"), ("西紅柿", "番茄"), ("激光", "雷射"), ("數碼", "數位"),
        ("U盤", "隨身碟"), ("帖子", "貼文"), ("點擊", "點選"), ("鏈接", "連結"), ("賬號", "帳號"), ("賬戶", "帳戶"),
        ("登錄", "登入"), ("在線", "線上"), ("離線", "離線"), ("充電寶", "行動電源"), ("攝像頭", "攝影機"),
        ("快遞", "宅配"), ("便利店", "便利商店"), ("自行車", "腳踏車"), ("摩托車", "機車"), ("公交車", "公車"),
        ("地鐵", "捷運"), ("高鐵站", "高鐵站"), ("冰淇淋", "冰淇淋"), ("盒飯", "便當"), ("方便麵", "泡麵"),
        ("酸奶", "優格"), ("早上好", "早安"), ("晚上好", "晚安"), ("哥們", "兄弟"), ("牛逼", "厲害"),
    ];
    let mut s = text.to_string();
    for (a, b) in TW {
        if a != b && s.contains(a) {
            s = s.replace(a, b);
        }
    }
    s
}

/// 上一句字幕（當前文用）
static TR_PREV: Mutex<String> = Mutex::new(String::new());

/// 字幕文字改變時（sub-text）
pub fn on_sub_text(text: &str) {
    if !translate_on() {
        return;
    }
    let text = text.trim().to_string();
    let prev = {
        let mut c = TR_CUR.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::mem::replace(&mut *c, text.clone());
        if !old.is_empty() && old != text {
            *TR_PREV.lock().unwrap_or_else(|e| e.into_inner()) = old;
        }
        TR_PREV.lock().map(|p| p.clone()).unwrap_or_default()
    };
    if text.is_empty() {
        clear_translation();
        return;
    }
    let cached = TR_CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&text).cloned()));
    if let Some(t) = cached {
        show_translation(&t);
        return;
    }
    let gen = TR_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let lang = translate_lang();
    std::thread::spawn(move || {
        // 先帶前文翻；漏了數字或否定就改單句翻，兩個都不行時用帶前文的
        let res = translate_with_context(&prev, &text, &lang).map(|t| {
            if keeps_facts(&text, &t) {
                return t;
            }
            match translate(&text, &lang) {
                Ok(t2) if keeps_facts(&text, &t2) => t2,
                _ => t,
            }
        });
        let still = TR_CUR.lock().map(|c| *c == text).unwrap_or(false);
        match res {
            Ok(t) => {
                if let Ok(mut g) = TR_CACHE.lock() {
                    let m = g.get_or_insert_with(HashMap::new);
                    if m.len() > 4000 {
                        m.clear();
                    }
                    m.insert(text.clone(), t.clone());
                }
                if still {
                    show_translation(&t);
                }
            }
            Err(e) => {
                if still && gen == TR_GEN.load(Ordering::Relaxed) {
                    mpv().cmd(&["show-text", &trf("ft.tr_fail", &[&e]), "2000"]);
                }
            }
        }
    });
}

#[cfg(test)]
mod tr_tests {
    use super::{keeps_facts, polish};

    #[test]
    fn every_subtitle_size_preset_has_its_own_name() {
        // 六個大小各有一個名稱，沒有兩個大小叫同一個名字；隨附設定的 44 叫「標準」
        let names: Vec<&str> = super::SUB_SIZES.iter().map(|v| super::sub_size_name(*v)).collect();
        let mut uniq = names.clone();
        uniq.dedup();
        assert_eq!(uniq.len(), super::SUB_SIZES.len(), "{names:?}");
        assert_eq!(super::sub_size_name(44), "ss.std");
        assert!(super::SUB_SIZES.windows(2).all(|w| w[0] < w[1]));
        // 偏好設定的滑桿是 20～100：每個大小都拉得到
        assert!(super::SUB_SIZES.iter().all(|v| (20..=100).contains(v)));
    }

    #[test]
    fn facts() {
        assert!(keeps_facts("3時に行く", "3點去"));
        assert!(!keeps_facts("3時に行く", "去吧"));
        assert!(!keeps_facts("行かない", "我要去"));
        assert!(keeps_facts("行かない", "我不去"));
        assert!(!keeps_facts("I don't know", "我知道"));
        assert!(keeps_facts("Hello there", "你好"));
        assert!(keeps_facts("１２０円", "120日圓"));
    }

    #[test]
    fn tw_terms() {
        assert_eq!(polish("這個視頻的質量很好", "zh-TW"), "這個影片的品質很好");
        assert_eq!(polish("这个视频", "zh-CN"), "这个视频");
    }
}

// ───────────── 文字視窗（媒體資訊等） ─────────────

const TEXT_CLASS: &str = "AmberPlayerTextWin";
static TEXT_WIN: AtomicIsize = AtomicIsize::new(0);
static QR_PX: AtomicIsize = AtomicIsize::new(0);
thread_local! {
    static TEXT_ST: RefCell<Option<(HWND, HFONT, HFONT)>> = const { RefCell::new(None) };
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(TEXT_CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(text_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn text_hwnd() -> HWND {
    TEXT_WIN.load(Ordering::Relaxed) as HWND
}

/// 顯示一個可複製的唯讀文字視窗（已開啟就更新內容）
pub fn show_text(title: &str, body: &str) {
    show_text_qr(title, body, None);
}

/// QR Code 點陣圖（每格 scale 像素，含 4 格白邊）
unsafe fn qr_bitmap(data: &str, scale: usize) -> Option<(HBITMAP, i32)> {
    let q = crate::qr::encode(data.as_bytes())?;
    let n = q.size + 8;
    let px = n * scale;
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = 40;
    bi.bmiHeader.biWidth = px as i32;
    bi.bmiHeader.biHeight = -(px as i32);
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let mut bits: *mut core::ffi::c_void = null_mut();
    let bmp = CreateDIBSection(null_mut(), &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        return None;
    }
    let buf = std::slice::from_raw_parts_mut(bits as *mut u32, px * px);
    for y in 0..px {
        for x in 0..px {
            let (mx, my) = ((x / scale) as isize - 4, (y / scale) as isize - 4);
            let dark = mx >= 0 && my >= 0 && (mx as usize) < q.size && (my as usize) < q.size && q.get(mx as usize, my as usize);
            buf[y * px + x] = if dark { 0xFF000000 } else { 0xFFFFFFFF };
        }
    }
    Some((bmp, px as i32))
}

pub fn show_text_qr(title: &str, body: &str, qr: Option<&str>) {
    let body = body.replace("\r\n", "\n").replace('\n', "\r\n");
    unsafe {
        let old = text_hwnd();
        if !old.is_null() {
            SetWindowTextW(old, w(title).as_ptr());
            if let Some((edit, _, _)) = TEXT_ST.with(|c| *c.borrow()) {
                set_text(edit, &body);
            }
            SetForegroundWindow(old);
            return;
        }
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_OVERLAPPEDWINDOW;
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let (ww, wh) = (s(620), s(560));
        let win = CreateWindowExW(
            0,
            w(TEXT_CLASS).as_ptr(),
            w(title).as_ptr(),
            style,
            (pr.left + pr.right - ww) / 2,
            (pr.top + pr.bottom - wh) / 2,
            ww,
            wh,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        TEXT_WIN.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let mono = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        // ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL | WS_VSCROLL | WS_HSCROLL
        let edit = create_ctrl(win, "EDIT", &body, 0x0004 | 0x0800 | 0x0040 | WS_VSCROLL | WS_HSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 100, mono);
        // 定位點（對話框單位）
        let tabs: [i32; 1] = [58];
        SendMessageW(edit, 0x00CB, 1, tabs.as_ptr() as isize);
        create_ctrl(win, "BUTTON", &tr("ft.copy"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 1, font);
        create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, 2, font);
        TEXT_ST.with(|c| *c.borrow_mut() = Some((edit, font, mono)));
        if let Some((bmp, px)) = qr.and_then(|u| qr_bitmap(u, (sc(5, d) as usize).max(3))) {
            // SS_BITMAP | SS_CENTERIMAGE
            let st = create_ctrl(win, "STATIC", "", 0x0E | 0x0200, 0, 3, null_mut());
            SendMessageW(st, 0x0172, IMAGE_BITMAP as usize, bmp as isize);
            QR_PX.store(px as isize, Ordering::Relaxed);
        } else {
            QR_PX.store(0, Ordering::Relaxed);
        }
        text_layout(win);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

unsafe fn text_layout(h: HWND) {
    let d = dpi_of(h);
    let s = |v: i32| sc(v, d);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let (cw, ch) = (rc.right, rc.bottom);
    let qr = QR_PX.load(Ordering::Relaxed) as i32;
    let top = if qr > 0 { qr + s(20) } else { s(10) };
    if qr > 0 {
        MoveWindow(GetDlgItem(h, 3), (cw - qr) / 2, s(10), qr, qr, 1);
    }
    if let Some((edit, _, _)) = TEXT_ST.with(|c| *c.borrow()) {
        MoveWindow(edit, s(10), top, cw - s(20), (ch - s(54) - top).max(s(40)), 1);
    }
    MoveWindow(GetDlgItem(h, 1), cw - s(206), ch - s(44), s(96), s(32), 1);
    MoveWindow(GetDlgItem(h, 2), cw - s(104), ch - s(44), s(94), s(32), 1);
}

unsafe extern "system" fn text_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_SIZE => {
            text_layout(h);
            0
        }
        WM_COMMAND => {
            match loword(wp) {
                1 => {
                    if let Some((edit, _, _)) = TEXT_ST.with(|c| *c.borrow()) {
                        set_clipboard_text(h, &get_text(edit));
                    }
                }
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            TEXT_WIN.store(0, Ordering::Relaxed);
            if let Some((_, f, m)) = TEXT_ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(f as _);
                DeleteObject(m as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ───────────── 媒體資訊 ─────────────

fn fmt_size(b: f64) -> String {
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} GiB", b / 1024.0 / 1024.0 / 1024.0)
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MiB", b / 1024.0 / 1024.0)
    } else {
        format!("{:.0} KiB", b / 1024.0)
    }
}

fn fmt_rate(bps: f64) -> String {
    if bps >= 1_000_000.0 {
        format!("{:.2} Mb/s", bps / 1_000_000.0)
    } else {
        format!("{:.0} kb/s", bps / 1000.0)
    }
}

fn n_str(n: Option<&Node>) -> String {
    match n {
        Some(Node::Str(s)) => s.clone(),
        Some(Node::Int(i)) => i.to_string(),
        Some(Node::Double(d)) => crate::mpv::fmt_f64(*d),
        Some(Node::Flag(b)) => if *b { "yes".into() } else { "no".into() },
        _ => String::new(),
    }
}

/// 收集媒體資訊文字
pub fn media_info_text() -> String {
    let m = mpv();
    let mut o = String::new();
    let line = |o: &mut String, k: &str, v: String| {
        if !v.trim().is_empty() {
            o.push_str(&format!("{}\t{}\n", tr(k), v));
        }
    };
    o.push_str(&format!("■ {}\n", tr("mi.general")));
    line(&mut o, "mi.title", m.get_str("media-title").unwrap_or_default());
    line(&mut o, "mi.path", crate::live::mask(&m.get_str("path").unwrap_or_default()));
    line(&mut o, "mi.format", m.get_str("file-format").unwrap_or_default());
    let size = m.get_f64("file-size").unwrap_or(0.0);
    let dur = m.get_f64("duration").unwrap_or(0.0);
    if size > 0.0 {
        line(&mut o, "mi.size", fmt_size(size));
    }
    if dur > 0.0 {
        line(&mut o, "mi.duration", fmt_time(dur));
        if size > 0.0 {
            line(&mut o, "mi.bitrate", fmt_rate(size * 8.0 / dur));
        }
    }
    let chapters = m.get_i64("chapters").unwrap_or(0);
    if chapters > 0 {
        line(&mut o, "mi.chapters", chapters.to_string());
    }
    // 影片
    if let Some(vp) = m.get_node("video-params") {
        o.push_str(&format!("\n■ {}\n", tr("mi.video")));
        line(&mut o, "mi.codec", m.get_str("video-format").map(|f| format!("{f}  ({})", m.get_str("video-codec").unwrap_or_default())).unwrap_or_default());
        let (w, h) = (n_str(vp.get("w")), n_str(vp.get("h")));
        let (dw, dh) = (n_str(vp.get("dw")), n_str(vp.get("dh")));
        line(&mut o, "mi.resolution", if dw.is_empty() || (dw == w && dh == h) { format!("{w}×{h}") } else { format!("{w}×{h}  → {dw}×{dh}") });
        line(&mut o, "mi.aspect", n_str(vp.get("aspect-name")));
        let fps = m.get_f64("container-fps").unwrap_or(0.0);
        let efps = m.get_f64("estimated-vf-fps").unwrap_or(0.0);
        if fps > 0.0 {
            line(&mut o, "mi.fps", if efps > 0.0 && (efps - fps).abs() > 0.5 { format!("{fps:.3}  ({efps:.3})") } else { format!("{fps:.3}") });
        }
        let pf = n_str(vp.get("pixelformat"));
        let hwpf = n_str(vp.get("hw-pixelformat"));
        line(&mut o, "mi.pixfmt", if hwpf.is_empty() { pf } else { format!("{hwpf} ({pf})") });
        line(&mut o, "mi.colors", format!("{} / {} / {} / {}", n_str(vp.get("colormatrix")), n_str(vp.get("primaries")), n_str(vp.get("gamma")), n_str(vp.get("colorlevels"))));
        let peak = vp.get("sig-peak").and_then(|n| n.as_f64()).unwrap_or(1.0);
        if peak > 1.0 {
            line(&mut o, "mi.hdr", format!("HDR  (peak {:.0} nits)", peak * 203.0));
        }
        if let Some(br) = m.get_f64("video-bitrate") {
            line(&mut o, "mi.bitrate", fmt_rate(br));
        }
        line(&mut o, "mi.hwdec", m.get_str("hwdec-current").unwrap_or_default());
        line(&mut o, "mi.vo", m.get_str("current-vo").unwrap_or_default());
    }
    // 各軌道
    let tracks = m.get_node("track-list").unwrap_or_default();
    for kind in ["audio", "sub"] {
        let list: Vec<&Node> = tracks.as_array().iter().filter(|t| t.get("type").and_then(|n| n.as_str()) == Some(kind)).collect();
        if list.is_empty() {
            continue;
        }
        o.push_str(&format!("\n■ {} ({})\n", tr(if kind == "audio" { "mi.audio" } else { "mi.subs" }), list.len()));
        for t in list {
            let sel = t.get("selected").and_then(|n| n.as_bool()).unwrap_or(false);
            let mut parts = vec![format!("#{}", n_str(t.get("id")))];
            for k in ["codec", "lang", "title"] {
                let v = n_str(t.get(k));
                if !v.is_empty() {
                    parts.push(v);
                }
            }
            if kind == "audio" {
                let ch = n_str(t.get("demux-channels"));
                let chc = n_str(t.get("demux-channel-count"));
                parts.push(if ch.is_empty() { format!("{chc}ch") } else { ch });
                let sr = n_str(t.get("demux-samplerate"));
                if !sr.is_empty() {
                    parts.push(format!("{sr} Hz"));
                }
                if let Some(br) = t.get("demux-bitrate").and_then(|n| n.as_f64()) {
                    parts.push(fmt_rate(br));
                }
            }
            if t.get("external").and_then(|n| n.as_bool()).unwrap_or(false) {
                parts.push(tr("mi.external"));
            }
            if t.get("default").and_then(|n| n.as_bool()).unwrap_or(false) {
                parts.push(tr("mi.default"));
            }
            o.push_str(&format!("{} {}\n", if sel { "▶" } else { "  " }, parts.join("  ·  ")));
        }
    }
    // 中繼資料
    if let Some(Node::Map(md)) = m.get_node("metadata") {
        if !md.is_empty() {
            o.push_str(&format!("\n■ {}\n", tr("mi.metadata")));
            for (k, v) in md.iter().take(60) {
                o.push_str(&format!("{}\t{}\n", k, n_str(Some(v))));
            }
        }
    }
    o
}

pub fn show_media_info() {
    if mpv().get_bool("idle-active") {
        return;
    }
    let text = media_info_text();
    let m = mpv();
    // 標題列：片名＋幾個最常看的小標籤（容器、長度、大小、位元率）
    let title = m.get_str("media-title").filter(|t| !t.is_empty()).unwrap_or_else(|| tr("mi.title_win"));
    let mut chips = Vec::new();
    let fmt = m.get_str("file-format").unwrap_or_default();
    if !fmt.is_empty() {
        chips.push(fmt.split(',').next().unwrap_or("").to_uppercase());
    }
    let (size, dur) = (m.get_f64("file-size").unwrap_or(0.0), m.get_f64("duration").unwrap_or(0.0));
    if dur > 0.0 {
        chips.push(fmt_time(dur));
    }
    if size > 0.0 {
        chips.push(fmt_size(size));
        if dur > 0.0 {
            chips.push(fmt_rate(size * 8.0 / dur));
        }
    }
    crate::infocard::show(crate::infocard::Report { title: tr("mi.title_win"), hero: None, head: Some((title, chips)), cards: crate::infocard::from_text(&text), plain: text });
}

// ───────────── 取代常用 mpv 腳本的內建功能 ─────────────
// pause-when-minimize.lua、ontop_playback.lua、save_global_props.lua、sub-select.lua

pub fn pause_minimize_on() -> bool {
    appcfg::ext_on("pause_minimize", false)
}

pub fn toggle_pause_minimize() {
    let on = !pause_minimize_on();
    appcfg::set_ext("pause_minimize", if on { "yes" } else { "no" });
    osd(&tr(if on { "ft.pmin_on" } else { "ft.pmin_off" }));
}

static MIN_PAUSED: AtomicBool = AtomicBool::new(false);

/// 主視窗最小化／還原（WM_SIZE）
pub fn on_minimized(min: bool) {
    let m = mpv();
    if min {
        if pause_minimize_on() && !m.get_bool("pause") && !m.get_bool("idle-active") {
            m.cmd(&["set", "pause", "yes"]);
            MIN_PAUSED.store(true, Ordering::Relaxed);
        }
    } else if MIN_PAUSED.swap(false, Ordering::Relaxed) && m.get_bool("pause") {
        m.cmd(&["set", "pause", "no"]);
    }
}

pub fn ontop_playing() -> bool {
    appcfg::ext_on("ontop_playing", false)
}

pub fn toggle_ontop_playing() {
    let on = !ontop_playing();
    appcfg::set_ext("ontop_playing", if on { "yes" } else { "no" });
    osd(&tr(if on { "ft.ontop_play_on" } else { "ft.ontop_play_off" }));
    on_pause_changed();
}

/// 只在播放時置頂：暫停或待機時取消置頂
pub fn on_pause_changed() {
    if !ontop_playing() {
        return;
    }
    let m = mpv();
    let want = !m.get_bool("pause") && !m.get_bool("idle-active");
    if m.get_bool("ontop") != want {
        m.cmd(&["set", "ontop", if want { "yes" } else { "no" }]);
    }
}

pub fn remember_volume() -> bool {
    appcfg::ext_on("remember_volume", true)
}

pub fn toggle_remember_volume() {
    let on = !remember_volume();
    appcfg::set_ext("remember_volume", if on { "yes" } else { "no" });
}

static VOL_READY: AtomicBool = AtomicBool::new(false);

/// 啟動時還原上次的音量／靜音
pub fn restore_volume() {
    if remember_volume() {
        let m = mpv();
        if let Ok(v) = appcfg::ext("last_volume", "").parse::<f64>() {
            m.cmd(&["set", "volume", &format!("{v}")]);
        }
        let mute = appcfg::ext("last_mute", "");
        if !mute.is_empty() {
            m.cmd(&["set", "mute", &mute]);
        }
    }
    VOL_READY.store(true, Ordering::Relaxed);
    vol_quiet();
}

// ───────────── 音量提示（右上角，蓋在彈幕和字幕上面） ─────────────

const VOL_OVERLAY: &str = "62";
/// 這個時間之前的音量變化是程式自己還原的（啟動、開新檔），不要跳提示
static VOL_QUIET_UNTIL: AtomicU64 = AtomicU64::new(0);
static VOL_GEN: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

fn vol_quiet() {
    VOL_QUIET_UNTIL.store(now_ms() + 1500, Ordering::Relaxed);
}

fn show_volume_osd() {
    // 音量提示和規格角標都在右上角：顯示音量時先收掉角標
    crate::badge::hide();
    if !VOL_READY.load(Ordering::Relaxed) || now_ms() < VOL_QUIET_UNTIL.load(Ordering::Relaxed) {
        return;
    }
    let m = mpv();
    let vol = m.get_f64("volume").unwrap_or(0.0);
    let max = m.get_f64("volume-max").unwrap_or(100.0).max(100.0);
    let muted = m.get_bool("mute");
    // mpv 的畫面被藏起來時（初始頁、音樂播放頁）由我們自己畫
    if crate::music::show_volume(vol, max, muted) {
        return;
    }
    let label = if muted { tr("vo.muted") } else { trf("vo.volume", &[&format!("{vol:.0}")]) };
    // 音量條用 ASS 向量圖畫（不靠字型裡有沒有方塊字）：亮的是目前音量，超過 100% 的部分用橘色
    let w = 300.0;
    let fill = (vol / max * w).clamp(0.0, w);
    let base = (100.0 / max * w).min(fill);
    let over = fill - base;
    let rest = w - fill;
    let rect = |len: f64, col: &str| if len < 0.5 { String::new() } else { format!("{{\\1c{col}\\p1}}m 0 0 l {len:.0} 0 {len:.0} 10 0 10{{\\p0}}") };
    // 靜音時整條變灰
    let (c1, c2) = if muted { ("&H909090&", "&H909090&") } else { ("&HFFFFFF&", "&H2A9DF5&") };
    let bar = format!("{}{}{}", rect(base, c1), rect(over, c2), rect(rest, "&H505050&"));
    let data = format!("{{\\an9\\fs40\\bord2.5\\shad0\\1c&HFFFFFF&\\3c&H000000&}}{label}\\N{{\\bord1\\fsp0}}{bar}");
    m.cmd(&["osd-overlay", VOL_OVERLAY, "ass-events", &data, "0", "720", "20", "no", "no"]);
    let gen = VOL_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if VOL_GEN.load(Ordering::Acquire) == gen {
            mpv().cmd(&["osd-overlay", VOL_OVERLAY, "none", ""]);
        }
    });
}

/// 音量／靜音改變：記在記憶體，結束時存檔
pub fn on_volume(vol: Option<f64>, mute: Option<bool>) {
    show_volume_osd();
    if !VOL_READY.load(Ordering::Relaxed) || !remember_volume() {
        return;
    }
    if let Some(v) = vol {
        appcfg::set_ext_mem("last_volume", &format!("{v:.0}"));
    }
    if let Some(b) = mute {
        appcfg::set_ext_mem("last_mute", if b { "yes" } else { "no" });
    }
}

// 智慧選擇字幕：依軌道語言＋標題判斷（繁中雙語 > 繁中 > 簡中雙語 > 簡中 > 日 > 英）

pub fn smart_sub_on() -> bool {
    appcfg::ext_on("smart_sub", true)
}

pub fn toggle_smart_sub() {
    let on = !smart_sub_on();
    appcfg::set_ext("smart_sub", if on { "yes" } else { "no" });
    osd(&tr(if on { "ft.smart_sub_on" } else { "ft.smart_sub_off" }));
}

fn has_word(s: &str, words: &[&str]) -> bool {
    // ASCII 關鍵字要是獨立的詞（避免 "sc" 對到 "description"）
    let toks: Vec<&str> = s.split(|c: char| !c.is_ascii_alphanumeric()).filter(|t| !t.is_empty()).collect();
    words.iter().any(|w| if w.is_ascii() { toks.iter().any(|t| t == w) } else { s.contains(w) })
}

/// 字幕軌分數（0＝不認識）
pub fn sub_score(lang: &str, title: &str) -> i32 {
    let s = format!("{} {}", lang.to_lowercase(), title.to_lowercase()).replace(['&', '_', '+'], " ");
    let tc = has_word(&s, &["繁", "正體", "cht", "tc", "big5", "hant", "tw", "zh-tw", "zht", "jptc"]);
    let sc_ = has_word(&s, &["简", "簡", "chs", "sc", "gb", "hans", "cn", "zh-cn", "zhs", "jpsc"]);
    let jp = has_word(&s, &["日", "jp", "jpn", "ja", "jap", "japanese", "jptc", "jpsc"]);
    let zh = has_word(&s, &["中", "chi", "zho", "zh", "chinese"]);
    let en = has_word(&s, &["en", "eng", "english", "英"]);
    match (tc, sc_, jp) {
        (true, _, true) => 100,
        (true, _, false) => 90,
        (false, true, true) => 70,
        (false, true, false) => 60,
        _ if zh => 50,
        _ if jp => 30,
        _ if en => 20,
        _ => 0,
    }
}

/// 檔案載入後：自動選到的字幕不是最好的就換
pub fn smart_sub_select() {
    if !smart_sub_on() {
        return;
    }
    let m = mpv();
    let tracks = m.get_node("track-list").unwrap_or_default();
    let prefer_ext = appcfg::get().prefer_external_sub;
    let mut best: Option<(i32, i64)> = None;
    let mut cur_score = -1;
    for t in tracks.as_array() {
        if t.get("type").and_then(|n| n.as_str()) != Some("sub") {
            continue;
        }
        let lang = t.get("lang").and_then(|n| n.as_str()).unwrap_or("");
        let title = t.get("title").and_then(|n| n.as_str()).unwrap_or("");
        let file = t.get("external-filename").and_then(|n| n.as_str()).unwrap_or("");
        let fname = std::path::Path::new(file).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut sc_ = sub_score(lang, &format!("{title} {fname}"));
        let external = t.get("external").and_then(|n| n.as_bool()).unwrap_or(false);
        if sc_ > 0 && external && prefer_ext {
            sc_ += 5;
        }
        let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
        if t.get("selected").and_then(|n| n.as_bool()).unwrap_or(false) {
            cur_score = sc_;
        }
        if best.is_none_or(|(b, _)| sc_ > b) {
            best = Some((sc_, id));
        }
    }
    if let Some((b, id)) = best {
        // 目前沒選字幕也照選（中文以外的音軌才需要，但大多數動畫都要字幕）
        if b > 0 && b > cur_score {
            m.cmd(&["set", "sid", &id.to_string()]);
        }
    }
}

// 縮圖一覽格數
pub const SHEET_GRIDS: &[(usize, usize)] = &[(4, 4), (4, 5), (6, 4), (5, 6), (6, 6)];

pub fn sheet_grid() -> (usize, usize) {
    let v = appcfg::ext("sheet_grid", "4x5");
    let (c, r) = v.split_once('x').unwrap_or(("4", "5"));
    (c.parse().unwrap_or(4).clamp(1, 10), r.parse().unwrap_or(5).clamp(1, 10))
}

pub fn set_sheet_grid(i: usize) {
    if let Some((c, r)) = SHEET_GRIDS.get(i) {
        appcfg::set_ext("sheet_grid", &format!("{c}x{r}"));
        crate::media::contact_sheet(*c, *r);
    }
}

// ───────────── 整理設定資料夾 ─────────────
// 琥珀影音已內建、或只給 uosc 等用的檔案，移到 _disabled\日期\（可以手動搬回來）

/// （相對路徑, 原因鍵）
const REDUNDANT: &[(&str, &str)] = &[
    ("scripts/appendURL.lua", "cl.r_paste"),
    ("scripts/auto_sub_fonts_dir.lua", "cl.r_fonts"),
    ("scripts/contact_sheet_24.lua", "cl.r_sheet"),
    ("script-opts/contact_sheet_24.conf", "cl.r_sheet"),
    ("scripts/ontop_playback.lua", "cl.r_ontop"),
    ("scripts/pause-when-minimize.lua", "cl.r_pmin"),
    ("scripts/save_global_props.lua", "cl.r_volume"),
    ("saved-props.json", "cl.r_volume"),
    ("scripts/savePL.lua", "cl.r_savepl"),
    ("playlist_settings.conf", "cl.r_savepl"),
    ("scripts/sub-select.lua", "cl.r_subsel"),
    ("script-opts/sub-select.json", "cl.r_subsel"),
    ("script-opts/sub_select.conf", "cl.r_subsel"),
    ("scripts/thumb_engine", "cl.r_thumb"),
    ("scripts/uosc", "cl.r_uosc"),
    ("script-opts/uosc.conf", "cl.r_uosc"),
    ("input_uosc.conf", "cl.r_uosc"),
    ("menu.conf", "cl.r_uosc"),
    ("fonts/uosc_textures.ttf", "cl.r_uosc"),
    ("fonts/MaterialIconsRound-Regular.otf", "cl.r_uosc"),
    ("scripts/input_plus.lua", "cl.r_uosc"),
];

pub fn conf_value(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(|l| {
        let l = l.split('#').next().unwrap_or("").trim();
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    }).next_back()
}

/// 找出可以停用的項目：（相對路徑, 說明）
pub fn redundant_items() -> Vec<(String, String)> {
    let dir = appcfg::mpv_config_dir();
    let mut out = Vec::new();
    for (rel, why) in REDUNDANT {
        if dir.join(rel).exists() {
            out.push((rel.to_string(), tr(why)));
        }
    }
    let conf = std::fs::read_to_string(dir.join("mpv.conf")).unwrap_or_default();
    // 舊的快取資料夾（mpv.conf 已改用別的位置）
    let is_empty = |p: &std::path::Path| std::fs::read_dir(p).map(|mut r| r.next().is_none()).unwrap_or(false);
    if dir.join("cache").is_dir() && conf_value(&conf, "gpu-shader-cache-dir").is_some_and(|v| !v.trim_start_matches("~~/").starts_with("cache")) {
        out.push(("cache".into(), tr("cl.r_oldcache")));
    }
    if dir.join("watch_later").is_dir() && conf_value(&conf, "watch-later-dir").is_some_and(|v| !v.trim_start_matches("~~/").starts_with("watch_later")) {
        out.push(("watch_later".into(), tr("cl.r_oldcache")));
    }
    if dir.join("playlist").is_dir() && is_empty(&dir.join("playlist")) {
        out.push(("playlist".into(), tr("cl.r_savepl")));
    }
    out
}

/// mpv.conf 裡要註解掉的行（鍵, 說明）
fn conf_fixes(text: &str, moving: &[String]) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if moving.iter().any(|m| m == "input_uosc.conf") && conf_value(text, "input-conf").is_some_and(|x| x.contains("input_uosc")) {
        v.push(("input-conf".to_string(), tr("cl.c_input")));
    }
    if conf_value(text, "af").is_some_and(|x| x.contains("dynaudnorm")) {
        v.push(("af".to_string(), tr("cl.c_af")));
    }
    v
}

pub fn clean_config() {
    let dir = appcfg::mpv_config_dir();
    let items = redundant_items();
    let conf_path = dir.join("mpv.conf");
    let conf = std::fs::read_to_string(&conf_path).unwrap_or_default();
    let moving: Vec<String> = items.iter().map(|(r, _)| r.clone()).collect();
    let fixes = conf_fixes(&conf, &moving);
    if items.is_empty() && fixes.is_empty() {
        msgbox(hmain(), &tr("cl.nothing"), MB_ICONINFORMATION);
        return;
    }
    // 依原因分組，比較好讀
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (r, why) in &items {
        match groups.iter_mut().find(|(w, _)| w == why) {
            Some((_, v)) => v.push(r.clone()),
            None => groups.push((why.clone(), vec![r.clone()])),
        }
    }
    let mut list = String::new();
    for (why, files) in &groups {
        list.push_str(&format!("• {why}\n　　{}\n", files.join("、")));
    }
    for (k, why) in &fixes {
        list.push_str(&format!("• mpv.conf：{k}=…　— {why}\n"));
    }
    let stamp = unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    };
    let dest = dir.join("_disabled").join(&stamp);
    if msgbox(hmain(), &trf("cl.confirm", &[&list, &dest.display().to_string()]), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    let mut moved = 0;
    let mut failed = Vec::new();
    for (r, _) in &items {
        let src = dir.join(r);
        let dst = dest.join(r);
        if let Some(p) = dst.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        match std::fs::rename(&src, &dst) {
            Ok(_) => moved += 1,
            Err(e) => failed.push(format!("{r}: {e}")),
        }
    }
    if !fixes.is_empty() {
        let _ = std::fs::create_dir_all(&dest);
        let _ = std::fs::copy(&conf_path, dest.join("mpv.conf"));
        let keys: Vec<&str> = fixes.iter().map(|(k, _)| k.as_str()).collect();
        let mut out = String::new();
        for line in conf.split_inclusive('\n') {
            let key = line.split('#').next().unwrap_or("").split('=').next().unwrap_or("").trim();
            if keys.contains(&key) && !line.trim_start().starts_with('#') {
                out.push_str("# [琥珀影音已停用] ");
            }
            out.push_str(line);
        }
        if std::fs::write(&conf_path, out).is_err() {
            failed.push("mpv.conf".into());
        }
    }
    let msg = if failed.is_empty() { trf("cl.done", &[&moved.to_string()]) } else { format!("{}\n\n{}", trf("cl.done", &[&moved.to_string()]), failed.join("\n")) };
    msgbox(hmain(), &msg, MB_ICONINFORMATION);
}

// ───────────── 介面字型與大小 ─────────────

pub fn set_ui_scale(v: i32) {
    appcfg::set_ext("ui_scale", &v.to_string());
    apply_ui_font();
}

fn apply_ui_font() {
    set_ui_font(&appcfg::ext("ui_font", ""), appcfg::ext("ui_scale", "100").parse().unwrap_or(100));
    // 重畫主視窗（控制列高度不變，字型用新的）；已開啟的對話框重新開啟後套用
    app::layout();
    unsafe {
        windows_sys::Win32::Graphics::Gdi::RedrawWindow(hmain(), std::ptr::null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE);
    }
    crate::playlist::refresh();
}

/// 選擇介面字型（取消＝跟著主題）
pub fn pick_ui_font() {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    unsafe {
        let mut lf: LOGFONTW = std::mem::zeroed();
        let (cur, _) = ui_font();
        let face = if cur.is_empty() { crate::theme::font_face(&crate::theme::cur()).to_string() } else { cur };
        for (i, c) in face.encode_utf16().take(31).enumerate() {
            lf.lfFaceName[i] = c;
        }
        lf.lfHeight = -16;
        let mut cf: CHOOSEFONTW = std::mem::zeroed();
        cf.lStructSize = std::mem::size_of::<CHOOSEFONTW>() as u32;
        cf.hwndOwner = crate::skin::top_owner(hmain());
        cf.lpLogFont = &mut lf;
        cf.Flags = CF_SCREENFONTS | CF_INITTOLOGFONTSTRUCT | CF_NOSIZESEL | CF_NOSTYLESEL | CF_NOVERTFONTS;
        if ChooseFontW(&mut cf) == 0 {
            if msgbox(hmain(), &tr("ui.font_reset"), MB_YESNO | MB_ICONQUESTION) == IDYES {
                appcfg::set_ext("ui_font", "");
                apply_ui_font();
            }
            return;
        }
        let name = from_wide(&lf.lfFaceName);
        appcfg::set_ext("ui_font", &name);
        apply_ui_font();
    }
}

/// mpv 內建的統計資訊（畫面上的 OSD 清單）。有 stats_plus 時用它的，沒有就用內建 stats
pub fn toggle_stats() {
    crate::music::on_toggle_stats();
    let m = mpv();
    // stats_plus 會把內建 stats 關掉（load-stats-overlay=no）
    if m.get_bool("load-stats-overlay") {
        m.cmd(&["script-binding", "stats/display-stats-toggle"]);
    } else {
        m.cmd(&["script-binding", "stats_plus/display-stats-toggle"]);
    }
}

// ───────────── 濾鏡快速切換、裁切、3D ─────────────

/// （語言鍵, 是否開啟）
pub fn quick_filters() -> Vec<(String, bool)> {
    crate::decfilt::FILTERS
        .iter()
        .map(|(name, opt, label, _)| (format!("pf.flt_{name}"), has_label(opt, label.trim_start_matches('@'))))
        .collect()
}

pub fn toggle_quick_filter(i: usize) {
    let Some((name, opt, label, body)) = crate::decfilt::FILTERS.get(i) else { return };
    let m = mpv();
    let on = has_label(opt, label.trim_start_matches('@'));
    let r = if on { m.command(&[opt, "remove", label]) } else { m.command(&[opt, "add", &format!("{label}:{body}")]) };
    match r {
        Ok(_) => osd(&format!("{}：{}", tr(&format!("pf.flt_{name}")), tr(if on { "qf.off" } else { "qf.on" }))),
        Err(e) => osd(&format!("{}：{e}", tr(&format!("pf.flt_{name}")))),
    }
}

/// （顯示名稱, 寬高比）
pub const CROP_RATIOS: &[(&str, f64)] = &[("16:9", 16.0 / 9.0), ("2.39:1（電影寬螢幕）", 2.39), ("21:9", 21.0 / 9.0), ("1.85:1", 1.85), ("4:3", 4.0 / 3.0)];

pub fn set_crop_ratio(i: Option<usize>) {
    let m = mpv();
    let Some(i) = i else {
        let _ = m.set_prop("video-crop", "");
        osd(&tr("crop.off"));
        return;
    };
    let (w, h) = (m.get_i64("video-params/w").unwrap_or(0) as f64, m.get_i64("video-params/h").unwrap_or(0) as f64);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = CROP_RATIOS[i].1;
    // 以顯示比例計算（考慮非正方形像素）
    let par = m.get_f64("video-params/par").unwrap_or(1.0).max(0.01);
    let disp = w * par / h;
    let (cw, ch) = if disp > r { ((h * r / par).round(), h) } else { (w, (w * par / r).round()) };
    let (x, y) = (((w - cw) / 2.0).round(), ((h - ch) / 2.0).round());
    let _ = m.set_prop("video-crop", &format!("{}x{}+{}+{}", cw as i64, ch as i64, x as i64, y as i64));
    osd(&trf("crop.set", &[CROP_RATIOS[i].0]));
}

/// 自動裁黑邊：暫時加上 cropdetect 偵測約 1.5 秒，再用 video-crop 裁掉（不必一直跑濾鏡）
pub fn auto_crop() {
    let m = mpv();
    let _ = m.set_prop("video-crop", "");
    if m.command(&["vf", "add", "@rscropdet:lavfi=[cropdetect=limit=24/255:round=2:reset=0]"]).is_err() {
        osd(&tr("crop.fail"));
        return;
    }
    osd(&tr("crop.detecting"));
    std::thread::spawn(|| {
        let m = mpv();
        let mut best: Option<(i64, i64, i64, i64)> = None;
        for _ in 0..8 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if let Some(md) = m.get_node("vf-metadata/rscropdet") {
                let g = |k: &str| md.get(k).and_then(|n| n.as_str()).and_then(|s| s.parse::<i64>().ok());
                if let (Some(w), Some(h), Some(x), Some(y)) = (g("lavfi.cropdetect.w"), g("lavfi.cropdetect.h"), g("lavfi.cropdetect.x"), g("lavfi.cropdetect.y")) {
                    best = Some((w, h, x, y));
                }
            }
        }
        m.cmd(&["vf", "remove", "@rscropdet"]);
        let (vw, vh) = (m.get_i64("video-params/w").unwrap_or(0), m.get_i64("video-params/h").unwrap_or(0));
        match best {
            Some((w, h, x, y)) if w > 0 && h > 0 && (w < vw - 4 || h < vh - 4) => {
                let _ = m.set_prop("video-crop", &format!("{w}x{h}+{x}+{y}"));
                m.cmd(&["show-text", &trf("crop.done", &[&format!("{w}×{h}")]), "2500"]);
            }
            Some(_) => m.cmd(&["show-text", &tr("crop.none"), "2500"]),
            None => m.cmd(&["show-text", &tr("crop.fail"), "2500"]),
        }
    });
}

/// （語言鍵, stereo3d 參數）
pub const STEREO_MODES: &[(&str, &str)] = &[
    ("s3d.sbs2d", "sbsl:ml"),
    ("s3d.tb2d", "abl:ml"),
    ("s3d.sbs_ana", "sbsl:arcd"),
    ("s3d.tb_ana", "abl:arcd"),
    ("s3d.sbs_half", "sbs2l:ml"),
];

thread_local! {
    static STEREO: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

pub fn stereo_mode() -> Option<usize> {
    STEREO.with(|c| c.get())
}

pub fn set_stereo(i: Option<usize>) {
    let m = mpv();
    if stereo_mode().is_some() {
        m.cmd(&["vf", "remove", "@rs3d"]);
    }
    STEREO.with(|c| c.set(None));
    let Some(i) = i else {
        osd(&tr("s3d.off"));
        return;
    };
    match m.command(&["vf", "add", &format!("@rs3d:lavfi=[stereo3d={}]", STEREO_MODES[i].1)]) {
        Ok(_) => {
            STEREO.with(|c| c.set(Some(i)));
            osd(&tr(STEREO_MODES[i].0));
        }
        Err(e) => osd(&format!("3D：{e}")),
    }
}
