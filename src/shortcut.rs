//! 捷徑：拖進來或開啟的是 .url（網際網路捷徑，例如 rtsp://… 攝影機）或 .lnk（檔案捷徑）時，
//! 換成捷徑指向的網址或檔案再播放（不然 mpv 會把捷徑檔本身當影片，顯示「格式錯誤」）。

/// 是捷徑就回傳指向的網址／路徑；不是捷徑（或讀不出來）回傳 None
pub fn resolve(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    if lower.contains("://") {
        return None;
    }
    if lower.ends_with(".url") {
        let bytes = std::fs::read(path).ok()?;
        return parse_url(&decode(&bytes));
    }
    if lower.ends_with(".lnk") {
        let bytes = std::fs::read(path).ok()?;
        let target = parse_lnk(&bytes)?;
        // 捷徑指向的又是捷徑（少見）：再解一層
        return Some(resolve(&target).unwrap_or(target));
    }
    None
}

/// .url 可能是 ANSI、UTF-8 或 UTF-16
fn decode(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFF && b[1] == 0xFE {
        let u: Vec<u16> = b[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return String::from_utf16_lossy(&u);
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => from_ansi(b),
    }
}

/// [InternetShortcut] 段落的 URL=
fn parse_url(text: &str) -> Option<String> {
    let mut in_sec = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_sec = l.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        if in_sec {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim().eq_ignore_ascii_case("URL") {
                    let v = v.trim();
                    if v.is_empty() {
                        return None;
                    }
                    // file:///C:/… 換成一般路徑
                    if let Some(p) = v.strip_prefix("file:///") {
                        return Some(pct_decode(p).replace('/', "\\"));
                    }
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// 系統字碼頁（繁中 Windows 是 Big5）
fn from_ansi(b: &[u8]) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    if b.is_empty() {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, std::ptr::null_mut(), 0);
        if n <= 0 {
            return String::from_utf8_lossy(b).into_owned();
        }
        let mut buf = vec![0u16; n as usize];
        MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, buf.as_mut_ptr(), n);
        String::from_utf16_lossy(&buf)
    }
}

/// %20 這類編碼還原
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize)
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes([*b.get(i)?, *b.get(i + 1)?, *b.get(i + 2)?, *b.get(i + 3)?]) as usize)
}

fn cstr(b: &[u8], i: usize) -> Option<String> {
    let s = b.get(i..)?;
    let end = s.iter().position(|&c| c == 0)?;
    Some(from_ansi(&s[..end]))
}

fn wstr(b: &[u8], i: usize) -> Option<String> {
    let mut u = Vec::new();
    let mut j = i;
    loop {
        let c = u16_at(b, j)? as u16;
        if c == 0 {
            break;
        }
        u.push(c);
        j += 2;
    }
    Some(String::from_utf16_lossy(&u))
}

/// Shell Link（.lnk）格式：讀 LinkInfo 的本機路徑或網路路徑
fn parse_lnk(b: &[u8]) -> Option<String> {
    if u32_at(b, 0)? != 0x4C {
        return None;
    }
    let flags = u32_at(b, 0x14)?;
    let mut off = 0x4C;
    if flags & 0x1 != 0 {
        off += 2 + u16_at(b, off)?;
    }
    if flags & 0x2 == 0 {
        return None;
    }
    let li = off;
    let head = u32_at(b, li + 4)?;
    let li_flags = u32_at(b, li + 8)?;
    let suffix = if head >= 0x24 {
        let o = u32_at(b, li + 0x20)?;
        if o > 0 { wstr(b, li + o) } else { None }
    } else {
        None
    }
    .or_else(|| cstr(b, li + u32_at(b, li + 0x18)?))
    .unwrap_or_default();
    // 本機磁碟
    if li_flags & 0x1 != 0 {
        let base = if head >= 0x24 {
            let o = u32_at(b, li + 0x1C)?;
            if o > 0 { wstr(b, li + o) } else { None }
        } else {
            None
        }
        .or_else(|| cstr(b, li + u32_at(b, li + 0x10)?))?;
        let p = format!("{base}{suffix}");
        return (!p.is_empty()).then_some(p);
    }
    // 網路芳鄰（\\NAS\分享\…）
    if li_flags & 0x2 != 0 {
        let net = li + u32_at(b, li + 0x14)?;
        let name = cstr(b, net + u32_at(b, net + 8)?)?;
        let p = if suffix.is_empty() { name } else { format!("{}\\{}", name.trim_end_matches('\\'), suffix) };
        return Some(p);
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn url() {
        let t = "[{000214A0-0000-0000-C000-000000000046}]\r\nProp3=19,11\r\n[InternetShortcut]\r\nIDList=\r\nURL=rtsp://admin:pw@192.168.1.10:554/stream1\r\n";
        assert_eq!(super::parse_url(t).as_deref(), Some("rtsp://admin:pw@192.168.1.10:554/stream1"));
        assert_eq!(super::parse_url("[InternetShortcut]\nURL=file:///C:/v/a%20b.mkv").as_deref(), Some("C:\\v\\a b.mkv"));
    }
}
