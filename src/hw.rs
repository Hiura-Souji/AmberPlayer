//! 硬體偵測與自動調整：mpv 的很多設定要配合電腦（顯示卡、HDR 螢幕、聲音裝置、筆電電池）才不會卡頓或出問題。
//! - 啟動時偵測顯示卡（DXGI）、HDR、更新率、預設聲音裝置（WASAPI）、電池。
//! - mpv.conf 沒寫的硬體相關選項，依偵測結果自動設定（mpv.conf 有寫的一律以使用者為準）。
//! - 健檢：mpv.conf 裡跟這台電腦衝突的設定列出原因，可以一鍵套用建議值。
//! - 顯示卡分級（高／中／低）給情境模式決定能開多重的著色器；用電池時自動降一級。

use crate::app::mpv;
use crate::lang::{tr, trf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug, Default)]
pub struct Gpu {
    pub name: String,
    pub vendor: u32,
    pub vram_mb: u64,
    pub discrete: bool,
    /// DXGI 列舉順序裡的編號（DirectML 用這個編號指定顯示卡；跳過軟體介面卡後，和 gpus 的索引不一定相同）
    pub adapter: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Audio {
    pub name: String,
    pub channels: u16,
    pub rate: u32,
    pub bluetooth: bool,
    /// 藍牙「免持」模式（單聲道、低音質）
    pub handsfree: bool,
    pub hdmi: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Hw {
    pub gpus: Vec<Gpu>,
    /// 主要使用的顯示卡（gpus 的索引）
    pub best: Option<usize>,
    pub hybrid: bool,
    pub hdr: bool,
    pub refresh: u32,
    pub screen_h: i32,
    pub cpu_threads: usize,
    pub has_battery: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Tier {
    Low,
    Mid,
    High,
}

static HW: OnceLock<Hw> = OnceLock::new();
static AUDIO: Mutex<Option<Audio>> = Mutex::new(None);
/// 啟動時自動設定的項目（顯示在硬體資訊裡）
static APPLIED: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());

const NVIDIA: u32 = 0x10DE;
const AMD: u32 = 0x1002;
const INTEL: u32 = 0x8086;

pub fn auto_on() -> bool {
    crate::appcfg::ext_on("hw_auto", true)
}

pub fn toggle_auto() {
    let on = !auto_on();
    crate::appcfg::set_ext("hw_auto", if on { "yes" } else { "no" });
    mpv().cmd(&["show-text", &tr(if on { "hw.auto_on" } else { "hw.auto_off" }), "3000"]);
}

// ───────────── 偵測 ─────────────

fn wstr(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).trim().to_string()
}

fn detect_gpu(hw: &mut Hw) {
    use windows::Win32::Graphics::Dxgi::*;
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return };
        let mut i = 0;
        while let Ok(a) = f.EnumAdapters1(i) {
            i += 1;
            let Ok(d) = a.GetDesc1() else { continue };
            if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || d.VendorId == 0x1414 {
                continue; // 微軟基本顯示介面卡
            }
            let vram_mb = (d.DedicatedVideoMemory / (1024 * 1024)) as u64;
            // AMD APU、Intel 內顯的專用記憶體很小；Intel Arc 獨顯有 4GB 以上
            let discrete = match d.VendorId {
                NVIDIA => true,
                AMD => vram_mb >= 1536,
                INTEL => vram_mb >= 3500,
                _ => vram_mb >= 1536,
            };
            // 輸出：HDR、更新率、螢幕高度
            let mut j = 0;
            while let Ok(o) = a.EnumOutputs(j) {
                j += 1;
                if let Ok(o6) = windows::core::Interface::cast::<IDXGIOutput6>(&o) {
                    if let Ok(od) = o6.GetDesc1() {
                        if od.ColorSpace == windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
                            hw.hdr = true;
                        }
                        let r = od.DesktopCoordinates;
                        hw.screen_h = hw.screen_h.max(r.bottom - r.top);
                        let mut dm: windows::Win32::Graphics::Gdi::DEVMODEW = std::mem::zeroed();
                        dm.dmSize = std::mem::size_of::<windows::Win32::Graphics::Gdi::DEVMODEW>() as u16;
                        if windows::Win32::Graphics::Gdi::EnumDisplaySettingsW(windows::core::PCWSTR(od.DeviceName.as_ptr()), windows::Win32::Graphics::Gdi::ENUM_CURRENT_SETTINGS, &mut dm).as_bool() {
                            hw.refresh = hw.refresh.max(dm.dmDisplayFrequency);
                        }
                    }
                }
            }
            hw.gpus.push(Gpu { name: wstr(&d.Description), vendor: d.VendorId, vram_mb, discrete, adapter: i - 1 });
        }
    }
    // 同分時取排在前面的（同一張顯示卡有時會被列出兩次，前面那個才是接螢幕、負責畫面的）
    hw.best = hw.gpus.iter().enumerate().max_by_key(|(i, g)| (g.discrete, g.vram_mb, std::cmp::Reverse(*i))).map(|(i, _)| i);
    hw.hybrid = hw.gpus.iter().any(|g| g.discrete) && hw.gpus.iter().any(|g| !g.discrete);
}

/// 預設的播放裝置（WASAPI）
pub fn detect_audio() -> Option<Audio> {
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::*;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let mut a = Audio::default();
        if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
            if let Ok(pv) = store.GetValue(&windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName) {
                if let Ok(p) = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&pv) {
                    a.name = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as _));
                }
            }
        }
        if let Ok(client) = dev.Activate::<IAudioClient>(CLSCTX_ALL, None) {
            if let Ok(fmt) = client.GetMixFormat() {
                a.channels = (*fmt).nChannels;
                a.rate = (*fmt).nSamplesPerSec;
                CoTaskMemFree(Some(fmt as _));
            }
        }
        let n = a.name.to_lowercase();
        a.bluetooth = ["bluetooth", "airpods", "buds", "wh-1000", "wf-1000", "藍牙", "蓝牙", "bose", "jabra", "beats"].iter().any(|k| n.contains(k));
        a.handsfree = n.contains("hands-free") || n.contains("handsfree") || n.contains("免持") || (n.contains("headset") && a.channels == 1);
        a.hdmi = n.contains("hdmi") || n.contains("nvidia high definition") || n.contains("amd high definition") || n.contains("displayport");
        Some(a)
    }
}

pub fn detect() -> Hw {
    let mut hw = Hw { cpu_threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4), ..Default::default() };
    detect_gpu(&mut hw);
    unsafe {
        let mut ps: windows_sys::Win32::System::Power::SYSTEM_POWER_STATUS = std::mem::zeroed();
        if windows_sys::Win32::System::Power::GetSystemPowerStatus(&mut ps) != 0 {
            // 128＝沒有電池、255＝未知
            hw.has_battery = ps.BatteryFlag != 128 && ps.BatteryFlag != 255;
        }
    }
    hw
}

/// 啟動時呼叫一次（mpv 初始化前）
pub fn init() -> &'static Hw {
    let hw = HW.get_or_init(detect);
    if let Ok(mut g) = AUDIO.lock() {
        *g = detect_audio();
    }
    hw
}

pub fn get() -> &'static Hw {
    HW.get_or_init(detect)
}

pub fn audio() -> Option<Audio> {
    AUDIO.lock().ok().and_then(|g| g.clone())
}

pub fn on_battery() -> bool {
    unsafe {
        let mut ps: windows_sys::Win32::System::Power::SYSTEM_POWER_STATUS = std::mem::zeroed();
        windows_sys::Win32::System::Power::GetSystemPowerStatus(&mut ps) != 0 && ps.ACLineStatus == 0
    }
}

pub fn best_gpu() -> Option<Gpu> {
    let hw = get();
    hw.best.and_then(|i| hw.gpus.get(i).cloned())
}

/// 顯示卡等級（用電池時降一級）
pub fn tier() -> Tier {
    let base = match best_gpu() {
        Some(g) if g.discrete && g.vram_mb >= 6000 => Tier::High,
        Some(g) if g.discrete && g.vram_mb >= 1900 => Tier::Mid,
        _ => Tier::Low,
    };
    if on_battery() {
        match base {
            Tier::High => Tier::Mid,
            _ => Tier::Low,
        }
    } else {
        base
    }
}

pub fn tier_label(t: Tier) -> String {
    tr(match t {
        Tier::High => "hw.tier_high",
        Tier::Mid => "hw.tier_mid",
        Tier::Low => "hw.tier_low",
    })
}

// ───────────── 建議設定 ─────────────

/// （選項, 建議值, 原因）
fn recommendations() -> Vec<(String, String, String)> {
    let hw = get();
    let mut v: Vec<(String, String, String)> = Vec::new();
    v.push(("hwdec".into(), "auto-safe".into(), tr("hw.r_hwdec")));
    // 同時有內顯和獨立顯卡（筆電，或主機板有內顯輸出的桌機）：用獨立顯卡畫影片
    if hw.hybrid {
        if let Some(g) = best_gpu() {
            // mpv 會選「名稱包含這個字串」的第一張顯示卡
            let key = match g.vendor {
                NVIDIA => "NVIDIA".to_string(),
                AMD => "AMD".to_string(),
                INTEL => "Intel".to_string(),
                _ => g.name.split_whitespace().take(2).collect::<Vec<_>>().join(" "),
            };
            v.push(("d3d11-adapter".into(), key, trf("hw.r_adapter", &[&g.name])));
        }
    }
    if hw.hdr {
        v.push(("target-colorspace-hint".into(), "yes".into(), tr("hw.r_hdr")));
    }
    if let Some(a) = audio() {
        if a.bluetooth {
            // 藍牙傳輸不穩，緩衝加大避免斷音
            v.push(("audio-buffer".into(), "0.4".into(), tr("hw.r_bt")));
        }
        if a.channels > 2 {
            v.push(("audio-channels".into(), "auto-safe".into(), trf("hw.r_surround", &[&a.channels.to_string()])));
        }
    }
    v
}

fn user_conf() -> std::collections::HashMap<String, String> {
    crate::conf::ConfFile::load(crate::conf::mpv_conf_path()).map()
}

/// mpv 初始化前：mpv.conf 沒寫的項目套用建議值（mpv.conf 會在初始化時讀入，所以使用者的設定一定優先）
pub fn apply_startup(m: &crate::mpv::Mpv) {
    init();
    if !auto_on() {
        return;
    }
    let conf = user_conf();
    let mut applied = Vec::new();
    for (k, v, why) in recommendations() {
        if conf.contains_key(&k) {
            continue;
        }
        if m.set_option(&k, &v).is_ok() {
            applied.push((k, v, why));
        }
    }
    if let Ok(mut g) = APPLIED.lock() {
        *g = applied;
    }
}

/// mpv.conf 裡跟這台電腦衝突的設定：（選項, 目前值, 建議值, 原因）
pub fn conflicts() -> Vec<(String, String, String, String)> {
    let conf = user_conf();
    let hw = get();
    let mut out = Vec::new();
    let val = |k: &str| conf.get(k).map(|s| s.trim().trim_matches('"').to_string());
    if val("hwdec").as_deref() == Some("no") {
        out.push(("hwdec".into(), "no".into(), "auto-safe".into(), tr("hw.c_hwdec")));
    }
    if hw.hdr && val("target-colorspace-hint").as_deref() == Some("no") {
        out.push(("target-colorspace-hint".into(), "no".into(), "yes".into(), tr("hw.c_hdr")));
    }
    if let Some(a) = audio() {
        if a.channels > 2 && val("audio-channels").as_deref() == Some("stereo") {
            out.push(("audio-channels".into(), "stereo".into(), "auto-safe".into(), trf("hw.c_surround", &[&a.channels.to_string()])));
        }
    }
    out
}

/// 提醒（不會自動改）
fn warnings() -> Vec<String> {
    let mut v = Vec::new();
    let conf = user_conf();
    if tier() == Tier::Low && conf.keys().any(|k| k.starts_with("glsl-shader")) {
        v.push(tr("hw.w_shader"));
    }
    if let Some(a) = audio() {
        if a.handsfree {
            v.push(tr("hw.w_handsfree"));
        }
        if a.bluetooth {
            v.push(tr("hw.w_bt_delay"));
        }
    }
    if on_battery() {
        v.push(tr("hw.w_battery"));
    }
    v
}

/// 一鍵套用建議值：寫進 mpv.conf 並立即生效
pub fn apply_conflicts() {
    let list = conflicts();
    if list.is_empty() {
        mpv().cmd(&["show-text", &tr("hw.no_conflict"), "3000"]);
        return;
    }
    let mut c = crate::conf::ConfFile::load(crate::conf::mpv_conf_path());
    for (k, _, v, _) in &list {
        c.set(k, v);
        let _ = mpv().set_prop(k, v);
    }
    let _ = c.save();
    mpv().cmd(&["show-text", &trf("hw.fixed", &[&list.len().to_string()]), "4000"]);
}

/// 硬體資訊與建議（文字視窗）
pub fn show_info() {
    if let Ok(mut g) = AUDIO.lock() {
        *g = detect_audio();
    }
    let hw = get();
    let mut s = String::new();
    s.push_str(&format!("【{}】\n", tr("hw.sec_gpu")));
    for (i, g) in hw.gpus.iter().enumerate() {
        let mark = if Some(i) == hw.best { "★ " } else { "　 " };
        let kind = tr(if g.discrete { "hw.discrete" } else { "hw.integrated" });
        s.push_str(&format!("{mark}{}（{kind}，{} MB）\n", g.name, g.vram_mb));
    }
    s.push_str(&format!("{}：{}\n", tr("hw.tier"), tier_label(tier())));
    let rate = if hw.refresh > 1 { format!("　{}：{} Hz", tr("hw.refresh"), hw.refresh) } else { String::new() };
    s.push_str(&format!("{}：{}{rate}　HDR：{}\n", tr("hw.screen"), hw.screen_h, tr(if hw.hdr { "hw.on" } else { "hw.off" })));
    s.push_str(&format!("CPU：{} {}\n", hw.cpu_threads, tr("hw.threads")));
    if hw.has_battery {
        s.push_str(&format!("{}：{}\n", tr("hw.power"), tr(if on_battery() { "hw.battery" } else { "hw.ac" })));
    }
    s.push_str(&format!("\n【{}】\n", tr("hw.sec_audio")));
    match audio() {
        Some(a) => {
            s.push_str(&format!("{}\n{} ch・{} Hz", a.name, a.channels, a.rate));
            if a.bluetooth {
                s.push_str(&format!("・{}", tr("hw.bt")));
            }
            if a.hdmi {
                s.push_str("・HDMI");
            }
            s.push('\n');
        }
        None => s.push_str(&format!("{}\n", tr("hw.no_audio"))),
    }
    s.push_str(&format!("\n【{}】{}\n", tr("hw.sec_auto"), tr(if auto_on() { "hw.on" } else { "hw.off" })));
    let applied = APPLIED.lock().map(|g| g.clone()).unwrap_or_default();
    if applied.is_empty() {
        s.push_str(&format!("{}\n", tr("hw.none_applied")));
    }
    for (k, v, why) in &applied {
        s.push_str(&format!("・{k}={v}　{why}\n"));
    }
    let c = conflicts();
    s.push_str(&format!("\n【{}】\n", tr("hw.sec_conflict")));
    if c.is_empty() {
        s.push_str(&format!("{}\n", tr("hw.no_conflict")));
    }
    for (k, cur, rec, why) in &c {
        s.push_str(&format!("・{k}={cur} → {rec}　{why}\n"));
    }
    if !c.is_empty() {
        s.push_str(&format!("{}\n", tr("hw.fix_hint")));
    }
    // 螢幕輸出訊號（每次開這個視窗都重新查）
    let outs: Vec<crate::outsig::Output> = crate::outsig::outputs().into_iter().filter(|o| o.bits > 0).collect();
    if !outs.is_empty() {
        s.push_str(&format!("\n【{}】\n", tr("hwc.sec_out")));
        for o in &outs {
            if !o.name.is_empty() {
                s.push_str(&format!("{}{}\n", if o.here && outs.len() > 1 { "★ " } else { "" }, o.name));
            }
            s.push_str(&format!("{}：{}\n", tr("hwc.out_now"), crate::outsig::signal_text(o)));
            if o.max_bits > 0 {
                s.push_str(&format!("{}：{}\n", tr("hwc.out_max"), trf("hwc.out_upto", &[&o.max_bits.to_string()])));
            }
            let (head, lines) = crate::outsig::advice(o);
            if let Some((ok, t)) = head {
                s.push_str(&format!("{} {t}\n", if ok { "✓" } else { "✗" }));
            }
            for l in lines {
                s.push_str(&format!("・{l}\n"));
            }
        }
    }
    let w = warnings();
    if !w.is_empty() {
        s.push_str(&format!("\n【{}】\n", tr("hw.sec_warn")));
        for x in w {
            s.push_str(&format!("・{x}\n"));
        }
    }
    // 畫面：最上面先講結論（等級、開得動什麼），下面一張張卡片；複製出去的仍是上面這份純文字
    use crate::infocard::{Card, Hero, Report, Row};
    let t = tier();
    let level = match t {
        Tier::Low => 0,
        Tier::Mid => 1,
        Tier::High => 2,
    };
    let levels = vec![tr("hwc.t_low"), tr("hwc.t_mid"), tr("hwc.t_high")];
    let hero = Hero {
        label: tr("hwc.level"),
        value: levels[level].clone(),
        note: tier_label(t),
        level,
        levels,
        checks_title: tr("hwc.can"),
        checks: capability(t, hw.cpu_threads, hw.hdr).into_iter().map(|(ok, k)| (ok, tr(k))).collect(),
    };
    let mut cards = Vec::new();
    let mut gpu = Card { title: tr("hw.sec_gpu"), ..Default::default() };
    for (i, g) in hw.gpus.iter().enumerate() {
        let kind = tr(if g.discrete { "hw.discrete" } else { "hw.integrated" });
        gpu.rows.push(Row::Line(format!("{}{}", if Some(i) == hw.best && hw.gpus.len() > 1 { "★ " } else { "" }, g.name)));
        gpu.rows.push(Row::Pair(kind, format!("{} MB", g.vram_mb)));
    }
    cards.push(gpu);
    let mut sys = Card { title: tr("hwc.sec_sys"), ..Default::default() };
    sys.rows.push(Row::Pair(tr("hw.screen"), hw.screen_h.to_string()));
    if hw.refresh > 1 {
        sys.rows.push(Row::Pair(tr("hw.refresh"), format!("{} Hz", hw.refresh)));
    }
    sys.rows.push(Row::Pair("HDR".into(), tr(if hw.hdr { "hw.on" } else { "hw.off" })));
    sys.rows.push(Row::Pair("CPU".into(), format!("{} {}", hw.cpu_threads, tr("hw.threads"))));
    if hw.has_battery {
        sys.rows.push(Row::Pair(tr("hw.power"), tr(if on_battery() { "hw.battery" } else { "hw.ac" })));
    }
    cards.push(sys);
    if !outs.is_empty() {
        let mut sig = Card { title: tr("hwc.sec_out"), wide: true, ..Default::default() };
        for o in &outs {
            if !o.name.is_empty() {
                sig.rows.push(Row::Line(format!("{}{}", if o.here && outs.len() > 1 { "★ " } else { "" }, o.name)));
            }
            sig.rows.push(Row::Pair(tr("hwc.out_now"), crate::outsig::signal_text(o)));
            if o.max_bits > 0 {
                sig.rows.push(Row::Pair(tr("hwc.out_max"), trf("hwc.out_upto", &[&o.max_bits.to_string()])));
            }
            let (head, lines) = crate::outsig::advice(o);
            if let Some((ok, t)) = head {
                sig.rows.push(Row::Mark(ok, t));
            }
            sig.rows.extend(lines.into_iter().map(Row::Line));
        }
        cards.push(sig);
    }
    let mut snd = Card { title: tr("hw.sec_audio"), wide: true, ..Default::default() };
    match audio() {
        Some(a) => {
            let mut spec = format!("{} ch・{} Hz", a.channels, a.rate);
            if a.bluetooth {
                spec.push_str(&format!("・{}", tr("hw.bt")));
            }
            if a.hdmi {
                spec.push_str("・HDMI");
            }
            snd.rows.push(Row::Line(a.name.clone()));
            snd.rows.push(Row::Line(spec));
        }
        None => snd.rows.push(Row::Line(tr("hw.no_audio"))),
    }
    cards.push(snd);
    let mut auto = Card { title: format!("{}　{}", tr("hw.sec_auto"), tr(if auto_on() { "hw.on" } else { "hw.off" })), wide: true, ..Default::default() };
    if applied.is_empty() {
        auto.rows.push(Row::Line(tr("hw.none_applied")));
    }
    for (k, v, why) in &applied {
        auto.rows.push(Row::Pair(format!("{k}={v}"), why.clone()));
    }
    cards.push(auto);
    let mut conf = Card { title: tr("hw.sec_conflict"), wide: true, ..Default::default() };
    if c.is_empty() {
        conf.rows.push(Row::Mark(true, tr("hw.no_conflict")));
    }
    for (k, cur, rec, why) in &c {
        conf.rows.push(Row::Pair(format!("{k}={cur} → {rec}"), why.clone()));
    }
    if !c.is_empty() {
        conf.rows.push(Row::Line(tr("hw.fix_hint")));
    }
    cards.push(conf);
    let warn = warnings();
    if !warn.is_empty() {
        cards.push(Card { title: tr("hw.sec_warn"), rows: warn.into_iter().map(Row::Line).collect(), wide: true });
    }
    crate::infocard::show(Report { title: tr("hw.title"), hero: Some(hero), head: None, cards, plain: s });
}

/// 依等級列出這台電腦開得動什麼（和程式自己的判斷一致：情境模式的著色器、補幀、RIFE、AnimeJaNai 各自的門檻）。
/// 回傳（開不開得動, 語言檔的鍵）
pub fn capability(t: Tier, cpu_threads: usize, hdr: bool) -> Vec<(bool, &'static str)> {
    vec![
        (true, "hwc.ck_hwdec"),
        match t {
            Tier::High => (true, "hwc.ck_shader_high"),
            Tier::Mid => (true, "hwc.ck_shader_mid"),
            Tier::Low => (false, "hwc.ck_shader_low"),
        },
        (t >= Tier::Mid && cpu_threads >= 8, "hwc.ck_memc"),
        (t == Tier::High, "hwc.ck_rife"),
        match t {
            Tier::High => (true, "hwc.ck_janai_high"),
            Tier::Mid => (true, "hwc.ck_janai_mid"),
            Tier::Low => (false, "hwc.ck_janai_low"),
        },
        if hdr { (true, "hwc.ck_hdr") } else { (false, "hwc.ck_hdr_off") },
    ]
}

pub fn conflict_count() -> usize {
    conflicts().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_follows_the_tier() {
        let ok = |t, th, hdr, key: &str| capability(t, th, hdr).into_iter().find(|(_, k)| *k == key).map(|(o, _)| o);
        // 硬體解碼每一級都有
        for t in [Tier::Low, Tier::Mid, Tier::High] {
            assert_eq!(ok(t, 4, false, "hwc.ck_hwdec"), Some(true));
            assert_eq!(capability(t, 4, false).len(), 6);
        }
        assert_eq!(ok(Tier::Low, 16, false, "hwc.ck_shader_low"), Some(false));
        assert_eq!(ok(Tier::Mid, 16, false, "hwc.ck_shader_mid"), Some(true));
        assert_eq!(ok(Tier::High, 16, false, "hwc.ck_shader_high"), Some(true));
        // 動態補償補幀：中階以上而且 8 個執行緒以上
        assert_eq!(ok(Tier::Mid, 8, false, "hwc.ck_memc"), Some(true));
        assert_eq!(ok(Tier::Mid, 4, false, "hwc.ck_memc"), Some(false));
        assert_eq!(ok(Tier::Low, 16, false, "hwc.ck_memc"), Some(false));
        // RIFE 只有高階
        assert_eq!(ok(Tier::Mid, 16, false, "hwc.ck_rife"), Some(false));
        assert_eq!(ok(Tier::High, 16, false, "hwc.ck_rife"), Some(true));
        assert_eq!(ok(Tier::Low, 16, false, "hwc.ck_janai_low"), Some(false));
        assert_eq!(ok(Tier::Mid, 16, false, "hwc.ck_janai_mid"), Some(true));
        assert_eq!(ok(Tier::High, 16, true, "hwc.ck_hdr"), Some(true));
        assert_eq!(ok(Tier::High, 16, false, "hwc.ck_hdr_off"), Some(false));
    }
}
