//! 巴哈姆特動畫瘋：解析網址的集數放進播放清單，取得官方串流網址在琥珀影音播放。
//! 遵守動畫瘋服務條款：
//!   - 不規避廣告：付費會員（無廣告）直接播放；訪客和免費會員要先在內建瀏覽器的官方播放頁看完廣告（bahaad.rs），
//!     官方頁面拿到正片位址後才接回來播，畫質也和官方給的一樣（訪客 360p）。
//!   - 不提供下載：不寫出任何影片檔，播放動畫瘋時阻止 mpv 的錄製功能（stream-record）。
//!   - 速度上限比照官方播放器：最高 2 倍速。
//!
//! 付費會員的流程參考網頁版播放器：getdeviceid → token → unlock／checklock → videoStart → video_src。

use crate::app::{self, hmain, mpv};
use crate::http::{self, Jar, UA};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ANI: &str = "https://ani.gamer.com.tw";
/// 官方播放器的最高速度
pub const MAX_SPEED: f64 = 2.0;
/// 比 ytdl_hook（10）早執行
pub const HOOK_PRIORITY: i32 = 5;

// ───────────── 帳號資料（DPAPI 加密） ─────────────

#[derive(Default, Clone)]
struct Account {
    user: String,
    pass: String,
    cookie: String,
    device: String,
    /// 各個 Cookie 的到期時間（「名稱=Unix 秒; …」）。沒記到的＝不知道期限，照舊一直保留
    exp: String,
}

static ACCOUNT: Mutex<Option<Account>> = Mutex::new(None);
/// 本機有憑證，但動畫瘋已不承認（需要重新登入）
static EXPIRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn store_path() -> PathBuf {
    config_dir().join("bahamut.dat")
}

fn load_account() -> Account {
    let mut a = Account::default();
    if let Some(plain) = std::fs::read(store_path()).ok().and_then(|d| crate::secure::unprotect(&d)) {
        for line in String::from_utf8_lossy(&plain).lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k {
                    "user" => a.user = v.to_string(),
                    "pass" => a.pass = v.to_string(),
                    "cookie" => a.cookie = v.to_string(),
                    "device" => a.device = v.to_string(),
                    "exp" => a.exp = v.to_string(),
                    _ => {}
                }
            }
        }
    }
    a
}

/// 無痕播放期間登入的帳號：只放在記憶體，關閉無痕播放或結束程式就沒了，不會動到已儲存的帳號
static PRIVATE_ACC: Mutex<Option<Account>> = Mutex::new(None);

fn account() -> Account {
    account_for(crate::recent::private())
}

fn account_for(private: bool) -> Account {
    if private {
        return PRIVATE_ACC.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    }
    let mut g = ACCOUNT.lock().unwrap_or_else(|e| e.into_inner());
    let a = g.get_or_insert_with(load_account);
    // 和瀏覽器一樣：過期的 Cookie 不再送出。帶著過期的登入資料去連線，巴哈會記成一次「登入失敗」
    if let Some((cookie, exp)) = prune(&a.cookie, &a.exp, now_secs()) {
        let was = has_login(&a.cookie);
        a.cookie = cookie;
        a.exp = exp;
        if was && !has_login(&a.cookie) {
            a.cookie = strip_login(&a.cookie);
            a.device.clear();
            EXPIRED.store(true, std::sync::atomic::Ordering::Relaxed);
            trace("登入資料已到期：已丟掉，不會再送出（需要重新登入）");
        }
        write_account(a);
    }
    a.clone()
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 到期時間的記錄（「名稱=秒; …」）
fn parse_exp(s: &str) -> BTreeMap<String, u64> {
    Jar::parse_header(s).map.into_iter().filter_map(|(k, v)| v.parse().ok().map(|t| (k, t))).collect()
}

fn exp_string(m: &BTreeMap<String, u64>) -> String {
    m.iter().map(|(k, t)| format!("{k}={t}")).collect::<Vec<_>>().join("; ")
}

/// 拿掉已經過期的 Cookie；沒有任何一個過期時回傳 None
fn prune(cookie: &str, exp: &str, now: u64) -> Option<(String, String)> {
    if exp.is_empty() {
        return None;
    }
    let mut e = parse_exp(exp);
    let dead: Vec<String> = e.iter().filter(|(_, t)| **t <= now).map(|(k, _)| k.clone()).collect();
    if dead.is_empty() {
        return None;
    }
    let mut j = Jar::parse_header(cookie);
    for k in &dead {
        j.map.remove(k);
        e.remove(k);
    }
    Some((j.header(), exp_string(&e)))
}

/// 代表登入身分的 Cookie（電腦版 BAHA…、手機版 MB_BAHA…）
fn is_login_cookie(name: &str) -> bool {
    name.starts_with("BAHA") || name.starts_with("MB_BAHA")
}

/// 拿掉所有代表登入身分的 Cookie，其餘（裝置、年齡確認等）留著
fn strip_login(cookie: &str) -> String {
    let mut j = Jar::parse_header(cookie);
    j.map.retain(|k, _| !is_login_cookie(k));
    j.header()
}

/// 伺服器已經不認這份登入（過期、在別處登出…）：立刻丟掉，之後不再送出。
/// 以前會留著繼續重試，等於拿失效的登入資料一再去連線，巴哈會記成「嘗試登入卻失敗」並發通知。
fn drop_login(why: &str) {
    let mut a = account();
    EXPIRED.store(true, std::sync::atomic::Ordering::Relaxed);
    // 已經丟過了（同一次流程裡伺服器回報第二次）
    if strip_login(&a.cookie) == Jar::parse_header(&a.cookie).header() {
        return;
    }
    let mut e = parse_exp(&a.exp);
    e.retain(|k, _| !is_login_cookie(k));
    a.cookie = strip_login(&a.cookie);
    a.exp = exp_string(&e);
    a.device.clear();
    save_account(&a);
    trace(&format!("登入已失效（{why}）：已丟掉舊的登入資料，不會再送出"));
}

/// 這次回應之後登入憑證不見了（伺服器要求刪除）
fn login_died(before: &BTreeMap<String, String>, after: &BTreeMap<String, String>) -> bool {
    let has = |m: &BTreeMap<String, String>| m.contains_key("BAHARUNE") || m.contains_key("BAHAENUR");
    has(before) && !has(after)
}

fn save_account(a: &Account) {
    save_account_for(crate::recent::private(), a);
}

/// 進出無痕播放時：無痕期間登入的帳號丟掉
pub fn clear_private() {
    *PRIVATE_ACC.lock().unwrap_or_else(|e| e.into_inner()) = None;
    EXPIRED.store(false, std::sync::atomic::Ordering::Relaxed);
}

fn save_account_for(private: bool, a: &Account) {
    if private {
        *PRIVATE_ACC.lock().unwrap_or_else(|e| e.into_inner()) = Some(a.clone());
        return;
    }
    write_account(a);
    *ACCOUNT.lock().unwrap_or_else(|e| e.into_inner()) = Some(a.clone());
}

/// 只寫檔（DPAPI 加密），不動記憶體裡的那一份
fn write_account(a: &Account) {
    let text = format!("user={}\npass={}\ncookie={}\ndevice={}\nexp={}\n", a.user, a.pass, a.cookie, a.device, a.exp);
    if let Some(enc) = crate::secure::protect(text.as_bytes()) {
        let _ = std::fs::write(store_path(), enc);
    }
}

/// 有沒有登入憑證。要比對完整的名稱：手機版的 MB_BAHARUNE 不算（以前用「包含」判斷，
/// 伺服器把登入憑證刪掉後，剩下的手機版 Cookie 仍被當成已登入，結果一再拿失效的資料去連線）
fn has_login(cookie: &str) -> bool {
    let j = Jar::parse_header(cookie);
    j.map.contains_key("BAHARUNE") || j.map.contains_key("BAHAENUR")
}

pub fn logged_in() -> bool {
    has_login(&account().cookie)
}

// ───────────── 小工具 ─────────────

/// 動畫瘋播放頁網址 → sn
pub fn sn_of(url: &str) -> Option<String> {
    let u = url.trim();
    if !u.contains("ani.gamer.com.tw/animeVideo.php") {
        return None;
    }
    let q = u.split_once('?')?.1;
    q.split('&').find_map(|kv| kv.strip_prefix("sn=")).map(|s| s.chars().take_while(|c| c.is_ascii_digit()).collect::<String>()).filter(|s| !s.is_empty())
}

pub fn page_url(sn: &str) -> String {
    format!("{ANI}/animeVideo.php?sn={sn}")
}

/// 從 JSON 文字取出字串欄位（只處理簡單情況，夠用）
fn json_str(body: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let i = body.find(&pat)? + pat.len();
    let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                        out.push(ch);
                    }
                }
                other => out.push(other),
            },
            _ => out.push(c),
        }
    }
    None
}

fn json_raw(body: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let i = body.find(&pat)? + pat.len();
    let rest = body[i..].trim_start().strip_prefix(':')?.trim_start();
    Some(rest.chars().take_while(|c| !matches!(c, ',' | '}' | ']')).collect::<String>().trim().to_string())
}

fn html_text(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").trim().to_string()
}

fn api_headers(sn: &str) -> Vec<String> {
    vec![
        format!("Referer: {}", page_url(sn)),
        format!("Origin: {ANI}"),
        "Accept: application/json, text/javascript, */*; q=0.01".into(),
        "Accept-Language: zh-TW,zh;q=0.9".into(),
        "X-Requested-With: XMLHttpRequest".into(),
    ]
}

/// 送出請求，並把伺服器這次換掉的 Cookie 立刻寫回帳號。
/// 動畫瘋大約每天會在「當天第一個請求」換發新的登入憑證（BAHARUNE），舊的隨即失效；
/// 以前只有解析成功才存檔，第一個請求（集數頁、裝置代碼）拿到的新憑證被丟掉，隔天就變成「登入已過期」。
fn req(method: &str, url: &str, headers: &[String], body: Option<&[u8]>, jar: &mut Jar) -> Result<http::Resp, String> {
    let before = jar.map.clone();
    let r = http::request(method, url, headers, body, jar);
    // 訪客沒有要保存的登入憑證
    if (jar.map != before || !jar.exp.is_empty()) && logged_in() {
        let mut acc = account();
        let mut stored = Jar::parse_header(&acc.cookie);
        let mut exp = parse_exp(&acc.exp);
        for (k, v) in &jar.map {
            if before.get(k) != Some(v) {
                stored.map.insert(k.clone(), v.clone());
                // 換發的 Cookie：舊的期限不再適用（新的期限由下面補上；伺服器沒寫就是不知道）
                exp.remove(k);
            }
        }
        for k in before.keys() {
            if !jar.map.contains_key(k) {
                stored.map.remove(k);
                exp.remove(k);
            }
        }
        // 伺服器這次給的到期時間（包含內容沒變、只是延長期限的）
        for (k, t) in &jar.exp {
            if stored.map.contains_key(k) {
                exp.insert(k.clone(), *t);
            }
        }
        let (h, e) = (stored.header(), exp_string(&exp));
        if h != acc.cookie || e != acc.exp {
            if h != acc.cookie {
                let changed = jar.map.keys().filter(|k| before.get(*k) != jar.map.get(*k)).cloned().collect::<Vec<_>>().join(",");
                let removed = before.keys().filter(|k| !jar.map.contains_key(*k)).cloned().collect::<Vec<_>>().join(",");
                trace(&format!("伺服器更新了 Cookie：{changed}；刪除：{removed}（{}）", url.split('?').next().unwrap_or("")));
            }
            acc.cookie = h;
            acc.exp = e;
            save_account(&acc);
        }
        // 伺服器把登入憑證刪掉了＝這份登入已經失效：整份丟掉，這次流程後面的請求也不再帶
        if login_died(&before, &jar.map) {
            drop_login("伺服器刪除了登入憑證");
            jar.map.retain(|k, _| !is_login_cookie(k));
        }
    }
    r
}

fn get(url: &str, sn: &str, jar: &mut Jar) -> Result<String, String> {
    let r = req("GET", url, &api_headers(sn), None, jar)?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(r.body)
}


/// 官方彈幕（JSON）；先用新版 API，失敗再用舊版
pub fn danmu(sn: &str) -> Result<String, String> {
    let mut jar = Jar::parse_header(&account().cookie);
    let new_url = format!("https://api.gamer.com.tw/anime/v1/danmu.php?videoSn={sn}&geo=TW%2CHK");
    if let Ok(body) = get(&new_url, sn, &mut jar) {
        if body.contains("\"text\"") {
            return Ok(body);
        }
    }
    let mut h = api_headers(sn);
    h.push("Content-Type: application/x-www-form-urlencoded; charset=UTF-8".into());
    let body = format!("sn={sn}&geo=TW%2CHK");
    let r = req("POST", &format!("{ANI}/ajax/danmuGet.php"), &h, Some(body.as_bytes()), &mut jar)?;
    if r.status >= 400 {
        return Err(format!("HTTP {}", r.status));
    }
    Ok(r.body)
}

// ───────────── 解析集數 ─────────────

/// （作品名稱, [(sn, 集數名稱)]）
fn episodes(sn: &str, jar: &mut Jar) -> Result<(String, Vec<(String, String)>), String> {
    let headers = vec![
        format!("Referer: {ANI}/"),
        "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8".into(),
        "Accept-Language: zh-TW,zh;q=0.9".into(),
    ];
    let r = req("GET", &page_url(sn), &headers, None, jar)?;
    if r.status >= 400 {
        let t = r.body.find("<title>").map(|i| r.body[i + 7..].chars().take_while(|c| *c != '<').collect::<String>()).unwrap_or_default();
        return Err(format!("HTTP {} {}", r.status, t.trim()));
    }
    Ok(parse_page(&r.body, sn))
}

/// 解析播放頁 HTML：作品名稱（.anime_name h1）與集數（.season 裡的 ?sn= 連結）
pub fn parse_page(html: &str, sn: &str) -> (String, Vec<(String, String)>) {
    let mut title = html
        .find("class=\"anime_name\"")
        .and_then(|i| html[i..].find("<h1").map(|j| i + j))
        .and_then(|s| html[s..].find("</h1>").map(|e| html_text(&html[s..s + e + 5])))
        .unwrap_or_default();
    // 「作品名 [3]」去掉集數
    if let Some(i) = title.rfind(" [") {
        if title.ends_with(']') {
            title.truncate(i);
        }
    }
    let mut list = Vec::new();
    if let Some(start) = html.find("class=\"season\"") {
        let end = html[start..].find("</section>").map(|e| start + e).unwrap_or(html.len());
        let sec = &html[start..end];
        let mut group = String::new();
        let mut pos = 0;
        while pos < sec.len() {
            let next_a = sec[pos..].find("href=\"?sn=").map(|i| pos + i);
            let next_p = sec[pos..].find("<p").map(|i| pos + i);
            match (next_a, next_p) {
                (Some(a), Some(p)) if p < a => {
                    let close = sec[p..].find("</p>").map(|e| p + e + 4).unwrap_or(sec.len());
                    group = html_text(&sec[p..close]);
                    pos = close;
                }
                (Some(a), _) => {
                    let num_start = a + "href=\"?sn=".len();
                    let num: String = sec[num_start..].chars().take_while(|c| c.is_ascii_digit()).collect();
                    let lab_start = sec[num_start..].find('>').map(|i| num_start + i + 1).unwrap_or(num_start);
                    let lab_end = sec[lab_start..].find("</a>").map(|i| lab_start + i).unwrap_or(lab_start);
                    let label = html_text(&sec[lab_start..lab_end]);
                    if !num.is_empty() {
                        let name = if group.is_empty() || group == "本篇" { label } else { format!("{group} {label}") };
                        list.push((num, name));
                    }
                    pos = lab_end.max(num_start);
                }
                _ => break,
            }
        }
    }
    if list.is_empty() {
        list.push((sn.to_string(), String::new()));
    }
    if title.is_empty() {
        title = "動畫瘋".to_string();
    }
    (title, list)
}

// ───────────── 取得串流網址 ─────────────

#[derive(Debug)]
enum ResolveError {
    NotLoggedIn,
    NotVip,
    Other(String),
}

fn resolve(sn: &str) -> Result<(String, Jar), ResolveError> {
    let mut r = resolve_inner(sn);
    // 裝置驗證異常（1007）：裝置代碼已清掉，馬上用新的裝置代碼再試一次
    if matches!(&r, Err(ResolveError::Other(s)) if s.contains("(1007)")) {
        trace(&format!("sn={sn} 裝置驗證異常，重新取得裝置代碼再試一次"));
        r = resolve_inner(sn);
    }
    // 伺服器說沒登入時不再重試：resolve_inner 已經把失效的登入資料丟掉（EXPIRED），
    // 由畫面請使用者重新登入。以前會帶著同一份資料再連首頁和授權好幾次，每次都是一筆失敗的登入
    match &r {
        Ok((src, _)) => trace(&format!("sn={sn} OK {}", src.split('?').next().unwrap_or(""))),
        Err(e) => trace(&format!("sn={sn} 失敗 {e:?}")),
    }
    r
}

/// 只改裝置代碼（Cookie 用目前存檔的，可能剛被 req() 更新過）
fn set_device(dev: &str) {
    let mut a = account();
    a.device = dev.to_string();
    save_account(&a);
}

/// 存下這次解析用的 Cookie 和裝置代碼
fn store(jar: &Jar, dev: &str) {
    let mut a = account();
    a.cookie = jar.header();
    a.device = dev.to_string();
    save_account(&a);
}

fn resolve_inner(sn: &str) -> Result<(String, Jar), ResolveError> {
    let mut acc = account();
    trace(&format!("sn={sn} 開始；已登入={} 裝置代碼={}", logged_in(), !acc.device.is_empty()));
    if !logged_in() {
        return Err(ResolveError::NotLoggedIn);
    }
    let mut jar = Jar::parse_header(&acc.cookie);
    let e = |s: String| ResolveError::Other(s);
    if acc.device.is_empty() {
        let b = get(&format!("{ANI}/ajax/getdeviceid.php"), sn, &mut jar).map_err(e)?;
        acc.device = json_str(&b, "deviceid").ok_or_else(|| ResolveError::Other(format!("deviceid: {}", b.chars().take(120).collect::<String>())))?;
    }
    let dev = acc.device.clone();
    // 和網頁播放器相同的流程：先取得播放授權（token.php，會回傳是否為付費會員），
    // 再 unlock／checklock／videoStart，伺服器才會把這次播放記成「付費會員免廣告」；
    // 少了這幾步，付費會員也會被要求看廣告（錯誤 1015）
    let hash = random_hash();
    let tok = get(&format!("{ANI}/ajax/token.php?adID=0&sn={sn}&device={dev}&hash={hash}"), sn, &mut jar).map_err(e)?;
    let _ = std::fs::write(crate::util::config_dir().join("bahamut-token.json"), tok.as_bytes());
    trace(&format!("token: {}", tok.chars().take(300).collect::<String>()));
    if tok.contains("\"error\"") {
        let code = json_raw(&tok, "code").unwrap_or_default();
        let msg = json_str(&tok, "message").unwrap_or_default();
        if msg.contains("登入") {
            return Err(ResolveError::NotLoggedIn);
        }
        if code == "1007" {
            set_device("");
        }
        return Err(ResolveError::Other(format!("{msg} ({code})")));
    }
    // 登入已過期（Cookie 還在但伺服器不認）：丟掉這份登入資料、請使用者重新登入，不要當成非付費會員
    if matches!(json_raw(&tok, "login").as_deref(), Some("false") | Some("0")) {
        drop_login("伺服器回報未登入");
        return Err(ResolveError::NotLoggedIn);
    }
    // 動畫瘋會不定期更換登入憑證：每次都把伺服器回的新 Cookie 存起來，避免下次帶著過期的憑證
    store(&jar, &dev);
    if !matches!(json_raw(&tok, "vip").as_deref(), Some("true") | Some("1")) {
        // 非付費會員要在官方網站看完廣告，這裡不略過廣告
        return Err(ResolveError::NotVip);
    }
    for u in [
        format!("{ANI}/ajax/unlock.php?sn={sn}&ttl=0"),
        format!("{ANI}/ajax/checklock.php?device={dev}&sn={sn}"),
        format!("{ANI}/ajax/unlock.php?sn={sn}&ttl=0"),
        format!("{ANI}/ajax/unlock.php?sn={sn}&ttl=0"),
        format!("{ANI}/ajax/videoStart.php?sn={sn}"),
    ] {
        let _ = get(&u, sn, &mut jar);
    }
    let _ = get(&format!("{ANI}/ajax/token.php?sn={sn}&device={dev}&hash={}", random_hash()), sn, &mut jar);
    // 動畫瘋已停用舊的 /ajax/m3u8.php，改用新 API（與網頁版相同）
    let url = format!("https://api.gamer.com.tw/anime/v1/video_src.php?videoSn={sn}&deviceid={dev}&deviceTypeUseCases=1");
    let b = get(&url, sn, &mut jar).map_err(e)?;
    if b.contains("\"error\"") {
        let code = json_raw(&b, "code").unwrap_or_default();
        let msg = json_str(&b, "message").unwrap_or_default();
        return Err(match code.as_str() {
            // 需要先看廣告＝非付費會員
            "1015" => ResolveError::NotVip,
            // 裝置驗證異常：下次重新取得裝置代碼
            "1007" => {
                set_device("");
                ResolveError::Other(format!("{msg} ({code})"))
            }
            _ => ResolveError::Other(format!("{msg} ({code})")),
        });
    }
    // 回應存一份給除錯用（只在自己電腦上，含有暫時的播放權杖）
    let _ = std::fs::write(crate::util::config_dir().join("bahamut-debug.json"), b.as_bytes());
    // data.srcUseCases[]：可能同時有廣告和正片，要挑正片；舊格式 data.src／src
    let mut src = pick_main_src(&b)
        .or_else(|| json_str(&b, "playlist"))
        .or_else(|| json_str(&b, "src"))
        .ok_or_else(|| ResolveError::Other(b.chars().take(160).collect()))?;
    if src.starts_with("//") {
        src = format!("https:{src}");
    }
    // 保存可能更新過的 Cookie 與裝置代碼
    store(&jar, &dev);
    Ok((src, jar))
}

/// 從 video_src.php 的回應取出正片的播放位址；伺服器回錯誤（例如還沒看廣告）時是 None
pub fn main_src_of(body: &str) -> Option<String> {
    if body.contains("\"error\"") {
        return None;
    }
    let src = pick_main_src(body).or_else(|| json_str(body, "playlist")).or_else(|| json_str(body, "src"))?;
    Some(if src.starts_with("//") { format!("https:{src}") } else { src }).filter(|s| s.starts_with("http"))
}

/// 訪客／免費會員看完廣告後，官方頁面拿到的正片位址（集數, 位址, 什麼時候拿到的）
static GUEST_SRC: Mutex<Option<(String, String, std::time::Instant)>> = Mutex::new(None);

fn take_guest_src(sn: &str) -> Option<String> {
    let mut g = GUEST_SRC.lock().unwrap_or_else(|e| e.into_inner());
    // 位址裡的授權有時效，放太久的不用
    match g.take() {
        Some((s, src, at)) if s == sn && at.elapsed().as_secs() < 120 => Some(src),
        _ => None,
    }
}

/// 主執行緒：開官方播放頁讓使用者看廣告，拿到正片位址後回到清單裡的這一集開始播
fn start_guest_ad() {
    let page = LAST_PAGE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Some(sn) = sn_of(&page) else { return };
    let name = title_for(&page).unwrap_or_default();
    let title = if name.is_empty() { tr("baha.ad_title") } else { format!("{name}｜{}", tr("baha.ad_title")) };
    mpv().cmd(&["show-text", &tr("baha.ad_wait"), "6000"]);
    let sn2 = sn.clone();
    let r = crate::bahaad::open(
        &sn,
        &title,
        &account().cookie,
        Box::new(move |src| {
            let m = mpv();
            let Some(src) = src else {
                m.cmd(&["show-text", &tr("baha.ad_closed"), "4000"]);
                return;
            };
            *GUEST_SRC.lock().unwrap_or_else(|e| e.into_inner()) = Some((sn2.clone(), src, std::time::Instant::now()));
            let n = m.get_i64("playlist-count").unwrap_or(0);
            let idx = (0..n).find(|i| m.get_str(&format!("playlist/{i}/filename")).and_then(|f| sn_of(&f)).as_deref() == Some(sn2.as_str()));
            match idx {
                Some(i) => m.cmd(&["playlist-play-index", &i.to_string()]),
                None => m.cmd(&["loadfile", &page_url(&sn2)]),
            }
        }),
    );
    if let Err(e) = r {
        // 內建瀏覽器開不起來（沒有 WebView2）：照舊請使用者到官方網站看
        trace(&format!("廣告視窗開不起來：{e}"));
        if msgbox(hmain(), &tr("baha.not_vip"), MB_YESNO | MB_ICONINFORMATION) == IDYES {
            shell_open(&page, None);
        }
    }
}

/// 動畫瘋的串流網址（bahamut.akamaized.net 等）
pub fn is_stream_url(u: &str) -> bool {
    let l = u.to_ascii_lowercase();
    let host = l.split("://").nth(1).unwrap_or("").split(['/', '?']).next().unwrap_or("");
    host.starts_with("bahamut.") && (host.ends_with(".akamaized.net") || host.ends_with(".gamer.com.tw"))
}

/// 除錯記錄：portable_config\bahamut.log（只留最後 200 行）
pub fn trace(msg: &str) {
    let p = crate::util::config_dir().join("bahamut.log");
    let mut lines: Vec<String> = std::fs::read_to_string(&p).unwrap_or_default().lines().map(|l| l.to_string()).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    lines.push(format!("[{now}] {msg}"));
    let start = lines.len().saturating_sub(200);
    let _ = std::fs::write(&p, lines[start..].join("\r\n") + "\r\n");
}

/// token.php 要的 12 碼亂數
fn random_hash() -> String {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(7) ^ 0x9E37_79B9_7F4A_7C15;
    let chars = b"abcdefghijklmnopqrstuvwxyz0123456789";
    (0..12)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            chars[(x % chars.len() as u64) as usize] as char
        })
        .collect()
}

/// 在 srcUseCases 裡挑正片：名稱含 ad／advert／preroll／commercial 的視為廣告
fn pick_main_src(body: &str) -> Option<String> {
    let j = crate::json::parse(body)?;
    let cases = j.path("data/srcUseCases").arr();
    if cases.is_empty() {
        return None;
    }
    let is_ad = |c: &crate::json::Json| -> bool {
        let mut names = String::new();
        if let crate::json::Json::Obj(v) = c {
            for (k, val) in v {
                if let crate::json::Json::Str(s) = val {
                    if !k.contains("src") && !k.contains("url") && !k.contains("playlist") {
                        names.push_str(&s.to_lowercase());
                        names.push(' ');
                    }
                }
                if k.to_lowercase().contains("ad") && matches!(val, crate::json::Json::Bool(true)) {
                    names.push_str(" ad ");
                }
            }
        }
        ["ad", "advert", "preroll", "commercial", "廣告"].iter().any(|w| names.split(|ch: char| !ch.is_alphanumeric() && ch != '廣' && ch != '告').any(|t| t == *w))
    };
    let playlist = |c: &crate::json::Json| -> Option<String> {
        let p = c.path("src/playlist").str();
        if !p.is_empty() {
            return Some(p);
        }
        let p = c.get("playlist").str();
        if !p.is_empty() {
            return Some(p);
        }
        None
    };
    cases.iter().filter(|c| !is_ad(c)).find_map(playlist).or_else(|| cases.iter().rev().find_map(playlist))
}

// ───────────── 播放整合 ─────────────

/// 目前播放的是動畫瘋（限制速度、禁止錄製）
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 剛載入整季清單時要跳到的集數（清單載入後第一次 on_load 時處理）
static PENDING_START: Mutex<Option<usize>> = Mutex::new(None);
/// 最後一次播放的播放頁網址（無法播放時給「在瀏覽器開啟」用）
static LAST_PAGE: Mutex<String> = Mutex::new(String::new());
/// 播放頁網址 → 中文標題（播放清單、視窗標題用）
static TITLES: Mutex<Option<std::collections::HashMap<String, String>>> = Mutex::new(None);

fn remember_titles(items: &[(String, String)]) {
    let mut g = TITLES.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(Default::default);
    for (t, u) in items {
        m.insert(u.clone(), t.clone());
    }
}

/// 動畫瘋網址的中文標題（沒有記錄就回傳 None）
pub fn title_for(url: &str) -> Option<String> {
    sn_of(url)?;
    TITLES.lock().ok()?.as_ref()?.get(&page_url(&sn_of(url)?)).cloned()
}

fn episode_items(title: &str, list: &[(String, String)]) -> Vec<(String, String)> {
    list.iter().map(|(s, label)| (if label.is_empty() { title.to_string() } else { format!("{title} [{label}]") }, page_url(s))).collect()
}

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn register_hook() {
    mpv().hook_add("on_load", HOOK_PRIORITY);
}

/// 開啟動畫瘋網址：背景解析集數，整季放進播放清單，從指定的那一集開始
pub fn open(url: &str, append: bool) {
    trace(&format!("open {url} append={append}"));
    let Some(sn) = sn_of(url) else { return };
    // 沒登入（或無痕播放）也能播：以訪客身分，每一集先在官方播放頁看廣告
    mpv().cmd(&["show-text", &tr(if logged_in() { "baha.loading" } else { "baha.guest_hint" }), if logged_in() { "3000" } else { "7000" }]);
    let hwnd = hmain() as isize;
    std::thread::spawn(move || {
        let mut jar = Jar::parse_header(&account().cookie);
        let res = episodes(&sn, &mut jar);
        // 讀不到集數清單（播放頁暫時打不開）也照樣播這一集，串流網址另外用 API 取得
        let msg = Box::new(match res {
            Ok((title, list)) => OpenMsg::List { sn, title, list, append },
            Err(e) => {
                trace(&format!("sn={sn} 讀取集數清單失敗：{e}，只播這一集"));
                OpenMsg::List { list: vec![(sn.clone(), String::new())], sn, title: "動畫瘋".into(), append }
            }
        });
        unsafe {
            let raw = Box::into_raw(msg);
            if PostMessageW(hwnd as HWND, app::WM_APP_BAHAMUT, 0, raw as isize) == 0 {
                drop(Box::from_raw(raw));
            }
        }
    });
}

pub enum OpenMsg {
    List { sn: String, title: String, list: Vec<(String, String)>, append: bool },
    /// 直接載入單集網址（例如腳本、貼上）時，背景補上同季其他集數
    Expand { sn: String, title: String, list: Vec<(String, String)> },
}

/// 主執行緒收到集數清單
pub fn on_open_msg(lp: LPARAM) {
    let msg = unsafe { *Box::from_raw(lp as *mut OpenMsg) };
    match msg {
        OpenMsg::Expand { sn, title, list } => {
            let items = episode_items(&title, &list);
            remember_titles(&items);
            expand_playlist(&sn, &items);
        }
        OpenMsg::List { sn, title, list, append } => {
            trace(&format!("sn={sn} 集數清單 {} 集「{title}」", list.len()));
            let items = episode_items(&title, &list);
            remember_titles(&items);
            let start = list.iter().position(|(s, _)| *s == sn).unwrap_or(0);
            if append {
                app::play_titled(&items, true);
            } else {
                *PENDING_START.lock().unwrap_or_else(|e| e.into_inner()) = Some(start);
                app::play_titled(&items, false);
            }
        }
    }
}

/// 目前播放的那一集前後插入同季其他集數（不中斷播放）
fn expand_playlist(sn: &str, items: &[(String, String)]) {
    let m = mpv();
    let cur_url = page_url(sn);
    let Some(target) = items.iter().position(|(_, u)| *u == cur_url) else { return };
    let pl = m.get_node("playlist").unwrap_or_default();
    let entries = pl.as_array();
    // 已經在清單裡的集數不重複加入
    let existing: Vec<String> = entries.iter().filter_map(|e| e.get("filename").and_then(|n| n.as_str()).and_then(sn_of)).collect();
    let Some(mut pos) = entries.iter().position(|e| e.get("filename").and_then(|n| n.as_str()).and_then(sn_of).as_deref() == Some(sn)) else { return };
    // 前面的集數依序插在目前這集之前
    for (_, u) in items[..target].iter() {
        if existing.iter().any(|x| Some(x.clone()) == sn_of(u)) {
            continue;
        }
        m.cmd(&["loadfile", u, "insert-at", &pos.to_string()]);
        pos += 1;
    }
    let mut at = pos + 1;
    for (_, u) in items[target + 1..].iter() {
        if existing.iter().any(|x| Some(x.clone()) == sn_of(u)) {
            continue;
        }
        m.cmd(&["loadfile", u, "insert-at", &at.to_string()]);
        at += 1;
    }
    crate::playlist::refresh_titles();
}

/// on_load hook：動畫瘋的播放頁網址換成官方串流網址（背景執行，完成後才讓 mpv 繼續）
pub fn on_load(id: u64) {
    let path = mpv().get_str("stream-open-filename").unwrap_or_default();
    // 捷徑（.url／.lnk）直接拖到影片畫面上時是 mpv 自己載入的，沒經過琥珀影音：
    // 換成捷徑指向的網址／檔案（插在後面接著播），捷徑本身從清單移除
    if let Some(target) = crate::shortcut::resolve(&path) {
        let m = mpv();
        let pos = m.get_i64("playlist-pos").unwrap_or(0).max(0);
        let next = (pos + 1).to_string();
        if m.command(&["loadfile", &target, "insert-at", &next]).is_err() {
            m.cmd(&["loadfile", &target, "insert-next"]);
        }
        let _ = m.set_prop("stream-open-filename", "null://");
        m.hook_continue(id);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            let m = mpv();
            let still = m.get_str(&format!("playlist/{pos}/filename")).is_some_and(|f| f == path);
            if still {
                m.cmd(&["playlist-remove", &pos.to_string()]);
            }
        });
        return;
    }
    // 整季清單剛展開：mpv 從第一集開始載入，改跳到使用者開啟的那一集
    if sn_of(&path).is_some() {
        let pending = PENDING_START.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(idx) = pending {
            let pos = mpv().get_i64("playlist-pos").unwrap_or(-1);
            if pos >= 0 && pos as usize != idx {
                let _ = mpv().set_prop("stream-open-filename", "null://");
                mpv().hook_continue(id);
                mpv().cmd(&["playlist-play-index", &idx.to_string()]);
                return;
            }
        }
    }
    if path.contains("gamer.com.tw") {
        trace(&format!("on_load {path}"));
    }
    // 直接開動畫瘋的串流網址（例如從瀏覽器複製的 m3u8）：要帶動畫瘋的來源網域才能播，
    // 一樣套用官方的限制（不能錄製、速度上限）
    if is_stream_url(&path) {
        trace("直接開啟動畫瘋串流網址");
        ACTIVE.store(true, Ordering::Relaxed);
        let m = mpv();
        let referer = LAST_PAGE.lock().map(|g| g.clone()).unwrap_or_default();
        let referer = if referer.is_empty() { format!("{ANI}/") } else { referer };
        let _ = m.set_prop("file-local-options/ytdl", "no");
        let _ = m.set_prop("file-local-options/user-agent", UA);
        let _ = m.set_prop("file-local-options/http-header-fields", &format!("Origin: {ANI},Referer: {referer}"));
        let _ = m.set_prop("file-local-options/stream-record", "");
        if m.get_f64("speed").unwrap_or(1.0) > MAX_SPEED {
            let _ = m.set_prop("speed", &MAX_SPEED.to_string());
        }
        m.hook_continue(id);
        return;
    }
    let Some(sn) = sn_of(&path) else {
        ACTIVE.store(false, Ordering::Relaxed);
        crate::live::on_load(&path);
        mpv().hook_continue(id);
        return;
    };
    ACTIVE.store(true, Ordering::Relaxed);
    *LAST_PAGE.lock().unwrap_or_else(|e| e.into_inner()) = page_url(&sn);
    let hwnd = hmain() as isize;
    let known_title = title_for(&path);
    std::thread::spawn(move || {
        let m = mpv();
        // 直接載入的單集：讀出整季集數補進清單，並取得中文標題
        let title = match known_title {
            Some(t) => Some(t),
            None => {
                let mut jar = Jar::parse_header(&account().cookie);
                match episodes(&sn, &mut jar) {
                    Ok((t, list)) => {
                        let items = episode_items(&t, &list);
                        let mine = items.iter().find(|(_, u)| *u == page_url(&sn)).map(|(x, _)| x.clone());
                        let msg = Box::into_raw(Box::new(OpenMsg::Expand { sn: sn.clone(), title: t, list }));
                        unsafe {
                            if PostMessageW(hwnd as HWND, app::WM_APP_BAHAMUT, 0, msg as isize) == 0 {
                                drop(Box::from_raw(msg));
                            }
                        }
                        mine
                    }
                    Err(e) => {
                        trace(&format!("sn={sn} 讀取集數清單失敗：{e}"));
                        None
                    }
                }
            }
        };
        if let Some(t) = &title {
            let _ = m.set_prop("file-local-options/force-media-title", t);
        }
        let got = match take_guest_src(&sn) {
            Some(src) => Ok((src, Jar::parse_header(""))),
            None => resolve(&sn),
        };
        match got {
            Ok((src, jar)) => {
                let _ = jar;
                let headers = format!("Origin: {ANI},Referer: {}", page_url(&sn));
                let _ = m.set_prop("file-local-options/ytdl", "no");
                let _ = m.set_prop("file-local-options/user-agent", UA);
                let _ = m.set_prop("file-local-options/http-header-fields", &headers);
                let _ = m.set_prop("file-local-options/stream-record", "");
                let _ = m.set_prop("stream-open-filename", &src);
                if m.get_f64("speed").unwrap_or(1.0) > MAX_SPEED {
                    let _ = m.set_prop("speed", &MAX_SPEED.to_string());
                }
                m.hook_continue(id);
            }
            Err(e) => {
                m.hook_continue(id);
                // 帳號登入過但已經失效：請使用者重新登入；沒有帳號（訪客、無痕）和免費會員：先看廣告
                let kind = match e {
                    ResolveError::NotLoggedIn if logged_in() || EXPIRED.load(Ordering::Relaxed) => 1,
                    ResolveError::NotLoggedIn | ResolveError::NotVip => 3,
                    ResolveError::Other(s) => {
                        m.cmd(&["show-text", &trf("baha.error", &[&s]), "6000"]);
                        0
                    }
                };
                // 沒辦法馬上播：先停下來，避免一直跳到下一集；要看廣告的保留清單，看完從這一集接著播
                if kind == 3 {
                    m.cmd(&["stop", "keep-playlist"]);
                } else {
                    m.cmd(&["stop"]);
                }
                if kind != 0 {
                    unsafe {
                        PostMessageW(hwnd as HWND, app::WM_APP_BAHAMUT, kind, 0);
                    }
                }
            }
        }
    });
}

/// 主執行緒：解析失敗需要使用者處理（kind 1＝未登入、2＝非付費會員）
pub fn on_notice(kind: usize) {
    let sn_url = LAST_PAGE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match kind {
        1 => account_dialog(true),
        2 => {
            let r = msgbox(hmain(), &tr("baha.not_vip"), MB_YESNO | MB_ICONINFORMATION);
            if r == IDYES && !sn_url.is_empty() {
                shell_open(&sn_url, None);
            }
        }
        3 => start_guest_ad(),
        _ => {}
    }
}

/// 速度改變時呼叫：動畫瘋最高 2 倍
pub fn check_speed(speed: f64) {
    if active() && speed > MAX_SPEED + 1e-6 {
        let _ = mpv().set_prop("speed", &MAX_SPEED.to_string());
        mpv().cmd(&["show-text", &tr("baha.speed_limit")]);
    }
}

/// 錄製被開啟時呼叫：動畫瘋不允許下載
pub fn check_record(path: &str) {
    if active() && !path.is_empty() {
        let _ = mpv().set_prop("stream-record", "");
        mpv().cmd(&["show-text", &tr("baha.no_record")]);
    }
}

// ───────────── 帳號視窗 ─────────────

const CLASS: &str = "AmberPlayerBahamut";
const IDC_WEBLOGIN: u32 = 801;
const IDC_LOGOUT: u32 = 805;
const IDC_STATUS: u32 = 806;

static HWND_ACC: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_ACC.load(Ordering::Relaxed) as HWND
}

struct D {
    status: HWND,
    font: HFONT,
}

thread_local! {
    static DLG: RefCell<Option<D>> = const { RefCell::new(None) };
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

fn status_text() -> String {
    let s = if EXPIRED.load(std::sync::atomic::Ordering::Relaxed) {
        tr("baha.status_expired")
    } else if logged_in() {
        let user = Jar::parse_header(&account().cookie).map.get("BAHAID").cloned().unwrap_or_default();
        if user.is_empty() { tr("baha.status_in_noname") } else { trf("baha.status_in", &[&user]) }
    } else {
        tr("baha.status_out")
    };
    // 無痕播放中登入的不會保存，先講清楚
    if crate::recent::private() {
        format!("{s}\n{}", tr("pv.login_temp"))
    } else {
        s
    }
}

/// 帳號視窗；need_login＝因為要播放而開啟（顯示提示）
pub fn account_dialog(need_login: bool) {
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
        let mut rc = RECT { left: 0, top: 0, right: s(540), bottom: s(290) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("baha.title")).as_ptr(),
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
        HWND_ACC.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let intro = if need_login && EXPIRED.load(std::sync::atomic::Ordering::Relaxed) { tr("baha.expired") } else if need_login { tr("baha.need_login") } else { tr("baha.intro") };
        put(create_ctrl(win, "STATIC", &intro, 0x80, 0, 0, font), 20, 14, 500, 64);
        put(create_ctrl(win, "BUTTON", &tr("baha.web_login"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_WEBLOGIN, font), 20, 86, 250, 36);
        put(create_ctrl(win, "BUTTON", &tr("baha.logout"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_LOGOUT, font), 280, 86, 120, 36);
        let status = put(create_ctrl(win, "STATIC", &status_text(), 0x80, 0, IDC_STATUS, font), 20, 132, 500, 48);
        put(create_ctrl(win, "STATIC", &tr("baha.rules"), 0x80, 0, 0, font), 20, 190, 500, 90);
        DLG.with(|c| *c.borrow_mut() = Some(D { status, font }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
    // 「登入已過期」只提醒這一次；不重新登入的話，之後照訪客的方式播放
    EXPIRED.store(false, std::sync::atomic::Ordering::Relaxed);
}

fn set_status(s: &str) {
    if let Some(h) = DLG.with(|c| c.borrow().as_ref().map(|d| d.status)) {
        set_text(h, s);
    }
}

/// 登入視窗給的到期時間（同名取第一個，和 header_of 一致）；沒有期限的（關閉瀏覽器就失效的那種）不記
fn login_expiry(cookies: &[crate::weblogin::Cookie], now: u64) -> BTreeMap<String, u64> {
    let mut seen = Vec::new();
    let mut exp = BTreeMap::new();
    for c in cookies {
        if seen.contains(&c.name) {
            continue;
        }
        seen.push(c.name.clone());
        if c.expires > now as f64 {
            exp.insert(c.name.clone(), c.expires as u64);
        }
    }
    exp
}

/// 登入視窗完成：存下 Cookie 和各自的到期時間
fn save_login(cookies: &[crate::weblogin::Cookie]) {
    let now = now_secs();
    let mut a = account();
    a.cookie = crate::weblogin::header_of(cookies);
    let exp = login_expiry(cookies, now);
    a.exp = exp_string(&exp);
    // 裝置代碼跟著登入走：留著舊的，第一次播放會先被伺服器退回一次（裝置驗證異常）
    a.device.clear();
    save_account(&a);
    EXPIRED.store(false, std::sync::atomic::Ordering::Relaxed);
    // 只記名稱和期限，不記內容
    let have = Jar::parse_header(&a.cookie);
    let life = |n: &str| match exp.get(n) {
        Some(t) => format!("{n} {:.1} 天", t.saturating_sub(now) as f64 / 86400.0),
        None if have.map.contains_key(n) => format!("{n} 沒有期限"),
        None => format!("{n} 沒有"),
    };
    trace(&format!("登入完成；憑證期限：{}、{}", life("BAHARUNE"), life("BAHAENUR")));
    let text = status_text();
    set_status(&text);
    mpv().cmd(&["show-text", &text]);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_WEBLOGIN | 1 => {
                    set_status(&tr("baha.web_wait"));
                    let login = crate::weblogin::Login {
                        title: tr("baha.web_title"),
                        url: "https://user.gamer.com.tw/login.php".into(),
                        // 動畫瘋用到兩組網域的 Cookie（ani.gamer.com.tw 與 .gamer.com.tw）
                        cookie_urls: vec!["https://ani.gamer.com.tw/".into(), "https://www.gamer.com.tw/".into()],
                        done_cookie: Some("BAHARUNE".into()),
                    };
                    if let Err(e) = crate::weblogin::open(login, Box::new(|c| save_login(&c))) {
                        set_status(&trf("baha.web_fail", &[&e]));
                    }
                }
                IDC_LOGOUT => {
                    let mut a = account();
                    a.cookie.clear();
                    a.exp.clear();
                    a.pass.clear();
                    save_account(&a);
                    EXPIRED.store(false, std::sync::atomic::Ordering::Relaxed);
                    crate::weblogin::clear_profile();
                    set_status(&status_text());
                }
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_ACC.store(0, Ordering::Relaxed);
            if let Some(d) = DLG.with(|c| c.borrow_mut().take()) {
                DeleteObject(d.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod guest_tests {
    use super::*;

    #[test]
    fn private_login_stays_in_memory() {
        let saved = account_for(false);
        let a = Account { cookie: "BAHARUNE=x; BAHAID=me".into(), ..Default::default() };
        save_account_for(true, &a);
        // 無痕期間登入的帳號拿得到，但已儲存的帳號沒被動到
        assert_eq!(account_for(true).cookie, a.cookie);
        assert_eq!(account_for(false).cookie, saved.cookie);
        clear_private();
        assert!(account_for(true).cookie.is_empty());
    }

    #[test]
    fn login_needs_the_real_credential() {
        assert!(has_login("BAHAID=me; BAHARUNE=x"));
        assert!(has_login("BAHAENUR=y"));
        // 伺服器刪掉登入憑證後剩下的手機版 Cookie 不算登入
        assert!(!has_login("MB_BAHARUNE=x; MB_BAHAID=me; ANIME_SIGN=1"));
        assert!(!has_login(""));
    }

    #[test]
    fn expired_cookies_are_not_sent() {
        let cookie = "ANIME_SIGN=s; BAHAENUR=e; BAHAID=me; BAHARUNE=r";
        // 還沒到期：不動
        assert_eq!(prune(cookie, "BAHARUNE=2000; BAHAENUR=3000", 1000), None);
        // 沒有記錄期限的：不動
        assert_eq!(prune(cookie, "", 9999), None);
        // 只有到期的那一個被拿掉
        let (c, e) = prune(cookie, "BAHARUNE=2000; BAHAENUR=3000", 2000).unwrap();
        assert_eq!(c, "ANIME_SIGN=s; BAHAENUR=e; BAHAID=me");
        assert_eq!(e, "BAHAENUR=3000");
        assert!(has_login(&c));
        // 兩個憑證都到期：不再算登入，剩下的身分 Cookie 一起丟掉
        let (c, e) = prune(cookie, "BAHARUNE=2000; BAHAENUR=3000", 3000).unwrap();
        assert!(!has_login(&c) && e.is_empty());
        assert_eq!(strip_login(&c), "ANIME_SIGN=s");
        assert_eq!(strip_login("MB_BAHAID=me; MB_BAHARUNE=x; ckM=1"), "ckM=1");
    }

    #[test]
    fn server_deleting_the_credential_ends_the_login() {
        let m = |s: &str| Jar::parse_header(s).map;
        assert!(login_died(&m("BAHARUNE=r; BAHAENUR=e; X=1"), &m("X=1; MB_BAHARUNE=x")));
        // 換發（內容變了但還在）、只刪掉其中一個、本來就沒登入：都不算
        assert!(!login_died(&m("BAHARUNE=r; BAHAENUR=e"), &m("BAHARUNE=new; BAHAENUR=e")));
        assert!(!login_died(&m("BAHARUNE=r; BAHAENUR=e"), &m("BAHAENUR=e")));
        assert!(!login_died(&m("X=1"), &m("X=1; ANIME_SIGN=2")));
    }

    #[test]
    fn expiry_comes_from_the_login_window() {
        let c = |name: &str, expires: f64| crate::weblogin::Cookie { domain: ".gamer.com.tw".into(), path: "/".into(), secure: true, expires, name: name.into(), value: "v".into() };
        // 同名取第一個；沒有期限（-1）或已經過期的不記
        let e = login_expiry(&[c("BAHARUNE", 5000.0), c("BAHARUNE", 9000.0), c("BAHAENUR", -1.0), c("OLD", 10.0)], 1000);
        assert_eq!(exp_string(&e), "BAHARUNE=5000");
        assert_eq!(parse_exp("BAHARUNE=5000; BAD=x"), e);
    }

    #[test]
    fn main_src_from_video_src_response() {
        // 還沒看廣告：伺服器回錯誤，不能當成有位址
        assert_eq!(main_src_of(r#"{"error":{"code":1015,"message":"need ad"}}"#), None);
        let ok = r#"{"data":{"deviceid":"abc","srcUseCases":[{"deviceType":1,"src":{"playlist":"//bahamut.akamaized.net/x/playlist_basic.m3u8?hdnts=1","thumbnail":"t"}}]}}"#;
        assert_eq!(main_src_of(ok).as_deref(), Some("https://bahamut.akamaized.net/x/playlist_basic.m3u8?hdnts=1"));
        assert_eq!(main_src_of("{}"), None);
    }

    #[test]
    fn guest_src_is_for_one_episode_and_expires() {
        *GUEST_SRC.lock().unwrap() = Some(("100".into(), "https://x/a.m3u8".into(), std::time::Instant::now()));
        // 別集拿不到，而且拿過就沒了
        assert_eq!(take_guest_src("101"), None);
        assert_eq!(take_guest_src("100"), None);
        *GUEST_SRC.lock().unwrap() = Some(("100".into(), "https://x/a.m3u8".into(), std::time::Instant::now()));
        assert_eq!(take_guest_src("100").as_deref(), Some("https://x/a.m3u8"));
        assert_eq!(take_guest_src("100"), None);
    }
}
