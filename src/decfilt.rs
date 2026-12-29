//! 偏好設定的「解碼器」「濾鏡」分頁（PotPlayer 的解碼器／濾鏡選擇）。
//! - dec:<codec>：指定某種格式優先使用的解碼器（例如 AV1 用 libdav1d、H.264 用 h264_cuvid），
//!   全部合成 mpv 的 vd 選項（優先清單，沒指定的格式照 mpv 預設）。
//! - flt:<名稱>：內建濾鏡開關，以帶標籤的項目（@rsdn 等）寫進 mpv.conf 的 vf／af，並即時加入或移除。
//! - flt:vf_custom／flt:af_custom：自訂 FFmpeg 濾鏡鏈（lavfi 語法）。

use crate::app::mpv;
use crate::conf::ConfFile;
use crate::lang::tr;

// ───────────── 解碼器 ─────────────

/// 某格式可用的解碼器：（解碼器名稱, 說明）
fn decoders_for(codec: &str) -> Vec<(String, String)> {
    let list = mpv().get_node("decoder-list").unwrap_or_default();
    list.as_array()
        .iter()
        .filter(|d| d.get("codec").and_then(|n| n.as_str()) == Some(codec))
        .filter_map(|d| {
            let drv = d.get("driver")?.as_str()?.to_string();
            let desc = d.get("description").and_then(|n| n.as_str()).unwrap_or("").to_string();
            Some((drv, desc))
        })
        .collect()
}

/// 解碼器屬於哪種格式
fn codec_of(decoder: &str) -> Option<String> {
    let list = mpv().get_node("decoder-list").unwrap_or_default();
    list.as_array()
        .iter()
        .find(|d| d.get("driver").and_then(|n| n.as_str()) == Some(decoder))
        .and_then(|d| d.get("codec").and_then(|n| n.as_str()).map(|s| s.to_string()))
}

/// 給偏好設定下拉選單用：（值, 顯示文字）
fn choices(codec: &str) -> Vec<(String, String)> {
    let mut v = vec![(String::new(), tr("pf.dec.auto"))];
    for (drv, desc) in decoders_for(codec) {
        let kind = if drv.contains("cuvid") {
            tr("pf.dec.nv")
        } else if drv.contains("qsv") {
            tr("pf.dec.intel")
        } else if drv.contains("amf") {
            tr("pf.dec.amd")
        } else if drv.contains("mediacodec") || drv.contains("v4l2") {
            continue;
        } else {
            tr("pf.dec.sw")
        };
        v.push((drv.clone(), format!("{drv}（{kind}）{}", if desc.is_empty() { String::new() } else { format!(" – {desc}") })));
    }
    v
}

pub fn dec_h264() -> Vec<(String, String)> {
    choices("h264")
}
pub fn dec_hevc() -> Vec<(String, String)> {
    choices("hevc")
}
pub fn dec_av1() -> Vec<(String, String)> {
    choices("av1")
}
pub fn dec_vp9() -> Vec<(String, String)> {
    choices("vp9")
}
fn vd_list(conf: &ConfFile) -> Vec<String> {
    conf.map()
        .get("vd")
        .map(|s| s.split(',').map(|x| x.trim().trim_start_matches("lavc:").to_string()).filter(|x| !x.is_empty()).collect())
        .unwrap_or_default()
}

// ───────────── 濾鏡 ─────────────

/// （名稱, vf 或 af, 標籤, 濾鏡內容）
pub const FILTERS: &[(&str, &str, &str, &str)] = &[
    ("denoise", "vf", "@rsdn", "lavfi=[hqdn3d=2:1.5:3:3]"),
    ("sharpen", "vf", "@rssharp", "lavfi=[cas=0.5]"),
    ("deblock", "vf", "@rsdeblock", "lavfi=[deblock=filter=weak:block=8]"),
    ("bwdif", "vf", "@rsbwdif", "lavfi=[bwdif=mode=send_field:deint=interlaced]"),
    ("crossfeed", "af", "@rscross", "lavfi=[crossfeed=strength=0.3]"),
];

/// 以最外層的逗號切開濾鏡清單（[] 裡的逗號不算）
fn split_top(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                if !cur.trim().is_empty() {
                    out.push(cur.trim().to_string());
                }
                cur.clear();
                continue;
            }
            _ => {}
        }
        cur.push(c);
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn list_items(conf: &ConfFile, opt: &str) -> Vec<String> {
    conf.map().get(opt).map(|s| split_top(s)).unwrap_or_default()
}

fn find_label<'a>(items: &'a [String], label: &str) -> Option<&'a String> {
    items.iter().find(|i| i.starts_with(&format!("{label}:")))
}

/// 設定檔＋即時：把帶標籤的濾鏡換成 item（None＝移除）
fn put_filter(conf: &mut ConfFile, opt: &str, label: &str, item: Option<String>) {
    let mut items: Vec<String> = list_items(conf, opt).into_iter().filter(|i| !i.starts_with(&format!("{label}:"))).collect();
    let m = mpv();
    let _ = m.command(&[opt, "remove", label]);
    if let Some(it) = item {
        let _ = m.command(&[opt, "add", &it]);
        items.push(it);
    }
    if items.is_empty() {
        conf.remove(opt);
    } else {
        conf.set(opt, &items.join(","));
    }
}

// ───────────── 讀寫（prefs.rs 呼叫） ─────────────

/// dec:／flt: 開頭的設定值；不是這兩種回傳 None
pub fn value(name: &str, conf: &ConfFile) -> Option<String> {
    if let Some(codec) = name.strip_prefix("dec:") {
        let vd = vd_list(conf);
        let hit = vd.into_iter().find(|d| codec_of(d).as_deref() == Some(codec));
        return Some(hit.unwrap_or_default());
    }
    let k = name.strip_prefix("flt:")?;
    if let Some((_, opt, label, _)) = FILTERS.iter().find(|f| f.0 == k) {
        return Some(if find_label(&list_items(conf, opt), label).is_some() { "yes" } else { "no" }.into());
    }
    let (opt, label) = match k {
        "vf_custom" => ("vf", "@rsuser"),
        "af_custom" => ("af", "@rsuser"),
        _ => return Some(String::new()),
    };
    let items = list_items(conf, opt);
    let v = find_label(&items, label).map(|i| {
        let body = i.trim_start_matches(&format!("{label}:")).trim_start_matches("lavfi=");
        body.trim_start_matches('[').trim_end_matches(']').to_string()
    });
    Some(v.unwrap_or_default())
}

/// 套用；不是 dec:／flt: 回傳 false
pub fn apply(name: &str, v: &str, conf: &mut ConfFile) -> Result<bool, String> {
    if let Some(codec) = name.strip_prefix("dec:") {
        let mut vd: Vec<String> = vd_list(conf).into_iter().filter(|d| codec_of(d).as_deref() != Some(codec)).collect();
        if !v.is_empty() {
            vd.insert(0, v.to_string());
        }
        let joined = vd.join(",");
        if joined.is_empty() {
            conf.remove("vd");
        } else {
            conf.set("vd", &joined);
        }
        // 換解碼器後重新載入目前影片才會生效
        mpv().set_prop("options/vd", &joined).map_err(|e| format!("vd：{e}"))?;
        return Ok(true);
    }
    let Some(k) = name.strip_prefix("flt:") else { return Ok(false) };
    if let Some((_, opt, label, body)) = FILTERS.iter().find(|f| f.0 == k) {
        put_filter(conf, opt, label, (v == "yes").then(|| format!("{label}:{body}")));
        return Ok(true);
    }
    let (opt, label) = match k {
        "vf_custom" => ("vf", "@rsuser"),
        "af_custom" => ("af", "@rsuser"),
        _ => return Ok(true),
    };
    let g = v.trim();
    put_filter(conf, opt, label, (!g.is_empty()).then(|| format!("{label}:lavfi=[{g}]")));
    // 檢查是否真的加上去了（濾鏡語法錯誤時 mpv 會拒絕）
    if !g.is_empty() && !mpv().get_str(opt).unwrap_or_default().contains(label) {
        put_filter(conf, opt, label, None);
        return Err(format!("{opt}：{}", tr("pf.flt_bad")));
    }
    Ok(true)
}

#[cfg(test)]
mod filter_label_tests {
    /// 右鍵選單「濾鏡（本次播放）」用 pf.flt_名稱 當顯示文字：每個濾鏡在每種語言都要有這個字串，
    /// 否則選單會直接顯示代號（crossfeed 就曾經這樣顯示成 pf.flt_crossfeed）
    #[test]
    fn every_quick_filter_has_a_label_in_every_language() {
        for code in ["zh-TW", "zh-CN", "en", "ja"] {
            for (name, ..) in super::FILTERS {
                let key = format!("pf.flt_{name}");
                let text = crate::lang::with_lang(code, || crate::lang::tr(&key));
                assert_ne!(text, key, "{code} 少了 {key}");
            }
        }
    }
}
