//! VapourSynth 補幀（MVTools）。
//! 版本固定為測試過的相容組合：VapourSynth R73 + Python 3.12.10（官方 embeddable）+ MVTools v24，
//! 全部放在 AmberPlayer.exe 旁的 vapoursynth 資料夾（可攜式，不動系統、不需要另外安裝 Python）。
//! libmpv 執行時才用名稱載入 VSScript.dll，所以啟動時把這個資料夾加進 PATH 即可。

use crate::app::mpv;
use crate::lang::tr;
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
        if let Some(h) = PREV_HWDEC.lock().unwrap().take() {
            let _ = m.set_prop("hwdec", &h);
        }
        m.cmd(&["show-text", &tr("vs.memc_off")]);
        return;
    }
    if !memc_path().exists() {
        let _ = std::fs::write(memc_path(), MEMC_VPY);
    }
    // VapourSynth 只能處理一般記憶體中的畫面：硬體解碼改成 copy 模式
    let hw = m.get_str("hwdec").unwrap_or_default();
    if hw != "no" && !hw.contains("copy") {
        *PREV_HWDEC.lock().unwrap() = Some(hw);
        let _ = m.set_prop("hwdec", "auto-copy");
    }
    let p = memc_path().to_string_lossy().to_string();
    // %長度%字串：路徑裡有空白或逗號也不會被拆開
    let spec = format!("{LABEL}:vapoursynth=file=%{}%{}", p.len(), p);
    m.cmd(&["vf", "add", &spec]);
    m.cmd(&["show-text", &tr("vs.memc_on")]);
}
