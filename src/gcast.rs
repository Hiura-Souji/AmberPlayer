//! Chromecast（Google Cast）：用 mDNS 在區網找裝置，再走 CASTV2 通道（TLS 8009 埠）
//! 開啟預設的媒體接收器、載入影片網址、控制播放。影片本身由 remote.rs 的 HTTP 伺服器提供。

use crate::json::{self, Json};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    pub model: String,
    pub addr: SocketAddr,
}

impl Device {
    /// 較新的機種（能播 HEVC／VP9／4K）：只有型號就叫「Chromecast」的舊款不算
    pub fn rich(&self) -> bool {
        let m = self.model.trim();
        !m.is_empty() && !m.eq_ignore_ascii_case("Chromecast")
    }
    /// 只能播聲音的裝置（音箱）
    pub fn audio_only(&self) -> bool {
        let m = self.model.to_ascii_lowercase();
        ["chromecast audio", "home mini", "nest mini", "google home", "nest audio"].iter().any(|k| m.contains(k)) && !m.contains("hub")
    }
}

// ───────────── mDNS ─────────────

const SERVICE: &str = "_googlecast._tcp.local";

fn put_name(out: &mut Vec<u8>, name: &str) {
    for label in name.split('.').filter(|l| !l.is_empty()) {
        out.push(label.len().min(63) as u8);
        out.extend_from_slice(&label.as_bytes()[..label.len().min(63)]);
    }
    out.push(0);
}

/// 查詢封包：問 _googlecast._tcp.local 的 PTR，要求直接回給我們（QU）
fn query() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    put_name(&mut q, SERVICE);
    q.extend_from_slice(&[0, 12, 0x80, 1]);
    q
}

/// 讀一個網域名稱（處理壓縮指標），回傳（名稱, 讀完後的位置）
fn read_name(b: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *b.get(pos)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let to = ((len & 0x3F) << 8) | *b.get(pos + 1)? as usize;
            end.get_or_insert(pos + 2);
            pos = to;
            continue;
        }
        labels.push(String::from_utf8_lossy(b.get(pos + 1..pos + 1 + len)?).into_owned());
        pos += 1 + len;
    }
    None
}

#[derive(Default, Debug)]
struct Found {
    /// 服務實例 → （顯示名稱, 型號）
    txt: BTreeMap<String, (String, String)>,
    /// 服務實例 → （主機名, 埠）
    srv: BTreeMap<String, (String, u16)>,
    /// 主機名 → IP
    a: BTreeMap<String, Ipv4Addr>,
    instances: Vec<String>,
}

/// 解析一個 mDNS 回應，把找到的記錄併進 f
fn parse_packet(b: &[u8], f: &mut Found) -> Option<()> {
    let n = |i: usize| -> Option<usize> { Some(((*b.get(i)? as usize) << 8) | *b.get(i + 1)? as usize) };
    let (qd, total) = (n(4)?, n(6)? + n(8)? + n(10)?);
    let mut pos = 12;
    for _ in 0..qd {
        pos = read_name(b, pos)?.1 + 4;
    }
    for _ in 0..total {
        let (name, p) = read_name(b, pos)?;
        let (kind, len) = (n(p)?, n(p + 8)?);
        let data = p + 10;
        let rd = b.get(data..data + len)?;
        let key = name.to_ascii_lowercase();
        match kind {
            // PTR
            12 if key == SERVICE => {
                let inst = read_name(b, data)?.0;
                if !f.instances.contains(&inst) {
                    f.instances.push(inst);
                }
            }
            // TXT：一串「長度 + key=value」
            16 => {
                let (mut i, mut fname, mut model) = (0, String::new(), String::new());
                while i < rd.len() {
                    let l = rd[i] as usize;
                    let s = String::from_utf8_lossy(rd.get(i + 1..i + 1 + l)?).into_owned();
                    if let Some(v) = s.strip_prefix("fn=") {
                        fname = v.to_string();
                    } else if let Some(v) = s.strip_prefix("md=") {
                        model = v.to_string();
                    }
                    i += 1 + l;
                }
                f.txt.insert(name, (fname, model));
            }
            // SRV：priority、weight、port、target
            33 => {
                let port = n(data + 4)? as u16;
                let target = read_name(b, data + 6)?.0;
                f.srv.insert(name, (target.to_ascii_lowercase(), port));
            }
            // A
            1 if len == 4 => {
                f.a.insert(key, Ipv4Addr::new(rd[0], rd[1], rd[2], rd[3]));
            }
            _ => {}
        }
        pos = data + len;
    }
    Some(())
}

/// 把收到的記錄組成裝置清單；from 是回應的來源位址（沒有 A 記錄時用它）
fn devices_of(f: &Found, from: Option<Ipv4Addr>) -> Vec<Device> {
    let mut out: Vec<Device> = Vec::new();
    let mut names: Vec<&String> = f.instances.iter().collect();
    for k in f.txt.keys().chain(f.srv.keys()) {
        if k.to_ascii_lowercase().ends_with(SERVICE) && !names.contains(&k) {
            names.push(k);
        }
    }
    for inst in names {
        let (host, port) = f.srv.get(inst).cloned().unwrap_or((String::new(), 8009));
        let Some(ip) = f.a.get(&host).copied().or(from) else { continue };
        let (fname, model) = f.txt.get(inst).cloned().unwrap_or_default();
        let name = if fname.is_empty() { inst.split('.').next().unwrap_or(inst).to_string() } else { fname };
        let d = Device { name, model, addr: SocketAddr::new(IpAddr::V4(ip), port) };
        if !out.iter().any(|x| x.addr == d.addr) {
            out.push(d);
        }
    }
    out
}

/// 搜尋區網裡的 Chromecast（約 3 秒）
pub fn discover(local_ip: &str) -> Vec<Device> {
    let sock = match UdpSocket::bind((local_ip, 0)).or_else(|_| UdpSocket::bind("0.0.0.0:0")) {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };
    sock.set_read_timeout(Some(Duration::from_millis(300))).ok();
    let q = query();
    let mut list: Vec<Device> = Vec::new();
    let end = Instant::now() + Duration::from_millis(3000);
    let mut next = Instant::now();
    let mut buf = [0u8; 9000];
    // 同一台裝置的記錄可能分好幾個封包來：依來源位址累積
    let mut per: BTreeMap<Ipv4Addr, Found> = BTreeMap::new();
    while Instant::now() < end {
        if Instant::now() >= next {
            let _ = sock.send_to(&q, "224.0.0.251:5353");
            next = Instant::now() + Duration::from_millis(1000);
        }
        if let Ok((n, from)) = sock.recv_from(&mut buf) {
            let IpAddr::V4(ip) = from.ip() else { continue };
            let f = per.entry(ip).or_default();
            let _ = parse_packet(&buf[..n], f);
            for d in devices_of(f, Some(ip)) {
                match list.iter_mut().find(|x| x.addr == d.addr) {
                    Some(x) => *x = d,
                    None => list.push(d),
                }
            }
        }
    }
    list
}

// ───────────── CASTV2 訊息（protobuf，手工編解碼） ─────────────

const NS_CONN: &str = "urn:x-cast:com.google.cast.tp.connection";
const NS_BEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const NS_RECV: &str = "urn:x-cast:com.google.cast.receiver";
const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
/// 預設媒體接收器
const APP_ID: &str = "CC1AD845";
const SENDER: &str = "sender-0";
const RECEIVER: &str = "receiver-0";

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8 & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn put_str(field: u8, s: &str, out: &mut Vec<u8>) {
    out.push((field << 3) | 2);
    varint(s.len() as u64, out);
    out.extend_from_slice(s.as_bytes());
}

/// 一則訊息（含前面 4 位元組的長度）
fn encode(ns: &str, dest: &str, payload: &str) -> Vec<u8> {
    let mut b = vec![0x08, 0x00];
    put_str(2, SENDER, &mut b);
    put_str(3, dest, &mut b);
    put_str(4, ns, &mut b);
    b.extend_from_slice(&[0x28, 0x00]);
    put_str(6, payload, &mut b);
    let mut out = (b.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&b);
    out
}

struct Msg {
    source: String,
    ns: String,
    payload: String,
}

fn read_varint(b: &[u8], pos: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0);
    loop {
        let x = *b.get(*pos)?;
        *pos += 1;
        v |= ((x & 0x7F) as u64) << shift;
        if x & 0x80 == 0 {
            return Some(v);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn decode(b: &[u8]) -> Option<Msg> {
    let mut m = Msg { source: String::new(), ns: String::new(), payload: String::new() };
    let mut pos = 0;
    while pos < b.len() {
        let tag = read_varint(b, &mut pos)?;
        match tag & 7 {
            0 => {
                read_varint(b, &mut pos)?;
            }
            2 => {
                let len = read_varint(b, &mut pos)? as usize;
                let s = String::from_utf8_lossy(b.get(pos..pos + len)?).into_owned();
                pos += len;
                match tag >> 3 {
                    2 => m.source = s,
                    4 => m.ns = s,
                    6 => m.payload = s,
                    _ => {}
                }
            }
            1 => pos += 8,
            5 => pos += 4,
            _ => return None,
        }
    }
    Some(m)
}

/// 從累積的位元組取出完整的訊息
fn take_frames(buf: &mut Vec<u8>) -> Vec<Msg> {
    let mut out = Vec::new();
    loop {
        if buf.len() < 4 {
            break;
        }
        let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        // 正常的訊息只有幾 KB；長度離譜就當作壞掉，整個丟掉
        if len > 1 << 20 {
            buf.clear();
            break;
        }
        if buf.len() < 4 + len {
            break;
        }
        if let Some(m) = decode(&buf[4..4 + len]) {
            out.push(m);
        }
        buf.drain(..4 + len);
    }
    out
}

fn jstr(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

// ───────────── 連線 ─────────────

#[derive(Clone, Debug)]
pub struct Media {
    pub url: String,
    pub mime: String,
    pub title: String,
    /// 從第幾秒開始（轉檔串流已經從那裡開始了，這裡給 0）
    pub start: f64,
}

pub enum Cmd {
    Play,
    Pause,
    Seek(f64),
    Load(Media),
    Stop,
}

pub enum Event {
    /// 開始播了
    Playing,
    /// 結束（播完、被別的 App 接手、電視關掉）
    Ended,
    Failed(String),
}

/// 目前的連線：（第幾條, 指令通道）
static TX: Mutex<Option<(u64, Sender<Cmd>)>> = Mutex::new(None);
static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn load_json(m: &Media, id: u32) -> String {
    format!(
        "{{\"type\":\"LOAD\",\"requestId\":{id},\"autoplay\":true,\"currentTime\":{:.3},\"media\":{{\"contentId\":{},\"contentType\":{},\"streamType\":\"BUFFERED\",\"metadata\":{{\"metadataType\":0,\"title\":{}}}}}}}",
        m.start.max(0.0),
        jstr(&m.url),
        jstr(&m.mime),
        jstr(&m.title)
    )
}

/// 對目前的 Chromecast 下指令；沒有連線時回 false
pub fn send(c: Cmd) -> bool {
    TX.lock().ok().and_then(|g| g.as_ref().map(|(_, t)| t.send(c).is_ok())).unwrap_or(false)
}

pub fn connected() -> bool {
    TX.lock().map(|g| g.is_some()).unwrap_or(false)
}

/// 連到裝置並播放。在背景執行緒跑到投放結束；狀態變化呼叫 on_event
pub fn start(dev: Device, media: Media, on_event: fn(Event)) {
    let (tx, rx) = mpsc::channel();
    let me = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    // 換掉舊的連線：叫它收工
    if let Some((_, old)) = TX.lock().ok().and_then(|mut g| g.replace((me, tx))) {
        let _ = old.send(Cmd::Stop);
    }
    std::thread::spawn(move || {
        let r = session(&dev, media, &rx, on_event);
        // 中途已經換成新的連線：那就不是「投放結束」，什麼都不用通知
        let mine = TX.lock().map(|mut g| {
            let mine = g.as_ref().is_some_and(|(n, _)| *n == me);
            if mine {
                *g = None;
            }
            mine
        });
        if mine.unwrap_or(false) {
            match r {
                Ok(()) => on_event(Event::Ended),
                Err(e) => on_event(Event::Failed(e)),
            }
        }
    });
}

type Tls = schannel::tls_stream::TlsStream<TcpStream>;

fn connect(addr: &SocketAddr) -> Result<Tls, String> {
    use schannel::schannel_cred::{Direction, SchannelCred};
    let tcp = TcpStream::connect_timeout(addr, Duration::from_secs(5)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(8))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(8))).ok();
    tcp.set_nodelay(true).ok();
    let cred = SchannelCred::builder().acquire(Direction::Outbound).map_err(|e| e.to_string())?;
    // Chromecast 用的是自己簽的憑證，沒辦法照一般網站那樣驗證
    let tls = schannel::tls_stream::Builder::new().verify_callback(|_| Ok(())).connect(cred, tcp).map_err(|e| format!("TLS：{e}"))?;
    tls.get_ref().set_read_timeout(Some(Duration::from_millis(250))).ok();
    Ok(tls)
}

fn session(dev: &Device, mut media: Media, rx: &Receiver<Cmd>, on_event: fn(Event)) -> Result<(), String> {
    let mut tls = connect(&dev.addr)?;
    let put = |tls: &mut Tls, ns: &str, dest: &str, payload: &str| -> Result<(), String> { tls.write_all(&encode(ns, dest, payload)).and_then(|_| tls.flush()).map_err(|e| e.to_string()) };
    put(&mut tls, NS_CONN, RECEIVER, "{\"type\":\"CONNECT\"}")?;
    put(&mut tls, NS_RECV, RECEIVER, &format!("{{\"type\":\"LAUNCH\",\"appId\":\"{APP_ID}\",\"requestId\":1}}"))?;
    let mut req = 10u32;
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    // 接收器 App 的連線位址、工作階段、媒體工作階段
    let (mut transport, mut session_id, mut media_id) = (String::new(), String::new(), None::<i64>);
    let (mut announced, mut loaded) = (false, false);
    let mut last_ping = Instant::now();
    let mut last_seen = Instant::now();
    let started = Instant::now();
    loop {
        // 指令
        loop {
            match rx.try_recv() {
                Ok(Cmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                    if !session_id.is_empty() {
                        let _ = put(&mut tls, NS_RECV, RECEIVER, &format!("{{\"type\":\"STOP\",\"sessionId\":{},\"requestId\":{req}}}", jstr(&session_id)));
                    }
                    return Ok(());
                }
                Ok(Cmd::Load(m)) => {
                    media = m;
                    if !transport.is_empty() {
                        req += 1;
                        put(&mut tls, NS_MEDIA, &transport, &load_json(&media, req))?;
                    }
                }
                Ok(c) => {
                    if let (Some(id), false) = (media_id, transport.is_empty()) {
                        req += 1;
                        let body = match c {
                            Cmd::Play => format!("{{\"type\":\"PLAY\",\"mediaSessionId\":{id},\"requestId\":{req}}}"),
                            Cmd::Pause => format!("{{\"type\":\"PAUSE\",\"mediaSessionId\":{id},\"requestId\":{req}}}"),
                            Cmd::Seek(t) => format!("{{\"type\":\"SEEK\",\"mediaSessionId\":{id},\"currentTime\":{t:.3},\"requestId\":{req}}}"),
                            _ => String::new(),
                        };
                        put(&mut tls, NS_MEDIA, &transport, &body)?;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if last_ping.elapsed() > Duration::from_secs(5) {
            put(&mut tls, NS_BEAT, RECEIVER, "{\"type\":\"PING\"}")?;
            last_ping = Instant::now();
        }
        if last_seen.elapsed() > Duration::from_secs(30) {
            return Err("timeout".into());
        }
        if !loaded && started.elapsed() > Duration::from_secs(30) {
            return Err("launch timeout".into());
        }
        // 讀取
        match tls.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                last_seen = Instant::now();
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e.to_string()),
        }
        for m in take_frames(&mut buf) {
            let Some(j) = json::parse(&m.payload) else { continue };
            let kind = j.get("type").str();
            match (m.ns.as_str(), kind.as_str()) {
                (NS_BEAT, "PING") => put(&mut tls, NS_BEAT, RECEIVER, "{\"type\":\"PONG\"}")?,
                (NS_RECV, "RECEIVER_STATUS") => {
                    let app = j.path("status/applications").arr().iter().find(|a| a.get("appId").str() == APP_ID);
                    match app {
                        Some(a) if transport.is_empty() => {
                            transport = a.get("transportId").str();
                            session_id = a.get("sessionId").str();
                            if !transport.is_empty() {
                                put(&mut tls, NS_CONN, &transport, "{\"type\":\"CONNECT\"}")?;
                                req += 1;
                                put(&mut tls, NS_MEDIA, &transport, &load_json(&media, req))?;
                                loaded = true;
                            }
                        }
                        // 我們的接收器不見了：被別的 App 接手，或有人按了停止
                        None if loaded => return Ok(()),
                        _ => {}
                    }
                }
                (NS_RECV, "LAUNCH_ERROR") => return Err(format!("LAUNCH_ERROR {}", j.get("reason").str())),
                (NS_MEDIA, "MEDIA_STATUS") => {
                    if let Some(s) = j.get("status").arr().first() {
                        if let Json::Num(n) = s.get("mediaSessionId") {
                            media_id = Some(*n as i64);
                        }
                        let state = s.get("playerState").str();
                        if !announced && (state == "PLAYING" || state == "BUFFERING") {
                            announced = true;
                            on_event(Event::Playing);
                        }
                        if state == "IDLE" {
                            match s.get("idleReason").str().as_str() {
                                "FINISHED" => return Ok(()),
                                "ERROR" => return Err("media error".into()),
                                _ => {}
                            }
                        }
                    }
                }
                (NS_MEDIA, "LOAD_FAILED") | (NS_MEDIA, "LOAD_CANCELLED") | (NS_MEDIA, "INVALID_REQUEST") => return Err(kind),
                (NS_CONN, "CLOSE") if !transport.is_empty() && m.source == transport => return Ok(()),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 手工組一個典型的 Chromecast mDNS 回應
    fn sample() -> Vec<u8> {
        let inst = "Chromecast-Ultra-abc123._googlecast._tcp.local";
        let host = "abc123.local";
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
        let rr = |b: &mut Vec<u8>, name: &str, kind: u16, rd: &[u8]| {
            put_name(b, name);
            b.extend_from_slice(&kind.to_be_bytes());
            b.extend_from_slice(&[0, 1, 0, 0, 0, 120]);
            b.extend_from_slice(&(rd.len() as u16).to_be_bytes());
            b.extend_from_slice(rd);
        };
        let mut ptr = Vec::new();
        put_name(&mut ptr, inst);
        rr(&mut b, SERVICE, 12, &ptr);
        let mut txt = Vec::new();
        for kv in ["id=abc123", "md=Chromecast Ultra", "fn=客廳電視"] {
            txt.push(kv.len() as u8);
            txt.extend_from_slice(kv.as_bytes());
        }
        rr(&mut b, inst, 16, &txt);
        let mut srv = vec![0, 0, 0, 0, 0x1F, 0x49];
        put_name(&mut srv, host);
        rr(&mut b, inst, 33, &srv);
        rr(&mut b, host, 1, &[192, 168, 1, 50]);
        b
    }

    #[test]
    fn mdns_response() {
        let mut f = Found::default();
        parse_packet(&sample(), &mut f).unwrap();
        let d = devices_of(&f, None);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].name, "客廳電視");
        assert_eq!(d[0].model, "Chromecast Ultra");
        assert_eq!(d[0].addr, "192.168.1.50:8009".parse().unwrap());
        assert!(d[0].rich());
        assert!(!Device { model: "Chromecast".into(), ..d[0].clone() }.rich());
    }

    #[test]
    fn mdns_compressed_names_and_garbage() {
        // 名稱用指標指回前面：問題區放服務名，回答的名稱指向它
        let mut b = vec![0, 0, 0x84, 0, 0, 1, 0, 1, 0, 0, 0, 0];
        put_name(&mut b, SERVICE);
        b.extend_from_slice(&[0, 12, 0, 1]);
        b.extend_from_slice(&[0xC0, 12, 0, 12, 0, 1, 0, 0, 0, 120]);
        let mut rd = vec![4];
        rd.extend_from_slice(b"Room");
        rd.extend_from_slice(&[0xC0, 12]);
        b.extend_from_slice(&(rd.len() as u16).to_be_bytes());
        b.extend_from_slice(&rd);
        let mut f = Found::default();
        parse_packet(&b, &mut f).unwrap();
        assert_eq!(f.instances, ["Room._googlecast._tcp.local"]);
        // 沒有 A 記錄時用回應的來源位址
        let d = devices_of(&f, Some(Ipv4Addr::new(10, 0, 0, 7)));
        assert_eq!(d[0].addr, "10.0.0.7:8009".parse().unwrap());
        assert_eq!(d[0].name, "Room");
        // 壞掉的封包不能當掉
        let mut f = Found::default();
        assert!(parse_packet(&[0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0, 0, 0xC0, 0xFF], &mut f).is_none());
        assert!(parse_packet(&[1, 2, 3], &mut f).is_none());
        // 指標互指（迴圈）也要能跳出來
        assert!(read_name(&[0xC0, 0x02, 0xC0, 0x00], 0).is_none());
    }

    #[test]
    fn castv2_roundtrip() {
        let frame = encode(NS_MEDIA, "web-5", "{\"type\":\"PLAY\"}");
        assert_eq!(u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize, frame.len() - 4);
        let mut buf = frame.clone();
        buf.extend_from_slice(&frame[..7]);
        let got = take_frames(&mut buf);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].ns, NS_MEDIA);
        assert_eq!(got[0].source, SENDER);
        assert_eq!(got[0].payload, "{\"type\":\"PLAY\"}");
        // 後面不完整的那一段留著等下次
        assert_eq!(buf.len(), 7);
    }

    #[test]
    fn load_message_is_valid_json() {
        let m = Media { url: "http://192.168.1.2:8765/media/k/a \"b\".mp4".into(), mime: "video/mp4".into(), title: "標題\\ \"引號\"".into(), start: 12.5 };
        let j = json::parse(&load_json(&m, 3)).unwrap();
        assert_eq!(j.get("type").str(), "LOAD");
        assert_eq!(j.path("media/contentId").str(), m.url);
        assert_eq!(j.path("media/metadata/title").str(), m.title);
        assert_eq!(j.get("currentTime").num(), 12.5);
    }
}
