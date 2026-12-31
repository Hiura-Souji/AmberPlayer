//! AI 超解析（AnimeJaNai 模型）：把動畫放大 2 倍（1080p → 4K）。實驗性功能。
//!
//! - 模型：the-database 的 2x_AnimeJaNai HD V3.1（ONNX）。授權是 CC BY-NC-SA 4.0，所以不放進安裝包，
//!   使用者要用時才從原作者的 GitHub 下載（固定在某一版，並核對 SHA-256）。
//! - 執行：和補幀共用同一套可攜式 VapourSynth，再加上 vs-mlrt 的 ONNX Runtime 外掛，用 DirectML 跑在顯示卡上
//!   （NVIDIA、AMD、Intel 都可以，不需要另外裝 CUDA）。
//! - AnimeJaNai 自己的播放器現在改用專屬的原生引擎（綁在它自製的 mpv 裡），那個搬不過來；這裡跑的是同一批模型檔，
//!   速度會比它慢。官方建議 1080p→4K 至少要 RTX 3060（效能）／RTX 3080（平衡）。
//! - 跟不上時（丟幀或影音不同步）：平衡先降成效能，還是跟不上就自動關掉並提示。

use crate::app::mpv;
use crate::lang::{tr, trf};
use crate::vsynth;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;

/// vs-mlrt 的版本（最新的正式版；v16 目前都還是測試版）
pub const VSORT_VER: &str = "v15.16";
pub const VSORT_URL: &str = "https://github.com/AmusementClub/vs-mlrt/releases/download/v15.16/VSORT-Windows-x64.v15.16.7z";
pub const VSORT_SHA256: &str = "cf515d852b5b61445ddedc53d4275a372d71edbed7ba7a2c64c8c3fbb5e95a89";
/// 壓縮檔裡要解出來的檔案（另外還有 90 MB 的 CUDA 版，用不到，不解）
pub const VSORT_FILES: &[&str] = &["vsort.dll", "vsort\\DirectML.dll", "vsort\\onnxruntime.dll", "vsort\\onnxruntime_providers_shared.dll"];

/// 模型取自 mpv-AnimeJaNai 的哪一版（網址固定在這一版的 commit，內容不會變）
pub const MODEL_VER: &str = "3.13.0";
pub const MODEL_BASE: &str = "https://raw.githubusercontent.com/the-database/mpv-AnimeJaNai/65e5d6ae9e485934e4fa9df9bb185bb3784b3043/BuildMpvUpscale2xAnimeJaNai/mpv-upscale-2x_animejanai/animejanai/onnx/";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    /// 效能：最快
    Perf,
    /// 平衡：畫質較好，約慢一倍多
    Balanced,
}

pub struct Model {
    pub profile: Profile,
    pub sharp: bool,
    pub file: &'static str,
    pub sha256: &'static str,
}

pub const MODELS: &[Model] = &[
    Model {
        profile: Profile::Perf,
        sharp: false,
        file: "2x_AnimeJaNai_HD_V3.1_Performance_SPANF3_b5f48_unshuffle_fp16.onnx",
        sha256: "7b804d87320f37b7269d6e27796046fbd975e95e2aa1f65d5557f52a36282716",
    },
    Model {
        profile: Profile::Balanced,
        sharp: false,
        file: "2x_AnimeJaNai_HD_V3.1_Balanced_SPANF3_b8f64_unshuffle_fp16.onnx",
        sha256: "b308e93c3dda3c4f9f968295b2b7b8d1c0583a711bca53a08d51134d9d1cbd5c",
    },
    Model {
        profile: Profile::Perf,
        sharp: true,
        file: "2x_AnimeJaNai_HD_V3.1Sharp1_Performance_SPANF3_b5f48_unshuffle_fp16.onnx",
        sha256: "72246eded3aab52f8d1a71613c0a1d900734b358d1820b62eb36f1ed376e1cf4",
    },
    Model {
        profile: Profile::Balanced,
        sharp: true,
        file: "2x_AnimeJaNai_HD_V3.1Sharp1_Balanced_SPANF3_b8f64_unshuffle_fp16.onnx",
        sha256: "dde763c8202cfebac5ec030ea6644f3ee339ea35bbda8a76e257405399552f0f",
    },
];

const VPY: &str = include_str!("../res/rs_janai.vpy");
const LABEL: &str = "@rsjanai";

pub fn models_dir() -> PathBuf {
    vsynth::dir().join("janai-models")
}

fn script_path() -> PathBuf {
    vsynth::dir().join("vs-scripts").join("rs_janai.vpy")
}

pub fn installed() -> bool {
    let plugins = vsynth::dir().join("vs-plugins");
    vsynth::installed() && VSORT_FILES.iter().all(|f| plugins.join(f).exists()) && MODELS.iter().all(|m| models_dir().join(m.file).exists())
}

/// 開著（包含剛按下開啟、濾鏡還在等 mpv 準備好的那一小段時間）
pub fn active() -> bool {
    PENDING.load(Relaxed) || attached()
}

fn attached() -> bool {
    mpv().get_str("vf").is_some_and(|v| v.contains(LABEL))
}

// ───────────── 設定 ─────────────

/// 使用者選的模型（預設：效能）
pub fn profile() -> Profile {
    if crate::appcfg::ext("janai_profile", "perf") == "balanced" {
        Profile::Balanced
    } else {
        Profile::Perf
    }
}

pub fn sharp() -> bool {
    crate::appcfg::ext_on("janai_sharp", false)
}

/// 測試用：portable_config\AmberPlayer.ini 寫 janai_provider=cpu 就改用 CPU 跑（非常慢，只用來確認流程）
fn use_cpu() -> bool {
    crate::appcfg::ext("janai_provider", "dml") == "cpu"
}

/// 測試用：portable_config\AmberPlayer.ini 寫 janai_keep=yes，跟不上時只記錄、不自動降級或關閉（量效能用）
fn keep_on() -> bool {
    crate::appcfg::ext_on("janai_keep", false)
}

/// 跟不上時自動降成效能（只在這次執行有效；使用者重新選模型就取消）
static STEPPED_DOWN: AtomicBool = AtomicBool::new(false);

/// 依顯示卡等級與自動降級決定實際用哪個模型：中階顯示卡一律用效能
pub fn effective(chosen: Profile, tier: crate::hw::Tier, stepped_down: bool) -> Profile {
    if stepped_down || tier != crate::hw::Tier::High {
        Profile::Perf
    } else {
        chosen
    }
}

fn current_profile() -> Profile {
    effective(profile(), crate::hw::tier(), STEPPED_DOWN.load(Relaxed))
}

pub fn model_for(p: Profile, sharp: bool) -> &'static Model {
    MODELS.iter().find(|m| m.profile == p && m.sharp == sharp).unwrap_or(&MODELS[0])
}

fn profile_name(p: Profile, sharp: bool) -> String {
    let n = tr(if p == Profile::Balanced { "janai.n_balanced" } else { "janai.n_perf" });
    if sharp {
        format!("{n}・{}", tr("janai.n_sharp"))
    } else {
        n
    }
}

/// 產生 VapourSynth 腳本
pub fn script(model: &str, provider: &str, device: u32, streams: u32) -> String {
    VPY.replace("@@MODEL@@", &model.replace('\\', "/"))
        .replace("@@PROVIDER@@", provider)
        .replace("@@DEVICE@@", &device.to_string())
        .replace("@@STREAMS@@", &streams.to_string())
}

// ───────────── 開關 ─────────────

/// 這部影片能不能做；不能的話回傳原因（語系檔的鍵）
fn refuse_reason(width: i64, height: i64, gamma: &str, tier: crate::hw::Tier, cpu: bool) -> Option<&'static str> {
    if tier == crate::hw::Tier::Low && !cpu {
        return Some("janai.low_gpu");
    }
    if width > 1920 || height > 1088 {
        return Some("janai.too_big");
    }
    // 實測 GTX 1650（中階）：480x270 可以即時，1280x720 只有約 5 張／秒，一開就停住
    if tier == crate::hw::Tier::Mid && !cpu && width * height > 1024 * 576 {
        return Some("janai.mid_gpu");
    }
    if gamma == "pq" || gamma == "hlg" {
        return Some("janai.hdr");
    }
    None
}

/// 開啟期間把 hr-seek-framedrop 設成 yes（記住原本的值）。
/// 精確跳轉（包含切換硬體解碼後 mpv 自己做的那一次）會從前一個關鍵畫格開始解碼；設成 no 的話（隨附的 mpv.conf 就是 no）
/// 那一整段、最多幾百張畫面都會先送進模型，畫面會停住好幾秒。模型一次只看一張畫面，目標之前的可以直接丟掉。
static PREV_SEEK_DROP: Mutex<Option<String>> = Mutex::new(None);

fn seek_drop(on: bool) {
    let m = mpv();
    let mut g = PREV_SEEK_DROP.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        if g.is_none() {
            *g = Some(m.get_str("hr-seek-framedrop").unwrap_or_else(|| "yes".into()));
        }
        let _ = m.set_prop("hr-seek-framedrop", "yes");
    } else if let Some(v) = g.take() {
        let _ = m.set_prop("hr-seek-framedrop", &v);
    }
}

/// 依目前的設定寫出腳本；回傳記錄用的說明
fn write_script() -> Option<String> {
    let model = model_for(current_profile(), sharp());
    let path = models_dir().join(model.file).to_string_lossy().to_string();
    let cpu = use_cpu();
    let device = crate::hw::best_gpu().map(|g| g.adapter).unwrap_or(0);
    std::fs::write(script_path(), script(&path, if cpu { "" } else { "DML" }, device, streams())).ok()?;
    let gpus: Vec<String> = crate::hw::get().gpus.iter().map(|g| format!("#{} {}（{} MB{}）", g.adapter, g.name, g.vram_mb, if g.discrete { "" } else { "，內顯" })).collect();
    Some(format!(
        "AnimeJaNai {}（{}，顯示卡 #{device}，{} 份）\r\n這台電腦的顯示卡：{}",
        model.file,
        if cpu { "CPU" } else { "DirectML" },
        streams(),
        gpus.join("；")
    ))
}

/// 高階顯示卡同時跑兩份，前後處理（色彩轉換）才不會卡住顯示卡
fn streams() -> u32 {
    if crate::hw::tier() == crate::hw::Tier::High && !use_cpu() {
        2
    } else {
        1
    }
}

/// 剛按下開啟、還沒掛上濾鏡
static PENDING: AtomicBool = AtomicBool::new(false);

/// 掛上濾鏡並開始監看
fn attach() {
    let sp = script_path().to_string_lossy().to_string();
    let spec = format!("{LABEL}:vapoursynth=file=%{}%{}:buffered-frames=4:concurrent-frames={}", sp.len(), sp, streams() * 2);
    mpv().cmd(&["vf", "add", &spec]);
    STARTED_AT.store(now_ms(), Relaxed);
    WATCH.store(true, Relaxed);
    start_monitor();
}

fn add_filter() -> bool {
    let Some(what) = write_script() else { return false };
    seek_drop(true);
    let switched = vsynth::copy_hwdec();
    vsynth::start_log(&what);
    if !switched {
        attach();
        return true;
    }
    // 剛切換硬體解碼：mpv 會重新解碼並精確跳回原位。這時候就掛上濾鏡的話，從前一個關鍵畫格到目前位置的畫面
    // （可能有幾百張）全部會先送進模型，畫面會停住很久。等它跳完再掛：播放中掛濾鏡不會再跳一次。
    PENDING.store(true, Relaxed);
    let _ = std::thread::Builder::new().name("janai-add".into()).spawn(|| {
        let t0 = std::time::Instant::now();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let ms = t0.elapsed().as_millis();
            let done = crate::app::try_mpv().map(|m| !m.get_bool("seeking")).unwrap_or(true);
            if (done && ms >= 300) || ms >= 3000 {
                break;
            }
        }
        // 這段時間使用者又關掉了就不掛
        if PENDING.swap(false, Relaxed) {
            attach();
        }
    });
    true
}

fn remove_filter() {
    PENDING.store(false, Relaxed);
    WATCH.store(false, Relaxed);
    mpv().cmd(&["vf", "remove", LABEL]);
    vsynth::restore_hwdec();
    vsynth::flush();
    seek_drop(false);
}

/// 關掉（RTX 超解析、補幀開啟前呼叫；沒開就不動）
pub fn off() {
    if active() {
        remove_filter();
    }
}

pub fn toggle() {
    let m = mpv();
    if !installed() {
        m.cmd(&["show-text", &tr("janai.not_installed"), "5000"]);
        crate::update::open();
        return;
    }
    if active() {
        remove_filter();
        m.cmd(&["show-text", &tr("janai.off")]);
        return;
    }
    let gamma = m.get_str("video-params/gamma").unwrap_or_default();
    if let Some(key) = refuse_reason(m.get_i64("width").unwrap_or(0), m.get_i64("height").unwrap_or(0), &gamma, crate::hw::tier(), use_cpu()) {
        m.cmd(&["show-text", &tr(key), "6000"]);
        return;
    }
    // 補幀、RTX 超解析都和它互斥（都很吃顯示卡，RTX 還需要硬體畫面）
    vsynth::off_all();
    crate::rtx::off();
    STEPPED_DOWN.store(false, Relaxed);
    if add_filter() {
        m.cmd(&["show-text", &trf("janai.on", &[&profile_name(current_profile(), sharp())]), "4000"]);
    }
}

/// 開著的時候換模型：重寫腳本，已經掛上的話重新掛一次（還在等的那一次會用新的腳本）
fn reapply() {
    if !active() {
        return;
    }
    if let Some(what) = write_script() {
        vsynth::start_log(&what);
    }
    if attached() {
        mpv().cmd(&["vf", "remove", LABEL]);
        attach();
    }
}

pub fn set_profile(p: Profile) {
    crate::appcfg::set_ext("janai_profile", if p == Profile::Balanced { "balanced" } else { "perf" });
    STEPPED_DOWN.store(false, Relaxed);
    reapply();
    // 中階顯示卡選了平衡也只會用效能：把實際用的告訴使用者
    let key = if p == Profile::Balanced && current_profile() == Profile::Perf { "janai.profile_mid" } else { "janai.profile_set" };
    mpv().cmd(&["show-text", &trf(key, &[&profile_name(current_profile(), sharp())]), "4000"]);
}

pub fn toggle_sharp() {
    let on = !sharp();
    crate::appcfg::set_ext("janai_sharp", if on { "yes" } else { "no" });
    reapply();
    mpv().cmd(&["show-text", &trf("janai.profile_set", &[&profile_name(current_profile(), on)]), "4000"]);
}

// ───────────── 啟動失敗 ─────────────

/// mpv 的這一行訊息是不是「我們的濾鏡壞了、被停用」
fn is_failure(prefix: &str, level: &str, text: &str) -> bool {
    prefix == "vf" && level == "error" && text.contains("Disabling filter") && text.contains(LABEL.trim_start_matches('@'))
}

/// app 收到 mpv 訊息時呼叫。
/// 濾鏡啟動失敗時（例如顯示卡或驅動程式不支援 DirectML）mpv 只會把它停用、照常播放，但濾鏡還留在清單裡，
/// 選單會一直顯示「已開啟」而實際上沒有作用。這裡把它收掉、還原設定，並告訴使用者。
pub fn on_log(prefix: &str, level: &str, text: &str) {
    if !WATCH.load(Relaxed) || !is_failure(prefix, level, text) {
        return;
    }
    WATCH.store(false, Relaxed);
    // 這裡是在處理 mpv 事件的途中，另外開執行緒去下指令
    let _ = std::thread::Builder::new().name("janai-fail".into()).spawn(|| {
        remove_filter();
        mpv().cmd(&["show-text", &tr("janai.failed"), "9000"]);
    });
}

// ───────────── 跟不上時自動降級 ─────────────

static WATCH: AtomicBool = AtomicBool::new(false);
static STARTED_AT: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 這個區間算不算「跟不上」：丟幀超過一成，或影像落後聲音超過半秒
pub fn too_slow(dropped: i64, expected: f64, avsync: f64) -> bool {
    let ratio = if expected > 1.0 { dropped.max(0) as f64 / expected } else { 0.0 };
    ratio > 0.10 || avsync.abs() > 0.5
}

/// 播放位置幾乎沒有前進（畫面停住，例如跳轉後模型一直算不完）。
/// `advanced`＝這段時間播放位置前進了幾秒，`expected`＝照播放速度應該前進幾秒。
/// 使用者往回或往前跳（位置倒退、或一下子前進很多）不算。
pub fn stalled(advanced: f64, expected: f64) -> bool {
    expected > 0.5 && advanced > -0.05 && advanced < expected * 0.5
}

/// 這個區間裡播放位置不連續（換了下一個檔案，或使用者往回、往前跳）：丟幀數和影音差距都會亂跳，不拿來判斷
pub fn discontinuous(advanced: f64, expected: f64) -> bool {
    advanced < -0.5 || advanced > expected * 2.0 + 1.0
}

/// 降一級：平衡 → 效能；已經是效能就關掉
fn step_down() {
    let m = mpv();
    if current_profile() == Profile::Balanced {
        STEPPED_DOWN.store(true, Relaxed);
        reapply();
        m.cmd(&["show-text", &tr("janai.step_down"), "6000"]);
    } else {
        remove_filter();
        m.cmd(&["show-text", &tr("janai.too_slow"), "8000"]);
    }
}

/// 背景監看：開啟 4 秒後開始，每 4 秒看一次；連續兩次跟不上（丟幀、影音不同步，或畫面停住）就降一級
fn start_monitor() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("janai-watch".into()).spawn(|| {
            let (mut base, mut base_pos, mut secs, mut bad, mut logged) = (-1i64, 0f64, 0u32, 0u32, 0u32);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                if !WATCH.load(Relaxed) {
                    (base, secs, bad, logged) = (-1, 0, 0, 0);
                    continue;
                }
                let Some(m) = crate::app::try_mpv() else { continue };
                if !m.get_str("vf").is_some_and(|v| v.contains(LABEL)) {
                    // 被別的方式移掉了（例如手動清空濾鏡）
                    WATCH.store(false, Relaxed);
                    continue;
                }
                // 暫停、等緩衝時不算；跳轉中要算（跳轉後畫面一直出不來正是最常見的「跟不上」）
                let busy = m.get_bool("idle-active") || m.get_bool("pause") || m.get_bool("paused-for-cache");
                if busy || now_ms().saturating_sub(STARTED_AT.load(Relaxed)) < 4000 {
                    (base, secs) = (-1, 0);
                    continue;
                }
                let drops = m.get_i64("frame-drop-count").unwrap_or(0) + m.get_i64("decoder-frame-drop-count").unwrap_or(0);
                let pos = m.get_f64("time-pos").unwrap_or(0.0);
                if base < 0 {
                    (base, base_pos, secs) = (drops, pos, 0);
                    continue;
                }
                secs += 1;
                if secs < 4 {
                    continue;
                }
                let fps = m.get_f64("container-fps").filter(|f| *f > 1.0).unwrap_or(24.0);
                let speed = m.get_f64("speed").unwrap_or(1.0);
                let expected = fps * speed * secs as f64;
                let dropped = drops - base;
                let advanced = pos - base_pos;
                let seeking = m.get_bool("seeking");
                // 跳轉中丟幀數和影音差距沒有意義，只看位置有沒有前進
                let avsync = m.get_f64("avsync").unwrap_or(0.0);
                if discontinuous(advanced, speed * secs as f64) || dropped < 0 {
                    (base, base_pos, secs) = (drops, pos, 0);
                    continue;
                }
                let slow = stalled(advanced, speed * secs as f64) || (!seeking && too_slow(dropped, expected, avsync));
                // 前 2 分鐘把每個區間的數字寫進 vsynth.log，回報「跟不上」時才有依據
                if logged < 30 {
                    logged += 1;
                    vsynth::log_line(&format!(
                        "監看：位置前進 {advanced:.2}／{:.1} 秒，丟幀 {dropped}／{expected:.0}，影音差 {avsync:.3} 秒，延遲畫面 {}，輸出 {}x{}{}{}",
                        speed * secs as f64,
                        m.get_i64("vo-delayed-frame-count").unwrap_or(0),
                        m.get_i64("video-out-params/w").unwrap_or(0),
                        m.get_i64("video-out-params/h").unwrap_or(0),
                        if seeking { "，跳轉中" } else { "" },
                        if slow { "　← 跟不上" } else { "" },
                    ));
                }
                (base, base_pos, secs) = (drops, pos, 0);
                bad = if slow { bad + 1 } else { 0 };
                if bad >= 2 {
                    bad = 0;
                    if keep_on() {
                        vsynth::log_line("監看：連續兩次跟不上（janai_keep=yes，不自動關閉）");
                    } else {
                        vsynth::log_line("監看：連續兩次跟不上，降一級");
                        step_down();
                    }
                    STARTED_AT.store(now_ms(), Relaxed);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hw::Tier;

    #[test]
    fn every_profile_and_sharpness_has_a_model() {
        for p in [Profile::Perf, Profile::Balanced] {
            for sharp in [false, true] {
                let m = model_for(p, sharp);
                assert_eq!((m.profile, m.sharp), (p, sharp));
                assert!(m.file.ends_with(".onnx"));
                assert_eq!(m.sha256.len(), 64);
            }
        }
        // 檔名不能重複（下載後用檔名判斷有沒有裝）
        for (i, a) in MODELS.iter().enumerate() {
            assert!(MODELS.iter().skip(i + 1).all(|b| b.file != a.file));
        }
        assert!(model_for(Profile::Balanced, true).file.contains("Sharp1_Balanced"));
        assert!(model_for(Profile::Perf, false).file.contains("V3.1_Performance"));
    }

    #[test]
    fn script_gets_every_value_filled_in() {
        let s = script(r"D:\影片 工具\vapoursynth\janai-models\m.onnx", "DML", 1, 2);
        assert!(!s.contains("@@"), "還有沒填的欄位");
        assert!(s.contains(r#"MODEL_PATH = r"D:/影片 工具/vapoursynth/janai-models/m.onnx""#));
        assert!(s.contains(r#"PROVIDER = "DML""#));
        assert!(s.contains("DEVICE_ID = 1\n"));
        assert!(s.contains("STREAMS = 2\n"));
        // CPU 測試模式：provider 是空字串
        assert!(script("m.onnx", "", 0, 1).contains(r#"PROVIDER = """#));
    }

    #[test]
    fn mid_tier_and_step_down_force_the_fast_model() {
        assert_eq!(effective(Profile::Balanced, Tier::High, false), Profile::Balanced);
        assert_eq!(effective(Profile::Balanced, Tier::Mid, false), Profile::Perf);
        assert_eq!(effective(Profile::Balanced, Tier::High, true), Profile::Perf);
        assert_eq!(effective(Profile::Perf, Tier::High, false), Profile::Perf);
    }

    #[test]
    fn refuses_what_it_cannot_do() {
        assert_eq!(refuse_reason(1920, 1080, "bt.1886", Tier::High, false), None);
        assert_eq!(refuse_reason(1920, 1088, "", Tier::High, false), None);
        // 沒有影片時（寬高都是 0）可以先開著
        assert_eq!(refuse_reason(0, 0, "", Tier::Mid, false), None);
        assert_eq!(refuse_reason(1280, 720, "bt.1886", Tier::Low, false), Some("janai.low_gpu"));
        assert_eq!(refuse_reason(1280, 720, "bt.1886", Tier::Low, true), None);
        assert_eq!(refuse_reason(2560, 1440, "bt.1886", Tier::High, false), Some("janai.too_big"));
        assert_eq!(refuse_reason(3840, 2160, "pq", Tier::High, false), Some("janai.too_big"));
        assert_eq!(refuse_reason(1920, 1080, "pq", Tier::High, false), Some("janai.hdr"));
        // 中階顯示卡：720p 以上不開（標準畫質可以試，跟不上會自動關）
        assert_eq!(refuse_reason(1280, 720, "bt.1886", Tier::Mid, false), Some("janai.mid_gpu"));
        assert_eq!(refuse_reason(1920, 1080, "bt.1886", Tier::Mid, false), Some("janai.mid_gpu"));
        assert_eq!(refuse_reason(854, 480, "bt.1886", Tier::Mid, false), None);
        assert_eq!(refuse_reason(1024, 576, "bt.1886", Tier::Mid, false), None);
        assert_eq!(refuse_reason(1280, 720, "bt.1886", Tier::Mid, true), None);
        assert_eq!(refuse_reason(1920, 1080, "hlg", Tier::High, false), Some("janai.hdr"));
    }

    #[test]
    fn slow_means_many_drops_or_video_behind_audio() {
        // 24fps、4 秒：應該有 96 張
        assert!(!too_slow(0, 96.0, 0.01));
        assert!(!too_slow(9, 96.0, 0.2));
        assert!(too_slow(10, 96.0, 0.0));
        assert!(too_slow(0, 96.0, 0.8));
        assert!(too_slow(0, 96.0, -0.8));
        // 算不出應有張數時不亂判
        assert!(!too_slow(50, 0.0, 0.0));
    }

    #[test]
    fn stalled_means_the_position_barely_moved() {
        // 4 秒裡只前進 0.3 秒：停住了
        assert!(stalled(0.3, 4.0));
        assert!(stalled(0.0, 4.0));
        // 正常播放
        assert!(!stalled(3.9, 4.0));
        assert!(!stalled(2.1, 4.0));
        // 使用者往回跳、往前跳都不算
        assert!(!stalled(-30.0, 4.0));
        assert!(!stalled(120.0, 4.0));
        // 區間太短不判
        assert!(!stalled(0.0, 0.4));
    }

    #[test]
    fn file_changes_and_seeks_are_not_judged() {
        // 換到下一個檔案：位置從 40 秒回到 1 秒
        assert!(discontinuous(-39.1, 4.0));
        assert!(discontinuous(120.0, 4.0));
        assert!(!discontinuous(4.0, 4.0));
        assert!(!discontinuous(0.9, 4.0));
        assert!(!discontinuous(0.0, 4.0));
    }

    #[test]
    fn spots_the_filter_being_disabled() {
        assert!(is_failure("vf", "error", "Disabling filter rsjanai because it has failed.\n"));
        // 別的濾鏡（補幀）壞掉不關我們的事
        assert!(!is_failure("vf", "error", "Disabling filter rsrife because it has failed."));
        assert!(!is_failure("vapoursynth", "error", "could not init VS"));
        assert!(!is_failure("vf", "v", "Disabling filter rsjanai because it has failed."));
    }

    #[test]
    fn download_sources_are_pinned() {
        assert!(VSORT_URL.contains(VSORT_VER));
        assert_eq!(VSORT_SHA256.len(), 64);
        // 模型網址固定在 commit（40 個十六進位字元），不是會變動的分支
        let commit = MODEL_BASE.split('/').nth(5).unwrap_or_default();
        assert_eq!(commit.len(), 40);
        assert!(commit.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(MODEL_BASE.ends_with('/'));
    }
}
