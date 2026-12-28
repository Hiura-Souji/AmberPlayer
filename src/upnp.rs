//! DLNA／UPnP 媒體伺服器：SSDP 搜尋 + ContentDirectory Browse。
//! 只用標準函式庫的 TCP／UDP 和 quick-xml，不依賴 Windows API（可以在 Linux 上測試）。

use quick_xml::events::Event as XEvent;
use quick_xml::Reader;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Server {
    pub name: String,
    /// ContentDirectory 的 control URL（完整網址）
    pub control: String,
    /// ContentDirectory 的 serviceType（SOAPACTION 要用）
    pub service: String,
    /// 投放用：電視自己列出能收的格式（ConnectionManager 的 Sink），查不到就是空的
    pub sink: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Folder,
    Video,
    Audio,
    Image,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    /// 項目的串流網址（資料夾為 None）
    pub url: Option<String>,
}

// ───────────── 簡易 HTTP ─────────────

struct Url {
    host: String,
    port: u16,
    path: String,
}

fn parse_url(u: &str) -> Option<Url> {
    let rest = u.strip_prefix("http://")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse().ok()?),
        None => (hostport.to_string(), 80),
    };
    Some(Url { host, port, path })
}

/// 相對網址 → 絕對網址
pub fn resolve(base: &str, rel: &str) -> String {
    if rel.starts_with("http://") || rel.starts_with("https://") {
        return rel.to_string();
    }
    let Some(u) = parse_url(base) else { return rel.to_string() };
    let origin = format!("http://{}:{}", u.host, u.port);
    if rel.starts_with('/') {
        format!("{origin}{rel}")
    } else {
        let dir = u.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        format!("{origin}{dir}/{rel}")
    }
}

fn dechunk(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let Some(nl) = body[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let line = String::from_utf8_lossy(&body[i..i + nl]);
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        i += nl + 2;
        if size == 0 || i + size > body.len() {
            break;
        }
        out.extend_from_slice(&body[i..i + size]);
        i += size + 2;
    }
    out
}

fn http(method: &str, url: &str, headers: &[(&str, &str)], body: &str) -> Result<String, String> {
    let u = parse_url(url).ok_or_else(|| format!("bad url: {url}"))?;
    let addr = (u.host.as_str(), u.port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("no address")?;
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let mut req = format!("{method} {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\nUser-Agent: AmberPlayer/0.1 UPnP/1.0 DLNADOC/1.50\r\n", u.path, u.host, u.port);
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).ok();
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").ok_or("bad response")?;
    let head = String::from_utf8_lossy(&buf[..split]).to_lowercase();
    let status_ok = head.lines().next().is_some_and(|l| l.contains(" 200"));
    let mut body = buf[split + 4..].to_vec();
    if head.contains("transfer-encoding: chunked") {
        body = dechunk(&body);
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if !status_ok {
        return Err(head.lines().next().unwrap_or("HTTP error").to_string());
    }
    Ok(text)
}

// ───────────── XML 解析 ─────────────

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or("").to_string()
}

/// 文字內容去除跳脫（quick-xml 0.38 以後實體通常拆成 GeneralRef 事件，這裡只是保險）
fn unesc(raw: &str) -> String {
    quick_xml::escape::unescape(raw).map(|c| c.into_owned()).unwrap_or_else(|_| raw.to_string())
}

/// 實體參照 → 字元
fn entity(name: &str) -> String {
    match name {
        "lt" => "<".into(),
        "gt" => ">".into(),
        "amp" => "&".into(),
        "quot" => "\"".into(),
        "apos" => "'".into(),
        n => {
            let code = n.strip_prefix('#').unwrap_or("");
            let v = if let Some(h) = code.strip_prefix('x') { u32::from_str_radix(h, 16).ok() } else { code.parse().ok() };
            v.and_then(char::from_u32).map(|c| c.to_string()).unwrap_or_default()
        }
    }
}

/// 解析裝置描述：(名稱, ContentDirectory serviceType, controlURL, URLBase)
#[allow(dead_code)]
pub fn parse_description(xml: &str) -> Option<(String, String, String, Option<String>)> {
    parse_description_for(xml, "ContentDirectory")
}

/// 解析裝置描述，找指定服務（例如 AVTransport）
pub fn parse_description_for(xml: &str, want: &str) -> Option<(String, String, String, Option<String>)> {
    let mut r = Reader::from_str(xml);
    let mut path: Vec<String> = Vec::new();
    let (mut name, mut base) = (String::new(), None::<String>);
    let mut name_done = false;
    let (mut stype, mut ctrl) = (String::new(), String::new());
    let mut found: Option<(String, String)> = None;
    loop {
        match r.read_event() {
            Ok(XEvent::Start(e)) => path.push(local(e.name().as_ref())),
            Ok(XEvent::End(_)) => {
                if path.last().map(|s| s.as_str()) == Some("friendlyName") && !name.is_empty() {
                    name_done = true;
                }
                if path.last().map(|s| s.as_str()) == Some("service") {
                    if found.is_none() && stype.contains(want) && !ctrl.is_empty() {
                        found = Some((stype.clone(), ctrl.clone()));
                    }
                    stype.clear();
                    ctrl.clear();
                }
                path.pop();
            }
            Ok(XEvent::Text(t)) => {
                let v = unesc(&t);
                match path.last().map(|s| s.as_str()) {
                    Some("friendlyName") if !name_done => name.push_str(&v),
                    Some("URLBase") => base.get_or_insert_with(String::new).push_str(&v),
                    Some("serviceType") => stype.push_str(&v),
                    Some("controlURL") => ctrl.push_str(&v),
                    _ => {}
                }
            }
            Ok(XEvent::GeneralRef(g)) => {
                let c = entity(&g);
                match path.last().map(|s| s.as_str()) {
                    Some("friendlyName") if !name_done => name.push_str(&c),
                    Some("controlURL") => ctrl.push_str(&c),
                    _ => {}
                }
            }
            Ok(XEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }
    let (s, c) = found?;
    Some((name.trim().to_string(), s.trim().to_string(), c.trim().to_string(), base.map(|b| b.trim().to_string())))
}

/// 從 SOAP 回應取出 Result（DIDL-Lite 字串）、NumberReturned、TotalMatches
pub fn parse_browse_response(xml: &str) -> (String, usize, usize) {
    let mut r = Reader::from_str(xml);
    let mut cur = String::new();
    let (mut result, mut num, mut total) = (String::new(), 0, 0);
    loop {
        match r.read_event() {
            Ok(XEvent::Start(e)) => cur = local(e.name().as_ref()),
            Ok(XEvent::End(_)) => cur.clear(),
            Ok(XEvent::Text(t)) => {
                let v = unesc(&t);
                match cur.as_str() {
                    "Result" => result.push_str(&v),
                    "NumberReturned" => num = v.trim().parse().unwrap_or(0),
                    "TotalMatches" => total = v.trim().parse().unwrap_or(0),
                    _ => {}
                }
            }
            Ok(XEvent::GeneralRef(g)) if cur == "Result" => result.push_str(&entity(&g)),
            Ok(XEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }
    (result, num, total)
}

/// 解析 DIDL-Lite
pub fn parse_didl(xml: &str) -> Vec<Entry> {
    let mut r = Reader::from_str(xml);
    let mut out = Vec::new();
    let mut cur: Option<Entry> = None;
    let mut field = String::new();
    let mut class = String::new();
    let mut res_mime = String::new();
    let mut title_buf = String::new();
    let mut res_buf = String::new();
    loop {
        let ev = r.read_event();
        match ev {
            Ok(XEvent::Start(ref e)) | Ok(XEvent::Empty(ref e)) => {
                let n = local(e.name().as_ref());
                let is_empty = matches!(ev, Ok(XEvent::Empty(_)));
                match n.as_str() {
                    "container" | "item" => {
                        let id = e
                            .attributes()
                            .flatten()
                            .find(|a| local(a.key.as_ref()) == "id")
                            .map(|a| unesc(&a.value))
                            .unwrap_or_default();
                        cur = Some(Entry {
                            id,
                            title: String::new(),
                            kind: if n == "container" { Kind::Folder } else { Kind::Other },
                            url: None,
                        });
                        class.clear();
                        res_mime.clear();
                        if is_empty {
                            if let Some(c) = cur.take() {
                                out.push(c);
                            }
                        }
                    }
                    "res" => {
                        res_buf.clear();
                        if res_mime.is_empty() {
                            res_mime = e
                                .attributes()
                                .flatten()
                                .find(|a| local(a.key.as_ref()) == "protocolInfo")
                                .map(|a| unesc(&a.value))
                                .unwrap_or_default();
                        }
                        field = n;
                    }
                    "title" => {
                        title_buf.clear();
                        field = n;
                    }
                    _ => field = n,
                }
            }
            Ok(XEvent::Text(t)) => {
                let v = unesc(&t);
                match field.as_str() {
                    "title" => title_buf.push_str(&v),
                    "class" => class.push_str(v.trim()),
                    "res" => res_buf.push_str(&v),
                    _ => {}
                }
            }
            Ok(XEvent::GeneralRef(g)) => {
                let c = entity(&g);
                match field.as_str() {
                    "title" => title_buf.push_str(&c),
                    "res" => res_buf.push_str(&c),
                    _ => {}
                }
            }
            Ok(XEvent::End(e)) => {
                let n = local(e.name().as_ref());
                if let Some(c) = cur.as_mut() {
                    match n.as_str() {
                        "title" if c.title.is_empty() => c.title = title_buf.trim().to_string(),
                        "res" if c.url.is_none() && !res_buf.trim().is_empty() => c.url = Some(res_buf.trim().to_string()),
                        "container" | "item" => {
                            if c.kind != Kind::Folder {
                                let probe = format!("{} {}", class.to_lowercase(), res_mime.to_lowercase());
                                c.kind = if probe.contains("video") {
                                    Kind::Video
                                } else if probe.contains("audio") {
                                    Kind::Audio
                                } else if probe.contains("image") {
                                    Kind::Image
                                } else {
                                    Kind::Other
                                };
                            }
                            if let Some(done) = cur.take() {
                                out.push(done);
                            }
                        }
                        _ => {}
                    }
                }
                field.clear();
            }
            Ok(XEvent::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

// ───────────── 對外 API ─────────────

/// 搜尋區網中的媒體伺服器（約 3 秒）
pub fn discover() -> Vec<Server> {
    discover_for(&["urn:schemas-upnp-org:device:MediaServer:1", "urn:schemas-upnp-org:service:ContentDirectory:1"], "ContentDirectory")
}

/// 搜尋可投放的電視／播放器（MediaRenderer 的 AVTransport）
pub fn discover_renderers() -> Vec<Server> {
    discover_for(&["urn:schemas-upnp-org:device:MediaRenderer:1", "urn:schemas-upnp-org:service:AVTransport:1"], "AVTransport")
}

fn discover_for(sts: &[&str], want: &str) -> Vec<Server> {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else { return Vec::new() };
    sock.set_read_timeout(Some(Duration::from_millis(300))).ok();
    let msg = |st: &str| {
        format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {st}\r\nUSER-AGENT: AmberPlayer/0.1 UPnP/1.1\r\n\r\n")
    };
    for st in sts {
        for _ in 0..2 {
            let _ = sock.send_to(msg(st).as_bytes(), "239.255.255.250:1900");
        }
    }
    let mut locations: Vec<String> = Vec::new();
    let end = Instant::now() + Duration::from_millis(3000);
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]);
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("location") {
                        let v = v.trim().to_string();
                        if !locations.contains(&v) {
                            locations.push(v);
                        }
                    }
                }
            }
        }
    }
    let mut servers: Vec<Server> = Vec::new();
    for loc in locations {
        if let Some(s) = describe_for(&loc, want) {
            if !servers.iter().any(|x| x.control == s.control) {
                servers.push(s);
            }
        }
    }
    servers
}

/// 讀取裝置描述
#[allow(dead_code)]
pub fn describe(location: &str) -> Option<Server> {
    describe_for(location, "ContentDirectory")
}

fn describe_for(location: &str, want: &str) -> Option<Server> {
    let xml = http("GET", location, &[], "").ok()?;
    let (name, service, ctrl, base) = parse_description_for(&xml, want)?;
    let base = base.filter(|b| b.starts_with("http")).unwrap_or_else(|| location.to_string());
    let mut sink = String::new();
    if want == "AVTransport" {
        if let Some((_, cm_service, cm_ctrl, _)) = parse_description_for(&xml, "ConnectionManager") {
            sink = sink_protocols(&resolve(&base, &cm_ctrl), &cm_service);
        }
    }
    Some(Server { name: if name.is_empty() { location.to_string() } else { name }, control: resolve(&base, &ctrl), service, sink })
}

/// 問電視能收哪些格式（GetProtocolInfo 的 Sink）；問不到回空字串
fn sink_protocols(control: &str, service: &str) -> String {
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <s:Body><u:GetProtocolInfo xmlns:u=\"{service}\"></u:GetProtocolInfo></s:Body></s:Envelope>"
    );
    let soap = format!("\"{service}#GetProtocolInfo\"");
    http("POST", control, &[("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPACTION", &soap)], &body).map(|x| parse_sink(&x)).unwrap_or_default()
}

/// 從 GetProtocolInfo 的回應取出 Sink 內容（小寫）
pub fn parse_sink(xml: &str) -> String {
    let lower = xml.to_ascii_lowercase();
    let Some(a) = lower.find("<sink") else { return String::new() };
    let Some(open) = lower[a..].find('>') else { return String::new() };
    let start = a + open + 1;
    let Some(len) = lower[start..].find("</sink>") else { return String::new() };
    lower[start..start + len].trim().to_string()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// 呼叫 AVTransport 動作（SetAVTransportURI、Play、Pause、Stop、Seek…）
pub fn av_action(r: &Server, action: &str, args: &[(&str, &str)]) -> Result<String, String> {
    let mut inner = String::from("<InstanceID>0</InstanceID>");
    for (k, v) in args {
        inner.push_str(&format!("<{k}>{}</{k}>", xml_escape(v)));
    }
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <s:Body><u:{action} xmlns:u=\"{}\">{inner}</u:{action}></s:Body></s:Envelope>",
        r.service
    );
    let soap = format!("\"{}#{action}\"", r.service);
    http("POST", &r.control, &[("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPACTION", &soap)], &body)
}

/// 投放用的 DIDL-Lite 中繼資料
pub fn didl_for(title: &str, url: &str, mime: &str) -> String {
    didl_with(title, url, mime, "*")
}

/// features：protocolInfo 的第四欄（直接播用 "*"，轉檔串流要標明不能跳轉）
pub fn didl_with(title: &str, url: &str, mime: &str, features: &str) -> String {
    let kind = if mime.starts_with("audio") { "object.item.audioItem.musicTrack" } else { "object.item.videoItem" };
    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\">\
         <item id=\"1\" parentID=\"0\" restricted=\"1\"><dc:title>{}</dc:title><upnp:class>{kind}</upnp:class>\
         <res protocolInfo=\"http-get:*:{mime}:{features}\">{}</res></item></DIDL-Lite>",
        xml_escape(title),
        xml_escape(url)
    )
}

/// 列出資料夾內容（object_id "0" 為根目錄）
pub fn browse(server: &Server, object_id: &str) -> Result<Vec<Entry>, String> {
    let mut all = Vec::new();
    let mut start = 0usize;
    let action = format!("\"{}#Browse\"", server.service);
    loop {
        let body = format!(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
             <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
             <s:Body><u:Browse xmlns:u=\"{}\"><ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag>\
             <Filter>*</Filter><StartingIndex>{start}</StartingIndex><RequestedCount>200</RequestedCount><SortCriteria></SortCriteria>\
             </u:Browse></s:Body></s:Envelope>",
            server.service,
            xml_escape(object_id)
        );
        let resp = http(
            "POST",
            &server.control,
            &[("Content-Type", "text/xml; charset=\"utf-8\""), ("SOAPACTION", &action)],
            &body,
        )?;
        let (didl, num, total) = parse_browse_response(&resp);
        let items = parse_didl(&didl);
        let got = items.len().max(num);
        all.extend(items);
        start += got;
        if got == 0 || start >= total || start >= 5000 {
            break;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESC: &str = r#"<?xml version="1.0"?><root xmlns="urn:schemas-upnp-org:device-1-0"><device>
<friendlyName>家用 NAS &amp; 媒體</friendlyName><serviceList>
<service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType><controlURL>/cm</controlURL></service>
<service><serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>ctl/ContentDir</controlURL></service>
</serviceList></device></root>"#;

    const SOAP: &str = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><u:BrowseResponse xmlns:u="urn:schemas-upnp-org:service:ContentDirectory:1"><Result>&lt;DIDL-Lite xmlns=&quot;urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/&quot; xmlns:dc=&quot;http://purl.org/dc/elements/1.1/&quot; xmlns:upnp=&quot;urn:schemas-upnp-org:metadata-1-0/upnp/&quot;&gt;&lt;container id=&quot;64&quot; parentID=&quot;0&quot;&gt;&lt;dc:title&gt;影片 &amp;amp; 動畫&lt;/dc:title&gt;&lt;upnp:class&gt;object.container.storageFolder&lt;/upnp:class&gt;&lt;/container&gt;&lt;item id=&quot;64$1&quot; parentID=&quot;64&quot;&gt;&lt;dc:title&gt;第 01 話&lt;/dc:title&gt;&lt;upnp:class&gt;object.item.videoItem&lt;/upnp:class&gt;&lt;res protocolInfo=&quot;http-get:*:video/x-matroska:*&quot;&gt;http://192.168.1.5:8200/MediaItems/1.mkv&lt;/res&gt;&lt;/item&gt;&lt;/DIDL-Lite&gt;</Result><NumberReturned>2</NumberReturned><TotalMatches>2</TotalMatches><UpdateID>1</UpdateID></u:BrowseResponse></s:Body></s:Envelope>"#;

    #[test]
    fn description() {
        let (n, s, c, b) = parse_description(DESC).unwrap();
        assert_eq!(n, "家用 NAS & 媒體");
        assert!(s.contains("ContentDirectory"));
        assert_eq!(c, "ctl/ContentDir");
        assert!(b.is_none());
        assert_eq!(resolve("http://192.168.1.5:8200/rootDesc.xml", &c), "http://192.168.1.5:8200/ctl/ContentDir");
        assert_eq!(resolve("http://h:1/a/b.xml", "/x"), "http://h:1/x");
    }

    #[test]
    fn browse_parse() {
        let (didl, num, total) = parse_browse_response(SOAP);
        assert_eq!((num, total), (2, 2));
        let e = parse_didl(&didl);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].kind, Kind::Folder);
        assert_eq!(e[0].title, "影片 & 動畫");
        assert_eq!(e[0].id, "64");
        assert_eq!(e[1].kind, Kind::Video);
        assert_eq!(e[1].title, "第 01 話");
        assert_eq!(e[1].id, "64$1");
        assert_eq!(e[1].url.as_deref(), Some("http://192.168.1.5:8200/MediaItems/1.mkv"));
    }

    #[test]
    fn chunked() {
        assert_eq!(dechunk(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n"), b"Wikipedia");
    }
}
