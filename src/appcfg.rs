//! 琥珀影音自己的設定（portable_config\AmberPlayer.ini），與 mpv.conf 分開。

use crate::util::config_dir;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone)]
pub struct AppCfg {
    pub theme: String,
    pub playlist: bool,
    /// 以 96 DPI 為基準的寬度
    pub playlist_width: i32,
    /// 介面語言代碼，空白＝依 Windows 語言
    pub lang: String,
    /// 圖示風格（icons 資料夾下的子資料夾名稱）
    pub icon_style: String,
    /// 已註冊的副檔名（逗號分隔）
    pub assoc: String,
    /// 雙擊檔案時交給已開啟的播放器
    pub single_instance: bool,
    /// 外部 mpv 設定資料夾（空白＝使用琥珀影音自己的 portable_config）
    pub mpv_config: String,
    /// 顯示琥珀影音控制列（使用 uosc 等 OSC 腳本時可以關閉）
    pub show_bar: bool,
    /// 使用琥珀影音內建縮圖（取代 thumb_engine／thumbfast，不需要 mpv.exe）
    pub builtin_thumbs: bool,
    /// 開啟網址視窗上次選的畫質
    pub url_quality: i32,
    /// 等化器：on|g1,…,g10
    pub eq: String,
    /// 有外掛字幕／音軌時優先使用
    pub prefer_external_sub: bool,
    pub prefer_external_audio: bool,
    /// 上次的視窗位置：x,y,寬,高,是否最大化
    pub window: String,
    /// 控制列懸浮在影片上
    pub bar_float: bool,
    /// 代理伺服器（http://主機:埠），空白＝不使用
    pub proxy: String,
    /// 聲音加強：voice（人聲加強）、norm（音量平衡），逗號分隔
    pub audio_fx: String,
    /// 控制列顯示剩餘時間（點時間切換）
    pub time_remaining: bool,
    /// 雙語字幕：自動選第二字幕、第二字幕語言、排列（top／stack／stack2）
    pub sub2_auto: bool,
    pub sub2_lang: String,
    pub sub2_layout: String,
    /// 線上字幕：OpenSubtitles 搜尋語言、射手網 Token、OpenSubtitles API Key
    pub subdl_langs: String,
    pub assrt_token: String,
    pub opensub_key: String,
    /// 字型包資料夾（; 分隔）、是否自動載入字幕字型
    pub font_dirs: String,
    pub font_autoload: bool,
    /// 其他功能的設定（key=value，原樣保存）
    pub ext: Vec<(String, String)>,
}

impl Default for AppCfg {
    fn default() -> Self {
        AppCfg {
            theme: String::new(),
            playlist: false,
            playlist_width: 300,
            lang: String::new(),
            icon_style: "flat".into(),
            assoc: String::new(),
            single_instance: true,
            mpv_config: String::new(),
            show_bar: true,
            builtin_thumbs: true,
            url_quality: 0,
            eq: String::new(),
            prefer_external_sub: true,
            prefer_external_audio: true,
            window: String::new(),
            bar_float: false,
            proxy: String::new(),
            audio_fx: String::new(),
            time_remaining: false,
            sub2_auto: false,
            sub2_lang: "ja,jpn,jp".into(),
            sub2_layout: "stack".into(),
            subdl_langs: "zh-tw,zh-cn,ja,en".into(),
            assrt_token: String::new(),
            opensub_key: String::new(),
            font_dirs: String::new(),
            font_autoload: true,
            ext: Vec::new(),
        }
    }
}

static CFG: Mutex<Option<AppCfg>> = Mutex::new(None);

fn path() -> std::path::PathBuf {
    let p = config_dir().join("AmberPlayer.ini");
    // 改名前的設定檔（rsplayer.ini）第一次執行時改名沿用
    if !p.exists() {
        let old = config_dir().join("rsplayer.ini");
        if old.exists() {
            let _ = std::fs::rename(&old, &p);
        }
    }
    p
}

/// 第一次執行（啟動時還沒有任何設定檔）
static FIRST_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn is_first_run() -> bool {
    FIRST_RUN.load(std::sync::atomic::Ordering::Relaxed)
}

fn load() -> AppCfg {
    if !path().exists() {
        FIRST_RUN.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let mut c = AppCfg::default();
    if let Ok(t) = std::fs::read_to_string(path()) {
        for line in t.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "theme" => c.theme = v.to_string(),
                "playlist" => c.playlist = v == "yes",
                "playlist_width" => c.playlist_width = v.parse().unwrap_or(300).clamp(160, 1200),
                "lang" => c.lang = v.to_string(),
                "icon_style" => c.icon_style = v.to_string(),
                "assoc" => c.assoc = v.to_string(),
                "single_instance" => c.single_instance = v != "no",
                "mpv_config" => c.mpv_config = v.to_string(),
                "show_bar" => c.show_bar = v != "no",
                "builtin_thumbs" => c.builtin_thumbs = v != "no",
                "url_quality" => c.url_quality = v.parse().unwrap_or(0),
                "eq" => c.eq = v.to_string(),
                "prefer_external_sub" => c.prefer_external_sub = v != "no",
                "prefer_external_audio" => c.prefer_external_audio = v != "no",
                "window" => c.window = v.to_string(),
                "bar_float" => c.bar_float = v == "yes",
                "proxy" => c.proxy = v.to_string(),
                "audio_fx" => c.audio_fx = v.to_string(),
                "time_remaining" => c.time_remaining = v == "yes",
                "sub2_auto" => c.sub2_auto = v == "yes",
                "sub2_lang" => c.sub2_lang = v.to_string(),
                "sub2_layout" => c.sub2_layout = v.to_string(),
                "subdl_langs" => c.subdl_langs = v.to_string(),
                "assrt_token" => c.assrt_token = unseal(v),
                "opensub_key" => c.opensub_key = unseal(v),
                "font_dirs" => c.font_dirs = v.to_string(),
                "font_autoload" => c.font_autoload = v != "no",
                k if !k.is_empty() && !k.starts_with(';') => c.ext.push((k.to_string(), v.to_string())),
                _ => {}
            }
        }
    }
    c
}

/// 代理伺服器「主機:埠」（去掉 http://），沒有設定時回傳 None
pub fn proxy_hostport() -> Option<String> {
    let p = get().proxy.trim().to_string();
    if p.is_empty() {
        return None;
    }
    let p = p.strip_prefix("http://").or_else(|| p.strip_prefix("https://")).unwrap_or(&p).trim_end_matches('/').to_string();
    Some(p)
}

/// 給 mpv／yt-dlp 用的代理網址（http://主機:埠）
pub fn proxy_url() -> Option<String> {
    proxy_hostport().map(|h| format!("http://{h}"))
}

pub fn get() -> AppCfg {
    let mut g = CFG.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(load).clone()
}

/// 只改記憶體中的值（拖曳調整時使用），之後再呼叫 save()
pub fn update_mem(f: impl FnOnce(&mut AppCfg)) {
    let mut g = CFG.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(load));
}

/// 把目前的設定寫進設定檔。不等硬碟：交給背景執行緒寫（見 bgwrite），馬上回來。
/// 結束程式、啟動另一個自己之前要 flush()
pub fn save() {
    // 「取目前的設定」和「排進佇列」要一起做：兩條執行緒同時存的話，先取的舊內容不能排在後面
    static ORDER: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ORDER.lock().unwrap_or_else(|e| e.into_inner());
    let c = get();
    let s = format!(
        "; 琥珀影音介面設定（mpv 的設定在 mpv.conf）\r\nlang={}\r\ntheme={}\r\nplaylist={}\r\nplaylist_width={}\r\n\
         icon_style={}\r\nassoc={}\r\nsingle_instance={}\r\n\
         ; 外部 mpv 設定資料夾（例如 G:\\mpv\\portable_config），空白＝使用琥珀影音自己的設定\r\nmpv_config={}\r\nshow_bar={}\r\nbuiltin_thumbs={}\r\nurl_quality={}\r\neq={}\r\nprefer_external_sub={}\r\nprefer_external_audio={}\r\nwindow={}\r\nbar_float={}\r\nproxy={}\r\naudio_fx={}\r\ntime_remaining={}\r\nsub2_auto={}\r\nsub2_lang={}\r\nsub2_layout={}\r\nsubdl_langs={}\r\nassrt_token={}\r\nopensub_key={}\r\nfont_dirs={}\r\nfont_autoload={}\r\n",
        c.lang,
        c.theme,
        if c.playlist { "yes" } else { "no" },
        c.playlist_width,
        c.icon_style,
        c.assoc,
        if c.single_instance { "yes" } else { "no" },
        c.mpv_config,
        if c.show_bar { "yes" } else { "no" },
        if c.builtin_thumbs { "yes" } else { "no" },
        c.url_quality,
        c.eq,
        if c.prefer_external_sub { "yes" } else { "no" },
        if c.prefer_external_audio { "yes" } else { "no" },
        c.window,
        if c.bar_float { "yes" } else { "no" },
        c.proxy,
        c.audio_fx,
        if c.time_remaining { "yes" } else { "no" },
        if c.sub2_auto { "yes" } else { "no" },
        c.sub2_lang,
        c.sub2_layout,
        c.subdl_langs,
        seal(&c.assrt_token),
        seal(&c.opensub_key),
        c.font_dirs,
        if c.font_autoload { "yes" } else { "no" }
    );
    let mut s = s;
    for (k, v) in &c.ext {
        s.push_str(&format!("{k}={v}\r\n"));
    }
    crate::bgwrite::queue(&path(), s.into_bytes(), save_failed);
}

/// 設定檔寫不進去（在背景執行緒上呼叫）
fn save_failed(e: &std::io::Error) {
    crate::util::diag_note(&format!("設定寫入失敗：{e}"));
    // 寫不進去（資料夾唯讀、磁碟滿等）：提示一次，避免使用者以為設定已保存；
    // 播放核心還沒準備好時不算提示過，下次再提示
    if let Some(m) = crate::app::try_mpv() {
        if !SAVE_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            m.cmd(&["show-text", &crate::lang::tr("app.save_fail"), "5000"]);
        }
    }
}

/// 等設定檔（和其他排著的背景寫檔）確實寫進硬碟
pub fn flush() {
    crate::bgwrite::flush();
}

static SAVE_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 讀其他功能的設定
pub fn ext(key: &str, default: &str) -> String {
    get().ext.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()).unwrap_or_else(|| default.to_string())
}

pub fn ext_on(key: &str, default: bool) -> bool {
    ext(key, if default { "yes" } else { "no" }) == "yes"
}

/// 只改記憶體（結束時隨視窗位置一起存檔）
pub fn set_ext_mem(key: &str, val: &str) {
    update_mem(|c| match c.ext.iter_mut().find(|(k, _)| k == key) {
        Some(e) => e.1 = val.to_string(),
        None => c.ext.push((key.to_string(), val.to_string())),
    });
}

/// 寫其他功能的設定（立即存檔）
pub fn set_ext(key: &str, val: &str) {
    update(|c| match c.ext.iter_mut().find(|(k, _)| k == key) {
        Some(e) => e.1 = val.to_string(),
        None => c.ext.push((key.to_string(), val.to_string())),
    });
}

pub fn update(f: impl FnOnce(&mut AppCfg)) {
    update_mem(f);
    save();
}

/// 實際使用的 mpv 設定資料夾
pub fn mpv_config_dir() -> PathBuf {
    let c = get().mpv_config;
    if !c.trim().is_empty() {
        let p = PathBuf::from(c.trim());
        if p.is_dir() {
            return p;
        }
    }
    config_dir()
}

/// 是否使用外部（例如 mpv.exe 的）設定資料夾
pub fn is_external() -> bool {
    mpv_config_dir() != config_dir()
}

/// 使用者選的資料夾 → 設定資料夾：可以選 mpv 主資料夾或 portable_config 本身
pub fn resolve_config_folder(dir: &std::path::Path) -> Option<PathBuf> {
    let pc = dir.join("portable_config");
    if pc.join("mpv.conf").exists() || pc.is_dir() {
        return Some(pc);
    }
    if dir.join("mpv.conf").exists() {
        return Some(dir.to_path_buf());
    }
    None
}

/// Token／API Key 用 Windows DPAPI 加密後才寫進 AmberPlayer.ini（只有同一個 Windows 帳號能解開）
fn seal(v: &str) -> String {
    if v.is_empty() {
        return String::new();
    }
    match crate::secure::protect(v.as_bytes()) {
        Some(b) => format!("dpapi:{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
        None => v.to_string(),
    }
}

fn unseal(v: &str) -> String {
    let Some(hex) = v.strip_prefix("dpapi:") else { return v.to_string() };
    let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()).collect();
    crate::secure::unprotect(&bytes).map(|d| String::from_utf8_lossy(&d).to_string()).unwrap_or_default()
}
