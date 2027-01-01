//! 一鍵更新：mpv（libmpv-2.dll）、yt-dlp、著色器。
//! - mpv：shinchiro/mpv-winbuild-cmake 的最新版，CPU 支援 AVX2 時選 x86-64-v3。
//!   執行中的 DLL 不能覆蓋，所以先存成 libmpv-2.dll.new，下次啟動時替換（舊版留成 .bak）。
//! - yt-dlp：已存在就執行 yt-dlp -U（官方自我更新），沒有就從官方 GitHub 下載。
//! - 著色器：從 mpv_PlayKit（原 MPV_lazy）更新現有檔案，並補齊「畫質增強」預設組合需要的檔案。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SHADER_REPO: &str = "https://raw.githubusercontent.com/hooke007/mpv_PlayKit/main/portable_config/shaders/";
const MPV_API: &str = "https://api.github.com/repos/shinchiro/mpv-winbuild-cmake/releases/latest";
/// 琥珀影音本體的發佈位置（GitHub Releases）
pub const APP_REPO: &str = "Hiura-Souji/AmberPlayer";
const YTDLP_DIR_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_win.zip";
/// yt-dlp 解 YouTube 的 JavaScript 驗證要用的 Deno（2025.11 起必要；登入狀態下沒有它常常只剩「沒有可用格式」）
const DENO_URL: &str = "https://github.com/denoland/deno/releases/latest/download/deno-x86_64-pc-windows-msvc.zip";
const YTDLP_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";

/// 啟動時（載入 libmpv 之前）呼叫：把下載好的新版 DLL 換上
pub fn apply_pending() {
    for d in [exe_dir(), exe_dir().join("mpv")] {
        let new = d.join("libmpv-2.dll.new");
        if !new.exists() {
            continue;
        }
        let cur = d.join("libmpv-2.dll");
        let bak = d.join("libmpv-2.dll.bak");
        let _ = std::fs::remove_file(&bak);
        if cur.exists() {
            let _ = std::fs::rename(&cur, &bak);
        }
        if std::fs::rename(&new, &cur).is_err() {
            // 失敗就還原
            let _ = std::fs::rename(&bak, &cur);
        }
    }
}

/// 啟動時：刪掉上次自我更新留下的舊檔（AmberPlayer.exe.old、被鎖住而改名的 *.dll.old 等）
pub fn cleanup_old_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(exe.with_extension("exe.old"));
    }
    for e in std::fs::read_dir(exe_dir()).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        // 只刪「原檔還在」的 .old（確定是更新留下的）
        if let Some(base) = name.strip_suffix(".old") {
            if exe_dir().join(base).exists() && e.path().is_file() {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// 「0.2.10」「v1.3」→ 可比較的數字陣列
fn ver_nums(v: &str) -> Vec<u32> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse::<u32>().ok()).collect()
}

fn newer(remote: &str, local: &str) -> bool {
    let (mut a, mut b) = (ver_nums(remote), ver_nums(local));
    if a.is_empty() {
        return false;
    }
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

/// JSON 裡第一個 "key": "值"
fn json_str(json: &str, key: &str) -> Option<String> {
    let k = format!("\"{key}\"");
    let i = json.find(&k)? + k.len();
    let rest = json[i..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

pub fn app_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

struct Release {
    tag: String,
    zip: String,
}

/// 查 GitHub Releases 最新版；沒有新版回傳 None
fn check_app() -> Result<Option<Release>, String> {
    let json = crate::http::github_api(&format!("https://api.github.com/repos/{APP_REPO}/releases/latest"))?;
    let tag = json_str(&json, "tag_name").ok_or_else(|| tr("upd.no_asset"))?;
    if !newer(&tag, app_version()) {
        return Ok(None);
    }
    let zip = asset_urls(&json)
        .into_iter()
        .find(|u| {
            let n = u.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
            n.starts_with("amberplayer") && n.ends_with("-win64.zip")
        })
        .ok_or_else(|| tr("upd.no_asset"))?;
    Ok(Some(Release { tag, zip }))
}

static APP_UPDATED: AtomicBool = AtomicBool::new(false);

/// 下載新版 zip，取出 AmberPlayer.exe 換上（執行中的 exe 可以改名，不能覆蓋）
fn update_app() -> Result<String, String> {
    log(trf("upd.app_check", &[app_version()]));
    let Some(rel) = check_app()? else {
        // 已經是最新版，但附屬檔案有缺：補回來
        let miss = missing_files();
        if !miss.is_empty() {
            log(trf("upd.files_missing", &[&miss.join(" · ")]));
            let (upd, add) = fetch_files(true)?;
            log(trf("upd.files_synced", &[&upd.to_string(), &add.to_string()]));
            crate::idlecfg::redraw();
        }
        return Ok(trf("upd.app_latest", &[app_version()]));
    };
    let name = rel.zip.rsplit('/').next().unwrap_or("").to_string();
    log(trf("upd.downloading", &[&name]));
    let data = crate::http::download(&rel.zip)?;
    let tmp = std::env::temp_dir().join(format!("amber-app-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let archive = tmp.join("app.zip");
    std::fs::write(&archive, &data).map_err(|e| e.to_string())?;
    log(tr("upd.extracting"));
    let a = archive.to_string_lossy().to_string();
    let t = tmp.to_string_lossy().to_string();
    let o = std::process::Command::new("tar").args(["-xf", &a, "-C", &t]).creation_flags_hidden().output().map_err(|e| e.to_string())?;
    // zip 裡可能有一層資料夾
    let found = find_file(&tmp, "AmberPlayer.exe", 2);
    let Some(new_exe) = found else {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(trf("upd.extract_fail", &[String::from_utf8_lossy(&o.stderr).trim()]));
    };
    // exe 以外的檔案也一起更新：圖示、授權、說明、元件；設定檔只補新的、不覆蓋使用者改過的
    if let Some(pkg) = new_exe.parent() {
        let (upd, add) = sync_package(pkg);
        if upd + add > 0 {
            log(trf("upd.files_synced", &[&upd.to_string(), &add.to_string()]));
        }
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| trf("upd.app_denied", &[&e.to_string()]))?;
    if let Err(e) = std::fs::copy(&new_exe, &exe) {
        let _ = std::fs::rename(&old, &exe);
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(trf("upd.app_denied", &[&e.to_string()]));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    APP_UPDATED.store(true, Ordering::Release);
    Ok(trf("upd.app_ready", &[&rel.tag]))
}

/// 把新版發行包（pkg＝解壓後 AmberPlayer.exe 所在的資料夾）的內容同步到程式資料夾，回傳（更新, 新增）數量。
/// 規則：
/// - AmberPlayer.exe：由呼叫端最後處理
/// - libmpv-2.dll：不動（由「更新 mpv」管理，發行包的不一定比較新）
/// - portable_config\…：只補沒有的檔案（新字型、新著色器、新腳本），已經有的設定檔一律不覆蓋
/// - 其他（icons、授權、說明、WebView2Loader.dll…）：內容不同就換新；檔案被鎖住時先改名成 .old 再放新的
fn sync_package(pkg: &std::path::Path) -> (usize, usize) {
    fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut files = Vec::new();
    walk(pkg, &mut files);
    let root = exe_dir();
    let (mut upd, mut add) = (0, 0);
    for f in files {
        let Ok(rel) = f.strip_prefix(pkg) else { continue };
        let rel_s = rel.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
        if rel_s == "amberplayer.exe" || rel_s == "libmpv-2.dll" {
            continue;
        }
        let target = root.join(rel);
        if let Some(d) = target.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if !target.exists() {
            if std::fs::copy(&f, &target).is_ok() {
                add += 1;
            }
            continue;
        }
        if rel_s.starts_with("portable_config/") {
            continue;
        }
        let same = std::fs::read(&target).ok().zip(std::fs::read(&f).ok()).is_some_and(|(a, b)| a == b);
        if same {
            continue;
        }
        if std::fs::copy(&f, &target).is_ok() {
            upd += 1;
            continue;
        }
        // 執行中載入的 DLL 不能覆蓋，但可以改名
        let old = PathBuf::from(format!("{}.old", target.display()));
        let _ = std::fs::remove_file(&old);
        if std::fs::rename(&target, &old).is_ok() {
            if std::fs::copy(&f, &target).is_ok() {
                upd += 1;
            } else {
                let _ = std::fs::rename(&old, &target);
            }
        }
    }
    (upd, add)
}

/// 隨程式附的背景圖（檔名用英數字：Windows 內建的 tar 解壓中文檔名不可靠）
/// 隨附的自訂主題：每款一個資料夾 portable_config\\themes\\X\\，裡面有 X.ini、X_light.ini、X_night.jpg、X_day.jpg
pub const BUNDLED_THEMES: &[&str] = &["nekomimi", "kitsune", "usagi", "seasons"];
pub const BUNDLED_BG: &[&str] = &["seaside-cat-night.jpg", "seaside-cat-day.jpg", "amber-girl-dusk.jpg", "amber-dusk-sky.jpg", "amber-day-sky.jpg"];

/// 發行包附的檔案缺了哪些（回傳要顯示給使用者看的名稱）。
/// 太舊的版本更新時只換 exe，或使用者自己只換 exe，就會缺圖示、操作手冊、背景圖片
/// 隨附的自訂主題（貓耳娘、狐耳娘、兔耳娘、季節風物詩，深淺各一；一款一個資料夾）要不要補：設定檔和它的背景圖少一個就算缺。
/// 只補一次：曾經齊全過（ini 記 bundled_themes=1）之後少了，就是使用者自己刪的，不再放回來
/// （想拿回來可以按「檢查更新」）。使用者把檔案直接放在 themes 裡（舊的放法）也算有
fn bundled_themes_missing() -> bool {
    let td = crate::theme::themes_dir();
    let has = |t: &str, x: &str| td.join(t).join(format!("{t}{x}")).is_file() || td.join(format!("{t}{x}")).is_file();
    let complete = BUNDLED_THEMES.iter().all(|t| [".ini", "_light.ini", "_night.jpg", "_day.jpg"].iter().all(|x| has(t, x)));
    let had = crate::appcfg::ext("bundled_themes", "") == "1";
    if complete && !had {
        crate::appcfg::set_ext("bundled_themes", "1");
    }
    !complete && !had
}

fn missing_files() -> Vec<String> {
    let mut out = Vec::new();
    if crate::help::manual_missing() {
        out.push(tr("upd.part_manual"));
    }
    if BUNDLED_BG.iter().any(|f| !crate::idlecfg::bg_dir().join(f).is_file()) {
        out.push(tr("upd.part_bg"));
    }
    if bundled_themes_missing() {
        out.push(tr("upd.part_themes"));
    }
    let root = crate::assoc::icons_root();
    let mut exts = crate::assoc::VIDEO.iter().chain(crate::assoc::AUDIO).chain(crate::assoc::PLAYLIST).chain(crate::assoc::SUBTITLE);
    if exts.any(|e| ["flat", "document", "dark", "gradient", "acg", "macos"].iter().any(|st| !root.join(st).join(format!("{e}.ico")).exists())) {
        out.push(tr("upd.part_icons"));
    }
    out
}

/// 下載這個版本的附屬檔案（約 19 MB），補進程式資料夾；回傳（更新, 新增）數量。
/// full＝附屬檔案包抓不到時改用完整發行包（一百多 MB，只在使用者自己按更新時用）
fn fetch_files(full: bool) -> Result<(usize, usize), String> {
    let ver = app_version();
    let base = format!("https://github.com/{APP_REPO}/releases/download/v{ver}/AmberPlayer-v{ver}");
    let data = match crate::http::download(&format!("{base}-files.zip")) {
        Ok(d) => d,
        Err(e) if !full => return Err(e),
        Err(_) => crate::http::download(&format!("{base}-win64.zip"))?,
    };
    let tmp = std::env::temp_dir().join(format!("amber-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let r = extract_files(&data, &tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

fn extract_files(data: &[u8], tmp: &std::path::Path) -> Result<(usize, usize), String> {
    let zip = tmp.join("files.zip");
    std::fs::write(&zip, data).map_err(|e| e.to_string())?;
    let o = std::process::Command::new("tar")
        .args(["-xf", &zip.to_string_lossy(), "-C", &tmp.to_string_lossy()])
        .creation_flags_hidden()
        .output()
        .map_err(|e| e.to_string())?;
    let found = find_file(tmp, "AmberPlayer.chm", 2);
    match found.as_deref().and_then(|p| p.parent()) {
        Some(pkg) => Ok(sync_package(pkg)),
        None => Err(trf("upd.extract_fail", &[String::from_utf8_lossy(&o.stderr).trim()])),
    }
}

/// 啟動時檢查附屬檔案，缺的在背景補上（每個版本補成功一次就不再補，使用者之後自己刪掉的不會一直跑回來；
/// 想補回來可以按「檢查更新」）
pub fn ensure_files() {
    let ver = app_version();
    let skip = crate::appcfg::ext("files_checked", "") == ver || !crate::appcfg::ext_on("app_update_check", true);
    let _ = std::thread::Builder::new().name("files-fix".into()).spawn(move || {
        // 隨附主題「曾經齊全」要每次啟動都記（不只換版本時），使用者之後刪掉才不會在下次更新被放回來
        let _ = bundled_themes_missing();
        if skip {
            return;
        }
        let miss = missing_files();
        if miss.is_empty() {
            crate::appcfg::set_ext("files_checked", ver);
            return;
        }
        // 等播放器啟動完再下載，不搶開檔的網路
        std::thread::sleep(std::time::Duration::from_secs(5));
        if BUSY.swap(true, Ordering::AcqRel) {
            return;
        }
        let r = fetch_files(false);
        BUSY.store(false, Ordering::Release);
        if r.is_ok() && missing_files().is_empty() {
            crate::appcfg::set_ext("files_checked", ver);
            let msg = trf("upd.files_added", &[&miss.join(" · ")]);
            mpv().cmd(&["show-text", &msg, "6000"]);
            crate::music::toast_idle(&msg, 6000);
            crate::idlecfg::redraw();
            crate::mascot::repaint();
        }
    });
}

fn find_file(dir: &std::path::Path, name: &str, depth: u32) -> Option<PathBuf> {
    let rd = std::fs::read_dir(dir).ok()?;
    let mut subs = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            subs.push(p);
        } else if p.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(name)) {
            return Some(p);
        }
    }
    if depth == 0 {
        return None;
    }
    subs.iter().find_map(|d| find_file(d, name, depth - 1))
}

/// 啟動後背景檢查（一天最多一次）；有新版就在畫面上提示
pub fn startup_check() {
    if !crate::appcfg::ext_on("app_update_check", true) {
        return;
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let last: u64 = crate::appcfg::ext("app_update_last", "0").parse().unwrap_or(0);
    if now.saturating_sub(last) < 86_400 {
        return;
    }
    crate::appcfg::set_ext("app_update_last", &now.to_string());
    std::thread::spawn(|| {
        // 等播放器啟動完再查，不搶開檔的網路與 CPU
        std::thread::sleep(std::time::Duration::from_secs(8));
        if let Ok(Some(rel)) = check_app() {
            mpv().cmd(&["show-text", &trf("upd.app_new", &[&rel.tag]), "6000"]);
        }
        // yt-dlp：沒在播網址時（不會用到 yt-dlp）才自動更新
        if ytdlp_auto_on() && !mpv().get_str("path").unwrap_or_default().contains("://") && !BUSY.load(Ordering::Acquire) {
            if let Some(v) = ytdlp_version() {
                if ytdlp_outdated(&v) {
                    BUSY.store(true, Ordering::Release);
                    let _ = update_ytdlp();
                    BUSY.store(false, Ordering::Release);
                    clear_ytdlp_cache();
                }
            }
        }
    });
}

// ───────────── yt-dlp 版本檢查 ─────────────
// 網站常常改版，yt-dlp 太舊就解析不了網址。播放網址時檢查一次版本，舊了就提醒；
// 播放失敗而且 yt-dlp 不是最新版時，自動更新後重播一次。

static YTDLP_LOCAL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static YTDLP_LATEST: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static YTDLP_REMINDED: AtomicBool = AtomicBool::new(false);
static YTDLP_FIXING: AtomicBool = AtomicBool::new(false);
/// 已經為了哪個網址自動更新重播過（避免一直重試）
static YTDLP_RETRIED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 播放失敗時自動更新 yt-dlp 並重播（預設開啟）
pub fn ytdlp_auto_on() -> bool {
    crate::appcfg::ext_on("ytdlp_auto", true)
}

pub fn toggle_ytdlp_auto() {
    let on = !ytdlp_auto_on();
    crate::appcfg::set_ext("ytdlp_auto", if on { "1" } else { "0" });
}

/// 本機 yt-dlp 的版本（例如 2025.10.22）；執行一次後快取
pub fn ytdlp_version() -> Option<String> {
    if let Some(v) = YTDLP_LOCAL.lock().ok().and_then(|g| g.clone()) {
        return Some(v);
    }
    let p = ytdlp_path()?;
    let out = std::process::Command::new(p).arg("--version").creation_flags_hidden().output().ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() {
        return None;
    }
    if let Ok(mut g) = YTDLP_LOCAL.lock() {
        *g = Some(v.clone());
    }
    Some(v)
}

/// GitHub 上最新版的版本號（每次執行查一次）
fn ytdlp_latest() -> Option<String> {
    if let Some(v) = YTDLP_LATEST.lock().ok().and_then(|g| g.clone()) {
        return Some(v);
    }
    let json = crate::http::github_api("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest").ok()?;
    let v = json_str(&json, "tag_name")?;
    if let Ok(mut g) = YTDLP_LATEST.lock() {
        *g = Some(v.clone());
    }
    Some(v)
}

/// 版本號「2025.10.22」「2025.10.22.1」轉成可比較的數字
fn ytdlp_nums(v: &str) -> Vec<u32> {
    ver_nums(v)
}

/// 版本日期距今幾天（版本號就是發佈日期）
fn ytdlp_age_days(v: &str) -> Option<i64> {
    let n = ytdlp_nums(v);
    if n.len() < 3 {
        return None;
    }
    // 日期轉成天數（公曆，夠用來估算）
    let days = |y: i64, m: i64, d: i64| -> i64 {
        let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * m + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    };
    let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64 / 86_400;
    Some(today - days(n[0] as i64, n[1] as i64, n[2] as i64))
}

/// yt-dlp 比 GitHub 最新版舊？（查不到最新版時，用超過 30 天當作舊）
fn ytdlp_outdated(local: &str) -> bool {
    match ytdlp_latest() {
        Some(latest) => {
            let (mut a, mut b) = (ytdlp_nums(&latest), ytdlp_nums(local));
            let n = a.len().max(b.len());
            a.resize(n, 0);
            b.resize(n, 0);
            a > b
        }
        None => ytdlp_age_days(local).is_some_and(|d| d > 30),
    }
}

fn clear_ytdlp_cache() {
    if let Ok(mut g) = YTDLP_LOCAL.lock() {
        *g = None;
    }
}

/// 開始播放網址時（背景執行）：yt-dlp 太舊就提醒一次
pub fn ytdlp_on_url() {
    if YTDLP_REMINDED.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        let Some(local) = ytdlp_version() else { return };
        if ytdlp_outdated(&local) {
            let latest = ytdlp_latest().unwrap_or_default();
            let age = ytdlp_age_days(&local).map(|d| d.to_string()).unwrap_or_else(|| "?".into());
            let key = if ytdlp_auto_on() { "ytdl.old_auto" } else { "ytdl.old" };
            mpv().cmd(&["show-text", &trf(key, &[&local, &age, &latest]), "7000"]);
        }
    });
}

/// 網址播放失敗時（playerr 呼叫）：yt-dlp 缺少或不是最新版就自動更新，成功後重播一次。
/// 有處理回傳 true（畫面上的提示改由這裡顯示）
fn is_youtube(url: &str) -> bool {
    let u = url.to_ascii_lowercase();
    u.contains("youtube.com/") || u.contains("youtu.be/")
}

pub fn ytdlp_fix_and_retry(url: &str) -> bool {
    if !ytdlp_auto_on() || BUSY.load(Ordering::Acquire) || YTDLP_FIXING.load(Ordering::Acquire) {
        return false;
    }
    if YTDLP_RETRIED.lock().map(|g| g.iter().any(|u| u == url)).unwrap_or(true) {
        return false;
    }
    let local = ytdlp_version();
    let need_deno = deno_path().is_none() && is_youtube(url);
    if let Some(v) = &local {
        if !ytdlp_outdated(v) && !need_deno {
            return false;
        }
    }
    if let Ok(mut g) = YTDLP_RETRIED.lock() {
        g.push(url.to_string());
    }
    YTDLP_FIXING.store(true, Ordering::Release);
    // 播放失敗後會回到待機畫面，OSD 看不到；同時用待機畫面上方的提示列，避免以為當掉
    let osd = |s: String, ms: &str| {
        mpv().cmd(&["show-text", &s, ms]);
        let busy = ms.parse::<u32>().unwrap_or(0) >= 60000;
        let icon = if busy { "⏳" } else if s.starts_with('✘') || ms == "8000" || ms == "6000" { "⚠" } else { "✔" };
        let hint = if busy { tr("ytdl.wait_hint") } else { String::new() };
        crate::playerr::set_banner(format!("{icon}  {s}"), hint);
    };
    match &local {
        Some(_) if need_deno && !ytdlp_outdated(local.as_deref().unwrap_or("")) => osd(tr("ytdl.deno_installing"), "90000"),
        Some(v) => osd(trf("ytdl.fixing", &[v]), "60000"),
        None => osd(tr("ytdl.installing"), "60000"),
    }
    let url = url.to_string();
    std::thread::spawn(move || {
        BUSY.store(true, Ordering::Release);
        let had_deno = deno_path().is_some();
        let r = if need_deno && local.as_deref().is_some_and(|v| !ytdlp_outdated(v)) { install_deno() } else { update_ytdlp() };
        BUSY.store(false, Ordering::Release);
        clear_ytdlp_cache();
        let now = ytdlp_version();
        if !had_deno && deno_path().is_some() && r.is_ok() {
            osd(tr("ytdl.deno_done"), "4000");
            mpv().cmd(&["loadfile", &url, "replace"]);
            YTDLP_FIXING.store(false, Ordering::Release);
            return;
        }
        match r {
            Ok(_) if now.is_some() && now != local => {
                osd(trf("ytdl.fixed", &[&now.unwrap_or_default()]), "4000");
                mpv().cmd(&["loadfile", &url, "replace"]);
            }
            Ok(_) => osd(tr("ytdl.same"), "6000"),
            Err(e) => osd(trf("ytdl.fix_fail", &[&e]), "8000"),
        }
        YTDLP_FIXING.store(false, Ordering::Release);
    });
    true
}

pub fn toggle_startup_check() {
    let on = !crate::appcfg::ext_on("app_update_check", true);
    crate::appcfg::set_ext("app_update_check", if on { "1" } else { "0" });
}

/// 重新啟動成新版（帶 --new-window，避免被單一視窗模式轉給舊的自己）
fn restart() {
    crate::appcfg::flush();
    if let Ok(exe) = std::env::current_exe() {
        let mut c = std::process::Command::new(exe);
        c.arg("--new-window");
        let path = mpv().get_str("path").unwrap_or_default();
        if !path.is_empty() {
            c.arg(path);
        }
        if c.spawn().is_ok() {
            unsafe {
                PostMessageW(hmain(), WM_CLOSE, 0, 0);
            }
        }
    }
}

/// 新版有問題時：用備份還原（下次啟動生效）
pub fn restore_backup() -> bool {
    for d in [exe_dir(), exe_dir().join("mpv")] {
        let bak = d.join("libmpv-2.dll.bak");
        if bak.exists() {
            return std::fs::copy(&bak, d.join("libmpv-2.dll.new")).is_ok();
        }
    }
    false
}

fn dll_dir() -> PathBuf {
    let d = exe_dir();
    if d.join("libmpv-2.dll").exists() || !d.join("mpv").join("libmpv-2.dll").exists() {
        d
    } else {
        d.join("mpv")
    }
}

fn has_avx2() -> bool {
    // 40＝PF_AVX2_INSTRUCTIONS_AVAILABLE
    unsafe { windows_sys::Win32::System::Threading::IsProcessorFeaturePresent(40) != 0 }
}

// ───────────── 工作（背景執行緒） ─────────────

static BUSY: AtomicBool = AtomicBool::new(false);

fn log(line: String) {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let raw = Box::into_raw(Box::new(line));
    unsafe {
        if PostMessageW(h, WM_LOG, 0, raw as isize) == 0 {
            drop(Box::from_raw(raw));
        }
    }
}

/// 從 GitHub JSON 取出所有 browser_download_url
pub(crate) fn asset_urls(json: &str) -> Vec<String> {
    let key = "\"browser_download_url\"";
    let mut out = Vec::new();
    let mut rest = json;
    while let Some(i) = rest.find(key) {
        rest = &rest[i + key.len()..];
        if let Some(s) = rest.find('"') {
            let r2 = &rest[s + 1..];
            if let Some(e) = r2.find('"') {
                out.push(r2[..e].to_string());
                rest = &r2[e..];
            }
        }
    }
    out
}

fn update_mpv() -> Result<String, String> {
    log(tr("upd.mpv_check"));
    let json = crate::http::github_api(MPV_API)?;
    let v3 = has_avx2();
    let urls = asset_urls(&json);
    let pick = |want_v3: bool| {
        urls.iter().find(|u| {
            let n = u.rsplit('/').next().unwrap_or("");
            n.starts_with("mpv-dev-x86_64-") && n.ends_with(".7z") && (n.contains("-v3-") == want_v3)
        })
    };
    let url = pick(v3).or_else(|| pick(false)).ok_or_else(|| tr("upd.no_asset"))?.clone();
    let name = url.rsplit('/').next().unwrap_or("").to_string();
    // 檔名裡的 git 版本（例如 git-a687796）和目前的 mpv-version（-ga687796d9）比對
    let cur = mpv().get_str("mpv-version").unwrap_or_default();
    if let Some(hash) = name.split("git-").nth(1).map(|s| s.trim_end_matches(".7z").to_string()) {
        if !hash.is_empty() && cur.contains(&format!("g{hash}")) {
            return Ok(trf("upd.mpv_latest", &[&cur]));
        }
    }
    log(trf("upd.downloading", &[&name]));
    let data = crate::http::download(&url)?;
    let tmp = std::env::temp_dir().join(format!("amber-update-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let archive = tmp.join(&name);
    std::fs::write(&archive, &data).map_err(|e| e.to_string())?;
    log(tr("upd.extracting"));
    // 先用 Windows 內建的 tar（libarchive），不行再找 7-Zip
    let a = archive.to_string_lossy().to_string();
    let t = tmp.to_string_lossy().to_string();
    let mut err = String::new();
    if let Ok(o) = std::process::Command::new("tar").args(["-xf", &a, "-C", &t, "libmpv-2.dll"]).creation_flags_hidden().output() {
        err = String::from_utf8_lossy(&o.stderr).to_string();
    }
    if !tmp.join("libmpv-2.dll").exists() {
        let mut sz: Vec<PathBuf> = vec![PathBuf::from("7z.exe"), PathBuf::from("7za.exe")];
        for v in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Ok(pf) = std::env::var(v) {
                sz.push(PathBuf::from(pf).join("7-Zip").join("7z.exe"));
            }
        }
        for z in sz {
            if let Ok(o) = std::process::Command::new(&z).args(["e", "-y", &format!("-o{t}"), &a, "libmpv-2.dll"]).creation_flags_hidden().output() {
                if tmp.join("libmpv-2.dll").exists() {
                    break;
                }
                err = String::from_utf8_lossy(&o.stdout).lines().last().unwrap_or("").to_string();
            }
        }
    }
    let dll = tmp.join("libmpv-2.dll");
    if !dll.exists() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(trf("upd.extract_fail", &[&err]));
    }
    std::fs::copy(&dll, dll_dir().join("libmpv-2.dll.new")).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(trf("upd.mpv_ready", &[&name, if v3 { "x86-64-v3" } else { "x86-64" }]))
}

pub trait Hidden {
    fn creation_flags_hidden(&mut self) -> &mut Self;
}

impl Hidden for std::process::Command {
    fn creation_flags_hidden(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        self.creation_flags(0x0800_0000)
    }
}

pub fn ytdlp_path() -> Option<PathBuf> {
    let mut c = vec![exe_dir().join("yt-dlp").join("yt-dlp.exe"), exe_dir().join("yt-dlp.exe")];
    if let Some(p) = crate::appcfg::mpv_config_dir().parent() {
        c.push(p.join("yt-dlp.exe"));
    }
    c.into_iter().find(|p| p.exists())
}

/// 資料夾版 yt-dlp（yt-dlp_win.zip）：單一 exe 版每次執行都要先解壓到暫存資料夾，
/// 解析網址前要多等 1～3 秒；資料夾版直接執行。下載後解壓到 yt-dlp\。
fn update_ytdlp_dir() -> Result<String, String> {
    log(trf("upd.downloading", &["yt-dlp_win.zip"]));
    let data = crate::http::download(YTDLP_DIR_URL)?;
    if data.len() < 1_000_000 {
        return Err(tr("upd.bad_download"));
    }
    let zip = std::env::temp_dir().join(format!("amber-ytdlp-{}.zip", std::process::id()));
    std::fs::write(&zip, &data).map_err(|e| e.to_string())?;
    let dest = exe_dir().join("yt-dlp");
    let tmp = exe_dir().join("yt-dlp.new");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let out = std::process::Command::new("tar")
        .args(["-xf", &zip.to_string_lossy(), "-C", &tmp.to_string_lossy()])
        .creation_flags_hidden()
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&zip);
    // zip 裡可能多一層資料夾
    let exe = if tmp.join("yt-dlp.exe").exists() {
        tmp.clone()
    } else {
        std::fs::read_dir(&tmp).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.join("yt-dlp.exe").exists())).ok_or_else(|| String::from_utf8_lossy(&out.stderr).to_string())?
    };
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::rename(&exe, &dest).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(tr("upd.ytdlp_installed"))
}

/// Deno 的位置（程式資料夾的 deno\deno.exe；yt-dlp 資料夾更新時會整個換掉，所以分開放）
pub fn deno_path() -> Option<PathBuf> {
    let p = exe_dir().join("deno").join("deno.exe");
    p.exists().then_some(p)
}

/// 告訴 yt-dlp 用哪個 JavaScript 執行環境（啟動時與安裝 Deno 後呼叫）
pub fn apply_js_runtime(m: &crate::mpv::Mpv, running: bool) {
    let Some(p) = deno_path() else { return };
    let v = format!("js-runtimes=deno:{}", p.display());
    if running {
        m.cmd(&["change-list", "ytdl-raw-options", "add", &v]);
    } else {
        let _ = m.set_option("ytdl-raw-options-append", &v);
    }
}

/// 下載 Deno 到 deno\（約 45 MB，只在沒有時下載）
fn install_deno() -> Result<String, String> {
    log(trf("upd.downloading", &["Deno（YouTube 驗證用）"]));
    let data = crate::http::download(DENO_URL)?;
    if data.len() < 5_000_000 {
        return Err(tr("upd.bad_download"));
    }
    let zip = std::env::temp_dir().join(format!("amber-deno-{}.zip", std::process::id()));
    std::fs::write(&zip, &data).map_err(|e| e.to_string())?;
    let dest = exe_dir().join("deno");
    std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let out = std::process::Command::new("tar")
        .args(["-xf", &zip.to_string_lossy(), "-C", &dest.to_string_lossy()])
        .creation_flags_hidden()
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&zip);
    if deno_path().is_none() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    apply_js_runtime(mpv(), true);
    Ok(tr("upd.deno_installed"))
}

fn update_ytdlp() -> Result<String, String> {
    let r = update_ytdlp_inner();
    // 沒有 Deno 就順便裝上（YouTube 需要）
    if deno_path().is_none() {
        match install_deno() {
            Ok(s) => log(format!("✔ {s}")),
            Err(e) => log(format!("✘ {}", trf("upd.failed", &[&e]))),
        }
    }
    r
}

fn update_ytdlp_inner() -> Result<String, String> {
    // 有資料夾版就更新資料夾版；第一次也改裝資料夾版（單檔版留著當備用）
    if let Ok(r) = update_ytdlp_dir() {
        return Ok(r);
    }
    match ytdlp_path() {
        Some(p) => {
            log(tr("upd.ytdlp_check"));
            let out = std::process::Command::new(&p).arg("-U").creation_flags_hidden().output().map_err(|e| e.to_string())?;
            let text = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
            let last = text.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").to_string();
            Ok(format!("yt-dlp：{last}"))
        }
        None => {
            log(trf("upd.downloading", &["yt-dlp.exe"]));
            let data = crate::http::download(YTDLP_URL)?;
            if data.len() < 1_000_000 {
                return Err(tr("upd.bad_download"));
            }
            std::fs::write(exe_dir().join("yt-dlp.exe"), data).map_err(|e| e.to_string())?;
            Ok(tr("upd.ytdlp_installed"))
        }
    }
}

fn update_shaders() -> Result<String, String> {
    let base = crate::shaders::dir();
    let _ = std::fs::create_dir_all(&base);
    // 現有的著色器＋預設組合需要的著色器
    let mut want: Vec<String> = crate::shaders::all();
    for (_, files) in crate::shaders::PRESETS {
        for f in files.iter() {
            if !want.iter().any(|x| x == f) {
                want.push(f.to_string());
            }
        }
    }
    let (mut updated, mut added, mut same, mut failed) = (0, 0, 0, 0);
    for rel in &want {
        let url = format!("{SHADER_REPO}{rel}");
        match crate::http::download(&url) {
            Ok(data) if !data.is_empty() && data.len() > 100 => {
                let path = base.join(rel.replace('/', "\\"));
                let old = std::fs::read(&path).ok();
                if old.as_deref() == Some(&data[..]) {
                    same += 1;
                    continue;
                }
                if let Some(p) = path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                if std::fs::write(&path, &data).is_ok() {
                    if old.is_some() {
                        updated += 1;
                    } else {
                        added += 1;
                    }
                    log(format!("  ✔ {rel}"));
                } else {
                    failed += 1;
                }
            }
            _ => {
                failed += 1;
                log(format!("  ✘ {rel}"));
            }
        }
    }
    Ok(trf("upd.shaders_done", &[&updated.to_string(), &added.to_string(), &same.to_string(), &failed.to_string()]))
}

/// 執行外部程式（不顯示主控台視窗），失敗時回傳輸出內容
fn exec(exe: &std::path::Path, args: &[&str]) -> Result<(), String> {
    let o = std::process::Command::new(exe).args(args).creation_flags_hidden().output().map_err(|e| format!("{}: {e}", exe.display()))?;
    if o.status.success() {
        Ok(())
    } else {
        let t = String::from_utf8_lossy(&o.stderr).to_string() + &String::from_utf8_lossy(&o.stdout);
        Err(t.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("").to_string())
    }
}

fn fetch_to(url: &str, path: &std::path::Path) -> Result<(), String> {
    log(trf("upd.downloading", &[url.rsplit('/').next().unwrap_or(url)]));
    let data = crate::http::download(url)?;
    if data.len() < 100_000 {
        return Err(tr("upd.bad_download"));
    }
    std::fs::write(path, data).map_err(|e| e.to_string())
}

/// VapourSynth（固定相容版本）＋ MVTools 補幀
fn install_vs() -> Result<String, String> {
    use crate::vsynth as v;
    let tar = PathBuf::from("tar");
    let target = v::dir();
    let tmp = std::env::temp_dir().join(format!("amber-vs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
    let ts = target.to_string_lossy().to_string();
    let result = (|| -> Result<(), String> {
        // 1. Python embeddable
        let py = tmp.join("python.zip");
        fetch_to(v::PY_URL, &py)?;
        log(tr("upd.extracting"));
        exec(&tar, &["-xf", &py.to_string_lossy(), "-C", &ts])?;
        // 2. VapourSynth 可攜版（不要說明文件與 SDK）
        let vs = tmp.join("vs.zip");
        fetch_to(v::VS_URL, &vs)?;
        log(tr("upd.extracting"));
        exec(&tar, &["-xf", &vs.to_string_lossy(), "-C", &ts, "--exclude", "doc/*", "--exclude", "sdk/*"])?;
        let _ = std::fs::remove_file(target.join("VSScriptPython38.dll"));
        // 3. python312._pth 加上搜尋路徑
        let pth = target.join("python312._pth");
        let mut text = std::fs::read_to_string(&pth).unwrap_or_default();
        for line in ["vs-scripts", "Lib\\site-packages"] {
            if !text.lines().any(|l| l.trim().eq_ignore_ascii_case(line)) {
                if !text.ends_with('\n') && !text.is_empty() {
                    text.push_str("\r\n");
                }
                text.push_str(line);
                text.push_str("\r\n");
            }
        }
        std::fs::write(&pth, text).map_err(|e| e.to_string())?;
        // 4. Python 模組（wheel 就是 zip，直接解開放進 site-packages，不需要 pip）
        let site = target.join("Lib").join("site-packages");
        std::fs::create_dir_all(&site).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(target.join("vs-scripts")).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(target.join("vs-plugins")).map_err(|e| e.to_string())?;
        let wd = tmp.join("wheel");
        std::fs::create_dir_all(&wd).map_err(|e| e.to_string())?;
        exec(&tar, &["-xf", &target.join(v::WHEEL.replace('/', "\\")).to_string_lossy(), "-C", &wd.to_string_lossy()])?;
        std::fs::copy(wd.join("vapoursynth.pyd"), site.join("vapoursynth.pyd")).map_err(|e| e.to_string())?;
        let dll = wd.join("vapoursynth-73.data").join("data").join("Lib").join("site-packages").join("vapoursynth.dll");
        std::fs::copy(dll, site.join("vapoursynth.dll")).map_err(|e| e.to_string())?;
        // 5. MVTools（7z，用 VapourSynth 附的 7z.exe 解）
        let mv = tmp.join("mvtools.7z");
        fetch_to(v::MV_URL, &mv)?;
        exec(&target.join("7z.exe"), &["e", "-y", &format!("-o{}", target.join("vs-plugins").display()), &mv.to_string_lossy(), "libmvtools.dll"])?;
        // 6. 補幀腳本
        std::fs::write(v::memc_path(), v::MEMC_VPY).map_err(|e| e.to_string())?;
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result?;
    // 7. 驗證：VSPipe 能載入核心
    exec(&target.join("VSPipe.exe"), &["--version"]).map_err(|e| trf("vs.verify_fail", &[&e]))?;
    if !v::installed() {
        return Err(tr("vs.verify_fail_files"));
    }
    v::init_env();
    Ok(trf("vs.installed", &[v::VS_VER, v::PY_VER, v::MVTOOLS_VER]))
}

/// 下載並檢查 SHA-256
fn fetch_checked(url: &str, sha: &str) -> Result<Vec<u8>, String> {
    log(trf("upd.downloading", &[url.rsplit('/').next().unwrap_or(url)]));
    let data = crate::http::download(url)?;
    if crate::util::sha256_hex(&data) != sha {
        return Err(tr("upd.bad_hash"));
    }
    Ok(data)
}

/// RIFE AI 補幀：VapourSynth 外掛＋OpenMP 執行階段＋兩個模型（約 30 MB）；沒有 VapourSynth 會先裝
fn install_rife() -> Result<String, String> {
    use crate::vsynth as v;
    if !v::installed() {
        log(format!("✔ {}", install_vs()?));
    }
    let plugins = v::dir().join("vs-plugins");
    std::fs::create_dir_all(&plugins).map_err(|e| e.to_string())?;
    // 1. 外掛
    let dll = fetch_checked(v::RIFE_DLL_URL, v::RIFE_DLL_SHA256)?;
    std::fs::write(plugins.join("librife.dll"), dll).map_err(|e| e.to_string())?;
    // 2. vcomp140.dll（wheel 就是 zip，只取這一個檔）
    let whl = fetch_checked(v::VCOMP_URL, v::VCOMP_SHA256)?;
    let tmp = std::env::temp_dir().join(format!("amber-rife-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let wf = tmp.join("rt.zip");
    std::fs::write(&wf, whl).map_err(|e| e.to_string())?;
    let r = exec(std::path::Path::new("tar"), &["-xf", &wf.to_string_lossy(), "-C", &tmp.to_string_lossy()]);
    let found = r.is_ok()
        && std::fs::read_dir(&tmp).ok().into_iter().flatten().flatten().any(|e| {
            let p = e.path().join("data").join("vcomp140.dll");
            p.exists() && std::fs::copy(&p, plugins.join("vcomp140.dll")).is_ok()
        });
    let _ = std::fs::remove_dir_all(&tmp);
    if !found {
        return Err(tr("vs.rife_rt_fail"));
    }
    // 3. 模型（每個 flownet.param＋flownet.bin）
    for m in v::RIFE_MODELS {
        let d = v::rife_models_dir().join(m);
        std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
        for f in ["flownet.param", "flownet.bin"] {
            log(trf("upd.downloading", &[&format!("{m}/{f}")]));
            let data = crate::http::download(&format!("{}{m}/{f}", v::RIFE_MODEL_BASE))?;
            if data.len() < if f.ends_with(".bin") { 1_000_000 } else { 1_000 } {
                return Err(tr("upd.bad_download"));
            }
            std::fs::write(d.join(f), data).map_err(|e| e.to_string())?;
        }
    }
    if !v::rife_installed() {
        return Err(tr("vs.verify_fail_files"));
    }
    Ok(trf("vs.rife_installed", &[v::RIFE_VER]))
}

/// AnimeJaNai AI 超解析：vs-mlrt 的 ONNX Runtime 外掛（DirectML）＋四個模型；沒有 VapourSynth 會先裝。
/// 模型授權是 CC BY-NC-SA 4.0，不隨程式散布，這裡直接從原作者的 GitHub 下載（固定版本＋SHA-256）。
fn install_janai() -> Result<String, String> {
    use crate::janai as j;
    use crate::vsynth as v;
    if !v::installed() {
        log(format!("✔ {}", install_vs()?));
    }
    let plugins = v::dir().join("vs-plugins");
    std::fs::create_dir_all(&plugins).map_err(|e| e.to_string())?;
    // 1. 外掛（7z，用 VapourSynth 附的 7z.exe 解；只解 DirectML 需要的檔，CUDA 的 90 MB 不解）
    let data = fetch_checked(j::VSORT_URL, j::VSORT_SHA256)?;
    let tmp = std::env::temp_dir().join(format!("amber-janai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let arc = tmp.join("vsort.7z");
    let r = std::fs::write(&arc, data).map_err(|e| e.to_string()).and_then(|_| {
        log(tr("upd.extracting"));
        let mut args = vec!["x".to_string(), "-y".to_string(), format!("-o{}", plugins.display()), arc.to_string_lossy().to_string()];
        args.extend(j::VSORT_FILES.iter().map(|f| f.to_string()));
        let a: Vec<&str> = args.iter().map(|x| x.as_str()).collect();
        exec(&v::dir().join("7z.exe"), &a)
    });
    let _ = std::fs::remove_dir_all(&tmp);
    r?;
    // 2. 模型
    std::fs::create_dir_all(j::models_dir()).map_err(|e| e.to_string())?;
    for m in j::MODELS {
        let data = fetch_checked(&format!("{}{}", j::MODEL_BASE, m.file), m.sha256)?;
        std::fs::write(j::models_dir().join(m.file), data).map_err(|e| e.to_string())?;
    }
    if !j::installed() {
        return Err(tr("vs.verify_fail_files"));
    }
    Ok(trf("janai.installed", &[j::MODEL_VER, j::VSORT_VER]))
}

fn run(job: u32) {
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let jobs: Vec<u32> = if job == JOB_ALL { vec![JOB_APP, JOB_MPV, JOB_YTDLP, JOB_SHADERS] } else { vec![job] };
        for j in jobs {
            let r = match j {
                JOB_MPV => update_mpv(),
                JOB_YTDLP => update_ytdlp(),
                JOB_VS => install_vs(),
                JOB_RIFE => install_rife(),
                JOB_JANAI => install_janai(),
                JOB_APP => update_app(),
                _ => update_shaders(),
            };
            log(match r {
                Ok(s) => format!("✔ {s}"),
                Err(e) => format!("✘ {}", trf("upd.failed", &[&e])),
            });
        }
        log(tr("upd.done"));
        BUSY.store(false, Ordering::Release);
        let h = hwnd();
        if !h.is_null() {
            unsafe {
                PostMessageW(h, WM_REFRESH_BTNS, 0, 0);
            }
        }
        if APP_UPDATED.load(Ordering::Acquire) {
            let h = hwnd();
            if !h.is_null() {
                unsafe {
                    PostMessageW(h, WM_ASK_RESTART, 0, 0);
                }
            }
        }
    });
}

// ───────────── 視窗 ─────────────

const CLASS: &str = "AmberPlayerUpdate";
const WM_LOG: u32 = WM_APP + 50;
const JOB_MPV: u32 = 901;
const JOB_YTDLP: u32 = 902;
const JOB_SHADERS: u32 = 903;
const JOB_ALL: u32 = 904;
const IDC_RESTORE: u32 = 905;
const IDC_LOG: u32 = 906;
const JOB_VS: u32 = 907;
const JOB_RIFE: u32 = 911;
const JOB_JANAI: u32 = 912;
const JOB_APP: u32 = 908;
const IDC_AUTO_CHECK: u32 = 909;
const WM_ASK_RESTART: u32 = WM_APP + 51;
/// 安裝完成後更新按鈕文字（安裝 → 重新安裝）
const WM_REFRESH_BTNS: u32 = WM_APP + 52;
const IDC_YTDLP_AUTO: u32 = 910;

static HWND_UPD: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static ST: RefCell<Option<(HWND, HFONT)>> = const { RefCell::new(None) };
}

pub fn hwnd() -> HWND {
    HWND_UPD.load(Ordering::Relaxed) as HWND
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn open() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(620), bottom: s(578) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("upd.title")).as_ptr(),
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            rc.right - rc.left,
            rc.bottom - rc.top,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_UPD.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let cur = mpv().get_str("mpv-version").unwrap_or_default();
        let info = trf("upd.info", &[&cur, if has_avx2() { "x86-64-v3（AVX2）" } else { "x86-64" }]);
        put(create_ctrl(win, "STATIC", &info, 0x80, 0, 0, font), 20, 14, 580, 66);
        let app_info = trf("upd.app_info", &[app_version(), APP_REPO]);
        put(create_ctrl(win, "STATIC", &app_info, 0x80, 0, 0, font), 20, 90, 300, 40);
        put(create_ctrl(win, "BUTTON", &tr("upd.app"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_APP, font), 328, 88, 140, 34);
        let chk = put(create_ctrl(win, "BUTTON", &tr("upd.app_auto"), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, IDC_AUTO_CHECK, font), 476, 90, 128, 30);
        if crate::appcfg::ext_on("app_update_check", true) {
            SendMessageW(chk, BM_SETCHECK, 1, 0);
        }
        put(create_ctrl(win, "BUTTON", &tr("upd.all"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, JOB_ALL, font), 20, 136, 140, 34);
        put(create_ctrl(win, "BUTTON", &tr("upd.mpv"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_MPV, font), 168, 136, 140, 34);
        put(create_ctrl(win, "BUTTON", &tr("upd.ytdlp"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_YTDLP, font), 316, 136, 140, 34);
        put(create_ctrl(win, "BUTTON", &tr("upd.shaders"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_SHADERS, font), 464, 136, 136, 34);
        let vs_state = if crate::vsynth::installed() { tr("vs.state_ok") } else { tr("vs.state_none") };
        let vs_info = trf("vs.info", &[crate::vsynth::VS_VER, crate::vsynth::PY_VER, crate::vsynth::MVTOOLS_VER, &vs_state]);
        put(create_ctrl(win, "STATIC", &vs_info, 0x80, 0, 0, font), 20, 180, 270, 66);
        put(create_ctrl(win, "BUTTON", &tr(if crate::vsynth::installed() { "vs.reinstall" } else { "vs.install" }), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_VS, font), 296, 184, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr(if crate::vsynth::rife_installed() { "vs.rife_reinstall" } else { "vs.rife_install" }), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_RIFE, font), 452, 184, 148, 34);
        put(create_ctrl(win, "BUTTON", &tr(if crate::janai::installed() { "janai.reinstall" } else { "janai.install" }), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, JOB_JANAI, font), 296, 222, 304, 30);
        let logw = put(create_ctrl(win, "EDIT", "", WS_VSCROLL | 0x4 | 0x800 | 0x40, WS_EX_CLIENTEDGE, IDC_LOG, font), 20, 260, 580, 260);
        put(create_ctrl(win, "BUTTON", &tr("upd.restore"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_RESTORE, font), 20, 532, 240, 32);
        let yc = put(create_ctrl(win, "BUTTON", &tr("ytdl.auto"), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, IDC_YTDLP_AUTO, font), 272, 532, 220, 32);
        if ytdlp_auto_on() {
            SendMessageW(yc, BM_SETCHECK, 1, 0);
        }
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 500, 532, 100, 32);
        ST.with(|c| *c.borrow_mut() = Some((logw, font)));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn append_log(line: &str) {
    if let Some((h, _)) = ST.with(|c| *c.borrow()) {
        unsafe {
            let len = GetWindowTextLengthW(h);
            SendMessageW(h, 0x00B1, len as usize, len as isize); // EM_SETSEL
            let t = w(&format!("{line}\r\n"));
            SendMessageW(h, 0x00C2, 0, t.as_ptr() as isize); // EM_REPLACESEL
        }
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_AUTO_CHECK => toggle_startup_check(),
                IDC_YTDLP_AUTO => toggle_ytdlp_auto(),
                j @ (JOB_MPV | JOB_YTDLP | JOB_SHADERS | JOB_ALL | JOB_VS | JOB_RIFE | JOB_JANAI | JOB_APP) => {
                    if BUSY.load(Ordering::Acquire) {
                        append_log(&tr("upd.busy"));
                    } else {
                        // 已經裝好的元件：再按一次要先確認，避免不小心重新下載
                        let done = match j {
                            JOB_VS => crate::vsynth::installed().then(|| trf("vs.ask_reinstall", &["VapourSynth"])),
                            JOB_RIFE => crate::vsynth::rife_installed().then(|| trf("vs.ask_reinstall", &["RIFE"])),
                            // 第一次安裝也要問：說明會下載什麼、模型的授權（限非商業用途）、顯示卡門檻
                            JOB_JANAI => Some(if crate::janai::installed() { trf("vs.ask_reinstall", &["AnimeJaNai"]) } else { tr("janai.ask_install") }),
                            _ => None,
                        };
                        let go = match done {
                            Some(q) => {
                                let t = w(&q);
                                let c = w(&crate::util::app_name());
                                MessageBoxW(h, t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES
                            }
                            None => true,
                        };
                        if go {
                            run(j);
                        }
                    }
                }
                IDC_RESTORE => append_log(&tr(if restore_backup() { "upd.restored" } else { "upd.no_backup" })),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_REFRESH_BTNS => {
            for (id, key) in [
                (JOB_VS, if crate::vsynth::installed() { "vs.reinstall" } else { "vs.install" }),
                (JOB_RIFE, if crate::vsynth::rife_installed() { "vs.rife_reinstall" } else { "vs.rife_install" }),
                (JOB_JANAI, if crate::janai::installed() { "janai.reinstall" } else { "janai.install" }),
            ] {
                let t = w(&tr(key));
                SetWindowTextW(GetDlgItem(h, id as i32), t.as_ptr());
            }
            0
        }
        WM_ASK_RESTART => {
            APP_UPDATED.store(false, Ordering::Release);
            let t = w(&tr("upd.app_restart"));
            let c = w(&crate::util::app_name());
            if MessageBoxW(h, t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONQUESTION) == IDYES {
                restart();
            }
            0
        }
        WM_LOG => {
            let line = *Box::from_raw(lp as *mut String);
            append_log(&line);
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_UPD.store(0, Ordering::Relaxed);
            if let Some((_, f)) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(f as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
