//! 多國語言：介面字串＋mpv 選項說明。
//!
//! 內建 res/lang/*.ini；exe 旁的 lang\*.ini 會覆蓋同語言的同名項目，
//! 或新增一個語言（檔名即語言代碼，例如 lang\ko.ini）。
//!
//! 檔案格式：
//!   [info] name=顯示名稱
//!   [ui]   鍵=文字（{0} {1} 為參數，\n 為換行）
//!   [mpv 選項名稱] 名稱=…　說明=…　值.<值>=…

use crate::util::exe_dir;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

const BUILTIN: &[(&str, &str)] = &[
    ("zh-TW", include_str!("../res/lang/zh-TW.ini")),
    ("zh-CN", include_str!("../res/lang/zh-CN.ini")),
    ("en", include_str!("../res/lang/en.ini")),
    ("ja", include_str!("../res/lang/ja.ini")),
];

/// 找不到字串時的後備語言
const BASE: &str = "zh-TW";

#[derive(Default, Clone)]
pub struct OptText {
    pub name: String,
    pub desc: String,
    pub vals: Vec<(String, String)>,
}

impl OptText {
    pub fn val(&self, v: &str) -> Option<&str> {
        self.vals.iter().find(|(k, _)| k == v).map(|(_, t)| t.as_str())
    }
}

#[derive(Default)]
pub struct Lang {
    pub code: String,
    pub name: String,
    ui: HashMap<String, String>,
    opts: HashMap<String, OptText>,
}

fn parse(text: &str, l: &mut Lang) {
    let mut sec = String::new();
    for line in text.lines() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some(s) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            sec = s.trim().to_string();
            if sec != "ui" && sec != "info" {
                // 同名選項整段取代
                l.opts.insert(sec.clone(), OptText::default());
            }
            continue;
        }
        let Some(i) = t.find('=') else { continue };
        let k = t[..i].trim();
        let v = t[i + 1..].trim().replace("\\n", "\n");
        match sec.as_str() {
            "" => {}
            "info" => {
                if k == "name" {
                    l.name = v;
                }
            }
            "ui" => {
                l.ui.insert(k.to_string(), v);
            }
            _ => {
                let e = l.opts.entry(sec.clone()).or_default();
                match k {
                    "名稱" | "name" => e.name = v,
                    "說明" | "desc" => e.desc = v,
                    _ => {
                        if let Some(val) = k.strip_prefix("值.").or_else(|| k.strip_prefix("val.")) {
                            e.vals.push((val.to_string(), v));
                        }
                    }
                }
            }
        }
    }
}

fn ext_dir() -> std::path::PathBuf {
    exe_dir().join("lang")
}

fn load(code: &str) -> Lang {
    let mut l = Lang { code: code.to_string(), name: code.to_string(), ..Default::default() };
    if let Some((_, t)) = BUILTIN.iter().find(|(c, _)| *c == code) {
        parse(t, &mut l);
    }
    if let Ok(t) = std::fs::read_to_string(ext_dir().join(format!("{code}.ini"))) {
        parse(&t, &mut l);
    }
    l
}

/// 可選語言（代碼, 顯示名稱）
pub fn available() -> Vec<(String, String)> {
    let mut codes: Vec<String> = BUILTIN.iter().map(|(c, _)| c.to_string()).collect();
    if let Ok(rd) = std::fs::read_dir(ext_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ini")) {
                if let Some(s) = p.file_stem() {
                    let c = s.to_string_lossy().into_owned();
                    if !codes.contains(&c) {
                        codes.push(c);
                    }
                }
            }
        }
    }
    codes
        .into_iter()
        .map(|c| {
            let l = load(&c);
            (c, l.name)
        })
        .collect()
}

static CUR: RwLock<Option<Arc<Lang>>> = RwLock::new(None);
static FALLBACK: RwLock<Option<Arc<Lang>>> = RwLock::new(None);

/// 依 Windows 介面語言推測預設語言
pub fn system_default() -> String {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    match id {
        0x0404 | 0x0C04 | 0x1404 => "zh-TW".into(),
        0x0804 | 0x1004 => "zh-CN".into(),
        _ if id & 0x3ff == 0x11 => "ja".into(),
        _ if id & 0x3ff == 0x04 => "zh-TW".into(),
        _ => "en".into(),
    }
}

pub fn set(code: &str) {
    let code = if code.is_empty() { system_default() } else { code.to_string() };
    // 介面字型跟著語言走
    crate::util::set_ui_lang(&code);
    let l = Arc::new(load(&code));
    if let Ok(mut g) = CUR.write() {
        *g = Some(l);
    }
    if let Ok(mut g) = FALLBACK.write() {
        if g.is_none() {
            *g = Some(Arc::new(load(BASE)));
        }
    }
}

thread_local! {
    /// 暫時改用另一種語言（功能搜尋取得指令的英文名稱用）
    static OVERRIDE: std::cell::RefCell<Option<Arc<Lang>>> = const { std::cell::RefCell::new(None) };
}

/// 在 f 執行期間，tr() 改用指定語言
pub fn with_lang<R>(code: &str, f: impl FnOnce() -> R) -> R {
    OVERRIDE.with(|o| *o.borrow_mut() = Some(Arc::new(load(code))));
    let r = f();
    OVERRIDE.with(|o| *o.borrow_mut() = None);
    r
}

fn cur() -> Arc<Lang> {
    if let Some(l) = OVERRIDE.with(|o| o.borrow().clone()) {
        return l;
    }
    if let Some(l) = CUR.read().ok().and_then(|g| g.clone()) {
        return l;
    }
    set("");
    CUR.read().ok().and_then(|g| g.clone()).unwrap_or_default()
}

pub fn code() -> String {
    cur().code.clone()
}

/// 取得介面字串
pub fn tr(key: &str) -> String {
    let l = cur();
    if let Some(s) = l.ui.get(key) {
        return s.clone();
    }
    if let Some(s) = FALLBACK.read().ok().and_then(|g| g.as_ref().and_then(|f| f.ui.get(key).cloned())) {
        return s;
    }
    key.to_string()
}

/// 取得介面字串並代入參數 {0} {1}…
pub fn trf(key: &str, args: &[&str]) -> String {
    let mut s = tr(key);
    for (i, a) in args.iter().enumerate() {
        s = s.replace(&format!("{{{i}}}"), a);
    }
    s
}

/// 目前語言的 mpv 選項說明（沒有就回傳 None，不使用後備語言）
pub fn opt(name: &str) -> Option<OptText> {
    cur().opts.get(name).cloned()
}

pub fn opt_count() -> usize {
    cur().opts.len()
}
