//! 外掛字幕／音軌優先：在 on_preloaded hook（比 sub-select.lua 等腳本晚）依 slang／alang 挑選外掛軌道。
//! 例如 movie.tc.ass、movie.jptc.ass、movie.xx.mka：檔名中的語言標籤依 slang／alang 的順序比對，
//! 都沒對上的外掛軌道仍然比內封優先（因為使用者特地放了外掛檔）。

use crate::app::mpv;
use crate::appcfg;
use crate::mpv::Node;

/// 比 sub-select.lua（25～30）晚執行，最後決定
pub const HOOK_PRIORITY: i32 = 60;

pub fn register_hook() {
    mpv().hook_add("on_preloaded", HOOK_PRIORITY);
}

pub fn on_hook(name: &str, id: u64) {
    if name == "on_preloaded" {
        // 外掛 ASS 用到、但系統沒安裝的字型：從字型包連結給 libass
        crate::subfonts::prepare(&[]);
        no_hwdec_for_pictures();
        let c = appcfg::get();
        if c.prefer_external_sub || c.prefer_external_audio {
            if let Some(list) = mpv().get_node("track-list") {
                if c.prefer_external_audio {
                    select(&list, "audio", "aid", &prefs("alang"));
                }
                if c.prefer_external_sub {
                    select(&list, "sub", "sid", &prefs("slang"));
                }
            }
        }
    }
    mpv().hook_continue(id);
}

/// 封面、圖片（mjpeg、png 等）一律用軟體解碼：
/// 「硬體解碼格式」選「全部」時，顯示卡多半解不了圖片格式，會整片黑。只影響這個檔案
fn no_hwdec_for_pictures() {
    let m = mpv();
    let Some(list) = m.get_node("track-list") else { return };
    let vid = m.get_i64("vid");
    let pic = list.as_array().iter().any(|t| {
        t.get("type").and_then(|n| n.as_str()) == Some("video")
            && (vid.is_none() || t.get("id").and_then(|n| n.as_i64()) == vid || t.get("selected").and_then(|n| n.as_bool()) == Some(true))
            && (t.get("albumart").and_then(|n| n.as_bool()) == Some(true) || t.get("image").and_then(|n| n.as_bool()) == Some(true))
    });
    let has_movie = list.as_array().iter().any(|t| {
        t.get("type").and_then(|n| n.as_str()) == Some("video") && t.get("albumart").and_then(|n| n.as_bool()) != Some(true) && t.get("image").and_then(|n| n.as_bool()) != Some(true)
    });
    if pic && !has_movie {
        let _ = m.set_prop("file-local-options/hwdec", "no");
    }
}

/// slang／alang 清單（小寫）
fn prefs(opt: &str) -> Vec<String> {
    let v = mpv().get_node(opt).unwrap_or_default();
    let mut out: Vec<String> = v.as_array().iter().filter_map(|n| n.as_str().map(|s| s.trim().to_lowercase())).collect();
    if out.is_empty() {
        if let Some(s) = mpv().get_str(opt) {
            out = s.split(',').map(|x| x.trim().to_lowercase()).filter(|x| !x.is_empty()).collect();
        }
    }
    out
}

/// 外掛檔名中「影片主檔名之後、副檔名之前」的各段，例如 movie.tc.ass → ["tc"]，movie.cht&jpn.ass → ["cht&jpn"]
fn file_tags(track: &Node) -> Vec<String> {
    let Some(f) = track.get("external-filename").and_then(|n| n.as_str()) else { return Vec::new() };
    let video = mpv().get_str("path").unwrap_or_default();
    let vstem = std::path::Path::new(&video).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = std::path::Path::new(f).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let rest = name.strip_prefix(&vstem).unwrap_or(&name);
    rest.split(['.', '_', ' ', '[', ']', '(', ')']).filter(|s| !s.is_empty()).map(|s| s.to_string()).collect()
}

/// 分數越小越好：slang 中的位置；沒對上＝清單長度
fn score(track: &Node, prefs: &[String]) -> usize {
    let mut cands: Vec<String> = file_tags(track);
    if let Some(l) = track.get("lang").and_then(|n| n.as_str()) {
        cands.push(l.to_lowercase());
    }
    if let Some(t) = track.get("title").and_then(|n| n.as_str()) {
        cands.push(t.to_lowercase());
    }
    prefs.iter().position(|p| cands.iter().any(|c| c == p)).unwrap_or(prefs.len())
}

fn select(list: &Node, kind: &str, prop: &str, prefs: &[String]) {
    let mut best: Option<(usize, i64)> = None;
    for t in list.as_array() {
        if t.get("type").and_then(|n| n.as_str()) != Some(kind) {
            continue;
        }
        if t.get("external").and_then(|n| n.as_bool()) != Some(true) {
            continue;
        }
        let Some(id) = t.get("id").and_then(|n| n.as_i64()) else { continue };
        let s = score(t, prefs);
        if best.is_none_or(|(bs, _)| s < bs) {
            best = Some((s, id));
        }
    }
    if let Some((_, id)) = best {
        // 使用者在 mpv.conf 關掉字幕（sid=no）就尊重
        if prop == "sid" && mpv().get_str("options/sid").as_deref() == Some("no") {
            return;
        }
        let _ = mpv().set_prop(prop, &id.to_string());
    }
}
