//! 線上字幕（射手網 assrt.net、OpenSubtitles.com）與雙語字幕（主＋副字幕上下排列）。
//! 兩個來源都要使用者自己申請的 Token／API Key（在偏好設定「雙語／線上字幕」頁填寫）。

use crate::app::{hmain, mpv};
use crate::appcfg;
use crate::json::{self, Json};
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const OS_UA: &str = "User-Agent: AmberPlayer v1.0";
const SUB_EXTS: &[&str] = &["ass", "ssa", "srt", "sub", "vtt", "sup", "ytt", "srv3"];

// ───────────── 雙語字幕 ─────────────

/// 主、副字幕的位置（偏好設定或啟動時呼叫）
pub fn apply_layout() {
    let m = mpv();
    match appcfg::get().sub2_layout.as_str() {
        // 副字幕在主字幕上方，兩行都在畫面下方
        "stack" => {
            let _ = m.set_prop("sub-pos", "100");
            let _ = m.set_prop("secondary-sub-pos", "88");
        }
        // 主字幕在上、副字幕在最下方
        "stack2" => {
            let _ = m.set_prop("sub-pos", "88");
            let _ = m.set_prop("secondary-sub-pos", "100");
        }
        // mpv 預設：副字幕在畫面最上方
        _ => {
            let _ = m.set_prop("secondary-sub-pos", "0");
        }
    }
}

fn langs_of(list: &str) -> Vec<String> {
    list.split([',', ' ', ';']).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect()
}

/// 檔案載入後：依「第二字幕語言」自動選副字幕
pub fn auto_secondary() {
    let c = appcfg::get();
    if !c.sub2_auto {
        return;
    }
    let want = langs_of(&c.sub2_lang);
    if want.is_empty() {
        return;
    }
    let m = mpv();
    let sid = m.get_i64("sid").unwrap_or(0);
    let tracks = m.get_node("track-list").unwrap_or_default();
    for w in &want {
        for t in tracks.as_array() {
            if t.get("type").and_then(|n| n.as_str()) != Some("sub") {
                continue;
            }
            let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
            if id == sid {
                continue;
            }
            let lang = t.get("lang").and_then(|n| n.as_str()).unwrap_or("").to_ascii_lowercase();
            let file = t.get("external-filename").and_then(|n| n.as_str()).unwrap_or("").to_ascii_lowercase();
            let title = t.get("title").and_then(|n| n.as_str()).unwrap_or("").to_ascii_lowercase();
            let hit = lang == *w || file.contains(&format!(".{w}.")) || (w.chars().count() > 2 && title.contains(w.as_str()));
            if hit {
                let _ = m.set_prop("secondary-sid", &id.to_string());
                return;
            }
        }
    }
}

// ───────────── 搜尋結果 ─────────────

#[derive(Clone)]
struct Hit {
    src: u8, // 0＝射手網 1＝OpenSubtitles
    id: String,
    name: String,
    lang: String,
    info: String,
}

fn assrt_token() -> Result<String, String> {
    let t = appcfg::get().assrt_token.trim().to_string();
    if t.is_empty() {
        Err(tr("subdl.need_assrt"))
    } else {
        Ok(t)
    }
}

fn os_key() -> Result<String, String> {
    let t = appcfg::get().opensub_key.trim().to_string();
    if t.is_empty() {
        Err(tr("subdl.need_os"))
    } else {
        Ok(t)
    }
}

fn get_json(url: &str, headers: &[String]) -> Result<Json, String> {
    let mut jar = crate::http::Jar::default();
    let r = crate::http::request("GET", url, headers, None, &mut jar)?;
    let j = json::parse(&r.body).ok_or_else(|| format!("HTTP {}：{}", r.status, r.body.chars().take(120).collect::<String>()))?;
    // 射手網的錯誤也會用 4xx 回應，交給 assrt_check 顯示中文原因
    if r.status >= 400 && matches!(j.get("status"), Json::Num(_)) {
        return Ok(j);
    }
    if r.status >= 400 {
        let msg = j.get("message").str();
        return Err(format!("HTTP {} {msg}", r.status));
    }
    Ok(j)
}

fn assrt_check(j: &Json) -> Result<(), String> {
    let st = j.get("status").num() as i64;
    match st {
        0 => Ok(()),
        20001 => Err(tr("subdl.bad_token")),
        30900 => Err(tr("subdl.rate")),
        _ => Err(format!("assrt {st} {}", j.get("errmsg").str())),
    }
}

fn search(src: u8, q: &str, is_file: bool) -> Result<Vec<Hit>, String> {
    let qe = crate::http::url_encode(q);
    if src == 0 {
        let tok = assrt_token()?;
        let url = format!("https://api.assrt.net/v1/sub/search?token={tok}&q={qe}&cnt=15{}", if is_file { "&is_file=1" } else { "" });
        let j = get_json(&url, &[])?;
        assrt_check(&j)?;
        Ok(j.path("sub/subs")
            .arr()
            .iter()
            .map(|s| {
                let name = [s.get("native_name").str(), s.get("videoname").str()].into_iter().find(|x| !x.is_empty()).unwrap_or_default();
                Hit {
                    src,
                    id: s.get("id").str(),
                    name,
                    lang: s.path("lang/desc").str(),
                    info: format!("{} {}", s.get("subtype").str(), s.get("upload_time").str().chars().take(10).collect::<String>()),
                }
            })
            .collect())
    } else {
        let key = os_key()?;
        // OpenSubtitles 要求參數照字母排序、值小寫，否則會先轉址
        let mut ls = langs_of(&appcfg::get().subdl_langs);
        ls.sort();
        let langs = crate::http::url_encode(&ls.join(","));
        let qe = crate::http::url_encode(&q.to_lowercase());
        let url = format!("https://api.opensubtitles.com/api/v1/subtitles?languages={langs}&query={qe}");
        let j = get_json(&url, &[format!("Api-Key: {key}"), OS_UA.into(), "Accept: application/json".into()])?;
        Ok(j.get("data")
            .arr()
            .iter()
            .filter_map(|d| {
                let a = d.get("attributes");
                let file = a.get("files").arr().first()?;
                Some(Hit {
                    src,
                    id: file.get("file_id").str(),
                    name: [a.get("release").str(), file.get("file_name").str()].into_iter().find(|x| !x.is_empty()).unwrap_or_default(),
                    lang: a.get("language").str(),
                    info: trf("subdl.downloads", &[&a.get("download_count").str()]),
                })
            })
            .collect())
    }
}

// ───────────── 下載 ─────────────

fn ext_of(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// 從檔名取集數（E05、第5話、- 05、[05]）
pub(crate) fn ep_num(name: &str) -> Option<u32> {
    let n = name.to_ascii_lowercase();
    let b = n.as_bytes();
    let digits_at = |i: usize| -> Option<(u32, usize)> {
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        (j > i && j - i <= 3).then(|| (n[i..j].parse().unwrap_or(0), j))
    };
    for i in 0..b.len() {
        let prev_ok = i == 0 || !b[i - 1].is_ascii_alphabetic();
        if b[i] == b'e' && prev_ok || (b[i] == b'e' && i > 0 && b[i - 1].is_ascii_digit()) {
            if let Some((v, _)) = digits_at(i + 1) {
                return Some(v);
            }
        }
    }
    for pat in ["第", " - ", "[", "ep", "#"] {
        let mut start = 0;
        while let Some(p) = n[start..].find(pat) {
            let i = start + p + pat.len();
            let i = if pat == " - " || pat == "ep" { n[i..].find(|c: char| c != ' ').map(|x| i + x).unwrap_or(i) } else { i };
            if let Some((v, j)) = digits_at(i) {
                let next = n[j..].chars().next();
                if pat != "[" || next == Some(']') {
                    return Some(v);
                }
            }
            start = i;
        }
    }
    None
}

/// 挑最符合目前影片的字幕檔（集數相同、繁體優先）
fn pick_best(files: &[(String, String)]) -> Option<(String, String)> {
    let cur = mpv().get_str("filename").unwrap_or_default();
    let ep = ep_num(&cur);
    let score = |name: &str| {
        let n = name.to_lowercase();
        let mut s = 0;
        if ep.is_some() && ep_num(name) == ep {
            s += 100;
        }
        if ["繁", "cht", ".tc.", "big5", "zh-tw", "zh-hant"].iter().any(|k| n.contains(k)) {
            s += 10;
        }
        if ext_of(name) == "ass" {
            s += 2;
        }
        s
    };
    files.iter().max_by_key(|(n, _)| score(n)).cloned()
}

/// 語言標記（存檔名用，mpv 會依此判斷語言）
fn lang_tag(name: &str, lang: &str) -> String {
    let n = format!("{} {}", name.to_lowercase(), lang.to_lowercase());
    if ["繁", "cht", ".tc.", "big5", "zh-tw", "zh-hant", "traditional"].iter().any(|k| n.contains(k)) {
        "tc".into()
    } else if ["简", "chs", ".sc.", "gb", "zh-cn", "zh-hans", "simplified"].iter().any(|k| n.contains(k)) {
        "sc".into()
    } else if ["日", "jpn", ".jp.", ".ja.", "japanese"].iter().any(|k| n.contains(k)) || lang == "ja" {
        "ja".into()
    } else if lang.len() == 2 {
        lang.to_string()
    } else {
        "online".into()
    }
}

/// 存放位置：本機影片旁邊（之後自動載入），不行就放暫存資料夾
fn save_path(tag: &str, ext: &str) -> PathBuf {
    let path = mpv().get_str("path").unwrap_or_default();
    let p = Path::new(&path);
    let local = !path.contains("://") && p.is_file();
    let stem = if local { p.file_stem().map(|s| s.to_string_lossy().to_string()) } else { None };
    let dir = if local { p.parent().map(|d| d.to_path_buf()) } else { None };
    let name = format!("{}.{tag}.{ext}", stem.clone().unwrap_or_else(|| "amber-online".into()));
    if let Some(d) = dir {
        let t = d.join(&name);
        if std::fs::write(&t, b"").is_ok() {
            return t;
        }
    }
    let d = std::env::temp_dir().join("amber-subs");
    let _ = std::fs::create_dir_all(&d);
    d.join(name)
}

/// 下載並回傳存好的檔案路徑
fn download(hit: &Hit) -> Result<PathBuf, String> {
    let (name, data) = if hit.src == 0 {
        let tok = assrt_token()?;
        let j = get_json(&format!("https://api.assrt.net/v1/sub/detail?token={tok}&id={}", hit.id), &[])?;
        assrt_check(&j)?;
        let s = j.path("sub/subs").arr().first().cloned().unwrap_or_default();
        // 壓縮檔裡每個字幕都有自己的下載網址
        let files: Vec<(String, String)> =
            s.get("filelist").arr().iter().map(|f| (f.get("f").str(), f.get("url").str())).filter(|(n, u)| !u.is_empty() && SUB_EXTS.contains(&ext_of(n).as_str())).collect();
        if let Some((n, u)) = pick_best(&files) {
            (n, crate::http::download(&u)?)
        } else {
            let fname = s.get("filename").str();
            let url = s.get("url").str();
            if url.is_empty() {
                return Err(tr("subdl.no_file"));
            }
            let data = crate::http::download(&url)?;
            if SUB_EXTS.contains(&ext_of(&fname).as_str()) {
                (fname, data)
            } else {
                extract_archive(&fname, &data)?
            }
        }
    } else {
        let key = os_key()?;
        let body = format!("{{\"file_id\":{}}}", hit.id);
        let mut jar = crate::http::Jar::default();
        let r = crate::http::request(
            "POST",
            "https://api.opensubtitles.com/api/v1/download",
            &[format!("Api-Key: {key}"), OS_UA.into(), "Content-Type: application/json".into(), "Accept: application/json".into()],
            Some(body.as_bytes()),
            &mut jar,
        )?;
        let j = json::parse(&r.body).unwrap_or_default();
        let link = j.get("link").str();
        if link.is_empty() {
            let msg = [j.get("message").str(), j.get("errors").arr().first().map(|e| e.str()).unwrap_or_default()].join(" ");
            return Err(format!("HTTP {} {}", r.status, msg.trim()));
        }
        let fname = j.get("file_name").str();
        (if fname.is_empty() { format!("{}.srt", hit.id) } else { fname }, crate::http::download(&link)?)
    };
    let ext = match ext_of(&name) {
        e if SUB_EXTS.contains(&e.as_str()) => e,
        _ => "srt".into(),
    };
    let path = save_path(&lang_tag(&name, &hit.lang), &ext);
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    Ok(path)
}

/// 壓縮檔（zip／rar／7z）：用 Windows 內建 tar 解開後挑最符合的字幕
fn extract_archive(fname: &str, data: &[u8]) -> Result<(String, Vec<u8>), String> {
    use std::os::windows::process::CommandExt;
    let tmp = std::env::temp_dir().join(format!("amber-subarc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let arc = tmp.join(if fname.is_empty() { "sub.zip" } else { fname });
    std::fs::write(&arc, data).map_err(|e| e.to_string())?;
    let out = tmp.join("x");
    let _ = std::fs::create_dir_all(&out);
    let _ = std::process::Command::new("tar").args(["-xf", &arc.to_string_lossy(), "-C", &out.to_string_lossy()]).creation_flags(0x0800_0000).output();
    let mut files = Vec::new();
    fn walk(d: &Path, out: &mut Vec<(String, String)>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if SUB_EXTS.contains(&ext_of(&p.to_string_lossy()).as_str()) {
                    out.push((p.file_name().unwrap_or_default().to_string_lossy().to_string(), p.to_string_lossy().to_string()));
                }
            }
        }
    }
    walk(&out, &mut files);
    let r = pick_best(&files).ok_or_else(|| tr("subdl.no_file")).and_then(|(n, p)| std::fs::read(&p).map(|d| (n, d)).map_err(|e| e.to_string()));
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// 載入字幕：secondary＝當成第二字幕
fn load(path: &Path, secondary: bool) {
    // ASS 用到的字型先從字型包準備好
    crate::subfonts::prepare(&[path.to_path_buf()]);
    let m = mpv();
    let p = path.to_string_lossy().to_string();
    if !secondary {
        m.cmd(&["sub-add", &p, "select"]);
        return;
    }
    m.cmd(&["sub-add", &p, "auto"]);
    let tracks = m.get_node("track-list").unwrap_or_default();
    let id = tracks
        .as_array()
        .iter()
        .filter(|t| t.get("external-filename").and_then(|n| n.as_str()).is_some_and(|f| f.eq_ignore_ascii_case(&p)))
        .filter_map(|t| t.get("id").and_then(|n| n.as_i64()))
        .next_back();
    if let Some(id) = id {
        let _ = m.set_prop("secondary-sid", &id.to_string());
    }
}

// ───────────── 視窗 ─────────────

const CLASS: &str = "AmberPlayerSubDl";
const WM_RESULT: u32 = WM_APP + 70;
const IDC_SRC: u32 = 100;
const IDC_Q: u32 = 101;
const IDC_SEARCH: u32 = 102;
const IDC_LIST: u32 = 103;
const IDC_STATUS: u32 = 104;
const IDC_MAIN: u32 = 105;
const IDC_SECOND: u32 = 106;
const IDC_PREFS: u32 = 107;

enum Msg {
    Found(u64, Result<Vec<Hit>, String>),
    Saved(Result<PathBuf, String>, bool),
}

struct S {
    src: HWND,
    q: HWND,
    list: HWND,
    status: HWND,
    font: HFONT,
    hits: Vec<Hit>,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_DL: AtomicIsize = AtomicIsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);

pub fn hwnd() -> HWND {
    HWND_DL.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn post(m: Msg) {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let raw = Box::into_raw(Box::new(m));
    unsafe {
        if PostMessageW(h, WM_RESULT, 0, raw as isize) == 0 {
            drop(Box::from_raw(raw));
        }
    }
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

/// 預設搜尋字：檔名去掉副檔名
fn default_query() -> String {
    let m = mpv();
    let f = m.get_str("filename/no-ext").or_else(|| m.get_str("media-title")).unwrap_or_default();
    f.trim().to_string()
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
        let mut rc = RECT { left: 0, top: 0, right: s(700), bottom: s(470) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("subdl.title")).as_ptr(),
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
        HWND_DL.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let src = put(create_ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 0, IDC_SRC, font), 16, 14, 170, 200);
        for k in ["subdl.src_assrt", "subdl.src_os"] {
            let t = w(&tr(k));
            SendMessageW(src, CB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let c = appcfg::get();
        // 有填哪個就預設用哪個（都有時用射手網）
        let sel = if c.assrt_token.trim().is_empty() && !c.opensub_key.trim().is_empty() { 1 } else { 0 };
        SendMessageW(src, CB_SETCURSEL, sel, 0);
        let q = put(create_ctrl(win, "EDIT", &default_query(), WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_Q, font), 196, 14, 380, 30);
        put(create_ctrl(win, "BUTTON", &tr("subdl.search"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_SEARCH, font), 584, 13, 100, 32);
        let list = put(
            create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS | LVS_SINGLESEL, WS_EX_CLIENTEDGE, IDC_LIST, font),
            16,
            56,
            668,
            320,
        );
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("subdl.col_name", 420), ("subdl.col_lang", 110), ("subdl.col_info", 120)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = s(*wd);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let status = put(create_ctrl(win, "STATIC", &tr("subdl.hint"), 0x80, 0, IDC_STATUS, font), 16, 384, 668, 22);
        put(create_ctrl(win, "BUTTON", &tr("subdl.load_main"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_MAIN, font), 16, 420, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr("subdl.load_second"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SECOND, font), 174, 420, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr("subdl.prefs"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_PREFS, font), 332, 420, 170, 34);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 584, 420, 100, 34);
        ST.with(|c| *c.borrow_mut() = Some(S { src, q, list, status, font, hits: Vec::new() }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
        windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(q);
    }
}

fn set_status(t: &str) {
    if let Some(h) = with(|s| s.status) {
        set_text(h, t);
    }
}

fn start_search() {
    let Some((src, q)) = with(|s| (unsafe { SendMessageW(s.src, CB_GETCURSEL, 0, 0) }.max(0) as u8, get_text(s.q))) else { return };
    let q = q.trim().to_string();
    if q.chars().count() < 2 {
        return;
    }
    let is_file = default_query() == q;
    let g = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    set_status(&tr("subdl.searching"));
    std::thread::spawn(move || {
        // 射手網用檔名找不到時，改用整理過的名稱再找一次
        let mut r = search(src, &q, is_file);
        if src == 0 && is_file && matches!(&r, Ok(v) if v.is_empty()) {
            let clean: String = q.replace(['.', '_'], " ").split(['[', '(']).next().unwrap_or(&q).trim().to_string();
            if clean.chars().count() >= 3 && clean != q {
                r = search(src, &clean, false);
            }
        }
        post(Msg::Found(g, r));
    });
}

fn fill(hits: Vec<Hit>) {
    let Some(list) = with(|s| {
        s.hits = hits.clone();
        s.list
    }) else {
        return;
    };
    unsafe {
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        for (i, h) in hits.iter().enumerate() {
            let t = w(&h.name);
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.iItem = i as i32;
            it.pszText = t.as_ptr() as *mut u16;
            let r = SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize) as usize;
            for (col, text) in [(1, &h.lang), (2, &h.info)] {
                let k = w(text);
                let mut sub: LVITEMW = std::mem::zeroed();
                sub.iSubItem = col;
                sub.pszText = k.as_ptr() as *mut u16;
                SendMessageW(list, LVM_SETITEMTEXTW, r, &sub as *const _ as isize);
            }
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
    }
    set_status(&if hits.is_empty() { tr("subdl.none") } else { trf("subdl.found", &[&hits.len().to_string()]) });
}

fn start_download(secondary: bool) {
    let Some(hit) = with(|s| {
        let i = unsafe { SendMessageW(s.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) };
        usize::try_from(i).ok().and_then(|i| s.hits.get(i).cloned())
    })
    .flatten() else {
        set_status(&tr("subdl.pick"));
        return;
    };
    set_status(&tr("subdl.downloading"));
    std::thread::spawn(move || post(Msg::Saved(download(&hit), secondary)));
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_SEARCH | 1 => start_search(),
                IDC_MAIN => start_download(false),
                IDC_SECOND => start_download(true),
                IDC_PREFS => crate::prefs::open_named("pf.page.sub2"),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom as u32 == IDC_LIST && hdr.code == NM_DBLCLK {
                start_download(false);
            }
            0
        }
        WM_RESULT => {
            match *Box::from_raw(lp as *mut Msg) {
                Msg::Found(g, r) => {
                    if g == GEN.load(Ordering::Acquire) {
                        match r {
                            Ok(v) => fill(v),
                            Err(e) => set_status(&trf("subdl.fail", &[&e])),
                        }
                    }
                }
                Msg::Saved(r, secondary) => match r {
                    Ok(p) => {
                        load(&p, secondary);
                        set_status(&trf("subdl.loaded", &[&p.file_name().unwrap_or_default().to_string_lossy()]));
                        mpv().cmd(&["show-text", &trf("subdl.loaded", &[&p.file_name().unwrap_or_default().to_string_lossy()])]);
                    }
                    Err(e) => set_status(&trf("subdl.fail", &[&e])),
                },
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_DL.store(0, Ordering::Relaxed);
            GEN.fetch_add(1, Ordering::AcqRel);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(s.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
