//! AI 字幕：用 whisper.cpp（whisper-cli）把對白轉成字幕，邊看邊產生。
//! - 第一次使用自動下載 whisper-cli（約 9 MB）與模型；VAD 模型（約 1 MB）用來略過沒有人聲的段落，減少亂冒字。
//! - 從目前播放位置開始，一小段一小段處理（先 30 秒讓字幕快點出現，之後每段 3 分鐘），
//!   辨識出一句就寫進 SRT 並重新載入，所以會一句一句跟上。跳到別處就從新位置開始。
//! - 結果存在 ai\subs\，下次看同一部直接用；做過的範圍記在 .cov，不重複辨識。
//! - 受保護的串流（動畫瘋等）不處理。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::mpv::{Event, Mpv};
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// 固定版本（和程式一起測試過的組合）
const WH_ZIP: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-x64.zip";
/// NVIDIA 顯示卡版（CUDA 12.4，驅動 528 版以上；支援 RTX 20～50 系列。壓縮檔約 653 MB，解開約 1.2 GB）
/// 舊版用的是 CUDA 11.8（太舊，新顯示卡跑不起來會退回 CPU）
const WH_CUDA_ZIP: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5454/whisper-bin-win-cuda-12.4.0-x64.zip";
const WH_CUDA_MB: u64 = 653;
const CUDA_FILES: &[&str] = &["ggml-cuda.dll", "cudart64_12.dll", "cublas64_12.dll", "cublasLt64_12.dll", "nvrtc64_120_0.dll", "nvrtc-builtins64_124.dll"];
const WH_FILES: &[&str] = &[
    "whisper-cli.exe",
    "whisper.dll",
    "ggml.dll",
    "ggml-base.dll",
    "ggml-cpu-x64.dll",
    "ggml-cpu-sse42.dll",
    "ggml-cpu-sandybridge.dll",
    "ggml-cpu-haswell.dll",
    "ggml-cpu-skylakex.dll",
    "ggml-cpu-cannonlake.dll",
    "ggml-cpu-cascadelake.dll",
    "ggml-cpu-icelake.dll",
    "ggml-cpu-alderlake.dll",
];
const MODEL_URLS: &[&str] = &["https://huggingface.co/ggerganov/whisper.cpp/resolve/main/", "https://hf-mirror.com/ggerganov/whisper.cpp/resolve/main/"];
const VAD_URLS: &[&str] = &["https://huggingface.co/ggml-org/whisper-vad/resolve/main/", "https://hf-mirror.com/ggml-org/whisper-vad/resolve/main/"];
const VAD_FILE: &str = "ggml-silero-v5.1.2.bin";

/// 目前位置往後最多先做多遠（秒）
const LOOKAHEAD: f64 = 900.0;
/// 第一段短一點，字幕早點出現
const FIRST_CHUNK: f64 = 30.0;
const CHUNK: f64 = 180.0;

pub struct WModel {
    pub key: &'static str,
    file: &'static str,
    /// 檔案的正確大小（位元組）：小於這個就是沒下載完整，要重新下載
    bytes: u64,
}

pub const MODELS: &[WModel] = &[
    WModel { key: "base", file: "ggml-base.bin", bytes: 147_951_465 },
    WModel { key: "small", file: "ggml-small.bin", bytes: 487_601_967 },
    WModel { key: "turbo", file: "ggml-large-v3-turbo-q5_0.bin", bytes: 574_041_195 },
    // 阿里巴巴 SenseVoice（sherpa-onnx 執行）：中日韓粵英，快很多、不會亂冒字或跳句
    WModel { key: "sensevoice", file: SV_MODEL_FILE, bytes: SV_MODEL_BYTES },
];

fn is_sv() -> bool {
    model().key == "sensevoice"
}

pub const LANGS: &[&str] = &["auto", "zh", "en", "ja", "ko"];

// ───────────── 設定 ─────────────

pub fn model() -> &'static WModel {
    let k = appcfg::ext("aisub_model", "");
    MODELS.iter().find(|m| m.key == k).unwrap_or_else(default_model)
}

/// 還沒選過模型時用哪一個：中文、日文、韓文介面用 SenseVoice（這幾種語言辨識比較準、速度快、不會亂冒字），
/// 其他語言用 Whisper base。已經下載過 Whisper base 的（以前的預設）繼續用，不會突然再要求下載另一個
fn default_model() -> &'static WModel {
    let base = &MODELS[0];
    if wdir().join(base.file).is_file() {
        return base;
    }
    let l = crate::lang::code();
    if ["zh", "ja", "ko"].iter().any(|p| l.starts_with(p)) {
        MODELS.iter().find(|m| m.key == "sensevoice").unwrap_or(base)
    } else {
        base
    }
}

pub fn lang() -> String {
    let l = appcfg::ext("aisub_lang", "auto");
    if LANGS.contains(&l.as_str()) {
        l
    } else {
        "auto".into()
    }
}

pub fn translate_on() -> bool {
    appcfg::ext_on("aisub_tr", false)
}

pub fn auto_on() -> bool {
    appcfg::ext_on("aisub_auto", false)
}

/// 運算裝置：auto（有 NVIDIA 顯示卡而且已下載加速元件就用）、cpu、cuda
pub const DEVICES: &[&str] = &["auto", "cpu", "cuda"];

pub fn device() -> String {
    let d = appcfg::ext("aisub_dev", "auto");
    if DEVICES.contains(&d.as_str()) {
        d
    } else {
        "auto".into()
    }
}

pub fn set_device(i: usize) {
    if let Some(d) = DEVICES.get(i) {
        appcfg::set_ext("aisub_dev", d);
        CUDA_BROKEN.store(false, Ordering::Release);
        if *d == "cuda" && nvidia_name().is_none() {
            osd(&tr("wh.no_nvidia"), 4000);
        }
        restart_if_active();
    }
}

/// 偵測到的 NVIDIA 顯示卡名稱
pub fn nvidia_name() -> Option<String> {
    crate::hw::get().gpus.iter().find(|g| g.vendor == 0x10DE).map(|g| g.name.clone())
}

fn cuda_dir() -> PathBuf {
    ai_dir().join("whisper-cuda12")
}

/// 舊版的 CUDA 11.8 元件（換成 12.4 後刪掉，省 600 MB）
fn old_cuda_dir() -> PathBuf {
    ai_dir().join("whisper-cuda")
}

fn cuda_installed() -> bool {
    std::iter::once("whisper-cli.exe").chain(CUDA_FILES.iter().copied()).all(|f| cuda_dir().join(f).metadata().map(|m| m.len() > 0).unwrap_or(false))
}

/// 這次執行 CUDA 失敗過就改用 CPU（換設定時重試）
static CUDA_BROKEN: AtomicBool = AtomicBool::new(false);

fn use_cuda() -> bool {
    if CUDA_BROKEN.load(Ordering::Acquire) {
        return false;
    }
    match device().as_str() {
        "cuda" => true,
        "cpu" => false,
        // 自動：裝過顯示卡元件（新版或舊版）就用顯示卡
        _ => nvidia_name().is_some() && (cuda_installed() || old_cuda_dir().exists()),
    }
}

/// 選單上顯示的「目前用什麼在算」
pub fn device_label() -> String {
    if is_sv() {
        return "SenseVoice · CPU".into();
    }
    if use_cuda() {
        nvidia_name().unwrap_or_else(|| "CUDA".into())
    } else {
        "CPU".into()
    }
}

pub fn set_model(i: usize) {
    if let Some(m) = MODELS.get(i) {
        appcfg::set_ext("aisub_model", m.key);
        restart_if_active();
    }
}

pub fn set_lang(i: usize) {
    if let Some(l) = LANGS.get(i) {
        appcfg::set_ext("aisub_lang", l);
        restart_if_active();
    }
}

pub fn toggle_translate() {
    appcfg::set_ext("aisub_tr", if translate_on() { "0" } else { "1" });
    restart_if_active();
}

pub fn toggle_auto() {
    let on = !auto_on();
    appcfg::set_ext("aisub_auto", if on { "1" } else { "0" });
    osd(&tr(if on { "wh.auto_on" } else { "wh.auto_off" }), 2500);
}

fn restart_if_active() {
    if active() {
        stop(false);
        start(true);
    }
}

// ───────────── 狀態 ─────────────

static GEN: AtomicU64 = AtomicU64::new(1);
/// 目前檔案正在用的字幕：(代數, SRT 路徑)
static ACTIVE: Mutex<Option<(u64, PathBuf)>> = Mutex::new(None);
static STATUS: Mutex<String> = Mutex::new(String::new());
/// 這一輪（gen）已經做完第一批：等待提示可以收起來了（就算這段沒有對白）
static FIRST_DONE: AtomicU64 = AtomicU64::new(0);
/// 執行中的 whisper-cli（關閉程式時一併結束）
static CHILD: Mutex<Option<u32>> = Mutex::new(None);

fn live(gen: u64) -> bool {
    GEN.load(Ordering::Acquire) == gen
}

pub fn active() -> bool {
    ACTIVE.lock().map(|g| g.is_some()).unwrap_or(false)
}

fn set_status(gen: u64, s: String) {
    if live(gen) {
        if let Ok(mut g) = STATUS.lock() {
            *g = s;
        }
    }
}

pub fn status_text() -> Option<String> {
    let s = STATUS.lock().ok()?.clone();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn osd(s: &str, ms: u32) {
    mpv().cmd(&["show-text", s, &ms.to_string()]);
}

fn ai_dir() -> PathBuf {
    crate::vocal::ai_dir()
}

fn wdir() -> PathBuf {
    ai_dir().join("whisper")
}

fn subs_dir() -> PathBuf {
    ai_dir().join("subs")
}

pub fn open_dir() {
    let d = subs_dir();
    let _ = std::fs::create_dir_all(&d);
    crate::util::shell_open(&d.to_string_lossy(), None);
}

fn kill_child() {
    if let Some(pid) = CHILD.lock().ok().and_then(|mut g| g.take()) {
        unsafe {
            use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                windows_sys::Win32::Foundation::CloseHandle(h);
            }
        }
    }
}

/// 程式結束時
pub fn shutdown() {
    GEN.fetch_add(1, Ordering::AcqRel);
    kill_child();
}

/// 換檔時（StartFile）：停止上一個檔案的辨識
pub fn on_start_file() {
    DEFER.store(false, Ordering::Release);
    GEN.fetch_add(1, Ordering::AcqRel);
    kill_child();
    if let Ok(mut a) = ACTIVE.lock() {
        *a = None;
    }
    if let Ok(mut s) = STATUS.lock() {
        s.clear();
    }
}

/// 檔案載入後：開了「自動」而且影片沒有字幕就自動產生
/// 自動產生：等第一個畫面出來再開始（whisper 和解碼很吃 CPU，載入時一起跑會讓開檔黑畫面很久）
static DEFER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn on_file_loaded() {
    if !auto_on() {
        return;
    }
    let has_sub = mpv().get_node("track-list").unwrap_or_default().as_array().iter().any(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub"));
    DEFER.store(!has_sub, Ordering::Release);
}

/// 開始播放（第一個畫面出現）：再等 1.5 秒才開始產生，不跟播放搶資源
pub fn on_playback_restart() {
    if !DEFER.swap(false, Ordering::AcqRel) {
        return;
    }
    let gen = GEN.load(Ordering::Acquire);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        if GEN.load(Ordering::Acquire) == gen && !active() {
            start(false);
        }
    });
}

/// 選單「AI 產生字幕」：開／關
pub fn toggle() {
    if active() {
        stop(true);
    } else {
        start(true);
    }
}

fn stop(remove: bool) {
    GEN.fetch_add(1, Ordering::AcqRel);
    kill_child();
    let srt = ACTIVE.lock().ok().and_then(|mut g| g.take()).map(|a| a.1);
    if let Ok(mut s) = STATUS.lock() {
        s.clear();
    }
    if remove {
        if let Some(p) = srt {
            if let Some(id) = track_id(&p) {
                mpv().cmd(&["sub-remove", &id.to_string()]);
            }
        }
        osd(&tr("wh.off"), 2000);
    }
}

#[derive(Clone)]
struct Resolved {
    url: String,
    headers: Vec<String>,
    ua: String,
    referrer: String,
}

#[derive(Clone)]
struct Src {
    path: String,
    aid: String,
    url: bool,
    resolved: Option<Resolved>,
    duration: f64,
}

fn current_src() -> Result<Src, String> {
    let m = mpv();
    if m.get_bool("idle-active") {
        return Err(String::new());
    }
    if crate::media::protected() {
        return Err(tr("ai.protected"));
    }
    let mut path = m.get_str("path").ok_or_else(String::new)?;
    let duration = m.get_f64("duration").unwrap_or(0.0);
    if duration <= 0.0 {
        return Err(tr("wh.no_live"));
    }
    let mut aid = "auto".to_string();
    for t in m.get_node("track-list").unwrap_or_default().as_array() {
        if t.get("type").and_then(|n| n.as_str()) == Some("audio") && t.get("selected").and_then(|n| n.as_bool()) == Some(true) {
            let ext = t.get("external-filename").and_then(|n| n.as_str()).map(|s| s.to_string());
            match ext {
                // AI 消人聲的伴奏軌沒有人聲，用原本的音軌
                Some(f) if Path::new(&f).starts_with(ai_dir()) => {}
                Some(f) => path = f,
                None => aid = t.get("id").and_then(|n| n.as_i64()).unwrap_or(1).to_string(),
            }
            break;
        }
    }
    let url = path.contains("://");
    // 網址已經被 yt-dlp 解析過：直接用解析好的串流網址＋標頭，不用每一段都再跑一次 yt-dlp（每次要十幾秒）
    let mut resolved = None;
    if url && path == m.get_str("path").unwrap_or_default() {
        if let Some(s) = m.get_str("stream-open-filename").filter(|s| !s.is_empty() && *s != path) {
            let hdr = m.get_node("http-header-fields").unwrap_or_default().as_array().iter().filter_map(|n| n.as_str().map(|s| s.to_string())).collect::<Vec<_>>();
            resolved = Some(Resolved { url: s, headers: hdr, ua: m.get_str("user-agent").unwrap_or_default(), referrer: m.get_str("referrer").unwrap_or_default() });
        }
    }
    Ok(Src { path, aid, url, duration, resolved })
}

fn start(manual: bool) {
    let src = match current_src() {
        Ok(s) => s,
        Err(e) => {
            if manual && !e.is_empty() {
                osd(&trf("wh.skip", &[&e]), 4000);
            }
            return;
        }
    };
    let gen = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    kill_child();
    // a4：時間對齊、語言判斷、模型下載不完整修正，舊版產生的（時間不準）不再沿用，重新產生
    let opts = format!("{}|{}|{}|b3", model().key, lang(), translate_on());
    let key = crate::vocal::key_of(&src.path, &src.aid, &opts);
    // 每部影片一個資料夾，檔名就是軌道名稱（重新載入時 mpv 會用檔名當標題）
    let srt = subs_dir().join(&key).join(format!("{}.srt", tr("wh.track")));
    let _ = std::fs::create_dir_all(subs_dir().join(&key));
    if let Ok(mut a) = ACTIVE.lock() {
        *a = Some((gen, srt.clone()));
    }
    // 之前做過的部分馬上顯示
    if srt.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        show_track(&srt, true);
        tl_kick(gen, &Doc::load(&srt));
    }
    osd(&tr("wh.starting"), 2500);
    crate::loadlog::mark("AI 字幕開始產生");
    // 第一句出來之前（下載、載入模型、辨識第一段，可能要幾十秒）一直在畫面上顯示目前進度，不會像當掉
    {
        let srt = srt.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            while live(gen) && track_id(&srt).is_none() && FIRST_DONE.load(Ordering::Acquire) != gen {
                let st = STATUS.lock().map(|s| s.clone()).unwrap_or_default();
                let msg = if st.is_empty() { tr("wh.starting") } else { st };
                osd(&format!("{msg}\n{}", tr("wh.first_wait")), 1500);
                std::thread::sleep(Duration::from_millis(1000));
            }
        });
    }
    std::thread::spawn(move || {
        let r = run(gen, &src, &srt);
        match r {
            Ok(()) => set_status(gen, String::new()),
            Err(e) if e.is_empty() => {}
            Err(e) => {
                if live(gen) {
                    if e == tr("ai.need_vcredist") {
                        crate::util::shell_open(crate::vocal::VCREDIST_URL, None);
                    }
                    osd(&trf("wh.fail", &[&e]), 6000);
                    set_status(gen, trf("wh.fail", &[&e]));
                }
            }
        }
        if live(gen) {
            kill_child();
        }
    });
}

// ───────────── 下載 ─────────────

/// 下載整個 zip 再取出需要的檔案（比逐檔 Range 下載可靠）
fn ensure_runtime(gen: u64, cuda: bool) -> Result<PathBuf, String> {
    let dir = if cuda { cuda_dir() } else { wdir() };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let files: Vec<&str> = if cuda { WH_FILES.iter().chain(CUDA_FILES.iter()).copied().collect() } else { WH_FILES.to_vec() };
    let missing: Vec<&str> = files.iter().copied().filter(|f| !dir.join(f).metadata().map(|m| m.len() > 0).unwrap_or(false)).collect();
    if missing.is_empty() {
        return Ok(dir.join("whisper-cli.exe"));
    }
    let (url, key, hint_mb) = if cuda { (WH_CUDA_ZIP, "wh.dl_cuda", WH_CUDA_MB) } else { (WH_ZIP, "wh.dl_runtime", 9) };
    let last_osd = Mutex::new(Instant::now() - Duration::from_secs(5));
    let prog = |got: u64, total: u64| {
        let total = if total > 0 { total } else { hint_mb * 1048576 };
        let msg = trf(key, &[&crate::vocal::mb(got), &crate::vocal::mb(total)]);
        set_status(gen, msg.clone());
        if let Ok(mut t) = last_osd.lock() {
            if t.elapsed().as_millis() > 1000 && live(gen) {
                *t = Instant::now();
                osd(&msg, 1500);
            }
        }
    };
    // 顯示卡版很大：邊下載邊寫進暫存檔，再一個一個取出（不把 650 MB 整個放進記憶體）
    let zip_p = ai_dir().join(if cuda { "whisper-cuda.zip.part" } else { "whisper.zip.part" });
    let r = crate::http::download_to_file(url, &zip_p, &prog);
    if let Err(er) = r {
        let _ = std::fs::remove_file(&zip_p);
        return Err(er);
    }
    if !live(gen) {
        let _ = std::fs::remove_file(&zip_p);
        return Err(String::new());
    }
    for f in missing {
        set_status(gen, trf("wh.extracting", &[f]));
        let data = match crate::vocal::zip_extract_file(&zip_p, &format!("Release/{f}")) {
            Ok(d) => d,
            Err(er) => {
                let _ = std::fs::remove_file(&zip_p);
                return Err(er);
            }
        };
        let p = dir.join(f);
        let tmp = p.with_extension("part");
        std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_file(&zip_p);
    if cuda {
        let _ = std::fs::remove_dir_all(old_cuda_dir());
    }
    Ok(dir.join("whisper-cli.exe"))
}

/// whisper 附的人聲偵測小工具：只找「有人在說話」的時間（不會把配樂、片頭曲當成說話）
const VAD_TOOL: &str = "whisper-vad-speech-segments.exe";

/// 舊版只下載了 whisper-cli：缺這個小工具就從 CPU 版壓縮檔補上（約 9 MB）；失敗就改用音量判斷
fn ensure_vad_tool() -> Option<PathBuf> {
    let p = wdir().join(VAD_TOOL);
    if p.metadata().map(|m| m.len() > 0).unwrap_or(false) {
        return Some(p);
    }
    let need: Vec<&str> = std::iter::once(VAD_TOOL).chain(WH_FILES.iter().copied()).filter(|f| !wdir().join(f).metadata().map(|m| m.len() > 0).unwrap_or(false)).collect();
    let zip = crate::http::download_progress(WH_ZIP, &[], &|_, _| {}).ok()?;
    std::fs::create_dir_all(wdir()).ok()?;
    for f in need {
        let data = crate::vocal::zip_extract(&zip, &format!("Release/{f}")).ok()?;
        let q = wdir().join(f);
        let tmp = q.with_extension("part");
        std::fs::write(&tmp, &data).ok()?;
        std::fs::rename(&tmp, &q).ok()?;
    }
    Some(p)
}

/// 找出這段聲音裡有人說話的時間（秒，從這段開頭算）
fn speech_regions(tool: &Path, vad_model: &Path, wav: &Path, len: f64) -> Option<Vec<(f64, f64)>> {
    let rel = |p: &Path| -> String {
        match p.strip_prefix(ai_dir()) {
            Ok(r) => format!("..\\{}", r.to_string_lossy()),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    };
    let (w, vm) = (rel(wav), rel(vad_model));
    let run = |extra: &[&str]| -> Option<std::process::Output> {
        let mut cmd = std::process::Command::new(tool);
        cmd.current_dir(wdir())
            .args(["-f", &w, "-vm", &vm, "-t", "2", "-np"])
            .args(extra)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        cmd.output().ok()
    };
    // 放寬：門檻 0.25、短到 0.1 秒的話也算（動畫裡「嗯」「欸？」這種短句常被略過）、前後多留 0.1 秒
    let loose = ["-vt", "0.25", "-vspd", "100", "-vsd", "150", "-vp", "100"];
    let out = match run(&loose) {
        Some(o) if o.status.success() => o,
        // 舊版不認得這些參數就用原本的設定
        _ => run(&["-vt", "0.4", "-vp", "60"])?,
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut v: Vec<(f64, f64)> = text
        .lines()
        .filter_map(|l| {
            let a = l.split("start =").nth(1)?.split(',').next()?.trim().parse::<f64>().ok()?;
            let b = l.split("end =").nth(1)?.trim().parse::<f64>().ok()?;
            Some((a, b))
        })
        .collect();
    if v.is_empty() {
        return if out.status.success() { Some(v) } else { None };
    }
    // 單位是 1/100 秒（新版）；數字超過這段長度就是 1/100 秒
    let max = v.iter().map(|x| x.1).fold(0.0, f64::max);
    if max > len * 1.5 + 2.0 {
        for x in v.iter_mut() {
            *x = (x.0 / 100.0, x.1 / 100.0);
        }
    }
    Some(v)
}

/// min：檔案至少要這麼大（位元組）才算下載完整
fn fetch(gen: u64, bases: &[&str], file: &str, min: u64, label: &str) -> Result<PathBuf, String> {
    let dir = ai_dir().join("models");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let p = dir.join(file);
    if p.metadata().map(|m| m.len() >= min).unwrap_or(false) {
        return Ok(p);
    }
    let mut last = String::new();
    for base in bases {
        let last_osd = Mutex::new(Instant::now() - Duration::from_secs(5));
        let prog = |got: u64, total: u64| {
            let total = if total > 0 { total } else { min };
            let s = trf("wh.dl_model", &[label, &crate::vocal::mb(got), &crate::vocal::mb(total)]);
            set_status(gen, s.clone());
            if let Ok(mut t) = last_osd.lock() {
                if t.elapsed().as_millis() > 1000 && live(gen) {
                    *t = Instant::now();
                    osd(&s, 1500);
                }
            }
        };
        match crate::http::download_progress(&format!("{base}{file}"), &[], &prog) {
            Ok(d) if d.len() as u64 >= min => {
                let tmp = p.with_extension("part");
                std::fs::write(&tmp, &d).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
                return Ok(p);
            }
            Ok(d) => last = format!("{} MB", crate::vocal::mb(d.len() as u64)),
            Err(e) => last = e,
        }
        if !live(gen) {
            return Err(String::new());
        }
    }
    Err(trf("ai.dl_fail", &[&last]))
}

// ───────────── 字幕資料 ─────────────

struct Doc {
    srt: PathBuf,
    cov_p: PathBuf,
    segs: Vec<(f64, f64, String)>,
    cov: Vec<(f64, f64)>,
}

enum Plan {
    Done,
    Wait,
    Range(f64, f64),
}

fn parse_ts(s: &str) -> Option<f64> {
    // 00:01:02.345 或 00:01:02,345
    let s = s.trim().replace(',', ".");
    let mut it = s.split(':');
    let h: f64 = it.next()?.parse().ok()?;
    let m: f64 = it.next()?.parse().ok()?;
    let sec: f64 = it.next()?.parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + sec)
}

fn fmt_ts(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

impl Doc {
    fn load(srt: &Path) -> Doc {
        let cov_p = srt.with_extension("cov");
        let mut d = Doc { srt: srt.to_path_buf(), cov_p, segs: Vec::new(), cov: Vec::new() };
        if let Ok(s) = std::fs::read_to_string(srt) {
            for block in s.replace("\r\n", "\n").split("\n\n") {
                let mut lines = block.lines().filter(|l| !l.trim().is_empty());
                let _ = lines.next();
                let Some(times) = lines.next() else { continue };
                let Some((a, b)) = times.split_once("-->") else { continue };
                let (Some(a), Some(b)) = (parse_ts(a), parse_ts(b)) else { continue };
                let text: Vec<&str> = lines.collect();
                if !text.is_empty() {
                    d.segs.push((a, b, text.join("\n")));
                }
            }
        }
        if let Ok(s) = std::fs::read_to_string(&d.cov_p) {
            for l in s.lines() {
                if let Some((a, b)) = l.split_once(' ') {
                    if let (Ok(a), Ok(b)) = (a.parse::<f64>(), b.parse::<f64>()) {
                        d.cov.push((a, b));
                    }
                }
            }
        }
        d.merge();
        d
    }

    fn merge(&mut self) {
        self.cov.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out: Vec<(f64, f64)> = Vec::new();
        for c in self.cov.drain(..) {
            match out.last_mut() {
                Some(l) if c.0 <= l.1 + 0.5 => l.1 = l.1.max(c.1),
                _ => out.push(c),
            }
        }
        self.cov = out;
    }

    fn covered(&self, t: f64) -> bool {
        self.cov.iter().any(|c| c.0 - 1.0 <= t && t < c.1)
    }

    fn cover(&mut self, a: f64, b: f64) {
        if b > a {
            self.cov.push((a, b));
            self.merge();
        }
    }

    fn next_range(&self, pos: f64, dur: f64) -> Plan {
        // 剛開始播放就從頭做起
        let mut s = if pos < 3.0 { 0.0 } else { pos };
        for c in &self.cov {
            if c.0 - 1.0 <= s && s < c.1 {
                s = c.1;
            }
        }
        if s >= dur - 0.3 {
            let all = self.cov.first().map(|c| c.0 <= 0.5 && c.1 >= dur - 0.5).unwrap_or(false);
            return if all { Plan::Done } else { Plan::Wait };
        }
        if s - pos > LOOKAHEAD {
            return Plan::Wait;
        }
        let len = if s - pos < 20.0 { FIRST_CHUNK } else { CHUNK };
        let next = self.cov.iter().map(|c| c.0).filter(|&a| a > s + 0.5).fold(f64::MAX, f64::min);
        Plan::Range(s, (s + len).min(next).min(dur))
    }

    fn save(&mut self) {
        self.segs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = String::new();
        for (i, (a, b, t)) in self.segs.iter().enumerate() {
            out.push_str(&format!("{}\r\n{} --> {}\r\n{}\r\n\r\n", i + 1, fmt_ts(*a), fmt_ts(*b), t.replace('\n', "\r\n")));
        }
        let tmp = self.srt.with_extension("srt.part");
        if std::fs::write(&tmp, out.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, &self.srt);
        }
        let cov: String = self.cov.iter().map(|(a, b)| format!("{a:.3} {b:.3}\n")).collect();
        let _ = std::fs::write(&self.cov_p, cov);
    }
}

// ───────────── 字幕軌 ─────────────

fn same_path(a: &str, b: &Path) -> bool {
    let n = |s: &str| s.replace('/', "\\").to_lowercase();
    n(a) == n(&b.to_string_lossy())
}

fn track_ids(srt: &Path) -> Vec<i64> {
    mpv()
        .get_node("track-list")
        .unwrap_or_default()
        .as_array()
        .iter()
        .filter(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub") && t.get("external-filename").and_then(|n| n.as_str()).map(|f| same_path(f, srt)).unwrap_or(false))
        .filter_map(|t| t.get("id").and_then(|n| n.as_i64()))
        .collect()
}

fn track_id(srt: &Path) -> Option<i64> {
    track_ids(srt).into_iter().next()
}

/// 第一次加入字幕軌並選取；之後用 sub-reload 更新內容（字幕不會消失再出現）
fn show_track(srt: &Path, select: bool) {
    let m = mpv();
    match track_id(srt) {
        Some(id) => {
            // 背景更新時，等目前這句字幕播完再重新載入，不然同一句會閃一下又出現
            if !select {
                wait_sub_gap("sub-text");
            }
            m.cmd(&["sub-reload", &id.to_string()])
        }
        None => m.cmd(&["sub-add", &srt.to_string_lossy(), if select { "select" } else { "auto" }, &tr("wh.track")]),
    }
}

/// 等到畫面上沒有字幕（句子之間的空檔）再回來，最多等 4 秒；暫停中就不用等
fn wait_sub_gap(prop: &str) {
    let m = mpv();
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(4) {
        if m.get_bool("pause") || m.get_str(prop).map(|t| t.trim().is_empty()).unwrap_or(true) {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

// ───────────── 時間對齊 ─────────────

/// whisper 給的時間常常比實際說話早開始、晚結束（尤其句子前後有音樂或安靜時），
/// 字幕看起來就像「對不上」。用聲音的音量找出真正開口和講完的時間，把字幕貼上去。
struct Speech {
    /// 每 20 毫秒一格的音量
    rms: Vec<f32>,
    /// 判斷「有在說話」的門檻
    th: f32,
    /// 人聲偵測（Silero VAD）找到的說話時間；沒有就只用音量判斷
    regions: Option<Vec<(f64, f64)>>,
}

const FRAME: f64 = 0.02;

impl Speech {
    fn load(wav: &Path) -> Option<Speech> {
        let b = std::fs::read(wav).ok()?;
        // 找 data 區塊（16 kHz 單聲道 16-bit）
        let mut i = 12;
        let mut data = None;
        while i + 8 <= b.len() {
            let id = &b[i..i + 4];
            let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
            if id == b"data" {
                data = Some(&b[i + 8..(i + 8 + len).min(b.len())]);
                break;
            }
            i += 8 + len + (len & 1);
        }
        let data = data?;
        let per = (16000.0 * FRAME) as usize * 2;
        let rms: Vec<f32> = data
            .chunks(per)
            .map(|c| {
                let n = c.len() / 2;
                if n == 0 {
                    return 0.0;
                }
                let sum: f64 = c.chunks_exact(2).map(|x| (i16::from_le_bytes([x[0], x[1]]) as f64).powi(2)).sum();
                (sum / n as f64).sqrt() as f32
            })
            .collect();
        if rms.len() < 50 {
            return None;
        }
        // 背景（安靜或配樂）大約是第 30 百分位的音量；說話要明顯比它大
        let mut v = rms.clone();
        v.sort_by(|a, b| a.total_cmp(b));
        let floor = v[v.len() * 3 / 10];
        let th = (floor * 2.5).max(250.0);
        Some(Speech { rms, th, regions: None })
    }

    /// 對齊一句字幕。有人聲偵測結果時用它（不會被配樂、片頭曲騙）；
    /// 一句字幕拉得比內容該有的長很多（whisper 跨過被略過的安靜／配樂段落時會這樣），就縮回那句話真正說的範圍
    fn align(&self, a: f64, b: f64, text: &str) -> (f64, f64) {
        // 依字數估計這句大概要講多久（中日文一個字約 0.18 秒，英文一個字母約 0.07 秒）
        let cjk = text.chars().filter(|c| (*c as u32) >= 0x3000).count() as f64;
        let other = text.chars().filter(|c| c.is_alphanumeric() && (*c as u32) < 0x3000).count() as f64;
        let expect = (0.6 + cjk * 0.18 + other * 0.07).clamp(0.8, 10.0);
        let max_ok = expect * 2.0 + 1.5;
        let Some(regs) = self.regions.as_ref().filter(|r| !r.is_empty()) else {
            // 沒有人聲偵測：只用音量，再把太長的截短
            let (na, nb) = self.snap(a, b);
            return (na, nb.min(na + max_ok));
        };
        // 這句範圍內的說話段落（只碰到頭尾一點點的是上一句的尾巴／下一句的開頭，不算）
        let mut hit: Vec<(f64, f64)> = regs.iter().copied().filter(|r| r.1 > a + 0.3 && r.0 < b - 0.3).collect();
        if hit.is_empty() {
            hit = regs.iter().copied().filter(|r| r.1 > a - 0.2 && r.0 < b + 0.2).collect();
        }
        if hit.is_empty() {
            // 這段完全沒人說話：找後面 3 秒內最近開口的地方
            if let Some(r) = regs.iter().find(|r| r.0 >= a && r.0 <= a + 3.0) {
                return (r.0, (r.1 + 0.3).min(r.0 + max_ok).max(r.0 + 0.8));
            }
            return (a, b.min(a + max_ok));
        }
        // 停頓不到 0.6 秒的算同一口氣
        let mut groups: Vec<(f64, f64)> = Vec::new();
        for r in hit {
            match groups.last_mut() {
                Some(g) if r.0 - g.1 <= 0.6 => g.1 = g.1.max(r.1),
                _ => groups.push(r),
            }
        }
        // whisper 跨過被略過的段落時，「開始」常常被算到前一段說話的結尾（結束通常是對的），
        // 所以從最後一口氣往前接，接到夠這句講完為止
        let last = *groups.last().unwrap_or(&(a, b));
        let mut start = last.0;
        let mut talk = last.1.min(b) - last.0.max(a);
        for g in groups.iter().rev().skip(1) {
            if talk >= expect * 0.5 || last.1 - g.0 > max_ok {
                break;
            }
            talk += g.1.min(b) - g.0.max(a);
            start = g.0;
        }
        // 開始：在安靜處就移到開口；原本就在說話中（離開口超過 0.4 秒）就不動
        let na = if a < start || a - start < 0.4 { start } else { a };
        // 結束：講完多留 0.3 秒，但不超過 whisper 原本的結束太多（下一句接著講時不能蓋過去）
        let mut nb = (last.1 + 0.3).min(b + 0.3);
        if nb - na > max_ok {
            nb = na + max_ok;
        }
        if nb - na < 0.8 {
            nb = na + 0.8;
        }
        (na, nb)
    }

    fn voiced(&self, t: f64) -> bool {
        // 前後各一格一起看，避免一個雜音就算說話
        let i = (t / FRAME) as isize;
        let at = |k: isize| self.rms.get(k.max(0) as usize).copied().unwrap_or(0.0);
        at(i) > self.th && (at(i - 1) > self.th || at(i + 1) > self.th)
    }

    /// 回傳對齊後的 (開始, 結束)，時間以這段音訊開頭為 0
    fn snap(&self, a: f64, b: f64) -> (f64, f64) {
        if b <= a {
            return (a, b);
        }
        let len = self.rms.len() as f64 * FRAME;
        // 開始：往後找第一個開口的地方（最多移 1.2 秒）；開頭已經在說話就往前找起點（最多 0.6 秒）
        let mut na = a;
        if self.voiced(a) {
            let mut t = a;
            while t > (a - 0.6).max(0.0) && self.voiced(t - FRAME) {
                t -= FRAME;
            }
            na = t;
        } else {
            let mut t = a;
            while t < (a + 1.2).min(b - 0.3) {
                if self.voiced(t) {
                    na = t;
                    break;
                }
                t += FRAME;
            }
        }
        // 結束：往前找最後一個還在說話的地方，多留 0.3 秒讓眼睛讀完（最多縮 2.5 秒）
        let mut nb = b;
        let end = b.min(len);
        let mut t = end;
        while t > (end - 2.5).max(na + 0.5) {
            if self.voiced(t - FRAME) {
                nb = (t + 0.3).min(b);
                break;
            }
            t -= FRAME;
        }
        // 至少顯示 0.8 秒
        if nb - na < 0.8 {
            nb = na + 0.8;
        }
        (na, nb)
    }
}

// ───────────── 翻譯成第二字幕 ─────────────

/// 一邊產生 AI 字幕，一邊翻譯成另一種語言，當第二字幕（畫面上方）顯示；"" ＝不翻譯
pub fn tl_lang() -> String {
    appcfg::ext("aisub_tl", "")
}

pub fn set_tl_lang(i: usize) {
    let code = if i == 0 { String::new() } else { crate::feats::TR_LANGS.get(i - 1).map(|l| l.0.to_string()).unwrap_or_default() };
    appcfg::set_ext("aisub_tl", &code);
    if code.is_empty() {
        let p = TL_SRC.lock().ok().and_then(|g| g.as_ref().map(|x| x.1.clone()));
        if let Some(p) = p {
            for id in track_ids(&p) {
                mpv().cmd(&["sub-remove", &id.to_string()]);
            }
        }
        osd(&tr("wh.tl_off"), 2000);
        return;
    }
    let name = crate::feats::TR_LANGS.iter().find(|l| l.0 == code).map(|l| l.1).unwrap_or("");
    osd(&trf("wh.tl_on", &[name]), 2500);
    // 已經有的字幕馬上翻
    let cur = ACTIVE.lock().ok().and_then(|g| g.clone());
    if let Some((gen, srt)) = cur {
        let doc = Doc::load(&srt);
        tl_kick(gen, &doc);
    }
}

/// (gen, 翻譯檔路徑, 來源句子)
type TlSrc = (u64, PathBuf, Vec<(f64, f64, String)>);
static TL_SRC: Mutex<Option<TlSrc>> = Mutex::new(None);
static TL_BUSY: AtomicBool = AtomicBool::new(false);
static VAD_TOOL_PATH: Mutex<Option<PathBuf>> = Mutex::new(None);

fn tl_path(srt: &Path, code: &str) -> PathBuf {
    srt.with_extension(format!("{code}.srt"))
}

/// 有新句子：交給翻譯執行緒（同時只跑一個，翻完會再檢查有沒有更新）
fn tl_kick(gen: u64, doc: &Doc) {
    let code = tl_lang();
    if code.is_empty() || doc.segs.is_empty() {
        return;
    }
    if let Ok(mut g) = TL_SRC.lock() {
        *g = Some((gen, tl_path(&doc.srt, &code), doc.segs.clone()));
    }
    if TL_BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        tl_worker(&code);
        TL_BUSY.store(false, Ordering::Release);
    });
}

fn tl_key(a: f64, t: &str) -> String {
    format!("{}|{t}", fmt_ts(a))
}

fn tl_worker(code: &str) {
    let mut done: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut loaded_from: Option<PathBuf> = None;
    let mut shown_once = false;
    loop {
        let Some((gen, path, segs)) = TL_SRC.lock().ok().and_then(|g| g.clone()) else { return };
        if !live(gen) || tl_lang() != code {
            return;
        }
        // 換了影片：讀回之前翻好的
        if loaded_from.as_ref() != Some(&path) {
            done.clear();
            let old = Doc::load(&path);
            let src_old = Doc::load(&path.with_extension("").with_extension("srt"));
            for (a, _, t) in &old.segs {
                if let Some(s) = src_old.segs.iter().find(|x| (x.0 - a).abs() < 0.01) {
                    done.insert(tl_key(s.0, &s.2), t.clone());
                }
            }
            loaded_from = Some(path.clone());
        }
        // 先翻快要播到的句子
        let pos = mpv().get_f64("time-pos").unwrap_or(0.0);
        let mut todo: Vec<&(f64, f64, String)> = segs.iter().filter(|x| !done.contains_key(&tl_key(x.0, &x.2))).collect();
        if todo.is_empty() {
            if !shown_once {
                tl_write(&path, &segs, &done);
                shown_once = true;
            }
            // 等新的句子
            std::thread::sleep(Duration::from_millis(1500));
            let same = TL_SRC.lock().ok().and_then(|g| g.as_ref().map(|x| x.2.len() == segs.len() && x.1 == path)).unwrap_or(false);
            if same {
                return;
            }
            continue;
        }
        todo.sort_by(|x, y| {
            let dx = if x.1 >= pos { x.0 - pos } else { 1e9 + pos - x.0 };
            let dy = if y.1 >= pos { y.0 - pos } else { 1e9 + pos - y.0 };
            dx.total_cmp(&dy)
        });
        let batch: Vec<&(f64, f64, String)> = todo.into_iter().take(12).collect();
        // 一次送多句（用換行分開），對不起來就一句一句翻
        let joined = batch.iter().map(|x| x.2.replace('\n', " ")).collect::<Vec<_>>().join("\n");
        let mut ok = false;
        if let Ok(t) = crate::feats::translate(&joined, code) {
            let lines: Vec<&str> = t.split('\n').map(|l| l.trim()).collect();
            if lines.len() == batch.len() {
                for (x, l) in batch.iter().zip(lines) {
                    done.insert(tl_key(x.0, &x.2), l.to_string());
                }
                ok = true;
            }
        }
        if !ok {
            for x in &batch {
                match crate::feats::translate(&x.2, code) {
                    Ok(t) => {
                        done.insert(tl_key(x.0, &x.2), t.trim().to_string());
                    }
                    Err(_) => {
                        // 連不上翻譯服務：先停，下次有新句子再試
                        osd(&tr("wh.tl_fail"), 3000);
                        return;
                    }
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        if !live(gen) {
            return;
        }
        tl_write(&path, &segs, &done);
        shown_once = true;
        std::thread::sleep(Duration::from_millis(300));
    }
}

fn tl_write(path: &Path, segs: &[(f64, f64, String)], done: &std::collections::HashMap<String, String>) {
    let mut out = String::new();
    let mut n = 0;
    for (a, b, t) in segs {
        if let Some(x) = done.get(&tl_key(*a, t)) {
            n += 1;
            out.push_str(&format!("{n}\r\n{} --> {}\r\n{}\r\n\r\n", fmt_ts(*a), fmt_ts(*b), x));
        }
    }
    if n == 0 {
        return;
    }
    let tmp = path.with_extension("part");
    if std::fs::write(&tmp, out.as_bytes()).is_err() || std::fs::rename(&tmp, path).is_err() {
        return;
    }
    let m = mpv();
    match track_id(path) {
        Some(id) => {
            wait_sub_gap("secondary-sub-text");
            m.cmd(&["sub-reload", &id.to_string()])
        }
        None => {
            let code = tl_lang();
            let name = crate::feats::TR_LANGS.iter().find(|l| l.0 == code).map(|l| l.1).unwrap_or("");
            m.cmd(&["sub-add", &path.to_string_lossy(), "auto", &trf("wh.tl_track", &[name])]);
        }
    }
    // 第二字幕沒被佔用（例如彈幕）就顯示在第二字幕
    let sec = m.get_str("secondary-sid").unwrap_or_default();
    if sec == "no" || sec.is_empty() || sec == "auto" {
        if let Some(id) = track_id(path) {
            let _ = m.set_prop("secondary-sid", &id.to_string());
        }
    }
}

// ───────────── 文字處理 ─────────────

/// whisper 常見的「幻覺」句（安靜片段亂冒出來的固定句子）
const JUNK: &[&str] = &["Amara.org", "點贊", "点赞", "訂閱", "订阅", "明鏡", "明镜", "字幕志愿者", "字幕志願者", "字幕由", "ご視聴ありがとうございました", "請不吝", "请不吝"];

fn clean(text: &str) -> Option<String> {
    let t = text.trim();
    if t.is_empty() || (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('(') && t.ends_with(')') && t.chars().count() < 12) {
        return None;
    }
    if JUNK.iter().any(|j| t.contains(j)) {
        return None;
    }
    Some(t.to_string())
}

/// 中文介面時，中文結果統一成介面用的字（繁／簡），用 Windows 內建的轉換
fn to_ui_script(text: &str) -> String {
    let ui = crate::lang::code();
    if !ui.starts_with("zh") {
        return text.to_string();
    }
    let has_han = text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
    let has_kana = text.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
    if !has_han || has_kana {
        return text.to_string();
    }
    // LCMAP_TRADITIONAL_CHINESE / LCMAP_SIMPLIFIED_CHINESE
    let flag: u32 = if ui == "zh-CN" { 0x0200_0000 } else { 0x0400_0000 };
    let src: Vec<u16> = text.encode_utf16().collect();
    let loc = crate::util::w(if ui == "zh-CN" { "zh-CN" } else { "zh-TW" });
    unsafe {
        use windows_sys::Win32::Globalization::LCMapStringEx;
        let n = LCMapStringEx(loc.as_ptr(), flag, src.as_ptr(), src.len() as i32, std::ptr::null_mut(), 0, std::ptr::null(), std::ptr::null(), 0);
        if n <= 0 {
            return text.to_string();
        }
        let mut out = vec![0u16; n as usize];
        let n = LCMapStringEx(loc.as_ptr(), flag, src.as_ptr(), src.len() as i32, out.as_mut_ptr(), n, std::ptr::null(), std::ptr::null(), 0);
        if n <= 0 {
            return text.to_string();
        }
        String::from_utf16_lossy(&out[..n as usize])
    }
}

// ───────────── 語言自動判斷後鎖定 ─────────────

/// 「自動」語言時 whisper 每一段都重新猜語言；有配樂或很安靜的段落常常猜錯，
/// 就冒出 Louise、Kathy、verdad 這類別的語言亂字（大模型更明顯）。
/// 前面的字幕看得出是哪種語言後，就固定用那個語言。(gen, 語言)
static FILE_LANG: Mutex<Option<(u64, String)>> = Mutex::new(None);

fn script_counts(t: &str) -> (usize, usize, usize, usize) {
    let (mut kana, mut hangul, mut han, mut latin) = (0, 0, 0, 0);
    for c in t.chars() {
        match c as u32 {
            0x3040..=0x30FF | 0x31F0..=0x31FF => kana += 1,
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => han += 1,
            _ if c.is_ascii_alphabetic() => latin += 1,
            _ => {}
        }
    }
    (kana, hangul, han, latin)
}

/// 從已經辨識出的字幕判斷語言（字太少就不判斷）
fn guess_lang(segs: &[(f64, f64, String)]) -> Option<&'static str> {
    let all: String = segs.iter().map(|x| x.2.as_str()).collect();
    let (kana, hangul, han, latin) = script_counts(&all);
    let total = kana + hangul + han + latin;
    if total < 40 {
        return None;
    }
    let f = |n: usize| n as f64 / total as f64;
    if kana >= 8 && f(kana) > 0.12 {
        Some("ja")
    } else if f(hangul) > 0.5 {
        Some("ko")
    } else if f(han) > 0.5 {
        Some("zh")
    } else if f(latin) > 0.7 && total >= 120 {
        Some("en")
    } else {
        None
    }
}

/// 目前音軌標示的語言
fn audio_track_lang() -> Option<&'static str> {
    let tracks = mpv().get_node("track-list").unwrap_or_default();
    let t = tracks.as_array().iter().find(|t| t.get("type").and_then(|n| n.as_str()) == Some("audio") && t.get("selected").and_then(|n| n.as_bool()) == Some(true))?.clone();
    let l = t.get("lang").and_then(|n| n.as_str())?.to_ascii_lowercase();
    match l.as_str() {
        "ja" | "jpn" | "jp" => Some("ja"),
        "zh" | "chi" | "zho" | "cmn" | "yue" | "chs" | "cht" => Some("zh"),
        "en" | "eng" => Some("en"),
        "ko" | "kor" => Some("ko"),
        _ => None,
    }
}

/// 這次要給 whisper 的語言
fn eff_lang(gen: u64) -> String {
    let l = lang();
    if l != "auto" {
        return l;
    }
    FILE_LANG.lock().ok().and_then(|g| g.as_ref().filter(|x| x.0 == gen).map(|x| x.1.clone())).unwrap_or(l)
}

fn lock_lang(gen: u64, segs: &[(f64, f64, String)]) {
    // SenseVoice 自己用假名比例判斷（見 transcribe_sv）
    if is_sv() || lang() != "auto" || eff_lang(gen) != "auto" {
        return;
    }
    if let Some(l) = guess_lang(segs) {
        if let Ok(mut g) = FILE_LANG.lock() {
            *g = Some((gen, l.to_string()));
        }
    }
}

/// 語言已經確定時，明顯是別種語言的亂字丟掉（例如日文片裡冒出一個英文字）
fn fits_lang(l: &str, t: &str) -> bool {
    let (kana, hangul, han, latin) = script_counts(t);
    match l {
        "ja" | "zh" => kana + han > 0 || latin == 0,
        "ko" => hangul > 0 || latin == 0,
        _ => true,
    }
}

/// 「[00:00:01.000 --> 00:00:04.500]  文字」
fn parse_line(line: &str) -> Option<(f64, f64, String)> {
    let l = line.trim_start();
    let rest = l.strip_prefix('[')?;
    let close = rest.find(']')?;
    let (a, b) = rest[..close].split_once("-->")?;
    Some((parse_ts(a)?, parse_ts(b)?, rest[close + 1..].trim().to_string()))
}

// ───────────── 主流程 ─────────────

fn run(gen: u64, src: &Src, srt: &Path) -> Result<(), String> {
    let sv = is_sv();
    let mut cuda = !sv && use_cuda();
    let mut cli = if sv { ensure_sv(gen)? } else { match ensure_runtime(gen, cuda) {
        Ok(c) => c,
        Err(e) if cuda && !e.is_empty() => {
            // 加速元件下載失敗：先用 CPU
            osd(&trf("wh.cuda_fail", &[&e]), 5000);
            CUDA_BROKEN.store(true, Ordering::Release);
            cuda = false;
            ensure_runtime(gen, false)?
        }
        Err(e) => return Err(e),
    } };
    let m = model();
    let model_p = if sv { sv_model(gen)? } else { fetch(gen, MODEL_URLS, m.file, m.bytes, m.file)? };
    // VAD 失敗不影響辨識
    let vad = fetch(gen, VAD_URLS, VAD_FILE, 800_000, VAD_FILE).ok();
    let vad_tool = if vad.is_some() { ensure_vad_tool() } else { None };
    if let Ok(mut g) = VAD_TOOL_PATH.lock() {
        *g = vad_tool;
    }
    std::fs::create_dir_all(subs_dir()).map_err(|e| e.to_string())?;
    let tmp = wdir().join("tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut doc = Doc::load(srt);
    let mut shown = !doc.segs.is_empty();
    // 音軌有標語言（例如 jpn）就直接用，不用猜
    if lang() == "auto" {
        if let Some(l) = audio_track_lang() {
            if let Ok(mut g) = FILE_LANG.lock() {
                *g = Some((gen, l.to_string()));
            }
        }
    }
    lock_lang(gen, &doc.segs);
    loop {
        if !live(gen) {
            return Err(String::new());
        }
        let pos = mpv().get_f64("time-pos").unwrap_or(0.0);
        match doc.next_range(pos, src.duration) {
            Plan::Done => {
                set_status(gen, tr("wh.done"));
                return Ok(());
            }
            Plan::Wait => {
                let done_to = doc.cov.iter().find(|c| c.0 - 1.0 <= pos && pos < c.1 + 1.0).map(|c| c.1).unwrap_or(pos);
                set_status(gen, trf("wh.ahead", &[&crate::util::fmt_time(done_to)]));
                std::thread::sleep(Duration::from_millis(1000));
            }
            Plan::Range(s, e) => {
                set_status(gen, trf("wh.working", &[&crate::util::fmt_time(s), &device_label()]));
                let wav = tmp.join("chunk.wav");
                decode_chunk(gen, src, s, e, &wav)?;
                match transcribe(gen, &cli, &model_p, vad.as_deref(), &wav, (pos, s, e), &mut doc, &mut shown) {
                    Ok(()) => {
                        FIRST_DONE.store(gen, Ordering::Release);
                        lock_lang(gen, &doc.segs);
                        // 發現顯示卡其實沒被用到：後面改用 CPU 版（全部核心，比顯示卡版退回的 4 核快）
                        if cuda && CUDA_BROKEN.load(Ordering::Acquire) {
                            cuda = false;
                            cli = ensure_runtime(gen, false)?;
                        }
                    }
                    // 顯示卡版執行失敗（驅動太舊、顯示卡太新等）：改用 CPU 重做這一段
                    Err(er) if cuda && !er.is_empty() => {
                        osd(&trf("wh.cuda_fail", &[&er]), 5000);
                        CUDA_BROKEN.store(true, Ordering::Release);
                        cuda = false;
                        cli = ensure_runtime(gen, false)?;
                    }
                    Err(er) => return Err(er),
                }
            }
        }
    }
}

/// 用另一個 libmpv 把 s～e 秒轉成 16 kHz 單聲道 WAV（whisper 的格式）
fn decode_chunk(gen: u64, src: &Src, s: f64, e: f64, out: &Path) -> Result<(), String> {
    if let Some(r) = &src.resolved {
        if !RESOLVED_BAD.load(Ordering::Acquire) {
            match decode_chunk_with(gen, src, Some(r), s, e, out) {
                Ok(()) => return Ok(()),
                Err(er) if er.is_empty() => return Err(er),
                // 解析好的網址過期或要特殊驗證：改回原本的方式（交給 yt-dlp）
                Err(_) => RESOLVED_BAD.store(true, Ordering::Release),
            }
        }
    }
    decode_chunk_with(gen, src, None, s, e, out)
}

static RESOLVED_BAD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn decode_chunk_with(gen: u64, src: &Src, resolved: Option<&Resolved>, s: f64, e: f64, out: &Path) -> Result<(), String> {
    let m = Mpv::load()?;
    let _ = std::fs::remove_file(out);
    let mut opts: Vec<(&str, String)> = vec![
        ("config", "no".into()),
        ("load-scripts", "no".into()),
        ("terminal", "no".into()),
        ("o", out.to_string_lossy().into_owned()),
        ("of", "wav".into()),
        ("oac", "pcm_s16le".into()),
        ("vid", "no".into()),
        ("sid", "no".into()),
        ("aid", src.aid.clone()),
        ("alang", mpv().get_str("alang").unwrap_or_default()),
        ("start", format!("{s:.3}")),
        ("end", format!("{e:.3}")),
        ("hr-seek", "yes".into()),
        ("af", "lavfi=[aresample=16000,aformat=sample_fmts=s16:channel_layouts=mono]".into()),
    ];
    if let Some(r) = resolved {
        opts.push(("ytdl", "no".into()));
        if !r.headers.is_empty() {
            opts.push(("http-header-fields", r.headers.join(",")));
        }
        if !r.ua.is_empty() {
            opts.push(("user-agent", r.ua.clone()));
        }
        if !r.referrer.is_empty() {
            opts.push(("referrer", r.referrer.clone()));
        }
    } else if src.url {
        match crate::update::ytdlp_path() {
            Some(p) => {
                opts.push(("ytdl", "yes".into()));
                opts.push(("script-opts", format!("ytdl_hook-ytdl_path={}", p.to_string_lossy())));
                opts.push(("ytdl-format", "bestaudio/best".into()));
            }
            None => opts.push(("ytdl", "no".into())),
        }
    } else {
        opts.push(("ytdl", "no".into()));
    }
    for (k, v) in &opts {
        m.set_option(k, v).map_err(|er| format!("{k}: {er}"))?;
    }
    m.initialize()?;
    let target = resolved.map(|r| r.url.as_str()).unwrap_or(&src.path);
    m.command(&["loadfile", target])?;
    let t0 = Instant::now();
    let mut cancelled = false;
    loop {
        match m.wait_event(0.3) {
            Event::EndFile | Event::Shutdown => break,
            _ => {}
        }
        if !live(gen) {
            cancelled = true;
            break;
        }
        if t0.elapsed().as_secs() > 600 {
            break;
        }
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    if cancelled {
        let _ = std::fs::remove_file(out);
        return Err(String::new());
    }
    if !out.exists() {
        return Err(tr("wh.decode_fail"));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
/// span：(規劃時的播放位置, 這段開始, 這段結束)
fn transcribe(gen: u64, cli: &Path, model_p: &Path, vad: Option<&Path>, wav: &Path, span: (f64, f64, f64), doc: &mut Doc, shown: &mut bool) -> Result<(), String> {
    // 有人聲偵測工具：一句一句分開辨識（不漏句、時間準）
    let regs = match (vad, VAD_TOOL_PATH.lock().ok().and_then(|g| g.clone())) {
        (Some(v), Some(tool)) => speech_regions(&tool, v, wav, span.2 - span.1),
        _ => None,
    };
    if is_sv() {
        // SenseVoice 一定要先切句；沒有人聲偵測就每 15 秒切一段
        let regs = regs.unwrap_or_else(|| {
            let len = span.2 - span.1;
            (0..((len / 15.0).ceil() as usize)).map(|i| (i as f64 * 15.0, ((i + 1) as f64 * 15.0).min(len))).collect()
        });
        return transcribe_sv(gen, cli, model_p, wav, &regs, span, doc, shown);
    }
    if let Some(regs) = regs {
        return transcribe_utts(gen, cli, model_p, wav, &regs, span, doc, shown);
    }
    let (p0, s, e) = span;
    // whisper-cli 的命令列用系統字碼頁；中文路徑和提示詞放進 UTF-8 的參數檔（@檔名），路徑一律用相對路徑
    let dir = cli.parent().map(|d| d.to_path_buf()).unwrap_or_else(wdir);
    let tmp_dir = wdir().join("tmp");
    let rel = |p: &Path| -> String {
        match p.strip_prefix(ai_dir()) {
            Ok(r) => format!("..\\{}", r.to_string_lossy()),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    };
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(2).clamp(1, 8);
    let threads = if cli.starts_with(cuda_dir()) { threads.min(4) } else { threads };
    let lang = eff_lang(gen);
    // -bs 1 -bo 1：貪婪解碼（預設是 beam search 5，慢好幾倍，對字幕品質幫助不大）；-fa：flash attention
    let mut args: Vec<String> = vec![
        "-m".into(),
        rel(model_p),
        "-f".into(),
        rel(wav),
        "-t".into(),
        threads.to_string(),
        "-l".into(),
        lang.clone(),
        "-np".into(),
        "-bs".into(),
        "1".into(),
        "-bo".into(),
        "1".into(),
        "-fa".into(),
        // 不拿上一句當提示：避免時間越跑越偏、同一句一直重複
        "-mc".into(),
        "0".into(),
    ];
    if let Some(v) = vad {
        // 門檻 0.4（預設 0.5）：有配樂時比較小聲的對白也抓得到，不會整句漏掉
        args.extend(["--vad".into(), "-vm".into(), rel(v), "-vt".into(), "0.4".into(), "-vp".into(), "60".into()]);
    }
    if translate_on() {
        args.push("-tr".into());
    } else if lang == "zh" {
        args.push("--prompt".into());
        args.push(if crate::lang::code() == "zh-CN" { "以下是普通话的句子。".into() } else { "以下是繁體中文的句子。".into() });
    }
    let rsp = tmp_dir.join("args.txt");
    std::fs::write(&rsp, args.join("\n")).map_err(|er| er.to_string())?;
    let err_p = tmp_dir.join("err.txt");
    let err_f = std::fs::File::create(&err_p).map_err(|er| er.to_string())?;
    let mut cmd = std::process::Command::new(cli);
    cmd.current_dir(&dir).arg(format!("@{}", rel(&rsp))).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(err_f);
    {
        // CREATE_NO_WINDOW＋BELOW_NORMAL_PRIORITY_CLASS：不跳視窗、優先順序低一點，不影響播放
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = cmd.spawn().map_err(|er| er.to_string())?;
    if let Ok(mut c) = CHILD.lock() {
        *c = Some(child.id());
    }
    let stdout = child.stdout.take().ok_or("stdout")?;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let mut r = std::io::BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(String::from_utf8_lossy(&buf).into_owned()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    // 讀出這段的聲音，用來把每句的開始／結束對齊到真正有人說話的地方
    let mut speech = Speech::load(wav);
    if let (Some(sp), Some(tool), Some(v)) = (speech.as_mut(), VAD_TOOL_PATH.lock().ok().and_then(|g| g.clone()), vad) {
        sp.regions = speech_regions(&tool, v, wav, e - s);
    }
    let mut last_end = s;
    let mut dirty = false;
    let mut pending_min = f64::MAX;
    let mut last_flush = Instant::now();
    let mut aborted = false;
    loop {
        match rx.recv_timeout(Duration::from_millis(400)) {
            Ok(line) => {
                if let Some((a, b, text)) = parse_line(&line) {
                    if let Some(t) = clean(&text).filter(|t| translate_on() || fits_lang(&lang, t)) {
                        let (a2, b2) = speech.as_ref().map(|sp| sp.align(a, b, &t)).unwrap_or((a, b));
                        let (a, b) = (s + a2, (s + b2).min(e));
                        // 上一句不能蓋到這一句（不然好幾句同時疊在畫面上）
                        if let Some(last) = doc.segs.last_mut() {
                            if last.0 < a && last.1 > a {
                                last.1 = a.max(last.0 + 0.5);
                            }
                        }
                        doc.segs.push((a, b.max(a + 0.3), to_ui_script(&t)));
                        pending_min = pending_min.min(a);
                        dirty = true;
                    }
                    last_end = last_end.max((s + b).min(e));
                    set_status(gen, trf("wh.working", &[&crate::util::fmt_time(last_end), &device_label()]));
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if !live(gen) {
            aborted = true;
            break;
        }
        // 使用者跳到別處（往後跳過這段，或往前跳到還沒做的地方）：這段做到哪算到哪，回去重新規劃
        let pos = mpv().get_f64("time-pos").unwrap_or(p0);
        if pos > e + 5.0 || (pos < p0 - 5.0 && !doc.covered(pos)) {
            aborted = true;
            break;
        }
        // 重新載入字幕會有一瞬間的空白，所以只在快播到新句子時才更新：
        // 第一次、或新句子在 20 秒內就要出現（至少間隔 2.5 秒），或已經累積 20 秒
        let soon = pending_min < pos + 20.0 && last_flush.elapsed().as_millis() > 2500;
        if dirty && (!*shown || soon || last_flush.elapsed().as_secs() >= 20) {
            doc.save();
            show_track(&doc.srt, !*shown);
            tl_kick(gen, doc);
            *shown = true;
            dirty = false;
            pending_min = f64::MAX;
            last_flush = Instant::now();
        }
    }
    if aborted {
        let _ = child.kill();
    }
    let status = child.wait().ok();
    if let Ok(mut c) = CHILD.lock() {
        *c = None;
    }
    if !live(gen) {
        return Err(String::new());
    }
    if aborted {
        doc.cover(s, last_end);
    } else {
        let code = status.and_then(|st| st.code()).unwrap_or(-1);
        if code != 0 {
            // 0xC0000135：找不到 DLL（缺 Visual C++ 執行階段）
            if code == 0xC000_0135_u32 as i32 {
                return Err(tr("ai.need_vcredist"));
            }
            let msg = std::fs::read_to_string(&err_p).unwrap_or_default();
            let last = msg.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            return Err(format!("whisper-cli {code:#x} {last}"));
        }
        doc.cover(s, e);
    }
    doc.save();
    if !doc.segs.is_empty() {
        show_track(&doc.srt, !*shown);
        tl_kick(gen, doc);
        *shown = true;
    }
    Ok(())
}

// ───────────── 一句一句辨識 ─────────────

/// 把說話段落併成一小段一小段（停頓不到 0.5 秒的接起來，每段最長 20 秒）
fn utterances(regs: &[(f64, f64)], len: f64) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(a, b) in regs {
        if b - a < 0.15 {
            continue;
        }
        match out.last_mut() {
            Some(g) if a - g.1 <= 0.5 && b - g.0 <= 20.0 => g.1 = b,
            _ => out.push((a, b)),
        }
    }
    // 前後各留 0.2 秒，避免切掉第一個、最後一個字
    out.into_iter().map(|(a, b)| ((a - 0.2).max(0.0), (b + 0.2).min(len))).collect()
}

/// 讀 16 kHz 單聲道 WAV 的樣本
fn read_pcm(wav: &Path) -> Option<Vec<u8>> {
    let b = std::fs::read(wav).ok()?;
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        if &b[i..i + 4] == b"data" {
            return Some(b[i + 8..(i + 8 + len).min(b.len())].to_vec());
        }
        i += 8 + len + (len & 1);
    }
    None
}

fn write_wav(p: &Path, pcm: &[u8]) -> std::io::Result<()> {
    let mut w = Vec::with_capacity(pcm.len() + 44);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&[1, 0, 1, 0]);
    w.extend_from_slice(&16000u32.to_le_bytes());
    w.extend_from_slice(&32000u32.to_le_bytes());
    w.extend_from_slice(&[2, 0, 16, 0]);
    w.extend_from_slice(b"data");
    w.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    w.extend_from_slice(pcm);
    std::fs::write(p, w)
}

/// whisper 一次處理一整段長聲音時，常把短句、小聲的句子整句跳過，時間也會跑掉。
/// 改成先用人聲偵測切出每一句話，各自存成小檔，一次交給 whisper-cli（模型只載入一次），
/// 每句的時間就是切出來的位置，不會漏句、也不會跨過片頭曲。
#[allow(clippy::too_many_arguments)]
fn transcribe_utts(gen: u64, cli: &Path, model_p: &Path, wav: &Path, regs: &[(f64, f64)], span: (f64, f64, f64), doc: &mut Doc, shown: &mut bool) -> Result<(), String> {
    let (p0, s, e) = span;
    let dir = cli.parent().map(|d| d.to_path_buf()).unwrap_or_else(wdir);
    let tmp_dir = wdir().join("tmp");
    let utt_dir = tmp_dir.join("utt");
    let _ = std::fs::remove_dir_all(&utt_dir);
    std::fs::create_dir_all(&utt_dir).map_err(|er| er.to_string())?;
    let rel = |p: &Path| -> String {
        match p.strip_prefix(ai_dir()) {
            Ok(r) => format!("..\\{}", r.to_string_lossy()),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    };
    let pcm = read_pcm(wav).ok_or("wav")?;
    let utts = utterances(regs, e - s);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(2).clamp(1, 8);
    let threads = if cli.starts_with(cuda_dir()) { threads.min(4) } else { threads };
    // 把一句句話裝進「窗」：每窗最多 28 秒（whisper 一次就是處理 30 秒，一句一個檔會慢十幾倍），
    // 句子之間放 1 秒安靜，記下每句在窗裡的位置，辨識完再換算回原本的時間
    const GAP: f64 = 1.0;
    // (窗內開始, 長度, 原本開始)
    let mut windows: Vec<Vec<(f64, f64, f64)>> = Vec::new();
    let mut cur = 0.0;
    for &(a, b) in &utts {
        let len = b - a;
        if windows.is_empty() || cur + len > 28.0 {
            windows.push(Vec::new());
            cur = 0.3;
        }
        if let Some(w) = windows.last_mut() {
            w.push((cur, len, a));
        }
        cur += len + GAP;
    }
    // 第一批只放一窗（盡快出現第一句），之後每批三窗
    let mut batches: Vec<Vec<usize>> = Vec::new();
    for k in 0..windows.len() {
        if batches.is_empty() || batches.last().map(|b| b.len()).unwrap_or(0) >= if batches.len() == 1 { 1 } else { 3 } {
            batches.push(Vec::new());
        }
        if let Some(b) = batches.last_mut() {
            b.push(k);
        }
    }
    let mut done_to = s;
    for batch in batches {
        if !live(gen) {
            return Err(String::new());
        }
        // 使用者跳走了：做到哪算到哪
        let pos = mpv().get_f64("time-pos").unwrap_or(p0);
        if pos > e + 5.0 || (pos < p0 - 5.0 && !doc.covered(pos)) {
            doc.cover(s, done_to);
            doc.save();
            return Ok(());
        }
        let lang = eff_lang(gen);
        // 不加 -np：要從訊息裡看出顯示卡有沒有真的被用到
        let mut args: Vec<String> = vec!["-m".into(), rel(model_p), "-t".into(), threads.to_string(), "-l".into(), lang.clone(), "-bs".into(), "1".into(), "-bo".into(), "1".into(), "-fa".into(), "-mc".into(), "0".into(), "-osrt".into()];
        if translate_on() {
            args.push("-tr".into());
        } else if lang == "zh" {
            args.push("--prompt".into());
            args.push(if crate::lang::code() == "zh-CN" { "以下是普通话的句子。".into() } else { "以下是繁體中文的句子。".into() });
        }
        for &k in &batch {
            let w = &windows[k];
            let total = w.last().map(|x| x.0 + x.1 + 0.3).unwrap_or(1.2).max(1.2);
            let mut part = vec![0u8; ((total * 16000.0) as usize) * 2];
            for &(off, len, a) in w {
                let x = ((a * 16000.0) as usize * 2).min(pcm.len());
                let y = (x + (len * 16000.0) as usize * 2).min(pcm.len());
                let o = (off * 16000.0) as usize * 2;
                let n = (y - x).min(part.len().saturating_sub(o));
                part[o..o + n].copy_from_slice(&pcm[x..x + n]);
            }
            let f = utt_dir.join(format!("w{k:03}.wav"));
            write_wav(&f, &part).map_err(|er| er.to_string())?;
            args.push("-f".into());
            args.push(rel(&f));
        }
        let rsp = tmp_dir.join("args.txt");
        std::fs::write(&rsp, args.join("\n")).map_err(|er| er.to_string())?;
        let err_p = tmp_dir.join("err.txt");
        let err_f = std::fs::File::create(&err_p).map_err(|er| er.to_string())?;
        let mut cmd = std::process::Command::new(cli);
        cmd.current_dir(&dir).arg(format!("@{}", rel(&rsp))).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(err_f);
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000 | 0x0000_4000);
        }
        let mut child = cmd.spawn().map_err(|er| er.to_string())?;
        if let Ok(mut c) = CHILD.lock() {
            *c = Some(child.id());
        }
        let status = loop {
            if let Ok(Some(st)) = child.try_wait() {
                break Some(st);
            }
            if !live(gen) {
                let _ = child.kill();
                break None;
            }
            std::thread::sleep(Duration::from_millis(200));
        };
        if let Ok(mut c) = CHILD.lock() {
            *c = None;
        }
        let Some(status) = status else { return Err(String::new()) };
        let code = status.code().unwrap_or(-1);
        if code != 0 {
            if code == 0xC000_0135_u32 as i32 {
                return Err(tr("ai.need_vcredist"));
            }
            let msg = std::fs::read_to_string(&err_p).unwrap_or_default();
            let last = msg.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
            return Err(format!("whisper-cli {code:#x} {last}"));
        }
        // 選了顯示卡，但 whisper 沒找到可用的顯示卡（驅動太舊等）：其實是用 CPU 4 條執行緒在跑，非常慢。
        // 提示一次，後面改用 CPU 版（全部核心）
        if cli.starts_with(cuda_dir()) {
            let log = std::fs::read_to_string(&err_p).unwrap_or_default();
            if !log.contains("CUDA0") && !CUDA_BROKEN.swap(true, Ordering::AcqRel) {
                osd(&tr("wh.cuda_unused"), 6000);
            }
        }
        // 收結果（whisper-cli 寫在「w001.wav.srt」），把窗裡的時間換回原本的時間
        for &k in &batch {
            let w = &windows[k];
            let f = utt_dir.join(format!("w{k:03}.wav.srt"));
            let f = if f.exists() { f } else { utt_dir.join(format!("w{k:03}.srt")) };
            let part = Doc::load(&f);
            // 窗裡的時間 t → 原本的時間；落在句子之間的安靜：開始算下一句的開頭、結束算上一句的結尾
            let map = |t: f64, is_start: bool| -> f64 {
                for (n, &(off, len, a)) in w.iter().enumerate() {
                    if t < off {
                        return if is_start || n == 0 { a } else { w[n - 1].2 + w[n - 1].1 };
                    }
                    if t <= off + len {
                        return a + (t - off);
                    }
                }
                w.last().map(|x| x.2 + x.1).unwrap_or(0.0)
            };
            for (a, b, text) in part.segs {
                let Some(t) = clean(&text).filter(|t| translate_on() || fits_lang(&lang, t)) else { continue };
                let a = s + map(a, true);
                let b = s + map(b, false);
                push_seg(doc, a, b, to_ui_script(&t));
            }
            if let Some(x) = w.last() {
                done_to = done_to.max(s + x.2 + x.1);
            }
        }
        lock_lang(gen, &doc.segs);
        FIRST_DONE.store(gen, Ordering::Release);
        doc.cover(s, done_to);
        doc.save();
        if !doc.segs.is_empty() {
            show_track(&doc.srt, !*shown);
            tl_kick(gen, doc);
            *shown = true;
        }
        set_status(gen, trf("wh.working", &[&crate::util::fmt_time(done_to), &device_label()]));
    }
    doc.cover(s, e);
    doc.save();
    if !doc.segs.is_empty() {
        show_track(&doc.srt, !*shown);
        tl_kick(gen, doc);
        *shown = true;
    }
    Ok(())
}

// ───────────── 阿里巴巴 SenseVoice（sherpa-onnx） ─────────────

/// sherpa-onnx 官方 Windows 版（只要裡面的辨識程式和 onnxruntime，約 21 MB）
const SV_PKG: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-win-x64-shared.tar.bz2";
const SV_PKG_FILES: &[&str] = &["sherpa-onnx-offline.exe", "onnxruntime.dll", "onnxruntime_providers_shared.dll"];
const SV_REPO: &[&str] = &[
    "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/",
    "https://hf-mirror.com/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/",
];
const SV_MODEL_FILE: &str = "sensevoice-int8-2024-07-17.onnx";
const SV_MODEL_BYTES: u64 = 239_233_841;
const SV_TOKENS_FILE: &str = "sensevoice-tokens-2024-07-17.txt";
const SV_TOKENS_BYTES: u64 = 315_894;

fn sv_dir() -> PathBuf {
    ai_dir().join("sensevoice")
}

/// 從 .tar.bz2 取出指定的檔案（邊解壓邊找，不整包放進記憶體）
fn tar_bz2_extract(archive: &Path, want: &[&str], dest: &Path) -> Result<(), String> {
    use std::io::Read;
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut r = bzip2::read::BzDecoder::new(std::io::BufReader::new(f));
    let mut left: Vec<&str> = want.to_vec();
    let mut head = [0u8; 512];
    while !left.is_empty() {
        if r.read_exact(&mut head).is_err() {
            break;
        }
        if head.iter().all(|&b| b == 0) {
            break;
        }
        let name_end = head[..100].iter().position(|&b| b == 0).unwrap_or(100);
        let prefix_end = head[345..500].iter().position(|&b| b == 0).unwrap_or(155);
        let mut name = String::from_utf8_lossy(&head[..name_end]).into_owned();
        if head[257..262] == *b"ustar" && prefix_end > 0 {
            name = format!("{}/{}", String::from_utf8_lossy(&head[345..345 + prefix_end]), name);
        }
        let size_s = String::from_utf8_lossy(&head[124..136]).trim_matches(|c: char| c == '\0' || c == ' ').to_string();
        let size = u64::from_str_radix(&size_s, 8).unwrap_or(0);
        let padded = size.div_ceil(512) * 512;
        let base = name.rsplit('/').next().unwrap_or("").to_string();
        // 只取 bin\ 底下的（lib\ 也有同名 dll）
        let wanted = head[156] != b'5' && name.contains("/bin/") && left.iter().any(|w| w.eq_ignore_ascii_case(&base));
        if wanted {
            let mut data = vec![0u8; size as usize];
            r.read_exact(&mut data).map_err(|e| e.to_string())?;
            let mut skip = vec![0u8; (padded - size) as usize];
            r.read_exact(&mut skip).map_err(|e| e.to_string())?;
            let p = dest.join(&base);
            let tmp = p.with_extension("part");
            std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
            left.retain(|w| !w.eq_ignore_ascii_case(&base));
        } else {
            std::io::copy(&mut (&mut r).take(padded), &mut std::io::sink()).map_err(|e| e.to_string())?;
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(format!("sherpa-onnx: {} not found", left.join(", ")))
    }
}

/// 下載 sherpa-onnx 辨識程式（第一次約 21 MB）
fn ensure_sv(gen: u64) -> Result<PathBuf, String> {
    let dir = sv_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let exe = dir.join(SV_PKG_FILES[0]);
    if SV_PKG_FILES.iter().all(|f| dir.join(f).metadata().map(|m| m.len() > 0).unwrap_or(false)) {
        return Ok(exe);
    }
    let last_osd = Mutex::new(Instant::now() - Duration::from_secs(5));
    let prog = |got: u64, total: u64| {
        let total = if total > 0 { total } else { 21 * 1048576 };
        let msg = trf("wh.dl_runtime", &[&crate::vocal::mb(got), &crate::vocal::mb(total)]);
        set_status(gen, msg.clone());
        if let Ok(mut t) = last_osd.lock() {
            if t.elapsed().as_millis() > 1000 && live(gen) {
                *t = Instant::now();
                osd(&msg, 1500);
            }
        }
    };
    let arc = ai_dir().join("sherpa-onnx.tar.bz2.part");
    let r = crate::http::download_to_file(SV_PKG, &arc, &prog).and_then(|_| tar_bz2_extract(&arc, SV_PKG_FILES, &dir));
    let _ = std::fs::remove_file(&arc);
    r?;
    Ok(exe)
}

/// 下載 SenseVoice 模型（約 226 MB）和字表；回傳模型路徑（字表在同一個資料夾）
fn sv_model(gen: u64) -> Result<PathBuf, String> {
    let dir = ai_dir().join("models");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (remote, local, bytes) in [("tokens.txt", SV_TOKENS_FILE, SV_TOKENS_BYTES), ("model.int8.onnx", SV_MODEL_FILE, SV_MODEL_BYTES)] {
        let p = dir.join(local);
        if p.metadata().map(|m| m.len() >= bytes).unwrap_or(false) {
            continue;
        }
        let mut last = String::new();
        let mut ok = false;
        for base in SV_REPO {
            let last_osd = Mutex::new(Instant::now() - Duration::from_secs(5));
            let prog = |got: u64, total: u64| {
                let total = if total > 0 { total } else { bytes };
                let s = trf("wh.dl_model", &["SenseVoice", &crate::vocal::mb(got), &crate::vocal::mb(total)]);
                set_status(gen, s.clone());
                if let Ok(mut t) = last_osd.lock() {
                    if t.elapsed().as_millis() > 1000 && live(gen) {
                        *t = Instant::now();
                        osd(&s, 1500);
                    }
                }
            };
            let tmp = p.with_extension("part");
            match crate::http::download_to_file(&format!("{base}{remote}"), &tmp, &prog) {
                Ok(()) if tmp.metadata().map(|m| m.len() >= bytes).unwrap_or(false) => {
                    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
                    ok = true;
                    break;
                }
                Ok(()) => last = "size".into(),
                Err(e) => last = e,
            }
            let _ = std::fs::remove_file(&tmp);
            if !live(gen) {
                return Err(String::new());
            }
        }
        if !ok {
            return Err(trf("ai.dl_fail", &[&last]));
        }
    }
    // 舊版模型（2025-09-09，日文只會吐漢字）用不到了，刪掉省空間
    for old in ["sensevoice-int8-2025-09-09.onnx", "sensevoice-tokens.txt"] {
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok(dir.join(SV_MODEL_FILE))
}

/// 一句話（可能很長）依標點和每個字的時間切成好讀的字幕
fn sv_lines(j: &crate::json::Json, ua: f64, ub: f64) -> Vec<(f64, f64, String)> {
    let text = j.get("text").str();
    let toks: Vec<String> = j.get("tokens").arr().iter().map(|t| t.str()).collect();
    let ts: Vec<f64> = j.get("timestamps").arr().iter().map(|t| t.num()).collect();
    let mut out = Vec::new();
    if toks.is_empty() || toks.len() != ts.len() {
        let t = sv_clean(&text);
        if !t.is_empty() {
            out.push((ua, ub, t));
        }
        return out;
    }
    let n = toks.len();
    let len_of = |a: usize, b: usize| -> usize { toks[a..b].iter().map(|t| t.trim_start_matches('▁').chars().count()).sum() };
    let gap = |k: usize| -> f64 { ts[k] - ts[k - 1] };
    // 第一步：句號／問號、或中間停頓超過 0.7 秒就斷開
    let mut pieces: Vec<(usize, usize)> = Vec::new();
    let mut st = 0;
    for (i, t) in toks.iter().enumerate() {
        let t = t.as_str();
        let end_mark = t.ends_with(['。', '！', '？', '!', '?', '…']);
        let soft = t.ends_with(['，', '、', ',']) && len_of(st, i + 1) >= 14;
        // 下一個是標點（。？…）就不在這裡斷，免得標點自己變成一行一閃而過
        let pause = i + 1 < n && gap(i + 1) > 0.7 && !is_punct_only(&toks[i + 1]);
        if end_mark || soft || pause || i + 1 == n {
            pieces.push((st, i + 1));
            st = i + 1;
        }
    }
    // 第二步：太長的一段在「最大的停頓」處對半切（不會從一個字中間切開）
    let mut done: Vec<(usize, usize)> = Vec::new();
    while let Some((a, b)) = pieces.pop() {
        if len_of(a, b) <= 28 || b - a < 2 {
            done.push((a, b));
            continue;
        }
        let mut best = 0;
        let mut best_score = f64::MIN;
        for k in a + 1..b {
            let (l, r) = (len_of(a, k), len_of(k, b));
            if l < 4 || r < 4 {
                continue;
            }
            let comma = if toks[k - 1].ends_with(['，', '、', ',', ' ']) { 0.5 } else { 0.0 };
            // 停頓越長越好，兩邊長度越平均越好
            let bal = 1.0 - (l as f64 - r as f64).abs() / (l + r) as f64;
            let score = gap(k) + comma + bal * 0.3;
            if score > best_score {
                best_score = score;
                best = k;
            }
        }
        if best == 0 {
            done.push((a, b));
        } else {
            pieces.push((a, best));
            pieces.push((best, b));
        }
    }
    done.sort();
    for (a, b) in done {
        let mut cur = String::new();
        for t in &toks[a..b] {
            sv_join(&mut cur, t);
        }
        let cur = sv_clean(&cur);
        if cur.is_empty() {
            continue;
        }
        // 只有標點的一段：接到上一行後面
        if is_punct_only(&cur) {
            if let Some(last) = out.last_mut() {
                last.2.push_str(&cur);
            }
            continue;
        }
        let last = ts[b - 1];
        let next = if b < n { ts[b] } else { ub - ua };
        let end = next.min(last + 1.0).max(last + 0.3);
        out.push((ua + ts[a], (ua + end).min(ub), cur));
    }
    out
}

/// 只有標點符號、沒有任何文字
fn is_punct_only(s: &str) -> bool {
    !s.chars().any(|c| c.is_alphanumeric())
}

/// 接上一個字詞：▁ 代表新詞開頭，只有英數字之間才補空格（日文、中文不留空白）
fn sv_join(cur: &mut String, t: &str) {
    let word = t.starts_with('▁');
    let t = t.trim_start_matches('▁');
    let Some(next) = t.chars().next() else { return };
    if word {
        if let Some(prev) = cur.chars().last() {
            if prev.is_ascii() && !prev.is_ascii_whitespace() && next.is_ascii_alphanumeric() {
                cur.push(' ');
            }
        }
    }
    cur.push_str(t);
}

/// 去掉中日韓文字之間多出來的空白
fn sv_clean(s: &str) -> String {
    let cs: Vec<char> = s.trim().chars().collect();
    let mut out = String::new();
    for (i, c) in cs.iter().enumerate() {
        if c.is_whitespace() {
            let p = cs[..i].iter().rev().find(|x| !x.is_whitespace());
            let q = cs[i + 1..].iter().find(|x| !x.is_whitespace());
            let latin = |x: Option<&char>| x.map(|x| x.is_ascii()).unwrap_or(false);
            if !(latin(p) && latin(q)) || out.ends_with(' ') {
                continue;
            }
            out.push(' ');
        } else {
            out.push(*c);
        }
    }
    out
}

/// 執行一次 sherpa-onnx，回傳「檔名 → 結果」
fn sv_exec(gen: u64, cli: &Path, args: &[String]) -> Result<std::collections::HashMap<String, crate::json::Json>, String> {
    let tmp_dir = wdir().join("tmp");
    let err_p = tmp_dir.join("err.txt");
    let err_f = std::fs::File::create(&err_p).map_err(|er| er.to_string())?;
    let out_p = tmp_dir.join("sv_out.txt");
    let out_f = std::fs::File::create(&out_p).map_err(|er| er.to_string())?;
    let mut cmd = std::process::Command::new(cli);
    cmd.current_dir(sv_dir()).args(args).stdin(std::process::Stdio::null()).stdout(out_f).stderr(err_f);
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000 | 0x0000_4000);
    }
    let mut child = cmd.spawn().map_err(|er| er.to_string())?;
    if let Ok(mut c) = CHILD.lock() {
        *c = Some(child.id());
    }
    let status = loop {
        if let Ok(Some(st)) = child.try_wait() {
            break Some(st);
        }
        if !live(gen) {
            let _ = child.kill();
            break None;
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    if let Ok(mut c) = CHILD.lock() {
        *c = None;
    }
    let Some(status) = status else { return Err(String::new()) };
    let code = status.code().unwrap_or(-1);
    if code != 0 {
        if code == 0xC000_0135_u32 as i32 || code == 0xC000_007B_u32 as i32 {
            return Err(tr("ai.need_vcredist"));
        }
        let msg = std::fs::read_to_string(&err_p).unwrap_or_default();
        let last = msg.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        return Err(format!("sherpa-onnx {code:#x} {last}"));
    }
    // 結果：「檔名」一行、JSON 一行（不同版本有的印在 stdout、有的在 stderr），用檔名對回去
    let mut text = std::fs::read_to_string(&err_p).unwrap_or_default();
    text.push('\n');
    text.push_str(&std::fs::read_to_string(&out_p).unwrap_or_default());
    let mut by_name = std::collections::HashMap::new();
    let mut last_name = String::new();
    for l in text.lines() {
        let t = l.trim();
        if t.to_ascii_lowercase().ends_with(".wav") {
            last_name = t.rsplit(['\\', '/']).next().unwrap_or("").to_ascii_lowercase();
        } else if t.starts_with('{') && !last_name.is_empty() {
            if let Some(j) = crate::json::parse(t) {
                by_name.insert(std::mem::take(&mut last_name), j);
            }
        }
    }
    Ok(by_name)
}

/// 一批結果裡假名佔多少（日文一定有很多假名；被誤判成粵語、中文時假名全部消失只剩漢字）
fn kana_ratio(rs: &std::collections::HashMap<String, crate::json::Json>) -> (f64, usize) {
    let all: String = rs.values().map(|j| j.get("text").str()).collect();
    let (kana, _, han, _) = script_counts(&all);
    let n = kana + han;
    (if n == 0 { 0.0 } else { kana as f64 / n as f64 }, n)
}

/// 結果大多是哪種語言（SenseVoice 自己標的 <|ja|> 之類）
fn sv_major_lang(rs: &std::collections::HashMap<String, crate::json::Json>) -> Option<String> {
    let mut cnt: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for j in rs.values() {
        let l = j.get("lang").str().trim_matches(|c| c == '<' || c == '>' || c == '|').to_string();
        if !l.is_empty() && !j.get("text").str().trim().is_empty() {
            *cnt.entry(l).or_default() += 1;
        }
    }
    cnt.into_iter().max_by_key(|x| x.1).map(|x| x.0)
}

/// 加一句字幕：和上一句一樣的字（連續重複辨識）就合併；不讓上一句蓋到這句；太長的依字數截短
fn push_seg(doc: &mut Doc, a: f64, b: f64, text: String) {
    // 只有「？」「。」這種的不顯示（會一閃而過）
    if is_punct_only(&text) {
        return;
    }
    let cjk = text.chars().filter(|c| (*c as u32) >= 0x3000).count() as f64;
    let other = text.chars().filter(|c| c.is_alphanumeric() && (*c as u32) < 0x3000).count() as f64;
    let max_len = 2.0 + cjk * 0.3 + other * 0.1;
    let b = b.min(a + max_len.max(2.0)).max(a + 0.6);
    if let Some(last) = doc.segs.last_mut() {
        if last.2 == text && a - last.1 < 4.0 && a >= last.0 {
            last.1 = last.1.max(b);
            return;
        }
        if last.0 < a && last.1 > a {
            last.1 = a.max(last.0 + 0.5);
        }
    }
    doc.segs.push((a, b, text));
}

/// 用 SenseVoice 一句一句辨識（它不像 whisper 每次都算 30 秒，一句一個檔就很快）
#[allow(clippy::too_many_arguments)]
fn transcribe_sv(gen: u64, cli: &Path, model_p: &Path, wav: &Path, regs: &[(f64, f64)], span: (f64, f64, f64), doc: &mut Doc, shown: &mut bool) -> Result<(), String> {
    let (p0, s, e) = span;
    let tmp_dir = wdir().join("tmp");
    let utt_dir = tmp_dir.join("sv");
    let _ = std::fs::remove_dir_all(&utt_dir);
    std::fs::create_dir_all(&utt_dir).map_err(|er| er.to_string())?;
    let rel = |p: &Path| -> String {
        match p.strip_prefix(ai_dir()) {
            Ok(r) => format!("..\\{}", r.to_string_lossy()),
            Err(_) => p.to_string_lossy().into_owned(),
        }
    };
    let pcm = read_pcm(wav).ok_or("wav")?;
    let utts = utterances(regs, e - s);
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).saturating_sub(2).clamp(1, 8);
    let tokens = ai_dir().join("models").join(SV_TOKENS_FILE);
    let mut done_to = s;
    // 第一批 6 句（盡快出現），之後每批 24 句
    let mut i0 = 0;
    while i0 < utts.len() {
        let n = if i0 == 0 { 6 } else { 24 };
        let batch: Vec<usize> = (i0..(i0 + n).min(utts.len())).collect();
        i0 += n;
        if !live(gen) {
            return Err(String::new());
        }
        let pos = mpv().get_f64("time-pos").unwrap_or(p0);
        if pos > e + 5.0 || (pos < p0 - 5.0 && !doc.covered(pos)) {
            doc.cover(s, done_to);
            doc.save();
            return Ok(());
        }
        let mut files = Vec::new();
        for &i in &batch {
            let (a, b) = utts[i];
            let (x, y) = (((a * 16000.0) as usize * 2).min(pcm.len()), ((b * 16000.0) as usize * 2).min(pcm.len()));
            let f = utt_dir.join(format!("u{i:04}.wav"));
            write_wav(&f, &pcm[x..y]).map_err(|er| er.to_string())?;
            files.push(rel(&f));
        }
        let args_for = |lang: &str| -> Vec<String> {
            let mut v = vec![
                format!("--tokens={}", rel(&tokens)),
                format!("--sense-voice-model={}", rel(model_p)),
                format!("--sense-voice-language={lang}"),
                "--sense-voice-use-itn=1".into(),
                format!("--num-threads={threads}"),
                "--provider=cpu".into(),
            ];
            v.extend(files.iter().cloned());
            v
        };
        let lang = eff_lang(gen);
        let mut rs = sv_exec(gen, cli, &args_for(&lang))?;
        // 語言還沒確定：SenseVoice 自動判斷常把日文動畫當成粵語／中文，結果只剩漢字（假名全掉）。
        // 這時用日文再跑一次，出來的字有一定比例假名就確定是日文
        if lang == "auto" {
            let major = sv_major_lang(&rs).unwrap_or_default();
            let (kr, n) = kana_ratio(&rs);
            let mut decided: Option<String> = None;
            if (major == "yue" || major == "zh") && kr < 0.05 && n >= 6 {
                let rj = sv_exec(gen, cli, &args_for("ja"))?;
                let (kj, nj) = kana_ratio(&rj);
                if kj >= 0.2 && nj >= 6 {
                    rs = rj;
                    decided = Some("ja".into());
                } else if n >= 20 {
                    decided = Some(major.clone());
                }
            } else if (major == "ja" && kr >= 0.1) || major == "ko" || major == "en" {
                decided = Some(major.clone());
            }
            if let Some(l) = decided.filter(|l| LANGS.contains(&l.as_str())) {
                if let Ok(mut g) = FILE_LANG.lock() {
                    *g = Some((gen, l));
                }
            }
        }
        let lang = eff_lang(gen);
        for &i in &batch {
            let (ua, ub) = utts[i];
            if let Some(j) = rs.get(&format!("u{i:04}.wav")) {
                for (a, b, text) in sv_lines(j, ua, ub) {
                    let Some(t) = clean(&text).filter(|t| fits_lang(&lang, t)) else { continue };
                    push_seg(doc, s + a, s + b, to_ui_script(&t));
                }
            }
            done_to = done_to.max(s + ub);
        }
        FIRST_DONE.store(gen, Ordering::Release);
        doc.cover(s, done_to);
        doc.save();
        if !doc.segs.is_empty() {
            show_track(&doc.srt, !*shown);
            tl_kick(gen, doc);
            *shown = true;
        }
        set_status(gen, trf("wh.working", &[&crate::util::fmt_time(done_to), &device_label()]));
    }
    doc.cover(s, e);
    doc.save();
    if !doc.segs.is_empty() {
        show_track(&doc.srt, !*shown);
        tl_kick(gen, doc);
        *shown = true;
    }
    Ok(())
}

// ───────────── 另存 ─────────────

/// 把產生好的字幕另存到影片旁邊（網路影片存到 ai\subs 並開啟資料夾）
pub fn save_beside() {
    let Some(srt) = ACTIVE.lock().ok().and_then(|g| g.as_ref().map(|a| a.1.clone())) else {
        return;
    };
    if !srt.exists() {
        osd(&tr("wh.nothing"), 2500);
        return;
    }
    let path = mpv().get_str("path").unwrap_or_default();
    if path.contains("://") || path.is_empty() {
        open_dir();
        return;
    }
    let p = Path::new(&path);
    let tag = match (lang().as_str(), translate_on()) {
        (_, true) => "en".to_string(),
        ("zh", _) => if crate::lang::code() == "zh-CN" { "zh-CN".into() } else { "zh-TW".into() },
        ("auto", _) => "ai".into(),
        (l, _) => l.to_string(),
    };
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    let mut target = dir.join(format!("{stem}.{tag}.srt"));
    let mut n = 2;
    while target.exists() {
        target = dir.join(format!("{stem}.{tag}{n}.srt"));
        n += 1;
    }
    match std::fs::copy(&srt, &target) {
        Ok(_) => osd(&trf("wh.saved", &[&target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()]), 4000),
        Err(er) => osd(&trf("wh.fail", &[&er.to_string()]), 4000),
    }
}

#[cfg(test)]
mod tests {
    /// 自己組一個 tar.bz2（含 bin/ 與 lib/ 同名檔），確認只取 bin/ 底下要的檔案
    #[test]
    fn tar_bz2_generated() {
        use std::io::Write;
        fn entry(tar: &mut Vec<u8>, name: &str, data: &[u8]) {
            let mut h = [0u8; 512];
            h[..name.len()].copy_from_slice(name.as_bytes());
            h[100..107].copy_from_slice(b"0000644");
            let size = format!("{:011o}", data.len());
            h[124..135].copy_from_slice(size.as_bytes());
            h[156] = b'0';
            h[257..262].copy_from_slice(b"ustar");
            h[148..156].copy_from_slice(b"        ");
            let sum: u32 = h.iter().map(|&b| b as u32).sum();
            h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
            tar.extend_from_slice(&h);
            tar.extend_from_slice(data);
            tar.resize(tar.len().div_ceil(512) * 512, 0);
        }
        let mut tar = Vec::new();
        entry(&mut tar, "pkg/lib/onnxruntime.dll", b"wrong one");
        entry(&mut tar, "pkg/bin/sherpa-onnx-offline.exe", &[7u8; 3000]);
        entry(&mut tar, "pkg/bin/onnxruntime.dll", b"right one");
        tar.extend_from_slice(&[0u8; 1024]);
        let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
        enc.write_all(&tar).unwrap();
        let bz = enc.finish().unwrap();
        let d = std::env::temp_dir().join("amber_tar_test");
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("t.tar.bz2");
        std::fs::write(&p, bz).unwrap();
        super::tar_bz2_extract(&p, &["sherpa-onnx-offline.exe", "onnxruntime.dll"], &d).unwrap();
        assert_eq!(std::fs::read(d.join("onnxruntime.dll")).unwrap(), b"right one");
        assert_eq!(std::fs::read(d.join("sherpa-onnx-offline.exe")).unwrap().len(), 3000);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 用真實的 sherpa-onnx 發行包測（要自己準備檔案）：cargo test -- --ignored
    #[test]
    #[ignore = "需要 Z:\\tmp\\sh\\s.tar.bz2"]
    fn sherpa_tar() {
        let p = std::path::Path::new("Z:\\tmp\\sh\\s.tar.bz2");
        if !p.exists() {
            return;
        }
        let d = std::env::temp_dir().join("amber_sv_test");
        let _ = std::fs::create_dir_all(&d);
        super::tar_bz2_extract(p, super::SV_PKG_FILES, &d).unwrap();
        assert!(d.join("sherpa-onnx-offline.exe").metadata().unwrap().len() == 2331136);
        assert!(d.join("onnxruntime.dll").metadata().unwrap().len() == 14186016);
    }

    #[test]
    fn push_dedupe() {
        let mut d = super::Doc::load(std::path::Path::new("Z:\\nonexistent.srt"));
        super::push_seg(&mut d, 585.4, 592.4, "帰るんですか?".into());
        super::push_seg(&mut d, 592.4, 595.7, "帰るんですか?".into());
        assert_eq!(d.segs.len(), 1);
        // 太長的依字數截短
        super::push_seg(&mut d, 605.7, 621.7, "お手紙ありがとうございます".into());
        assert!(d.segs[1].1 - d.segs[1].0 < 7.0);
    }

    #[test]
    fn sv_split() {
        let j = crate::json::parse(r#"{"text": "これはテストです。二つ目の文です。", "timestamps": [0.0, 0.4, 0.8, 1.0, 1.5, 1.9, 2.1, 2.4, 2.7], "tokens":["これは", "テスト", "です", "。", "二つ目", "の", "文", "です", "。"]}"#).unwrap();
        let v = super::sv_lines(&j, 10.0, 13.0);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].2, "これはテストです。");
        assert!((v[0].0 - 10.0).abs() < 0.01 && (v[0].1 - 11.5).abs() < 0.01);
        assert!((v[1].0 - 11.5).abs() < 0.01 && (v[1].1 - 13.0).abs() < 0.01);
        // 日文不留空白、長句在停頓處切開（不從字中間切）
        let j = crate::json::parse(r#"{"text": "x", "timestamps": [0.0, 0.3, 0.6, 0.9, 1.2, 1.5, 2.6, 2.9, 3.2, 3.5, 3.8, 4.1], "tokens":["▁歩くの", "遅くて", "▁線路", "の上だと", "▁スーツケースは", "▁引きづらいだろう", "▁そうでも", "ないよ", "▁ちゃんと", "出かける", "前に", "▁OK"]}"#).unwrap();
        let v = super::sv_lines(&j, 0.0, 5.0);
        assert_eq!(v[0].2, "歩くの遅くて線路の上だとスーツケースは引きづらいだろう");
        assert_eq!(v[1].2, "そうでもないよちゃんと出かける前にOK");
        // 停頓後的標點不會自己變成一行
        let j = crate::json::parse(r#"{"text": "x", "timestamps": [0.0, 0.3, 1.5, 2.0, 2.3], "tokens":["▁大丈夫", "か", "？", "▁行こう", "。"]}"#).unwrap();
        let v = super::sv_lines(&j, 0.0, 3.0);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].2, "大丈夫か？");
        assert_eq!(super::sv_clean("一緒 という 意味 OK go"), "一緒という意味OK go");
    }

    #[test]
    fn lang_guess() {
        let ja = vec![(0.0, 1.0, "確か、この窓の柿だけ壊れてるはずなんだけど…手に入っていいのか？いいのいいの！何があるんだ？ここに".to_string())];
        assert_eq!(super::guess_lang(&ja), Some("ja"));
        let zh = vec![(0.0, 1.0, "這是測試句子，我們今天要去吃飯，天氣很好，大家一起出門走走吧，然後回家休息一下，晚上再一起看電影聊天".to_string())];
        assert_eq!(super::guess_lang(&zh), Some("zh"));
        assert!(!super::fits_lang("ja", "Louise"));
        assert!(super::fits_lang("ja", "OK、行こう"));
    }

    #[test]
    fn align() {
        let sp = super::Speech {
            rms: vec![0.0; 500 * 50],
            th: 1.0,
            regions: Some(vec![(5.0, 10.4), (10.6, 11.2), (120.0, 121.5), (130.0, 131.0), (802.0, 804.0), (812.0, 815.5), (816.1, 818.0)]),
        };
        // 開始被算到前一句結尾（10.55），真正的話在片頭曲後 120～121.5
        let (a, b) = sp.align(10.55, 121.5, "しまるんだ");
        assert!((a - 120.0).abs() < 0.01 && (b - 121.8).abs() < 0.01, "{a} {b}");
        // 「私ね昔この島に来たことがあるんだ」開始在 802 的尾巴，真正說話在 812～815.5
        let (a, b) = sp.align(803.6, 816.0, "私ね昔この島に来たことがあるんだ");
        assert!((a - 812.0).abs() < 0.01 && (b - 815.8).abs() < 0.01, "{a} {b}");
        // 開頭在安靜處 → 移到開口
        let (a, _) = sp.align(129.0, 131.0, "ちょぬれだ");
        assert!((a - 130.0).abs() < 0.01, "{a}");
        // 完全沒人說話的地方 → 只截短
        let (a, b) = sp.align(50.0, 80.0, "あ");
        assert!(a == 50.0 && b < 55.0, "{a} {b}");
    }

    #[test]
    fn snap() {
        // 0~3 秒安靜（小雜音）、3~5 秒說話、之後安靜
        let mut pcm: Vec<u8> = Vec::new();
        for n in 0..(16000 * 8) {
            let t = n as f64 / 16000.0;
            let v = if (3.0..5.0).contains(&t) { (8000.0 * (t * 440.0 * std::f64::consts::TAU).sin()) as i16 } else { ((n % 7) as i16 - 3) * 20 };
            pcm.extend_from_slice(&v.to_le_bytes());
        }
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 1, 0]);
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        wav.extend_from_slice(&pcm);
        let p = std::env::temp_dir().join("amber_snap_test.wav");
        std::fs::write(&p, &wav).unwrap();
        let sp = super::Speech::load(&p).unwrap();
        let (a, b) = sp.snap(2.0, 6.5);
        assert!((a - 3.0).abs() < 0.1, "a={a}");
        assert!((b - 5.3).abs() < 0.15, "b={b}");
        // 原本就對齊的不動太多
        let (a, b) = sp.snap(3.0, 5.2);
        assert!((a - 3.0).abs() < 0.1 && (b - 5.2).abs() < 0.2, "{a} {b}");
    }

    use super::*;

    #[test]
    fn line() {
        let (a, b, t) = parse_line("[00:01:02.500 --> 00:01:05.000]   你好\n").unwrap();
        assert_eq!((a, b, t.as_str()), (62.5, 65.0, "你好"));
        assert!(parse_line("").is_none());
        assert_eq!(fmt_ts(3723.5), "01:02:03,500");
    }

    #[test]
    fn zip() {
        let z: &[u8] = &[80, 75, 3, 4, 20, 0, 0, 0, 8, 0, 229, 132, 101, 93, 227, 81, 61, 141, 10, 0, 0, 0, 23, 0, 0, 0, 13, 0, 0, 0, 82, 101, 108, 101, 97, 115, 101, 47, 97, 46, 116, 120, 116, 203, 72, 205, 201, 201, 87, 200, 64, 39, 1, 80, 75, 3, 4, 20, 0, 0, 0, 8, 0, 229, 132, 101, 93, 230, 201, 65, 59, 11, 0, 0, 0, 232, 3, 0, 0, 13, 0, 0, 0, 82, 101, 108, 101, 97, 115, 101, 47, 98, 46, 100, 108, 108, 171, 168, 24, 5, 163, 96, 20, 12, 119, 0, 0, 80, 75, 1, 2, 20, 3, 20, 0, 0, 0, 8, 0, 229, 132, 101, 93, 227, 81, 61, 141, 10, 0, 0, 0, 23, 0, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 1, 0, 0, 0, 0, 82, 101, 108, 101, 97, 115, 101, 47, 97, 46, 116, 120, 116, 80, 75, 1, 2, 20, 3, 20, 0, 0, 0, 8, 0, 229, 132, 101, 93, 230, 201, 65, 59, 11, 0, 0, 0, 232, 3, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 128, 1, 53, 0, 0, 0, 82, 101, 108, 101, 97, 115, 101, 47, 98, 46, 100, 108, 108, 80, 75, 5, 6, 0, 0, 0, 0, 2, 0, 2, 0, 118, 0, 0, 0, 107, 0, 0, 0, 0, 0];
        assert_eq!(crate::vocal::zip_extract(z, "Release/a.txt").unwrap(), b"hello hello hello hello");
        assert_eq!(crate::vocal::zip_extract(z, "Release/b.dll").unwrap().len(), 1000);
        assert!(crate::vocal::zip_extract(z, "Release/c.dll").is_err());
    }

    #[test]
    fn plan() {
        let mut d = Doc { srt: PathBuf::new(), cov_p: PathBuf::new(), segs: vec![], cov: vec![] };
        assert!(matches!(d.next_range(10.0, 600.0), Plan::Range(a, b) if a == 10.0 && b == 40.0));
        d.cover(10.0, 40.0);
        assert!(matches!(d.next_range(12.0, 600.0), Plan::Range(a, b) if a == 40.0 && b == 220.0));
        d.cover(40.0, 600.0);
        assert!(matches!(d.next_range(100.0, 600.0), Plan::Wait));
        assert!(matches!(d.next_range(5.0, 600.0), Plan::Range(a, b) if a == 5.0 && b == 10.0));
        assert!(matches!(d.next_range(2.0, 600.0), Plan::Range(a, b) if a == 0.0 && b == 10.0));
        d.cover(0.0, 10.0);
        assert!(matches!(d.next_range(2.0, 600.0), Plan::Done));
    }
}
