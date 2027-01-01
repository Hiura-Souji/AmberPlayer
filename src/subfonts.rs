//! 字幕字型：
//! - 自動載入（類似 SubtitleFontHelper）：開片前分析外掛 ASS 用到的字型，從字型包找出系統沒有安裝的，
//!   連結到暫存字型資料夾並設成 mpv 的 sub-fonts-dir，libass 就能用，不必安裝字型。
//! - 字型檢查（類似 ListAssFonts）：列出字幕用到的字型、是否已安裝／在字型包／缺少、缺字數，可匯出字型檔。

use crate::app::{hmain, mpv};
use crate::asstools;
use crate::fontidx::{self, Face};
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

// ───────────── 自動載入 ─────────────

/// 啟動時 mpv 的 sub-fonts-dir（換回來用）
/// 字幕字型的基礎資料夾（mpv 的 sub-fonts-dir 平常的值）：啟動時讀一次；「只載入用得到的字型」會換成它整理好的資料夾
static ORIG_DIR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn orig_str() -> String {
    let mut g = ORIG_DIR.lock().unwrap_or_else(|e| e.into_inner());
    g.get_or_insert_with(|| mpv().get_str("options/sub-fonts-dir").unwrap_or_default()).clone()
}

fn orig_dir() -> PathBuf {
    let s = orig_str();
    if s.is_empty() {
        crate::appcfg::mpv_config_dir().join("fonts")
    } else {
        crate::conf::expand_path(&s)
    }
}

/// 換基礎資料夾（空字串＝mpv 預設的 fonts 資料夾）。現在這部片如果正用著暫存字型資料夾，照新的基礎重新準備一次
pub fn set_base_dir(dir: &str) {
    let m = mpv();
    let sd = session_dir();
    let in_session = m.get_str("options/sub-fonts-dir").is_some_and(|d| Path::new(&d) == sd);
    *ORIG_DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.to_string());
    if in_session {
        prepare(&[]);
    } else {
        let _ = m.set_prop("options/sub-fonts-dir", dir);
    }
}

fn session_dir() -> PathBuf {
    // 一律放 _cache（以前 _cache 不存在時會另外建一個 cache 資料夾）
    crate::appcfg::mpv_config_dir().join("_cache").join("rsfonts")
}

/// 播放清單中目前檔案的外掛 ASS 字幕
fn current_ass_files() -> Vec<PathBuf> {
    let tracks = mpv().get_node("track-list").unwrap_or_default();
    tracks
        .as_array()
        .iter()
        .filter(|t| t.get("type").and_then(|n| n.as_str()) == Some("sub"))
        .filter_map(|t| t.get("external-filename").and_then(|n| n.as_str()).map(PathBuf::from))
        .filter(|p| p.extension().is_some_and(|e| matches!(e.to_string_lossy().to_ascii_lowercase().as_str(), "ass" | "ssa")) && p.is_file())
        .collect()
}

fn link_or_copy(src: &Path, dst: &Path) {
    if std::fs::hard_link(src, dst).is_err() {
        let _ = std::fs::copy(src, dst);
    }
}

/// 準備字型（on_preloaded 與下載線上字幕後呼叫）；extra＝還沒載入的字幕檔
pub fn prepare(extra: &[PathBuf]) {
    let c = crate::appcfg::get();
    if !c.font_autoload {
        return;
    }
    let mut files = current_ass_files();
    files.extend(extra.iter().cloned());
    let mut need: Vec<Face> = Vec::new();
    for f in &files {
        let Ok((text, _)) = asstools::read(f) else { continue };
        for name in asstools::fonts_used(&text).fonts.keys() {
            let faces = fontidx::lookup(name);
            // 系統已安裝就不用處理
            if faces.is_empty() || faces.iter().any(|x| x.system) {
                continue;
            }
            for x in faces {
                if !need.iter().any(|n| n.path == x.path) {
                    need.push(x);
                }
            }
        }
    }
    let m = mpv();
    let sd = session_dir();
    // 影片旁的 fonts／Fonts／字型 資料夾（取代 auto_sub_fonts_dir.lua）
    let local: Option<PathBuf> = m.get_str("path").filter(|p| !p.contains("://")).and_then(|p| {
        let parent = Path::new(&p).parent()?.to_path_buf();
        ["fonts", "Fonts", "字型", "字體"].iter().map(|n| parent.join(n)).find(|d| d.is_dir())
    });
    if need.is_empty() && local.is_none() {
        // 不需要額外字型：換回原本的資料夾
        if m.get_str("options/sub-fonts-dir").is_some_and(|d| Path::new(&d) == sd) {
            let _ = m.set_prop("options/sub-fonts-dir", &orig_str());
        }
        return;
    }
    let _ = std::fs::remove_dir_all(&sd);
    let _ = std::fs::create_dir_all(&sd);
    // libass 只讀一個資料夾：原本 fonts 資料夾的字型也一起連結過來
    if let Ok(rd) = std::fs::read_dir(orig_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() {
                link_or_copy(&p, &sd.join(e.file_name()));
            }
        }
    }
    if let Some(ld) = &local {
        if let Ok(rd) = std::fs::read_dir(ld) {
            for e in rd.flatten() {
                let p = e.path();
                let ext = p.extension().map(|x| x.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
                if p.is_file() && matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc") {
                    link_or_copy(&p, &sd.join(e.file_name()));
                }
            }
        }
    }
    for f in &need {
        if let Some(name) = f.path.file_name() {
            let dst = sd.join(name);
            if !dst.exists() {
                link_or_copy(&f.path, &dst);
            }
        }
    }
    let _ = m.set_prop("options/sub-fonts-dir", &sd.to_string_lossy());
    if !need.is_empty() {
        m.cmd(&["show-text", &trf("sf.loaded", &[&need.len().to_string()]), "2000"]);
    }
}

/// ASS 標頭（樣式）用到、字型包裡有、系統沒裝、而且 dir 裡還沒有的字型檔
fn missing_for_header(head: &str, dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for name in asstools::fonts_used(head).fonts.keys() {
        let faces = fontidx::lookup(name);
        if faces.is_empty() || faces.iter().any(|x| x.system) {
            continue;
        }
        for x in faces {
            let there = x.path.file_name().is_some_and(|n| dir.join(n).is_file());
            if !there && !out.contains(&x.path) {
                out.push(x.path);
            }
        }
    }
    out
}

/// 內封的 ASS 字幕（包在 MKV 裡的那種）：開檔前看不到它的內容，所以等字幕軌就緒再看它的樣式，
/// 用到的字型如果在字型包裡、系統沒裝、libass 手上也沒有，就補進暫存字型資料夾，再讓字幕重新載入字型。
/// 換字幕軌、開檔完成時呼叫；沒有要補的就什麼都不做
pub fn embedded_check() {
    if !crate::appcfg::get().font_autoload {
        return;
    }
    let m = mpv();
    let Some(head) = m.get_str("sub-ass-extradata").filter(|h| !h.trim().is_empty()) else { return };
    let cur = m.get_str("options/sub-fonts-dir").filter(|d| !d.is_empty()).map(|d| crate::conf::expand_path(&d)).unwrap_or_else(orig_dir);
    // 同一份樣式、同一個資料夾看過了就不用再看（每次跳轉都會來問一次）
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (head.as_str(), &cur).hash(&mut h);
        h.finish() | 1
    };
    if SEEN.swap(key, Ordering::Relaxed) == key {
        return;
    }
    let add = missing_for_header(&head, &cur);
    if add.is_empty() {
        return;
    }
    let sd = session_dir();
    if cur != sd {
        let _ = std::fs::remove_dir_all(&sd);
        let _ = std::fs::create_dir_all(&sd);
        for e in std::fs::read_dir(&cur).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_file() {
                link_or_copy(&p, &sd.join(e.file_name()));
            }
        }
    }
    let mut n = 0;
    for f in &add {
        if let Some(name) = f.file_name() {
            let dst = sd.join(name);
            if !dst.exists() {
                link_or_copy(f, &dst);
            }
            n += dst.is_file() as usize;
        }
    }
    if n == 0 {
        return;
    }
    // 先把字幕軌關掉再換資料夾、再開回來：不管播放核心換資料夾時會不會自己重新載入，字型都只讀一次
    let sid = m.get_i64("sid");
    if sid.is_some() {
        let _ = m.set_prop("sid", "no");
    }
    let _ = m.set_prop("options/sub-fonts-dir", &sd.to_string_lossy());
    if let Some(id) = sid {
        let _ = m.set_prop("sid", &id.to_string());
    }
    m.cmd(&["show-text", &trf("sf.loaded", &[&n.to_string()]), "2000"]);
}

/// 程式結束：刪除暫存字型資料夾
pub fn cleanup() {
    let _ = std::fs::remove_dir_all(session_dir());
}

// ───────────── 字型檢查 ─────────────

#[derive(Clone)]
struct Row {
    font: String,
    /// 0＝已安裝 1＝字型包 2＝可能內嵌 3＝缺少
    state: u8,
    missing: String,
    file: String,
    faces: Vec<Face>,
    /// 可能顯示不正常的提醒
    note: String,
}

fn analyze(subs: &[PathBuf]) -> Vec<Row> {
    let mut map: std::collections::BTreeMap<String, String> = Default::default();
    let mut embedded = false;
    let mut vertical: Vec<String> = Vec::new();
    let mut encodings: Vec<(String, i64)> = Vec::new();
    let mut subsets: Vec<(String, String)> = Vec::new();
    for f in subs {
        let Ok((text, _)) = asstools::read(f) else { continue };
        let u = asstools::fonts_used(&text);
        embedded |= !u.embedded.is_empty();
        vertical.extend(u.vertical);
        encodings.extend(u.encodings);
        subsets.extend(u.subsets);
        for (k, v) in u.fonts {
            let e = map.entry(k).or_default();
            for c in v.chars() {
                if !e.contains(c) {
                    e.push(c);
                }
            }
        }
    }
    map.into_iter()
        .map(|(font, chars)| {
            let faces = fontidx::lookup(&font);
            let state = if faces.iter().any(|f| f.system) {
                0
            } else if !faces.is_empty() {
                1
            } else if embedded {
                2
            } else {
                3
            };
            // 缺字：用找到的第一個字型檢查
            let missing = faces
                .first()
                .and_then(fontidx::charset)
                .map(|cs| chars.chars().filter(|c| !c.is_ascii_punctuation() && !fontidx::covers(&cs, *c)).collect::<String>())
                .unwrap_or_default();
            let file = faces.first().map(|f| f.path.to_string_lossy().to_string()).unwrap_or_default();
            let note = quirks(&font, &faces, vertical.contains(&font), &encodings, &subsets);
            Row { font, state, missing, file, faces, note }
        })
        .collect()
}

/// 已知會顯示不正常的情況（參考 ListAssFonts 整理的經驗）
fn quirks(font: &str, faces: &[Face], vertical: bool, encodings: &[(String, i64)], subsets: &[(String, String)]) -> String {
    let mut v: Vec<String> = Vec::new();
    let names: Vec<&String> = faces.iter().flat_map(|f| f.names.iter()).collect();
    let is_ascii = font.is_ascii();
    let cjk_name = names.iter().find(|n| !n.is_ascii() && !n.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c)));
    let latin_name = names.iter().find(|n| n.is_ascii() && n.contains(' '));
    let has_kana = font.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
    if let Some((_, orig)) = subsets.iter().find(|(s, _)| s == font) {
        v.push(trf("sf.q_subset", &[orig]));
    }
    if vertical {
        // 直排：中文字型要用中文名稱、日文字型要用英文名稱
        if is_ascii {
            if let Some(n) = cjk_name {
                v.push(trf("sf.q_vertical_cjk", &[n]));
            }
        } else if has_kana {
            if let Some(n) = latin_name {
                v.push(trf("sf.q_vertical_ja", &[n]));
            }
        }
    }
    if font.contains("(P)") || font.contains("（P）") {
        // 華康 (P) 字型用 PostScript 名稱較穩定
        if let Some(ps) = names.iter().find(|n| n.is_ascii() && !n.contains(' ') && n.starts_with("DF")) {
            v.push(trf("sf.q_p", &[ps]));
        }
    }
    for (f, e) in encodings.iter().filter(|(f, _)| f == font) {
        let gb_only = ["仿宋", "黑体", "楷体", "方正", "FZ"].iter().any(|k| f.contains(k));
        if gb_only && *e != 1 && *e != 134 {
            v.push(trf("sf.q_encoding", &[&e.to_string()]));
            break;
        }
    }
    if (font.contains("Noto Sans CJK") || font.contains("Noto Serif CJK"))
        && vertical {
            v.push(tr("sf.q_noto"));
        }
    v.join("；")
}

const CLASS: &str = "AmberPlayerSubFonts";
const WM_DONE: u32 = WM_APP + 72;
const IDC_LIST: u32 = 100;
const IDC_STATUS: u32 = 101;
const IDC_PICK: u32 = 102;
const IDC_DIR: u32 = 103;
const IDC_EXPORT: u32 = 104;
const IDC_SAVE: u32 = 105;
const IDC_REINDEX: u32 = 106;
const IDC_NOSUBSET: u32 = 107;
const IDC_ORG: u32 = 108;

struct S {
    list: HWND,
    status: HWND,
    font: HFONT,
    rows: Vec<Row>,
    subs: Vec<PathBuf>,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_SF: AtomicIsize = AtomicIsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);

pub fn hwnd() -> HWND {
    HWND_SF.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut S) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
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
        let mut rc = RECT { left: 0, top: 0, right: s(900), bottom: s(500) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("sf.title")).as_ptr(),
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
        HWND_SF.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        put(create_ctrl(win, "BUTTON", &tr("sf.pick"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_PICK, font), 16, 12, 150, 32);
        put(create_ctrl(win, "BUTTON", &tr("sf.dir"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_DIR, font), 172, 12, 150, 32);
        put(create_ctrl(win, "BUTTON", &tr("sf.reindex"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_REINDEX, font), 734, 12, 150, 32);
        let list = put(
            create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, IDC_LIST, font),
            16,
            54,
            868,
            346,
        );
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("sf.col_font", 190), ("sf.col_state", 130), ("sf.col_missing", 100), ("sf.col_note", 300), ("sf.col_file", 200)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = s(*wd);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let status = put(create_ctrl(win, "STATIC", "", 0x80, 0, IDC_STATUS, font), 16, 408, 868, 40);
        put(create_ctrl(win, "BUTTON", &tr("sf.export"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_EXPORT, font), 16, 454, 170, 34);
        put(create_ctrl(win, "BUTTON", &tr("sf.save"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SAVE, font), 192, 454, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr("sf.nosubset"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_NOSUBSET, font), 348, 454, 140, 34);
        put(create_ctrl(win, "BUTTON", &tr("fo.menu"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_ORG, font), 494, 454, 120, 34);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 784, 454, 100, 34);
        ST.with(|c| *c.borrow_mut() = Some(S { list, status, font, rows: Vec::new(), subs: Vec::new() }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
    let cur = current_ass_files();
    if cur.is_empty() {
        set_status(&tr("sf.hint"));
    } else {
        run(cur);
    }
}

fn set_status(t: &str) {
    if let Some(h) = with(|s| s.status) {
        set_text(h, t);
    }
}

fn run(subs: Vec<PathBuf>) {
    let g = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    with(|s| s.subs = subs.clone());
    set_status(&trf("sf.working", &[&subs.len().to_string()]));
    let h = hwnd() as isize;
    std::thread::spawn(move || {
        // 索引還沒建好就先建
        if fontidx::count() == 0 {
            fontidx::rebuild();
        }
        let rows = analyze(&subs);
        let raw = Box::into_raw(Box::new((g, rows)));
        unsafe {
            if PostMessageW(h as HWND, WM_DONE, 0, raw as isize) == 0 {
                drop(Box::from_raw(raw));
            }
        }
    });
}

fn state_text(s: u8) -> String {
    tr(match s {
        0 => "sf.st_installed",
        1 => "sf.st_pack",
        2 => "sf.st_embedded",
        _ => "sf.st_missing",
    })
}

fn fill(rows: Vec<Row>) {
    let Some((list, nsubs)) = with(|s| {
        s.rows = rows.clone();
        (s.list, s.subs.len())
    }) else {
        return;
    };
    unsafe {
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        for (i, r) in rows.iter().enumerate() {
            let t = w(&r.font);
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.iItem = i as i32;
            it.pszText = t.as_ptr() as *mut u16;
            let idx = SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize) as usize;
            let miss = if r.missing.is_empty() { String::new() } else { format!("{}：{}", r.missing.chars().count(), r.missing.chars().take(12).collect::<String>()) };
            for (col, text) in [(1, state_text(r.state)), (2, miss), (3, r.note.clone()), (4, r.file.clone())] {
                let k = w(&text);
                let mut sub: LVITEMW = std::mem::zeroed();
                sub.iSubItem = col;
                sub.pszText = k.as_ptr() as *mut u16;
                SendMessageW(list, LVM_SETITEMTEXTW, idx, &sub as *const _ as isize);
            }
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
    }
    let count = |st: u8| rows.iter().filter(|r| r.state == st).count().to_string();
    let missing_chars = rows.iter().filter(|r| !r.missing.is_empty()).count().to_string();
    set_status(&trf("sf.summary", &[&nsubs.to_string(), &rows.len().to_string(), &count(0), &count(1), &count(3), &missing_chars, &fontidx::count().to_string()]));
}

/// 匯出：把用到且找得到的字型檔複製到資料夾（預設：字幕旁的 Fonts）
fn export() {
    let Some((rows, subs)) = with(|s| (s.rows.clone(), s.subs.clone())) else { return };
    let def = subs.first().and_then(|p| p.parent()).map(|p| p.join("Fonts"));
    let Some(dir) = pick_folder(hwnd(), &tr("sf.export_pick")).map(PathBuf::from).or(def) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let mut n = 0;
    for r in &rows {
        for f in &r.faces {
            if let Some(name) = f.path.file_name() {
                let dst = dir.join(name);
                if !dst.exists() && std::fs::copy(&f.path, &dst).is_ok() {
                    n += 1;
                }
            }
        }
    }
    set_status(&trf("sf.exported", &[&n.to_string(), &dir.to_string_lossy()]));
    shell_open(&dir.to_string_lossy(), None);
}

/// 存成文字報告（字幕旁 fonts.txt）
fn save_report() {
    let Some((rows, subs)) = with(|s| (s.rows.clone(), s.subs.clone())) else { return };
    let Some(dir) = subs.first().and_then(|p| p.parent()) else { return };
    let mut t = String::new();
    for s in &subs {
        t.push_str(&format!("# {}\r\n", s.display()));
    }
    t.push_str("\r\n");
    for r in &rows {
        t.push_str(&format!("{}\t{}\t{}\r\n", r.font, state_text(r.state), r.file));
        if !r.missing.is_empty() {
            t.push_str(&format!("\t{}：{}\r\n", tr("sf.col_missing"), r.missing));
        }
        if !r.note.is_empty() {
            t.push_str(&format!("\t{}：{}\r\n", tr("sf.col_note"), r.note));
        }
    }
    // 各字幕的錯誤檢查
    for s in &subs {
        if let Ok((text, _)) = asstools::read(s) {
            let errs = asstools::lint(&text);
            if !errs.is_empty() {
                t.push_str(&format!("\r\n## {} — {}\r\n", s.file_name().unwrap_or_default().to_string_lossy(), tr("sf.errors")));
                for e in errs.iter().take(500) {
                    t.push_str(&format!("{e}\r\n"));
                }
            }
        }
    }
    let p = dir.join("fonts.txt");
    match std::fs::write(&p, [&[0xEF, 0xBB, 0xBF][..], t.as_bytes()].concat()) {
        Ok(_) => {
            set_status(&trf("sf.saved", &[&p.to_string_lossy()]));
            shell_open(&p.to_string_lossy(), None);
        }
        Err(e) => set_status(&e.to_string()),
    }
}

fn pick_files() {
    let files = crate::app::file_dialog(&[&tr("sf.filter"), "*.ass;*.ssa", &tr("app.filter_all"), "*.*"], true);
    if !files.is_empty() {
        run(files.into_iter().map(PathBuf::from).collect());
    }
}

fn pick_dir() {
    let Some(d) = pick_folder(hwnd(), &tr("sf.dir")) else { return };
    let mut v = Vec::new();
    fn walk(d: &Path, v: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, v);
                } else if p.extension().is_some_and(|x| matches!(x.to_string_lossy().to_ascii_lowercase().as_str(), "ass" | "ssa")) {
                    v.push(p);
                }
            }
        }
    }
    walk(Path::new(&d), &mut v);
    run(v);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_PICK => pick_files(),
                IDC_DIR => pick_dir(),
                IDC_EXPORT => export(),
                IDC_SAVE => save_report(),
                IDC_ORG => crate::fontorg::open(),
                IDC_NOSUBSET => {
                    let subs = with(|s| s.subs.clone()).unwrap_or_default();
                    let mut made = Vec::new();
                    for f in &subs {
                        if let Ok(Some(p)) = asstools::remove_subsets_file(f) {
                            made.push(p.file_name().unwrap_or_default().to_string_lossy().to_string());
                        }
                    }
                    set_status(&if made.is_empty() { tr("sf.no_subset") } else { trf("sf.nosubset_done", &[&made.len().to_string(), &made.join("、")]) });
                }
                IDC_REINDEX => {
                    set_status(&tr("sf.indexing"));
                    let subs = with(|s| s.subs.clone()).unwrap_or_default();
                    let hh = h as isize;
                    std::thread::spawn(move || {
                        fontidx::rebuild();
                        let g = GEN.fetch_add(1, Ordering::AcqRel) + 1;
                        let raw = Box::into_raw(Box::new((g, analyze(&subs))));
                        if PostMessageW(hh as HWND, WM_DONE, 0, raw as isize) == 0 {
                            drop(Box::from_raw(raw));
                        }
                    });
                }
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_DONE => {
            let (g, rows) = *Box::from_raw(lp as *mut (u64, Vec<Row>));
            if g == GEN.load(Ordering::Acquire) {
                fill(rows);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_SF.store(0, Ordering::Relaxed);
            GEN.fetch_add(1, Ordering::AcqRel);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(s.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

// ───────────── 名稱帶版本號的字型 ─────────────

/// jf open 粉圓的字型名稱帶著版本號（「jf open 粉圓 1.1」「jf-openhuninn-1.1」），字型改版後舊名稱就找不到了。
/// 設定寫的那一版不在 fonts 資料夾、但有別的版本時，回傳有的那一版的名稱（寫法照原本的）；不用換就回傳 None。
/// files＝fonts 資料夾裡的檔名
pub fn huninn_alias(name: &str, files: &[String]) -> Option<String> {
    let low = name.trim().to_lowercase();
    let (cjk, ver) = match low.strip_prefix("jf open 粉圓") {
        Some(v) => (true, v.trim()),
        None => (false, low.strip_prefix("jf-openhuninn-")?),
    };
    let is_ver = |v: &str| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !is_ver(ver) {
        return None;
    }
    let mut have: Vec<String> = files
        .iter()
        .filter_map(|f| {
            let l = f.to_lowercase();
            l.strip_prefix("jf-openhuninn-")?.strip_suffix(".ttf").map(str::to_string)
        })
        .filter(|v| is_ver(v))
        .collect();
    if have.is_empty() || have.iter().any(|v| v == ver) {
        return None;
    }
    // 有好幾版就用最新的
    have.sort_by_key(|v| v.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>());
    let best = have.pop()?;
    Some(if cjk { format!("jf open 粉圓 {best}") } else { format!("jf-openhuninn-{best}") })
}

/// 啟動時：字幕、畫面提示用的字型如果是改版後找不到的那一版，這次執行改用附的那一版。
/// 只改這次執行的設定，不動使用者的設定檔；系統有安裝原本那一版的話維持不變
pub fn fix_renamed_fonts() {
    let m = mpv();
    let dir = crate::appcfg::mpv_config_dir().join("fonts");
    let files: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    for prop in ["sub-font", "osd-font"] {
        let Some(cur) = m.get_str(prop) else { continue };
        if let Some(new) = huninn_alias(&cur, &files) {
            if !font_exists(&cur) {
                let _ = m.set_prop(prop, &new);
            }
        }
    }
}

#[cfg(test)]
mod alias_tests {
    use super::huninn_alias;

    fn files(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn old_huninn_name_follows_the_shipped_version() {
        let new_only = files(&["jf-openhuninn-2.1.ttf", "LXGWWenKaiTC-Regular.ttf", "LICENSE.txt"]);
        // 兩種寫法都照原本的寫法換
        assert_eq!(huninn_alias("jf open 粉圓 1.1", &new_only).as_deref(), Some("jf open 粉圓 2.1"));
        assert_eq!(huninn_alias("jf-openhuninn-1.1", &new_only).as_deref(), Some("jf-openhuninn-2.1"));
        assert_eq!(huninn_alias(" JF Open 粉圓 1.1 ", &new_only).as_deref(), Some("jf open 粉圓 2.1"));
        // 寫的就是有的那一版：不動
        assert_eq!(huninn_alias("jf open 粉圓 2.1", &new_only), None);
        // 舊版還在（更新時只補新檔，舊檔不刪）：不動
        let both = files(&["jf-openhuninn-1.1.ttf", "jf-openhuninn-2.1.ttf"]);
        assert_eq!(huninn_alias("jf open 粉圓 1.1", &both), None);
        // 設定寫的版本不在、有好幾版：用最新的
        assert_eq!(huninn_alias("jf open 粉圓 1.0", &files(&["jf-openhuninn-1.1.ttf", "jf-openhuninn-2.10.ttf", "jf-openhuninn-2.9.ttf"])).as_deref(), Some("jf open 粉圓 2.10"));
    }

    #[test]
    fn other_fonts_are_left_alone() {
        let f = files(&["jf-openhuninn-2.1.ttf"]);
        assert_eq!(huninn_alias("霞鶩文楷 TC Medium", &f), None);
        assert_eq!(huninn_alias("jf open 粉圓", &f), None);
        assert_eq!(huninn_alias("jf open 粉圓 Bold", &f), None);
        assert_eq!(huninn_alias("jf open 粉圓 1.1", &files(&["LXGWWenKaiTC-Regular.ttf"])), None);
        assert_eq!(huninn_alias("", &f), None);
    }
}
