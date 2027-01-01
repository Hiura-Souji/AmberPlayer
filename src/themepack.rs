//! 主題包：把一個自訂主題（設定檔和它的背景圖）包成一個檔，方便分享；
//! 拖進視窗、從選單選，或點兩下（副檔名 .ambertheme，可以在檔案關聯裡勾）就安裝。
//!
//! 格式就是 zip：副檔名改成 .zip 就能解開看；一般的 .zip、整個主題資料夾拖進來也收。
//! 安裝＝解開到 portable_config\themes\<名稱>\，之後就是普通的主題資料夾，使用者照樣能自己改。
//!
//! 主題包可能是別人給的，所以只收主題會用到的檔（.ini、圖片，和說明用的文字檔），
//! 檔名只留檔名（不留資料夾），大小和數量有上限，設定檔裡的背景圖只能指包裡的檔。

use crate::lang::{tr, trf};
use std::path::{Path, PathBuf};

pub const EXT: &str = "ambertheme";
/// 單一檔案、整包解開後、檔案數量的上限
const MAX_ONE: usize = 24 * 1024 * 1024;
const MAX_ALL: usize = 80 * 1024 * 1024;
const MAX_FILES: usize = 60;
const IMAGES: &[&str] = &["jpg", "jpeg", "png", "bmp", "gif", "webp"];
const TEXTS: &[&str] = &["txt", "md"];

/// 一批檔案：（檔名, 內容）
type Files = Vec<(String, Vec<u8>)>;

/// 要安裝的內容：資料夾名稱、（檔名, 內容）
#[derive(Debug, Clone, PartialEq)]
pub struct Pack {
    pub name: String,
    pub files: Vec<(String, Vec<u8>)>,
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

fn allowed(name: &str) -> bool {
    let e = ext_of(name);
    // ico：主題自己的程式圖示（icon.ico）
    e == "ini" || e == "ico" || IMAGES.contains(&e.as_str()) || TEXTS.contains(&e.as_str())
}

/// 主題設定裡指到圖檔的項目（可以用 | 寫好幾個）
const IMAGE_KEYS: &[&str] = &["bg_image", "figure", "figure_list"];

/// 圖檔清單只留單純的檔名：路徑去掉、不是圖片的拿掉
fn tame_images(v: &str) -> String {
    v.split('|')
        .map(|raw| raw.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or("").trim())
        .filter(|base| !base.is_empty() && !base.contains(':') && IMAGES.contains(&ext_of(base).as_str()))
        .collect::<Vec<_>>()
        .join("|")
}

/// 這份 .ini 像不像主題設定（別的程式的 ini、播放器自己的設定檔不算）
pub fn is_theme_ini(text: &str) -> bool {
    text.lines().any(|l| {
        let t = l.trim().trim_start_matches('\u{feff}');
        !t.starts_with(';') && !t.starts_with('#') && t.split_once('=').is_some_and(|(k, v)| !v.trim().is_empty() && crate::theme::is_theme_key(k.trim()))
    })
}

/// 當資料夾或檔名用的安全名稱：去掉路徑符號和不能用的字元，太長截短；空的給預設值
pub fn safe_name(s: &str, fallback: &str) -> String {
    let t: String = s.chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c)).collect();
    let t: String = t.trim().trim_matches('.').trim().chars().take(48).collect();
    let t = t.trim_end_matches(['.', ' ']).to_string();
    let stem = t.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.len() == 4);
    if t.is_empty() || reserved {
        fallback.to_string()
    } else {
        t
    }
}

/// 主題設定裡的背景圖只留檔名（別人給的主題不能叫程式去讀電腦上別的地方、或網路上的檔案）
fn tame_ini(data: Vec<u8>) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(&data) else { return data };
    let mut changed = false;
    let lines: Vec<String> = text
        .split_inclusive('\n')
        .map(|l| {
            let (body, eol) = match l.strip_suffix("\r\n") {
                Some(b) => (b, "\r\n"),
                None => l.strip_suffix('\n').map(|b| (b, "\n")).unwrap_or((l, "")),
            };
            if let Some((k, v)) = body.split_once('=') {
                if IMAGE_KEYS.contains(&k.trim().trim_start_matches('\u{feff}')) {
                    let raw = v.trim().trim_matches('"');
                    let safe = tame_images(raw);
                    if safe != raw {
                        changed = true;
                        return format!("{k}={safe}{eol}");
                    }
                }
            }
            l.to_string()
        })
        .collect();
    if changed {
        lines.concat().into_bytes()
    } else {
        data
    }
}

/// 收下一個檔（檢查類型、大小、數量）；回傳 false＝這個檔不收（不是錯）
fn push(pack: &mut Pack, total: &mut usize, name: &str, data: Vec<u8>) -> Result<bool, String> {
    let base = safe_name(name.rsplit(['\\', '/']).next().unwrap_or(""), "");
    if base.is_empty() || base.starts_with('.') || !allowed(&base) || pack.files.iter().any(|(n, _)| n.eq_ignore_ascii_case(&base)) {
        return Ok(false);
    }
    *total += data.len();
    if data.len() > MAX_ONE || *total > MAX_ALL || pack.files.len() >= MAX_FILES {
        return Err(tr("tp.err_big"));
    }
    let data = if ext_of(&base) == "ini" { tame_ini(data) } else { data };
    pack.files.push((base, data));
    Ok(true)
}

fn finish(pack: Pack) -> Result<Pack, String> {
    let has_theme = pack.files.iter().any(|(n, d)| ext_of(n) == "ini" && std::str::from_utf8(d).is_ok_and(is_theme_ini));
    if has_theme {
        Ok(pack)
    } else {
        Err(tr("tp.err_empty"))
    }
}

fn le16(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as usize)
}

fn le32(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// zip 裡的一個檔：（名稱, 壓縮方式, 壓縮後大小, 原始大小, 位置, CRC-32）
type Entry = (String, usize, usize, usize, usize, u32);

fn zip_entries(zip: &[u8]) -> Option<Vec<Entry>> {
    let eocd = (0..zip.len().saturating_sub(21)).rev().take(70_000).find(|&i| zip[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
    let cd = zip.get(le32(zip, eocd + 16)?..le32(zip, eocd + 16)? + le32(zip, eocd + 12)?)?;
    let mut out = Vec::new();
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] {
        let (n, e, c) = (le16(cd, i + 28)?, le16(cd, i + 30)?, le16(cd, i + 32)?);
        let raw = cd.get(i + 46..i + 46 + n)?;
        // 檔名：標了 UTF-8 或本來就是 UTF-8 就照用；不是的話（舊版壓縮程式用系統的文字編碼）照系統編碼讀
        let name = match std::str::from_utf8(raw) {
            Ok(s) => s.to_string(),
            Err(_) => crate::asstools::decode_ansi(raw).unwrap_or_else(|| String::from_utf8_lossy(raw).into_owned()),
        };
        out.push((name, le16(cd, i + 10)?, le32(cd, i + 20)?, le32(cd, i + 24)?, le32(cd, i + 42)?, le32(cd, i + 16)? as u32));
        i += 46 + n + e + c;
        if out.len() > 2000 {
            return None;
        }
    }
    Some(out)
}

fn zip_data(zip: &[u8], e: &Entry) -> Result<Vec<u8>, String> {
    let bad = || tr("tp.err_zip");
    let (_, method, csize, usize_, loff, crc) = e;
    let head = zip.get(*loff..*loff + 30).filter(|h| h[0..4] == [0x50, 0x4b, 0x03, 0x04]).ok_or_else(bad)?;
    let start = loff + 30 + le16(head, 26).ok_or_else(bad)? + le16(head, 28).ok_or_else(bad)?;
    let data = zip.get(start..start + csize).ok_or_else(bad)?;
    let out = match method {
        0 => data.to_vec(),
        // 解開時設上限：宣稱很小、實際解出來很大的檔不收
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_ONE).map_err(|_| bad())?,
        _ => return Err(bad()),
    };
    if out.len() != *usize_ || crate::repair::crc32(&out) != *crc {
        return Err(bad());
    }
    Ok(out)
}

/// 從 zip 的內容讀出主題包。stem＝這個檔的檔名（不含副檔名）：包裡沒有用一個資料夾包起來時，拿它當主題資料夾的名稱
pub fn read_zip(zip: &[u8], stem: &str) -> Result<Pack, String> {
    let entries = zip_entries(zip).ok_or_else(|| tr("tp.err_zip"))?;
    let files: Vec<&Entry> = entries.iter().filter(|e| !e.0.ends_with('/') && !e.0.starts_with("__MACOSX/")).collect();
    // 連一個 .ini 都沒有就不是主題，不用往下解
    if !files.iter().any(|e| ext_of(&e.0) == "ini") {
        return Err(tr("tp.err_empty"));
    }
    // 整包是不是用同一個資料夾包著
    let first = |n: &str| n.replace('\\', "/").split_once('/').map(|(a, _)| a.to_string());
    let top = files.first().and_then(|e| first(&e.0)).filter(|t| files.iter().all(|e| first(&e.0).as_deref() == Some(t.as_str())));
    let mut pack = Pack { name: safe_name(top.as_deref().unwrap_or(stem), "theme"), files: Vec::new() };
    let mut total = 0;
    for e in files {
        // 只收最上面一層（或那個資料夾裡的第一層）
        let path = e.0.replace('\\', "/");
        let inner = match &top {
            Some(t) => path.strip_prefix(&format!("{t}/")).unwrap_or(&path).to_string(),
            None => path,
        };
        if inner.contains('/') || !allowed(&inner) {
            continue;
        }
        if e.3 > MAX_ONE {
            return Err(tr("tp.err_big"));
        }
        push(&mut pack, &mut total, &inner, zip_data(zip, e)?)?;
    }
    finish(pack)
}

/// 從資料夾讀出主題包（只看第一層）
pub fn read_folder(dir: &Path) -> Result<Pack, String> {
    let name = dir.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut pack = Pack { name: safe_name(&name, "theme"), files: Vec::new() };
    let mut total = 0;
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).collect();
    list.sort();
    for p in list {
        let fname = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // 只收真的檔案（不跟著連結走）
        let meta = match std::fs::symlink_metadata(&p) {
            Ok(m) if m.file_type().is_file() => m,
            _ => continue,
        };
        if !allowed(&fname) {
            continue;
        }
        if meta.len() as usize > MAX_ONE {
            return Err(tr("tp.err_big"));
        }
        push(&mut pack, &mut total, &fname, std::fs::read(&p).map_err(|e| e.to_string())?)?;
    }
    finish(pack)
}

/// 這個資料夾第一層有沒有影音檔（有的話，拖進來是要播放，不是裝主題）
fn has_media(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        let ext = ext_of(&e.file_name().to_string_lossy());
        crate::assoc::VIDEO.contains(&ext.as_str()) || crate::assoc::AUDIO.contains(&ext.as_str())
    })
}

/// 這個資料夾第一層有沒有主題設定檔（先看這個，才不會把一整個資料夾的圖片都讀進來才發現不是主題）
fn has_theme_ini(dir: &Path) -> bool {
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| {
        ext_of(&e.file_name().to_string_lossy()) == "ini"
            && e.metadata().is_ok_and(|m| m.is_file() && m.len() < 256 * 1024)
            && std::fs::read_to_string(e.path()).is_ok_and(|t| is_theme_ini(&t))
    })
}

/// 讀出主題包。Ok(None)＝這不是主題（照原本的方式開）；Err＝是主題包但有問題
fn load(path: &str) -> Result<Option<Pack>, String> {
    let p = Path::new(path);
    if path.contains("://") {
        return Ok(None);
    }
    let ext = ext_of(path);
    if p.is_dir() {
        // 已經在 themes 裡的資料夾不用再裝一次
        let inside = p.parent().is_some_and(|d| d == crate::theme::themes_dir());
        if inside || has_media(p) || !has_theme_ini(p) {
            return Ok(None);
        }
        return Ok(read_folder(p).ok());
    }
    if ext != EXT && ext != "zip" {
        return Ok(None);
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let too_big = std::fs::metadata(p).map(|m| m.len() as usize > MAX_ALL + (1 << 20)).unwrap_or(true);
    let pack = if too_big { Err(tr("tp.err_big")) } else { std::fs::read(p).map_err(|e| e.to_string()).and_then(|d| read_zip(&d, &stem)) };
    match pack {
        Ok(k) => Ok(Some(k)),
        // 一般的 zip 不是主題就不管它；主題包的副檔名則要講清楚哪裡不對
        Err(_) if ext == "zip" => Ok(None),
        Err(e) => Err(e),
    }
}

/// 裝好之後主題的代號（file:資料夾/檔名），深色在前
fn theme_ids(pack: &Pack) -> Vec<String> {
    let mut v: Vec<String> = pack
        .files
        .iter()
        .filter(|(n, d)| ext_of(n) == "ini" && std::str::from_utf8(d).is_ok_and(is_theme_ini))
        .filter_map(|(n, _)| n.rsplit_once('.').map(|(s, _)| format!("file:{}/{s}", pack.name)))
        .collect();
    v.sort_by_key(|id| id.ends_with("_light"));
    v
}

/// 裝好後套用哪一個：現在用淺色就挑淺色版（檔名帶 _light），不然挑深色版；沒有那一種就用有的
pub fn pick_id(ids: &[String], want_light: bool) -> Option<String> {
    ids.iter().find(|i| i.ends_with("_light") == want_light).or_else(|| ids.first()).cloned()
}

/// 寫進 themes\<名稱>\。已經有同名的檔案時先問（ask 回 false＝取消，回傳 Ok(false)）
fn write(pack: &Pack, ask: &dyn Fn(&str) -> bool) -> Result<bool, String> {
    let dir = crate::theme::themes_dir().join(&pack.name);
    if pack.files.iter().any(|(n, _)| dir.join(n).exists()) && !ask(&pack.name) {
        return Ok(false);
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}：{e}", dir.display()))?;
    for (n, d) in &pack.files {
        std::fs::write(dir.join(n), d).map_err(|e| format!("{n}：{e}"))?;
    }
    Ok(true)
}

fn toast(msg: &str) {
    if let Some(m) = crate::app::try_mpv() {
        m.cmd(&["show-text", msg, "5000"]);
    }
    crate::music::toast_idle(msg, 5000);
}

/// 從一批要開的檔案裡挑出主題包（.ambertheme、裝著主題的 .zip 或資料夾）裝起來並套用；
/// 回傳其餘照原本方式開的檔案
pub fn take(files: &[String]) -> Vec<String> {
    let mut rest = Vec::new();
    for f in files {
        let pack = match load(f) {
            Ok(Some(p)) => p,
            Ok(None) => {
                rest.push(f.clone());
                continue;
            }
            Err(e) => {
                crate::util::msgbox(crate::app::hmain(), &trf("tp.bad", &[&e]), windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
                continue;
            }
        };
        let ask = |name: &str| {
            use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO};
            crate::util::msgbox(crate::app::hmain(), &trf("tp.exists", &[name]), MB_YESNO | MB_ICONQUESTION) == IDYES
        };
        match write(&pack, &ask) {
            Ok(true) => {
                let ids = theme_ids(&pack);
                let light = !crate::theme::cur().dark;
                if let Some(id) = pick_id(&ids, light) {
                    crate::app::set_theme(&id);
                }
                toast(&trf("tp.installed", &[&pack.name]));
            }
            Ok(false) => {}
            Err(e) => {
                crate::util::msgbox(crate::app::hmain(), &trf("tp.bad", &[&e]), windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
            }
        }
    }
    rest
}

/// 選單「安裝主題包…」
pub fn install_dialog() {
    let filter = [&tr("tp.filter") as &str, "*.ambertheme;*.zip"];
    let Some(p) = crate::util::open_dialog(crate::app::hmain(), &filter, &tr("menu.theme_install")) else { return };
    if !take(&[p]).is_empty() {
        crate::util::msgbox(crate::app::hmain(), &trf("tp.bad", &[&tr("tp.err_empty")]), windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
    }
}

// ───────────── 匯出 ─────────────

/// 把檔案包成 zip（不壓縮：內容幾乎都是已經壓過的圖片）。名稱用 UTF-8
pub fn write_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();
    for (name, data) in entries {
        let (crc, len, off, n) = (crate::repair::crc32(data), data.len() as u32, out.len() as u32, name.len() as u16);
        // 版本 20、旗標 0x0800（檔名是 UTF-8）、方式 0、時間日期固定 1980-01-01
        let fixed: Vec<u8> = [&20u16.to_le_bytes()[..], &0x0800u16.to_le_bytes(), &0u16.to_le_bytes(), &0u16.to_le_bytes(), &0x21u16.to_le_bytes(), &crc.to_le_bytes(), &len.to_le_bytes(), &len.to_le_bytes(), &n.to_le_bytes(), &0u16.to_le_bytes()].concat();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04]);
        out.extend_from_slice(&fixed);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        cd.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02]);
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&fixed);
        // 註解長度、磁碟編號、內部屬性、外部屬性、本機標頭位置
        cd.extend_from_slice(&[0u8; 2 + 2 + 2 + 4]);
        cd.extend_from_slice(&off.to_le_bytes());
        cd.extend_from_slice(name.as_bytes());
    }
    let (cd_off, cd_len, count) = (out.len() as u32, cd.len() as u32, entries.len() as u16);
    out.extend_from_slice(&cd);
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// 主題設定裡指定的背景圖檔名（相對路徑才算）
fn bg_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim().trim_start_matches('\u{feff}').split_once('='))
        .filter(|(k, _)| k.trim() == "bg_image")
        .flat_map(|(_, v)| crate::theme::scene_names(v))
        .filter(|v| !v.is_empty() && !v.contains(':') && !v.starts_with(['\\', '/']))
        .collect()
}

/// 目前的自訂主題要匯出的東西：（主題包名稱, 檔案）。
/// 主題自己一個資料夾時整個資料夾第一層都帶走；直接放在 themes 裡的，帶深淺兩個設定檔和它們指定的背景圖
fn collect_current() -> Option<(String, Files)> {
    let id = crate::theme::cur_id();
    let key = id.strip_prefix("file:")?.to_string();
    let file = crate::theme::all().into_iter().find(|t| t.id == id)?.file?;
    let dir = file.parent()?.to_path_buf();
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    let base = stem.strip_suffix("_light").unwrap_or(&stem).to_string();
    if key.contains('/') {
        let pack = read_folder(&dir).ok()?;
        return Some((pack.name, pack.files));
    }
    let mut names: Vec<String> = Vec::new();
    for ini in [format!("{base}.ini"), format!("{base}_light.ini")] {
        if let Ok(text) = std::fs::read_to_string(dir.join(&ini)) {
            names.push(ini);
            names.extend(bg_names(&text));
        }
    }
    let mut pack = Pack { name: safe_name(&base, "theme"), files: Vec::new() };
    let mut total = 0;
    for n in names {
        if let Ok(d) = std::fs::read(dir.join(&n)) {
            let _ = push(&mut pack, &mut total, &n, d).ok()?;
        }
    }
    Some((pack.name, pack.files))
}

/// 選單「匯出目前的主題…」：包成一個 .ambertheme，可以直接傳給別人
pub fn export_dialog() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_ICONWARNING};
    let main = crate::app::hmain();
    let Some((name, files)) = collect_current().filter(|(_, f)| !f.is_empty()) else {
        crate::util::msgbox(main, &tr("tp.export_need"), MB_ICONINFORMATION);
        return;
    };
    let filter = [&tr("tp.filter") as &str, "*.ambertheme", "ZIP", "*.zip"];
    let Some(dest) = crate::util::save_dialog(main, &filter, &format!("{name}.{EXT}"), EXT) else { return };
    // 包裡用主題名稱的資料夾包著：解開或安裝時就是一個主題一個資料夾
    let entries: Vec<(String, Vec<u8>)> = files.into_iter().map(|(n, d)| (format!("{name}/{n}"), d)).collect();
    match std::fs::write(&dest, write_zip(&entries)) {
        Ok(()) => toast(&trf("tp.export_done", &[&dest])),
        Err(e) => {
            crate::util::msgbox(main, &format!("{dest}：{e}"), MB_ICONWARNING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ini(name: &str) -> Vec<u8> {
        format!("; 測試\r\n名稱={name}\r\nbase=acg\r\nbg_image=wall.jpg\r\naccent=#6EC6FF\r\n").into_bytes()
    }

    #[test]
    fn zip_round_trip_keeps_one_folder_per_theme() {
        let files = vec![
            ("貓耳娘/neko.ini".to_string(), ini("貓耳娘 深色")),
            ("貓耳娘/neko_light.ini".to_string(), ini("貓耳娘 淺色")),
            ("貓耳娘/wall.jpg".to_string(), vec![0xFF, 0xD8, 1, 2, 3]),
            ("貓耳娘/run.exe".to_string(), vec![b'M', b'Z']),
            ("貓耳娘/deep/other.ini".to_string(), ini("不收")),
        ];
        let pack = read_zip(&write_zip(&files), "下載的檔名").unwrap();
        assert_eq!(pack.name, "貓耳娘");
        let names: Vec<&str> = pack.files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, vec!["neko.ini", "neko_light.ini", "wall.jpg"]);
        assert_eq!(pack.files[2].1, vec![0xFF, 0xD8, 1, 2, 3]);
        assert_eq!(theme_ids(&pack), vec!["file:貓耳娘/neko", "file:貓耳娘/neko_light"]);
        // 沒有用資料夾包著：用檔名當主題資料夾
        let flat = read_zip(&write_zip(&[("my.ini".to_string(), ini("我的")), ("wall.jpg".to_string(), vec![1])]), "my theme").unwrap();
        assert_eq!((flat.name.as_str(), flat.files.len()), ("my theme", 2));
    }

    #[test]
    fn only_real_themes_are_accepted() {
        // 沒有主題設定檔、不是 zip、別的程式的 ini 都不收
        assert!(read_zip(&write_zip(&[("a/wall.jpg".to_string(), vec![1])]), "a").is_err());
        assert!(read_zip(b"not a zip at all", "a").is_err());
        assert!(read_zip(&write_zip(&[("a/player.ini".to_string(), b"volume=70\r\nlang=zh-TW\r\n".to_vec())]), "a").is_err());
        assert!(is_theme_ini("base=acg_light\n"));
        assert!(!is_theme_ini("; base=acg\n[section]\nvolume=70\n"));
        // 內容被改過（檢查碼不對）不收
        let mut z = write_zip(&[("a/a.ini".to_string(), ini("x"))]);
        let pos = z.windows(4).position(|w| w == b"base").unwrap();
        z[pos] = b'B';
        assert!(read_zip(&z, "a").is_err());
    }

    #[test]
    fn background_path_is_reduced_to_a_file_name() {
        let t = |v: &str| String::from_utf8(tame_ini(format!("名稱=x\r\nbg_image={v}\r\nbase=acg\r\n").into_bytes())).unwrap();
        assert!(t("wall.jpg").contains("bg_image=wall.jpg\r\n"));
        assert!(t(r"\\server\share\x.jpg").contains("bg_image=x.jpg\r\n"));
        assert!(t(r"C:\Users\me\secret.png").contains("bg_image=secret.png\r\n"));
        assert!(t("../../a/b.png").contains("bg_image=b.png\r\n"));
        assert!(t("https://example.com/a.exe").contains("bg_image=\r\n"));
        // 其他行原樣保留
        assert!(t("wall.jpg").starts_with("名稱=x\r\n") && t("x/y.jpg").ends_with("base=acg\r\n"));
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(safe_name("  我的:主題?  ", "theme"), "我的主題");
        assert_eq!(safe_name("..\\..\\evil", "theme"), "evil");
        assert_eq!(safe_name("CON", "theme"), "theme");
        assert_eq!(safe_name("...", "theme"), "theme");
        assert_eq!(safe_name(&"長".repeat(80), "theme").chars().count(), 48);
    }

    #[test]
    fn picks_the_variant_matching_the_current_mode() {
        let ids = vec!["file:n/neko".to_string(), "file:n/neko_light".to_string()];
        assert_eq!(pick_id(&ids, true).as_deref(), Some("file:n/neko_light"));
        assert_eq!(pick_id(&ids, false).as_deref(), Some("file:n/neko"));
        assert_eq!(pick_id(&ids[..1], true).as_deref(), Some("file:n/neko"));
        assert_eq!(pick_id(&[], true), None);
    }

    #[test]
    fn folder_install_reads_one_level_and_limits_size() {
        let base = std::env::temp_dir().join(format!("amber_pack_{}", std::process::id()));
        let dir = base.join("My Theme");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("my.ini"), ini("我的")).unwrap();
        std::fs::write(dir.join("wall.jpg"), [1u8, 2, 3]).unwrap();
        std::fs::write(dir.join("notes.txt"), b"hello").unwrap();
        std::fs::write(dir.join("tool.bat"), b"echo").unwrap();
        std::fs::write(dir.join("sub").join("x.ini"), ini("x")).unwrap();
        let pack = read_folder(&dir).unwrap();
        assert_eq!(pack.name, "My Theme");
        let names: Vec<&str> = pack.files.iter().map(|f| f.0.as_str()).collect();
        assert_eq!(names, vec!["my.ini", "notes.txt", "wall.jpg"]);
        assert_eq!(bg_names(std::str::from_utf8(&pack.files[0].1).unwrap()), vec!["wall.jpg"]);
        // 數量太多：整包不收
        let mut big = Pack { name: "x".into(), files: Vec::new() };
        let mut total = 0;
        let r: Result<Vec<bool>, String> = (0..MAX_FILES + 1).map(|i| push(&mut big, &mut total, &format!("{i}.jpg"), vec![0])).collect();
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
