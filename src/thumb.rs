//! 內建縮圖：不需要 mpv.exe／ffmpeg.exe。
//!
//! - 「rsthumb」用戶端：掛在主播放核心上，實作 thumbfast／thumb_engine 相容協定，
//!   uosc 透過 `script-message-to rsthumb thumb <時間> <x> <y>` 要求縮圖、`clear` 清除，
//!   我們回報 `script-message rsthumb-info <json>`（寬、高、是否可用）。
//! - 縮圖產生器：另一個隱藏的 libmpv 實例（vo=null、無音訊、暫停），
//!   跳到指定時間後用 screenshot-raw 取得 BGRA 畫面，寫入暫存檔，再在主畫面 overlay-add。
//! - 琥珀影音控制列的進度條也共用同一套（request()／clear()）。

use crate::app::mpv;
use crate::mpv::{Event, Mpv, Node};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// uosc 的 thumbnail_provider 名稱（啟動時以 script-opts 指定）
pub const PROVIDER: &str = "rsthumb";
const OVERLAY_ID: i64 = 42;
/// 縮圖最大邊長（會再乘上 display-hidpi-scale）
const BOX: f64 = 240.0;
/// 太短的影片不產生縮圖（秒）
const MIN_DURATION: f64 = 10.0;

enum Req {
    Load { path: String, w: i64, h: i64 },
    Thumb { time: f64, x: i64, y: i64 },
    Clear,
    /// 主畫面換成網路影片、圖片或停止播放：把隱藏實例開著的檔案放掉
    Unload,
    Quit,
}

#[derive(Clone, Copy, Default)]
pub struct Info {
    pub w: i64,
    pub h: i64,
    pub disabled: bool,
}

static TX: OnceLock<Mutex<Sender<Req>>> = OnceLock::new();
static INFO: Mutex<Info> = Mutex::new(Info { w: 0, h: 0, disabled: true });

fn send(r: Req) {
    if let Some(tx) = TX.get() {
        if let Ok(tx) = tx.lock() {
            let _ = tx.send(r);
        }
    }
}

pub fn info() -> Info {
    INFO.lock().map(|g| *g).unwrap_or_default()
}

/// 在主畫面座標 (x, y) 顯示 time 秒的縮圖
pub fn request(time: f64, x: i64, y: i64) {
    if !info().disabled {
        send(Req::Thumb { time, x, y });
    }
}

pub fn clear() {
    send(Req::Clear);
}

/// 在主播放核心初始化後呼叫
pub fn start() {
    let (tx, rx) = channel::<Req>();
    let _ = TX.set(Mutex::new(tx));
    std::thread::spawn(move || worker(rx));
    if let Some(client) = mpv().create_client(PROVIDER) {
        std::thread::spawn(move || client_loop(client));
    }
}

// ───────────── rsthumb 用戶端（處理 uosc 的要求） ─────────────

#[derive(Default)]
struct Media {
    path: String,
    dw: i64,
    dh: i64,
    network: bool,
    image: bool,
    duration: f64,
    hidpi: f64,
}

fn compute(m: &Media) -> Info {
    let disabled = m.path.is_empty() || m.dw <= 0 || m.dh <= 0 || m.network || m.image || m.duration < MIN_DURATION;
    if disabled {
        return Info { w: 0, h: 0, disabled: true };
    }
    let b = BOX * if m.hidpi > 0.0 { m.hidpi } else { 1.0 };
    let s = (b / m.dw as f64).min(b / m.dh as f64);
    let even = |v: f64| ((v.round() as i64) / 2 * 2).max(2);
    Info { w: even(m.dw as f64 * s), h: even(m.dh as f64 * s), disabled: false }
}

fn client_loop(c: Mpv) {
    let props = [
        "path",
        "dwidth",
        "dheight",
        "demuxer-via-network",
        "duration",
        "current-tracks/video/image",
        "display-hidpi-scale",
    ];
    for (i, p) in props.iter().enumerate() {
        c.observe(i as u64 + 1, p);
    }
    let mut m = Media { hidpi: 1.0, ..Default::default() };
    let mut last = (String::new(), 0i64, 0i64, true);
    loop {
        match c.wait_event(-1.0) {
            Event::Shutdown => break,
            Event::Property(name, v) => {
                match name.as_str() {
                    "path" => m.path = v.as_str().unwrap_or("").to_string(),
                    "dwidth" => m.dw = v.as_i64().unwrap_or(0),
                    "dheight" => m.dh = v.as_i64().unwrap_or(0),
                    "demuxer-via-network" => m.network = v.as_bool().unwrap_or(false),
                    "duration" => m.duration = v.as_f64().unwrap_or(0.0),
                    "current-tracks/video/image" => m.image = v.as_bool().unwrap_or(false),
                    "display-hidpi-scale" => m.hidpi = v.as_f64().unwrap_or(1.0),
                    _ => {}
                }
                let inf = compute(&m);
                let key = (m.path.clone(), inf.w, inf.h, inf.disabled);
                if key != last {
                    if let Ok(mut g) = INFO.lock() {
                        *g = inf;
                    }
                    let json = format!(
                        "{{\"width\":{},\"height\":{},\"disabled\":{},\"available\":true,\"overlay_id\":{}}}",
                        inf.w, inf.h, inf.disabled, OVERLAY_ID
                    );
                    let _ = c.command(&["script-message", &format!("{PROVIDER}-info"), &json]);
                    if !inf.disabled {
                        send(Req::Load { path: m.path.clone(), w: inf.w, h: inf.h });
                    } else {
                        send(Req::Unload);
                    }
                    last = key;
                }
            }
            Event::ClientMessage(args) => match args.first().map(|s| s.as_str()) {
                Some("thumb") if args.len() >= 2 => {
                    let time = args[1].parse::<f64>().unwrap_or(-1.0);
                    let x = args.get(2).and_then(|s| s.parse::<f64>().ok());
                    let y = args.get(3).and_then(|s| s.parse::<f64>().ok());
                    if let (true, Some(x), Some(y)) = (time >= 0.0, x, y) {
                        request(time, x.round() as i64, y.round() as i64);
                    }
                }
                Some("clear") => clear(),
                _ => {}
            },
            _ => {}
        }
    }
    send(Req::Quit);
    c.destroy_client();
    crate::app::close_mark("縮圖用戶端結束");
}

// ───────────── 縮圖產生器（隱藏的 libmpv 實例） ─────────────

pub fn new_instance() -> Option<Mpv> {
    let m = Mpv::load().ok()?;
    for (k, v) in [
        ("config", "no"),
        ("terminal", "no"),
        ("msg-level", "all=no"),
        ("idle", "yes"),
        ("pause", "yes"),
        ("keep-open", "always"),
        ("vo", "null"),
        ("audio", "no"),
        ("sid", "no"),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("load-scripts", "no"),
        ("osc", "no"),
        ("ytdl", "no"),
        ("hwdec", "no"),
        ("hr-seek", "no"),
        ("vd-lavc-threads", "2"),
        ("cache", "no"),
        ("demuxer-readahead-secs", "0"),
        ("input-default-bindings", "no"),
        ("sws-scaler", "fast-bilinear"),
    ] {
        let _ = m.set_option(k, v);
    }
    m.initialize().ok()?;
    Some(m)
}

/// 媒體櫃用：從影片抓一格畫面（跳到大約 15% 的地方，片頭常常是黑的），回傳（寬, 高, BGRX 點陣, 影片長度）
pub fn grab_frame(m: &Mpv, path: &str) -> Option<(usize, usize, Vec<u32>, f64)> {
    m.command(&["loadfile", path, "replace"]).ok()?;
    if !wait_for(m, |e| matches!(e, Event::FileLoaded), Duration::from_secs(10)) {
        return None;
    }
    let dur = m.get_f64("duration").unwrap_or(0.0);
    let t = (dur * 0.15).clamp(0.5, 300.0);
    m.command(&["seek", &format!("{t:.3}"), "absolute+keyframes"]).ok()?;
    if !wait_for(m, |e| matches!(e, Event::PlaybackRestart), Duration::from_secs(5)) {
        return None;
    }
    let shot = m.command_ret(&["screenshot-raw", "video", "bgra"])?;
    let num = |k: &str| shot.get(k).and_then(|n| n.as_i64()).filter(|v| *v > 0).map(|v| v as usize);
    let (w, h, stride) = (num("w")?, num("h")?, num("stride")?);
    let Some(Node::Bytes(data)) = shot.get("data") else { return None };
    if stride < w * 4 || data.len() < stride * (h - 1) + w * 4 {
        return None;
    }
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &data[y * stride..y * stride + w * 4];
        px.extend(row.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], 0])));
    }
    let _ = m.command(&["stop"]);
    Some((w, h, px, dur))
}

/// 等待指定事件（逾時回傳 false）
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

fn worker(rx: Receiver<Req>) {
    let mut inst: Option<Mpv> = None;
    let mut ready = false;
    let mut flip = false;
    let tmp = std::env::temp_dir();
    let files = [
        tmp.join(format!("amber-thumb-{}-a.bgra", std::process::id())),
        tmp.join(format!("amber-thumb-{}-b.bgra", std::process::id())),
    ];
    'outer: while let Ok(first) = rx.recv() {
        // 合併排隊中的要求：Load／Clear 依序處理，Thumb 只取最新一個
        let mut queue = vec![first];
        while let Ok(r) = rx.try_recv() {
            queue.push(r);
        }
        let mut thumb: Option<(f64, i64, i64)> = None;
        for r in queue {
            match r {
                Req::Quit => break 'outer,
                Req::Clear => {
                    thumb = None;
                    let _ = mpv().command(&["overlay-remove", &OVERLAY_ID.to_string()]);
                }
                Req::Unload => {
                    thumb = None;
                    ready = false;
                    let _ = mpv().command(&["overlay-remove", &OVERLAY_ID.to_string()]);
                    // 不放掉的話，上一部影片的檔案會一直被佔用：不能改名、搬移，下載也蓋不過去
                    if let Some(m) = inst.as_ref() {
                        let _ = m.command(&["stop"]);
                    }
                }
                Req::Load { path, w, h } => {
                    if inst.is_none() {
                        inst = new_instance();
                    }
                    ready = false;
                    if let Some(m) = inst.as_ref() {
                        let _ = m.set_prop("vf", &format!("scale=w={w}:h={h}:flags=fast_bilinear"));
                        if m.command(&["loadfile", &path, "replace"]).is_ok() {
                            ready = wait_for(m, |e| matches!(e, Event::FileLoaded), Duration::from_secs(10));
                        }
                    }
                }
                Req::Thumb { time, x, y } => thumb = Some((time, x, y)),
            }
        }
        let (Some((time, x, y)), true, Some(m)) = (thumb, ready, inst.as_ref()) else { continue };
        if m.command(&["seek", &format!("{time:.3}"), "absolute+keyframes"]).is_err() {
            continue;
        }
        if !wait_for(m, |e| matches!(e, Event::PlaybackRestart), Duration::from_secs(3)) {
            continue;
        }
        let Some(shot) = m.command_ret(&["screenshot-raw", "video", "bgra"]) else { continue };
        let (Some(w), Some(h), Some(stride), Some(Node::Bytes(data))) =
            (shot.get("w").and_then(|n| n.as_i64()), shot.get("h").and_then(|n| n.as_i64()), shot.get("stride").and_then(|n| n.as_i64()), shot.get("data"))
        else {
            continue;
        };
        // 兩個檔案輪流寫，避免主畫面正在讀取時被覆寫
        flip = !flip;
        let file = &files[flip as usize];
        if std::fs::write(file, data).is_err() {
            continue;
        }
        let f = file.to_string_lossy().into_owned();
        let _ = mpv().command(&[
            "overlay-add",
            &OVERLAY_ID.to_string(),
            &x.to_string(),
            &y.to_string(),
            &f,
            "0",
            "bgra",
            &w.to_string(),
            &h.to_string(),
            &stride.to_string(),
        ]);
    }
    if let Some(m) = inst {
        let h = m.take_handle();
        m.destroy_handle(h);
    }
    for f in &files {
        let _ = std::fs::remove_file(f);
    }
}
