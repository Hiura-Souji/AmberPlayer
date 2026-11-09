//! 網路影片的播放清單展開：
//! - B 站：用官方 API 讀分 P（pages）與合集（ugc_season），整串放進播放清單，從目前這集接著播
//! - 其他網站網址帶 list=（YouTube 播放清單等）：yt-dlp --flat-playlist 取得清單
//!
//! 只有在播放清單只有這一個網址時才展開，切到清單裡的其他集不會重複展開。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::trf;

pub fn enabled() -> bool {
    appcfg::ext_on("net_playlist", true)
}

pub fn toggle() {
    let on = !enabled();
    appcfg::set_ext("net_playlist", if on { "yes" } else { "no" });
}

/// （網址, 標題）清單，與目前這一集的位置
type List = (Vec<(String, String)>, usize);

fn bvid_of(url: &str) -> Option<String> {
    let i = url.find("BV")?;
    let id: String = url[i..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (id.len() == 12).then_some(id)
}

fn query_param(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string()))
}

fn bili(url: &str) -> Result<Option<List>, String> {
    let Some(bv) = bvid_of(url) else { return Ok(None) };
    let api = format!("https://api.bilibili.com/x/web-interface/view?bvid={bv}");
    let mut jar = crate::http::Jar::default();
    let headers = vec![
        "User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36".to_string(),
        "Referer: https://www.bilibili.com/".to_string(),
    ];
    let r = crate::http::request("GET", &api, &headers, None, &mut jar)?;
    let j = crate::json::parse(&r.body).ok_or("bad json")?;
    let data = j.get("data");
    // 合集優先（整個系列）；沒有合集再看分 P
    let eps: Vec<(String, String)> = data
        .path("ugc_season/sections")
        .arr()
        .iter()
        .flat_map(|sec| sec.get("episodes").arr().iter())
        .filter_map(|e| {
            let b = e.get("bvid").str();
            (!b.is_empty()).then(|| (format!("https://www.bilibili.com/video/{b}"), e.get("title").str()))
        })
        .collect();
    if eps.len() > 1 {
        let cur = eps.iter().position(|(u, _)| u.ends_with(&bv)).unwrap_or(0);
        // 合集裡某一集本身也有分 P 時只取第一 P（少見）
        return Ok(Some((eps, cur)));
    }
    let pages = data.get("pages").arr();
    if pages.len() > 1 {
        let list: Vec<(String, String)> = pages
            .iter()
            .map(|p| {
                let n = p.get("page").num() as i64;
                (format!("https://www.bilibili.com/video/{bv}?p={n}"), format!("P{n} {}", p.get("part").str()))
            })
            .collect();
        let cur = query_param(url, "p").and_then(|p| p.parse::<usize>().ok()).map(|p| p.saturating_sub(1)).unwrap_or(0);
        return Ok(Some((list, cur.min(pages.len() - 1))));
    }
    Ok(None)
}

fn ytdlp_list(url: &str) -> Result<Option<List>, String> {
    use crate::update::Hidden;
    let exe = crate::update::ytdlp_path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| "yt-dlp".into());
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["-J", "--flat-playlist", "--yes-playlist", "--no-warnings"]);
    if let Some(p) = appcfg::proxy_url() {
        cmd.args(["--proxy", &p]);
    }
    let out = cmd.arg(url).creation_flags_hidden().output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let j = crate::json::parse(&text).ok_or("yt-dlp")?;
    if j.get("_type").str() != "playlist" {
        return Ok(None);
    }
    let list: Vec<(String, String)> = j
        .get("entries")
        .arr()
        .iter()
        .filter_map(|e| {
            let mut u = e.get("url").str();
            if u.is_empty() {
                u = e.get("webpage_url").str();
            }
            if u.is_empty() {
                return None;
            }
            if !u.contains("://") && (url.contains("youtube.com") || url.contains("youtu.be")) {
                u = format!("https://www.youtube.com/watch?v={u}");
            }
            Some((u, e.get("title").str()))
        })
        .collect();
    if list.len() < 2 {
        return Ok(None);
    }
    let vid = query_param(url, "v");
    let cur = vid.and_then(|v| list.iter().position(|(u, _)| u.contains(&v))).unwrap_or(0);
    Ok(Some((list, cur)))
}

/// 檔案載入後呼叫
pub fn on_file_loaded() {
    if !enabled() {
        return;
    }
    let m = mpv();
    if m.get_i64("playlist-count").unwrap_or(0) != 1 {
        return;
    }
    let Some(url) = m.get_str("path") else { return };
    if !url.starts_with("http") || crate::bahamut::active() {
        return;
    }
    let is_bili = url.contains("bilibili.com/video/") || url.contains("b23.tv");
    let has_list = url.contains("list=");
    if !is_bili && !has_list {
        return;
    }
    std::thread::spawn(move || {
        let r = if is_bili { bili(&url) } else { ytdlp_list(&url) };
        match r {
            Ok(Some((list, cur))) => apply(&url, list, cur),
            Ok(None) => {}
            Err(e) => mpv().cmd(&["show-text", &trf("nl.fail", &[&e]), "3000"]),
        }
    });
}

fn opts(title: &str) -> String {
    let t = title.replace([',', '\n', '\r'], " ");
    format!("force-media-title=%{}%{}", t.len(), t)
}

/// 把清單放進播放清單：目前這一集保持在播放，前面的集數插到它前面，後面的接在後面
fn apply(url: &str, list: Vec<(String, String)>, cur: usize) {
    let m = mpv();
    // 期間使用者換了檔案就不動
    if m.get_str("path").as_deref() != Some(url) || m.get_i64("playlist-count").unwrap_or(0) != 1 {
        return;
    }
    let p = m.get_i64("playlist-pos").unwrap_or(0).max(0);
    // 一次載入整份清單（逐筆 loadfile 幾千次會讓播放清單連續變動幾千次，介面卡住）
    let after = &list[(cur + 1).min(list.len())..];
    let before = &list[..cur.min(list.len())];
    let ok_after = after.is_empty() || load_list(after, &["append"]);
    if !ok_after {
        for (u, t) in after {
            let _ = m.command(&["loadfile", u, "append", "-1", &opts(t)]);
        }
    }
    if !before.is_empty() && !load_list(before, &["insert-at", &p.to_string()]) {
        for (u, t) in before {
            let _ = m.command(&["loadfile", u, "append", "-1", &opts(t)]);
        }
        let n = m.get_i64("playlist-count").unwrap_or(0);
        for j in 0..before.len() as i64 {
            let _ = m.command(&["playlist-move", &(n - before.len() as i64 + j).to_string(), &(p + j).to_string()]);
        }
    }
    m.cmd(&["show-text", &trf("nl.added", &[&list.len().to_string()]), "3000"]);
}

/// 寫成暫存 m3u 後用 loadlist 一次載入（標題寫在 #EXTINF）
fn load_list(items: &[(String, String)], flags: &[&str]) -> bool {
    let mut text = String::from("#EXTM3U\n");
    for (u, t) in items {
        text.push_str(&format!("#EXTINF:-1,{}\n{}\n", t.replace(['\r', '\n'], " "), u));
    }
    let dir = std::env::temp_dir().join(format!("amber-pl-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("netlist-{}.m3u8", items.len()));
    if std::fs::write(&path, text).is_err() {
        return false;
    }
    let p = path.to_string_lossy().to_string();
    let mut args = vec!["loadlist", p.as_str()];
    args.extend_from_slice(flags);
    let ok = crate::app::mpv().command(&args).is_ok();
    let _ = std::fs::remove_file(&path);
    ok
}
