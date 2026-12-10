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
                let low = rest.to_ascii_lowercase();
                // 刪除 Cookie 的寫法：Max-Age=0／負值、過期日在 1970 年、值為空或 deleted
                let expired = low.contains("max-age=0") || low.contains("max-age=-") || low.contains("1970") || v.is_empty() || v == "deleted";
                if expired {
                    self.map.remove(&k);
                } else {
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
}
