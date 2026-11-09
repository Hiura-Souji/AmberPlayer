//! IPTV：讀 m3u／m3u8 頻道清單（#EXTINF 的 group-title、tvg-logo、名稱），
//! 依群組列在右鍵選單，同時載入播放清單方便上下切台。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub name: String,
    pub group: String,
    pub url: String,
}

static LIST: Mutex<Vec<Channel>> = Mutex::new(Vec::new());

fn attr(line: &str, key: &str) -> Option<String> {
    let pat = format!("{key}=\"");
    let i = line.find(&pat)? + pat.len();
    let j = line[i..].find('"')?;
    Some(line[i..i + j].to_string())
}

/// 解析 m3u 文字
pub fn parse(text: &str) -> Vec<Channel> {
    let mut out = Vec::new();
    let mut name = String::new();
    let mut group = String::new();
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        if line.is_empty() {
            continue;
        }
        if let Some(info) = line.strip_prefix("#EXTINF") {
            group = attr(info, "group-title").unwrap_or_default();
            // 名稱是第一個「不在引號內」的逗號之後
            let mut inq = false;
            let mut cut = None;
            for (i, c) in info.char_indices() {
                match c {
                    '"' => inq = !inq,
                    ',' if !inq && cut.is_none() => cut = Some(i),
                    _ => {}
                }
            }
            name = cut.map(|i| info[i + 1..].trim().to_string()).unwrap_or_default();
            if name.is_empty() {
                name = attr(info, "tvg-name").unwrap_or_default();
            }
        } else if let Some(g) = line.strip_prefix("#EXTGRP:") {
            group = g.trim().to_string();
        } else if !line.starts_with('#') {
            let n = if name.is_empty() { line.rsplit('/').next().unwrap_or(line).to_string() } else { name.clone() };
            out.push(Channel { name: n, group: group.clone(), url: line.to_string() });
            name.clear();
        }
    }
    out
}

pub fn channels() -> Vec<Channel> {
    LIST.lock().map(|g| g.clone()).unwrap_or_default()
}

/// 依群組整理（保持清單中的順序）
pub fn groups() -> Vec<(String, Vec<(usize, Channel)>)> {
    let mut out: Vec<(String, Vec<(usize, Channel)>)> = Vec::new();
    for (i, c) in channels().into_iter().enumerate() {
        let g = if c.group.is_empty() { tr("iptv.ungrouped") } else { c.group.clone() };
        match out.iter_mut().find(|(n, _)| *n == g) {
            Some((_, v)) => v.push((i, c)),
            None => out.push((g, vec![(i, c)])),
        }
    }
    out
}

fn read_source(src: &str) -> Result<String, String> {
    if src.starts_with("http://") || src.starts_with("https://") {
        let b = crate::http::download(src)?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    } else {
        let b = std::fs::read(src).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
}

/// 載入頻道清單（檔案或網址）
pub fn load(src: &str) {
    let src = src.trim().to_string();
    if src.is_empty() {
        return;
    }
    mpv().cmd(&["show-text", &tr("iptv.loading"), "2000"]);
    std::thread::spawn(move || match read_source(&src) {
        Ok(t) => {
            let list = parse(&t);
            if list.is_empty() {
                mpv().cmd(&["show-text", &tr("iptv.empty"), "4000"]);
                return;
            }
            appcfg::set_ext("iptv_list", &src);
            let n = list.len();
            if let Ok(mut g) = LIST.lock() {
                *g = list.clone();
            }
            // 放進播放清單（第一台開始播），用頻道名稱當標題
            let m = mpv();
            for (i, c) in list.iter().enumerate().take(3000) {
                let opts = format!("force-media-title={}", c.name.replace(',', "，"));
                let mode = if i == 0 { "replace" } else { "append" };
                let _ = m.command(&["loadfile", &c.url, mode, "-1", &opts]);
            }
            m.cmd(&["show-text", &trf("iptv.loaded", &[&n.to_string()]), "4000"]);
        }
        Err(e) => mpv().cmd(&["show-text", &trf("iptv.fail", &[&e]), "5000"]),
    });
}

pub fn open_file() {
    let f = crate::app::file_dialog(&["M3U\0", "*.m3u;*.m3u8;*.txt\0"], false);
    if let Some(p) = f.first() {
        load(p);
    }
}

pub fn open_clipboard() {
    let t = crate::util::clipboard_text(crate::app::hmain());
    match crate::util::extract_urls(&t).into_iter().next() {
        Some(u) => load(&u),
        None => mpv().cmd(&["show-text", &tr("iptv.no_url"), "3000"]),
    }
}

/// 啟動時讀回上次的清單（只讀不播）
pub fn init() {
    let src = appcfg::ext("iptv_list", "");
    if src.is_empty() || src.starts_with("http") {
        return;
    }
    if let Ok(t) = read_source(&src) {
        if let Ok(mut g) = LIST.lock() {
            *g = parse(&t);
        }
    }
}

pub fn reload() {
    let src = appcfg::ext("iptv_list", "");
    load(&src);
}

pub fn play(i: usize) {
    let m = mpv();
    // 播放清單裡有就直接跳過去，沒有就單獨播
    let list = m.get_node("playlist").unwrap_or_default();
    let Some(c) = channels().get(i).cloned() else { return };
    if let Some(pos) = list.as_array().iter().position(|e| e.get("filename").and_then(|n| n.as_str()) == Some(c.url.as_str())) {
        m.cmd(&["playlist-play-index", &pos.to_string()]);
    } else {
        let _ = m.command(&["loadfile", &c.url, "replace", "-1", &format!("force-media-title={}", c.name.replace(',', "，"))]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn m3u() {
        let t = "#EXTM3U\n#EXTINF:-1 tvg-id=\"a\" tvg-logo=\"x,y.png\" group-title=\"新聞\",公視, 新聞台\nhttp://a/1.m3u8\n#EXTINF:-1,Music\n#EXTGRP:音樂\nhttp://b/2\nhttp://c/3.ts\n";
        let l = super::parse(t);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].name, "公視, 新聞台");
        assert_eq!(l[0].group, "新聞");
        assert_eq!(l[1].group, "音樂");
        assert_eq!(l[2].name, "3.ts");
    }
}
