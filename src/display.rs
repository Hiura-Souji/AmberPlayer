//! 螢幕：更新率跟隨影片、HDR 影片自動開啟 Windows HDR。
//!
//! 兩項都是選用功能、預設關閉，只動「播放器視窗所在的那一台螢幕」，停止播放或結束程式時還原。
//! - 更新率：只換更新率，不動解析度；用暫時性的切換（不寫進系統設定），程式意外結束時系統會自己還原。
//! - HDR：螢幕支援 HDR 但 Windows 的 HDR 沒開時才動；原本就開著的不會去關。

use crate::app::{hmain, mpv};
use crate::appcfg;
use std::sync::Mutex;
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Graphics::Gdi::*;

/// 還原用：改過更新率的螢幕（GDI 裝置名稱）
static RATE_CHANGED: Mutex<Option<Vec<u16>>> = Mutex::new(None);
/// 還原用：幫忙打開 HDR 的螢幕（GDI 裝置名稱）
static HDR_ENABLED: Mutex<Option<Vec<u16>>> = Mutex::new(None);

pub const FOLLOW_MODES: &[&str] = &["off", "fs", "always"];

/// 更新率跟隨影片：off＝關閉、fs＝只在全螢幕時、always＝一律
pub fn follow_mode() -> String {
    let v = appcfg::ext("refresh_follow", "off");
    if FOLLOW_MODES.contains(&v.as_str()) {
        v
    } else {
        "off".into()
    }
}

pub fn set_follow_mode(v: &str) {
    appcfg::set_ext("refresh_follow", if FOLLOW_MODES.contains(&v) { v } else { "off" });
    update();
}

pub fn auto_hdr() -> bool {
    appcfg::ext_on("auto_hdr", false)
}

pub fn set_auto_hdr(on: bool) {
    appcfg::set_ext("auto_hdr", if on { "yes" } else { "no" });
    update();
}

// ───────────── 更新率怎麼選（純計算，可測試） ─────────────

/// Windows 回報的整數更新率換成實際值：23、29、47、59、71、119、143… 其實是 NTSC 的 x/1.001
pub fn true_rate(hz: u32) -> f64 {
    match hz {
        23 | 29 | 47 | 59 | 71 | 89 | 95 | 119 | 143 | 239 => (hz + 1) as f64 * 1000.0 / 1001.0,
        _ => hz as f64,
    }
}

/// 這個更新率播這個幀率差多少（跟最接近的整數倍比，回傳相對誤差）
fn mismatch(fps: f64, hz: u32) -> f64 {
    let r = true_rate(hz);
    let k = (r / fps).round().max(1.0);
    (r - k * fps).abs() / (k * fps)
}

/// 從螢幕支援的更新率裡挑一個最適合這個幀率的；回傳 None 表示不用換（目前的就可以，或沒有合適的）。
/// 先找幾乎完全整除的（例如 23.976 配 119.88），沒有才接受差千分之一左右的（23.976 配 24／120）。
/// 同樣合適時選最高的，畫面和介面都比較順。
pub fn pick_refresh(fps: f64, modes: &[u32], current: u32) -> Option<u32> {
    if !(5.0..=121.0).contains(&fps) || modes.is_empty() {
        return None;
    }
    const EXACT: f64 = 0.0006;
    const NEAR: f64 = 0.0015;
    for tol in [EXACT, NEAR] {
        if mismatch(fps, current) < tol {
            return None;
        }
        // 不低於影片幀率的才算（24 fps 不要挑到 12 Hz 之類）
        let best = modes.iter().copied().filter(|&hz| true_rate(hz) + 0.01 >= fps && mismatch(fps, hz) < tol).max();
        if let Some(hz) = best {
            return if hz == current { None } else { Some(hz) };
        }
    }
    None
}

// ───────────── Win32 ─────────────

fn wide_eq(a: &[u16], b: &[u16]) -> bool {
    let n = |s: &[u16]| s.iter().position(|&c| c == 0).unwrap_or(s.len());
    a[..n(a)] == b[..n(b)]
}

/// 播放器視窗所在螢幕的 GDI 裝置名稱（\\.\DISPLAY1 之類）
fn monitor_device() -> Option<Vec<u16>> {
    unsafe {
        let mon = MonitorFromWindow(hmain(), MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return None;
        }
        let mut mi: MONITORINFOEXW = std::mem::zeroed();
        mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(mon, &mut mi as *mut _ as *mut MONITORINFO) == 0 {
            return None;
        }
        Some(mi.szDevice.to_vec())
    }
}

fn current_mode(dev: &[u16]) -> Option<DEVMODEW> {
    unsafe {
        let mut dm: DEVMODEW = std::mem::zeroed();
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        (EnumDisplaySettingsExW(dev.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm, 0) != 0).then_some(dm)
    }
}

/// 同解析度、同色深、非交錯的所有更新率
fn refresh_rates(dev: &[u16], cur: &DEVMODEW) -> Vec<u32> {
    let mut v = Vec::new();
    unsafe {
        let mut i = 0;
        loop {
            let mut dm: DEVMODEW = std::mem::zeroed();
            dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
            if EnumDisplaySettingsExW(dev.as_ptr(), i, &mut dm, 0) == 0 {
                break;
            }
            i += 1;
            let interlaced = dm.Anonymous2.dmDisplayFlags & DM_INTERLACED != 0;
            if dm.dmPelsWidth == cur.dmPelsWidth && dm.dmPelsHeight == cur.dmPelsHeight && dm.dmBitsPerPel == cur.dmBitsPerPel && !interlaced && dm.dmDisplayFrequency > 1 && !v.contains(&dm.dmDisplayFrequency) {
                v.push(dm.dmDisplayFrequency);
            }
        }
    }
    v.sort_unstable();
    v
}

fn set_rate(dev: &[u16], cur: &DEVMODEW, hz: u32) -> bool {
    unsafe {
        let mut dm = *cur;
        dm.dmDisplayFrequency = hz;
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
        ChangeDisplaySettingsExW(dev.as_ptr(), &dm, std::ptr::null_mut(), CDS_FULLSCREEN, std::ptr::null()) == DISP_CHANGE_SUCCESSFUL
    }
}

fn restore_rate() {
    let dev = RATE_CHANGED.lock().ok().and_then(|mut g| g.take());
    if let Some(dev) = dev {
        unsafe {
            // 傳空的模式＝回到系統設定裡的值
            ChangeDisplaySettingsExW(dev.as_ptr(), std::ptr::null(), std::ptr::null_mut(), 0, std::ptr::null());
        }
    }
}

/// Windows 11 24H2 起的新版查詢（wingdi.h 的 DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2），
/// 能分辨「HDR」和「只是廣色域／自動色彩管理」。舊版的「進階色彩已啟用」在開了自動色彩管理的
/// SDR 螢幕上也會是 1，不能拿來當作 HDR 有開。
#[repr(C)]
struct ColorInfo2 {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
    color_encoding: i32,
    bits_per_color_channel: u32,
    active_color_mode: i32,
}
const GET_ADVANCED_COLOR_INFO_2: i32 = 15;
const SET_HDR_STATE: i32 = 16;
/// activeColorMode：0＝SDR、1＝廣色域、2＝HDR
const COLOR_MODE_HDR: i32 = 2;

#[repr(C)]
struct SetHdrState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: u32,
}

/// 一台螢幕的 HDR 狀態
#[derive(Clone, Copy)]
struct HdrState {
    /// 支援 HDR（新版查詢才確定；舊系統只能從「支援進階色彩」猜）
    supported: bool,
    /// supported 是不是確定的
    sure: bool,
    /// HDR 現在開著
    enabled: bool,
    /// 系統有新版查詢（設定時也用新版）
    v2: bool,
    path: DISPLAYCONFIG_PATH_INFO,
}

/// 這台螢幕的桌面現在是不是 HDR（DXGI 輸出的色彩空間是 PQ／BT.2020 才算）
fn dxgi_hdr_on(dev: &[u16]) -> Option<bool> {
    use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    use windows::Win32::Graphics::Dxgi::*;
    unsafe {
        // 每次都重新建立：舊的 factory 不會反映之後的顯示設定變更
        let f = CreateDXGIFactory1::<IDXGIFactory1>().ok()?;
        let mut i = 0;
        while let Ok(a) = f.EnumAdapters1(i) {
            i += 1;
            let mut j = 0;
            while let Ok(o) = a.EnumOutputs(j) {
                j += 1;
                let Ok(o6) = windows::core::Interface::cast::<IDXGIOutput6>(&o) else { continue };
                let Ok(d) = o6.GetDesc1() else { continue };
                if wide_eq(&d.DeviceName, dev) {
                    return Some(d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
                }
            }
        }
        None
    }
}

/// 把舊版、新版查詢和 DXGI 的結果合起來判斷（純計算，可測試）。
/// v1＝（支援進階色彩, 進階色彩已啟用）；v2＝（支援 HDR, 目前是 HDR 模式）；dxgi＝桌面是不是 HDR
fn judge_hdr(v1: (bool, bool), v2: Option<(bool, bool)>, dxgi: Option<bool>) -> (bool, bool, bool) {
    match v2 {
        // 新版查詢最準；DXGI 有答案時兩邊都說開才算開
        Some((sup, on)) => (sup, true, on && dxgi.unwrap_or(true)),
        // 舊系統：「支援進階色彩」可能只是廣色域，不敢確定；有沒有開以 DXGI 為準。
        // 桌面真的是 HDR 的話，當然就確定支援
        None => {
            let on = dxgi.unwrap_or(false) && v1.1;
            (v1.0, on, on)
        }
    }
}

/// 找不到這台螢幕時回傳 None
fn hdr_state(dev: &[u16]) -> Option<HdrState> {
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 || np == 0 {
            return None;
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); np as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return None;
        }
        for p in paths.iter().take(np as usize) {
            let mut name: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            name.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            name.header.size = std::mem::size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            name.header.adapterId = p.sourceInfo.adapterId;
            name.header.id = p.sourceInfo.id;
            if DisplayConfigGetDeviceInfo(&mut name.header) != 0 || !wide_eq(&name.viewGdiDeviceName, dev) {
                continue;
            }
            let mut info: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO = std::mem::zeroed();
            info.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
            info.header.size = std::mem::size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
            info.header.adapterId = p.targetInfo.adapterId;
            info.header.id = p.targetInfo.id;
            if DisplayConfigGetDeviceInfo(&mut info.header) != 0 {
                return None;
            }
            // 位元 0＝支援進階色彩、位元 1＝已啟用
            let bits = info.Anonymous.value;
            let mut i2: ColorInfo2 = std::mem::zeroed();
            i2.header.r#type = GET_ADVANCED_COLOR_INFO_2;
            i2.header.size = std::mem::size_of::<ColorInfo2>() as u32;
            i2.header.adapterId = p.targetInfo.adapterId;
            i2.header.id = p.targetInfo.id;
            // 位元 4＝支援 HDR
            let v2 = (DisplayConfigGetDeviceInfo(&mut i2.header) == 0).then_some((i2.value & 0x10 != 0, i2.active_color_mode == COLOR_MODE_HDR));
            let (supported, sure, enabled) = judge_hdr((bits & 1 != 0, bits & 2 != 0), v2, dxgi_hdr_on(dev));
            return Some(HdrState { supported, sure, enabled, v2: v2.is_some(), path: *p });
        }
        None
    }
}

fn set_hdr(st: &HdrState, on: bool) -> bool {
    unsafe {
        if st.v2 {
            let mut s: SetHdrState = std::mem::zeroed();
            s.header.r#type = SET_HDR_STATE;
            s.header.size = std::mem::size_of::<SetHdrState>() as u32;
            s.header.adapterId = st.path.targetInfo.adapterId;
            s.header.id = st.path.targetInfo.id;
            s.value = on as u32;
            return DisplayConfigSetDeviceInfo(&s.header) == 0;
        }
        let mut s: DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE = std::mem::zeroed();
        s.header.r#type = DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE;
        s.header.size = std::mem::size_of::<DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE>() as u32;
        s.header.adapterId = st.path.targetInfo.adapterId;
        s.header.id = st.path.targetInfo.id;
        s.Anonymous.value = on as u32;
        DisplayConfigSetDeviceInfo(&s.header) == 0
    }
}

fn restore_hdr() {
    let dev = HDR_ENABLED.lock().ok().and_then(|mut g| g.take());
    if let Some(dev) = dev {
        if let Some(st) = hdr_state(&dev) {
            if st.enabled {
                set_hdr(&st, false);
            }
        }
    }
}

/// 播放器所在螢幕的 HDR 狀態：（確定支援 HDR, 現在開著）。
/// 舊系統分不出 HDR 和廣色域時，「支援」回報 false，寧可不提醒也不要亂提醒
pub fn screen_hdr() -> Option<(bool, bool)> {
    let dev = monitor_device()?;
    hdr_state(&dev).map(|st| (st.supported && st.sure, st.enabled))
}

// ───────────── 什麼時候動 ─────────────

/// 影片是不是 HDR（含杜比視界）
fn video_is_hdr(m: &crate::mpv::Mpv) -> bool {
    matches!(m.get_str("video-params/gamma").as_deref(), Some("pq") | Some("hlg"))
}

/// 依目前狀態決定要不要換更新率／開 HDR。
/// 在有畫面時、進出全螢幕時、設定變更時呼叫；沒有在播影片就全部還原。
pub fn update() {
    // 兩項都沒開、也沒有東西要還原：什麼都不用問
    let pending = RATE_CHANGED.lock().map(|g| g.is_some()).unwrap_or(false) || HDR_ENABLED.lock().map(|g| g.is_some()).unwrap_or(false);
    if follow_mode() == "off" && !auto_hdr() && !pending {
        return;
    }
    let m = mpv();
    let playing = !m.get_bool("idle-active") && m.get_node("video-params").is_some_and(|n| n.get("w").is_some());
    let fs = crate::app::is_fullscreen();

    // 更新率
    let mode = follow_mode();
    let want_rate = playing && (mode == "always" || (mode == "fs" && fs));
    if want_rate {
        if let (Some(dev), Some(fps)) = (monitor_device(), m.get_f64("container-fps")) {
            // 換到別台螢幕了：先把原本那台還原
            let other = RATE_CHANGED.lock().ok().and_then(|g| g.clone()).is_some_and(|d| !wide_eq(&d, &dev));
            if other {
                restore_rate();
            }
            if let Some(cur) = current_mode(&dev) {
                let rates = refresh_rates(&dev, &cur);
                if let Some(hz) = pick_refresh(fps, &rates, cur.dmDisplayFrequency) {
                    if set_rate(&dev, &cur, hz) {
                        if let Ok(mut g) = RATE_CHANGED.lock() {
                            *g = Some(dev);
                        }
                    }
                }
            }
        }
    } else {
        restore_rate();
    }

    // HDR
    if auto_hdr() && playing && video_is_hdr(m) {
        if let Some(dev) = monitor_device() {
            if let Some(st) = hdr_state(&dev) {
                if st.supported && !st.enabled && set_hdr(&st, true) {
                    if let Ok(mut g) = HDR_ENABLED.lock() {
                        *g = Some(dev);
                    }
                }
            }
        }
    } else {
        restore_hdr();
    }
}

/// 結束程式前：全部還原
pub fn restore_all() {
    restore_rate();
    restore_hdr();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ntsc_rates() {
        assert!((true_rate(23) - 23.976).abs() < 0.001);
        assert!((true_rate(59) - 59.94).abs() < 0.001);
        assert!((true_rate(119) - 119.88).abs() < 0.001);
        assert_eq!(true_rate(60), 60.0);
        assert_eq!(true_rate(144), 144.0);
    }

    #[test]
    fn already_fine_means_no_switch() {
        // 60 fps 在 60、120、180 Hz 都是整數倍
        assert_eq!(pick_refresh(60.0, &[60, 120, 144, 180], 180), None);
        assert_eq!(pick_refresh(30.0, &[60, 120, 144, 180], 60), None);
        // 24 fps 在 144 Hz 剛好 6 倍
        assert_eq!(pick_refresh(24.0, &[60, 120, 144, 180], 144), None);
    }

    #[test]
    fn film_on_common_monitors() {
        // 24 fps、螢幕在 180 Hz（7.5 倍）：換到 144（6 倍）
        assert_eq!(pick_refresh(24.0, &[60, 100, 120, 144, 165, 180], 180), Some(144));
        // 23.976 fps、只有整數更新率：沒有完全整除的，接受差千分之一的 144
        assert_eq!(pick_refresh(23.976, &[60, 100, 120, 144, 165, 180], 180), Some(144));
        // 有 NTSC 更新率時優先用完全整除的 119.88
        assert_eq!(pick_refresh(23.976, &[23, 24, 59, 60, 119, 120], 60), Some(119));
        // 電視／投影機只有 23、24、50、59、60
        assert_eq!(pick_refresh(23.976, &[23, 24, 50, 59, 60], 60), Some(23));
        assert_eq!(pick_refresh(24.0, &[23, 24, 50, 59, 60], 60), Some(24));
        assert_eq!(pick_refresh(25.0, &[23, 24, 50, 59, 60], 60), Some(50));
        assert_eq!(pick_refresh(50.0, &[23, 24, 50, 59, 60], 60), Some(50));
        assert_eq!(pick_refresh(29.97, &[23, 24, 50, 59, 60], 60), Some(59));
        assert_eq!(pick_refresh(59.94, &[23, 24, 50, 59, 60], 60), Some(59));
    }

    #[test]
    fn nothing_suitable_keeps_current() {
        // 只有 60 Hz 的螢幕播 24 fps：沒得換
        assert_eq!(pick_refresh(24.0, &[60], 60), None);
        assert_eq!(pick_refresh(25.0, &[60, 75], 60), Some(75));
        // 不合理的幀率不動
        assert_eq!(pick_refresh(0.0, &[60, 120], 60), None);
        assert_eq!(pick_refresh(1000.0, &[60, 120], 60), None);
        assert_eq!(pick_refresh(24.0, &[], 60), None);
    }

    #[test]
    fn never_picks_a_rate_below_the_video() {
        // 60 fps 不會挑 30 Hz
        assert_eq!(pick_refresh(60.0, &[30, 75], 75), None);
        assert_eq!(pick_refresh(50.0, &[25, 60], 60), None);
    }

    #[test]
    fn hdr_judgement() {
        // 新系統、HDR 螢幕、HDR 開著
        assert_eq!(judge_hdr((true, true), Some((true, true)), Some(true)), (true, true, true));
        // 新系統、HDR 螢幕、沒開
        assert_eq!(judge_hdr((true, false), Some((true, false)), Some(false)), (true, true, false));
        // SDR 螢幕開了自動色彩管理：舊旗標說「進階色彩已啟用」，但不是 HDR
        assert_eq!(judge_hdr((true, true), Some((false, false)), Some(false)), (false, true, false));
        // 舊系統沒有新版查詢：同樣的情況不能當成 HDR 開著，也不確定支不支援
        assert_eq!(judge_hdr((true, true), None, Some(false)), (true, false, false));
        // 舊系統、HDR 真的開著：這時就確定支援
        assert_eq!(judge_hdr((true, true), None, Some(true)), (true, true, true));
        // 舊系統、支援但沒開：分不出是 HDR 還是廣色域
        assert_eq!(judge_hdr((true, false), None, Some(false)), (true, false, false));
        // 完全不支援
        assert_eq!(judge_hdr((false, false), None, None), (false, false, false));
    }

    #[test]
    fn device_names_compare_up_to_nul() {
        let a: Vec<u16> = "\\\\.\\DISPLAY1\0\0\0".encode_utf16().collect();
        let b: Vec<u16> = "\\\\.\\DISPLAY1\0xyz".encode_utf16().collect();
        let c: Vec<u16> = "\\\\.\\DISPLAY2\0".encode_utf16().collect();
        assert!(wide_eq(&a, &b));
        assert!(!wide_eq(&a, &c));
    }
}
