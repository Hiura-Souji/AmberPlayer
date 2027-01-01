//! 開播規格角標：影片開始播放時在右上角顯示幾秒。
//! - 畫面：Dolby Vision（Profile）／HDR10+／HDR10／HLG，以及實際輸出（HDR 輸出／轉成 SDR）
//! - 聲音：Dolby Atmos／TrueHD／DTS:X…，以及原碼直通或電腦解碼
//!
//! 只用文字徽章，不放任何廠商的商標圖。一般 SDR、雙聲道的影片沒有值得提示的資訊，不顯示。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::tr;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

const OVERLAY: &str = "60";
/// 顯示多久（毫秒）
const SHOW_MS: u64 = 6000;
/// 有畫面之後至少等多久才出現（毫秒）
const START_MS: u64 = 900;
/// 目前這個檔案是否已經顯示過（每個檔案只自動顯示一次；拖動進度不再跳出來）
static SHOWN_GEN: AtomicU32 = AtomicU32::new(0);
static FILE_GEN: AtomicU32 = AtomicU32::new(1);
static HIDE_GEN: AtomicU32 = AtomicU32::new(0);
/// 角標現在是不是在畫面上
static VISIBLE: AtomicBool = AtomicBool::new(false);
/// 左上角的文字訊息（show-text）預計什麼時候結束（now_ms 的時間）；只記會伸到右上角的
static TEXT_UNTIL: AtomicU64 = AtomicU64::new(0);
/// 上一次畫出來的角標有多寬（還沒畫過是 0，用常見的寬度估）
static BLOCK_W: AtomicU32 = AtomicU32::new(0);
/// 等文字訊息結束最多等多久，免得訊息一直來角標就永遠不出現
const TEXT_WAIT_MAX_MS: u64 = 12_000;

fn now_ms() -> u64 {
    static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    T0.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

pub const MODES: &[&str] = &["off", "special", "always"];

/// off＝不顯示、special＝只在 HDR／杜比視界或環繞聲、無損音訊時、always＝每部片都顯示（預設）
pub fn mode() -> String {
    let v = appcfg::ext("fmt_badge", "always");
    match v.as_str() {
        // 早期版本存的是 yes／no
        "yes" => "always".into(),
        "no" => "off".into(),
        m if MODES.contains(&m) => v,
        _ => "always".into(),
    }
}

pub fn set_mode(v: &str) {
    appcfg::set_ext("fmt_badge", if MODES.contains(&v) { v } else { "always" });
    if v == "off" {
        hide();
    }
}

pub fn enabled() -> bool {
    mode() != "off"
}

/// 換檔：下一次有畫面時再顯示一次
pub fn on_file_loaded() {
    FILE_GEN.fetch_add(1, Ordering::AcqRel);
    hide();
}

/// 有畫面了（PlaybackRestart）：這個檔案還沒顯示過就顯示
pub fn on_playback_restart() {
    if !enabled() {
        return;
    }
    let gen = FILE_GEN.load(Ordering::Acquire);
    if SHOWN_GEN.swap(gen, Ordering::AcqRel) == gen {
        return;
    }
    std::thread::spawn(move || {
        // 輸出端的資訊（實際輸出的色彩、音訊輸出格式）要等一下才有，延後一點再讀；
        // 開檔時左上角的檔名太長、會伸到右上角的話，等它消失再出現，兩邊才不會疊在一起
        let start = now_ms();
        if !wait_texts(gen, start + START_MS.max(title_wait()), start + TEXT_WAIT_MAX_MS) {
            return;
        }
        let shown = show();
        let Some(kind) = hdr_tip_due(&read(mpv())) else { return };
        // 提醒是一大段字，和角標同時出現會互相蓋住，等角標收起來、別的訊息也結束再說
        let after = now_ms() + if shown { SHOW_MS + 300 } else { 0 };
        if wait_texts(gen, after, after + TEXT_WAIT_MAX_MS) {
            hdr_tip_show(kind);
        }
    });
}

/// 等到 `at`，而且左上角會擋到角標的文字訊息都結束（最晚等到 `latest`）。中途換檔回傳 false
fn wait_texts(gen: u32, at: u64, latest: u64) -> bool {
    loop {
        if FILE_GEN.load(Ordering::Acquire) != gen {
            return false;
        }
        let target = at.max(TEXT_UNTIL.load(Ordering::Acquire)).min(latest.max(at));
        let now = now_ms();
        if now >= target {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis((target - now).min(200)));
    }
}

/// 播放器自己要在畫面上顯示一段文字（show-text）。文字在左上角、字又大，長一點就會伸到右上角：
/// 角標還沒出現就等它結束，已經出現就先收起來，兩邊不要疊在一起。dur_ms＝None 時用 osd-duration
pub fn on_osd_text(m: &crate::mpv::Mpv, text: &str, dur_ms: Option<u64>) {
    if text.trim().is_empty() || !enabled() {
        return;
    }
    let fs = m.get_f64("osd-font-size").unwrap_or(30.0) * m.get_f64("osd-scale").unwrap_or(1.0);
    let pos = (m.get_str("osd-align-x").unwrap_or_default(), m.get_str("osd-align-y").unwrap_or_default());
    let block = match BLOCK_W.load(Ordering::Acquire) {
        0 => 320.0,
        w => w as f64,
    };
    if !text_hits(text, fs, m.get_f64("osd-margin-x").unwrap_or(16.0), (&pos.0, &pos.1), virtual_width(m), block) {
        return;
    }
    let dur = dur_ms.unwrap_or_else(|| m.get_f64("osd-duration").unwrap_or(1000.0) as u64);
    TEXT_UNTIL.fetch_max(now_ms() + dur + 200, Ordering::AcqRel);
    if VISIBLE.load(Ordering::Acquire) {
        hide();
    }
}

/// 開檔訊息（osd-playing-msg，預設是檔名）會擋到角標的話，要等多久（毫秒）才讓角標出現
fn title_wait() -> u64 {
    let m = mpv();
    let raw = m.get_str("osd-playing-msg").unwrap_or_default();
    if raw.trim().is_empty() || m.get_i64("osd-level").unwrap_or(1) < 1 {
        return 0;
    }
    let text = m.command_ret(&["expand-text", &raw]).and_then(|n| n.as_str().map(String::from)).unwrap_or(raw);
    let dur = match m.get_f64("osd-playing-msg-duration") {
        Some(d) if d > 0.0 => d,
        _ => m.get_f64("osd-duration").unwrap_or(1000.0),
    };
    let fs = m.get_f64("osd-font-size").unwrap_or(30.0) * m.get_f64("osd-scale").unwrap_or(1.0);
    let lines = labels(&read(m), mode() != "special");
    // 輸出端資訊還沒出來時先用常見的寬度估
    let block = if lines.is_empty() { 320.0 } else { block_width(&lines) };
    let pos = (m.get_str("osd-align-x").unwrap_or_default(), m.get_str("osd-align-y").unwrap_or_default());
    title_wait_ms(&text, fs, m.get_f64("osd-margin-x").unwrap_or(16.0), (&pos.0, &pos.1), dur, virtual_width(m), block)
}

/// 純計算，可測試。pos＝（osd-align-x, osd-align-y）
pub fn title_wait_ms(text: &str, fs: f64, margin_x: f64, pos: (&str, &str), dur_ms: f64, vw: f64, block_w: f64) -> u64 {
    if dur_ms > 0.0 && text_hits(text, fs, margin_x, pos, vw, block_w) {
        dur_ms as u64 + 200
    } else {
        0
    }
}

/// mpv 的文字訊息會不會伸到右上角的角標（純計算，可測試）
pub fn text_hits(text: &str, fs: f64, margin_x: f64, pos: (&str, &str), vw: f64, block_w: f64) -> bool {
    if text.trim().is_empty() || matches!(pos.1, "bottom" | "center") {
        return false;
    }
    // 字型不一定和角標一樣，估寬一點比較保險
    let w = text.lines().map(|l| text_width(l, fs)).fold(0.0, f64::max) * 1.15;
    let free = vw - RIGHT - block_w - 24.0;
    match pos.0 {
        "right" => true,
        "center" => (vw + w) / 2.0 > free,
        // 一行放不下會折行，折行後一樣佔滿整個寬度
        _ => margin_x + w > free,
    }
}

/// OSD 虛擬座標的寬度：高固定 720，寬依畫面比例（res_x=0 時 mpv 會自動換算）
fn virtual_width(m: &crate::mpv::Mpv) -> f64 {
    let (ow, oh) = (m.get_f64("osd-width").unwrap_or(1280.0), m.get_f64("osd-height").unwrap_or(720.0));
    if oh > 1.0 {
        720.0 * ow / oh
    } else {
        1280.0
    }
}

/// 立刻顯示一次（選單「顯示規格角標」用）；回傳有沒有東西可以顯示
pub fn show() -> bool {
    let m = mpv();
    let info = read(m);
    let lines = labels(&info, mode() != "special");
    if lines.is_empty() {
        return false;
    }
    // 右邊界在哪要自己算
    let face = crate::util::overlay_face();
    let style = crate::badgestyle::resolved();
    let (data, block) = if style == "classic" {
        (render_with(&lines, virtual_width(m), &face, &|t, fs, bold| measure(&face, t, fs, bold)), block_width(&lines))
    } else {
        // 規格牌、片頭字卡的英數字用比較像器材面板的字型；沒有這個字型就用一般的
        let latin = if crate::util::font_exists("Bahnschrift") { "Bahnschrift".to_string() } else { face.clone() };
        let ac = crate::theme::cur().accent;
        let accent = format!("{:02X}{:02X}{:02X}", ac & 0xff, (ac >> 8) & 0xff, (ac >> 16) & 0xff);
        let (as_is, pass_long, decode_long) = (tr("bd.as_is"), tr("bd.pass_long"), tr("bd.decode_long"));
        let ctx = crate::badgestyle::Ctx {
            vw: virtual_width(m),
            face: &face,
            latin: &latin,
            accent: &accent,
            width: &|f, t, fs, bold| measure(f, t, fs, bold),
            as_is: &as_is,
            pass_long: &pass_long,
            decode_long: &decode_long,
        };
        // fmt_badge_demo=yes（隱藏設定）：不管影片是什麼規格，都用一組範例內容來看樣式
        let its = if appcfg::ext("fmt_badge_demo", "") == "yes" { demo_items() } else { items(&info, mode() != "special") };
        crate::badgestyle::render(style, &its, &ctx)
    };
    m.cmd(&["osd-overlay", OVERLAY, "ass-events", &data, "0", "720", "30", "no", "no"]);
    BLOCK_W.store(block.ceil() as u32, Ordering::Release);
    VISIBLE.store(true, Ordering::Release);
    let gen = HIDE_GEN.fetch_add(1, Ordering::AcqRel) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(SHOW_MS));
        if HIDE_GEN.load(Ordering::Acquire) == gen {
            VISIBLE.store(false, Ordering::Release);
            mpv().cmd(&["osd-overlay", OVERLAY, "none", ""]);
        }
    });
    true
}

pub fn hdr_tip_on() -> bool {
    appcfg::ext_on("hdr_tip", true)
}

pub fn set_hdr_tip(on: bool) {
    appcfg::set_ext("hdr_tip", if on { "yes" } else { "no" });
}

/// 要不要提醒、提醒哪一種：
/// 1＝螢幕開著 HDR，設定卻把 HDR 片轉成 SDR；2＝螢幕支援 HDR，但 Windows 的 HDR 沒開
pub fn hdr_tip_kind(video_hdr: bool, out_hdr: Option<bool>, screen: Option<(bool, bool)>, hint: &str) -> u8 {
    if !video_hdr || out_hdr != Some(false) {
        return 0;
    }
    match screen {
        Some((true, true)) if hint == "no" => 1,
        Some((true, false)) if hint != "no" => 2,
        _ => 0,
    }
}

/// HDR 片開始播放時檢查一次：現在該不該提醒、提醒哪一種
fn hdr_tip_due(info: &Info) -> Option<u8> {
    if !hdr_tip_on() {
        return None;
    }
    let video_hdr = info.dv_profile > 0 || matches!(info.gamma.as_str(), "pq" | "hlg");
    if !video_hdr {
        return None;
    }
    let hint = mpv().get_str("target-colorspace-hint").unwrap_or_default();
    let kind = hdr_tip_kind(video_hdr, hdr_output(&info.out_gamma), crate::display::screen_hdr(), &hint);
    // 已經開了「自動開啟 Windows HDR」就不用提醒第二種
    if kind == 0 || (kind == 2 && crate::display::auto_hdr()) {
        return None;
    }
    Some(kind)
}

/// 每種提醒每次執行只出現一次
fn hdr_tip_show(kind: u8) {
    static SHOWN: AtomicU32 = AtomicU32::new(0);
    let bit = 1u32 << kind;
    if SHOWN.fetch_or(bit, Ordering::AcqRel) & bit != 0 {
        return;
    }
    mpv().cmd(&["show-text", &tr(if kind == 1 { "bd.tip_forced_sdr" } else { "bd.tip_hdr_off" }), "9000"]);
}

pub fn hide() {
    HIDE_GEN.fetch_add(1, Ordering::AcqRel);
    VISIBLE.store(false, Ordering::Release);
    mpv().cmd(&["osd-overlay", OVERLAY, "none", ""]);
}

/// 從 mpv 讀到的規格
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Info {
    /// 有影片軌（不是封面圖）
    pub video: bool,
    pub gamma: String,
    pub dv_profile: i64,
    pub hdr10plus: bool,
    /// 實際輸出的 gamma（video-target-params/gamma）；空白＝還不知道
    pub out_gamma: String,
    pub acodec: String,
    pub aprofile: String,
    /// 音軌聲道（例如 7.1、5.1(side)、stereo）
    pub achannels: String,
    pub achannel_count: i64,
    /// 音訊輸出格式（audio-out-params/format），spdif-* 表示原碼直通
    pub aout: String,
}

pub fn read(m: &crate::mpv::Mpv) -> Info {
    let mut i = Info::default();
    if let Some(tl) = m.get_node("track-list") {
        for t in tl.as_array() {
            if !t.get("selected").map(|n| n.is_on()).unwrap_or(false) {
                continue;
            }
            let s = |k: &str| t.get(k).and_then(|n| n.as_str()).unwrap_or("").to_string();
            match t.get("type").and_then(|n| n.as_str()).unwrap_or("") {
                "video" => {
                    if t.get("albumart").map(|n| n.is_on()).unwrap_or(false) || t.get("image").map(|n| n.is_on()).unwrap_or(false) {
                        continue;
                    }
                    i.video = true;
                    i.dv_profile = t.get("dolby-vision-profile").and_then(|n| n.as_i64()).unwrap_or(0);
                    i.hdr10plus = t.get("hdr10plus").map(|n| n.is_on()).unwrap_or(false);
                }
                "audio" => {
                    i.acodec = s("codec");
                    i.aprofile = s("codec-profile");
                    i.achannels = s("demux-channels");
                    i.achannel_count = t.get("demux-channel-count").and_then(|n| n.as_i64()).unwrap_or(0);
                }
                _ => {}
            }
        }
    }
    if let Some(vp) = m.get_node("video-params") {
        i.gamma = vp.get("gamma").and_then(|n| n.as_str()).unwrap_or("").to_string();
        // HDR10+ 的逐場景資料只有帶動態元數據的片子才有
        if vp.get("scene-max-r").is_some() && i.dv_profile == 0 {
            i.hdr10plus = true;
        }
    }
    i.out_gamma = m.get_str("video-target-params/gamma").unwrap_or_default();
    i.aout = m.get_str("audio-out-params/format").unwrap_or_default();
    i
}

/// 畫面規格的名稱；all＝一般 SDR 也顯示，否則 SDR 回傳 None
pub fn video_label(i: &Info, all: bool) -> Option<String> {
    if !i.video {
        return None;
    }
    if i.dv_profile > 0 {
        return Some(format!("Dolby Vision · Profile {}", i.dv_profile));
    }
    if i.hdr10plus {
        return Some("HDR10+".into());
    }
    match i.gamma.as_str() {
        "pq" => Some("HDR10".into()),
        "hlg" => Some("HLG".into()),
        "" => None,
        _ if all => Some("SDR".into()),
        _ => None,
    }
}

/// 來源資訊列用的短名稱：DV P7、HDR10+、HDR10、HLG、SDR
pub fn video_short(i: &Info) -> String {
    if i.dv_profile > 0 {
        return format!("DV P{}", i.dv_profile);
    }
    video_label(i, true).unwrap_or_default()
}

/// HDR 片實際怎麼輸出：Some(true)＝HDR 輸出、Some(false)＝轉成 SDR、None＝還不知道
pub fn hdr_output(out_gamma: &str) -> Option<bool> {
    match out_gamma {
        "" => None,
        "pq" | "hlg" => Some(true),
        _ => Some(false),
    }
}

/// 聲道數寫成 7.1／5.1 這種大家看得懂的樣子
pub fn channels_text(layout: &str, count: i64) -> String {
    let base = layout.split('(').next().unwrap_or("").trim();
    match base {
        "mono" | "1.0" => "1.0".into(),
        "stereo" | "2.0" => "2.0".into(),
        "" => match count {
            1 => "1.0".into(),
            2 => "2.0".into(),
            6 => "5.1".into(),
            8 => "7.1".into(),
            n if n > 0 => format!("{n}ch"),
            _ => String::new(),
        },
        b if b.chars().next().is_some_and(|c| c.is_ascii_digit()) => b.to_string(),
        _ => match count {
            6 => "5.1".into(),
            8 => "7.1".into(),
            n if n > 0 => format!("{n}ch"),
            _ => String::new(),
        },
    }
}

/// 聲音規格拆開：（名稱, 聲道, 是不是值得特別提示的格式）。all 的意思同 audio_label
pub fn audio_parts(i: &Info, all: bool) -> Option<(String, String, bool)> {
    let codec = i.acodec.to_ascii_lowercase();
    let prof = i.aprofile.to_ascii_lowercase();
    let ch = channels_text(&i.achannels, i.achannel_count);
    let atmos = prof.contains("atmos");
    let multi = i.achannel_count > 2;
    // （名稱, 是不是「值得特別提示」的格式）
    let (name, special) = match codec.as_str() {
        "truehd" if atmos => ("Dolby Atmos · TrueHD", true),
        "truehd" => ("Dolby TrueHD", true),
        "mlp" => ("MLP", true),
        "eac3" if atmos => ("Dolby Atmos · DD+", true),
        "eac3" => ("Dolby Digital Plus", true),
        "ac3" => ("Dolby Digital", true),
        "ac4" => ("Dolby AC-4", true),
        "dts" => (
            if prof.contains("dts:x") || prof.contains("dts-x") || prof.contains("dtsx") {
                "DTS:X"
            } else if prof.contains("ma") {
                "DTS-HD MA"
            } else if prof.contains("hra") || prof.contains("hd") {
                "DTS-HD HRA"
            } else {
                "DTS"
            },
            true,
        ),
        "mpegh_3d_audio" => ("MPEG-H 3D Audio", true),
        // 無損：多聲道才算特別
        "flac" => ("FLAC", multi),
        "alac" => ("ALAC", multi),
        "wavpack" => ("WavPack", multi),
        "ape" => ("APE", multi),
        c if c.starts_with("pcm") => ("PCM", multi),
        "wmalossless" => ("WMA Lossless", multi),
        c if c.starts_with("wma") => ("WMA", false),
        "opus" => ("Opus", false),
        "aac" | "aac_latm" => ("AAC", false),
        "vorbis" => ("Vorbis", false),
        "mp3" | "mp3float" => ("MP3", false),
        "mp2" => ("MP2", false),
        _ => return None,
    };
    if !all && !special {
        return None;
    }
    Some((name.to_string(), ch, special))
}

/// 聲音規格的名稱。all＝所有格式都顯示；否則只顯示杜比、DTS 和多聲道無損，一般的雙聲道 AAC／MP3 回傳 None
pub fn audio_label(i: &Info, all: bool) -> Option<String> {
    audio_parts(i, all).map(|(name, ch, _)| if ch.is_empty() { name } else { format!("{name} {ch}") })
}

/// 是不是原碼直通
pub fn is_passthrough(aout: &str) -> bool {
    aout.starts_with("spdif")
}

/// 要顯示的徽章：（主要文字, 補充文字）
pub fn labels(i: &Info, all: bool) -> Vec<(String, String)> {
    let mut v = Vec::new();
    if let Some(name) = video_label(i, all) {
        // 實際輸出方式只對 HDR 片有意義
        let sub = if name == "SDR" {
            String::new()
        } else {
            match hdr_output(&i.out_gamma) {
                Some(true) => tr("bd.out_hdr"),
                Some(false) => tr("bd.out_sdr"),
                None => String::new(),
            }
        };
        v.push((name, sub));
    }
    if let Some(name) = audio_label(i, all) {
        let sub = if i.aout.is_empty() {
            String::new()
        } else if is_passthrough(&i.aout) {
            tr("bd.pass")
        } else {
            tr("bd.decode")
        };
        v.push((name, sub));
    }
    v
}

/// 規格的類別：決定各種樣式用哪個顏色
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cat {
    /// HDR 家族（杜比視界、HDR10+、HDR10、HLG）
    Hdr,
    /// 環繞或多聲道無損音訊
    Surround,
    /// 一般規格（SDR、雙聲道 AAC…）
    Plain,
}

/// 一個規格角標的內容（各種樣式共用）
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// true＝畫面、false＝聲音
    pub video: bool,
    /// Dolby Vision、HDR10+、Dolby Atmos · TrueHD…
    pub name: String,
    /// Profile 8、7.1
    pub detail: String,
    /// 實際輸出方式（HDR 輸出／轉成 SDR／原碼直通／電腦解碼）；空白＝沒有可說的
    pub out: String,
    pub cat: Cat,
    /// 原樣輸出（綠色）；false＝有經過轉換（黃色）：HDR 轉成 SDR、環繞聲由電腦解碼
    pub ok: bool,
    pub passthrough: bool,
}

/// 和 labels 同樣的內容，拆成各欄位給新樣式用
pub fn items(i: &Info, all: bool) -> Vec<Item> {
    let mut v = Vec::new();
    if let Some(label) = video_label(i, all) {
        let (name, detail) = match label.split_once(" · ") {
            Some((a, b)) => (a.to_string(), b.to_string()),
            None => (label.clone(), String::new()),
        };
        let sdr = label == "SDR";
        let hdr_out = hdr_output(&i.out_gamma);
        let out = if sdr {
            String::new()
        } else {
            match hdr_out {
                Some(true) => tr("bd.out_hdr"),
                Some(false) => tr("bd.out_sdr"),
                None => String::new(),
            }
        };
        v.push(Item { video: true, name, detail, out, cat: if sdr { Cat::Plain } else { Cat::Hdr }, ok: sdr || hdr_out != Some(false), passthrough: false });
    }
    if let Some((name, ch, special)) = audio_parts(i, all) {
        let pass = is_passthrough(&i.aout);
        let out = if i.aout.is_empty() {
            String::new()
        } else if pass {
            tr("bd.pass")
        } else {
            tr("bd.decode")
        };
        let cat = if special { Cat::Surround } else { Cat::Plain };
        v.push(Item { video: false, name, detail: ch, out, cat, ok: pass || cat == Cat::Plain || i.aout.is_empty(), passthrough: pass });
    }
    v
}

/// 看樣式用的範例內容：杜比視界＋Atmos 直通
fn demo_items() -> Vec<Item> {
    vec![
        Item { video: true, name: "Dolby Vision".into(), detail: "Profile 8".into(), out: tr("bd.out_hdr"), cat: Cat::Hdr, ok: true, passthrough: false },
        Item { video: false, name: "Dolby Atmos".into(), detail: "7.1".into(), out: tr("bd.pass"), cat: Cat::Surround, ok: true, passthrough: true },
    ]
}

/// 估計文字寬度（720 高的座標系、指定字級）。
/// ASS 的字級是整行高度，實際字寬大約是字級的七成：中日韓字約 0.74、英數約 0.44；寧可估寬一點，免得字超出底框
pub fn text_width(s: &str, fs: f64) -> f64 {
    s.chars()
        .map(|c| match c {
            ' ' => 0.22,
            '·' => 0.60,
            '.' | ':' | ',' | '/' | '(' | ')' | '\'' | 'i' | 'l' | 'I' | '1' => 0.30,
            c if c.is_ascii() => 0.46,
            _ => 0.74,
        })
        .sum::<f64>()
        * fs
}

fn esc(s: &str) -> String {
    s.replace('\\', "＼").replace('{', "｛").replace('}', "｝")
}

/// 圓角矩形（ASS 向量圖）
fn round_rect(w: f64, h: f64, r: f64) -> String {
    let (w, h, r) = (w.round(), h.round(), r.round());
    format!(
        "m {r} 0 l {a} 0 b {w} 0 {w} 0 {w} {r} l {w} {b} b {w} {h} {w} {h} {a} {h} l {r} {h} b 0 {h} 0 {h} 0 {b} l 0 {r} b 0 0 0 0 {r} 0",
        a = w - r,
        b = h - r
    )
}

const FS: f64 = 24.0;
const SUB_FS: f64 = 19.0;
const PAD: f64 = 16.0;
const RIGHT: f64 = 28.0;

fn badge_width(main: &str, sub: &str) -> f64 {
    let sep = if sub.is_empty() { 0.0 } else { 14.0 };
    PAD * 2.0 + text_width(main, FS) + sep + text_width(sub, SUB_FS)
}

/// 整疊角標裡最寬的一個有多寬
pub fn block_width(lines: &[(String, String)]) -> f64 {
    lines.iter().map(|(m, s)| badge_width(m, s)).fold(0.0, f64::max)
}

/// 文字實際有多寬（720 高座標系的單位）：用同一個字型去量，量不到時用估的
pub fn measure(face: &str, text: &str, fs: f64, bold: bool) -> f64 {
    match crate::util::text_width_em(face, text, bold) {
        Some(w) if w > 0.0 => w * fs,
        _ => text_width(text, fs),
    }
}

/// 畫成 ASS（字寬用估的；測試用）
#[cfg(test)]
pub fn render(lines: &[(String, String)], vw: f64) -> String {
    render_with(lines, vw, "", &|t, fs, _| text_width(t, fs))
}

/// 畫成 ASS：右上角由上往下排，每個徽章一個深色圓角底、白色粗體字，補充文字用淡色。
/// face＝字型（空的＝用 OSD 字型）；width(文字, 字級, 粗體)＝這段文字有多寬
pub fn render_with(lines: &[(String, String)], vw: f64, face: &str, width: &dyn Fn(&str, f64, bool) -> f64) -> String {
    const H: f64 = 40.0;
    const GAP: f64 = 8.0;
    const TOP: f64 = 26.0;
    let fnt = if face.is_empty() { String::new() } else { format!("\\fn{}", esc(face)) };
    let mut out = Vec::new();
    for (n, (main, sub)) in lines.iter().enumerate() {
        // 補充文字前面有兩個空白，一起量
        let sub_w = if sub.is_empty() { 0.0 } else { width(&format!("  {sub}"), SUB_FS, false) };
        let w = (PAD * 2.0 + width(main, FS, true) + sub_w).ceil();
        let y = TOP + n as f64 * (H + GAP);
        // 底
        out.push(format!(
            "{{\\an9\\pos({x},{y})\\bord0\\shad0\\1c&H1A1614&\\1a&H38&\\p1}}{shape}{{\\p0}}",
            x = (vw - RIGHT).round(),
            y = y,
            shape = round_rect(w, H, 10.0)
        ));
        // 字（右對齊在底的右內緣）
        let subtxt = if sub.is_empty() { String::new() } else { format!("{{\\b0\\fs{SUB_FS}\\1c&HC8C8C8&}}  {}", esc(sub)) };
        out.push(format!(
            "{{\\an6\\pos({x},{cy})\\bord0\\shad0{fnt}\\b1\\fs{FS}\\1c&HFFFFFF&}}{}{}",
            esc(main),
            subtxt,
            x = (vw - RIGHT - PAD).round(),
            cy = y + H / 2.0
        ));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> Info {
        Info { video: true, ..Default::default() }
    }

    #[test]
    fn plain_sdr_stereo() {
        let i = Info { gamma: "bt.1886".into(), acodec: "aac".into(), achannels: "stereo".into(), achannel_count: 2, ..info() };
        // 「只在特別的時候」：一般影片什麼都不顯示
        assert_eq!(video_label(&i, false), None);
        assert_eq!(audio_label(&i, false), None);
        // 「一律顯示」
        assert_eq!(video_label(&i, true).as_deref(), Some("SDR"));
        assert_eq!(audio_label(&i, true).as_deref(), Some("AAC 2.0"));
        // 還沒有畫面資訊時不要亂標成 SDR
        assert_eq!(video_label(&Info { gamma: String::new(), ..info() }, true), None);
    }

    #[test]
    fn video_formats() {
        for all in [false, true] {
            assert_eq!(video_label(&Info { gamma: "pq".into(), ..info() }, all).as_deref(), Some("HDR10"));
            assert_eq!(video_label(&Info { gamma: "hlg".into(), ..info() }, all).as_deref(), Some("HLG"));
            assert_eq!(video_label(&Info { gamma: "pq".into(), hdr10plus: true, ..info() }, all).as_deref(), Some("HDR10+"));
            // 杜比視界優先於底層的 HDR10
            assert_eq!(video_label(&Info { gamma: "pq".into(), dv_profile: 7, ..info() }, all).as_deref(), Some("Dolby Vision · Profile 7"));
            // 只有封面圖的音樂檔不顯示畫面規格
            assert_eq!(video_label(&Info { video: false, gamma: "pq".into(), ..Default::default() }, all), None);
        }
    }

    #[test]
    fn hdr_reminders() {
        // 螢幕開著 HDR、設定寫死轉 SDR
        assert_eq!(hdr_tip_kind(true, Some(false), Some((true, true)), "no"), 1);
        // 螢幕支援 HDR 但系統沒開
        assert_eq!(hdr_tip_kind(true, Some(false), Some((true, false)), "auto"), 2);
        assert_eq!(hdr_tip_kind(true, Some(false), Some((true, false)), "yes"), 2);
        // 使用者自己選了一律轉 SDR、螢幕也沒開 HDR：不囉嗦
        assert_eq!(hdr_tip_kind(true, Some(false), Some((true, false)), "no"), 0);
        // 螢幕根本不支援 HDR：轉 SDR 是正常的
        assert_eq!(hdr_tip_kind(true, Some(false), Some((false, false)), "auto"), 0);
        assert_eq!(hdr_tip_kind(true, Some(false), None, "auto"), 0);
        // 已經是 HDR 輸出、還不知道輸出方式、或不是 HDR 片：不提醒
        assert_eq!(hdr_tip_kind(true, Some(true), Some((true, true)), "auto"), 0);
        assert_eq!(hdr_tip_kind(true, None, Some((true, true)), "no"), 0);
        assert_eq!(hdr_tip_kind(false, Some(false), Some((true, true)), "no"), 0);
    }

    #[test]
    fn output_side() {
        assert_eq!(hdr_output("pq"), Some(true));
        assert_eq!(hdr_output("bt.1886"), Some(false));
        assert_eq!(hdr_output("srgb"), Some(false));
        assert_eq!(hdr_output(""), None);
    }

    #[test]
    fn audio_formats() {
        let a = |codec: &str, prof: &str, ch: &str, n: i64, all: bool| audio_label(&Info { acodec: codec.into(), aprofile: prof.into(), achannels: ch.into(), achannel_count: n, ..info() }, all);
        for all in [false, true] {
            assert_eq!(a("truehd", "Dolby TrueHD + Dolby Atmos", "7.1", 8, all).as_deref(), Some("Dolby Atmos · TrueHD 7.1"));
            assert_eq!(a("truehd", "", "5.1(side)", 6, all).as_deref(), Some("Dolby TrueHD 5.1"));
            assert_eq!(a("eac3", "Dolby Digital Plus + Dolby Atmos", "5.1(side)", 6, all).as_deref(), Some("Dolby Atmos · DD+ 5.1"));
            assert_eq!(a("ac3", "", "stereo", 2, all).as_deref(), Some("Dolby Digital 2.0"));
            assert_eq!(a("dts", "DTS-HD MA + DTS:X", "7.1", 8, all).as_deref(), Some("DTS:X 7.1"));
            assert_eq!(a("dts", "DTS-HD MA", "5.1(side)", 6, all).as_deref(), Some("DTS-HD MA 5.1"));
            assert_eq!(a("dts", "DTS-HD HRA", "7.1", 8, all).as_deref(), Some("DTS-HD HRA 7.1"));
            assert_eq!(a("dts", "DTS", "5.1(side)", 6, all).as_deref(), Some("DTS 5.1"));
            assert_eq!(a("flac", "", "5.1", 6, all).as_deref(), Some("FLAC 5.1"));
            assert_eq!(a("mpegh_3d_audio", "", "5.1", 6, all).as_deref(), Some("MPEG-H 3D Audio 5.1"));
        }
        // 一般格式只在「一律顯示」時出現
        for (codec, name) in [("flac", "FLAC"), ("alac", "ALAC"), ("pcm_s16le", "PCM"), ("wavpack", "WavPack"), ("ape", "APE"), ("wmav2", "WMA"), ("wmapro", "WMA"), ("opus", "Opus"), ("aac", "AAC"), ("vorbis", "Vorbis"), ("mp3", "MP3")] {
            assert_eq!(a(codec, "", "stereo", 2, false), None, "{codec}");
            assert_eq!(a(codec, "", "stereo", 2, true), Some(format!("{name} 2.0")), "{codec}");
        }
        // 不認得的編碼不顯示
        assert_eq!(a("somethingnew", "", "stereo", 2, true), None);
    }

    #[test]
    fn channel_names() {
        assert_eq!(channels_text("7.1", 8), "7.1");
        assert_eq!(channels_text("5.1(side)", 6), "5.1");
        assert_eq!(channels_text("stereo", 2), "2.0");
        assert_eq!(channels_text("", 6), "5.1");
        assert_eq!(channels_text("unknown12", 12), "12ch");
        assert_eq!(channels_text("", 0), "");
    }

    #[test]
    fn passthrough_detection() {
        assert!(is_passthrough("spdif-truehd"));
        assert!(is_passthrough("spdif-eac3"));
        assert!(!is_passthrough("floatp"));
        assert!(!is_passthrough(""));
    }

    /// 手動檢查用：把範例徽章的 ASS 寫到檔案（cargo test -- --ignored dump_badge）
    #[test]
    #[ignore]
    fn dump_badge() {
        let s = render(&[("Dolby Vision · Profile 7".into(), "HDR 輸出".into()), ("Dolby Atmos · TrueHD 7.1".into(), "原碼直通".into())], 1280.0);
        std::fs::write("badge_events.txt", s).unwrap();
    }

    #[test]
    fn long_title_delays_badges() {
        let block = block_width(&[("HDR10".into(), "轉成 SDR".into()), ("Dolby Digital 5.1".into(), "電腦解碼".into())]);
        assert!(block > 200.0 && block < 420.0, "{block}");
        let top_left = ("left", "top");
        // 短檔名碰不到右上角：不用等
        assert_eq!(title_wait_ms("HDR10_AC3_5.1.mkv", 55.0, 16.0, top_left, 3000.0, 1280.0, block), 0);
        // 長檔名會伸過去（或折行佔滿整排）：等開檔訊息結束
        assert_eq!(title_wait_ms("[Group] Some Long Anime Title - 02 [1080p][HEVC][CHT].mkv", 55.0, 16.0, top_left, 3000.0, 1280.0, block), 3200);
        // 視窗窄的時候短檔名也會碰到
        assert_eq!(title_wait_ms("HDR10_AC3_5.1.mkv", 55.0, 16.0, top_left, 3000.0, 640.0, block), 3200);
        // 沒有開檔訊息、訊息在下面：不用等
        assert_eq!(title_wait_ms("", 55.0, 16.0, top_left, 3000.0, 1280.0, block), 0);
        assert_eq!(title_wait_ms("很長很長很長很長很長很長很長很長很長很長很長很長的檔名.mkv", 55.0, 16.0, ("left", "bottom"), 3000.0, 1280.0, block), 0);
        // 訊息靠右：一定會碰到
        assert_eq!(title_wait_ms("a.mkv", 30.0, 16.0, ("right", "top"), 1000.0, 1280.0, block), 1200);
        // 置中：夠短就不會
        assert_eq!(title_wait_ms("a.mkv", 30.0, 16.0, ("center", "top"), 1000.0, 1280.0, block), 0);
        // 播放器自己的提示：短的不用讓，長的（情境模式那種一整行）要讓
        assert!(!text_hits("已靜音", 55.0, 16.0, top_left, 1280.0, block));
        assert!(text_hits("自動套用「動畫」模式：去色帶、流暢播放（右鍵 › 情境模式 可切換）", 55.0, 16.0, top_left, 1280.0, block));
        // 多行訊息看最長的那一行
        assert!(!text_hits("短\n也短", 55.0, 16.0, top_left, 1280.0, block));
    }

    #[test]
    fn render_escapes_and_stacks() {
        let s = render(&[("HDR10".into(), "x{y}".into()), ("DTS 5.1".into(), String::new())], 1280.0);
        // 每個徽章兩行（底＋字）
        assert_eq!(s.lines().count(), 4);
        // 文字裡的大括號不能變成 ASS 標籤
        assert!(!s.contains("x{y}"));
        assert!(s.contains("x｛y｝"));
        // 第二個徽章在第一個下面
        assert!(s.contains("\\pos(1252,26)") && s.contains("\\pos(1252,74)"));
    }
}
