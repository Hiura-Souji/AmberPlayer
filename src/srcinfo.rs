//! 來源資訊列：懸浮控制列出現時，在畫面左下角（控制列上方）顯示一排小標籤：
//! 硬解／軟解、解析度、HDR 或 SDR、視訊編碼、幀率、音訊格式與聲道、碼率，線上影片再加下載速度。
//! 可以在偏好設定關閉。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

const OVERLAY: &str = "59";
static VISIBLE: AtomicBool = AtomicBool::new(false);
static BAR_PX: AtomicI32 = AtomicI32::new(0);
static LAST_TICK: AtomicU32 = AtomicU32::new(0);

pub fn enabled() -> bool {
    appcfg::ext_on("src_strip", true)
}

pub fn set_enabled(on: bool) {
    appcfg::set_ext("src_strip", if on { "yes" } else { "no" });
    if !on {
        hide();
    }
}

/// 解析度的俗稱
pub fn res_name(w: i64, h: i64) -> String {
    if w <= 0 || h <= 0 {
        return String::new();
    }
    // 寬螢幕電影上下有裁切，所以寬或高其中一邊夠就算
    let pick = |ww: i64, hh: i64| w >= ww || h >= hh;
    if pick(7600, 4300) {
        "8K".into()
    } else if pick(3800, 2100) {
        "4K".into()
    } else if pick(2500, 1400) {
        "1440p".into()
    } else if pick(1900, 1060) {
        "1080p".into()
    } else if pick(1260, 700) {
        "720p".into()
    } else {
        format!("{h}p")
    }
}

/// 視訊編碼的常見寫法
pub fn vcodec_name(c: &str) -> String {
    match c.to_ascii_lowercase().as_str() {
        "hevc" | "h265" => "HEVC".into(),
        "h264" | "avc" => "H.264".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "vp8" => "VP8".into(),
        "vvc" | "h266" => "VVC".into(),
        "mpeg2video" => "MPEG-2".into(),
        "mpeg4" => "MPEG-4".into(),
        "vc1" | "wmv3" => "VC-1".into(),
        "prores" => "ProRes".into(),
        "" => String::new(),
        other => other.to_ascii_uppercase(),
    }
}

/// 幀率：23.976、29.97 這類保留小數，整數的不帶小數
pub fn fps_text(fps: f64) -> String {
    if !(1.0..=1000.0).contains(&fps) {
        return String::new();
    }
    if (fps - fps.round()).abs() < 0.005 {
        format!("{:.0} fps", fps)
    } else {
        let s = format!("{:.3}", fps);
        format!("{} fps", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

/// 位元率（bps）寫成 Mbps／kbps
pub fn rate_text(bps: f64) -> String {
    if bps < 1000.0 {
        String::new()
    } else if bps >= 1_000_000.0 {
        format!("{:.1} Mbps", bps / 1_000_000.0)
    } else {
        format!("{:.0} kbps", bps / 1000.0)
    }
}

/// 下載速度（bytes/s）
pub fn speed_text(bytes: f64) -> String {
    if bytes < 1.0 {
        String::new()
    } else if bytes >= 1_048_576.0 {
        format!("{:.1} MB/s", bytes / 1_048_576.0)
    } else {
        format!("{:.0} KB/s", bytes / 1024.0)
    }
}

/// 要顯示的碼率（bps）。影片的碼率 mpv 要讀過兩個關鍵影格才算得出來，開播頭幾秒還沒有；
/// 這時先用「檔案大小 ÷ 長度」，連這個也沒有就先不顯示（只列聲音的碼率會讓人以為整部片只有這樣）
pub fn pick_rate(has_video: bool, video: Option<f64>, audio: Option<f64>, size: Option<f64>, duration: Option<f64>) -> f64 {
    let audio = audio.unwrap_or(0.0).max(0.0);
    if !has_video {
        return audio;
    }
    match video {
        Some(v) if v > 0.0 => v + audio,
        _ => match (size, duration) {
            (Some(s), Some(d)) if s > 0.0 && d > 1.0 => s * 8.0 / d,
            _ => 0.0,
        },
    }
}

/// 讀目前的來源資訊，排成一個個標籤
fn chips() -> Vec<String> {
    let m = mpv();
    let mut v = Vec::new();
    let info = crate::badge::read(m);
    if info.video {
        let hw = m.get_str("hwdec-current").unwrap_or_default();
        v.push(tr(if hw.is_empty() || hw == "no" { "si.sw" } else { "si.hw" }));
        let (w, h) = (m.get_i64("video-params/w").unwrap_or(0), m.get_i64("video-params/h").unwrap_or(0));
        v.push(res_name(w, h));
        v.push(crate::badge::video_short(&info));
        let vc = vcodec_name(&m.get_str("video-format").unwrap_or_default());
        let fps = fps_text(m.get_f64("container-fps").unwrap_or(0.0));
        v.push([vc, fps].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "));
    }
    if let Some(a) = crate::badge::audio_label(&info, true) {
        v.push(a);
    }
    let rate = pick_rate(info.video, m.get_f64("video-bitrate"), m.get_f64("audio-bitrate"), m.get_f64("file-size"), m.get_f64("duration"));
    let r = rate_text(rate);
    if !r.is_empty() {
        v.push(trf("si.rate", &[&r]));
    }
    if m.get_bool("demuxer-via-network") {
        let s = speed_text(m.get_f64("cache-speed").unwrap_or(0.0));
        if !s.is_empty() {
            v.push(trf("si.net", &[&s]));
        }
    }
    v.retain(|s| !s.is_empty());
    v
}

fn esc(s: &str) -> String {
    s.replace('\\', "＼").replace('{', "｛").replace('}', "｝")
}

#[cfg(test)]
use crate::badge::text_width;

/// 畫成 ASS（字寬用估的；測試用）
#[cfg(test)]
pub fn render(chips: &[String], fs: f64, bottom: f64) -> String {
    render_with(chips, fs, bottom, "", &|t, fs| text_width(t, fs))
}

/// 畫成 ASS：左下角一排深色小框。fs＝字級、bottom＝離畫面底部多高（720 高的座標系）；
/// face＝字型（空的＝用 OSD 字型）、width(文字, 字級)＝這段文字有多寬
pub fn render_with(chips: &[String], fs: f64, bottom: f64, face: &str, width: &dyn Fn(&str, f64) -> f64) -> String {
    let h = (fs * 1.55).round();
    let pad = (fs * 0.55).round();
    let gap = (fs * 0.4).round();
    let y = (720.0 - bottom - h).round();
    let fnt = if face.is_empty() { String::new() } else { format!("\\fn{}", esc(face)) };
    let mut x = 20.0_f64;
    let mut out = Vec::new();
    for c in chips {
        let w = (width(c, fs) + pad * 2.0).ceil();
        out.push(format!("{{\\an7\\pos({x},{y})\\bord1\\shad0\\1c&H1A1614&\\1a&H50&\\3c&H8C8C8C&\\3a&H70&\\p1}}m 0 0 l {w} 0 {w} {h} 0 {h}{{\\p0}}"));
        out.push(format!("{{\\an4\\pos({tx},{ty})\\bord0\\shad0{fnt}\\b0\\fs{fs}\\1c&HEEEEEE&}}{}", esc(c), tx = x + pad, ty = y + h / 2.0));
        x += w + gap;
    }
    out.join("\n")
}

fn draw() {
    let m = mpv();
    if m.get_bool("idle-active") {
        hide_overlay();
        return;
    }
    let list = chips();
    if list.is_empty() {
        hide_overlay();
        return;
    }
    let oh = m.get_f64("osd-height").unwrap_or(720.0).max(1.0);
    // 實際大約 13～14 像素高的字（依視窗縮放），換算成 720 高的座標；太小的視窗不要小到看不見
    let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(crate::app::hmain()) }.max(96) as f64;
    let fs = (13.5 * dpi / 96.0 * 720.0 / oh).clamp(11.0, 30.0).round();
    let bottom = BAR_PX.load(Ordering::Relaxed) as f64 * 720.0 / oh + 10.0;
    let face = crate::util::overlay_face();
    let data = render_with(&list, fs, bottom, &face, &|t, fs| crate::badge::measure(&face, t, fs, false));
    m.cmd(&["osd-overlay", OVERLAY, "ass-events", &data, "0", "720", "25", "no", "no"]);
}

fn hide_overlay() {
    mpv().cmd(&["osd-overlay", OVERLAY, "none", ""]);
}

pub fn hide() {
    if VISIBLE.swap(false, Ordering::AcqRel) {
        hide_overlay();
    }
}

/// 這一排小框的上緣比懸浮控制列的高度再高出多少像素（沒開＝0）。主控台的輸入列要讓到它上面
pub fn rise(video_h: i32, dpi: u32) -> i32 {
    if !enabled() {
        return 0;
    }
    // 和 draw() 一樣的算法：離控制列 10（720 高的座標）、框高＝字級 13.5 的 1.55 倍
    (10.0 * video_h.max(1) as f64 / 720.0 + 13.5 * 1.55 * dpi.max(96) as f64 / 96.0).ceil() as i32
}

/// 懸浮控制列出現／收起時呼叫；bar_px＝控制列高度（像素）
pub fn set_visible(on: bool, bar_px: i32) {
    if !on || !enabled() {
        hide();
        return;
    }
    BAR_PX.store(bar_px, Ordering::Relaxed);
    if !VISIBLE.swap(true, Ordering::AcqRel) {
        LAST_TICK.store(now(), Ordering::Relaxed);
        draw();
    }
}

fn now() -> u32 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }
}

/// 顯示期間每秒更新一次（碼率、下載速度會變）
pub fn tick() {
    if !VISIBLE.load(Ordering::Relaxed) {
        return;
    }
    let t = now();
    if t.wrapping_sub(LAST_TICK.load(Ordering::Relaxed)) >= 1000 {
        LAST_TICK.store(t, Ordering::Relaxed);
        draw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolution_names() {
        assert_eq!(res_name(3840, 2160), "4K");
        // 寬螢幕電影：3840×1600 也算 4K
        assert_eq!(res_name(3840, 1600), "4K");
        assert_eq!(res_name(1920, 1080), "1080p");
        assert_eq!(res_name(1920, 800), "1080p");
        assert_eq!(res_name(1440, 1080), "1080p");
        assert_eq!(res_name(2560, 1440), "1440p");
        assert_eq!(res_name(1280, 720), "720p");
        assert_eq!(res_name(720, 480), "480p");
        assert_eq!(res_name(7680, 4320), "8K");
        assert_eq!(res_name(0, 0), "");
    }

    #[test]
    fn codec_names() {
        assert_eq!(vcodec_name("hevc"), "HEVC");
        assert_eq!(vcodec_name("h264"), "H.264");
        assert_eq!(vcodec_name("av1"), "AV1");
        assert_eq!(vcodec_name("mpeg2video"), "MPEG-2");
        assert_eq!(vcodec_name("theora"), "THEORA");
        assert_eq!(vcodec_name(""), "");
    }

    #[test]
    fn frame_rates() {
        assert_eq!(fps_text(23.976), "23.976 fps");
        assert_eq!(fps_text(24.0), "24 fps");
        assert_eq!(fps_text(29.97), "29.97 fps");
        assert_eq!(fps_text(59.94), "59.94 fps");
        assert_eq!(fps_text(60.0), "60 fps");
        assert_eq!(fps_text(0.0), "");
    }

    #[test]
    fn rates_and_speeds() {
        assert_eq!(rate_text(3_500_000.0), "3.5 Mbps");
        assert_eq!(rate_text(256_000.0), "256 kbps");
        assert_eq!(rate_text(0.0), "");
        assert_eq!(speed_text(11.7 * 1_048_576.0), "11.7 MB/s");
        assert_eq!(speed_text(300.0 * 1024.0), "300 KB/s");
        assert_eq!(speed_text(0.0), "");
    }

    /// 手動檢查用：把範例標籤的 ASS 寫到檔案（cargo test -- --ignored dump_strip）
    #[test]
    #[ignore]
    fn dump_strip() {
        let list: Vec<String> = ["硬解", "4K", "DV P7", "HEVC 23.976 fps", "Dolby Atmos · TrueHD 7.1", "碼率 34.4 Mbps", "網速 11.7 MB/s"].iter().map(|s| s.to_string()).collect();
        std::fs::write("strip_events.txt", render(&list, 14.0, 60.0)).unwrap();
    }

    #[test]
    fn rate_waits_for_the_video_bitrate() {
        // 影片碼率算出來了：影片＋聲音
        assert_eq!(pick_rate(true, Some(6_800_000.0), Some(448_000.0), Some(22e6), Some(24.0)), 7_248_000.0);
        // 還沒算出來：用檔案大小 ÷ 長度，不要只列聲音的 448 kbps
        let r = pick_rate(true, None, Some(448_000.0), Some(22_120_177.0), Some(24.0));
        assert!((r - 7_373_392.0).abs() < 1.0, "{r}");
        assert_eq!(rate_text(r), "7.4 Mbps");
        // 串流不知道大小：先不顯示
        assert_eq!(pick_rate(true, None, Some(128_000.0), None, Some(600.0)), 0.0);
        assert_eq!(pick_rate(true, Some(0.0), Some(128_000.0), None, None), 0.0);
        // 純音樂：就是聲音的碼率
        assert_eq!(pick_rate(false, None, Some(320_000.0), Some(8e6), Some(200.0)), 320_000.0);
        assert_eq!(pick_rate(false, None, None, None, None), 0.0);
    }

    #[test]
    fn measured_width_and_font_are_used() {
        // 指定字型時每一行文字都帶 \\fn，底框寬度用傳進來的量法
        let s = render_with(&["HDR10".to_string()], 14.0, 60.0, "Segoe UI", &|_, _| 100.0);
        assert!(s.contains("\\fnSegoe UI\\b0"), "{s}");
        // 內距 8×2＋文字 100
        assert!(s.contains("m 0 0 l 116 0 116 22 0 22"), "{s}");
        // 沒指定字型就不加（沿用 OSD 字型）
        assert!(!render(&["HDR10".to_string()], 14.0, 60.0).contains("\\fn"));
    }

    #[test]
    fn chips_go_left_to_right_without_overlap() {
        let s = render(&["4K".to_string(), "HEVC 23.976 fps".to_string(), "a{b}".to_string()], 14.0, 60.0);
        assert_eq!(s.lines().count(), 6);
        assert!(!s.contains("a{b}"));
        // 取出每個框的 x 和寬度，後一個要在前一個的右邊
        let mut last_right = 0.0;
        for l in s.lines().step_by(2) {
            let x: f64 = l.split("\\pos(").nth(1).unwrap().split(',').next().unwrap().parse().unwrap();
            let w: f64 = l.split("m 0 0 l ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
            assert!(x >= last_right, "{l}");
            last_right = x + w;
        }
    }
}
