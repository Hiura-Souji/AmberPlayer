//! 影音網站登入（B站、愛奇藝、優酷、騰訊視頻、芒果TV、抖音、西瓜視頻、AcFun、微博、小紅書）：用內建無痕瀏覽器登入，
//! 把 Cookie 以 Windows 加密保存，播放時寫成暫存的 cookies.txt 交給 yt-dlp（更高畫質、會員內容）。
//! 有 DRM 加密的付費內容任何第三方播放器都不能播。

use crate::app::{hmain, mpv};
use crate::lang::{tr, trf};
use crate::util::*;
use crate::weblogin::{self, Cookie, Login};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MB_ICONWARNING};

pub struct Site {
    pub key: &'static str,
    pub name: &'static str,
    url: &'static str,
    cookie_urls: &'static [&'static str],
    done_cookie: Option<&'static str>,
}

pub const SITES: &[Site] = &[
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

/// （網站代碼, Netscape 格式的 Cookie 行）
fn load() -> Vec<(String, String)> {
    let Some(plain) = std::fs::read(store_path()).ok().and_then(|d| crate::secure::unprotect(&d)) else { return Vec::new() };
    String::from_utf8_lossy(&plain)
        .lines()
        .filter_map(|l| l.split_once(' ').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

fn save(all: &[(String, String)]) {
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
    if write_cookie_file() {
        let _ = m.set_option("ytdl-raw-options-append", &format!("cookies={}", cookie_file().display()));
        FILE_SET.store(true, Ordering::Relaxed);
    }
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

pub fn login(idx: usize) {
    let Some(site) = SITES.get(idx) else { return };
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
            mpv().cmd(&["show-text", &trf("site.saved", &[&tr(SITES.iter().find(|s| s.key == key).map(|s| s.name).unwrap_or(""))])]);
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
