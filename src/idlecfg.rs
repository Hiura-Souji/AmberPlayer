//! 待機畫面自訂（像 mpv 的設定檔一樣，用文字檔高度自訂）：portable_config\idle.ini
//! 存檔後立即生效，不用重開。右鍵「外觀 → 待機畫面」也能直接設定常用項目。

use crate::lang::tr;
use crate::theme;
use crate::util::*;
use std::path::PathBuf;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::COLORREF;

#[derive(Clone, Default)]
pub struct IdleCfg {
    /// None＝內建；Some("")＝不顯示；Some(路徑)＝圖片
    pub logo: Option<String>,
    pub logo_scale: i32,
    pub title: Option<String>,
    pub title_color: Option<COLORREF>,
    pub title_size: i32,
    pub subtitle: Option<String>,
    pub hint: Option<String>,
    pub text_color: Option<COLORREF>,
    pub background: Option<COLORREF>,
    pub background_image: Option<String>,
    /// 琥珀娘主題自己的那一格背景圖（那個主題有配好的背景，另外記才不會和其他主題選的互相蓋掉）
    pub mascot_background_image: Option<String>,
    /// 自己帶背景圖的自訂主題各有一格（主題檔名, 圖片路徑）；idle.ini 裡寫成 background_image@檔名=
    pub theme_backgrounds: Vec<(String, String)>,
    pub background_dim: i32,
    /// 待機畫面要不要列出最近播放（idle.ini 寫 recent=none 就不列；紀錄本身還在）
    pub recent: bool,
}

pub fn path() -> PathBuf {
    config_dir().join("idle.ini")
}

static CACHE: Mutex<Option<(Option<std::time::SystemTime>, IdleCfg)>> = Mutex::new(None);

/// 偏好設定開著的期間，待機畫面的修改先放在這裡（整個 idle.ini 的文字），畫面照這份顯示；
/// 按「確定」或「套用」才寫進檔案，按「取消」就丟掉。改到一半程式被關掉或當掉，檔案還是原來的樣子
static PENDING: Mutex<Option<String>> = Mutex::new(None);

fn pending() -> Option<String> {
    PENDING.lock().ok().and_then(|g| g.clone())
}

/// 目前生效的內容：有暫存的用暫存的，沒有就讀檔案（None＝檔案不存在）
fn current_text() -> Option<String> {
    pending().or_else(|| std::fs::read_to_string(path()).ok())
}

/// 開始暫存（偏好設定開啟時）
pub fn begin_preview() {
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    if let Ok(mut g) = PENDING.lock() {
        *g = Some(text);
    }
    changed();
}

/// 把暫存的內容寫進檔案（「確定」「套用」）；暫存繼續留著，之後的修改一樣先不寫檔
pub fn commit() {
    let Some(text) = pending() else { return };
    let on_disk = std::fs::read_to_string(path()).unwrap_or_default();
    if text != on_disk {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(path(), &text);
    }
    changed();
}

/// 結束暫存：還沒寫進檔案的修改丟掉（「取消」、視窗關閉），畫面回到檔案裡的樣子
pub fn end_preview() {
    let had = PENDING.lock().ok().and_then(|mut g| g.take());
    if let Some(text) = had {
        changed();
        if text != std::fs::read_to_string(path()).unwrap_or_default() {
            redraw();
        }
    }
}

/// idle.ini 被直接改過（內建編輯器存檔）：暫存的內容換成檔案現在的樣子
pub fn file_saved() {
    if let Ok(mut g) = PENDING.lock() {
        if g.is_some() {
            *g = Some(std::fs::read_to_string(path()).unwrap_or_default());
        }
    }
    changed();
}

const TEMPLATE: &str = "; 琥珀影音 待機畫面自訂（存檔後立即生效，不用重開）\r\n\
; 等號右邊留空＝使用主題預設；顏色寫 RRGGBB（例如 FF8800）\r\n\
; 文字可用 {app}＝程式名稱　{version}＝琥珀影音版本　{mpv}＝mpv 版本　\\n＝換行（只有提示文字支援）\r\n\
\r\n\
; 圖片路徑可以是絕對路徑，或相對於這個資料夾（portable_config）的路徑，例如 images\\logo.png；也可寫 ~~/images/logo.png\r\n\
; LOGO 圖片路徑（png、jpg、bmp、gif、ico）；none＝不顯示 LOGO\r\n\
logo=\r\n\
; LOGO 大小（%，30～300）\r\n\
logo_scale=100\r\n\
\r\n\
; 標題文字（預設是程式名稱）；none＝不顯示\r\n\
title=\r\n\
title_color=\r\n\
; 標題字級（%，50～300）\r\n\
title_size=100\r\n\
\r\n\
; 標題下面那行（預設是版本資訊）；none＝不顯示\r\n\
subtitle=\r\n\
; 下方提示文字（預設是「也可以把檔案拖曳到這裡…」）；none＝不顯示\r\n\
hint=\r\n\
; 次要文字（版本、提示）的顏色\r\n\
text_color=\r\n\
\r\n\
; 背景色\r\n\
background=\r\n\
; 背景圖片（填滿畫面、置中裁切）\r\n\
background_image=\r\n\
; 琥珀娘主題用的背景圖片（這個主題有自己配的背景，所以另外記；留空＝用主題配的那一張，主題沒配就是光暈）\r\n\
mascot_background_image=\r\n\
; 背景圖片變暗（0～90 %），讓文字比較清楚\r\n\
background_dim=30\r\n\
\r\n\
; 最近播放清單；none＝待機畫面不列出來（紀錄還在，右鍵選單的「最近播放」看得到）\r\n\
recent=\r\n";

/// 圖片路徑：絕對路徑照用；相對路徑以 idle.ini 所在的 portable_config 為準（找不到再試程式資料夾）；
/// 也可以用 mpv 的寫法 ~~/（＝portable_config）
pub fn resolve(p: &str) -> String {
    let p = p.trim();
    if p.is_empty() {
        return String::new();
    }
    let rest = p.strip_prefix("~~/").or_else(|| p.strip_prefix("~~\\"));
    if let Some(r) = rest {
        return config_dir().join(r).to_string_lossy().into_owned();
    }
    let pb = PathBuf::from(p);
    if pb.is_absolute() {
        return p.to_string();
    }
    let a = config_dir().join(&pb);
    if a.exists() {
        return a.to_string_lossy().into_owned();
    }
    let b = exe_dir().join(&pb);
    if b.exists() {
        return b.to_string_lossy().into_owned();
    }
    a.to_string_lossy().into_owned()
}

/// 寫入設定時：在 portable_config 或程式資料夾裡的檔案改存相對路徑，整個資料夾搬走也能用
fn portable(p: &str) -> String {
    let pb = PathBuf::from(p);
    if let Ok(r) = pb.strip_prefix(config_dir()) {
        return r.to_string_lossy().into_owned();
    }
    if let Ok(r) = pb.strip_prefix(exe_dir()) {
        return r.to_string_lossy().into_owned();
    }
    p.to_string()
}

fn parse(text: &str) -> IdleCfg {
    let mut c = IdleCfg { logo_scale: 100, title_size: 100, background_dim: 30, recent: true, ..Default::default() };
    let opt = |v: &str| -> Option<String> {
        let v = v.trim().trim_matches('"');
        if v.is_empty() {
            None
        } else if v.eq_ignore_ascii_case("none") {
            Some(String::new())
        } else {
            Some(v.to_string())
        }
    };
    for line in text.lines() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        let Some((k, v)) = t.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "logo" => c.logo = opt(v).map(|p| if p.is_empty() { p } else { resolve(&p) }),
            "logo_scale" => c.logo_scale = v.parse().unwrap_or(100).clamp(30, 300),
            "title" => c.title = opt(v),
            "title_color" => c.title_color = theme::hex(v),
            "title_size" => c.title_size = v.parse().unwrap_or(100).clamp(50, 300),
            "subtitle" => c.subtitle = opt(v),
            "hint" => c.hint = opt(v),
            "text_color" => c.text_color = theme::hex(v),
            "background" => c.background = theme::hex(v),
            "background_image" => c.background_image = opt(v).filter(|s| !s.is_empty()).map(|p| resolve(&p)),
            "mascot_background_image" => c.mascot_background_image = opt(v).filter(|s| !s.is_empty()).map(|p| resolve(&p)),
            "background_dim" => c.background_dim = v.parse().unwrap_or(30).clamp(0, 90),
            "recent" => c.recent = !v.trim_matches('"').eq_ignore_ascii_case("none"),
            _ if k.starts_with(THEME_BG) => {
                if let Some(p) = opt(v).filter(|s| !s.is_empty()) {
                    c.theme_backgrounds.push((k[THEME_BG.len()..].to_string(), resolve(&p)));
                }
            }
            _ => {}
        }
    }
    c
}

/// 目前設定（檔案改過才重新讀）
pub fn get() -> IdleCfg {
    let p = path();
    let pend = pending();
    // 暫存中不看檔案時間（改暫存內容時 changed() 會清掉快取）
    let mt = if pend.is_some() { None } else { std::fs::metadata(&p).and_then(|m| m.modified()).ok() };
    if let Ok(g) = CACHE.lock() {
        if let Some((t, c)) = g.as_ref() {
            if *t == mt {
                return c.clone();
            }
        }
    }
    let c = parse(&pend.unwrap_or_else(|| std::fs::read_to_string(&p).unwrap_or_default()));
    crate::gfx::forget_image();
    if let Ok(mut g) = CACHE.lock() {
        *g = Some((mt, c.clone()));
    }
    c
}

fn expand(s: &str, mpv_ver: &str) -> String {
    s.replace("{app}", &app_name()).replace("{version}", env!("CARGO_PKG_VERSION")).replace("{mpv}", mpv_ver)
}

/// 標題文字（空字串＝不顯示）
pub fn title() -> String {
    match get().title {
        None => app_name(),
        Some(t) => expand(&t, ""),
    }
}

/// 版本那行；default 是原本要顯示的文字
pub fn subtitle(default: &str, mpv_ver: &str) -> String {
    match get().subtitle {
        None => default.to_string(),
        Some(t) => expand(&t, mpv_ver),
    }
}

/// 提示文字；default 是原本要顯示的文字
pub fn hint(default: &str) -> String {
    match get().hint {
        None => default.to_string(),
        Some(t) => expand(&t, "").replace("\\n", "\n"),
    }
}

/// 套用背景、文字顏色後的主題色（待機畫面用）
pub fn themed() -> theme::Colors {
    let mut th = theme::cur();
    let c = get();
    if let Some(b) = c.background {
        th.idle_bg = b;
    }
    if let Some(t) = c.text_color {
        th.idle_dim = t;
    }
    th
}

// ───────────── 寫入（選單用） ─────────────

/// 檔案裡某一項寫的原始內容（沒寫或檔案不存在＝空字串）；設定畫面顯示用
pub fn raw(key: &str) -> String {
    let text = current_text().unwrap_or_default();
    for line in text.lines() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = t.split_once('=') {
            if k.trim() == key {
                return v.trim().trim_matches('"').to_string();
            }
        }
    }
    String::new()
}

/// 檔案被我們自己改過：下次 get() 一定重新讀（連續寫入時檔案時間可能相同）
pub fn changed() {
    if let Ok(mut g) = CACHE.lock() {
        *g = None;
    }
}

/// 把檔案放進 portable_config 或程式資料夾時改存相對路徑（設定畫面的「瀏覽」用）
pub fn portable_path(p: &str) -> String {
    portable(p)
}

/// 選一張圖片（設定畫面用）
pub fn pick_image_file(owner: windows_sys::Win32::Foundation::HWND, title_key: &str) -> Option<String> {
    let owner = crate::skin::top_owner(owner);
    let filter = [&tr("ic.images") as &str, "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.tif;*.tiff"];
    crate::util::open_dialog(owner, &filter, &tr(title_key))
}

/// 修改一個設定值（檔案不存在就先寫出含說明的範本）
pub fn set(key: &str, val: &str) {
    let p = path();
    let text = set_in(&current_text().unwrap_or_else(|| TEMPLATE.to_string()), key, val);
    // 暫存中：只改記憶體裡的那一份
    let staged = PENDING.lock().ok().is_some_and(|mut g| {
        if g.is_some() {
            *g = Some(text.clone());
            true
        } else {
            false
        }
    });
    if !staged {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(&p, text);
    }
    changed();
}

/// 把 text（idle.ini 的內容）裡的 key 改成 val，沒有這一項就加在最後；註解和其他行照留
fn set_in(text: &str, key: &str, val: &str) -> String {
    let mut text = text.to_string();
    let mut found = false;
    let lines: Vec<String> = text
        .lines()
        .map(|l| {
            let t = l.trim_start();
            if !found && !t.starts_with(';') && t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
                found = true;
                format!("{key}={val}")
            } else {
                l.to_string()
            }
        })
        .collect();
    text = lines.join("\r\n");
    if !found {
        text.push_str(&format!("\r\n{key}={val}"));
    }
    text.push_str("\r\n");
    text
}

pub fn redraw() {
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
    }
    // 偏好設定開著「待機畫面」那一頁時，預覽也跟著重畫
    crate::prefs::idle_changed();
}

fn pick_image(title_key: &str) -> Option<String> {
    let filter = [&tr("ic.images") as &str, "*.png;*.jpg;*.jpeg;*.bmp;*.gif;*.ico;*.tif;*.tiff"];
    crate::util::open_dialog(crate::app::hmain(), &filter, &tr(title_key))
}

pub fn choose_logo() {
    if let Some(p) = pick_image("ic.pick_logo") {
        set("logo", &portable(&p));
        redraw();
    }
}

pub fn toggle_hide_logo() {
    set("logo", if get().logo.as_deref() == Some("") { "" } else { "none" });
    redraw();
}

pub fn edit_title() {
    let cur = match get().title {
        None => String::new(),
        Some(t) if t.is_empty() => String::new(),
        Some(t) => t,
    };
    crate::more::input_box(&tr("ic.title_t"), &tr("ic.title_p"), &cur, |v| {
        set("title", v.trim());
        redraw();
    });
}

pub fn toggle_hide_title() {
    set("title", if get().title.as_deref() == Some("") { "" } else { "none" });
    redraw();
}

pub fn toggle_hide_sub() {
    set("subtitle", if get().subtitle.as_deref() == Some("") { "" } else { "none" });
    redraw();
}

pub fn toggle_hide_hint() {
    set("hint", if get().hint.as_deref() == Some("") { "" } else { "none" });
    redraw();
}

/// 「背景圖片」現在寫在 idle.ini 的哪一項：有看板娘的磨砂主題（琥珀娘主題、或自訂主題寫了 mascot=yes）用它自己的那一格。
/// 主題自己有沒有配背景都一樣：沒配的話留空就是光暈，不會把別的主題選的圖（例如海邊貓）拿來墊在她身後
pub fn bg_key() -> String {
    let th = theme::cur();
    bg_key_of(th.mascot && th.glass, theme::own_bg_stem().as_deref())
}

/// 自訂主題那一格在 idle.ini 裡的鍵名開頭
const THEME_BG: &str = "background_image@";

/// 背景圖記在哪一格：琥珀娘主題一格、自己帶背景圖的自訂主題每個一格、其餘共用一格
fn bg_key_of(mascot_glass: bool, own: Option<&str>) -> String {
    match own {
        Some(stem) if !mascot_glass => format!("{THEME_BG}{stem}"),
        _ => bg_key_for(mascot_glass).to_string(),
    }
}

fn bg_key_for(mascot_glass: bool) -> &'static str {
    if mascot_glass {
        "mascot_background_image"
    } else {
        "background_image"
    }
}

/// 使用者替現在這個主題選的背景圖（沒選＝None，由主題決定）
pub fn background() -> Option<String> {
    let c = get();
    match bg_key().as_str() {
        "background_image" => c.background_image,
        "mascot_background_image" => c.mascot_background_image,
        k => {
            let stem = k.strip_prefix(THEME_BG).unwrap_or(k);
            theme_bg_for(&c.theme_backgrounds, stem)
        }
    }
}

/// 這個主題（代號 stem）自己選的背景圖。主題檔從 themes 搬進自己的資料夾後代號變成「資料夾/檔名」：
/// 新代號沒記錄時，沿用搬家前用檔名記的那一格
fn theme_bg_for(slots: &[(String, String)], stem: &str) -> Option<String> {
    let find = |k: &str| slots.iter().find(|(s, _)| s == k).map(|(_, p)| p.clone());
    find(stem).or_else(|| stem.rsplit_once('/').and_then(|(_, f)| find(f)))
}

pub fn choose_background() {
    if let Some(p) = pick_image("ic.pick_bg") {
        set(&bg_key(), &portable(&p));
        redraw();
    }
}

/// 背景圖片資料夾：附的圖和使用者自己放的都在這裡，會列在「背景圖片」選單
pub fn bg_dir() -> PathBuf {
    config_dir().join("backgrounds")
}

/// 資料夾裡的圖片（顯示名稱, 路徑）；附的圖排前面
pub fn bg_list() -> Vec<(String, String)> {
    let mut v: Vec<(usize, String, String)> = std::fs::read_dir(bg_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "bmp") {
                return None;
            }
            let file = p.file_name()?.to_string_lossy().into_owned();
            let own = crate::update::BUNDLED_BG.iter().position(|b| b.eq_ignore_ascii_case(&file));
            let name = own.map_or_else(|| p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), |i| tr(&format!("ic.bg_{i}")));
            Some((own.unwrap_or(usize::MAX), name, p.to_string_lossy().into_owned()))
        })
        .collect();
    v.sort();
    v.truncate(BG_MAX);
    v.into_iter().map(|(_, n, p)| (n, p)).collect()
}

pub const BG_MAX: usize = 40;

pub fn use_background(i: usize) {
    if let Some((_, p)) = bg_list().get(i) {
        set(&bg_key(), &portable(p));
        redraw();
    }
}

pub fn clear_background() {
    set(&bg_key(), "");
    redraw();
}

/// 全部恢復預設（保留檔案，值清空）
pub fn reset() {
    let staged = PENDING.lock().ok().is_some_and(|mut g| {
        if g.is_some() {
            *g = Some(TEMPLATE.to_string());
            true
        } else {
            false
        }
    });
    if !staged {
        let _ = std::fs::write(path(), TEMPLATE);
    }
    changed();
    redraw();
}

/// 直接編輯 idle.ini（用內建的文字編輯器，存檔立即生效）
pub fn edit_file() {
    let p = path();
    if !p.exists() {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(&p, TEMPLATE);
    }
    crate::textedit::open(&p, crate::textedit::Kind::Idle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recent_list_is_shown_unless_idle_ini_turns_it_off() {
        // 沒寫、留空、恢復預設後的範本：都照常顯示
        assert!(parse("").recent);
        assert!(parse("recent=\r\n").recent);
        assert!(parse(TEMPLATE).recent);
        // 寫 none（大小寫、引號都可以）才不顯示
        assert!(!parse("recent=none").recent);
        assert!(!parse("title=abc\r\nrecent = \"None\"\r\n").recent);
        // 設定畫面關掉再打開：寫回空白，又顯示了
        assert!(parse(&set_in(&set_in(TEMPLATE, "recent", "none"), "recent", "")).recent);
        assert!(!parse(&set_in(TEMPLATE, "recent", "none")).recent);
    }

    #[test]
    fn mascot_theme_has_its_own_background_slot() {
        // 有看板娘的磨砂主題用它自己的那一項，其他主題都是共用的那一項
        assert_eq!(bg_key_for(true), "mascot_background_image");
        assert_eq!(bg_key_for(false), "background_image");
        // 自己帶背景圖的自訂主題：每個主題一格；琥珀娘版型仍用琥珀娘那一格
        assert_eq!(bg_key_of(false, Some("nekomimi")), "background_image@nekomimi");
        // 主題搬進自己的資料夾後：新代號優先，沒有就沿用以前用檔名記的
        let slots = vec![("nekomimi".to_string(), "old.jpg".to_string()), ("kitsune/kitsune".to_string(), "new.jpg".to_string()), ("kitsune".to_string(), "old2.jpg".to_string())];
        assert_eq!(theme_bg_for(&slots, "nekomimi/nekomimi").as_deref(), Some("old.jpg"));
        assert_eq!(theme_bg_for(&slots, "kitsune/kitsune").as_deref(), Some("new.jpg"));
        assert_eq!(theme_bg_for(&slots, "usagi/usagi"), None);
        assert_eq!(bg_key_of(false, None), "background_image");
        assert_eq!(bg_key_of(true, Some("x")), "mascot_background_image");
        let c = parse("background_image=a.jpg\r\nbackground_image@nekomimi_light=D:\\pic\\b.png\r\nbackground_image@empty=\r\n");
        assert_eq!(c.theme_backgrounds, vec![("nekomimi_light".to_string(), "D:\\pic\\b.png".to_string())]);
    }

    #[test]
    fn the_two_background_slots_do_not_touch_each_other() {
        // 舊的 idle.ini 沒有新的那一項：加在最後，原本的值不動
        let old = "background_image=backgrounds\\seaside-cat-night.jpg\r\nbackground_dim=30\r\n";
        let t = set_in(old, "mascot_background_image", "D:\\pic\\a.png");
        assert!(t.contains("background_image=backgrounds\\seaside-cat-night.jpg\r\n"), "{t}");
        assert!(t.contains("\r\nmascot_background_image=D:\\pic\\a.png\r\n"), "{t}");
        // 改共用的那一項，不會動到琥珀娘主題的那一項（鍵名有包含關係，要整個鍵比對）
        let t2 = set_in(&t, "background_image", "");
        assert!(t2.starts_with("background_image=\r\n"), "{t2}");
        assert!(t2.contains("\r\nmascot_background_image=D:\\pic\\a.png\r\n"), "{t2}");
        let c = parse(&t2);
        assert_eq!(c.background_image, None);
        assert_eq!(c.mascot_background_image.as_deref(), Some("D:\\pic\\a.png"));
        // 範本裡兩項都有，而且都是空的
        let d = parse(TEMPLATE);
        assert!(TEMPLATE.contains("\r\nmascot_background_image=\r\n"));
        assert_eq!((d.background_image, d.mascot_background_image), (None, None));
    }
}
