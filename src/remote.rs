//! 內建 HTTP 伺服器：手機網頁遙控器，以及投放到電視（DLNA）時提供本機檔案串流。
//! 遙控器網址帶隨機金鑰；投放的檔案用每次不同的隨機路徑，只開放目前投放的那一個檔案。

use crate::app::{hmain, mpv};
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::upnp::{self, Server};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_RENDERERS: u32 = WM_APP + 91;

static RUNNING: AtomicBool = AtomicBool::new(false);
static PORT: AtomicU16 = AtomicU16::new(0);
/// （隨機路徑, 本機檔案）
static SHARED: Mutex<Option<(String, String)>> = Mutex::new(None);
static RENDERERS: Mutex<Vec<Server>> = Mutex::new(Vec::new());
static CURRENT: Mutex<Option<Server>> = Mutex::new(None);

fn osd(s: &str) {
    mpv().cmd(&["show-text", s, "4000"]);
}

fn rand_hex(n: usize) -> String {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) ^ (std::process::id() as u64) << 32;
    let mut s = String::new();
    while s.len() < n {
        // xorshift
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.push_str(&format!("{:x}", x & 0xffff));
    }
    s.truncate(n);
    s
}

pub fn token() -> String {
    let t = appcfg::ext("remote_token", "");
    if t.len() >= 8 {
        return t;
    }
    let t = rand_hex(10);
    appcfg::set_ext("remote_token", &t);
    t
}

/// 這台電腦在區網的 IP
pub fn lan_ip() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.168.1.1:9")?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "127.0.0.1".into())
}

/// 同時處理的連線上限（投放影片時電視會開好幾條連線，留足空間）
const MAX_CONNS: usize = 32;
static CONNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 佔用一個連線名額；不論正常結束、出錯或 panic，離開範圍都會歸還
struct ConnSlot;

impl ConnSlot {
    fn take() -> ConnSlot {
        CONNS.fetch_add(1, Ordering::AcqRel);
        ConnSlot
    }
}

impl Drop for ConnSlot {
    fn drop(&mut self) {
        CONNS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// 啟動伺服器（已啟動就不重複）
pub fn start() -> Result<u16, String> {
    // 同時只有一個 start() 在跑，避免並行啟動建出兩個 listener
    static START: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = START.lock().unwrap_or_else(|e| e.into_inner());
    if RUNNING.load(Ordering::Acquire) {
        return Ok(PORT.load(Ordering::Relaxed));
    }
    let want: u16 = appcfg::ext("remote_port", "8765").parse().unwrap_or(8765);
    let l = TcpListener::bind(("0.0.0.0", want)).or_else(|_| TcpListener::bind(("0.0.0.0", 0))).map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    PORT.store(port, Ordering::Relaxed);
    RUNNING.store(true, Ordering::Release);
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            // 同時處理的連線有上限（慢速或不讀回應的客戶端不會無限累積執行緒）
            if CONNS.load(Ordering::Acquire) >= MAX_CONNS {
                drop(s);
                continue;
            }
            let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(60)));
            let slot = ConnSlot::take();
            // 執行緒建立失敗時 slot 跟著閉包一起丟掉，名額會自動歸還
            let _ = std::thread::Builder::new().spawn(move || {
                let _slot = slot;
                let _ = handle(s);
            });
        }
    });
    Ok(port)
}

pub fn remote_on() -> bool {
    appcfg::ext_on("remote", false)
}

pub fn url() -> String {
    format!("http://{}:{}/?k={}", lan_ip(), PORT.load(Ordering::Relaxed), token())
}

/// 啟動時：有開遙控器就啟動伺服器
pub fn init() {
    if remote_on() {
        let _ = start();
    }
}

pub fn toggle_remote() {
    if remote_on() {
        appcfg::set_ext("remote", "no");
        osd(&tr("rm.off"));
        return;
    }
    match start() {
        Ok(_) => {
            appcfg::set_ext("remote", "yes");
            show_url();
        }
        Err(e) => osd(&trf("rm.fail", &[&e])),
    }
}

pub fn show_url() {
    if start().is_err() {
        return;
    }
    let u = url();
    crate::feats::show_text_qr(&tr("rm.title"), &format!("{}\n\n{u}\n\n{}", tr("rm.hint"), tr("rm.firewall")), Some(&u));
}

/// 重新產生金鑰（舊網址失效）
pub fn new_token() {
    appcfg::set_ext("remote_token", &rand_hex(10));
    show_url();
}

// ───────────── HTTP ─────────────

struct Req {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    range: Option<(u64, Option<u64>)>,
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_req(s: &TcpStream) -> Option<Req> {
    let mut r = BufReader::new(s);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut range = None;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).ok()? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                if let Some(spec) = v.trim().strip_prefix("bytes=") {
                    let (a, b) = spec.split_once('-').unwrap_or((spec, ""));
                    if let Ok(a) = a.trim().parse() {
                        range = Some((a, b.trim().parse().ok()));
                    }
                }
            }
        }
    }
    let (path, q) = target.split_once('?').unwrap_or((&target, ""));
    let query = q.split('&').filter_map(|kv| kv.split_once('=').map(|(k, v)| (url_decode(k), url_decode(v)))).collect();
    Some(Req { method, path: url_decode(path), query, range })
}

fn respond(s: &mut TcpStream, code: &str, ctype: &str, body: &[u8]) -> std::io::Result<()> {
    write!(s, "HTTP/1.1 {code}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len())?;
    s.write_all(body)
}

fn handle(mut s: TcpStream) -> std::io::Result<()> {
    s.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let Some(req) = read_req(&s) else { return Ok(()) };
    // 投放的檔案
    if let Some(rest) = req.path.strip_prefix("/media/") {
        let shared = SHARED.lock().ok().and_then(|g| g.clone());
        if let Some((key, file)) = shared {
            if rest.split('/').next() == Some(key.as_str()) {
                return serve_file(&mut s, &req, &file);
            }
        }
        return respond(&mut s, "404 Not Found", "text/plain", b"not found");
    }
    let k = req.query.iter().find(|(k, _)| k == "k").map(|(_, v)| v.clone()).unwrap_or_default();
    if !remote_on() || k != token() {
        return respond(&mut s, "403 Forbidden", "text/plain; charset=utf-8", "Amber Player: 403".as_bytes());
    }
    let q = |name: &str| req.query.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
    match req.path.as_str() {
        "/" => respond(&mut s, "200 OK", "text/html; charset=utf-8", PAGE.replace("%TOKEN%", &k).replace("%TITLE%", &tr("rm.page_title")).as_bytes()),
        "/api/state" => respond(&mut s, "200 OK", "application/json; charset=utf-8", state_json().as_bytes()),
        "/api/cmd" => {
            run_cmd(&q("c"), &q("v"));
            respond(&mut s, "200 OK", "application/json; charset=utf-8", state_json().as_bytes())
        }
        _ => respond(&mut s, "404 Not Found", "text/plain", b"not found"),
    }
}

fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn state_json() -> String {
    let m = mpv();
    format!(
        "{{\"title\":{},\"time\":{:.2},\"duration\":{:.2},\"paused\":{},\"volume\":{:.0},\"mute\":{},\"idle\":{},\"fullscreen\":{}}}",
        js(&m.get_str("media-title").unwrap_or_default()),
        m.get_f64("time-pos").unwrap_or(0.0),
        m.get_f64("duration").unwrap_or(0.0),
        m.get_bool("pause"),
        m.get_f64("volume").unwrap_or(0.0),
        m.get_bool("mute"),
        m.get_bool("idle-active"),
        m.get_bool("fullscreen"),
    )
}

/// 只允許固定的指令（不能執行任意 mpv 指令）
fn run_cmd(c: &str, v: &str) {
    let m = mpv();
    let num = v.parse::<f64>().ok();
    match c {
        // 交給 UI 執行緒處理（script-message 會回到主程式的事件迴圈）
        "pause" => m.cmd(&["script-message", "rs-playpause"]),
        "seek" => {
            if let Some(n) = num {
                m.cmd(&["osd-msg-bar", "seek", &format!("{}", n.clamp(-600.0, 600.0))]);
            }
        }
        "seekto" => {
            if let Some(n) = num {
                m.cmd(&["osd-msg-bar", "seek", &format!("{:.2}", n.max(0.0)), "absolute"]);
            }
        }
        "vol" => {
            if let Some(n) = num {
                m.cmd(&["osd-msg", "add", "volume", &format!("{}", n.clamp(-20.0, 20.0))]);
            }
        }
        "mute" => m.cmd(&["osd-msg", "cycle", "mute"]),
        "next" => m.cmd_str("playlist-next"),
        "prev" => m.cmd_str("playlist-prev"),
        "full" => m.cmd(&["cycle", "fullscreen"]),
        "sub" => m.cmd(&["osd-msg", "cycle", "sub"]),
        "audio" => m.cmd(&["osd-msg", "cycle", "audio"]),
        "stop" => m.cmd(&["stop", "keep-playlist"]),
        _ => {}
    }
}

fn mime_of(path: &str) -> &'static str {
    match crate::util::file_ext(path).as_str() {
        "mp4" | "m4v" => "video/mp4",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "avi" => "video/x-msvideo",
        "mov" => "video/quicktime",
        "ts" | "m2ts" | "mts" => "video/mp2t",
        "wmv" => "video/x-ms-wmv",
        "flv" => "video/x-flv",
        "mpg" | "mpeg" => "video/mpeg",
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "opus" => "audio/ogg",
        _ => "video/mp4",
    }
}

fn serve_file(s: &mut TcpStream, req: &Req, path: &str) -> std::io::Result<()> {
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    let (start, end) = match req.range {
        Some((a, b)) if a < len => (a, b.unwrap_or(len - 1).min(len - 1)),
        _ => (0, len.saturating_sub(1)),
    };
    let n = if len == 0 { 0 } else { end - start + 1 };
    let status = if req.range.is_some() { "206 Partial Content" } else { "200 OK" };
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {n}\r\nAccept-Ranges: bytes\r\n\
         transferMode.dlna.org: Streaming\r\ncontentFeatures.dlna.org: DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000\r\nConnection: close\r\n",
        mime_of(path)
    );
    if req.range.is_some() {
        head.push_str(&format!("Content-Range: bytes {start}-{end}/{len}\r\n"));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes())?;
    if req.method == "HEAD" {
        return Ok(());
    }
    f.seek(SeekFrom::Start(start))?;
    let mut left = n;
    let mut buf = vec![0u8; 256 * 1024];
    while left > 0 {
        let want = left.min(buf.len() as u64) as usize;
        let k = f.read(&mut buf[..want])?;
        if k == 0 {
            break;
        }
        s.write_all(&buf[..k])?;
        left -= k as u64;
    }
    Ok(())
}

// ───────────── 投放到電視（DLNA） ─────────────

/// 開始搜尋電視；找到後在主執行緒顯示選單
pub fn cast_menu() {
    let m = mpv();
    if m.get_bool("idle-active") {
        osd(&tr("cast.nothing"));
        return;
    }
    if crate::media::protected() {
        osd(&tr("cast.protected"));
        return;
    }
    osd(&tr("cast.searching"));
    std::thread::spawn(|| {
        let list = upnp::discover_renderers();
        if let Ok(mut g) = RENDERERS.lock() {
            *g = list;
        }
        unsafe {
            PostMessageW(hmain(), WM_RENDERERS, 0, 0);
        }
    });
}

pub const CAST_BASE: u32 = 9600;

/// 主執行緒：顯示找到的電視
pub fn on_renderers() {
    let list = RENDERERS.lock().map(|g| g.clone()).unwrap_or_default();
    if list.is_empty() {
        osd(&tr("cast.none"));
        return;
    }
    unsafe {
        let menu = CreatePopupMenu();
        for (i, r) in list.iter().enumerate().take(50) {
            AppendMenuW(menu, MF_STRING, (CAST_BASE + i as u32) as usize, crate::util::w(&r.name.replace('&', "&&")).as_ptr());
        }
        let mut pt = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hmain());
        let c = crate::menu::track(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, hmain());
        DestroyMenu(menu);
        if c as u32 >= CAST_BASE {
            if let Some(r) = list.get((c as u32 - CAST_BASE) as usize) {
                cast_to(r.clone());
            }
        }
    }
}

fn cast_to(r: Server) {
    let m = mpv();
    let Some(path) = m.get_str("path") else { return };
    let title = m.get_str("media-title").unwrap_or_default();
    let pos = m.get_f64("time-pos").unwrap_or(0.0);
    let is_url = path.contains("://");
    let (url, mime) = if is_url {
        let ext = crate::util::file_ext(path.split('?').next().unwrap_or(&path));
        let direct = path.starts_with("http") && ["mp4", "m4v", "mkv", "webm", "mp3", "m3u8", "ts", "flac", "m4a", "mov"].contains(&ext.as_str());
        if !direct {
            osd(&tr("cast.url_unsupported"));
            return;
        }
        (path.clone(), if ext == "m3u8" { "application/vnd.apple.mpegurl" } else { mime_of(&path) })
    } else {
        let port = match start() {
            Ok(p) => p,
            Err(e) => {
                osd(&trf("rm.fail", &[&e]));
                return;
            }
        };
        let key = rand_hex(16);
        let name = std::path::Path::new(&path).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "media".into());
        if let Ok(mut g) = SHARED.lock() {
            *g = Some((key.clone(), path.clone()));
        }
        (format!("http://{}:{port}/media/{key}/{}", lan_ip(), crate::http::url_encode(&name)), mime_of(&path))
    };
    osd(&trf("cast.sending", &[&r.name]));
    std::thread::spawn(move || {
        let meta = upnp::didl_for(&title, &url, mime);
        let _ = upnp::av_action(&r, "Stop", &[]);
        let res = upnp::av_action(&r, "SetAVTransportURI", &[("CurrentURI", &url), ("CurrentURIMetaData", &meta)]).and_then(|_| upnp::av_action(&r, "Play", &[("Speed", "1")]));
        match res {
            Ok(_) => {
                mpv().cmd(&["set", "pause", "yes"]);
                mpv().cmd(&["show-text", &trf("cast.playing", &[&r.name]), "4000"]);
                // 從目前位置接著播（部分電視不支援，失敗就從頭）
                if pos > 5.0 {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let t = crate::util::fmt_time(pos);
                    let t = if t.matches(':').count() == 1 { format!("0:{t}") } else { t };
                    let _ = upnp::av_action(&r, "Seek", &[("Unit", "REL_TIME"), ("Target", &t)]);
                }
                if let Ok(mut g) = CURRENT.lock() {
                    *g = Some(r);
                }
            }
            Err(e) => mpv().cmd(&["show-text", &trf("cast.fail", &[&e]), "6000"]),
        }
    });
}

pub fn casting() -> bool {
    CURRENT.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// 電視端控制：Play／Pause／Stop
pub fn cast_control(action: &str) {
    let Some(r) = CURRENT.lock().ok().and_then(|g| g.clone()) else { return };
    let a = action.to_string();
    std::thread::spawn(move || {
        let res = if a == "Play" { upnp::av_action(&r, "Play", &[("Speed", "1")]) } else { upnp::av_action(&r, &a, &[]) };
        if let Err(e) = res {
            mpv().cmd(&["show-text", &trf("cast.fail", &[&e]), "4000"]);
        }
        if a == "Stop" {
            if let Ok(mut g) = CURRENT.lock() {
                *g = None;
            }
            if let Ok(mut g) = SHARED.lock() {
                *g = None;
            }
        }
    });
}

// ───────────── 手機遙控網頁 ─────────────

const PAGE: &str = r##"<!doctype html><html><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1,user-scalable=no">
<meta name="theme-color" content="#16171a"><title>%TITLE%</title>
<style>
*{box-sizing:border-box;-webkit-tap-highlight-color:transparent}
body{margin:0;font-family:-apple-system,"Segoe UI","Microsoft JhengHei",sans-serif;background:#16171a;color:#eee;user-select:none}
.wrap{max-width:480px;margin:0 auto;padding:18px 16px 28px}
h1{font-size:15px;color:#8a8f98;font-weight:500;margin:0 0 6px}
#t{font-size:19px;font-weight:600;min-height:52px;line-height:1.35;word-break:break-all}
.time{display:flex;justify-content:space-between;font-size:13px;color:#9aa0a6;margin-top:8px}
input[type=range]{width:100%;accent-color:#00aeec;height:28px}
.grid{display:grid;grid-template-columns:repeat(3,1fr);gap:12px;margin-top:16px}
button{border:0;border-radius:16px;background:#26282c;color:#fff;font-size:17px;padding:18px 0;font-family:inherit}
button:active{background:#33363b;transform:scale(.97)}
button.big{background:#00aeec;font-size:26px}
.row{display:grid;grid-template-columns:repeat(4,1fr);gap:10px;margin-top:12px}
.row button{font-size:14px;padding:14px 0}
</style></head><body><div class="wrap">
<h1>Amber Player</h1><div id="t">…</div>
<input id="s" type="range" min="0" max="1000" value="0">
<div class="time"><span id="c">00:00</span><span id="d">00:00</span></div>
<div class="grid">
<button onclick="c('prev')">⏮</button><button class="big" id="pp" onclick="c('pause')">⏯</button><button onclick="c('next')">⏭</button>
<button onclick="c('seek',-10)">−10s</button><button onclick="c('mute')" id="mu">🔈</button><button onclick="c('seek',10)">+10s</button>
<button onclick="c('seek',-60)">−60s</button><button onclick="c('full')">⛶</button><button onclick="c('seek',60)">+60s</button>
</div>
<div class="row"><button onclick="c('vol',-5)">🔉 −</button><button onclick="c('vol',5)">🔊 +</button><button onclick="c('sub')">CC</button><button onclick="c('audio')">♪</button></div>
<div style="text-align:center;margin-top:14px;color:#8a8f98;font-size:13px" id="v"></div>
</div><script>
var K="%TOKEN%",dur=0,drag=false;
function f(t){t=Math.max(0,Math.floor(t));var h=Math.floor(t/3600),m=Math.floor(t%3600/60),s=t%60;return(h?h+":"+(m<10?"0":""):"")+m+":"+(s<10?"0":"")+s}
function u(j){document.getElementById('t').textContent=j.idle?"—":j.title;dur=j.duration;
document.getElementById('c').textContent=f(j.time);document.getElementById('d').textContent=f(j.duration);
if(!drag&&dur>0)document.getElementById('s').value=j.time/dur*1000;
document.getElementById('pp').textContent=j.paused?"▶":"⏸";document.getElementById('mu').textContent=j.mute?"🔇":"🔈";
document.getElementById('v').textContent="Vol "+j.volume+"%"}
function c(n,v){fetch("/api/cmd?k="+K+"&c="+n+"&v="+(v===undefined?"":v)).then(r=>r.json()).then(u).catch(()=>{})}
function p(){fetch("/api/state?k="+K).then(r=>r.json()).then(u).catch(()=>{})}
var s=document.getElementById('s');s.oninput=function(){drag=true;document.getElementById('c').textContent=f(s.value/1000*dur)};
s.onchange=function(){drag=false;c('seekto',(s.value/1000*dur).toFixed(1))};
setInterval(p,1000);p();
</script></body></html>"##;
