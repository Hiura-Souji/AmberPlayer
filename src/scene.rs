//! 情境模式：一鍵套用「動畫／電影／運動／音樂／網課／省電」的整組畫質與聲音設定，也可以依影片內容自動選擇。
//! 組合現有的零件：著色器預設組合、VapourSynth 補幀、去色帶、流暢播放（display-resample＋oversample）、
//! 人聲加強、音量平衡。需要另外下載的（著色器、補幀）只有已經裝好才套用，自動模式不會讓弱電腦變卡。
//! 切換時先還原到第一次套用前的設定再套新的，不會疊加；聲音加強用暫時覆蓋，不改使用者存的偏好。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::collections::BTreeMap;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scene {
    Standard,
    Anime,
    Movie,
    Sports,
    Music,
    Lecture,
    Power,
}

pub const ALL: &[Scene] = &[Scene::Standard, Scene::Anime, Scene::Movie, Scene::Sports, Scene::Music, Scene::Lecture, Scene::Power];

impl Scene {
    pub fn key(self) -> &'static str {
        match self {
            Scene::Standard => "standard",
            Scene::Anime => "anime",
            Scene::Movie => "movie",
            Scene::Sports => "sports",
            Scene::Music => "music",
            Scene::Lecture => "lecture",
            Scene::Power => "power",
        }
    }

    pub fn label(self) -> String {
        tr(&format!("sc.{}", self.key()))
    }

    fn from_key(k: &str) -> Scene {
        ALL.iter().copied().find(|s| s.key() == k).unwrap_or(Scene::Standard)
    }
}

struct St {
    cur: Scene,
    /// 屬性原始值
    base: BTreeMap<String, String>,
    /// 原本的著色器
    base_shaders: Option<Vec<String>>,
    /// 情境模式開了補幀（還原時要關）
    memc: bool,
    /// 畫面跟不上時，依序改用的輕量著色器組合（PRESETS 索引；空了就關閉放大）
    ladder: Vec<usize>,
}

/// 最近一次套用／降級的時間（毫秒）：之後幾秒內著色器在編譯、緩衝在填，丟幀不算
static CHANGED_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

static ST: Mutex<St> = Mutex::new(St { cur: Scene::Standard, base: BTreeMap::new(), base_shaders: None, memc: false, ladder: Vec::new() });

pub fn current() -> Scene {
    ST.lock().map(|s| s.cur).unwrap_or(Scene::Standard)
}

pub fn auto_on() -> bool {
    appcfg::ext_on("scene_auto", true)
}

pub fn toggle_auto() {
    let on = !auto_on();
    appcfg::set_ext("scene_auto", if on { "yes" } else { "no" });
    if on {
        auto_apply(true);
    } else {
        mpv().cmd(&["show-text", &tr("sc.auto_off"), "2500"]);
    }
}

/// 使用者手動選的模式（自動關閉時，每個檔案都沿用）
fn manual() -> Scene {
    Scene::from_key(&appcfg::ext("scene", "standard"))
}

fn set_prop(name: &str, val: &str) {
    let m = mpv();
    if let Ok(mut st) = ST.lock() {
        if !st.base.contains_key(name) {
            st.base.insert(name.to_string(), m.get_str(name).unwrap_or_default());
        }
    }
    // 非同步：顯示卡正在編譯著色器時，同步設定會讓介面卡住好幾秒
    m.command_async(&["set", name, val]);
}

fn set_shaders(list: &[&str]) {
    if let Ok(mut st) = ST.lock() {
        if st.base_shaders.is_none() {
            st.base_shaders = Some(crate::shaders::active());
        }
    }
    crate::shaders::set_list(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>());
}

/// 還原到第一次套用前的設定（原本的值一直保留：非同步設定還沒生效時重新讀，會讀到上一個模式的值）
fn restore() {
    let (base, shaders, memc) = match ST.lock() {
        Ok(mut st) => (st.base.clone(), st.base_shaders.clone(), std::mem::replace(&mut st.memc, false)),
        Err(_) => return,
    };
    let m = mpv();
    for (k, v) in base {
        m.command_async(&["set", &k, &v]);
    }
    if let Some(s) = shaders {
        crate::shaders::set_list(&s);
    }
    if memc {
        crate::vsynth::off_all();
    }
    crate::audiofx::set_scene(None, None);
}

/// 第一個可用的著色器預設組合（檔案都在才算）
fn first_preset(idx: &[usize]) -> Option<&'static [&'static str]> {
    idx.iter().copied().find(|i| crate::shaders::preset_available(*i)).map(|i| crate::shaders::PRESETS[i].1)
}

/// 套用放大著色器，並記下畫面跟不上時的退路（QCOM 輕量放大 → 關閉）
fn upscale_with(order: &[usize]) -> bool {
    let Some(i) = order.iter().copied().find(|i| crate::shaders::preset_available(*i)) else { return false };
    set_shaders(crate::shaders::PRESETS[i].1);
    if let Ok(mut st) = ST.lock() {
        st.ladder = if i == QCOM { Vec::new() } else { vec![QCOM] };
    }
    true
}

/// PRESETS 裡的 QCOM 快速放大（內顯也跑得動）
const QCOM: usize = 7;

/// 影片會被放大（螢幕比影片高）才值得開放大著色器
fn upscaling() -> bool {
    let m = mpv();
    let vh = m.get_i64("height").unwrap_or(0);
    if vh <= 0 {
        return false;
    }
    let screen = unsafe {
        use windows_sys::Win32::Graphics::Gdi::*;
        let mon = MonitorFromWindow(crate::app::hmain(), MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        (mi.rcMonitor.bottom - mi.rcMonitor.top) as i64
    };
    // 2160p 以上不做著色器放大（太吃效能、效果也有限）；RTX 超解析開著時交給驅動
    vh < 2000 && !crate::rtx::vsr_on() && screen as f64 > vh as f64 * 1.2
}

/// 流暢播放：畫面更新跟螢幕同步，減少 24fps 在 60Hz 螢幕上的頓挫（不補新畫面，動畫線條不會變形）
fn smooth() {
    set_prop("video-sync", "display-resample");
    set_prop("interpolation", "yes");
    set_prop("tscale", "oversample");
}

/// 這次執行中因為跟不上而被自動關掉補幀的影片像素數（0＝沒有）：同樣或更大的影片不再重試，免得每一集都先卡一次
static MEMC_TOO_BIG: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// 「動畫、電影模式同時補幀」選項
pub fn memc_opt() -> bool {
    appcfg::ext_on("scene_memc", false)
}

/// 切換「動畫、電影模式同時補幀」；正在用這兩個模式時立即生效
pub fn toggle_memc_opt() {
    let on = !memc_opt();
    if on && !crate::vsynth::installed() {
        mpv().cmd(&["show-text", &tr("vs.not_installed"), "4000"]);
        crate::update::open();
        return;
    }
    appcfg::set_ext("scene_memc", if on { "yes" } else { "no" });
    MEMC_TOO_BIG.store(0, std::sync::atomic::Ordering::Relaxed);
    let s = current();
    if matches!(s, Scene::Anime | Scene::Movie) && !mpv().get_bool("idle-active") {
        let done = apply_inner(s);
        show(s, &done, false);
    } else {
        mpv().cmd(&["show-text", &tr(if on { "sc.memc_on" } else { "sc.memc_off" }), "4000"]);
    }
}

/// 情境模式開補幀；回傳用了哪一種，條件不符（沒安裝、效能不足、影片不需要）回傳 None。
/// 高階顯示卡、裝了 RIFE：AI 補幀；否則 MVTools（吃 CPU：要中階以上、8 執行緒以上）。用電池時都不開。
fn start_memc(has_video: bool) -> Option<String> {
    use crate::{hw, vsynth};
    // AI 超解析開著時不再自動補幀（兩個同時跑顯示卡一定跟不上）
    if !has_video || !vsynth::installed() || hw::on_battery() || crate::rtx::vsr_on() || crate::janai::active() {
        return None;
    }
    let m = mpv();
    // 使用者自己開的補幀：照用，切換模式時也不替他關掉
    if vsynth::any_active() {
        return Some(tr(if vsynth::rife_active() { "sc.d_rife" } else { "sc.d_memc" }));
    }
    let fps = m.get_f64("container-fps").unwrap_or(0.0);
    let disp = m.get_f64("display-fps").filter(|f| *f > 1.0).unwrap_or(60.0);
    let pixels = m.get_i64("width").unwrap_or(0) * m.get_i64("height").unwrap_or(0);
    let too_big = MEMC_TOO_BIG.load(std::sync::atomic::Ordering::Relaxed);
    if too_big > 0 && pixels >= too_big {
        return None;
    }
    // 與 rs_rife.vpy、rs_memc.vpy 裡「不處理」的條件一致
    let rife = vsynth::rife_installed() && hw::tier() == hw::Tier::High && pixels <= 1920 * 1088 && disp.min(fps * 2.0) >= fps * 1.5;
    let mv = hw::tier() >= hw::Tier::Mid && hw::get().cpu_threads >= 8 && pixels <= 2560 * 1440 && fps < disp.min(60.0) * 0.9;
    if rife {
        vsynth::set_rife(true);
    } else if mv {
        vsynth::set_memc(true);
    } else {
        return None;
    }
    if let Ok(mut st) = ST.lock() {
        st.memc = true;
    }
    Some(tr(if rife { "sc.d_rife" } else { "sc.d_memc" }))
}

/// 套用模式；回傳實際做了哪些事（顯示在畫面上）
fn apply_inner(s: Scene) -> Vec<String> {
    restore();
    CHANGED_AT.store(now_ms(), std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut st) = ST.lock() {
        st.ladder.clear();
    }
    start_monitor();
    let mut done: Vec<String> = Vec::new();
    let m = mpv();
    let has_video = m.get_node("current-tracks/video").is_some_and(|v| v.get("albumart").and_then(|n| n.as_bool()) != Some(true) && v.get("image").and_then(|n| n.as_bool()) != Some(true));
    match s {
        Scene::Standard => {}
        Scene::Anime => {
            set_prop("deband", "yes");
            done.push(tr("sc.d_deband"));
            if upscaling() {
                // 依顯示卡等級：高階 720p 以上用 ArtCNN HQ、標清用 SD 版；中階只放大標清；內顯不開（會卡）
                let sd = m.get_i64("height").unwrap_or(1080) < 720;
                let order: &[usize] = match (crate::hw::tier(), sd) {
                    (crate::hw::Tier::High, true) => &[1, 0, 2, 3],
                    (crate::hw::Tier::High, false) => &[0, 2, 3, 1],
                    (crate::hw::Tier::Mid, true) => &[1, 3],
                    _ => &[],
                };
                if upscale_with(order) {
                    done.push(tr("sc.d_upscale"));
                }
            }
            smooth();
            done.push(tr("sc.d_smooth"));
            if memc_opt() {
                done.extend(start_memc(has_video));
            }
        }
        Scene::Movie => {
            if upscaling() {
                // 內顯：只換比較好的縮放演算法；獨顯：FSRCNNX（沒有就 ewa_lanczossharp）
                let low = crate::hw::tier() == crate::hw::Tier::Low;
                if !upscale_with(if low { &[] } else { &[4] }) {
                    set_prop("scale", if low { "spline36" } else { "ewa_lanczossharp" });
                }
                done.push(tr("sc.d_upscale"));
            }
            smooth();
            done.push(tr("sc.d_smooth"));
            if memc_opt() {
                done.extend(start_memc(has_video));
            }
            // 多聲道（5.1／7.1）電影的對白常常太小聲
            if m.get_i64("audio-params/channel-count").unwrap_or(2) > 2 {
                crate::audiofx::set_scene(Some(true), None);
                done.push(tr("sc.d_voice"));
            }
        }
        Scene::Sports => {
            if let Some(what) = start_memc(has_video) {
                done.push(what);
            } else {
                smooth();
                done.push(tr("sc.d_smooth"));
            }
            if let Some(files) = first_preset(&[6]) {
                set_shaders(files);
                done.push(tr("sc.d_sharpen"));
            }
        }
        Scene::Music => {
            set_prop("replaygain", "track");
            done.push(tr("sc.d_replaygain"));
            crate::audiofx::set_scene(Some(false), Some(false));
        }
        Scene::Lecture => {
            crate::audiofx::set_scene(Some(true), Some(true));
            done.push(tr("sc.d_voice"));
            done.push(tr("sc.d_norm"));
            if has_video {
                if let Some(files) = first_preset(&[6]) {
                    set_shaders(files);
                    done.push(tr("sc.d_sharpen"));
                }
            }
        }
        Scene::Power => {
            set_shaders(&[]);
            crate::vsynth::set_memc(false);
            set_prop("hwdec", "auto-safe");
            set_prop("video-sync", "audio");
            set_prop("interpolation", "no");
            set_prop("deband", "no");
            set_prop("scale", "bilinear");
            set_prop("cscale", "bilinear");
            set_prop("dscale", "bilinear");
            done.push(tr("sc.d_power"));
        }
    }
    if let Ok(mut st) = ST.lock() {
        st.cur = s;
    }
    done
}

/// 插拔電源：重新套用目前的模式（特效依新的電源狀態增減）
pub fn on_power_change() {
    static LAST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);
    let now = crate::hw::on_battery() as u8;
    if LAST.swap(now, std::sync::atomic::Ordering::Relaxed) == now || mpv().get_bool("idle-active") {
        return;
    }
    let s = current();
    if s == Scene::Standard {
        return;
    }
    let done = apply_inner(s);
    let what = if done.is_empty() { tr("sc.d_none") } else { done.join("、") };
    mpv().cmd(&["show-text", &trf(if now == 1 { "sc.on_battery" } else { "sc.on_ac" }, &[&s.label(), &what]), "4000"]);
}

fn show(s: Scene, done: &[String], auto: bool) {
    let what = if done.is_empty() { tr("sc.d_none") } else { done.join("、") };
    let key = if auto { "sc.auto_applied" } else { "sc.applied" };
    mpv().cmd(&["show-text", &trf(key, &[&s.label(), &what]), "4000"]);
}

/// 選單選擇模式（手動）
pub fn choose(s: Scene) {
    appcfg::set_ext("scene", s.key());
    MEMC_TOO_BIG.store(0, std::sync::atomic::Ordering::Relaxed); // 手動選模式：給補幀再試一次的機會
    if mpv().get_bool("idle-active") {
        if let Ok(mut st) = ST.lock() {
            st.cur = s;
        }
        return;
    }
    let done = apply_inner(s);
    show(s, &done, false);
}

/// 依內容猜模式
fn detect() -> Scene {
    let m = mpv();
    let tracks = m.get_node("track-list").unwrap_or_default();
    let arr = tracks.as_array();
    let real_video = arr.iter().any(|t| {
        t.get("type").and_then(|n| n.as_str()) == Some("video") && t.get("albumart").and_then(|n| n.as_bool()) != Some(true) && t.get("image").and_then(|n| n.as_bool()) != Some(true)
    });
    if !real_video {
        return Scene::Music;
    }
    let path = m.get_str("path").unwrap_or_default();
    let name = m.get_str("filename").unwrap_or_default();
    let lower = format!("{} {}", name.to_lowercase(), m.get_str("media-title").unwrap_or_default().to_lowercase());
    if ["lecture", "tutorial", "webinar", "course", "課程", "講座", "教學", "課堂", "演講", "會議", "meeting", "公開課"].iter().any(|k| lower.contains(k)) {
        return Scene::Lecture;
    }
    // 動畫：內嵌 ASS 字幕、字幕組命名（[組名] … - 01）、常見動畫壓制用語
    let ass = arr.iter().any(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub") && t.get("codec").and_then(|n| n.as_str()).is_some_and(|c| c == "ass" || c == "ssa"));
    let group = name.starts_with('[') && name.contains(']');
    let ep = {
        let b = lower.as_bytes();
        // 「 - 01」「第01話」「ep01」「e01」
        lower.contains("第") && (lower.contains("話") || lower.contains("话") || lower.contains("集"))
            || b.windows(5).any(|w| w[0] == b' ' && w[1] == b'-' && w[2] == b' ' && w[3].is_ascii_digit() && w[4].is_ascii_digit())
            || lower.contains("ep0")
            || lower.contains("ep1")
    };
    let anime_words = ["anime", "動畫", "动画", "アニメ", "bdrip", "ma10p", "hi10p", "nc-raws", "lolihouse", "vcb-studio", "sakurato", "ani-one", "baha", "動畫瘋"].iter().any(|k| lower.contains(k));
    let score = ass as u8 * 2 + group as u8 * 2 + ep as u8 + anime_words as u8 * 2 + path.contains("ani.gamer.com.tw") as u8 * 3;
    if score >= 2 {
        return Scene::Anime;
    }
    let dur = m.get_f64("duration").unwrap_or(0.0);
    if dur >= 70.0 * 60.0 {
        return Scene::Movie;
    }
    Scene::Standard
}

fn auto_apply(force_show: bool) {
    let s = detect();
    let prev = current();
    let done = apply_inner(s);
    if s != Scene::Standard || force_show || prev != Scene::Standard {
        show(s, &done, true);
    }
}

/// 檔案載入時（app 呼叫）
pub fn on_file_loaded() {
    if auto_on() {
        auto_apply(false);
    } else {
        let s = manual();
        if s != Scene::Standard || current() != Scene::Standard {
            let done = apply_inner(s);
            if s != Scene::Standard {
                show(s, &done, false);
            }
        }
    }
}

// ───────────── 畫面跟不上時自動降低特效 ─────────────

/// 降一級；回傳降了什麼（沒有可降的回傳 None）
fn degrade() -> Option<String> {
    let m = mpv();
    let (memc, ladder_next, has_shaders, base_interp, base_deband) = {
        let mut st = ST.lock().ok()?;
        let memc = std::mem::replace(&mut st.memc, false);
        let next = if st.base_shaders.is_some() && !memc { Some(if st.ladder.is_empty() { None } else { Some(st.ladder.remove(0)) }) } else { None };
        (memc, next, st.base_shaders.is_some(), st.base.contains_key("interpolation"), st.base.contains_key("deband"))
    };
    // 1. 補幀最吃效能，先關
    if memc && crate::vsynth::any_active() {
        let pixels = m.get_i64("width").unwrap_or(0) * m.get_i64("height").unwrap_or(0);
        MEMC_TOO_BIG.store(pixels, std::sync::atomic::Ordering::Relaxed);
        crate::vsynth::off_all();
        smooth();
        return Some(tr("sc.dg_memc"));
    }
    // 2. 放大著色器：改用輕量的，再不行就關掉
    if has_shaders && !crate::shaders::active().is_empty() {
        match ladder_next.flatten() {
            Some(i) if crate::shaders::preset_available(i) => {
                set_shaders(crate::shaders::PRESETS[i].1);
                return Some(tr("sc.dg_light"));
            }
            _ => {
                set_shaders(&[]);
                return Some(tr("sc.dg_upscale"));
            }
        }
    }
    // 3. 流暢播放（display-resample＋interpolation）
    if base_interp && m.get_bool("interpolation") {
        set_prop("interpolation", "no");
        set_prop("video-sync", "audio");
        return Some(tr("sc.dg_smooth"));
    }
    // 4. 去色帶
    if base_deband && m.get_bool("deband") {
        set_prop("deband", "no");
        return Some(tr("sc.dg_deband"));
    }
    None
}

/// 背景監看丟幀：連續兩個 4 秒區間丟幀超過 5%，就降一級特效並提示
fn start_monitor() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("scene-drop".into()).spawn(|| {
            use std::sync::atomic::Ordering::Relaxed;
            let (mut base, mut secs, mut bad) = (-1i64, 0u32, 0u32);
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let Some(m) = crate::app::try_mpv() else { continue };
                let busy = current() == Scene::Standard || m.get_bool("idle-active") || m.get_bool("pause") || m.get_bool("paused-for-cache") || m.get_bool("seeking");
                if busy || now_ms().saturating_sub(CHANGED_AT.load(Relaxed)) < 8000 {
                    (base, secs, bad) = (-1, 0, 0);
                    continue;
                }
                let drops = m.get_i64("frame-drop-count").unwrap_or(0) + m.get_i64("decoder-frame-drop-count").unwrap_or(0);
                if base < 0 {
                    (base, secs) = (drops, 0);
                    continue;
                }
                secs += 1;
                if secs < 4 {
                    continue;
                }
                let fps = m.get_f64("estimated-vf-fps").filter(|f| *f > 1.0).or_else(|| m.get_f64("container-fps")).unwrap_or(0.0);
                let speed = m.get_f64("speed").unwrap_or(1.0);
                let expected = fps * speed * secs as f64;
                let ratio = if expected > 1.0 { (drops - base).max(0) as f64 / expected } else { 0.0 };
                (base, secs) = (drops, 0);
                bad = if ratio > 0.05 { bad + 1 } else { 0 };
                if bad >= 2 {
                    bad = 0;
                    if let Some(what) = degrade() {
                        CHANGED_AT.store(now_ms(), Relaxed);
                        let pct = format!("{:.0}", ratio * 100.0);
                        m.cmd(&["show-text", &trf("sc.degraded", &[&pct, &what]), "5000"]);
                    }
                }
            }
        });
    });
}
