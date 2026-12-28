//! 影音網站登入（YouTube、B站、愛奇藝、優酷、騰訊視頻、芒果TV、抖音、西瓜視頻、AcFun、微博、小紅書）：用內建無痕瀏覽器登入，
//! 把 Cookie 以 Windows 加密保存，播放時寫成暫存的 cookies.txt 交給 yt-dlp（更高畫質、會員內容）。
//! 有 DRM 加密的付費內容任何第三方播放器都不能播。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::util::*;
use crate::weblogin::{self, Cookie, Login};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::UI::WindowsAndMessaging::{IDOK, MB_ICONINFORMATION, MB_ICONWARNING, MB_OKCANCEL};

pub struct Site {
    pub key: &'static str,
    pub name: &'static str,
    url: &'static str,
    cookie_urls: &'static [&'static str],
    done_cookie: Option<&'static str>,
}

pub const SITES: &[Site] = &[
    // YouTube：登入 Google 後回到 YouTube，出現 LOGIN_INFO 就算登入完成（年齡限制、會員、機器人驗證）
    Site { key: "youtube", name: "site.youtube", url: "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fwww.youtube.com%2F", cookie_urls: &["https://www.youtube.com/", "https://accounts.google.com/", "https://www.google.com/"], done_cookie: Some("LOGIN_INFO") },
    Site { key: "bilibili", name: "site.bilibili", url: "https://passport.bilibili.com/login", cookie_urls: &["https://www.bilibili.com/", "https://passport.bilibili.com/"], done_cookie: Some("SESSDATA") },
    Site { key: "iqiyi", name: "site.iqiyi", url: "https://www.iqiyi.com/", cookie_urls: &["https://www.iqiyi.com/"], done_cookie: Some("P00001") },
    Site { key: "youku", name: "site.youku", url: "https://www.youku.com/", cookie_urls: &["https://www.youku.com/", "https://v.youku.com/"], done_cookie: None },
    Site { key: "qq", name: "site.qq", url: "https://v.qq.com/", cookie_urls: &["https://v.qq.com/"], done_cookie: None },
    Site { key: "mgtv", name: "site.mgtv", url: "https://www.mgtv.com/", cookie_urls: &["https://www.mgtv.com/"], done_cookie: None },
    // 抖音、西瓜視頻：yt-dlp 需要「新的 Cookie」（不一定要登入），開啟網頁等它載入後關閉即可
    Site { key: "douyin", name: "site.douyin", url: "https://www.douyin.com/", cookie_urls: &["https://www.douyin.com/"], done_cookie: None },
    Site { key: "ixigua", name: "site.ixigua", url: "https://www.ixigua.com/", cookie_urls: &["https://www.ixigua.com/"], done_cookie: None },
    Site { key: "acfun", name: "site.acfun", url: "https://www.acfun.cn/login", cookie_urls: &["https://www.acfun.cn/"], done_cookie: None },
    Site { key: "weibo", name: "site.weibo", url: "https://weibo.com/login.php", cookie_urls: &["https://weibo.com/", "https://passport.weibo.com/"], done_cookie: Some("SUB") },
    Site { key: "xhs", name: "site.xhs", url: "https://www.xiaohongshu.com/", cookie_urls: &["https://www.xiaohongshu.com/"], done_cookie: None },
];

fn store_path() -> PathBuf {
    config_dir().join("sites.dat")
}

/// 無痕播放期間登入的資料：只放在記憶體，關閉無痕播放或結束程式就沒了，不會動到已儲存的登入資料
static PRIVATE: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

fn load() -> Vec<(String, String)> {
    load_for(crate::recent::private())
}

fn save(all: &[(String, String)]) {
    save_for(crate::recent::private(), all);
}

/// （網站代碼, Netscape 格式的 Cookie 行）
fn load_for(private: bool) -> Vec<(String, String)> {
    if private {
        return PRIVATE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    }
    let Some(plain) = std::fs::read(store_path()).ok().and_then(|d| crate::secure::unprotect(&d)) else { return Vec::new() };
    String::from_utf8_lossy(&plain)
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

fn save_for(private: bool, all: &[(String, String)]) {
    if private {
        *PRIVATE.lock().unwrap_or_else(|e| e.into_inner()) = all.to_vec();
        return;
    }
    let text: String = all.iter().map(|(k, v)| format!("{k} {v}\n")).collect();
    if let Some(enc) = crate::secure::protect(text.as_bytes()) {
        let _ = std::fs::write(store_path(), enc);
    }
}

pub fn logged_in(key: &str) -> bool {
    load().iter().any(|(k, _)| k == key)
}

fn netscape(c: &Cookie) -> String {
    let domain = if c.domain.starts_with('.') || c.domain.is_empty() { c.domain.clone() } else { format!(".{}", c.domain.trim_start_matches('.')) };
    let exp = if c.expires > 0.0 { c.expires as i64 } else { 0 };
    format!("{domain}\tTRUE\t{}\t{}\t{exp}\t{}\t{}", if c.path.is_empty() { "/" } else { &c.path }, if c.secure { "TRUE" } else { "FALSE" }, c.name, c.value)
}

/// yt-dlp 用的暫存 cookies.txt（程式結束時刪除）
pub fn cookie_file() -> PathBuf {
    std::env::temp_dir().join(format!("amber-cookies-{}.txt", std::process::id()))
}

static FILE_SET: AtomicBool = AtomicBool::new(false);

/// 寫出 cookies.txt；有任何網站登入時回傳 true
pub fn write_cookie_file() -> bool {
    let all = load();
    if all.is_empty() {
        let _ = std::fs::remove_file(cookie_file());
        return false;
    }
    let mut text = String::from("# Netscape HTTP Cookie File\n");
    for (_, line) in &all {
        text.push_str(line);
        text.push('\n');
    }
    std::fs::write(cookie_file(), text).is_ok()
}

/// mpv 初始化前：有登入資料就讓 yt-dlp 使用
pub fn init_options(m: &crate::mpv::Mpv) {
    if crate::recent::private() {
        // 無痕播放：不使用任何登入資料
        let _ = std::fs::remove_file(cookie_file());
        crate::update::apply_js_runtime(m, false);
        return;
    }
    if write_cookie_file() {
        let _ = m.set_option("ytdl-raw-options-append", &format!("cookies={}", cookie_file().display()));
        FILE_SET.store(true, Ordering::Relaxed);
    }
    let b = browser();
    if !b.is_empty() {
        let _ = m.set_option("ytdl-raw-options-append", &format!("cookies-from-browser={b}"));
    }
    crate::update::apply_js_runtime(m, false);
}

/// 登入後更新 cookies.txt，必要時讓 yt-dlp 開始使用
fn refresh_runtime() {
    if write_cookie_file() && !FILE_SET.swap(true, Ordering::Relaxed) {
        mpv().cmd(&["change-list", "ytdl-raw-options", "append", &format!("cookies={}", cookie_file().display())]);
    }
}

pub fn cleanup() {
    let _ = std::fs::remove_file(cookie_file());
}

/// 切換無痕播放：進出都先把 yt-dlp 用的登入資料拿掉、無痕期間登入的丟掉；關閉無痕時再放回已儲存的
pub fn apply_private(on: bool) {
    let m = mpv();
    PRIVATE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    for k in ["cookies", "cookies-from-browser"] {
        m.cmd(&["change-list", "ytdl-raw-options", "remove", k]);
    }
    FILE_SET.store(false, Ordering::Relaxed);
    let _ = std::fs::remove_file(cookie_file());
    if !on {
        refresh_runtime();
        let b = browser();
        if !b.is_empty() {
            m.cmd(&["change-list", "ytdl-raw-options", "append", &format!("cookies-from-browser={b}")]);
        }
    }
}

pub fn login(idx: usize) {
    let Some(site) = SITES.get(idx) else { return };
    if site.key == "youtube" && !yt_warn() {
        return;
    }
    let key = site.key;
    let name = tr(site.name);
    let title = match site.done_cookie {
        Some(_) => trf("site.web_title", &[&name]),
        None => trf("site.web_title_manual", &[&name]),
    };
    let login = Login {
        title,
        url: site.url.into(),
        cookie_urls: site.cookie_urls.iter().map(|s| s.to_string()).collect(),
        done_cookie: site.done_cookie.map(|s| s.to_string()),
    };
    let res = weblogin::open(
        login,
        Box::new(move |cookies| {
            let mut all: Vec<(String, String)> = load().into_iter().filter(|(k, _)| k != key).collect();
            all.extend(cookies.iter().map(|c| (key.to_string(), netscape(c))));
            save(&all);
            refresh_runtime();
            let name = tr(SITES.iter().find(|s| s.key == key).map(|s| s.name).unwrap_or(""));
            // 無痕播放中登入的不會保存
            let msg = if crate::recent::private() { format!("{name}：{}", tr("pv.login_temp")) } else { trf("site.saved", &[&name]) };
            mpv().cmd(&["show-text", &msg, "5000"]);
        }),
    );
    if let Err(e) = res {
        msgbox(hmain(), &trf("baha.web_fail", &[&e]), MB_ICONWARNING);
    }
}

pub fn logout(idx: usize) {
    let Some(site) = SITES.get(idx) else { return };
    let all: Vec<(String, String)> = load().into_iter().filter(|(k, _)| k != site.key).collect();
    save(&all);
    write_cookie_file();
    msgbox(hmain(), &trf("site.logged_out", &[&tr(site.name)]), MB_ICONINFORMATION);
}

// ---- YouTube 的另外兩種 Cookie 來源：直接讀瀏覽器、匯入 cookies.txt ----

/// 可讀取 Cookie 的瀏覽器（yt-dlp 的 --cookies-from-browser 名稱, 顯示名稱）
pub const BROWSERS: &[(&str, &str)] = &[("firefox", "Firefox"), ("chrome", "Chrome"), ("edge", "Edge"), ("brave", "Brave"), ("opera", "Opera"), ("vivaldi", "Vivaldi")];

/// 匯入的 cookies.txt 存在 sites.dat 的這個代碼下
const IMPORT_KEY: &str = "import";

/// 目前設定的瀏覽器（空白＝不讀）
pub fn browser() -> String {
    let b = crate::appcfg::ext("cookies_browser", "");
    if BROWSERS.iter().any(|(k, _)| *k == b) { b } else { String::new() }
}

/// 第一次用 YouTube Cookie 時提醒帳號風險；按取消就不做
fn yt_warn() -> bool {
    static ASKED: Mutex<bool> = Mutex::new(false);
    if crate::appcfg::ext_on("yt_cookie_warned", false) || *ASKED.lock().unwrap_or_else(|e| e.into_inner()) {
        return true;
    }
    if msgbox(hmain(), &tr("site.yt_warn"), MB_ICONWARNING | MB_OKCANCEL) != IDOK {
        return false;
    }
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = true;
    crate::appcfg::set_ext("yt_cookie_warned", "yes");
    true
}

/// 設定要讀取 Cookie 的瀏覽器（空白＝停用），立即生效
pub fn set_browser(b: &str) {
    if !b.is_empty() && !yt_warn() {
        return;
    }
    crate::appcfg::set_ext("cookies_browser", b);
    let m = mpv();
    m.cmd(&["change-list", "ytdl-raw-options", "remove", "cookies-from-browser"]);
    if b.is_empty() {
        m.cmd(&["show-text", &tr("site.yt_browser_off")]);
    } else if crate::recent::private() {
        // 無痕播放中不讀瀏覽器裡的登入資料；設定記下來，關閉無痕後生效
        m.cmd(&["show-text", &tr("pv.browser_later"), "4000"]);
    } else {
        m.cmd(&["change-list", "ytdl-raw-options", "add", &format!("cookies-from-browser={b}")]);
        let name = BROWSERS.iter().find(|(k, _)| *k == b).map(|(_, n)| *n).unwrap_or(b);
        m.cmd(&["show-text", &trf("site.yt_browser_on", &[name]), "4000"]);
    }
}

/// 讀取瀏覽器 Cookie 失敗：停用這個設定並提示。原本有設定時回傳 true（呼叫端重播一次）
pub fn browser_failed() -> bool {
    let b = browser();
    if b.is_empty() {
        return false;
    }
    let name = BROWSERS.iter().find(|(k, _)| *k == b).map(|(_, n)| *n).unwrap_or("");
    crate::appcfg::set_ext("cookies_browser", "");
    let m = mpv();
    m.cmd(&["change-list", "ytdl-raw-options", "remove", "cookies-from-browser"]);
    m.cmd(&["show-text", &trf("site.yt_browser_failed", &[name]), "8000"]);
    true
}

pub fn has_import() -> bool {
    logged_in(IMPORT_KEY)
}

/// cookies.txt 裡有效的 Cookie 行（Netscape 格式 7 欄；#HttpOnly_ 開頭的也算）
fn parse_cookies_txt(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim_end_matches('\r'))
        .filter(|l| !l.trim().is_empty() && (!l.starts_with('#') || l.starts_with("#HttpOnly_")))
        .filter(|l| l.split('\t').count() == 7)
        .map(|l| l.to_string())
        .collect()
}

/// 匯入瀏覽器擴充功能匯出的 cookies.txt（加密保存，取代上次匯入的）
pub fn import_cookies() {
    if !yt_warn() {
        return;
    }
    let filter = tr("site.yt_txt_filter");
    let Some(path) = open_dialog(hmain(), &[&filter, "*.txt;*.cookies"], &tr("site.yt_import")) else { return };
    let text = match std::fs::read(&path) {
        Ok(d) => String::from_utf8_lossy(&d).into_owned(),
        Err(e) => {
            msgbox(hmain(), &trf("site.yt_import_bad", &[&e.to_string()]), MB_ICONWARNING);
            return;
        }
    };
    let lines = parse_cookies_txt(&text);
    if lines.is_empty() {
        msgbox(hmain(), &trf("site.yt_import_bad", &[&tr("site.yt_import_empty")]), MB_ICONWARNING);
        return;
    }
    let mut all: Vec<(String, String)> = load().into_iter().filter(|(k, _)| k != IMPORT_KEY).collect();
    let n = lines.len();
    all.extend(lines.into_iter().map(|l| (IMPORT_KEY.to_string(), l)));
    save(&all);
    refresh_runtime();
    msgbox(hmain(), &trf("site.yt_imported", &[&n.to_string()]), MB_ICONINFORMATION);
}

pub fn clear_import() {
    let all: Vec<(String, String)> = load().into_iter().filter(|(k, _)| k != IMPORT_KEY).collect();
    save(&all);
    write_cookie_file();
    mpv().cmd(&["show-text", &tr("site.yt_import_cleared")]);
}

#[cfg(test)]
mod tests {
    use super::parse_cookies_txt;

    #[test]
    fn cookies_txt_lines() {
        let t = "# Netscape HTTP Cookie File\r\n\r\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tabc\r\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tHSID\tx\n# comment\nbad line\n";
        let v = parse_cookies_txt(t);
        assert_eq!(v.len(), 2);
        assert!(v[0].ends_with("abc"));
        assert!(v[1].starts_with("#HttpOnly_"));
    }
}

#[cfg(test)]
mod private_tests {
    use super::*;

    #[test]
    fn private_logins_stay_in_memory() {
        let saved = load_for(false);
        let mine = vec![("youtube".to_string(), ".youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\tx".to_string())];
        save_for(true, &mine);
        // 無痕期間登入的拿得到，已儲存的沒被動到
        assert_eq!(load_for(true), mine);
        assert_eq!(load_for(false), saved);
        PRIVATE.lock().unwrap().clear();
        assert!(load_for(true).is_empty());
    }
}
