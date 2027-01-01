//! 主題庫：瀏覽放在 GitHub 上、大家分享的主題（預覽圖＋說明），按一下就下載安裝。
//!
//! 主題庫是一個公開的 repo：每個主題一個資料夾（preview.jpg、說明、.ambertheme 主題包），
//! 根目錄的 index.json 是自動產生的清單，程式只讀這個檔就知道有哪些主題。
//! 只有按「安裝並套用」的那一個才會下載主題包；裝的時候走和拖進視窗一樣的檢查（themepack）。
//! 清單的位置可以用 AmberPlayer.ini 的 theme_lib_url 改成別的（鏡像、自己的主題庫）。

use crate::app::hmain;
use crate::json::Json;
use crate::lang::{tr, trf};
use crate::theme;
use crate::util::{create_ctrl, dpi_of, make_font, sc, set_text, w};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const REPO_URL: &str = "https://github.com/Hiura-Souji/AmberPlayer-Themes";
const BASES: &[&str] = &["https://raw.githubusercontent.com/Hiura-Souji/AmberPlayer-Themes/main", "https://cdn.jsdelivr.net/gh/Hiura-Souji/AmberPlayer-Themes@main"];
/// 主題包最大多少（和 themepack 整包的上限一樣）
const MAX_PACK: usize = 80 * 1024 * 1024;
/// 預覽圖最大多少
const MAX_PREVIEW: usize = 4 * 1024 * 1024;

const CLASS: &str = "AmberPlayerThemeLib";
const PREVIEW_CLASS: &str = "AmberPlayerThemeLibPreview";
const IDC_LIST: u32 = 1001;
const IDC_INSTALL: u32 = 1;
const IDC_CLOSE: u32 = 2;
const IDC_WEB: u32 = 3;
const IDC_SUBMIT: u32 = 4;
const WM_TL_INDEX: u32 = WM_APP + 61;
const WM_TL_PREVIEW: u32 = WM_APP + 62;
const WM_TL_PACK: u32 = WM_APP + 63;

// ───────────── 清單 ─────────────

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub author: String,
    pub desc: String,
    pub tags: Vec<String>,
    pub version: String,
    pub updated: String,
    pub size: u64,
    /// 主題包、預覽圖在主題庫裡的相對路徑
    pub file: String,
    pub preview: String,
    pub sha256: String,
    /// 裝好以後在 themes 裡的資料夾名稱（看是不是已經安裝用）
    pub folder: String,
}

/// 主題庫裡的相對路徑：不能跳出去、不能是完整網址
fn safe_rel(p: &str) -> bool {
    !p.is_empty() && !p.contains("..") && !p.contains(':') && !p.contains('\\') && !p.starts_with('/') && p.len() < 300
}

/// 有這個語言的版本就用（name_en、desc_ja…），沒有用預設的
fn localized(j: &Json, key: &str, lang: &str) -> String {
    let l = j.get(&format!("{key}_{lang}")).str();
    if l.is_empty() {
        j.get(key).str()
    } else {
        l
    }
}

/// 解析 index.json。格式不對的項目略過
pub fn parse_index(text: &str, lang: &str) -> Vec<Item> {
    let Some(j) = crate::json::parse(text) else { return Vec::new() };
    j.get("themes")
        .arr()
        .iter()
        .filter_map(|t| {
            let it = Item {
                id: t.get("id").str(),
                name: localized(t, "name", lang),
                author: t.get("author").str(),
                desc: localized(t, "desc", lang),
                tags: t.get("tags").arr().iter().map(|x| x.str()).filter(|s| !s.is_empty()).collect(),
                version: t.get("version").str(),
                updated: t.get("updated").str(),
                size: t.get("size").num().max(0.0) as u64,
                file: t.get("file").str(),
                preview: t.get("preview").str(),
                sha256: t.get("sha256").str().to_ascii_lowercase(),
                folder: t.get("folder").str(),
            };
            let pack = it.file.to_ascii_lowercase();
            let ok = !it.id.is_empty() && !it.name.is_empty() && safe_rel(&it.file) && (pack.ends_with(".ambertheme") || pack.ends_with(".zip")) && (it.preview.is_empty() || safe_rel(&it.preview));
            ok.then_some(it)
        })
        .collect()
}

fn bases() -> Vec<String> {
    let custom = crate::appcfg::ext("theme_lib_url", "");
    let custom = custom.trim().trim_end_matches('/');
    if custom.starts_with("http://") || custom.starts_with("https://") {
        vec![custom.to_string()]
    } else {
        BASES.iter().map(|s| s.to_string()).collect()
    }
}

fn fetch(rel: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for base in bases() {
        match crate::http::download(&format!("{base}/{rel}")) {
            Ok(b) if b.is_empty() => last = "empty".into(),
            Ok(b) if b.len() > max => last = "too large".into(),
            Ok(b) => return Ok(b),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn cache_dir() -> PathBuf {
    crate::util::config_dir().join("_cache").join("themelib")
}

fn preview_file(it: &Item) -> PathBuf {
    let ext = it.preview.rsplit('.').next().filter(|e| e.len() <= 4).unwrap_or("jpg");
    cache_dir().join(format!("{}.{ext}", crate::themepack::safe_name(&it.id, "theme")))
}

/// 已經裝了嗎：themes 裡有同名的資料夾
fn installed(it: &Item) -> bool {
    let folder = if it.folder.is_empty() { &it.id } else { &it.folder };
    safe_rel(folder) && theme::themes_dir().join(folder).is_dir()
}

fn size_text(n: u64) -> String {
    if n >= 1024 * 1024 {
        format!("{:.1} MB", n as f64 / 1048576.0)
    } else {
        format!("{} KB", n.div_ceil(1024).max(1))
    }
}

/// 名稱下面那一行：作者 · 版本 · 更新日期 · 大小 · 標籤
fn meta_line(it: &Item) -> String {
    let mut parts = Vec::new();
    if !it.author.is_empty() {
        parts.push(trf("tl.author", &[&it.author]));
    }
    if !it.version.is_empty() {
        parts.push(trf("tl.version", &[&it.version]));
    }
    if !it.updated.is_empty() {
        parts.push(it.updated.clone());
    }
    if it.size > 0 {
        parts.push(size_text(it.size));
    }
    if !it.tags.is_empty() {
        parts.push(it.tags.join("／"));
    }
    parts.join("　·　")
}

// ───────────── 視窗 ─────────────

struct St {
    font: HFONT,
    bold: HFONT,
    list: HWND,
    preview: HWND,
    name: HWND,
    meta: HWND,
    desc: HWND,
    status: HWND,
    install: HWND,
    items: Vec<Item>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}
static WIN: AtomicIsize = AtomicIsize::new(0);
/// 背景下載的結果交給視窗
static INDEX: Mutex<Option<Result<String, String>>> = Mutex::new(None);
static PACK: Mutex<Option<Result<String, String>>> = Mutex::new(None);
/// 預覽區現在要畫哪個檔（空的＝還沒有）
static PREVIEW: Mutex<String> = Mutex::new(String::new());

pub fn hwnd() -> HWND {
    WIN.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn register(hinst: HINSTANCE) {
    type Proc = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    for (cls, proc_) in [(CLASS, proc_ as Proc), (PREVIEW_CLASS, preview_proc as Proc)] {
        let c = w(cls);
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
                lpszClassName: c.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);
        }
    }
}

/// 「取得更多主題…」
pub fn open() {
    let old = hwnd();
    if !old.is_null() {
        unsafe {
            ShowWindow(old, SW_RESTORE);
            SetForegroundWindow(old);
        }
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let mut rc = RECT { left: 0, top: 0, right: s(860), bottom: s(560) };
        AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("tl.title")).as_ptr(), style, CW_USEDEFAULT, CW_USEDEFAULT, rc.right - rc.left, rc.bottom - rc.top, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        WIN.store(win as isize, Ordering::Relaxed);
        let face = theme::font_face(&theme::cur());
        let font = make_font(14, d, face);
        let bold = make_font(20, d, face);
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let list = put(create_ctrl(win, "LISTBOX", "", WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | crate::skin::OWN_LIST_STYLE, WS_EX_CLIENTEDGE, IDC_LIST, font), 12, 12, 250, 486);
        crate::skin::own_list(list);
        let preview = put(CreateWindowExW(0, w(PREVIEW_CLASS).as_ptr(), null(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, win, null_mut(), GetModuleHandleW(null()), null()), 274, 12, 574, 322);
        // SS_NOPREFIX＝0x80：名稱、說明裡的 & 照樣顯示
        let name = put(create_ctrl(win, "STATIC", "", 0x80, 0, 0, bold), 274, 342, 574, 30);
        let meta = put(create_ctrl(win, "STATIC", "", 0x80, 0, 0, font), 274, 374, 574, 22);
        let desc = put(create_ctrl(win, "STATIC", "", 0x80, 0, 0, font), 274, 400, 574, 98);
        let status = put(create_ctrl(win, "STATIC", &tr("tl.loading"), 0x80 | 0x200, 0, 0, font), 12, 512, 380, 32);
        put(create_ctrl(win, "BUTTON", &tr("tl.submit"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SUBMIT, font), 400, 512, 136, 32);
        put(create_ctrl(win, "BUTTON", &tr("tl.open_web"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_WEB, font), 542, 512, 96, 32);
        let install = put(create_ctrl(win, "BUTTON", &tr("tl.install"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_INSTALL, font), 644, 512, 124, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_CLOSE, font), 774, 512, 74, 32);
        EnableWindow(install, 0);
        if let Ok(mut p) = PREVIEW.lock() {
            p.clear();
        }
        ST.with(|c| *c.borrow_mut() = Some(St { font, bold, list, preview, name, meta, desc, status, install, items: Vec::new() }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
    std::thread::spawn(|| {
        let r = fetch("index.json", 2 * 1024 * 1024).map(|b| String::from_utf8_lossy(&b).into_owned());
        if let Ok(mut g) = INDEX.lock() {
            *g = Some(r);
        }
        unsafe {
            PostMessageW(hwnd(), WM_TL_INDEX, 0, 0);
        }
    });
}

fn status(text: &str) {
    with(|st| set_text(st.status, text));
}

fn selected() -> Option<(usize, Item)> {
    with(|st| {
        let i = unsafe { SendMessageW(st.list, LB_GETCURSEL, 0, 0) };
        usize::try_from(i).ok().and_then(|i| st.items.get(i).cloned().map(|it| (i, it)))
    })
    .flatten()
}

/// 清單的每一列：已經裝的前面打勾
fn fill_list(keep: usize) {
    with(|st| unsafe {
        SendMessageW(st.list, LB_RESETCONTENT, 0, 0);
        for it in &st.items {
            let line = if installed(it) { format!("✓ {}", it.name) } else { it.name.clone() };
            SendMessageW(st.list, LB_ADDSTRING, 0, w(&line).as_ptr() as isize);
        }
        if !st.items.is_empty() {
            SendMessageW(st.list, LB_SETCURSEL, keep.min(st.items.len() - 1), 0);
        }
    });
}

/// 選了某一個：右邊換成它的說明，預覽圖沒下載過就去抓
fn show_selected() {
    let Some((i, it)) = selected() else { return };
    with(|st| unsafe {
        set_text(st.name, &it.name);
        set_text(st.meta, &meta_line(&it));
        set_text(st.desc, &it.desc);
        set_text(st.install, &tr(if installed(&it) { "tl.reinstall" } else { "tl.install" }));
        EnableWindow(st.install, 1);
    });
    let file = preview_file(&it);
    let have = file.is_file();
    if let Ok(mut p) = PREVIEW.lock() {
        *p = if have { file.to_string_lossy().into_owned() } else { String::new() };
    }
    with(|st| unsafe {
        InvalidateRect(st.preview, null(), 1);
    });
    if !have && !it.preview.is_empty() {
        std::thread::spawn(move || {
            if let Ok(b) = fetch(&it.preview, MAX_PREVIEW) {
                let _ = std::fs::create_dir_all(cache_dir());
                if std::fs::write(&file, b).is_ok() {
                    unsafe {
                        PostMessageW(hwnd(), WM_TL_PREVIEW, i, 0);
                    }
                }
            }
        });
    }
}

/// 「安裝並套用」：在背景下載主題包，核對大小和雜湊，再交給主題包的安裝流程
fn install_selected() {
    let Some((_, it)) = selected() else { return };
    status(&trf("tl.installing", &[&it.name]));
    with(|st| unsafe {
        EnableWindow(st.install, 0);
    });
    std::thread::spawn(move || {
        let r = fetch(&it.file, MAX_PACK).and_then(|b| {
            if !it.sha256.is_empty() && crate::util::sha256_hex(&b) != it.sha256 {
                return Err(tr("tl.bad_pack"));
            }
            let dir = cache_dir();
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join(format!("{}.ambertheme", crate::themepack::safe_name(&it.id, "theme")));
            std::fs::write(&path, b).map_err(|e| e.to_string())?;
            Ok(path.to_string_lossy().into_owned())
        });
        if let Ok(mut g) = PACK.lock() {
            *g = Some(r);
        }
        unsafe {
            PostMessageW(hwnd(), WM_TL_PACK, 0, 0);
        }
    });
}

unsafe extern "system" fn preview_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let b = CreateSolidBrush(crate::skin::card_color());
            FillRect(dc, &rc, b);
            DeleteObject(b as _);
            let path = PREVIEW.lock().map(|p| p.clone()).unwrap_or_default();
            if !path.is_empty() {
                if let Some(g) = crate::gfx::G::new(dc) {
                    g.image_fit(&path, &rc);
                }
            }
            EndPaint(h, &ps);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_TL_INDEX => {
            match INDEX.lock().ok().and_then(|mut g| g.take()) {
                Some(Ok(text)) => {
                    let items = parse_index(&text, &crate::lang::code());
                    let n = items.len();
                    with(|st| st.items = items);
                    fill_list(0);
                    if n == 0 {
                        status(&tr("tl.empty"));
                    } else {
                        status(&tr("tl.note"));
                        show_selected();
                    }
                }
                Some(Err(e)) => status(&trf("tl.fail", &[&e])),
                None => {}
            }
            0
        }
        WM_TL_PREVIEW => {
            // 下載完的那一張還是現在選的那一個才換上去
            if selected().is_some_and(|(i, _)| i == wp) {
                show_selected();
            }
            0
        }
        WM_TL_PACK => {
            match PACK.lock().ok().and_then(|mut g| g.take()) {
                Some(Ok(path)) => {
                    // 和拖進視窗一樣的安裝流程：檢查內容、裝到 themes、直接套用
                    let left = crate::themepack::take(&[path]);
                    let keep = selected().map(|s| s.0).unwrap_or(0);
                    fill_list(keep);
                    show_selected();
                    status(&tr(if left.is_empty() { "tl.done" } else { "tl.bad_pack" }));
                    crate::skin::apply(h);
                    RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
                }
                Some(Err(e)) => {
                    status(&trf("tl.fail", &[&e]));
                    with(|st| {
                        EnableWindow(st.install, 1);
                    });
                }
                None => {}
            }
            0
        }
        WM_COMMAND => {
            let id = (wp & 0xffff) as u32;
            let code = ((wp >> 16) & 0xffff) as u32;
            match (id, code) {
                (IDC_LIST, LBN_SELCHANGE) => show_selected(),
                (IDC_LIST, LBN_DBLCLK) | (IDC_INSTALL, _) => install_selected(),
                (IDC_WEB, _) => crate::util::shell_open(REPO_URL, None),
                (IDC_SUBMIT, _) => crate::util::shell_open(&format!("{REPO_URL}#readme"), None),
                (IDC_CLOSE, _) => {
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
            WIN.store(0, Ordering::Relaxed);
            if let Some(st) = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                DeleteObject(st.font as _);
                DeleteObject(st.bold as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{"version":1,"themes":[
      {"id":"nekomimi","name":"貓耳娘","name_en":"Nekomimi","author":"格雷資訊","desc":"月夜海邊的貓耳娘","desc_en":"Cat-eared girl by a moonlit sea","tags":["深色","淺色"],"version":"1.0","updated":"2027-01-02","size":812345,"file":"themes/nekomimi/nekomimi.ambertheme","preview":"themes/nekomimi/preview.jpg","sha256":"ABCDEF"},
      {"id":"evil","name":"x","file":"../../evil.ambertheme"},
      {"id":"exe","name":"x","file":"themes/x/run.exe"},
      {"id":"abs","name":"x","file":"https://example.com/a.ambertheme"},
      {"id":"","name":"no id","file":"themes/a/a.ambertheme"},
      {"id":"plain","name":"Plain","file":"themes/plain/plain.zip"}
    ]}"#;

    #[test]
    fn index_keeps_only_well_formed_themes() {
        let list = parse_index(INDEX, "zh-TW");
        assert_eq!(list.len(), 2);
        let n = &list[0];
        assert_eq!((n.id.as_str(), n.name.as_str(), n.author.as_str()), ("nekomimi", "貓耳娘", "格雷資訊"));
        assert_eq!(n.tags, vec!["深色", "淺色"]);
        assert_eq!(n.size, 812345);
        assert_eq!(n.sha256, "abcdef");
        assert_eq!(list[1].id, "plain");
        // 不是 JSON、沒有 themes
        assert!(parse_index("<html>", "en").is_empty() && parse_index("{}", "en").is_empty());
    }

    #[test]
    fn names_and_descriptions_follow_the_ui_language() {
        let en = parse_index(INDEX, "en");
        assert_eq!(en[0].name, "Nekomimi");
        assert_eq!(en[0].desc, "Cat-eared girl by a moonlit sea");
        // 沒有那個語言的版本：用預設的
        let ja = parse_index(INDEX, "ja");
        assert_eq!(ja[0].name, "貓耳娘");
    }

    #[test]
    fn library_paths_cannot_leave_the_library() {
        assert!(safe_rel("themes/a/a.ambertheme"));
        for bad in ["", "../a", "a/../../b", "C:/x", "https://x/y", "/etc/passwd", "a\\b"] {
            assert!(!safe_rel(bad), "{bad}");
        }
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size_text(812345), "794 KB");
        assert_eq!(size_text(3 * 1024 * 1024 + 512 * 1024), "3.5 MB");
        assert_eq!(size_text(10), "1 KB");
    }
}
