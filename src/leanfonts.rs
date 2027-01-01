//! 只把用得到的字型交給 libass（字幕和畫面提示的文字引擎）。
//!
//! libass 每次開檔都會把字型資料夾裡「每一個」字型檔整個讀進記憶體（字幕一次、畫面提示再一兩次）。
//! 隨附的字型有一百多 MB，使用者再放自己的字型進去會更多；硬碟慢的電腦，開檔就要多等好幾秒。
//!
//! 做法：另外準備一個只放「用得到的」字型的資料夾（連結，不佔空間），把 mpv 的 sub-fonts-dir、osd-fonts-dir 指過去：
//! - 很小的檔（圖示、符號字型）一律放；
//! - mpv 設定的 sub-font、osd-font 指定的字型；
//! - 字幕檔（ASS）用到的字型，由 subfonts 在開檔前另外連結（它查的是整個字型資料夾的索引）。
//!
//! 其他字型留在 fonts 資料夾不動，要用的時候才載入。mpv.conf 自己寫了 sub-fonts-dir／osd-fonts-dir 的不動。

use crate::app::mpv;
use std::path::{Path, PathBuf};

/// 這個大小以下的字型檔一律交給 libass（圖示、符號字型都很小，腳本常用到）
const SMALL: u64 = 2 * 1024 * 1024;

pub fn enabled() -> bool {
    crate::appcfg::ext_on("lean_fonts", true)
}

fn src_dir() -> PathBuf {
    crate::appcfg::mpv_config_dir().join("fonts")
}

pub fn dir() -> PathBuf {
    crate::appcfg::mpv_config_dir().join("_cache").join("fonts_use")
}

fn norm(s: &str) -> String {
    s.trim().trim_matches('"').trim_start_matches('@').to_lowercase()
}

/// 從字型資料夾的檔案（路徑, 大小, 這個檔裡的字型名稱）挑出要交給 libass 的
pub fn pick(files: &[(PathBuf, u64, Vec<String>)], wanted: &[String]) -> Vec<PathBuf> {
    let want: Vec<String> = wanted.iter().map(|s| norm(s)).filter(|s| !s.is_empty()).collect();
    files.iter().filter(|(_, size, names)| *size <= SMALL || names.iter().any(|n| want.contains(&norm(n)))).map(|f| f.0.clone()).collect()
}

fn is_font(p: &Path) -> bool {
    p.extension().is_some_and(|x| matches!(x.to_string_lossy().to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc" | "otc"))
}

/// 這個設定是不是在指定字型名稱：sub-font、osd-font、font、font_mono、font-name 這一類；
/// 字型的大小、顏色、資料夾（font-size、time_font_color、sub-fonts-dir）不是
fn is_font_key(k: &str) -> bool {
    let k = k.trim().trim_start_matches("--").to_ascii_lowercase().replace('-', "_");
    let Some(i) = k.rfind("font") else { return false };
    matches!(k[i + 4..].trim_start_matches('_'), "" | "name" | "family" | "mono" | "bold" | "italic" | "regular" | "face" | "fallback")
}

/// 設定檔內容裡「名字帶 font 的設定」寫的值（字型名稱的候選；數字、開關、路徑不算）。
/// mpv.conf 各情境、腳本設定（script-opts）裡指定的字型也算用得到
pub fn font_values(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.starts_with(';') || line.starts_with('[') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if !is_font_key(k) {
            continue;
        }
        // 值後面的註解：有引號就取引號裡的，沒有就切到「空白＋#」
        let v = v.trim();
        let v = match v.strip_prefix('"').and_then(|r| r.split_once('"')) {
            Some((inner, _)) => inner,
            None => v.split(" #").next().unwrap_or(v).split("\t#").next().unwrap_or(v),
        };
        let v = v.trim().trim_matches('\'');
        let plain = v.is_empty() || v.parse::<f64>().is_ok() || matches!(v.to_ascii_lowercase().as_str(), "yes" | "no" | "auto" | "true" | "false" | "none");
        if plain || v.contains(['\\', '/', ':']) {
            continue;
        }
        if !out.iter().any(|x| x == v) {
            out.push(v.to_string());
        }
    }
    out
}

/// 現在設定用到的字型名稱：播放核心現在的字幕／畫面提示字型，加上設定檔裡其他指定字型的地方
fn wanted() -> Vec<String> {
    let m = mpv();
    let mut out: Vec<String> = ["options/sub-font", "options/osd-font"].iter().filter_map(|k| m.get_str(k)).collect();
    let cfg = crate::appcfg::mpv_config_dir();
    for d in [cfg.clone(), cfg.join("script-opts")] {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            let small = e.metadata().is_ok_and(|x| x.is_file() && x.len() < 512 * 1024);
            if small && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("conf")) {
                if let Ok(bytes) = std::fs::read(&p) {
                    out.extend(font_values(&String::from_utf8_lossy(&bytes)));
                }
            }
        }
    }
    out
}

/// 把 dst 資料夾整理成剛好是 files 這些檔（已經在的不動，多的拿掉）。
/// 全部就緒回傳 Some(這次新放進去幾個)，做不到回傳 None
fn sync_dir(dst: &Path, files: &[PathBuf]) -> Option<usize> {
    if std::fs::create_dir_all(dst).is_err() {
        return None;
    }
    let mut added = 0;
    let names: Vec<std::ffi::OsString> = files.iter().filter_map(|p| p.file_name().map(|n| n.to_os_string())).collect();
    if let Ok(rd) = std::fs::read_dir(dst) {
        for e in rd.flatten() {
            if !names.contains(&e.file_name()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    for f in files {
        let Some(name) = f.file_name() else { continue };
        let to = dst.join(name);
        if size(&to).is_some() && size(&to) == size(f) {
            continue;
        }
        let _ = std::fs::remove_file(&to);
        if std::fs::hard_link(f, &to).is_err() && std::fs::copy(f, &to).is_err() {
            return None;
        }
        added += 1;
    }
    Some(added)
}

/// 播放核心初始化之前呼叫：上次整理好的資料夾還在，就先把 sub-fonts-dir／osd-fonts-dir 指過去
/// （mpv.conf 自己有寫的，讀設定時會蓋過這裡的值）。內容等初始化之後由 apply() 照現在的設定更新。
/// 這一步不能等到初始化之後才做：腳本是初始化時載入的，會記住字型資料夾「一開始」的值
pub fn pre_init(m: &crate::mpv::Mpv) {
    let lean = dir();
    let ready = std::fs::read_dir(&lean).into_iter().flatten().flatten().any(|e| is_font(&e.path()));
    if !enabled() || !ready || !src_dir().is_dir() {
        return;
    }
    let s = lean.to_string_lossy().into_owned();
    for k in ["sub-fonts-dir", "osd-fonts-dir"] {
        let _ = m.set_option(k, &s);
    }
}

/// 字型資料夾裡的字型檔：（路徑, 大小）
fn list_fonts(src: &Path) -> Vec<(PathBuf, u64)> {
    let mut v = Vec::new();
    if let Ok(rd) = std::fs::read_dir(src) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && is_font(&p) {
                v.push((p, e.metadata().map(|x| x.len()).unwrap_or(0)));
            }
        }
    }
    v
}

/// 要交給 libass 的檔案。大檔的名稱先查字型索引（不用開檔）；索引裡完全沒有的名稱才直接讀檔裡的名稱
/// （剛放進來、索引還沒更新的新字型）
fn choose(src: &Path, wanted: &[String]) -> Vec<PathBuf> {
    let all = list_fonts(src);
    let same = |a: &Path, b: &Path| a.file_name() == b.file_name() && a.parent().is_some_and(|d| b.parent().is_some_and(|e| d.to_string_lossy().eq_ignore_ascii_case(&e.to_string_lossy())));
    let mut by_index: Vec<PathBuf> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    for w in wanted {
        let faces = crate::fontidx::lookup(norm(w).as_str());
        if faces.is_empty() {
            unknown.push(w.clone());
        }
        for f in faces {
            if let Some((p, _)) = all.iter().find(|(p, _)| same(p, &f.path)) {
                by_index.push(p.clone());
            }
        }
    }
    let files: Vec<(PathBuf, u64, Vec<String>)> = all
        .into_iter()
        .map(|(p, size)| {
            // 索引認得的檔不用再讀：它有的名稱剛才 lookup 就會查到
            let skip = size <= SMALL || by_index.contains(&p) || unknown.is_empty() || crate::fontidx::knows_file(&p);
            let names = if skip { Vec::new() } else { crate::fontidx::names_in_file(&p) };
            (p, size, names)
        })
        .collect();
    let mut out = pick(&files, &unknown);
    for p in by_index {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// 準備資料夾並告訴 mpv。啟動時（播放核心初始化之後、開第一個檔之前）呼叫；改了字幕／畫面提示字型後再呼叫一次。
/// 回傳這次有沒有新放進字型（已經建立的畫面提示文字引擎不會再讀一次資料夾，新字型要重新啟動才用得到）
pub fn apply() -> bool {
    let m = mpv();
    let conf = crate::conf::ConfFile::load(crate::conf::mpv_conf_path()).map();
    let lean = dir();
    let lean_s = lean.to_string_lossy().into_owned();
    let mine = |k: &str| !conf.contains_key(k);
    let src = src_dir();
    if !enabled() || !src.is_dir() {
        // 關掉：把我們改過的換回 mpv 預設（~~/fonts）
        for k in ["sub-fonts-dir", "osd-fonts-dir"] {
            if mine(k) && m.get_str(&format!("options/{k}")).is_some_and(|d| d == lean_s) {
                let _ = m.set_prop(&format!("options/{k}"), "");
            }
        }
        if mine("sub-fonts-dir") {
            crate::subfonts::set_base_dir("");
        }
        return false;
    }
    let Some(added) = sync_dir(&lean, &choose(&src, &wanted())) else { return false };
    if mine("osd-fonts-dir") {
        let _ = m.set_prop("options/osd-fonts-dir", &lean_s);
    }
    if mine("sub-fonts-dir") {
        // 字幕那邊還有「這部片另外要的字型」（subfonts）：由它在這個資料夾的基礎上加
        crate::subfonts::set_base_dir(&lean_s);
    }
    added > 0
}

/// 讓字幕重新載入字型（改了字幕字型之後）：字幕軌關掉再開，播放核心就會重新準備字幕的文字引擎
pub fn reinit_subs() {
    let m = mpv();
    for k in ["sid", "secondary-sid"] {
        if let Some(id) = m.get_i64(k) {
            let _ = m.set_prop(k, "no");
            let _ = m.set_prop(k, &id.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_keeps_small_files_and_the_configured_fonts() {
        let f = |n: &str, mb: u64, names: &[&str]| (PathBuf::from(n), mb * 1024 * 1024, names.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let files = vec![
            f("icons.ttf", 0, &[]),
            f("emoji.ttf", 1, &[]),
            f("WenKaiTC-Medium.ttf", 15, &["LXGW WenKai TC Medium", "霞鶩文楷 TC Medium"]),
            f("WenKaiTC-Light.ttf", 15, &["LXGW WenKai TC Light", "霞鶩文楷 TC Light"]),
            f("WenKaiMono-Medium.ttf", 15, &["霞鶩文楷等寬 TC Medium"]),
            f("huninn.ttf", 5, &["jf open 粉圓 2.1", "jf-openhuninn-2.1"]),
        ];
        let got = pick(&files, &["霞鶩文楷 TC Medium".to_string(), "\"霞鶩文楷等寬 TC Medium\"".to_string()]);
        let names: Vec<String> = got.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        assert_eq!(names, vec!["icons.ttf", "emoji.ttf", "WenKaiTC-Medium.ttf", "WenKaiMono-Medium.ttf"]);
        // 名稱不分大小寫；直排的 @ 不算
        assert_eq!(pick(&files, &["@JF OPEN 粉圓 2.1".to_string()]).len(), 3);
        // 沒指定字型（用系統字型）：只有小檔
        assert_eq!(pick(&files, &[]).len(), 2);
        assert_eq!(pick(&files, &["sans-serif".to_string(), String::new()]).len(), 2);
    }

    #[test]
    fn font_values_reads_font_settings_only() {
        let text = "# 註解 sub-font=不算\nsub-font = \"霞鶩文楷 TC Medium\"   # 字型在 fonts\nosd-font=霞鶩文楷等寬 TC Medium\nsub-font-size = 44\nosd-font-size=55\n\
                    sub-fonts-dir=~~/fonts\nfont=Noto Sans #說明\nfont_mono = 'Cascadia Mono'\n[profile]\nsub-font=\"jf open 粉圓 2.1\"\nvolume=70\nsub-font-provider=auto\nfont_file=C:\\x\\a.ttf\n";
        assert_eq!(font_values(text), vec!["霞鶩文楷 TC Medium", "霞鶩文楷等寬 TC Medium", "Noto Sans", "Cascadia Mono", "jf open 粉圓 2.1"]);
        // 顏色、大小這些帶 font 的設定不是字型名稱
        assert!(font_values("time_font_color=white\ntitle_font_size=26\nosd_font_size=32\nfont_scale=1.2\n").is_empty());
        assert_eq!(font_values("font_name=Iosevka\nsub-font-provider=none\n--osd-font=Arial\n"), vec!["Iosevka", "Arial"]);
        assert!(font_values("").is_empty());
    }

    #[test]
    fn sync_dir_links_adds_and_removes() {
        let base = std::env::temp_dir().join(format!("amber_lean_{}", std::process::id()));
        let (src, dst) = (base.join("src"), base.join("dst"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&src).unwrap();
        for (n, len) in [("a.ttf", 10usize), ("b.ttf", 20), ("c.ttf", 30)] {
            std::fs::write(src.join(n), vec![7u8; len]).unwrap();
        }
        assert_eq!(sync_dir(&dst, &[src.join("a.ttf"), src.join("b.ttf")]), Some(2));
        let list = |d: &Path| {
            let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            v.sort();
            v
        };
        assert_eq!(list(&dst), vec!["a.ttf", "b.ttf"]);
        // 換一組：多的拿掉、少的補上；原本的檔案不受影響
        assert_eq!(sync_dir(&dst, &[src.join("b.ttf"), src.join("c.ttf")]), Some(1));
        assert_eq!(list(&dst), vec!["b.ttf", "c.ttf"]);
        assert_eq!(list(&src), vec!["a.ttf", "b.ttf", "c.ttf"]);
        assert_eq!(std::fs::read(dst.join("c.ttf")).unwrap().len(), 30);
        let _ = std::fs::remove_dir_all(&base);
    }
}
