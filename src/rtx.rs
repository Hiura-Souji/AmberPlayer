//! NVIDIA RTX 影片超解析（VSR）與 RTX HDR：交給顯示卡驅動處理，不需要另外下載。
//! 用 mpv 的 d3d11vpp 濾鏡（scaling-mode=nvidia／nvidia-true-hdr），需要 d3d11va 硬體解碼的畫面。
//! 需要 RTX 20 系列以上顯示卡，並在 NVIDIA 控制面板開啟「RTX 影片增強」；RTX HDR 另需 HDR 螢幕。

use crate::app::mpv;
use crate::lang::{tr, trf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const LABEL: &str = "@rtxvpp";

#[derive(Clone, Copy, Default)]
struct St {
    vsr: bool,
    hdr: bool,
}

static ST: Mutex<St> = Mutex::new(St { vsr: false, hdr: false });
static PREV: Mutex<Option<(String, Vec<String>)>> = Mutex::new(None);
/// 這次執行已經從設定檔讀過上次的開關
static RESTORED: AtomicBool = AtomicBool::new(false);
/// 這次執行已經完整套用過（硬體解碼、關掉重複的放大）
static APPLIED: AtomicBool = AtomicBool::new(false);

/// 目前的開關。開關會記在設定檔裡：這次執行第一次用到時，沿用上次的狀態
fn st() -> St {
    let mut g = ST.lock().unwrap_or_else(|e| e.into_inner());
    if !RESTORED.swap(true, Ordering::Relaxed) && available() {
        g.vsr = crate::appcfg::ext_on("rtx_vsr", false);
        g.hdr = crate::appcfg::ext_on("rtx_hdr", false);
    }
    *g
}

fn set(s: St) {
    *ST.lock().unwrap_or_else(|e| e.into_inner()) = s;
    crate::appcfg::set_ext("rtx_vsr", if s.vsr { "yes" } else { "no" });
    crate::appcfg::set_ext("rtx_hdr", if s.hdr { "yes" } else { "no" });
}

pub fn vsr_on() -> bool {
    st().vsr
}

pub fn hdr_on() -> bool {
    st().hdr
}

/// 有 NVIDIA RTX 顯示卡才顯示這兩個選項（GTX 系列驅動不支援 RTX 影片增強）
pub fn available() -> bool {
    crate::aisub::nvidia_name().is_some_and(|n| n.to_ascii_uppercase().contains("RTX"))
}

fn screen_height() -> i64 {
    unsafe {
        use windows_sys::Win32::Graphics::Gdi::*;
        let mon = MonitorFromWindow(crate::app::hmain(), MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        (mi.rcMonitor.bottom - mi.rcMonitor.top) as i64
    }
}

/// 放大倍率：放大到螢幕高度（最多 4 倍）；影片不比螢幕小就不放大
fn scale() -> f64 {
    let vh = mpv().get_i64("height").unwrap_or(0);
    if vh <= 0 {
        return 1.0;
    }
    (screen_height() as f64 / vh as f64).clamp(1.0, 4.0)
}

fn spec(s: St) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    if s.vsr {
        let k = scale();
        if k > 1.05 {
            parts.push(format!("scale={k:.3}"));
            parts.push("scaling-mode=nvidia".into());
        }
    }
    if s.hdr {
        parts.push("nvidia-true-hdr".into());
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{LABEL}:d3d11vpp={}", parts.join(":")))
}

/// 依目前狀態重新套用（切換開關、換檔案時）
fn apply(s: St) {
    APPLIED.store(true, Ordering::Relaxed);
    let m = mpv();
    m.cmd(&["vf", "remove", LABEL]);
    if !s.vsr && !s.hdr {
        if let Some((hw, shaders)) = PREV.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = m.set_prop("hwdec", &hw);
            crate::shaders::set_list(&shaders);
        }
        return;
    }
    {
        let mut g = PREV.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            *g = Some((m.get_str("hwdec").unwrap_or_default(), crate::shaders::active()));
        }
    }
    // 驅動處理畫面：VapourSynth 補幀（要一般記憶體的畫面）和我們的放大著色器都關掉，避免重複處理
    crate::vsynth::off_all();
    crate::janai::off();
    if s.vsr {
        crate::shaders::set_list(&[]);
    }
    let _ = m.set_prop("hwdec", "d3d11va");
    if let Some(v) = spec(s) {
        m.cmd(&["vf", "add", &v]);
    }
}

pub fn toggle_vsr() {
    if !available() {
        mpv().cmd(&["show-text", &tr("rtx.no_nvidia"), "4000"]);
        return;
    }
    let mut s = st();
    s.vsr = !s.vsr;
    set(s);
    apply(s);
    let msg = if s.vsr { trf("rtx.vsr_on", &[&format!("{:.2}", scale())]) } else { tr("rtx.vsr_off") };
    mpv().cmd(&["show-text", &msg, "5000"]);
}

pub fn toggle_hdr() {
    if !available() {
        mpv().cmd(&["show-text", &tr("rtx.no_nvidia"), "4000"]);
        return;
    }
    let mut s = st();
    s.hdr = !s.hdr;
    set(s);
    apply(s);
    mpv().cmd(&["show-text", &tr(if s.hdr { "rtx.hdr_on" } else { "rtx.hdr_off" }), "5000"]);
}

/// 補幀開啟前呼叫：兩者不能同時用
pub fn off() {
    let s = st();
    if s.vsr || s.hdr {
        set(St::default());
        apply(St::default());
    }
}

/// 換檔案：影片高度不同，重算放大倍率
pub fn on_file_loaded() {
    let s = st();
    if !(s.vsr || s.hdr) {
        return;
    }
    if !APPLIED.load(Ordering::Relaxed) {
        // 上次開著：這次執行第一次播放時完整套用，並提示一下（不然會以為畫質增強被關掉了）
        apply(s);
        if mpv().get_i64("height").unwrap_or(0) > 0 {
            mpv().cmd(&["show-text", &tr("rtx.restored"), "4000"]);
        }
        return;
    }
    let m = mpv();
    m.cmd(&["vf", "remove", LABEL]);
    if let Some(v) = spec(s) {
        m.cmd(&["vf", "add", &v]);
    }
}
