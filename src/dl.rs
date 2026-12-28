//! 下載網路影音：用 yt-dlp 把網路上的影片、音樂存到電腦，功能比照 YTDL-GUI。
//! 一次可以貼很多網址，排隊同時下載、看進度、停止和重試；下載好的按兩下直接播放。
//! 巴哈姆特動畫瘋不提供下載（服務條款不允許）：它的網址一律拒絕。

use crate::app::{hmain, mpv};
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::update::Hidden;
use crate::util::*;
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// ───────────── 設定 ─────────────

/// 設定的預設值（偏好設定頁也用這個）
pub fn default_of(key: &str) -> &'static str {
    match key {
        "dl_mode" => "video",
        "dl_res" | "dl_afmt" => "best",
        "dl_fmt" => "mkv",
        "dl_codec" => "any",
        "dl_cover" | "dl_tags" | "dl_subs" | "dl_embed_thumb" | "dl_embed_meta" => "yes",
        "dl_sub_auto" | "dl_sub_embed" | "dl_no_playlist" | "dl_archive" => "no",
        "dl_sub_langs" => "zh-TW,zh-Hant,zh,zh-CN,ja,en",
        "dl_sub_fmt" => "srt",
        "dl_parallel" => "2",
        "dl_name" => "list",
        "dl_sponsor" => "off",
        "dl_frag" => "4",
        _ => "",
    }
}

fn opt(key: &str) -> String {
    appcfg::ext(key, default_of(key))
}

fn on(key: &str) -> bool {
    opt(key) == "yes"
}

/// 檔名規則（代號, yt-dlp 的輸出樣板）
pub const NAMES: &[(&str, &str)] = &[
    ("list", r"%(playlist_title&{}\|)s%(title)s.%(ext)s"),
    ("list_idx", r"%(playlist_title&{}\|)s%(playlist_index&{} - |)s%(title)s.%(ext)s"),
    ("title", "%(title)s.%(ext)s"),
    ("title_id", "%(title)s_%(id)s.%(ext)s"),
    ("uploader", r"%(uploader)s\%(title)s.%(ext)s"),
    ("uploader_date", r"%(uploader)s\%(upload_date)s_%(title)s.%(ext)s"),
];

const RES: &[&str] = &["best", "2160p", "1440p", "1080p", "720p", "480p", "360p"];
const FMT: &[&str] = &["mkv", "mp4", "webm"];
const CODEC: &[(&str, &str)] = &[("any", ""), ("h264", "H.264"), ("vp9", "VP9"), ("av1", "AV1")];
const AFMT: &[&str] = &["best", "mp3", "m4a", "opus", "flac", "wav"];

/// 預設存到「影片\AmberPlayer」
fn default_dir() -> PathBuf {
    match std::env::var_os("USERPROFILE") {
        Some(p) => PathBuf::from(p).join("Videos").join("AmberPlayer"),
        None => exe_dir().join("Downloads"),
    }
}

fn save_dir() -> PathBuf {
    let d = opt("dl_dir");
    if d.trim().is_empty() {
        default_dir()
    } else {
        PathBuf::from(d.trim())
    }
}

/// 不能下載的網址：巴哈姆特動畫瘋（網頁和它的串流位址）
pub fn blocked(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("gamer.com.tw") || u.contains("bahamut") || crate::bahamut::is_stream_url(url) || crate::bahamut::sn_of(url).is_some()
}

/// 從一段文字裡找出網址（一行一個，或用空白隔開），重複的只留一個
fn extract_urls(text: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for t in text.split_whitespace() {
        let t = t.trim_matches(|c| c == '"' || c == '\'' || c == '<' || c == '>');
        let l = t.to_ascii_lowercase();
        if (l.starts_with("http://") || l.starts_with("https://")) && t.len() > 10 && !v.iter().any(|x| x == t) {
            v.push(t.to_string());
        }
    }
    v
}

// ───────────── yt-dlp 的參數 ─────────────

#[derive(Clone, Debug, Default, PartialEq)]
struct Opts {
    video: bool,
    res: String,
    fmt: String,
    codec: String,
    afmt: String,
    cover: bool,
    tags: bool,
    dir: PathBuf,
    name: String,
    range: String,
    subs: bool,
    sub_auto: bool,
    sub_langs: String,
    sub_embed: bool,
    sub_fmt: String,
    embed_thumb: bool,
    embed_meta: bool,
    sponsor: String,
    no_playlist: bool,
    archive: Option<PathBuf>,
    frag: u32,
    rate: String,
    proxy: String,
    cookies: Option<PathBuf>,
    browser: String,
    deno: Option<PathBuf>,
    extra: String,
}

const PROGRESS: &str = "download:[P]%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.status)s|%(info.playlist_index)s|%(info.title)j";

/// 把一行參數拆開（引號裡的空白不拆）
fn split_args(s: &str) -> Vec<String> {
    let (mut v, mut cur, mut q, mut any) = (Vec::new(), String::new(), false, false);
    for c in s.chars() {
        match c {
            '"' => (q, any) = (!q, true),
            c if c.is_whitespace() && !q => {
                if any || !cur.is_empty() {
                    v.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        v.push(cur);
    }
    v
}

/// 組出 yt-dlp 的參數（不含網址）。ffmpeg＝FFmpeg 所在的資料夾；沒有時只用不需要合併、轉檔的選項
fn build_args(o: &Opts, ffmpeg: Option<&Path>) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    fn p(a: &mut Vec<String>, x: &[&str]) {
        a.extend(x.iter().map(|s| s.to_string()));
    }
    p(&mut a, &["--encoding", "utf-8", "--newline", "--ignore-errors", "--no-colors", "--windows-filenames", "--progress-template", PROGRESS]);
    let ff = ffmpeg.is_some();
    if let Some(d) = ffmpeg {
        p(&mut a, &["--ffmpeg-location", &d.to_string_lossy()]);
    }
    p(&mut a, &["-P", &o.dir.to_string_lossy(), "-o", &o.name]);
    if o.video {
        // 沒有 FFmpeg 不能合併影像和聲音，只能拿本來就合在一起的格式
        p(&mut a, &["-f", if ff { "bv*+ba/b" } else { "b" }]);
        let mut sort = String::new();
        if let Some(n) = o.res.strip_suffix('p').filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
            sort = format!("res:{n}");
        }
        let mut codec = match o.codec.as_str() {
            "h264" => "vcodec:h264,acodec:aac",
            "vp9" => "vcodec:vp9",
            "av1" => "vcodec:av01",
            _ => "",
        };
        // webm 只能放 VP9／AV1 和 Opus
        if o.fmt == "webm" && codec.is_empty() {
            codec = "vcodec:vp9,acodec:opus";
        }
        if !codec.is_empty() {
            sort = format!("{},{codec}", if sort.is_empty() { "res" } else { &sort });
        }
        if !sort.is_empty() {
            p(&mut a, &["-S", &sort]);
        }
        if ff {
            p(&mut a, &["--merge-output-format", &o.fmt]);
            if o.embed_thumb && o.fmt != "webm" {
                p(&mut a, &["--embed-thumbnail"]);
            }
            if o.embed_meta {
                p(&mut a, &["--embed-metadata", "--embed-chapters"]);
            }
        }
    } else {
        p(&mut a, &["-f", "ba/b"]);
        if ff {
            p(&mut a, &["-x", "--audio-format", &o.afmt, "--audio-quality", "0"]);
            if o.cover && o.afmt != "wav" {
                p(&mut a, &["--embed-thumbnail"]);
            }
            if o.tags {
                p(&mut a, &["--embed-metadata"]);
            }
        }
    }
    if o.subs && o.video {
        p(&mut a, &["--write-subs"]);
        if o.sub_auto {
            p(&mut a, &["--write-auto-subs"]);
        }
        let langs: String = o.sub_langs.chars().filter(|c| !c.is_whitespace()).collect();
        p(&mut a, &["--sub-langs", if langs.is_empty() { "all,-live_chat" } else { &langs }]);
        if ff {
            p(&mut a, &["--convert-subs", &o.sub_fmt]);
            if o.sub_embed {
                p(&mut a, &["--embed-subs"]);
            }
        }
    }
    if o.frag > 1 {
        p(&mut a, &["-N", &o.frag.min(16).to_string()]);
    }
    let rate = o.rate.trim();
    let digits = rate.trim_end_matches(|c: char| "KkMmGg".contains(c));
    if !rate.is_empty() && rate.len() - digits.len() <= 1 && digits.parse::<f64>().is_ok_and(|v| v > 0.0) {
        p(&mut a, &["-r", rate]);
    }
    if !o.proxy.trim().is_empty() {
        p(&mut a, &["--proxy", o.proxy.trim()]);
    }
    if let Some(c) = &o.cookies {
        p(&mut a, &["--cookies", &c.to_string_lossy()]);
    }
    if !o.browser.is_empty() {
        p(&mut a, &["--cookies-from-browser", &o.browser]);
    }
    if let Some(d) = &o.deno {
        p(&mut a, &["--js-runtimes", &format!("deno:{}", d.display())]);
    }
    match o.sponsor.as_str() {
        "mark" => p(&mut a, &["--sponsorblock-mark", "all"]),
        "remove" if ff => p(&mut a, &["--sponsorblock-remove", if o.video { "sponsor,selfpromo,interaction" } else { "sponsor,selfpromo,interaction,music_offtopic" }]),
        _ => {}
    }
    if o.no_playlist {
        p(&mut a, &["--no-playlist"]);
    }
    if let Some(f) = &o.archive {
        p(&mut a, &["--download-archive", &f.to_string_lossy()]);
    }
    let range: String = o.range.chars().filter(|c| !c.is_whitespace()).collect();
    if !range.is_empty() && range.chars().all(|c| c.is_ascii_digit() || ",-:".contains(c)) {
        p(&mut a, &["--playlist-items", &range]);
    }
    a.extend(split_args(&o.extra));
    a
}

/// 存在設定裡的選項（視窗上的選項另外蓋上去）
fn stored_opts() -> Opts {
    let name = opt("dl_name");
    Opts {
        video: opt("dl_mode") != "music",
        res: opt("dl_res"),
        fmt: opt("dl_fmt"),
        codec: opt("dl_codec"),
        afmt: opt("dl_afmt"),
        cover: on("dl_cover"),
        tags: on("dl_tags"),
        dir: save_dir(),
        name: NAMES.iter().find(|(k, _)| *k == name).unwrap_or(&NAMES[0]).1.to_string(),
        range: String::new(),
        subs: on("dl_subs"),
        sub_auto: on("dl_sub_auto"),
        sub_langs: opt("dl_sub_langs"),
        sub_embed: on("dl_sub_embed"),
        sub_fmt: opt("dl_sub_fmt"),
        embed_thumb: on("dl_embed_thumb"),
        embed_meta: on("dl_embed_meta"),
        sponsor: opt("dl_sponsor"),
        no_playlist: on("dl_no_playlist"),
        archive: (on("dl_archive") && !crate::recent::private()).then(|| config_dir().join("download-archive.txt")),
        frag: opt("dl_frag").parse().unwrap_or(4),
        rate: opt("dl_rate"),
        proxy: appcfg::proxy_url().unwrap_or_default(),
        // 影音網站的登入資料（和播放時用的是同一份）
        // 無痕播放時不帶已儲存的，只帶無痕期間登入的
        cookies: crate::sites::write_cookie_file().then(crate::sites::cookie_file),
        browser: if crate::recent::private() { String::new() } else { crate::sites::browser() },
        // 無痕時也不記「下載過的」
        deno: crate::update::deno_path(),
        extra: opt("dl_extra"),
    }
}

// ───────────── FFmpeg ─────────────

static FF_BUSY: AtomicBool = AtomicBool::new(false);
/// 使用者選了「先不裝」：這次執行期間不再問
static FF_SKIP: AtomicBool = AtomicBool::new(false);
static NOTE: Mutex<String> = Mutex::new(String::new());

/// FFmpeg 所在的資料夾：程式資料夾裡的 ffmpeg\、程式旁邊、mpv 設定資料夾的上一層、PATH
pub fn ffmpeg_dir() -> Option<PathBuf> {
    let mut c = vec![exe_dir().join("ffmpeg"), exe_dir()];
    if let Some(p) = config_dir().parent() {
        c.push(p.to_path_buf());
    }
    if let Some(p) = std::env::var_os("PATH") {
        c.extend(std::env::split_paths(&p));
    }
    c.into_iter().find(|d| d.join("ffmpeg.exe").is_file())
}

fn set_note(s: String) {
    if let Ok(mut n) = NOTE.lock() {
        *n = s;
    }
    notify();
}

fn find_in(dir: &Path, name: &str, depth: u32) -> Option<PathBuf> {
    let mut subs = Vec::new();
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            subs.push(p);
        } else if p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)) {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    subs.iter().find_map(|d| find_in(d, name, depth - 1))
}

/// FFmpeg 的下載位置：gyan.dev 的 essentials 版（放在 GitHub，約 120 MB）；查不到時用 yt-dlp 自己編的版本
fn ffmpeg_url() -> String {
    let fallback = "https://github.com/yt-dlp/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip";
    let Ok(json) = crate::http::github_api("https://api.github.com/repos/GyanD/codexffmpeg/releases/latest") else { return fallback.into() };
    json.split('"').find(|s| s.starts_with("https://") && s.ends_with("essentials_build.zip")).map(|s| s.to_string()).unwrap_or_else(|| fallback.into())
}

fn install_ffmpeg() -> Result<(), String> {
    let tmp = std::env::temp_dir().join(format!("amber-ffmpeg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let zip = tmp.join("ffmpeg.zip");
    let last = AtomicU64::new(0);
    let r = (|| {
        crate::http::download_to_file(&ffmpeg_url(), &zip, &|done, total| {
            // 每 2 MB 更新一次
            if done / 2_000_000 != last.swap(done / 2_000_000, Ordering::Relaxed) {
                let t = match (done * 100).checked_div(total) {
                    Some(p) => format!("{p}%（{} / {}）", size_text(done as f64), size_text(total as f64)),
                    None => size_text(done as f64),
                };
                set_note(trf("dl.ff_down", &[&t]));
            }
        })?;
        if std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0) < 20_000_000 {
            return Err(tr("upd.bad_download"));
        }
        set_note(tr("dl.ff_unpack"));
        let o = std::process::Command::new("tar").args(["-xf", &zip.to_string_lossy(), "-C", &tmp.to_string_lossy()]).creation_flags_hidden().output().map_err(|e| e.to_string())?;
        let exe = find_in(&tmp, "ffmpeg.exe", 4).ok_or_else(|| String::from_utf8_lossy(&o.stderr).trim().to_string())?;
        let dest = exe_dir().join("ffmpeg");
        std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        std::fs::copy(&exe, dest.join("ffmpeg.exe")).map_err(|e| e.to_string())?;
        // ffprobe 用來讀長度、嵌入封面
        if let Some(p) = exe.parent().map(|d| d.join("ffprobe.exe")).filter(|p| p.is_file()) {
            let _ = std::fs::copy(p, dest.join("ffprobe.exe"));
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// FFmpeg 是不是正在下載
pub fn ffmpeg_busy() -> bool {
    FF_BUSY.load(Ordering::Acquire)
}

pub fn install_ffmpeg_async() {
    if FF_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    set_note(trf("dl.ff_down", &["…"]));
    std::thread::spawn(|| {
        let r = install_ffmpeg();
        FF_BUSY.store(false, Ordering::Release);
        set_note(match r {
            Ok(()) => tr("dl.ff_ok"),
            Err(e) => {
                // 裝不起來就先用不需要 FFmpeg 的方式下載，不要卡住
                FF_SKIP.store(true, Ordering::Relaxed);
                trf("dl.ff_fail", &[&e])
            }
        });
        pump();
    });
}

// ───────────── 下載工作 ─────────────

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Wait,
    Run,
    Done,
    Fail,
    Stop,
    Partial,
}

#[derive(Clone, Debug)]
struct Task {
    id: u64,
    url: String,
    title: String,
    st: St,
    /// 進行到哪個階段（語言鍵）
    stage: &'static str,
    pct: f64,
    total: f64,
    speed: f64,
    eta: f64,
    /// 播放清單的第幾個（3/12）
    item: String,
    err: String,
    /// 下載好的檔案（清單的話是最後一個）
    file: Option<PathBuf>,
    pid: u32,
    stop: bool,
    opts: Opts,
    log: Vec<String>,
}

static TASKS: Mutex<Vec<Task>> = Mutex::new(Vec::new());
static IDS: AtomicU64 = AtomicU64::new(1);
static DIRTY: AtomicBool = AtomicBool::new(false);

fn tasks() -> std::sync::MutexGuard<'static, Vec<Task>> {
    TASKS.lock().unwrap_or_else(|e| e.into_inner())
}

fn new_task(url: &str, opts: Opts) -> Task {
    Task { id: IDS.fetch_add(1, Ordering::Relaxed), url: url.to_string(), title: String::new(), st: St::Wait, stage: "dl.s_prep", pct: 0.0, total: 0.0, speed: 0.0, eta: 0.0, item: String::new(), err: String::new(), file: None, pid: 0, stop: false, opts, log: Vec::new() }
}

const MEDIA_EXTS: &[&str] = &["mkv", "mp4", "webm", "m4a", "mp3", "opus", "flac", "wav", "ogg", "aac", "mov", "flv", "avi", "ts", "m4v", "weba", "mka"];

fn is_media(p: &str) -> bool {
    MEDIA_EXTS.contains(&file_ext(p).as_str())
}

/// 讀 yt-dlp 印出來的一行，更新進度
fn parse_line(t: &mut Task, line: &str) {
    if let Some(p) = line.strip_prefix("[P]") {
        let f: Vec<&str> = p.splitn(8, '|').collect();
        if f.len() < 8 {
            return;
        }
        // 不知道的值是 NA
        let num = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).unwrap_or(0.0);
        let (done, mut total) = (num(f[0]), num(f[1]));
        if total <= 0.0 {
            total = num(f[2]);
        }
        if total > 0.0 {
            (t.pct, t.total) = ((done / total * 100.0).min(100.0), total);
        } else if done > 0.0 {
            t.total = done;
        }
        (t.speed, t.eta) = (num(f[3]), num(f[4]));
        if f[5] == "finished" {
            (t.pct, t.speed, t.eta) = (100.0, 0.0, 0.0);
        }
        let title = crate::json::parse(f[7]).map(|j| j.str()).unwrap_or_default();
        if !title.is_empty() && title != "NA" {
            t.title = title;
        }
        t.stage = "dl.s_down";
        return;
    }
    if t.log.len() >= 300 {
        t.log.drain(..100);
    }
    t.log.push(line.to_string());
    // 記下最後寫出來的影音檔
    let dest = if let Some(x) = line.split_once("Merging formats into \"") {
        Some(x.1.trim_end_matches('"'))
    } else if let Some(x) = line.strip_prefix("[MoveFiles] Moving file ").and_then(|x| x.split_once("\" to \"")) {
        Some(x.1.trim_end_matches('"'))
    } else if let Some(x) = line.split_once("Destination: ") {
        Some(x.1)
    } else {
        line.strip_prefix("[download] ").and_then(|x| x.strip_suffix(" has already been downloaded"))
    };
    if let Some(d) = dest.map(str::trim).filter(|d| is_media(d)) {
        t.file = Some(PathBuf::from(d));
    }
    if let Some(x) = line.strip_prefix("[download] Downloading ").filter(|x| x.starts_with("item ") || x.starts_with("video ")) {
        let n: Vec<&str> = x.split_whitespace().filter(|w| w.chars().all(|c| c.is_ascii_digit())).collect();
        if n.len() == 2 {
            t.item = format!("{}/{}", n[0], n[1]);
            t.pct = 0.0;
        }
    } else if line.starts_with("[Merger]") {
        t.stage = "dl.s_merge";
    } else if line.starts_with("[ExtractAudio]") {
        t.stage = "dl.s_conv";
    } else if line.contains("has already been downloaded") || line.contains("has already been recorded in the archive") {
        t.stage = "dl.s_exist";
        t.pct = 100.0;
        // 沒有重新下載就不會有標題和大小：用已經在那裡的檔案補上，清單才不會只顯示網址
        if let Some(f) = line.strip_prefix("[download] ").and_then(|x| x.strip_suffix(" has already been downloaded")) {
            let f = Path::new(f.trim());
            if t.title.is_empty() {
                t.title = f.file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or_default();
            }
            if let Ok(m) = std::fs::metadata(f) {
                t.total = m.len() as f64;
            }
        }
    } else if let Some(e) = line.strip_prefix("ERROR:") {
        t.err = e.trim().to_string();
    } else if let Some(e) = line.strip_prefix("yt-dlp: error:").or_else(|| line.strip_prefix("yt-dlp.exe: error:")) {
        t.err = e.trim().to_string();
    } else if let Some(rest) = line.strip_prefix('[') {
        let tag = rest.split(']').next().unwrap_or("");
        if ["Embed", "Metadata", "FFmpeg", "ModifyChapters", "SponsorBlock", "Thumbnails", "Video", "Subtitles", "MoveFiles", "Fixup"].iter().any(|k| tag.starts_with(k)) {
            t.stage = "dl.s_post";
        } else if t.stage == "dl.s_prep" {
            t.stage = "dl.s_parse";
        }
    }
}

/// 結束代碼 → 結果
fn finish(t: &mut Task, code: i32) {
    (t.pid, t.speed, t.eta) = (0, 0.0, 0.0);
    if code == 0 || (code == 101 && !t.stop) {
        (t.st, t.pct) = (St::Done, 100.0);
    } else if t.stop {
        t.st = St::Stop;
    } else if !t.item.is_empty() && code == 1 {
        // 播放清單裡有幾個失敗
        t.st = St::Partial;
    } else {
        t.st = St::Fail;
        if t.err.is_empty() {
            t.err = trf("dl.exit_code", &[&code.to_string()]);
        }
    }
    if t.st == St::Fail && in_use_error(&t.err) {
        t.err = tr("dl.err_in_use");
    }
    if t.file.as_ref().is_some_and(|f| !f.is_file()) {
        t.file = None;
    }
}

/// yt-dlp 的錯誤是不是「檔案被別的程式佔用」（要覆寫的檔案正在播放時會這樣）
fn in_use_error(e: &str) -> bool {
    ["WinError 5]", "WinError 32]", "Permission denied"].iter().any(|k| e.contains(k))
}

fn with_task(id: u64, f: impl FnOnce(&mut Task)) {
    if let Some(t) = tasks().iter_mut().find(|t| t.id == id) {
        f(t);
    }
    notify();
}

fn read_lines(r: impl Read, id: u64) {
    for l in BufReader::new(r).split(b'\n').map_while(Result::ok) {
        let s = String::from_utf8_lossy(&l);
        let s = s.trim_end_matches('\r');
        if !s.trim().is_empty() {
            with_task(id, |t| parse_line(t, s));
        }
    }
}

fn start(id: u64) {
    let Some((url, opts)) = tasks().iter().find(|t| t.id == id).map(|t| (t.url.clone(), t.opts.clone())) else { return };
    let fail = |e: String| {
        with_task(id, |t| (t.st, t.err) = (St::Fail, e));
        pump();
    };
    let Some(exe) = crate::update::ytdlp_path() else { return fail(tr("dl.need_ytdlp")) };
    let _ = std::fs::create_dir_all(&opts.dir);
    let ff = if FF_SKIP.load(Ordering::Relaxed) { None } else { ffmpeg_dir() };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(build_args(&opts, ff.as_deref())).arg("--").arg(&url).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).creation_flags_hidden();
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return fail(e.to_string()),
    };
    let (out, err) = (child.stdout.take(), child.stderr.take());
    with_task(id, |t| t.pid = child.id());
    std::thread::spawn(move || {
        let e = std::thread::spawn(move || {
            if let Some(e) = err {
                read_lines(e, id);
            }
        });
        if let Some(o) = out {
            read_lines(o, id);
        }
        let _ = e.join();
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        let mut done = None;
        with_task(id, |t| {
            finish(t, code);
            done = Some((t.st, if t.title.is_empty() { t.url.clone() } else { t.title.clone() }));
        });
        let toast = match done {
            Some((St::Done | St::Partial, name)) => trf("dl.toast_done", &[&name]),
            Some((St::Fail, name)) => trf("dl.toast_fail", &[&name]),
            _ => String::new(),
        };
        if !toast.is_empty() && crate::app::try_mpv().is_some() {
            mpv().cmd(&["show-text", &toast, "4000"]);
        }
        pump();
    });
}

/// 有空位就開始下一個
fn pump() {
    if FF_BUSY.load(Ordering::Acquire) {
        return;
    }
    let max = opt("dl_parallel").parse::<usize>().unwrap_or(2).clamp(1, 6);
    let ids: Vec<u64> = {
        let mut g = tasks();
        let free = max.saturating_sub(g.iter().filter(|t| t.st == St::Run).count());
        let mut v = Vec::new();
        for t in g.iter_mut().filter(|t| t.st == St::Wait).take(free) {
            (t.st, t.stage) = (St::Run, "dl.s_prep");
            v.push(t.id);
        }
        v
    };
    for id in ids {
        start(id);
    }
    notify();
}

fn kill(pid: u32) {
    if pid != 0 {
        // 連同它開的 ffmpeg 一起結束
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags_hidden().spawn();
    }
}

fn stop(id: u64) {
    let mut pid = 0;
    with_task(id, |t| match t.st {
        St::Wait => t.st = St::Stop,
        St::Run => (t.stop, pid) = (true, t.pid),
        _ => {}
    });
    kill(pid);
}

fn retry(id: u64) {
    with_task(id, |t| {
        if !matches!(t.st, St::Run | St::Wait) {
            let o = new_task(&t.url, t.opts.clone());
            *t = Task { id: t.id, title: std::mem::take(&mut t.title), ..o };
        }
    });
}

fn remove(id: u64) {
    stop(id);
    tasks().retain(|t| t.id != id);
    notify();
}

/// 程式結束時：停掉還在跑的下載
pub fn shutdown() {
    for t in tasks().iter_mut().filter(|t| t.st == St::Run) {
        t.stop = true;
        kill(t.pid);
    }
}

pub fn busy() -> bool {
    tasks().iter().any(|t| matches!(t.st, St::Run | St::Wait))
}

// ───────────── 顯示用的文字 ─────────────

fn size_text(b: f64) -> String {
    if b >= 1e9 {
        format!("{:.2} GB", b / 1073741824.0)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1048576.0)
    } else if b >= 1e3 {
        format!("{:.0} KB", b / 1024.0)
    } else if b > 0.0 {
        format!("{b:.0} B")
    } else {
        String::new()
    }
}

fn time_text(s: f64) -> String {
    let s = s as u64;
    match s {
        0 => String::new(),
        s if s >= 3600 => format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
        s => format!("{}:{:02}", s / 60, s % 60),
    }
}

fn state_text(t: &Task) -> String {
    match t.st {
        St::Wait => tr("dl.st_wait"),
        St::Run => tr(t.stage),
        St::Done if t.stage == "dl.s_exist" => tr("dl.s_exist"),
        St::Done => tr("dl.st_done"),
        St::Fail => format!("{}：{}", tr("dl.st_fail"), t.err),
        St::Stop => tr("dl.st_stop"),
        St::Partial => tr("dl.st_partial"),
    }
}

fn cells(t: &Task) -> [String; 6] {
    let run = t.st == St::Run;
    let pct = match (t.st, t.item.is_empty()) {
        (St::Wait, _) => String::new(),
        (_, true) => format!("{:.1}%", t.pct),
        (_, false) => format!("{}　{:.1}%", t.item, t.pct),
    };
    let name = if t.title.is_empty() { &t.url } else { &t.title };
    [
        // 只下載聲音的前面加音符，和影片分得出來
        if t.opts.video { name.clone() } else { format!("♪ {name}") },
        state_text(t),
        pct,
        size_text(t.total),
        if run && t.speed > 0.0 { format!("{}/s", size_text(t.speed)) } else { String::new() },
        if run { time_text(t.eta) } else { String::new() },
    ]
}

// ───────────── 視窗 ─────────────

const CLASS: &str = "AmberPlayerDownload";
const WM_DL: u32 = WM_APP + 74;
const IDC_URL: u32 = 100;
const IDC_PASTE: u32 = 101;
const IDC_CUR: u32 = 102;
const IDC_VIDEO: u32 = 103;
const IDC_MUSIC: u32 = 104;
const IDC_RES: u32 = 105;
const IDC_FMT: u32 = 106;
const IDC_CODEC: u32 = 107;
const IDC_AFMT: u32 = 108;
const IDC_COVER: u32 = 109;
const IDC_TAGS: u32 = 110;
const IDC_RANGE: u32 = 111;
const IDC_DIR: u32 = 112;
const IDC_BROWSE: u32 = 113;
const IDC_OPEN_DIR: u32 = 114;
const IDC_ADD: u32 = 115;
const IDC_STOP_ALL: u32 = 116;
const IDC_CLEAR: u32 = 117;
const IDC_PREFS: u32 = 118;
const IDC_LIST: u32 = 119;
const IDC_STATUS: u32 = 120;
const IDC_PLAY: u32 = 121;
const IDC_STOP: u32 = 122;
const IDC_RETRY: u32 = 123;
const IDC_REMOVE: u32 = 124;
const IDC_COPY: u32 = 125;
const IDC_LOG: u32 = 126;

struct S {
    url: HWND,
    video: HWND,
    res: HWND,
    fmt: HWND,
    codec: HWND,
    afmt: HWND,
    cover: HWND,
    tags: HWND,
    range: HWND,
    dir: HWND,
    list: HWND,
    status: HWND,
    /// 影片模式才顯示的、音樂模式才顯示的
    for_video: Vec<HWND>,
    for_music: Vec<HWND>,
    font: HFONT,
    rows: Vec<(u64, [String; 6])>,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_DLG: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_DLG.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

/// 進度有變：請視窗更新（很多行一起來時只送一次）
fn notify() {
    let h = hwnd();
    if !h.is_null() && !DIRTY.swap(true, Ordering::AcqRel) {
        unsafe {
            if PostMessageW(h, WM_DL, 0, 0) == 0 {
                DIRTY.store(false, Ordering::Release);
            }
        }
    }
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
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

unsafe fn combo(h: HWND, items: &[String], sel: usize) {
    for i in items {
        let t = w(i);
        SendMessageW(h, CB_ADDSTRING, 0, t.as_ptr() as isize);
    }
    SendMessageW(h, CB_SETCURSEL, sel, 0);
}

unsafe fn combo_sel(h: HWND) -> usize {
    SendMessageW(h, CB_GETCURSEL, 0, 0).max(0) as usize
}

unsafe fn checked(h: HWND) -> bool {
    SendMessageW(h, BM_GETCHECK, 0, 0) == 1
}

unsafe fn set_check(h: HWND, on: bool) {
    SendMessageW(h, BM_SETCHECK, on as usize, 0);
}

/// 目前播放的網路影片網址（動畫瘋不算）
fn current_url() -> Option<String> {
    if crate::app::try_mpv().is_none() || crate::media::protected() {
        return None;
    }
    let p = mpv().get_str("path").unwrap_or_default();
    (extract_urls(&p).len() == 1 && !blocked(&p)).then_some(p)
}

/// 控制列的下載按鈕：照設定直接下載目前播放的網路影片（video＝影片，否則只要聲音）。
/// 沒有可以下載的、或第一次要先裝工具時，改成開啟下載視窗
pub fn quick(video: bool) {
    if crate::app::try_mpv().is_none() {
        return open();
    }
    if !mpv().get_bool("idle-active") && crate::media::protected() {
        mpv().cmd(&["show-text", &tr("dl.blocked_cur"), "4000"]);
        return;
    }
    let ready = crate::update::ytdlp_path().is_some() && (ffmpeg_dir().is_some() || FF_SKIP.load(Ordering::Relaxed) || FF_BUSY.load(Ordering::Acquire));
    let Some(url) = current_url().filter(|_| ready) else { return open() };
    let opts = Opts { video, ..stored_opts() };
    let title = mpv().get_str("media-title").unwrap_or_default();
    let key = {
        let mut g = tasks();
        let same = |t: &&Task| t.url == url && t.opts.video == video;
        if g.iter().filter(same).any(|t| matches!(t.st, St::Wait | St::Run)) {
            "dl.quick_dup"
        } else if g.iter().filter(same).any(|t| t.st == St::Done && t.file.as_ref().is_some_and(|f| f.is_file())) {
            // 這次開著程式的期間已經下載好了：不要再抓一次（想重抓可以到下載視窗按「重試」）
            "dl.quick_have"
        } else {
            let mut t = new_task(&url, opts);
            t.title = title.clone();
            g.push(t);
            if video {
                "dl.quick_video"
            } else {
                "dl.quick_audio"
            }
        }
    };
    mpv().cmd(&["show-text", &trf(key, &[&title]), "4000"]);
    pump();
}

pub fn open() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(860), bottom: s(566) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("dl.title")).as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, rc.right - rc.left, rc.bottom - rc.top, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        HWND_DLG.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let label = |k: &str, x: i32, y: i32, cx: i32| put(create_ctrl(win, "STATIC", &tr(k), 0x200, 0, 0, font), x, y, cx, 28);
        let button = |k: &str, id: u32, x: i32, y: i32, cx: i32, cy: i32| put(create_ctrl(win, "BUTTON", &tr(k), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id, font), x, y, cx, cy);
        let dropdown = |id: u32, x: i32, y: i32, cx: i32| put(create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 0, id, font), x, y, cx, 240);
        let check = |k: &str, id: u32, x: i32, y: i32, cx: i32| put(create_ctrl(win, "BUTTON", &tr(k), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, id, font), x, y, cx, 28);

        // 網址
        label("dl.url", 16, 8, 600);
        // ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN
        let url = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | WS_VSCROLL | 0x4 | 0x40 | 0x1000, WS_EX_CLIENTEDGE, IDC_URL, font), 16, 36, 700, 66);
        button("dl.paste", IDC_PASTE, 724, 36, 120, 30);
        button("dl.cur", IDC_CUR, 724, 72, 120, 30);

        // 模式與格式
        let video = put(create_ctrl(win, "BUTTON", &tr("dl.video"), WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON as u32, 0, IDC_VIDEO, font), 16, 112, 76, 28);
        let music = put(create_ctrl(win, "BUTTON", &tr("dl.music"), BS_AUTORADIOBUTTON as u32, 0, IDC_MUSIC, font), 94, 112, 76, 28);
        let is_video = opt("dl_mode") != "music";
        set_check(if is_video { video } else { music }, true);
        let l1 = label("dl.res", 180, 112, 44);
        let res = dropdown(IDC_RES, 226, 112, 104);
        let l2 = label("dl.fmt", 342, 112, 44);
        let fmt = dropdown(IDC_FMT, 388, 112, 84);
        let l3 = label("dl.codec", 484, 112, 44);
        let codec = dropdown(IDC_CODEC, 530, 112, 92);
        let pos = |list: &[&str], key: &str| list.iter().position(|x| *x == opt(key)).unwrap_or(0);
        combo(res, &RES.iter().map(|r| if *r == "best" { tr("dl.best") } else { r.to_string() }).collect::<Vec<_>>(), pos(RES, "dl_res"));
        combo(fmt, &FMT.iter().map(|f| f.to_uppercase()).collect::<Vec<_>>(), pos(FMT, "dl_fmt"));
        combo(codec, &CODEC.iter().map(|(k, n)| if *k == "any" { tr("dl.codec_any") } else { n.to_string() }).collect::<Vec<_>>(), CODEC.iter().position(|(k, _)| *k == opt("dl_codec")).unwrap_or(0));
        let l4 = label("dl.fmt", 180, 112, 44);
        let afmt = dropdown(IDC_AFMT, 226, 112, 104);
        combo(afmt, &AFMT.iter().map(|f| if *f == "best" { tr("dl.afmt_best") } else { f.to_uppercase() }).collect::<Vec<_>>(), pos(AFMT, "dl_afmt"));
        let cover = check("dl.cover", IDC_COVER, 342, 112, 120);
        let tags = check("dl.tags", IDC_TAGS, 466, 112, 150);
        set_check(cover, on("dl_cover"));
        set_check(tags, on("dl_tags"));
        label("dl.range", 636, 112, 76);
        let range = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_RANGE, font), 714, 112, 130, 28);
        let hint = w(&tr("dl.range_hint"));
        SendMessageW(range, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);

        // 存放位置
        label("dl.dir", 16, 150, 44);
        let dir = put(create_ctrl(win, "EDIT", &save_dir().to_string_lossy(), WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_DIR, font), 62, 150, 558, 28);
        button("dl.browse", IDC_BROWSE, 628, 149, 84, 30);
        button("dl.open_dir", IDC_OPEN_DIR, 720, 149, 124, 30);

        // 動作
        put(create_ctrl(win, "BUTTON", &tr("dl.add"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_ADD, font), 16, 190, 190, 36);
        button("dl.stop_all", IDC_STOP_ALL, 214, 190, 110, 36);
        button("dl.clear_done", IDC_CLEAR, 332, 190, 130, 36);
        button("dl.prefs", IDC_PREFS, 714, 190, 130, 36);

        let list = put(create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, IDC_LIST, font), 16, 236, 828, 250);
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("dl.col_title", 296), ("dl.col_state", 196), ("dl.col_pct", 92), ("dl.col_size", 80), ("dl.col_speed", 80), ("dl.col_eta", 60)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = s(*wd);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let status = put(create_ctrl(win, "STATIC", &tr("dl.hint"), 0x80 | 0x200, 0, IDC_STATUS, font), 16, 492, 828, 24);
        button("dl.play", IDC_PLAY, 16, 522, 96, 34);
        button("dl.stop", IDC_STOP, 120, 522, 96, 34);
        button("dl.retry", IDC_RETRY, 224, 522, 96, 34);
        button("dl.remove", IDC_REMOVE, 328, 522, 96, 34);
        button("dlna.close", 2, 744, 522, 100, 34);

        let st = S { url, video, res, fmt, codec, afmt, cover, tags, range, dir, list, status, for_video: vec![l1, res, l2, fmt, l3, codec], for_music: vec![l4, afmt, cover, tags], font, rows: Vec::new() };
        ST.with(|c| *c.borrow_mut() = Some(st));
        show_mode(is_video);
        // 先放目前播放的網址，沒有就看剪貼簿
        let first = current_url().or_else(|| extract_urls(&clipboard_text(win)).into_iter().find(|u| !blocked(u)));
        if let Some(u) = first {
            set_text(url, &u);
        }
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(url);
        refresh();
    }
}

fn show_mode(video: bool) {
    with(|s| unsafe {
        for h in &s.for_video {
            ShowWindow(*h, if video { SW_SHOW } else { SW_HIDE });
        }
        for h in &s.for_music {
            ShowWindow(*h, if video { SW_HIDE } else { SW_SHOW });
        }
    });
}

fn set_status(t: &str) {
    if let Some(h) = with(|s| s.status) {
        if get_text(h) != t {
            set_text(h, t);
        }
    }
}

/// 讀視窗上的選項，順便記下來（下次開啟時一樣）
fn read_opts() -> Option<Opts> {
    let (video, res, fmt, codec, afmt, cover, tags, range, dir) = with(|s| unsafe { (checked(s.video), combo_sel(s.res), combo_sel(s.fmt), combo_sel(s.codec), combo_sel(s.afmt), checked(s.cover), checked(s.tags), get_text(s.range), get_text(s.dir)) })?;
    let yn = |b: bool| if b { "yes" } else { "no" };
    let pick = |l: &[&'static str], i: usize| l.get(i).copied().unwrap_or(l[0]);
    // 預設的資料夾不用記（之後預設位置改了會跟著走）
    let dir = if Path::new(dir.trim()) == default_dir() { String::new() } else { dir.trim().to_string() };
    for (k, v) in [
        ("dl_mode", if video { "video" } else { "music" }),
        ("dl_res", pick(RES, res)),
        ("dl_fmt", pick(FMT, fmt)),
        ("dl_codec", CODEC.get(codec).unwrap_or(&CODEC[0]).0),
        ("dl_afmt", pick(AFMT, afmt)),
        ("dl_cover", yn(cover)),
        ("dl_tags", yn(tags)),
        ("dl_dir", dir.as_str()),
    ] {
        if opt(k) != v {
            appcfg::set_ext(k, v);
        }
    }
    Some(Opts { range, ..stored_opts() })
}

fn add_clicked(win: HWND) {
    let Some(text) = with(|s| get_text(s.url)) else { return };
    let all = extract_urls(&text);
    if all.is_empty() {
        return set_status(&tr("dl.no_url"));
    }
    let urls: Vec<String> = all.iter().filter(|u| !blocked(u)).cloned().collect();
    let skipped = all.len() - urls.len();
    if urls.is_empty() {
        return set_status(&trf("dl.blocked", &[&skipped.to_string()]));
    }
    let title = w(&tr("dl.title"));
    unsafe {
        if crate::update::ytdlp_path().is_none() {
            if MessageBoxW(win, w(&tr("dl.need_ytdlp")).as_ptr(), title.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES {
                crate::update::open();
            }
            return;
        }
        if ffmpeg_dir().is_none() && !FF_BUSY.load(Ordering::Acquire) && !FF_SKIP.load(Ordering::Relaxed) {
            match MessageBoxW(win, w(&tr("dl.need_ffmpeg")).as_ptr(), title.as_ptr(), MB_YESNOCANCEL | MB_ICONQUESTION) {
                IDYES => install_ffmpeg_async(),
                IDNO => FF_SKIP.store(true, Ordering::Relaxed),
                _ => return,
            }
        }
    }
    let Some(opts) = read_opts() else { return };
    let mut added = 0;
    {
        let mut g = tasks();
        for u in &urls {
            // 同一個網址還在排隊或下載中就不重複加
            if !g.iter().any(|t| t.url == *u && matches!(t.st, St::Wait | St::Run)) {
                g.push(new_task(u, opts.clone()));
                added += 1;
            }
        }
    }
    with(|s| set_text(s.url, ""));
    let mut msg = if added > 0 { trf("dl.added", &[&added.to_string()]) } else { tr("dl.dup") };
    if skipped > 0 {
        msg = format!("{msg}　{}", trf("dl.blocked", &[&skipped.to_string()]));
    }
    if let Ok(mut n) = NOTE.lock() {
        if !FF_BUSY.load(Ordering::Acquire) {
            *n = msg;
        }
    }
    pump();
}

unsafe fn selected_rows(list: HWND) -> Vec<usize> {
    let (mut v, mut i) = (Vec::new(), -1isize);
    loop {
        i = SendMessageW(list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize);
        if i < 0 {
            return v;
        }
        v.push(i as usize);
    }
}

fn selected_ids() -> Vec<u64> {
    with(|s| unsafe { selected_rows(s.list) }.iter().filter_map(|i| s.rows.get(*i).map(|r| r.0)).collect()).unwrap_or_default()
}

unsafe fn set_cell(list: HWND, row: usize, col: i32, text: &str) {
    let t = w(text);
    let mut it: LVITEMW = std::mem::zeroed();
    it.iSubItem = col;
    it.pszText = t.as_ptr() as *mut u16;
    SendMessageW(list, LVM_SETITEMTEXTW, row, &it as *const _ as isize);
}

/// 把清單更新成現在的進度（只改有變的格子，不閃）
fn refresh() {
    DIRTY.store(false, Ordering::Release);
    let snap: Vec<(u64, [String; 6], St)> = tasks().iter().map(|t| (t.id, cells(t), t.st)).collect();
    with(|s| unsafe {
        let same = s.rows.len() == snap.len() && s.rows.iter().zip(&snap).all(|(a, b)| a.0 == b.0);
        if !same {
            SendMessageW(s.list, WM_SETREDRAW, 0, 0);
            SendMessageW(s.list, LVM_DELETEALLITEMS, 0, 0);
            for (i, (_, c, _)) in snap.iter().enumerate() {
                let t = w(&c[0]);
                let mut it: LVITEMW = std::mem::zeroed();
                it.mask = LVIF_TEXT;
                it.iItem = i as i32;
                it.pszText = t.as_ptr() as *mut u16;
                SendMessageW(s.list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
                for (col, text) in c.iter().enumerate().skip(1) {
                    set_cell(s.list, i, col as i32, text);
                }
            }
            SendMessageW(s.list, WM_SETREDRAW, 1, 0);
            InvalidateRect(s.list, null(), 1);
        } else {
            for (i, ((_, old), (_, new, _))) in s.rows.iter().zip(&snap).enumerate() {
                for col in 0..6 {
                    if old[col] != new[col] {
                        set_cell(s.list, i, col as i32, &new[col]);
                    }
                }
            }
        }
        s.rows = snap.iter().map(|(id, c, _)| (*id, c.clone())).collect();
    });
    let count = |k: St| snap.iter().filter(|x| x.2 == k).count().to_string();
    let note = NOTE.lock().map(|n| n.clone()).unwrap_or_default();
    let sum = if snap.is_empty() { tr("dl.hint") } else { trf("dl.summary", &[&count(St::Run), &count(St::Wait), &count(St::Done), &count(St::Fail)]) };
    set_status(&if note.is_empty() { sum } else if snap.is_empty() { note } else { format!("{sum}　｜　{note}") });
}

fn play(id: u64) {
    let f = tasks().iter().find(|t| t.id == id).and_then(|t| t.file.clone());
    match f.filter(|f| f.is_file()) {
        Some(f) => crate::app::load_files(&[f.to_string_lossy().into_owned()]),
        None => set_status(&tr("dl.no_file")),
    }
}

fn show_log(id: u64) {
    let Some((title, log)) = tasks().iter().find(|t| t.id == id).map(|t| (if t.title.is_empty() { t.url.clone() } else { t.title.clone() }, t.log.join("\r\n"))) else { return };
    crate::feats::show_text(&title, &log);
}

fn command(win: HWND, id: u32) {
    let sel = selected_ids();
    match id {
        IDC_ADD | 1 => add_clicked(win),
        IDC_PASTE => {
            let urls = extract_urls(&clipboard_text(win));
            if let Some(h) = with(|s| s.url).filter(|_| !urls.is_empty()) {
                let old = get_text(h);
                let mut v = extract_urls(&old);
                v.extend(urls.into_iter().filter(|u| !old.contains(u.as_str())));
                set_text(h, &v.join("\r\n"));
            }
        }
        IDC_CUR => match current_url() {
            Some(u) => {
                with(|s| set_text(s.url, &u));
            }
            None => set_status(&tr("dl.no_cur")),
        },
        IDC_VIDEO | IDC_MUSIC => show_mode(id == IDC_VIDEO),
        IDC_BROWSE => {
            if let Some(d) = pick_folder(win, &tr("dl.pick_dir")) {
                with(|s| set_text(s.dir, &d));
            }
        }
        IDC_OPEN_DIR => {
            let d = with(|s| get_text(s.dir)).unwrap_or_default();
            let d = if d.trim().is_empty() { save_dir() } else { PathBuf::from(d.trim()) };
            let _ = std::fs::create_dir_all(&d);
            shell_open(&d.to_string_lossy(), None);
        }
        IDC_STOP_ALL => {
            let ids: Vec<u64> = tasks().iter().filter(|t| matches!(t.st, St::Run | St::Wait)).map(|t| t.id).collect();
            ids.into_iter().for_each(stop);
        }
        IDC_CLEAR => {
            tasks().retain(|t| t.st != St::Done);
            notify();
        }
        IDC_PREFS => crate::prefs::open_named("pf.page.dl"),
        IDC_PLAY => {
            if let Some(i) = sel.first() {
                play(*i);
            }
        }
        IDC_STOP => sel.into_iter().for_each(stop),
        IDC_RETRY => {
            sel.into_iter().for_each(retry);
            pump();
        }
        IDC_REMOVE => {
            sel.into_iter().for_each(remove);
            pump();
        }
        IDC_COPY => {
            let urls: Vec<String> = tasks().iter().filter(|t| sel.contains(&t.id)).map(|t| t.url.clone()).collect();
            set_clipboard_text(win, &urls.join("\r\n"));
        }
        IDC_LOG => {
            if let Some(i) = sel.first() {
                show_log(*i);
            }
        }
        2 => unsafe {
            DestroyWindow(win);
        },
        _ => {}
    }
}

unsafe fn context_menu(win: HWND) {
    if selected_ids().is_empty() {
        return;
    }
    let m = CreatePopupMenu();
    for (id, k) in [(IDC_PLAY, "dl.play"), (IDC_STOP, "dl.stop"), (IDC_RETRY, "dl.retry"), (IDC_REMOVE, "dl.remove"), (0, ""), (IDC_COPY, "dl.copy_url"), (IDC_LOG, "dl.show_log")] {
        if id == 0 {
            AppendMenuW(m, MF_SEPARATOR, 0, null());
        } else {
            AppendMenuW(m, MF_STRING, id as usize, w(&tr(k)).as_ptr());
        }
    }
    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    let cmd = crate::menu::track(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, win);
    DestroyMenu(m);
    if cmd > 0 {
        command(win, cmd as u32);
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            // 在網址欄按 Enter 是換行，不是開始下載
            let id = loword(wp);
            if !(id == 1 && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() == with(|s| s.url).unwrap_or(null_mut())) {
                command(h, id);
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom as u32 == IDC_LIST {
                if hdr.code == NM_DBLCLK {
                    // 下載好的直接播放，其他的看記錄
                    if let Some(id) = selected_ids().first().copied() {
                        let done = tasks().iter().any(|t| t.id == id && t.file.is_some() && matches!(t.st, St::Done | St::Partial));
                        if done {
                            play(id);
                        } else {
                            show_log(id);
                        }
                    }
                } else if hdr.code == NM_RCLICK {
                    context_menu(h);
                }
            }
            0
        }
        WM_DL => {
            refresh();
            0
        }
        WM_CLOSE => {
            // 關掉視窗後還在排隊的會繼續在背景下載
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_DLG.store(0, Ordering::Relaxed);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(s.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Opts {
        Opts { video: true, res: "best".into(), fmt: "mkv".into(), codec: "any".into(), afmt: "mp3".into(), cover: true, tags: true, dir: PathBuf::from(r"D:\V"), name: NAMES[0].1.into(), sub_langs: "zh-TW, ja".into(), sub_fmt: "srt".into(), sponsor: "off".into(), frag: 4, ..Default::default() }
    }

    fn has(a: &[String], x: &[&str]) -> bool {
        a.windows(x.len()).any(|w| w.iter().zip(x).all(|(a, b)| a == b))
    }

    #[test]
    fn bahamut_is_refused() {
        for u in ["https://ani.gamer.com.tw/animeVideo.php?sn=12345", "HTTPS://ANI.GAMER.COM.TW/animeRef.php?sn=1", "https://bahamut.akamaized.net/x/playlist.m3u8", "https://forum.gamer.com.tw/C.php?bsn=1"] {
            assert!(blocked(u), "{u}");
        }
        assert!(!blocked("https://www.youtube.com/watch?v=abc"));
        assert!(!blocked("https://www.bilibili.com/video/BV1xx"));
    }

    #[test]
    fn urls_from_text() {
        let v = extract_urls("看這個 https://a.example/watch?v=1\r\n\"https://b.example/x\"  https://a.example/watch?v=1 ftp://no http://c");
        assert_eq!(v, ["https://a.example/watch?v=1", "https://b.example/x"]);
    }

    #[test]
    fn video_args() {
        let ff = PathBuf::from(r"C:\ff");
        let a = build_args(&base(), Some(&ff));
        assert!(has(&a, &["-f", "bv*+ba/b"]) && has(&a, &["--merge-output-format", "mkv"]) && has(&a, &["--ffmpeg-location", r"C:\ff"]));
        assert!(has(&a, &["-P", r"D:\V"]) && has(&a, &["-N", "4"]) && !a.contains(&"-S".to_string()) && !a.contains(&"--write-subs".to_string()));
        // 限制畫質、指定編碼、字幕
        let o = Opts { res: "1080p".into(), codec: "h264".into(), subs: true, sub_embed: true, embed_thumb: true, embed_meta: true, ..base() };
        let a = build_args(&o, Some(&ff));
        assert!(has(&a, &["-S", "res:1080,vcodec:h264,acodec:aac"]) && has(&a, &["--sub-langs", "zh-TW,ja"]) && has(&a, &["--convert-subs", "srt"]));
        assert!(a.contains(&"--embed-subs".to_string()) && a.contains(&"--embed-thumbnail".to_string()) && a.contains(&"--embed-chapters".to_string()));
        // webm 沒指定編碼時挑 VP9，而且不嵌縮圖
        let a = build_args(&Opts { fmt: "webm".into(), embed_thumb: true, ..base() }, Some(&ff));
        assert!(has(&a, &["-S", "res,vcodec:vp9,acodec:opus"]) && !a.contains(&"--embed-thumbnail".to_string()));
        // 沒有 FFmpeg：只拿合在一起的格式，不合併、不轉檔
        let a = build_args(&o, None);
        assert!(has(&a, &["-f", "b"]) && !a.iter().any(|x| x.starts_with("--merge") || x.starts_with("--embed") || x.starts_with("--convert") || x == "--ffmpeg-location"));
    }

    #[test]
    fn music_and_misc_args() {
        let ff = PathBuf::from(r"C:\ff");
        let o = Opts { video: false, subs: true, rate: "2M".into(), proxy: " http://127.0.0.1:7890 ".into(), sponsor: "remove".into(), no_playlist: true, range: "1-5, 8".into(), extra: "--no-mtime --match-title \"a b\"".into(), ..base() };
        let a = build_args(&o, Some(&ff));
        assert!(has(&a, &["-f", "ba/b"]) && has(&a, &["-x", "--audio-format", "mp3", "--audio-quality", "0"]) && a.contains(&"--embed-thumbnail".to_string()));
        // 音樂不抓字幕
        assert!(!a.contains(&"--write-subs".to_string()));
        assert!(has(&a, &["-r", "2M"]) && has(&a, &["--proxy", "http://127.0.0.1:7890"]) && has(&a, &["--playlist-items", "1-5,8"]) && a.contains(&"--no-playlist".to_string()));
        assert!(has(&a, &["--sponsorblock-remove", "sponsor,selfpromo,interaction,music_offtopic"]));
        assert!(has(&a, &["--no-mtime", "--match-title", "a b"]));
        // 亂填的限速、範圍不送出去
        let a = build_args(&Opts { rate: "fast".into(), range: "1;rm".into(), ..base() }, None);
        assert!(!a.contains(&"-r".to_string()) && !a.contains(&"--playlist-items".to_string()));
        let a = build_args(&Opts { video: false, afmt: "wav".into(), ..base() }, None);
        assert!(!a.contains(&"-x".to_string()));
    }

    #[test]
    fn progress_lines() {
        let mut t = new_task("https://x.example/v", base());
        t.st = St::Run;
        parse_line(&mut t, "[youtube] abc: Downloading webpage");
        assert_eq!(t.stage, "dl.s_parse");
        parse_line(&mut t, "[download] Downloading item 3 of 12");
        assert_eq!(t.item, "3/12");
        parse_line(&mut t, r#"[P]1048576|4194304|NA|524288.5|6|downloading|3|"\u7425\u73c0 \"A\"""#);
        assert_eq!((t.pct, t.total, t.speed, t.eta, t.stage), (25.0, 4194304.0, 524288.5, 6.0, "dl.s_down"));
        assert_eq!(t.title, "琥珀 \"A\"");
        // 不知道總大小時用估計值
        parse_line(&mut t, r#"[P]500|NA|2000|NA|NA|downloading|NA|"x""#);
        assert_eq!((t.pct, t.speed), (25.0, 0.0));
        parse_line(&mut t, r"[download] Destination: D:\V\a.f137.mp4");
        parse_line(&mut t, r"[download] Destination: D:\V\a.zh-TW.vtt");
        assert_eq!(t.file.as_deref(), Some(Path::new(r"D:\V\a.f137.mp4")));
        parse_line(&mut t, r#"[Merger] Merging formats into "D:\V\a.mkv""#);
        assert_eq!((t.stage, t.file.as_deref()), ("dl.s_merge", Some(Path::new(r"D:\V\a.mkv"))));
        parse_line(&mut t, r#"[Metadata] Adding metadata to "D:\V\a.mkv""#);
        assert_eq!(t.stage, "dl.s_post");
        parse_line(&mut t, "ERROR: [youtube] abc: Video unavailable");
        assert_eq!(t.err, "[youtube] abc: Video unavailable");
        parse_line(&mut t, r"[download] D:\V\b.mp4 has already been downloaded");
        assert_eq!((t.stage, t.pct, t.file.as_deref()), ("dl.s_exist", 100.0, Some(Path::new(r"D:\V\b.mp4"))));
    }

    #[test]
    fn exit_codes() {
        let run = |code: i32, stop: bool, item: &str| {
            let mut t = new_task("u", base());
            (t.st, t.stop, t.item) = (St::Run, stop, item.into());
            finish(&mut t, code);
            t.st
        };
        assert_eq!(run(0, false, ""), St::Done);
        assert_eq!(run(1, true, ""), St::Stop);
        assert_eq!(run(1, false, "2/5"), St::Partial);
        assert_eq!(run(1, false, ""), St::Fail);
        assert_eq!(run(101, false, ""), St::Done);
    }

        #[test]
    fn already_downloaded_gets_a_title() {
        let mut t = new_task("https://example.com/watch?v=1", Opts::default());
        parse_line(&mut t, r"[download] C:\Videos\Me at the zoo.mkv has already been downloaded");
        assert_eq!(t.title, "Me at the zoo");
        assert_eq!((t.stage, t.pct), ("dl.s_exist", 100.0));
        // 已經知道標題就不動
        let mut t = new_task("https://example.com/watch?v=1", Opts::default());
        t.title = "原本的標題".into();
        parse_line(&mut t, r"[download] C:\Videos\x.mkv has already been downloaded");
        assert_eq!(t.title, "原本的標題");
    }

    #[test]
    fn file_in_use_errors() {
        assert!(in_use_error("ERROR: Unable to rename file: [WinError 5] 存取被拒。: 'C:\\a.temp.mkv' -> 'C:\\a.mkv'"));
        assert!(in_use_error("[WinError 32] 程序無法存取檔案，因為檔案正由另一個程序使用。"));
        assert!(!in_use_error("ERROR: [youtube] abc: Video unavailable"));
    }

#[test]
    fn text_formats() {
        assert_eq!((size_text(0.0), size_text(1536.0), size_text(5.0 * 1048576.0), size_text(3.0 * 1073741824.0)), (String::new(), "2 KB".into(), "5.0 MB".into(), "3.00 GB".into()));
        assert_eq!((time_text(0.0), time_text(75.0), time_text(3725.0)), (String::new(), "1:15".into(), "1:02:05".into()));
        assert_eq!(split_args(r#" -a  "b c" d"" "#), ["-a", "b c", "d"]);
    }
}
