//! 音訊原碼直通（S/PDIF、HDMI）的模式。
//!
//! - off：全部由電腦解碼（預設）
//! - auto：問音訊裝置吃得下哪些原碼格式，吃得下的才直通，其餘由電腦解碼
//! - core：只直通 AC3／DTS（光纖、同軸也能傳）
//! - all：全部直通（含 TrueHD、DTS-HD）
//! - conf：沒有在偏好設定選過，照 mpv.conf 寫的
//!
//! 「自動」靠 WASAPI 的 IsFormatSupported（獨占模式、IEC 61937 格式）判斷，和 mpv 開啟輸出時問的是同一件事；
//! HDMI 裝置的答案來自擴大機或電視回報的能力（EDID）。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::sync::Mutex;

/// 直通全部時交給 mpv 的清單
pub const ALL: &str = "ac3,eac3,dts,dts-hd,truehd";
pub const CORE: &str = "ac3,dts";

/// 上次偵測到這個裝置能直通的格式（mpv 的名稱）
static SUPPORTED: Mutex<Option<Vec<&'static str>>> = Mutex::new(None);

/// 從 mpv.conf 的 audio-spdif 值推回模式（還沒在偏好設定選過的人用）
pub fn mode_from_conf(v: &str) -> &'static str {
    let mut parts: Vec<&str> = v.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    parts.sort_unstable();
    parts.dedup();
    let mut all: Vec<&str> = ALL.split(',').collect();
    all.sort_unstable();
    let mut core: Vec<&str> = CORE.split(',').collect();
    core.sort_unstable();
    if parts.is_empty() {
        "off"
    } else if parts == core {
        "core"
    } else if parts == all {
        "all"
    } else {
        "conf"
    }
}

/// 目前的模式
pub fn mode() -> String {
    let v = appcfg::ext("spdif_mode", "");
    if ["off", "auto", "core", "all"].contains(&v.as_str()) {
        return v;
    }
    mode_from_conf(&mpv().get_str("audio-spdif").unwrap_or_default()).to_string()
}

pub fn set_mode(v: &str) {
    if v == "conf" {
        return; // 「照 mpv.conf」只是顯示用，選它等於不改
    }
    appcfg::set_ext("spdif_mode", v);
    apply();
}

/// 偵測結果換成交給 mpv 的清單。有 DTS-HD 就不用另外列 DTS（mpv 的 dts-hd 已經包含核心）
pub fn spdif_list(supported: &[&str]) -> String {
    let has = |c: &str| supported.contains(&c);
    let mut v = Vec::new();
    for c in ["ac3", "eac3"] {
        if has(c) {
            v.push(c);
        }
    }
    if has("dts-hd") {
        v.push("dts-hd");
    } else if has("dts") {
        v.push("dts");
    }
    if has("truehd") {
        v.push("truehd");
    }
    v.join(",")
}

/// 給人看的格式名稱
pub fn pretty(supported: &[&str]) -> String {
    let name = |c: &str| match c {
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital Plus",
        "truehd" => "Dolby TrueHD",
        "dts" => "DTS",
        "dts-hd" => "DTS-HD",
        _ => "",
    };
    ["ac3", "eac3", "truehd", "dts", "dts-hd"].iter().filter(|c| supported.contains(c)).map(|c| name(c)).collect::<Vec<_>>().join("、")
}

/// 把模式套到 mpv（啟動後、設定變更後、偵測結果變了以後）
pub fn apply() {
    let m = mpv();
    let want = match mode().as_str() {
        "off" => String::new(),
        "core" => CORE.to_string(),
        "all" => ALL.to_string(),
        "auto" => match SUPPORTED.lock().ok().and_then(|g| g.clone()) {
            Some(s) => spdif_list(&s),
            None => {
                refresh_async();
                return;
            }
        },
        _ => return,
    };
    if m.get_str("audio-spdif").unwrap_or_default() != want {
        let _ = m.set_prop("audio-spdif", &want);
    }
}

/// 在背景重新偵測音訊裝置（啟動時、每次開檔時）；「自動」模式下結果變了就套用
pub fn refresh_async() {
    if mode() != "auto" && SUPPORTED.lock().map(|g| g.is_some()).unwrap_or(true) {
        return;
    }
    let dev = mpv().get_str("audio-device").unwrap_or_default();
    std::thread::spawn(move || {
        let found = probe(&dev);
        let changed = match SUPPORTED.lock() {
            Ok(mut g) => {
                let ch = g.as_ref() != Some(&found);
                *g = Some(found);
                ch
            }
            Err(_) => false,
        };
        if changed && mode() == "auto" {
            apply();
        }
    });
}

/// 設定頁的選項
pub fn choices() -> Vec<(String, String)> {
    let auto = match SUPPORTED.lock().ok().and_then(|g| g.clone()) {
        Some(s) if !s.is_empty() => trf("pt.auto_ok", &[&pretty(&s)]),
        Some(_) => tr("pt.auto_none"),
        None => tr("pt.auto"),
    };
    let mut v = vec![("off".to_string(), tr("pf.spdif.off")), ("auto".to_string(), auto), ("core".to_string(), "AC3／DTS".to_string()), ("all".to_string(), tr("pf.spdif.all"))];
    if mode() == "conf" {
        v.push(("conf".to_string(), trf("pt.conf", &[&mpv().get_str("audio-spdif").unwrap_or_default()])));
    }
    v
}

// ───────────── 偵測 ─────────────

/// （mpv 名稱, IEC 61937 子格式 GUID 的第一段, 聲道數, 取樣率）；GUID 其餘部分都一樣
const FORMATS: &[(&str, u32, u16, u16, u32)] = &[
    // KSDATAFORMAT_SUBTYPE_IEC61937_DOLBY_DIGITAL
    ("ac3", 0x0000_0092, 0x0000, 2, 48000),
    // …_DOLBY_DIGITAL_PLUS
    ("eac3", 0x0000_000a, 0x0cea, 2, 192_000),
    // …_DTS
    ("dts", 0x0000_0008, 0x0000, 2, 48000),
    // …_DTS_HD
    ("dts-hd", 0x0000_000b, 0x0cea, 8, 192_000),
    // …_DOLBY_MLP（TrueHD）
    ("truehd", 0x0000_000c, 0x0cea, 8, 192_000),
];

/// 問指定的 mpv 音訊裝置（auto＝系統預設）能直通哪些格式
pub fn probe(mpv_device: &str) -> Vec<&'static str> {
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    let mut out = Vec::new();
    unsafe {
        let inited = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let mut run = || -> Option<()> {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            // mpv 的裝置名稱是「wasapi/{GUID}」，系統的端點代號是「{0.0.0.00000000}.{GUID}」
            let dev = match mpv_device.strip_prefix("wasapi/") {
                Some(id) if id.starts_with('{') => en.GetDevice(&HSTRING::from(format!("{{0.0.0.00000000}}.{id}"))).ok()?,
                _ => en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?,
            };
            let client = dev.Activate::<IAudioClient>(CLSCTX_ALL, None).ok()?;
            for &(name, d1, d2, ch, rate) in FORMATS {
                let mut f: WAVEFORMATEXTENSIBLE = std::mem::zeroed();
                f.Format.wFormatTag = 0xFFFE; // WAVE_FORMAT_EXTENSIBLE
                f.Format.nChannels = ch;
                f.Format.nSamplesPerSec = rate;
                f.Format.wBitsPerSample = 16;
                f.Format.nBlockAlign = ch * 2;
                f.Format.nAvgBytesPerSec = rate * (ch as u32) * 2;
                f.Format.cbSize = 22;
                f.Samples.wValidBitsPerSample = 16;
                // 立體聲＝左右；7.1＝KSAUDIO_SPEAKER_7POINT1_SURROUND
                f.dwChannelMask = if ch == 2 { 0x3 } else { 0x63F };
                f.SubFormat = GUID::from_values(d1, d2, 0x0010, [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
                let hr = client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &f as *const _ as *const WAVEFORMATEX, None);
                if hr.0 == 0 {
                    out.push(name);
                }
            }
            Some(())
        };
        let _ = run();
        if inited {
            CoUninitialize();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_value_maps_to_mode() {
        assert_eq!(mode_from_conf(""), "off");
        assert_eq!(mode_from_conf("ac3,dts"), "core");
        assert_eq!(mode_from_conf(" dts , ac3 "), "core");
        assert_eq!(mode_from_conf(ALL), "all");
        assert_eq!(mode_from_conf("truehd,dts-hd,dts,eac3,ac3"), "all");
        // 使用者自己寫的其他組合：不要亂歸類
        assert_eq!(mode_from_conf("eac3,truehd"), "conf");
        assert_eq!(mode_from_conf("ac3"), "conf");
    }

    #[test]
    fn detected_formats_become_the_mpv_list() {
        assert_eq!(spdif_list(&[]), "");
        // 光纖：只有 AC3／DTS
        assert_eq!(spdif_list(&["ac3", "dts"]), "ac3,dts");
        // 只吃杜比的 soundbar
        assert_eq!(spdif_list(&["ac3", "eac3", "truehd"]), "ac3,eac3,truehd");
        // 擴大機：全部；DTS-HD 已包含 DTS 核心，不重複列
        assert_eq!(spdif_list(&["ac3", "eac3", "dts", "dts-hd", "truehd"]), "ac3,eac3,dts-hd,truehd");
        // 順序固定，不受偵測順序影響
        assert_eq!(spdif_list(&["truehd", "ac3"]), "ac3,truehd");
    }

    #[test]
    fn names_for_people() {
        assert_eq!(pretty(&["ac3", "dts"]), "Dolby Digital、DTS");
        assert_eq!(pretty(&[]), "");
    }

    #[test]
    fn every_format_is_a_known_mpv_codec() {
        for (name, ..) in FORMATS {
            assert!(ALL.split(',').any(|c| c == *name), "{name}");
        }
    }
}
