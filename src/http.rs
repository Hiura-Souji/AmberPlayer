//! 簡單的 HTTPS 用戶端（WinHTTP），自己管理 Cookie。給動畫瘋等需要登入的網站用。

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

pub const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 依網域分開的 Cookie（這裡只用在 *.gamer.com.tw，所以不分路徑）
#[derive(Default, Clone)]
pub struct Jar {
    pub map: BTreeMap<String, String>,
    /// 伺服器這次給的到期時間（Unix 秒）。只有回應裡看得到期限的 Cookie 才有；沒寫期限的不會出現在這裡
    pub exp: BTreeMap<String, u64>,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Set-Cookie 的到期時間：Max-Age 優先，其次 Expires（「Wed, 21 Oct 2026 07:28:00 GMT」或「21-Oct-2026」）
fn cookie_expiry(set_cookie: &str, now: u64) -> Option<u64> {
    let mut expires = None;
    for attr in set_cookie.split(';').skip(1) {
        let Some((k, v)) = attr.trim().split_once('=') else { continue };
        match k.trim().to_ascii_lowercase().as_str() {
            "max-age" => {
                if let Ok(n) = v.trim().parse::<i64>() {
                    return Some(if n <= 0 { 0 } else { now + n as u64 });
                }
            }
            // 看不懂的日期格式：寫 1970 年的仍然當成刪除
            "expires" => expires = http_date(v.trim()).or_else(|| v.contains("1970").then_some(0)),
            _ => {}
        }
    }
    expires
}

/// HTTP 日期轉成 Unix 秒（只處理 GMT）
fn http_date(s: &str) -> Option<u64> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (mut day, mut month, mut year, mut hms) = (None, None, None, None);
    for t in s.split([' ', ',', '-']).filter(|t| !t.is_empty()) {
        let low = t.to_ascii_lowercase();
        if t.contains(':') {
            let p: Vec<u64> = t.split(':').filter_map(|x| x.parse().ok()).collect();
            if p.len() == 3 {
                hms = Some(p[0] * 3600 + p[1] * 60 + p[2]);
            }
        } else if let Some(m) = MONTHS.iter().position(|m| low.starts_with(m)) {
            month = Some(m as i64 + 1);
        } else if let Ok(n) = t.parse::<i64>() {
            if day.is_none() && (1..=31).contains(&n) {
                day = Some(n);
            } else if year.is_none() {
                // 兩位數的年份：70 以後是 19xx，其餘是 20xx
                year = Some(if n < 70 { n + 2000 } else if n < 100 { n + 1900 } else { n });
            }
        }
    }
    let (d, m, y) = (day?, month?, year?);
    // 西元日期換成從 1970-01-01 起算的天數
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    if days < 0 {
        return Some(0);
    }
    Some(days as u64 * 86400 + hms.unwrap_or(0))
}

impl Jar {
    pub fn header(&self) -> String {
        self.map.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")
    }
    pub fn parse_header(s: &str) -> Jar {
        let mut j = Jar::default();
        for part in s.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if !k.trim().is_empty() {
                    j.map.insert(k.trim().to_string(), v.trim().to_string());
                }
            }
        }
        j
    }
    fn absorb(&mut self, raw_headers: &str) {
        for line in raw_headers.lines() {
            let Some(rest) = line.strip_prefix("Set-Cookie:").or_else(|| line.strip_prefix("set-cookie:")) else { continue };
            let first = rest.split(';').next().unwrap_or("").trim();
            if let Some((k, v)) = first.split_once('=') {
                let (k, v) = (k.trim().to_string(), v.trim().to_string());
                let now = now_secs();
                let exp = cookie_expiry(rest, now);
                // 刪除 Cookie 的寫法：Max-Age=0／負值、過期日已經過了（通常寫 1970 年）、值為空或 deleted
                let expired = exp.is_some_and(|t| t <= now) || v.is_empty() || v == "deleted";
                if expired {
                    self.map.remove(&k);
                    self.exp.remove(&k);
                } else {
                    match exp {
                        Some(t) => self.exp.insert(k.clone(), t),
                        None => self.exp.remove(&k),
                    };
                    self.map.insert(k, v);
                }
            }
        }
    }
}

pub struct Resp {
    pub status: u32,
    pub body: String,
    pub bytes: Vec<u8>,
}

struct H(*mut c_void);
impl Drop for H {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// 送出請求；headers 為「名稱: 值」，body 有值時為 POST
pub fn request(method: &str, url: &str, headers: &[String], body: Option<&[u8]>, jar: &mut Jar) -> Result<Resp, String> {
    request_ex(method, url, headers, body, jar, None)
}

/// 同 request，可回報下載進度（已收到, 總長；總長未知為 0）
pub fn request_ex(method: &str, url: &str, headers: &[String], body: Option<&[u8]>, jar: &mut Jar, progress: Option<&dyn Fn(u64, u64)>) -> Result<Resp, String> {
    request_sink(method, url, headers, body, jar, progress, None)
}

/// sink：直接寫進檔案（幾百 MB 的檔案不放在記憶體）
fn request_sink(method: &str, url: &str, headers: &[String], body: Option<&[u8]>, jar: &mut Jar, progress: Option<&dyn Fn(u64, u64)>, mut sink: Option<&mut dyn std::io::Write>) -> Result<Resp, String> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("bad url: {url}"));
    };
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(if secure { 443 } else { 80 })),
        None => (hostport, if secure { 443 } else { 80 }),
    };
    // 標頭裡有 User-Agent 就用它（例如 OpenSubtitles 要求填應用程式名稱）
    let ua_hdr = headers.iter().find_map(|h| h.strip_prefix("User-Agent:").map(|v| v.trim().to_string()));
    let headers: Vec<String> = headers.iter().filter(|h| !h.starts_with("User-Agent:")).cloned().collect();
    let ua = ua_hdr.unwrap_or_else(|| UA.to_string());
    unsafe {
        // 有設定代理伺服器就使用，否則用系統設定（VPN 不需要設定）
        let session = match crate::appcfg::proxy_hostport() {
            Some(p) => H(WinHttpOpen(w(&ua).as_ptr(), WINHTTP_ACCESS_TYPE_NAMED_PROXY, w(&p).as_ptr(), w("<local>").as_ptr(), 0)),
            None => H(WinHttpOpen(w(&ua).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0)),
        };
        if session.0.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        WinHttpSetTimeouts(session.0, 10000, 10000, 15000, 20000);
        let conn = H(WinHttpConnect(session.0, w(host).as_ptr(), port, 0));
        if conn.0.is_null() {
            return Err(format!("connect {host} failed"));
        }
        let req = H(WinHttpOpenRequest(conn.0, w(method).as_ptr(), w(path).as_ptr(), null(), null(), null(), if secure { WINHTTP_FLAG_SECURE } else { 0 }));
        if req.0.is_null() {
            return Err("open request failed".into());
        }
        // 自己處理 Cookie
        let disable: u32 = WINHTTP_DISABLE_COOKIES;
        WinHttpSetOption(req.0, WINHTTP_OPTION_DISABLE_FEATURE, &disable as *const _ as *const c_void, 4);
        let mut all = headers.to_vec();
        if !jar.map.is_empty() {
            all.push(format!("Cookie: {}", jar.header()));
        }
        let hs = w(&all.join("\r\n"));
        let (bp, bl) = match body {
            Some(b) => (b.as_ptr() as *const c_void, b.len() as u32),
            None => (null(), 0),
        };
        if WinHttpSendRequest(req.0, hs.as_ptr(), u32::MAX, bp, bl, bl, 0) == 0 {
            return Err(format!("send failed ({})", windows_sys::Win32::Foundation::GetLastError()));
        }
        if WinHttpReceiveResponse(req.0, null_mut()) == 0 {
            return Err(format!("no response ({})", windows_sys::Win32::Foundation::GetLastError()));
        }
        let mut status: u32 = 0;
        let mut len: u32 = 4;
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut status as *mut u32 as *mut c_void, &mut len, null_mut());
        // 原始標頭（取 Set-Cookie）
        let mut size: u32 = 0;
        WinHttpQueryHeaders(req.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), null_mut(), &mut size, null_mut());
        if size > 0 {
            let mut buf = vec![0u16; size as usize / 2 + 1];
            if WinHttpQueryHeaders(req.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), buf.as_mut_ptr() as *mut c_void, &mut size, null_mut()) != 0 {
                let raw = String::from_utf16_lossy(&buf[..size as usize / 2]);
                jar.absorb(&raw);
            }
        }
        let mut total: u64 = 0;
        if progress.is_some() {
            let mut cl = [0u16; 32];
            let mut sz: u32 = 64;
            if WinHttpQueryHeaders(req.0, WINHTTP_QUERY_CONTENT_LENGTH, null(), cl.as_mut_ptr() as *mut c_void, &mut sz, null_mut()) != 0 {
                total = String::from_utf16_lossy(&cl[..sz as usize / 2]).trim().parse().unwrap_or(0);
            }
        }
        let mut out = Vec::new();
        let mut got: usize = 0;
        let mut last_report = 0usize;
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req.0, &mut avail) == 0 || avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, chunk.as_mut_ptr() as *mut c_void, avail, &mut read) == 0 || read == 0 {
                break;
            }
            got += read as usize;
            match sink.as_mut() {
                // 轉址（3xx）的內容不寫進檔案
                Some(w) if status < 300 => w.write_all(&chunk[..read as usize]).map_err(|e| e.to_string())?,
                _ => out.extend_from_slice(&chunk[..read as usize]),
            }
            if let Some(p) = progress {
                if got - last_report > 256 * 1024 {
                    last_report = got;
                    p(got as u64, total);
                }
            }
            // 一般請求最多 512 MB；下載檔案（AI 模型有 547 MB）放寬到 2 GB
            let cap = if progress.is_some() { 2048 } else { 512 } * 1024 * 1024;
            if out.len() > cap {
                break;
            }
        }
        // 伺服器說了大小卻沒收完（斷線、被截斷）：當成失敗，不要存成殘缺檔
        if total > 0 && (got as u64) < total && status < 300 {
            return Err(format!("download incomplete ({got} / {total} bytes)"));
        }
        Ok(Resp { status, body: String::from_utf8_lossy(&out).into_owned(), bytes: out })
    }
}

/// 下載檔案（會跟隨轉址），回傳內容
pub fn download(url: &str) -> Result<Vec<u8>, String> {
    let mut jar = Jar::default();
    let r = request("GET", url, &["Accept: */*".into()], None, &mut jar)?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(r.bytes)
}

/// 下載到檔案（邊下載邊寫，不佔記憶體）並回報進度；會跟隨轉址
pub fn download_to_file(url: &str, path: &std::path::Path, progress: &dyn Fn(u64, u64)) -> Result<(), String> {
    let mut jar = Jar::default();
    let mut f = std::fs::File::create(path).map_err(|e| e.to_string())?;
    // WinHTTP 會自動跟隨轉址（GitHub → release-assets）
    let r = request_sink("GET", url, &["Accept: */*".into()], None, &mut jar, Some(progress), Some(&mut f))?;
    if r.status >= 300 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(())
}

/// 下載檔案並回報進度
pub fn download_progress(url: &str, headers: &[String], progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    let mut jar = Jar::default();
    let mut hs: Vec<String> = vec!["Accept: */*".into()];
    hs.extend_from_slice(headers);
    let r = request_ex("GET", url, &hs, None, &mut jar, Some(progress))?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(r.bytes)
}

/// GitHub API（JSON）
pub fn github_api(url: &str) -> Result<String, String> {
    let mut jar = Jar::default();
    let r = request("GET", url, &["Accept: application/vnd.github+json".into()], None, &mut jar)?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(r.body)
}

/// 網址參數編碼（UTF-8 百分比編碼）
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::Jar;

    #[test]
    fn jar_rotates_and_deletes() {
        let mut j = Jar::parse_header("BAHARUNE=old; BAHAENUR=e; X=1");
        j.absorb("HTTP/1.1 200 OK\r\nSet-Cookie: BAHARUNE=new; path=/; domain=.gamer.com.tw\r\nSet-Cookie: X=gone; expires=Thu, 01 Jan 1970 00:00:00 GMT\r\n");
        assert_eq!(j.map.get("BAHARUNE").map(String::as_str), Some("new"));
        assert!(!j.map.contains_key("X"));
        assert_eq!(j.map.get("BAHAENUR").map(String::as_str), Some("e"));
    }

    #[test]
    fn cookie_expiry_from_server() {
        use super::{cookie_expiry, http_date};
        // 2026-12-29 00:00:00 GMT
        assert_eq!(http_date("Tue, 29 Dec 2026 00:00:00 GMT"), Some(1798502400));
        assert_eq!(http_date("Tue, 29-Dec-2026 00:00:00 GMT"), Some(1798502400));
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(http_date("soon"), None);
        // Max-Age 優先於 Expires；沒寫期限的是 None
        assert_eq!(cookie_expiry("A=1; expires=Tue, 29 Dec 2026 00:00:00 GMT; Max-Age=60; path=/", 1000), Some(1060));
        assert_eq!(cookie_expiry("A=1; path=/; expires=Tue, 29-Dec-2026 00:00:00 GMT", 1000), Some(1798502400));
        assert_eq!(cookie_expiry("A=1; path=/; HttpOnly", 1000), None);
        assert_eq!(cookie_expiry("A=1; Max-Age=0", 1000), Some(0));

        let mut j = Jar::parse_header("OLD=1");
        j.absorb("Set-Cookie: KEEP=v; Max-Age=3600\r\nSet-Cookie: SESSION=s; path=/\r\nSet-Cookie: OLD=x; expires=Wed, 01-Jan-2020 00:00:00 GMT\r\n");
        // 有期限的記下來，沒期限的不記；過期日已經過了＝刪除
        assert!(j.exp.get("KEEP").is_some_and(|t| *t > 1_700_000_000));
        assert!(j.map.contains_key("SESSION") && !j.exp.contains_key("SESSION"));
        assert!(!j.map.contains_key("OLD"));
    }
}
