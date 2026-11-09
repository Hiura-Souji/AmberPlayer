//! 畫質增強（GLSL 著色器）：掃描 portable_config\shaders，用中文列出預設組合與個別著色器，勾選即時套用。
//! 不需要 Python／VapourSynth。

use crate::app::mpv;
use crate::conf::{self, ConfFile};
use crate::lang::{tr, trf};
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    crate::appcfg::mpv_config_dir().join("shaders")
}

/// （顯示用語言鍵, 檔名，依序套用）
pub const PRESETS: &[(&str, &[&str])] = &[
    ("sh.p.ani_hq", &["Ani/Ani4Kv2_ArtCNN_C4F32_i2_dx.glsl"]),
    ("sh.p.ani_sd", &["Ani/AniSD_ArtCNN_C4F32_i4_dx.glsl"]),
    ("sh.p.a4k", &["Anime4K/Anime4K_Restore_CNN_L.glsl", "Anime4K/Anime4K_Upscale_GAN_x2_M.glsl"]),
    ("sh.p.k7", &["ESRGAN/k7_modernAnime_FHD_x2.glsl"]),
    ("sh.p.fsrcnnx", &["FSRCNNX/FSRCNNX_x2_16_0_4_1.glsl"]),
    ("sh.p.nnedi3", &["EDI/nnedi3_nns64_win8x4.glsl"]),
    ("sh.p.sharpen", &["Adaptive_sharpen/Adaptive_sharpen_lite_RT.glsl"]),
    ("sh.p.qcom", &["QCOM/QCOM_SGEDS_ms_RT.glsl"]),
];

/// 已知著色器的中文名稱
fn friendly(rel: &str) -> Option<String> {
    let name = Path::new(rel).file_stem()?.to_string_lossy().to_string();
    let key = match () {
        _ if name.starts_with("Ani4Kv2") => "sh.n.ani4k",
        _ if name.starts_with("AniSD") => "sh.n.anisd",
        _ if name.contains("Restore") => "sh.n.a4k_restore",
        _ if name.contains("Upscale") => "sh.n.a4k_upscale",
        _ if name.starts_with("k7_") && name.contains("DT") => "sh.n.k7_dt",
        _ if name.starts_with("k7_") => "sh.n.k7",
        _ if name.starts_with("FSRCNNX") => "sh.n.fsrcnnx",
        _ if name.starts_with("nnedi3") => "sh.n.nnedi3",
        _ if name.starts_with("Adaptive_sharpen") => "sh.n.sharpen",
        _ if name.starts_with("QCOM") => "sh.n.qcom",
        _ if name.starts_with("KrigBilateral") => "sh.n.krig",
        _ if name.starts_with("SSimSuperRes") => "sh.n.ssimsr",
        _ if name.starts_with("SSimDownscaler") => "sh.n.ssimds",
        _ => return None,
    };
    Some(trf(key, &[&name]))
}

/// shaders 資料夾內所有 .glsl（相對路徑，/ 分隔）
pub fn all() -> Vec<String> {
    fn walk(base: &Path, d: &Path, out: &mut Vec<String>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(base, &p, out);
                } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("glsl")) {
                    if let Ok(rel) = p.strip_prefix(base) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(&dir(), &dir(), &mut v);
    v.sort();
    v
}

pub fn label(rel: &str) -> String {
    friendly(rel).unwrap_or_else(|| rel.to_string())
}

fn mpv_path(rel: &str) -> String {
    format!("~~/shaders/{rel}")
}

/// 目前啟用的著色器（相對路徑）
pub fn active() -> Vec<String> {
    let list = mpv().get_node("glsl-shaders").unwrap_or_default();
    list.as_array()
        .iter()
        .filter_map(|n| n.as_str())
        .filter(|p| !p.trim().is_empty())
        .map(|p| {
            let p = p.replace('\\', "/");
            let d = dir().to_string_lossy().replace('\\', "/");
            p.strip_prefix("~~/shaders/").map(|s| s.to_string()).or_else(|| p.strip_prefix(&format!("{d}/")).map(|s| s.to_string())).unwrap_or(p)
        })
        .collect()
}

pub fn preset_available(i: usize) -> bool {
    PRESETS.get(i).is_some_and(|(_, files)| files.iter().all(|f| dir().join(f).exists()))
}

pub fn preset_active(i: usize) -> bool {
    let a = active();
    PRESETS.get(i).is_some_and(|(_, files)| a.len() == files.len() && files.iter().all(|f| a.iter().any(|x| x == f)))
}

/// 情境模式用：設定著色器清單（非同步：著色器編譯中也不會卡住介面）
pub fn set_list(list: &[String]) {
    let v: Vec<String> = list.iter().filter(|r| !r.trim().is_empty()).map(|r| mpv_path(r)).collect();
    mpv().command_async(&["set", "glsl-shaders", &v.join(";")]);
}

fn set(list: &[String]) {
    let v: Vec<String> = list.iter().map(|r| mpv_path(r)).collect();
    // Windows 上 mpv 的路徑清單以 ; 分隔
    let _ = mpv().set_prop("glsl-shaders", &v.join(";"));
}

pub fn apply_preset(i: usize) {
    let Some((key, files)) = PRESETS.get(i) else { return };
    set(&files.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    mpv().cmd(&["show-text", &trf("sh.applied", &[&tr(key)])]);
}

pub fn clear() {
    set(&[]);
    mpv().cmd(&["show-text", &tr("sh.cleared")]);
}

pub fn toggle(rel: &str) {
    let mut a = active();
    if let Some(i) = a.iter().position(|x| x == rel) {
        a.remove(i);
    } else {
        a.push(rel.to_string());
    }
    set(&a);
    mpv().cmd(&["show-text", &trf("sh.now", &[&a.iter().map(|r| label(r)).collect::<Vec<_>>().join(" + ")])]);
}

/// 把目前組合寫進 mpv.conf，下次開啟也套用
pub fn save_default() {
    let a = active();
    let mut c = ConfFile::load(conf::mpv_conf_path());
    if a.is_empty() {
        c.remove("glsl-shaders");
    } else {
        c.set("glsl-shaders", &a.iter().map(|r| mpv_path(r)).collect::<Vec<_>>().join(";"));
    }
    let _ = c.save();
    mpv().cmd(&["show-text", &tr("sh.saved")]);
}
