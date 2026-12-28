//! 投放前的判斷與轉檔：電視（DLNA）或 Chromecast 不能直接播的檔案，用 FFmpeg 邊轉邊送。
//! 影像能照用時只換包裝、只轉聲音；真的不行（或要把字幕燒進畫面）才整個重新編碼。
//! 轉檔的串流只開放目前投放的那一個檔案，網址帶每次不同的隨機金鑰。

use crate::app::mpv;
use crate::appcfg;
use crate::update::Hidden;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Dlna,
    Chromecast,
}

/// 投放對象的能力
#[derive(Clone, Debug, PartialEq)]
pub struct Caps {
    pub kind: Kind,
    /// Chromecast：較新的機種（Ultra、Google TV、電視內建），能播 HEVC／VP9／4K
    pub rich: bool,
    /// DLNA：電視自己列出能收的格式（小寫）；不知道就是空的
    pub sink: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Plan {
    /// 原檔直接送
    Direct,
    /// 影像照抄，只換包裝；audio 為 true 時聲音轉成 AAC
    Remux { audio: bool },
    /// 影像、聲音都重新編碼
    Full,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Sub {
    /// 外掛字幕檔
    File(String),
    /// 內嵌文字字幕：第幾條字幕軌（從 0 起算，只算字幕軌）；ass 表示本身帶樣式
    Text { index: usize, ass: bool },
    /// 內嵌圖形字幕（PGS、VobSub）：串流編號
    Bitmap(i64),
}

/// 目前播放中的檔案長什麼樣
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// 副檔名（小寫）
    pub ext: String,
    /// 影像編碼；空的表示純音訊
    pub vcodec: String,
    pub acodec: String,
    pub height: i64,
    pub ten_bit: bool,
    pub hdr: bool,
    /// 影像、聲音在檔案裡的串流編號（-1＝不知道）
    pub v_idx: i64,
    pub a_idx: i64,
    /// 顯示中的字幕
    pub sub: Option<Sub>,
    /// 播放器的字幕字型（沒有樣式的字幕燒進畫面時用）
    pub sub_font: String,
}

// ───────────── 設定 ─────────────

pub const MODES: [&str; 3] = ["auto", "always", "never"];
pub const CAPS: [i64; 3] = [720, 1080, 2160];

/// 轉檔時機：auto（播不了才轉）／always／never
pub fn mode() -> String {
    let m = appcfg::ext("cast_tx", "auto");
    if MODES.contains(&m.as_str()) {
        m
    } else {
        "auto".into()
    }
}

pub fn set_mode(m: &str) {
    appcfg::set_ext("cast_tx", m);
}

/// 投放時把顯示中的字幕燒進畫面
pub fn burn() -> bool {
    appcfg::ext("cast_burn", "yes") != "no"
}

pub fn toggle_burn() {
    appcfg::set_ext("cast_burn", if burn() { "no" } else { "yes" });
}

/// 重新編碼時的畫面高度上限
pub fn cap() -> i64 {
    let c = appcfg::ext("cast_height", "1080").parse().unwrap_or(1080);
    if CAPS.contains(&c) {
        c
    } else {
        1080
    }
}

pub fn set_cap(c: i64) {
    appcfg::set_ext("cast_height", &c.to_string());
}

// ───────────── 讀取目前檔案的資訊（主執行緒） ─────────────

const BITMAP_SUBS: [&str; 4] = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"];
const TEXT_SUB_EXT: [&str; 6] = ["srt", "ass", "ssa", "vtt", "sub", "smi"];

pub fn probe(path: &str) -> Info {
    let m = mpv();
    let s = |k: &str| m.get_str(k).unwrap_or_default();
    let image = m.get_bool("current-tracks/video/image") || m.get_bool("current-tracks/video/albumart");
    let vcodec = if image { String::new() } else { s("current-tracks/video/codec") };
    let pix = format!("{} {}", s("video-params/pixelformat"), s("video-params/hw-pixelformat"));
    let mut sub = None;
    if m.get_bool("sub-visibility") && m.get_i64("current-tracks/sub/id").is_some() {
        let codec = s("current-tracks/sub/codec");
        if m.get_bool("current-tracks/sub/external") {
            let f = s("current-tracks/sub/external-filename");
            if !f.contains("://") && TEXT_SUB_EXT.contains(&crate::util::file_ext(&f).as_str()) && Path::new(&f).is_file() {
                sub = Some(Sub::File(f));
            }
        } else if let Some(ff) = m.get_i64("current-tracks/sub/ff-index") {
            if BITMAP_SUBS.contains(&codec.as_str()) {
                sub = Some(Sub::Bitmap(ff));
            } else {
                // 這條字幕是檔案裡的第幾條字幕軌
                let n = m.get_i64("track-list/count").unwrap_or(0);
                let index = (0..n)
                    .filter(|i| {
                        s(&format!("track-list/{i}/type")) == "sub"
                            && !m.get_bool(&format!("track-list/{i}/external"))
                            && m.get_i64(&format!("track-list/{i}/ff-index")).is_some_and(|x| x < ff)
                    })
                    .count();
                sub = Some(Sub::Text { index, ass: codec == "ass" || codec == "ssa" });
            }
        }
    }
    Info {
        ext: crate::util::file_ext(path.split('?').next().unwrap_or(path)),
        acodec: s("current-tracks/audio/codec"),
        height: if vcodec.is_empty() { 0 } else { m.get_i64("current-tracks/video/demux-h").or_else(|| m.get_i64("video-params/h")).unwrap_or(0) },
        ten_bit: ["10", "12", "16"].iter().any(|b| pix.contains(b)),
        hdr: matches!(s("video-params/gamma").as_str(), "pq" | "hlg"),
        v_idx: m.get_i64("current-tracks/video/ff-index").unwrap_or(-1),
        // 外掛音軌在別的檔案裡，編號對不上：改用影片檔自己的第一條聲音
        a_idx: if m.get_bool("current-tracks/audio/external") { -1 } else { m.get_i64("current-tracks/audio/ff-index").unwrap_or(-1) },
        sub,
        sub_font: s("sub-font"),
        vcodec,
    }
}

// ───────────── 判斷：直接送、換包裝，還是重新編碼 ─────────────

/// 這種容器電視收不收
fn container_ok(c: &Caps, ext: &str) -> bool {
    match c.kind {
        Kind::Chromecast => matches!(ext, "mp4" | "m4v" | "webm"),
        Kind::Dlna => {
            let mimes: &[&str] = match ext {
                "mp4" | "m4v" => &["video/mp4"],
                "mkv" => &["video/x-matroska", "video/x-mkv"],
                "ts" | "m2ts" | "mts" | "mpg" | "mpeg" => &["video/mpeg", "video/mp2t", "video/vnd.dlna.mpeg-tts"],
                "avi" => &["video/avi", "video/x-msvideo", "video/divx"],
                "mov" => &["video/quicktime"],
                "webm" => &["video/webm"],
                "wmv" => &["video/x-ms-wmv"],
                _ => return false,
            };
            // 電視沒列清單就照老樣子送；有列就照它說的
            c.sink.is_empty() || c.sink.contains("http-get:*:*:") || mimes.iter().any(|m| c.sink.contains(m))
        }
    }
}

/// 影像編碼電視在原本的包裝裡播不播得了
fn video_direct_ok(c: &Caps, i: &Info) -> bool {
    let v = i.vcodec.as_str();
    match c.kind {
        Kind::Dlna => match v {
            "h264" => !i.ten_bit,
            "hevc" | "mpeg2video" | "mpeg1video" | "mpeg4" | "vc1" | "wmv3" | "vp9" | "av1" => true,
            _ => false,
        },
        Kind::Chromecast => match v {
            "h264" => !i.ten_bit && (c.rich || i.height <= 1080),
            "vp8" => true,
            "hevc" | "vp9" => c.rich,
            _ => false,
        },
    }
}

/// 影像能不能照抄進轉檔用的包裝（DLNA：MPEG-TS；Chromecast：分段 MP4）
fn video_copy_ok(c: &Caps, i: &Info) -> bool {
    let v = i.vcodec.as_str();
    match c.kind {
        Kind::Dlna => (v == "h264" && !i.ten_bit) || v == "hevc" || v == "mpeg2video",
        Kind::Chromecast => video_direct_ok(c, i) && v != "vp8",
    }
}

fn audio_ok(c: &Caps, a: &str) -> bool {
    match c.kind {
        Kind::Dlna => matches!(a, "aac" | "mp3" | "ac3" | "eac3" | "mp2"),
        Kind::Chromecast => matches!(a, "aac" | "mp3" | "opus" | "vorbis" | "flac"),
    }
}

fn audio_file_ok(c: &Caps, ext: &str) -> bool {
    match c.kind {
        Kind::Chromecast => matches!(ext, "mp3" | "m4a" | "aac" | "flac" | "wav" | "ogg" | "opus"),
        Kind::Dlna => {
            let mimes: &[&str] = match ext {
                "mp3" => &["audio/mpeg", "audio/mp3"],
                "m4a" | "aac" => &["audio/mp4", "audio/aac", "audio/x-m4a", "audio/vnd.dlna.adts"],
                "flac" => &["audio/flac", "audio/x-flac"],
                "wav" => &["audio/wav", "audio/x-wav", "audio/l16"],
                "wma" => &["audio/x-ms-wma"],
                "ogg" => &["audio/ogg", "audio/x-ogg"],
                _ => return false,
            };
            c.sink.is_empty() || c.sink.contains("http-get:*:*:") || mimes.iter().any(|m| c.sink.contains(m))
        }
    }
}

/// 決定怎麼送。mode：auto／always／never；want_burn：使用者要把字幕燒進畫面
pub fn plan(c: &Caps, mode: &str, want_burn: bool, i: &Info) -> Plan {
    if mode == "never" {
        return Plan::Direct;
    }
    if mode == "always" {
        return Plan::Full;
    }
    if i.vcodec.is_empty() {
        return if audio_file_ok(c, &i.ext) { Plan::Direct } else { Plan::Full };
    }
    if want_burn && i.sub.is_some() {
        return Plan::Full;
    }
    let a_ok = i.acodec.is_empty() || audio_ok(c, &i.acodec);
    if video_direct_ok(c, i) && a_ok && container_ok(c, &i.ext) {
        Plan::Direct
    } else if video_copy_ok(c, i) {
        Plan::Remux { audio: !a_ok }
    } else {
        Plan::Full
    }
}

// ───────────── FFmpeg 指令 ─────────────

/// 一次轉檔工作
#[derive(Clone, Debug)]
pub struct Job {
    pub key: String,
    pub input: String,
    /// 從第幾秒開始
    pub start: f64,
    pub plan: Plan,
    pub kind: Kind,
    pub info: Info,
    pub cap: i64,
    /// 影像編碼器：libx264／h264_nvenc／h264_qsv／h264_amf
    pub enc: String,
    /// FFmpeg 有沒有 zscale（HDR 轉 SDR 用）
    pub zscale: bool,
}

impl Job {
    pub fn audio_only(&self) -> bool {
        self.info.vcodec.is_empty()
    }
    /// 串流的檔名（網址最後一段）
    pub fn file_name(&self) -> &'static str {
        match (self.audio_only(), self.kind) {
            (true, _) => "audio.mp3",
            (false, Kind::Dlna) => "video.ts",
            (false, Kind::Chromecast) => "video.mp4",
        }
    }
    pub fn mime(&self) -> &'static str {
        match (self.audio_only(), self.kind) {
            (true, _) => "audio/mpeg",
            (false, Kind::Dlna) => "video/mpeg",
            (false, Kind::Chromecast) => "video/mp4",
        }
    }
}

/// 濾鏡選項值的跳脫（第一層）
fn esc_value(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if matches!(c, '\\' | ':' | '\'') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// 濾鏡圖的跳脫（第二層）
fn esc_graph(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if matches!(c, '\\' | '\'' | ',' | '[' | ']' | ';') {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// 檔案路徑放進濾鏡字串
fn filter_path(p: &str) -> String {
    esc_graph(&esc_value(&p.replace('\\', "/")))
}

/// 燒字幕的濾鏡（文字字幕）
fn sub_filter(j: &Job) -> Option<String> {
    let (file, extra, styled) = match j.info.sub.as_ref()? {
        Sub::File(f) => (f.clone(), String::new(), matches!(crate::util::file_ext(f).as_str(), "ass" | "ssa")),
        Sub::Text { index, ass } => (j.input.clone(), format!(":si={index}"), *ass),
        Sub::Bitmap(_) => return None,
    };
    let mut f = format!("subtitles=filename={}{extra}", filter_path(&file));
    if !styled && !j.info.sub_font.is_empty() {
        f.push_str(&format!(":force_style={}", esc_graph(&esc_value(&format!("FontName={}", j.info.sub_font)))));
    }
    // 從中間開始時，先把時間加回去再上字幕，字幕才對得上
    Some(if j.start > 0.5 { format!("setpts=PTS+{:.3}/TB,{f},setpts=PTS-STARTPTS", j.start) } else { f })
}

/// 影像濾鏡（不含圖形字幕的疊圖）
fn video_filters(j: &Job) -> String {
    let mut v: Vec<String> = Vec::new();
    if j.cap > 0 && j.info.height > j.cap {
        v.push(format!("scale=-2:{}:flags=bicubic", j.cap));
    }
    if j.info.hdr && j.zscale {
        v.push("zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv".into());
    }
    if let Some(s) = sub_filter(j) {
        v.push(s);
    }
    v.push("format=yuv420p".into());
    v.join(",")
}

fn bitrate(cap: i64, height: i64) -> u32 {
    let h = if cap > 0 { height.min(cap) } else { height };
    match h {
        ..=720 => 5,
        721..=1080 => 10,
        _ => 30,
    }
}

pub fn build_args(j: &Job) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-nostdin"].iter().map(|s| s.to_string()).collect();
    let mut push = |xs: &[&str]| a.extend(xs.iter().map(|s| s.to_string()));
    let start = format!("{:.3}", j.start);
    if j.start > 0.5 {
        push(&["-ss", &start]);
    }
    push(&["-i", &j.input]);
    let amap = if j.info.a_idx >= 0 { format!("0:{}?", j.info.a_idx) } else { "0:a:0?".to_string() };
    if j.audio_only() {
        push(&["-vn", "-map", &amap, "-c:a", "libmp3lame", "-b:a", "320k", "-f", "mp3", "pipe:1"]);
        return a;
    }
    let vmap = if j.info.v_idx >= 0 { format!("0:{}", j.info.v_idx) } else { "0:V:0".to_string() };
    let full = j.plan == Plan::Full;
    match (&j.info.sub, full) {
        (Some(Sub::Bitmap(ff)), true) => {
            let g = format!("[{vmap}][0:{ff}]overlay=eof_action=pass[o];[o]{}[v]", video_filters(j));
            push(&["-filter_complex", &g, "-map", "[v]"]);
        }
        (_, true) => push(&["-map", &vmap, "-vf", &video_filters(j)]),
        _ => push(&["-map", &vmap]),
    }
    if !j.info.acodec.is_empty() {
        push(&["-map", &amap]);
    }
    push(&["-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);
    if full {
        let mr = bitrate(j.cap, j.info.height);
        let (b, m, buf) = (format!("{}M", mr * 7 / 10), format!("{mr}M"), format!("{}M", mr * 2));
        if j.enc == "libx264" {
            push(&["-c:v", "libx264", "-preset", "veryfast", "-crf", "21", "-maxrate", &m, "-bufsize", &buf]);
        } else {
            push(&["-c:v", &j.enc, "-b:v", &b, "-maxrate", &m, "-bufsize", &buf]);
        }
        push(&["-g", "60"]);
    } else {
        push(&["-c:v", "copy"]);
        if j.info.vcodec == "hevc" && j.kind == Kind::Chromecast {
            push(&["-tag:v", "hvc1"]);
        }
    }
    if !j.info.acodec.is_empty() {
        if full || j.plan == (Plan::Remux { audio: true }) {
            push(&["-c:a", "aac", "-b:a", "192k", "-ac", "2", "-ar", "48000"]);
        } else {
            push(&["-c:a", "copy"]);
        }
    }
    match j.kind {
        Kind::Dlna => push(&["-f", "mpegts", "pipe:1"]),
        Kind::Chromecast => push(&["-movflags", "frag_keyframe+empty_moov+default_base_moof", "-f", "mp4", "pipe:1"]),
    }
    a
}

// ───────────── FFmpeg 的能力（硬體編碼、zscale），每次執行只查一次 ─────────────

static ABILITY: Mutex<Option<(String, bool)>> = Mutex::new(None);

fn ffmpeg_exe() -> Option<PathBuf> {
    crate::dl::ffmpeg_dir().map(|d| d.join("ffmpeg.exe"))
}

pub fn has_ffmpeg() -> bool {
    ffmpeg_exe().is_some()
}

/// （影像編碼器, 有沒有 zscale）。會跑幾次很短的測試，要在背景執行緒呼叫
pub fn ability() -> (String, bool) {
    if let Some(a) = ABILITY.lock().ok().and_then(|g| g.clone()) {
        return a;
    }
    let Some(ff) = ffmpeg_exe() else { return ("libx264".into(), false) };
    let mut enc = "libx264".to_string();
    if appcfg::ext("cast_enc", "auto") != "sw" {
        for e in ["h264_nvenc", "h264_qsv", "h264_amf"] {
            let ok = Command::new(&ff)
                .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "lavfi", "-i", "color=c=black:s=1280x720:r=30", "-frames:v", "5", "-c:v", e, "-f", "null", "-"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags_hidden()
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                enc = e.to_string();
                break;
            }
        }
    }
    let zscale = Command::new(&ff)
        .args(["-hide_banner", "-filters"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags_hidden()
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(" zscale "))
        .unwrap_or(false);
    let a = (enc, zscale);
    if let Ok(mut g) = ABILITY.lock() {
        *g = Some(a.clone());
    }
    a
}

// ───────────── 串流 ─────────────

static JOB: Mutex<Option<Job>> = Mutex::new(None);
/// 正在跑的 FFmpeg（一次只有一個）
static CHILD: Mutex<Option<Child>> = Mutex::new(None);

fn log_path() -> PathBuf {
    crate::util::config_dir().join("cast.log")
}

/// 外掛字幕先複製一份 UTF-8 的到快取（FFmpeg 只認 UTF-8）；失敗就用原檔
fn utf8_copy(sub: &str) -> String {
    let Ok(data) = std::fs::read(sub) else { return sub.to_string() };
    let (text, _) = crate::asstools::decode(&data);
    let dir = crate::util::config_dir().join("_cache").join("cast");
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join(format!("sub.{}", crate::util::file_ext(sub)));
    match std::fs::write(&out, text.as_bytes()) {
        Ok(()) => out.to_string_lossy().into_owned(),
        Err(_) => sub.to_string(),
    }
}

/// 設定要轉檔的檔案，回傳網址裡的路徑（/tx/<金鑰>/<檔名>）
pub fn set_job(mut j: Job) -> String {
    if let Some(Sub::File(f)) = &j.info.sub {
        j.info.sub = Some(Sub::File(utf8_copy(f)));
    }
    let path = format!("/tx/{}/{}", j.key, j.file_name());
    kill_child();
    if let Ok(mut g) = JOB.lock() {
        *g = Some(j);
    }
    path
}

pub fn job() -> Option<Job> {
    JOB.lock().ok().and_then(|g| g.clone())
}

fn kill_child() {
    if let Some(mut c) = CHILD.lock().ok().and_then(|mut g| g.take()) {
        let _ = c.kill();
        let _ = c.wait();
    }
}

/// 停止投放：收掉 FFmpeg、關閉串流
pub fn clear() {
    if let Ok(mut g) = JOB.lock() {
        *g = None;
    }
    kill_child();
}

fn spawn(j: &Job) -> std::io::Result<(std::process::ChildStdout, u32)> {
    let ff = ffmpeg_exe().ok_or_else(|| std::io::Error::other("ffmpeg"))?;
    let args = build_args(j);
    let log = std::fs::File::create(log_path()).ok();
    if let Some(mut f) = log.as_ref() {
        let _ = writeln!(f, "ffmpeg {}\n", args.join(" "));
    }
    let mut cmd = Command::new(ff);
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(log.map(Stdio::from).unwrap_or_else(Stdio::null)).creation_flags_hidden();
    let mut child = cmd.spawn()?;
    let out = child.stdout.take().ok_or_else(|| std::io::Error::other("stdout"))?;
    let pid = child.id();
    // 電視重新連線（暫停太久、換位置）時，上一個 FFmpeg 就不用了
    let old = CHILD.lock().ok().and_then(|mut g| g.replace(child));
    if let Some(mut c) = old {
        let _ = c.kill();
        let _ = c.wait();
    }
    Ok((out, pid))
}

/// 跑 FFmpeg 並把輸出送給電視。回傳（送出的位元組數, FFmpeg 是不是自己結束的）
fn relay(s: &mut TcpStream, j: &Job) -> std::io::Result<(u64, bool)> {
    let (mut out, pid) = spawn(j)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    let r = loop {
        match out.read(&mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = s.write_all(&buf[..n]) {
                    break Err(e);
                }
                total += n as u64;
            }
            Err(e) => break Err(e),
        }
    };
    // 這條連線結束了，它用的 FFmpeg 也收掉（已經被換掉或停掉就不動）
    let mine = CHILD.lock().ok().and_then(|mut g| if g.as_ref().is_some_and(|c| c.id() == pid) { g.take() } else { None });
    let own = mine.is_some();
    if let Some(mut c) = mine {
        let _ = c.kill();
        let _ = c.wait();
    }
    r.map(|_| (total, own))
}

/// 處理 /tx/<金鑰>/… 的要求。rest：/tx/ 之後的路徑
pub fn serve(s: &mut TcpStream, rest: &str, head_only: bool) -> std::io::Result<()> {
    let Some(mut j) = job().filter(|j| rest.split('/').next() == Some(j.key.as_str())) else {
        return s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    };
    let mut head = format!("HTTP/1.1 200 OK\r\nContent-Type: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n", j.mime());
    if j.kind == Kind::Dlna {
        head.push_str(&format!("transferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: {DLNA_FEATURES}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if head_only {
        return Ok(());
    }
    // 電視暫停時不會讀資料，寫入會卡住：等久一點，不要一分鐘就斷線
    let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(4 * 3600)));
    let (mut sent, mut own) = relay(s, &j)?;
    if sent == 0 && own && j.enc != "libx264" && j.plan == Plan::Full && !j.audio_only() {
        // 顯示卡的編碼器測試時可以、實際用卻不行：這次執行都改用軟體編碼，馬上重來
        j.enc = "libx264".into();
        if let Ok(mut g) = ABILITY.lock() {
            *g = Some((j.enc.clone(), j.zscale));
        }
        if let Ok(mut g) = JOB.lock() {
            if let Some(cur) = g.as_mut().filter(|c| c.key == j.key) {
                cur.enc = j.enc.clone();
            }
        }
        (sent, own) = relay(s, &j)?;
    }
    if sent == 0 && own {
        // FFmpeg 什麼都沒吐就結束了：電視那邊只會轉圈圈，在這裡講一聲
        mpv().cmd(&["show-text", &crate::lang::tr("cast.tx_fail"), "8000"]);
    }
    Ok(())
}

/// 轉檔串流的 DLNA 標示：不能跳轉（OP=00）、是轉過檔的（CI=1）
pub const DLNA_FEATURES: &str = "DLNA.ORG_OP=00;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

#[cfg(test)]
mod tests {
    use super::*;

    fn dlna(sink: &str) -> Caps {
        Caps { kind: Kind::Dlna, rich: false, sink: sink.into() }
    }
    fn gc(rich: bool) -> Caps {
        Caps { kind: Kind::Chromecast, rich, sink: String::new() }
    }
    fn vid(ext: &str, v: &str, a: &str, h: i64) -> Info {
        Info { ext: ext.into(), vcodec: v.into(), acodec: a.into(), height: h, v_idx: 0, a_idx: 1, ..Default::default() }
    }

    #[test]
    fn dlna_plans() {
        // 一般的 MP4／MKV：照原檔送
        assert_eq!(plan(&dlna(""), "auto", true, &vid("mp4", "h264", "aac", 1080)), Plan::Direct);
        assert_eq!(plan(&dlna(""), "auto", true, &vid("mkv", "hevc", "ac3", 2160)), Plan::Direct);
        // 聲音電視多半不吃（DTS、TrueHD、FLAC）：影像照抄、只轉聲音
        assert_eq!(plan(&dlna(""), "auto", true, &vid("mkv", "h264", "dts", 1080)), Plan::Remux { audio: true });
        assert_eq!(plan(&dlna(""), "auto", true, &vid("mkv", "hevc", "truehd", 2160)), Plan::Remux { audio: true });
        // 電視說它不收 MKV：換包裝就好
        let sink = "http-get:*:video/mp4:*,http-get:*:video/mpeg:*,http-get:*:audio/mpeg:*";
        assert_eq!(plan(&dlna(sink), "auto", true, &vid("mkv", "h264", "aac", 1080)), Plan::Remux { audio: false });
        assert_eq!(plan(&dlna(sink), "auto", true, &vid("mp4", "h264", "aac", 1080)), Plan::Direct);
        // 10-bit H.264（動畫常見）電視解不了：重新編碼
        let mut hi10 = vid("mkv", "h264", "aac", 1080);
        hi10.ten_bit = true;
        assert_eq!(plan(&dlna(""), "auto", true, &hi10), Plan::Full);
        // 冷門格式
        assert_eq!(plan(&dlna(""), "auto", true, &vid("rmvb", "rv40", "cook", 480)), Plan::Full);
        assert_eq!(plan(&dlna(""), "auto", true, &vid("flv", "h264", "aac", 720)), Plan::Remux { audio: false });
    }

    #[test]
    fn subtitles_force_full_only_when_asked() {
        let mut i = vid("mkv", "h264", "aac", 1080);
        i.sub = Some(Sub::Text { index: 0, ass: true });
        assert_eq!(plan(&dlna(""), "auto", true, &i), Plan::Full);
        assert_eq!(plan(&dlna(""), "auto", false, &i), Plan::Direct);
    }

    #[test]
    fn modes_override() {
        let i = vid("rmvb", "rv40", "cook", 480);
        assert_eq!(plan(&dlna(""), "never", true, &i), Plan::Direct);
        assert_eq!(plan(&dlna(""), "always", true, &vid("mp4", "h264", "aac", 720)), Plan::Full);
    }

    #[test]
    fn chromecast_plans() {
        assert_eq!(plan(&gc(false), "auto", true, &vid("mp4", "h264", "aac", 1080)), Plan::Direct);
        // MKV、AC3：換包裝、轉聲音
        assert_eq!(plan(&gc(false), "auto", true, &vid("mkv", "h264", "aac", 1080)), Plan::Remux { audio: false });
        assert_eq!(plan(&gc(false), "auto", true, &vid("mp4", "h264", "ac3", 1080)), Plan::Remux { audio: true });
        // 舊款不吃 HEVC／4K
        assert_eq!(plan(&gc(false), "auto", true, &vid("mkv", "hevc", "aac", 1080)), Plan::Full);
        assert_eq!(plan(&gc(false), "auto", true, &vid("mp4", "h264", "aac", 2160)), Plan::Full);
        assert_eq!(plan(&gc(true), "auto", true, &vid("mkv", "hevc", "aac", 2160)), Plan::Remux { audio: false });
        assert_eq!(plan(&gc(true), "auto", true, &vid("mp4", "hevc", "aac", 2160)), Plan::Direct);
    }

    #[test]
    fn audio_files() {
        let a = |ext: &str| Info { ext: ext.into(), acodec: "x".into(), ..Default::default() };
        assert_eq!(plan(&dlna(""), "auto", true, &a("mp3")), Plan::Direct);
        assert_eq!(plan(&dlna(""), "auto", true, &a("ape")), Plan::Full);
        assert_eq!(plan(&dlna("http-get:*:audio/mpeg:*"), "auto", true, &a("flac")), Plan::Full);
        assert_eq!(plan(&gc(false), "auto", true, &a("flac")), Plan::Direct);
        assert_eq!(plan(&gc(false), "auto", true, &a("wma")), Plan::Full);
    }

    fn job(plan: Plan, kind: Kind, info: Info) -> Job {
        Job { key: "k".into(), input: r"D:\影片\[組] 標題, 01.mkv".into(), start: 0.0, plan, kind, info, cap: 1080, enc: "libx264".into(), zscale: true }
    }

    #[test]
    fn args_remux() {
        let j = job(Plan::Remux { audio: true }, Kind::Dlna, vid("mkv", "h264", "dts", 1080));
        let a = build_args(&j).join(" ");
        assert!(a.contains("-map 0:0 -map 0:1? -sn -dn"), "{a}");
        assert!(a.contains("-c:v copy -c:a aac"), "{a}");
        assert!(a.ends_with("-f mpegts pipe:1"), "{a}");
        assert!(!a.contains("-vf"), "{a}");
        let j = job(Plan::Remux { audio: false }, Kind::Chromecast, vid("mkv", "hevc", "aac", 2160));
        let a = build_args(&j).join(" ");
        assert!(a.contains("-c:v copy -tag:v hvc1 -c:a copy -movflags frag_keyframe+empty_moov+default_base_moof -f mp4 pipe:1"), "{a}");
    }

    #[test]
    fn args_full_with_subtitles() {
        let mut i = vid("mkv", "hevc", "flac", 2160);
        i.sub = Some(Sub::Text { index: 2, ass: true });
        let mut j = job(Plan::Full, Kind::Dlna, i);
        j.start = 90.0;
        let a = build_args(&j);
        assert_eq!(&a[4..8], ["-ss", "90.000", "-i", r"D:\影片\[組] 標題, 01.mkv"]);
        let vf = &a[a.iter().position(|x| x == "-vf").unwrap() + 1];
        // 路徑裡的冒號、逗號、中括號都要跳脫；從中間開始要先把時間加回去
        assert_eq!(vf, r"scale=-2:1080:flags=bicubic,setpts=PTS+90.000/TB,subtitles=filename=D\\:/影片/\[組\] 標題\, 01.mkv:si=2,setpts=PTS-STARTPTS,format=yuv420p");
        let s = a.join(" ");
        assert!(s.contains("-c:v libx264 -preset veryfast -crf 21 -maxrate 10M -bufsize 20M -g 60"), "{s}");
        assert!(s.contains("-c:a aac -b:a 192k -ac 2"), "{s}");
    }

    #[test]
    fn args_plain_subtitle_file_gets_font() {
        let mut i = vid("mp4", "h264", "aac", 720);
        i.sub = Some(Sub::File(r"C:\a\it's.srt".into()));
        i.sub_font = "Microsoft JhengHei".into();
        let a = build_args(&job(Plan::Full, Kind::Chromecast, i));
        let vf = &a[a.iter().position(|x| x == "-vf").unwrap() + 1];
        assert_eq!(vf, r"subtitles=filename=C\\:/a/it\\\'s.srt:force_style=FontName=Microsoft JhengHei,format=yuv420p");
    }

    #[test]
    fn args_bitmap_subtitle_and_hdr() {
        let mut i = vid("mkv", "hevc", "truehd", 2160);
        i.sub = Some(Sub::Bitmap(4));
        i.hdr = true;
        let mut j = job(Plan::Full, Kind::Dlna, i);
        j.enc = "h264_nvenc".into();
        let a = build_args(&j);
        let g = &a[a.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(g.starts_with("[0:0][0:4]overlay=eof_action=pass[o];[o]scale=-2:1080:flags=bicubic,zscale="), "{g}");
        assert!(g.ends_with("format=yuv420p[v]"), "{g}");
        let s = a.join(" ");
        assert!(s.contains("-map [v] -map 0:1?"), "{s}");
        assert!(s.contains("-c:v h264_nvenc -b:v 7M -maxrate 10M -bufsize 20M"), "{s}");
    }

    #[test]
    fn args_audio_only() {
        let j = job(Plan::Full, Kind::Dlna, Info { ext: "ape".into(), acodec: "ape".into(), a_idx: 0, v_idx: -1, ..Default::default() });
        assert!(build_args(&j).join(" ").ends_with("-vn -map 0:0? -c:a libmp3lame -b:a 320k -f mp3 pipe:1"));
        assert_eq!(j.mime(), "audio/mpeg");
        assert_eq!(j.file_name(), "audio.mp3");
    }
}
