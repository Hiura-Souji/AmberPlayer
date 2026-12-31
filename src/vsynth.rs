//! VapourSynth 補幀（MVTools）。
//! 版本固定為測試過的相容組合：VapourSynth R73 + Python 3.12.10（官方 embeddable）+ MVTools v24，
//! 全部放在 AmberPlayer.exe 旁的 vapoursynth 資料夾（可攜式，不動系統、不需要另外安裝 Python）。
//! libmpv 執行時才用名稱載入 VSScript.dll，所以啟動時把這個資料夾加進 PATH 即可。

use crate::app::mpv;
use crate::lang::{tr, trf};
use crate::util::exe_dir;
use std::path::PathBuf;
use std::sync::Mutex;

pub const VS_VER: &str = "R73";
pub const PY_VER: &str = "3.12.10";
pub const MVTOOLS_VER: &str = "v24";
pub const PY_URL: &str = "https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip";
pub const VS_URL: &str = "https://github.com/vapoursynth/vapoursynth/releases/download/R73/VapourSynth64-Portable-R73.zip";
pub const MV_URL: &str = "https://github.com/dubhater/vapoursynth-mvtools/releases/download/v24/vapoursynth-mvtools-v24-win64.7z";
pub const WHEEL: &str = "wheel/vapoursynth-73-cp312-abi3-win_amd64.whl";
pub const MEMC_VPY: &str = include_str!("../res/rs_memc.vpy");
const LABEL: &str = "@rsmemc";

// ── RIFE（AI 補幀，ncnn Vulkan，任何支援 Vulkan 的顯示卡都能用；另外下載，約 30 MB） ──
pub const RIFE_VER: &str = "r9_mod_v33";
pub const RIFE_DLL_URL: &str = "https://github.com/styler00dollar/VapourSynth-RIFE-ncnn-Vulkan/releases/download/r9_mod_v33/librife_windows_x86-64.dll";
pub const RIFE_DLL_SHA256: &str = "36a25b471be88e6f915320c818022dc8657dd9beac22a8c3158bd7f4260cc410";
pub const RIFE_MODEL_BASE: &str = "https://raw.githubusercontent.com/styler00dollar/VapourSynth-RIFE-ncnn-Vulkan/r9_mod_v33/models/";
/// （資料夾名稱＝外掛用來判斷模型版本，不能改, 說明）：高階顯示卡用 4.26，其他用 4.25 lite
pub const RIFE_MODELS: &[&str] = &["rife-v4.26_ensembleFalse", "rife-v4.25-lite_ensembleFalse"];
/// librife.dll 需要的 OpenMP 執行階段（VapourSynth 可攜版沒有附）：取自 PyPI 的 msvc-runtime（微軟可轉散發檔案）
pub const VCOMP_URL: &str = "https://files.pythonhosted.org/packages/98/33/be9ef68901200813fc174a06758b4ae48ca4eb58fa783280dd879d5fd048/msvc_runtime-14.51.36231-cp312-cp312-win_amd64.whl";
pub const VCOMP_SHA256: &str = "89f70d1a37bb64164cdb09d02dd82d6b1400e1310be2995b4ed5a9f23efe2222";
pub const RIFE_VPY: &str = include_str!("../res/rs_rife.vpy");
const RIFE_LABEL: &str = "@rsrife";

pub fn rife_models_dir() -> PathBuf {
    dir().join("rife-models")
}

pub fn rife_installed() -> bool {
    installed()
        && dir().join("vs-plugins").join("librife.dll").exists()
        && dir().join("vs-plugins").join("vcomp140.dll").exists()
        && RIFE_MODELS.iter().all(|m| rife_models_dir().join(m).join("flownet.bin").exists())
}

pub fn rife_active() -> bool {
    mpv().get_str("vf").is_some_and(|v| v.contains(RIFE_LABEL))
}

/// 依顯示卡等級選模型：高階用 4.26（品質最好），其他用 4.25 lite（快很多）
fn rife_model() -> PathBuf {
    let m = if crate::hw::tier() == crate::hw::Tier::High { RIFE_MODELS[0] } else { RIFE_MODELS[1] };
    rife_models_dir().join(m)
}

fn rife_path() -> PathBuf {
    dir().join("vs-scripts").join("rs_rife.vpy")
}

/// 情境模式用
pub fn set_rife(on: bool) {
    if !rife_installed() || rife_active() == on {
        return;
    }
    toggle_rife();
}

/// 補幀（MVTools 或 RIFE）是否開著
pub fn any_active() -> bool {
    mpv().get_str("vf").is_some_and(|v| v.contains(LABEL) || v.contains(RIFE_LABEL))
}

/// 關掉所有補幀（RTX 超解析等需要硬體畫面的功能開啟前呼叫）
pub fn off_all() {
    set_memc(false);
    set_rife(false);
}

/// 開關 RIFE 補幀
pub fn toggle_rife() {
    let m = mpv();
    if !rife_installed() {
        m.cmd(&["show-text", &tr("vs.rife_not_installed"), "5000"]);
        crate::update::open();
        return;
    }
    if rife_active() {
        m.cmd(&["vf", "remove", RIFE_LABEL]);
        restore_hwdec();
        flush();
        m.cmd(&["show-text", &tr("vs.rife_off")]);
        return;
    }
    // 內顯跑 RIFE 一定跟不上；中階顯示卡實測 1080p 也跟不上（畫面停住、影音不同步），只開 720p 以下
    let tier = crate::hw::tier();
    let tall = m.get_i64("height").unwrap_or(0) > 720;
    if tier == crate::hw::Tier::Low || (tier == crate::hw::Tier::Mid && tall) {
        m.cmd(&["show-text", &tr(if tier == crate::hw::Tier::Low { "vs.rife_low_gpu" } else { "vs.rife_mid_gpu" }), "6000"]);
        return;
    }
    if memc_active() {
        m.cmd(&["vf", "remove", LABEL]);
    }
    crate::rtx::off();
    crate::janai::off();
    let model = rife_model().to_string_lossy().replace('\\', "/");
    if std::fs::write(rife_path(), RIFE_VPY.replace("@@MODEL@@", &model)).is_err() {
        return;
    }
    copy_hwdec();
    start_log(&format!("RIFE {}", rife_model().display()));
    let p = rife_path().to_string_lossy().to_string();
    let spec = format!("{RIFE_LABEL}:vapoursynth=file=%{}%{}:buffered-frames=8:concurrent-frames=2", p.len(), p);
    m.cmd(&["vf", "add", &spec]);
    let name = rife_model().file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    m.cmd(&["show-text", &trf("vs.rife_on", &[&name]), "3000"]);
}

/// 關掉補幀後原地重新跳轉一次：補幀跟不上時濾鏡裡還卡著一堆畫面，不清掉的話影像會一直停住（只剩聲音）
pub(crate) fn flush() {
    let m = mpv();
    if !m.get_bool("idle-active") {
        m.cmd(&["seek", "0", "relative+exact"]);
    }
}

/// VapourSynth 只能處理一般記憶體中的畫面：硬體解碼改成 copy 模式（記住原本的）。
/// 回傳有沒有真的切換（切換後 mpv 會重新建立解碼器並跳回原位）
pub(crate) fn copy_hwdec() -> bool {
    let m = mpv();
    let hw = m.get_str("hwdec").unwrap_or_default();
    if hw != "no" && !hw.contains("copy") {
        let mut g = PREV_HWDEC.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            *g = Some(hw);
        }
        let _ = m.set_prop("hwdec", "auto-copy");
        return true;
    }
    false
}

pub(crate) fn restore_hwdec() {
    // 還有別的 VapourSynth 濾鏡（補幀或 AI 超解析）開著就先不還原
    if any_active() || crate::janai::active() {
        return;
    }
    if let Some(h) = PREV_HWDEC.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = mpv().set_prop("hwdec", &h);
    }
}

pub fn dir() -> PathBuf {
    exe_dir().join("vapoursynth")
}

pub fn memc_path() -> PathBuf {
    dir().join("vs-scripts").join("rs_memc.vpy")
}

pub fn installed() -> bool {
    let d = dir();
    d.join("VSScript.dll").exists() && d.join("python312.dll").exists() && d.join("vs-plugins").join("libmvtools.dll").exists()
}

/// 啟動時（載入 libmpv 之前）呼叫
pub fn init_env() {
    if !installed() {
        return;
    }
    let d = dir();
    let path = std::env::var("PATH").unwrap_or_default();
    let ds = d.to_string_lossy().to_string();
    if !path.split(';').any(|p| p.eq_ignore_ascii_case(&ds)) {
        std::env::set_var("PATH", format!("{ds};{path}"));
    }
    std::env::set_var("VSSCRIPT_PATH", d.join("VSScript.dll"));
    // 先用完整路徑載入 VSScript.dll，讓它的相依檔（msvcp140 等 VC++ 執行階段）從 vapoursynth 資料夾載入，
    // 而不是系統裡可能比較舊的版本（版本不合會在開啟補幀時當掉）
    // python3.dll 會轉到 python312.dll，也一併先載入，避免從 PATH 或系統找到別的 Python
    for f in ["python312.dll", "python3.dll", "VSScript.dll"] {
        let p = crate::util::w(&d.join(f).to_string_lossy());
        unsafe {
            // 0x8＝LOAD_WITH_ALTERED_SEARCH_PATH
            windows_sys::Win32::System::LibraryLoader::LoadLibraryExW(p.as_ptr(), std::ptr::null_mut(), 0x8);
        }
    }
}

pub fn memc_active() -> bool {
    mpv().get_str("vf").is_some_and(|v| v.contains(LABEL))
}

static PREV_HWDEC: Mutex<Option<String>> = Mutex::new(None);

/// 情境模式用：設定補幀開／關（沒安裝就不動）
pub fn set_memc(on: bool) {
    if !installed() || memc_active() == on {
        return;
    }
    toggle_memc();
}

/// 開關補幀
pub fn toggle_memc() {
    let m = mpv();
    if !installed() {
        m.cmd(&["show-text", &tr("vs.not_installed"), "4000"]);
        crate::update::open();
        return;
    }
    if memc_active() {
        m.cmd(&["vf", "remove", LABEL]);
        restore_hwdec();
        flush();
        m.cmd(&["show-text", &tr("vs.memc_off")]);
        return;
    }
    if rife_active() {
        m.cmd(&["vf", "remove", RIFE_LABEL]);
    }
    crate::rtx::off();
    crate::janai::off();
    // 每次都重寫（程式更新後腳本也跟著更新）
    let _ = std::fs::write(memc_path(), MEMC_VPY);
    start_log("MVTools");
    copy_hwdec();
    let p = memc_path().to_string_lossy().to_string();
    // %長度%字串：路徑裡有空白或逗號也不會被拆開
    let spec = format!("{LABEL}:vapoursynth=file=%{}%{}", p.len(), p);
    m.cmd(&["vf", "add", &spec]);
    m.cmd(&["show-text", &tr("vs.memc_on")]);
}

// ───────────── 補幀記錄（開啟後 30 秒內 mpv 的濾鏡訊息寫到 portable_config\\vsynth.log，方便回報問題） ─────────────

static LOG_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn log_path() -> PathBuf {
    crate::appcfg::mpv_config_dir().join("vsynth.log")
}

pub(crate) fn start_log(what: &str) {
    let m = mpv();
    let head = format!(
        "濾鏡：{what}\r\n影片：{}\r\n{}x{} {} fps，螢幕 {} Hz，hwdec={}，顯示卡等級：{}\r\n",
        m.get_str("path").unwrap_or_default(),
        m.get_i64("width").unwrap_or(0),
        m.get_i64("height").unwrap_or(0),
        m.get_f64("container-fps").unwrap_or(0.0),
        m.get_f64("display-fps").unwrap_or(0.0),
        m.get_str("hwdec-current").unwrap_or_default(),
        crate::hw::tier_label(crate::hw::tier()),
    );
    let _ = std::fs::write(log_path(), head);
    LOG_UNTIL.store(now_ms() + 30_000, std::sync::atomic::Ordering::Relaxed);
}

/// 在記錄檔加一行（AI 超解析的監看數字用；記錄檔還沒建立就不寫）
pub(crate) fn log_line(text: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log_path()) {
        let _ = write!(f, "{text}\r\n");
    }
}

/// app 收到 mpv 訊息時呼叫
pub fn on_log(prefix: &str, level: &str, text: &str) {
    let until = LOG_UNTIL.load(std::sync::atomic::Ordering::Relaxed);
    if until == 0 || now_ms() > until {
        return;
    }
    let p = prefix.to_ascii_lowercase();
    if !(p.contains("vapoursynth") || p == "vf" || p.starts_with("vf/") || p.starts_with("vd") || matches!(level, "warn" | "error" | "fatal")) {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(log_path()) {
        let _ = write!(f, "[{prefix}][{level}] {}\r\n", text.trim_end());
    }
}
