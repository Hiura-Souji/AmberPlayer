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
    pub background_dim: i32,
}

pub fn path() -> PathBuf {
    config_dir().join("idle.ini")
}

static CACHE: Mutex<Option<(Option<std::time::SystemTime>, IdleCfg)>> = Mutex::new(None);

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
; 背景圖片變暗（0～90 %），讓文字比較清楚\r\n\
background_dim=30\r\n";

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
    let mut c = IdleCfg { logo_scale: 100, title_size: 100, background_dim: 30, ..Default::default() };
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
            "background_dim" => c.background_dim = v.parse().unwrap_or(30).clamp(0, 90),
            _ => {}
        }
    }
    c
}

/// 目前設定（檔案改過才重新讀）
pub fn get() -> IdleCfg {
    let p = path();
    let mt = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
    if let Ok(g) = CACHE.lock() {
        if let Some((t, c)) = g.as_ref() {
            if *t == mt {
                return c.clone();
            }
        }
    }
    let c = parse(&std::fs::read_to_string(&p).unwrap_or_default());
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

/// 修改一個設定值（檔案不存在就先寫出含說明的範本）
pub fn set(key: &str, val: &str) {
    let p = path();
    let mut text = std::fs::read_to_string(&p).unwrap_or_else(|_| TEMPLATE.to_string());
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
    let _ = std::fs::create_dir_all(config_dir());
    let _ = std::fs::write(&p, text);
}

pub fn redraw() {
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(crate::app::hvideo(), std::ptr::null(), 0);
    }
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

pub fn choose_background() {
    if let Some(p) = pick_image("ic.pick_bg") {
        set("background_image", &portable(&p));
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
        set("background_image", &portable(p));
        redraw();
    }
}

pub fn clear_background() {
    set("background_image", "");
    redraw();
}

/// 全部恢復預設（保留檔案，值清空）
pub fn reset() {
    let _ = std::fs::write(path(), TEMPLATE);
    redraw();
}

/// 用記事本開啟進階設定
pub fn edit_file() {
    let p = path();
    if !p.exists() {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(&p, TEMPLATE);
    }
    shell_open("notepad.exe", Some(&format!("\"{}\"", p.display())));
}
