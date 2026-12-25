//! 截圖到剪貼簿、連拍、縮圖一覽（contact sheet）、A-B 片段匯出 GIF／MP4。
//! 受保護的串流（動畫瘋）不提供片段匯出。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::mpv::{Event, Mpv, Node};
use crate::util::*;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateBitmapFromHBITMAP, GdipDisposeImage, GdipSaveImageToFile, GpBitmap, GpImage};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;

fn osd(s: &str) {
    mpv().cmd(&["show-text", s, "3000"]);
}

/// 取一張 BGRA 畫面：（寬, 高, 每列位元組, 資料）
fn grab(m: &Mpv, what: &str) -> Option<(usize, usize, usize, Vec<u8>)> {
    let shot = m.command_ret(&["screenshot-raw", what, "bgra"])?;
    let (Some(w), Some(h), Some(stride), Some(Node::Bytes(data))) =
        (shot.get("w").and_then(|n| n.as_i64()), shot.get("h").and_then(|n| n.as_i64()), shot.get("stride").and_then(|n| n.as_i64()), shot.get("data"))
    else {
        return None;
    };
    Some((w as usize, h as usize, stride as usize, data.clone()))
}

// ───────────── 截圖到剪貼簿 ─────────────

pub fn shot_to_clipboard() {
    let m = mpv();
    if m.get_bool("idle-active") {
        return;
    }
    let what = if m.get_bool("sub-visibility") { "subtitles" } else { "video" };
    let Some((w, h, stride, data)) = grab(m, what) else {
        osd(&tr("md.shot_fail"));
        return;
    };
    // CF_DIB：BITMAPINFOHEADER＋由下往上的 32 位元像素
    let row = w * 4;
    let mut buf = Vec::with_capacity(40 + row * h);
    let hdr = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: w as i32,
        biHeight: h as i32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: (row * h) as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    buf.extend_from_slice(unsafe { std::slice::from_raw_parts(&hdr as *const _ as *const u8, 40) });
    for y in (0..h).rev() {
        let start = y * stride;
        let line = &data[start..(start + row).min(data.len())];
        buf.extend(line.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255]));
    }
    unsafe {
        if OpenClipboard(hmain()) == 0 {
            osd(&tr("md.shot_fail"));
            return;
        }
        EmptyClipboard();
        let hg = GlobalAlloc(GMEM_MOVEABLE, buf.len());
        if !hg.is_null() {
            let p = GlobalLock(hg) as *mut u8;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(buf.as_ptr(), p, buf.len());
                GlobalUnlock(hg);
                // CF_DIB = 8
                SetClipboardData(8, hg as HANDLE);
            }
        }
        CloseClipboard();
    }
    osd(&trf("md.shot_clip", &[&format!("{w}×{h}")]));
}

// ───────────── 連拍 ─────────────

static BURST: AtomicBool = AtomicBool::new(false);

/// 每 0.5 秒存一張，共 n 張（播放中依時間；暫停時逐格）
pub fn burst(n: u32) {
    if mpv().get_bool("idle-active") || BURST.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let m = mpv();
        let paused = m.get_bool("pause");
        for i in 0..n {
            let _ = m.command(&["screenshot"]);
            m.cmd(&["show-text", &trf("md.burst_n", &[&(i + 1).to_string(), &n.to_string()]), "800"]);
            if paused {
                let _ = m.command(&["frame-step"]);
                std::thread::sleep(Duration::from_millis(150));
            } else {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
        let dir = m.command_ret(&["expand-path", &m.get_str("screenshot-directory").unwrap_or_default()]).and_then(|n| n.as_str().map(|s| s.to_string())).unwrap_or_default();
        m.cmd(&["show-text", &trf("md.burst_done", &[&n.to_string(), &dir]), "4000"]);
        BURST.store(false, Ordering::Release);
    });
}

// ───────────── 縮圖一覽 ─────────────

static SHEET: AtomicBool = AtomicBool::new(false);

/// 截圖存檔：影片的原始解析度，不受視窗大小影響。subs＝連字幕一起
pub fn shot(subs: bool) {
    let m = mpv();
    if m.get_bool("idle-active") || m.get_str("vid").is_none_or(|v| v == "no") {
        crate::music::toast_idle(&tr("shot.none"), 2500);
        osd(&tr("shot.none"));
        return;
    }
    // 存 PNG 要一點時間，放背景做，介面不會頓
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(shot_dir());
        let r = mpv().command_ret(&["screenshot", if subs { "subtitles" } else { "video" }]);
        match r.as_ref().and_then(|n| n.get("filename")).and_then(|n| n.as_str()) {
            Some(f) => osd(&trf("shot.saved", &[f.rsplit(['/', '\\']).next().unwrap_or(f)])),
            None => osd(&tr("shot.fail")),
        }
    });
}

pub fn open_shot_dir() {
    let d = shot_dir().replace('/', "\\");
    let _ = std::fs::create_dir_all(&d);
    crate::util::shell_open(&d, None);
}

pub fn shot_dir() -> String {
    let m = mpv();
    let raw = m.get_str("screenshot-directory").unwrap_or_default();
    let d = if raw.is_empty() { String::new() } else { m.command_ret(&["expand-path", &raw]).and_then(|n| n.as_str().map(|s| s.to_string())).unwrap_or_default() };
    if d.is_empty() {
        config_dir().join("screenshots").to_string_lossy().into_owned()
    } else {
        d
    }
}

fn safe_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    n.chars().take(80).collect()
}

/// 依影片產生 cols×rows 的縮圖一覽，存成 JPG
pub fn contact_sheet(cols: usize, rows: usize) {
    let m = mpv();
    if m.get_bool("idle-active") || SHEET.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(path) = m.get_str("path") else {
        SHEET.store(false, Ordering::Release);
        return;
    };
    let title = m.get_str("media-title").unwrap_or_default();
    let size = m.get_f64("file-size").unwrap_or(0.0);
    let out = std::path::Path::new(&shot_dir()).join(format!("{}_sheet.jpg", safe_name(&title)));
    osd(&tr("md.sheet_busy"));
    std::thread::spawn(move || {
        let r = make_sheet(&path, &title, size, cols, rows, &out);
        match r {
            Ok(()) => {
                mpv().cmd(&["show-text", &trf("md.sheet_done", &[&out.display().to_string()]), "5000"]);
                shell_open(&out.to_string_lossy(), None);
            }
            Err(e) => mpv().cmd(&["show-text", &trf("md.sheet_fail", &[&e]), "5000"]),
        }
        SHEET.store(false, Ordering::Release);
    });
}

fn wait_for(m: &Mpv, want: fn(&Event) -> bool, timeout: Duration) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        let ev = m.wait_event(0.1);
        if want(&ev) {
            return true;
        }
        if matches!(ev, Event::Shutdown) {
            return false;
        }
    }
    false
}

fn make_sheet(path: &str, title: &str, size: f64, cols: usize, rows: usize, out: &std::path::Path) -> Result<(), String> {
    const TW: usize = 384;
    let m = crate::thumb::new_instance().ok_or("libmpv")?;
    let _ = m.set_prop("vf", &format!("scale=w={TW}:h=-2"));
    m.command(&["loadfile", path, "replace"])?;
    if !wait_for(&m, |e| matches!(e, Event::FileLoaded), Duration::from_secs(20)) {
        return Err("load".into());
    }
    let dur = m.get_f64("duration").unwrap_or(0.0);
    let (vw, vh) = (m.get_i64("width").unwrap_or(0), m.get_i64("height").unwrap_or(0));
    let codec = m.get_str("video-format").unwrap_or_default();
    if dur <= 0.0 {
        return Err("duration".into());
    }
    let n = cols * rows;
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let t = dur * (i as f64 + 0.5) / n as f64;
        if m.command(&["seek", &format!("{t:.3}"), "absolute+exact"]).is_err() {
            continue;
        }
        wait_for(&m, |e| matches!(e, Event::PlaybackRestart), Duration::from_secs(5));
        if let Some(f) = grab(&m, "video") {
            frames.push((m.get_f64("time-pos").unwrap_or(t), f));
        }
        mpv().cmd(&["show-text", &trf("md.sheet_n", &[&(i + 1).to_string(), &n.to_string()]), "1000"]);
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    if frames.is_empty() {
        return Err("no frames".into());
    }
    let th = frames[0].1 .1;
    let gap = 6usize;
    let head = 96usize;
    let (cw, ch) = (gap + cols * (TW + gap), head + rows * (th + gap));
    unsafe { compose_and_save(&frames, title, size, dur, vw, vh, &codec, cols, TW, th, gap, head, cw, ch, out) }
}

/// 一張擷取畫面：（寬, 高, 每列位元組數, BGRA 資料）
type Frame = (usize, usize, usize, Vec<u8>);

#[allow(clippy::too_many_arguments)]
unsafe fn compose_and_save(
    frames: &[(f64, Frame)],
    title: &str,
    size: f64,
    dur: f64,
    vw: i64,
    vh: i64,
    codec: &str,
    cols: usize,
    tw: usize,
    th: usize,
    gap: usize,
    head: usize,
    cw: usize,
    ch: usize,
    out: &std::path::Path,
) -> Result<(), String> {
    let mut bi: BITMAPINFO = std::mem::zeroed();
    bi.bmiHeader.biSize = 40;
    bi.bmiHeader.biWidth = cw as i32;
    bi.bmiHeader.biHeight = -(ch as i32);
    bi.bmiHeader.biPlanes = 1;
    bi.bmiHeader.biBitCount = 32;
    let dc = CreateCompatibleDC(null_mut());
    let mut bits: *mut core::ffi::c_void = null_mut();
    let bmp = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bmp.is_null() || bits.is_null() {
        DeleteDC(dc);
        return Err("bitmap".into());
    }
    let old = SelectObject(dc, bmp as _);
    let px = std::slice::from_raw_parts_mut(bits as *mut u8, cw * ch * 4);
    // 背景
    for p in px.chunks_exact_mut(4) {
        p.copy_from_slice(&[0x1c, 0x1a, 0x18, 255]);
    }
    for (i, (_, (w, h, stride, data))) in frames.iter().enumerate() {
        let (cx, cy) = (gap + (i % cols) * (tw + gap), head + (i / cols) * (th + gap));
        for y in 0..(*h).min(th) {
            for x in 0..(*w).min(tw) {
                let s = y * stride + x * 4;
                let d = ((cy + y) * cw + cx + x) * 4;
                if s + 3 < data.len() && d + 3 < px.len() {
                    px[d..d + 3].copy_from_slice(&data[s..s + 3]);
                    px[d + 3] = 255;
                }
            }
        }
    }
    GdiFlush();
    SetBkMode(dc, TRANSPARENT as _);
    let big = make_font(22, 96, "Microsoft JhengHei UI");
    let small = make_font(14, 96, "Microsoft JhengHei UI");
    let text = |s: &str, r: RECT, c: u32, f: HFONT, fmt: u32| {
        SelectObject(dc, f as _);
        SetTextColor(dc, c);
        let t: Vec<u16> = s.encode_utf16().collect();
        let mut rc = r;
        if !t.is_empty() {
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, fmt | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
        }
    };
    text(title, rect(12, 10, cw as i32 - 12, 44), 0xFFFFFF, big, DT_LEFT);
    let info = format!("{}    {}    {}×{}    {}    Amber Player", fmt_time(dur), if size > 0.0 { format!("{:.1} MiB", size / 1048576.0) } else { String::new() }, vw, vh, codec);
    text(&info, rect(12, 50, cw as i32 - 12, 80), 0xC8C8C8, small, DT_LEFT);
    for (i, (t, _)) in frames.iter().enumerate() {
        let (cx, cy) = ((gap + (i % cols) * (tw + gap)) as i32, (head + (i / cols) * (th + gap)) as i32);
        let r = rect(cx, cy + th as i32 - 26, cx + tw as i32 - 8, cy + th as i32 - 4);
        let mut sh = r;
        sh.left += 1;
        sh.top += 1;
        sh.right += 1;
        sh.bottom += 1;
        text(&fmt_time(*t), sh, 0x000000, small, DT_RIGHT);
        text(&fmt_time(*t), r, 0xFFFFFF, small, DT_RIGHT);
    }
    SelectObject(dc, old);
    DeleteObject(big as _);
    DeleteObject(small as _);
    let r = save_hbitmap(bmp, out, true);
    DeleteObject(bmp as _);
    DeleteDC(dc);
    r
}

/// 用 GDI+ 把 HBITMAP 存成 JPG（jpg=false 時存 PNG）
unsafe fn save_hbitmap(bmp: HBITMAP, out: &std::path::Path, jpg: bool) -> Result<(), String> {
    if !crate::gfx::startup() {
        return Err("GDI+".into());
    }
    if let Some(p) = out.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    let mut img: *mut GpBitmap = null_mut();
    if GdipCreateBitmapFromHBITMAP(bmp, null_mut(), &mut img) != 0 || img.is_null() {
        return Err("GdipCreateBitmapFromHBITMAP".into());
    }
    let clsid = windows_sys::core::GUID::from_u128(if jpg { 0x557cf401_1a04_11d3_9a73_0000f81ef32e } else { 0x557cf406_1a04_11d3_9a73_0000f81ef32e });
    let st = GdipSaveImageToFile(img as *mut GpImage, w(&out.to_string_lossy()).as_ptr(), &clsid, std::ptr::null());
    GdipDisposeImage(img as *mut GpImage);
    if st != 0 {
        return Err(format!("GdipSaveImageToFile {st}"));
    }
    Ok(())
}

// ───────────── A-B 片段匯出 ─────────────

static EXPORT: AtomicBool = AtomicBool::new(false);

/// 目前的串流是否受保護（不可匯出）
pub fn protected() -> bool {
    let p = mpv().get_str("path").unwrap_or_default();
    crate::bahamut::active() || p.contains("gamer.com.tw") || p.contains("bahamut")
}

pub fn ab_range() -> Option<(f64, f64)> {
    let m = mpv();
    let a = m.get_str("ab-loop-a").and_then(|v| v.parse::<f64>().ok())?;
    let b = m.get_str("ab-loop-b").and_then(|v| v.parse::<f64>().ok())?;
    if b > a {
        Some((a, b))
    } else {
        None
    }
}

/// kind：0＝MP4（H.264＋AAC）、1＝GIF、2＝MP3（只有聲音）
pub fn export_clip(kind: u8) {
    let m = mpv();
    if m.get_bool("idle-active") {
        return;
    }
    if protected() {
        osd(&tr("md.clip_protected"));
        return;
    }
    let Some((a, b)) = ab_range() else {
        osd(&tr("md.clip_need_ab"));
        return;
    };
    if EXPORT.load(Ordering::Acquire) {
        osd(&tr("md.clip_busy"));
        return;
    }
    let Some(path) = m.get_str("path") else { return };
    let title = m.get_str("media-title").unwrap_or_default();
    let ext = match kind {
        1 => "gif",
        2 => "mp3",
        _ => "mp4",
    };
    let def = format!("{}_{}-{}.{ext}", safe_name(&title), fmt_time(a).replace(':', "."), fmt_time(b).replace(':', "."));
    let filter = match kind {
        1 => ["GIF\0", "*.gif\0"],
        2 => ["MP3\0", "*.mp3\0"],
        _ => ["MP4\0", "*.mp4\0"],
    };
    let Some(out) = save_dialog(hmain(), &filter, &def, ext) else { return };
    // 字幕：顯示中的字幕一起燒進畫面
    let sub_vis = m.get_bool("sub-visibility") && kind != 2;
    let tracks = m.get_node("track-list").unwrap_or_default();
    let mut sub_file = None;
    let mut sid = "no".to_string();
    if sub_vis {
        for t in tracks.as_array() {
            if t.get("type").and_then(|n| n.as_str()) == Some("sub") && t.get("selected").and_then(|n| n.as_bool()) == Some(true) {
                if t.get("external").and_then(|n| n.as_bool()) == Some(true) {
                    sub_file = t.get("external-filename").and_then(|n| n.as_str()).map(|s| s.to_string());
                    sid = "auto".into();
                } else {
                    sid = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0).to_string();
                }
                break;
            }
        }
    }
    let aid = m.get_i64("current-tracks/audio/id").map(|v| v.to_string()).unwrap_or_else(|| "auto".into());
    EXPORT.store(true, Ordering::Release);
    osd(&tr("md.clip_busy"));
    std::thread::spawn(move || {
        let r = encode(&path, &out, a, b, kind, &sid, sub_file.as_deref(), &aid);
        match r {
            Ok(()) => mpv().cmd(&["show-text", &trf("md.clip_done", &[&out]), "5000"]),
            Err(e) => mpv().cmd(&["show-text", &trf("md.clip_fail", &[&e]), "6000"]),
        }
        EXPORT.store(false, Ordering::Release);
    });
}

#[allow(clippy::too_many_arguments)]
fn encode(path: &str, out: &str, a: f64, b: f64, kind: u8, sid: &str, sub_file: Option<&str>, aid: &str) -> Result<(), String> {
    let gif = kind == 1;
    // 先輸出到同資料夾的暫存檔（保留副檔名），完整成功才取代目標；
    // 失敗時原本同名的舊檔不受影響，暫存檔也會刪掉
    struct Part(std::path::PathBuf, bool);
    impl Drop for Part {
        fn drop(&mut self) {
            if !self.1 {
                if let Err(e) = std::fs::remove_file(&self.0) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        crate::util::diag_note(&format!("匯出暫存檔清除失敗 {}：{e}", self.0.display()));
                    }
                }
            }
        }
    }
    let target = std::path::Path::new(out);
    let ext = target.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    let stem = target.file_stem().map(|e| e.to_string_lossy().to_string()).unwrap_or_default();
    // 暫存檔用 create_new 獨占建立（撞名就換下一個序號），只會清掉這次自己建立的檔案
    let mut part = {
        let mut made = None;
        for n in 0..1000u32 {
            let p = target.with_file_name(format!("{stem}.part-{}-{n}.{ext}", std::process::id()));
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
                Ok(_) => {
                    made = Some(p);
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("{}: {e}", tr("md.clip_save_fail"))),
            }
        }
        Part(made.ok_or_else(|| tr("md.clip_empty"))?, false)
    };
    let tmp = part.0.to_string_lossy().to_string();
    let out_final = out;
    let out = tmp.as_str();
    // 播放核心在 part 之後建立：提前 return 時先關核心（釋放檔案）再刪暫存檔
    let m = Mpv::load()?;
    let start = format!("{a:.3}");
    let end = format!("{b:.3}");
    let mut opts: Vec<(&str, String)> = vec![
        ("config", "no".into()),
        ("load-scripts", "no".into()),
        ("terminal", "no".into()),
        ("o", out.into()),
        ("start", start),
        ("end", end),
        ("sid", sid.into()),
        ("hr-seek", "yes".into()),
    ];
    if let Some(f) = sub_file {
        opts.push(("sub-files", f.into()));
    }
    if kind == 2 {
        opts.push(("of", "mp3".into()));
        opts.push(("oac", "libmp3lame".into()));
        opts.push(("oacopts", "b=320k".into()));
        opts.push(("vid", "no".into()));
        opts.push(("aid", aid.into()));
    } else if gif {
        opts.push(("of", "gif".into()));
        opts.push(("ovc", "gif".into()));
        opts.push(("audio", "no".into()));
        opts.push(("vf", "lavfi=[fps=15,scale=480:-2:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4]".into()));
    } else {
        opts.push(("of", "mp4".into()));
        opts.push(("ovc", "libx264".into()));
        opts.push(("ovcopts", "preset=veryfast,crf=20,profile=high".into()));
        opts.push(("oac", "aac".into()));
        opts.push(("oacopts", "b=192k".into()));
        opts.push(("aid", aid.into()));
        opts.push(("vf", "format=yuv420p".into()));
    }
    for (k, v) in &opts {
        m.set_option(k, v).map_err(|e| format!("{k}: {e}"))?;
    }
    m.initialize()?;
    m.command(&["loadfile", path])?;
    let t0 = Instant::now();
    let mut last = Instant::now();
    // 正常播到結尾（end-file 原因 0）才算成功；出錯、被中斷或超過時限都算失敗
    let mut ok = false;
    loop {
        match m.wait_event(0.5) {
            Event::EndFile => {
                ok = m.last_end_file().0 == 0;
                break;
            }
            Event::Shutdown => break,
            _ => {}
        }
        if last.elapsed() > Duration::from_millis(700) {
            last = Instant::now();
            let t = m.get_f64("time-pos").unwrap_or(a);
            let pct = ((t - a) / (b - a) * 100.0).clamp(0.0, 100.0);
            mpv().cmd(&["show-text", &trf("md.clip_progress", &[&format!("{pct:.0}")]), "1000"]);
        }
        if t0.elapsed().as_secs() > 3600 {
            break;
        }
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    match std::fs::metadata(out) {
        Ok(md) if ok && md.len() > 0 => {
            std::fs::rename(out, out_final).map_err(|e| format!("{}: {e}", tr("md.clip_save_fail")))?;
            part.1 = true;
            Ok(())
        }
        _ => {
            let (r, e) = m.last_end_file();
            crate::util::diag_note(&format!("匯出失敗：end-file 原因 {r}、錯誤 {e}"));
            Err(tr("md.clip_empty"))
        }
    }
}
