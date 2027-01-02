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
use windows_sys::Win32::UI::Controls::SetScrollInfo;
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus, VK_DOWN, VK_NEXT, VK_PRIOR, VK_UP};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const REPO_URL: &str = "https://github.com/Hiura-Souji/AmberPlayer-Themes";
const BASES: &[&str] = &["https://raw.githubusercontent.com/Hiura-Souji/AmberPlayer-Themes/main", "https://cdn.jsdelivr.net/gh/Hiura-Souji/AmberPlayer-Themes@main"];
/// 主題包最大多少（和 themepack 整包的上限一樣）
const MAX_PACK: usize = 80 * 1024 * 1024;
/// 預覽圖最大多少
const MAX_PREVIEW: usize = 4 * 1024 * 1024;

const CLASS: &str = "AmberPlayerThemeLib";
const PREVIEW_CLASS: &str = "AmberPlayerThemeLibPreview";
const INFO_CLASS: &str = "AmberPlayerThemeLibInfo";
/// 右邊那一塊（預覽圖＋文字）的位置和怎麼分，單位是 96 DPI 的像素
const PANE_TOP: i32 = 12;
const PANE_H: i32 = 526;
const PANE_GAP: i32 = 8;
const PREVIEW_X: i32 = 274;
const PREVIEW_W: i32 = 574;
const PREVIEW_MAX: i32 = 322;
const PREVIEW_MIN: i32 = 150;
/// 文字比預覽圖往內縮一點：貼齊預覽區左緣的話，離左邊的清單太近
const INFO_X: i32 = 286;
const INFO_W: i32 = 562;
const IDC_LIST: u32 = 1001;
const IDC_SEARCH: u32 = 1002;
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

/// 預覽圖在快取裡的檔名：代號後面帶主題包雜湊的前 8 碼（沒有雜湊就帶版本）。
/// 主題更新後檔名跟著變，才會重新下載預覽圖；以前只用代號，更新過的主題會一直顯示舊的預覽圖
fn preview_name(it: &Item) -> String {
    let ext = it.preview.rsplit('.').next().filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric())).unwrap_or("jpg");
    let stem = crate::themepack::safe_name(&it.id, "theme");
    let hash: String = it.sha256.chars().filter(|c| c.is_ascii_hexdigit()).take(8).collect();
    let tag = if hash.len() == 8 { hash } else { it.version.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').take(12).collect() };
    if tag.is_empty() {
        format!("{stem}.{ext}")
    } else {
        format!("{stem}-{tag}.{ext}")
    }
}

fn preview_file(it: &Item) -> PathBuf {
    cache_dir().join(preview_name(it))
}

/// 這個主題以前下載的預覽圖（檔名是「代號.」或「代號-」開頭，又不是現在這一張）：新的存好以後清掉
fn drop_old_previews(it: &Item, keep: &std::path::Path) {
    let stem = crate::themepack::safe_name(&it.id, "theme");
    let Ok(dir) = std::fs::read_dir(cache_dir()) else { return };
    for e in dir.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // 「代號.副檔名」或「代號-標記.副檔名」；標記裡不會有 -，免得把代號更長的別的主題（neko-v2）也算進來
        let same_theme = name.strip_prefix(stem.as_str()).is_some_and(|rest| rest.starts_with('.') || rest.strip_prefix('-').is_some_and(|tag| !tag.contains('-')));
        // 主題包的暫存檔（.ambertheme）不是預覽圖，不動
        if same_theme && path != keep && !name.ends_with(".ambertheme") {
            let _ = std::fs::remove_file(path);
        }
    }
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

/// 名稱下面那一段：作者 · 版本 · 更新日期 · 大小。標籤另外一段（tags_line）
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
    parts.join("　·　")
}

/// 標籤用「／」接起來；沒有標籤是空字串
fn tags_text(it: &Item) -> String {
    it.tags.join("／")
}

/// 名稱下面第二行：標籤（沒有就空著）
fn tags_line(it: &Item) -> String {
    let t = tags_text(it);
    if t.is_empty() {
        t
    } else {
        trf("tl.tags", &[&t])
    }
}

/// 搜尋：空白隔開的每個字都要出現在名稱、作者、標籤、說明或代號裡（不分大小寫）。沒打字＝全部符合
pub fn matches(it: &Item, query: &str) -> bool {
    let hay = format!("{}\n{}\n{}\n{}\n{}", it.name, it.author, it.tags.join("\n"), it.desc, it.id).to_lowercase();
    query.split_whitespace().all(|word| hay.contains(&word.to_lowercase()))
}

/// 預覽圖和文字怎麼分右邊那一塊的高度，回傳（預覽圖高, 文字區高）。
/// 文字要幾行就給幾行（以前每一段的高度是固定的，放不下的字直接被切掉）：
/// 平常預覽圖用最大的高度；文字多的時候預覽圖縮小讓出空間，縮到最小還放不下，文字區才需要捲動
pub fn split_pane(total: i32, gap: i32, preview_max: i32, preview_min: i32, text_need: i32) -> (i32, i32) {
    let preview = (total - gap - text_need).clamp(preview_min.min(preview_max), preview_max);
    (preview, (total - gap - preview).max(0))
}

/// 符合搜尋的是第幾個（照主題庫清單原本的順序）
pub fn filter(items: &[Item], query: &str) -> Vec<usize> {
    items.iter().enumerate().filter(|(_, it)| matches(it, query)).map(|(i, _)| i).collect()
}

// ───────────── 視窗 ─────────────

struct St {
    font: HFONT,
    bold: HFONT,
    search: HWND,
    list: HWND,
    preview: HWND,
    /// 預覽圖下面的文字（名稱、作者那一段、標籤、說明），自己畫、自己排
    info: HWND,
    status: HWND,
    install: HWND,
    items: Vec<Item>,
    /// 清單上現在列出來的（符合搜尋的）：第幾列是 items 的第幾個
    shown: Vec<usize>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}
/// 預覽圖下面那一塊文字的內容和捲動位置
struct Info {
    name: String,
    meta: String,
    tags: String,
    desc: String,
    font: HFONT,
    bold: HFONT,
    scroll: i32,
    /// 照現在的寬度排完總共多高
    content: i32,
}

thread_local! {
    // 和 ST 分開放：排版、重畫會在 ST 借出去的時候發生
    static INFO: RefCell<Info> = const { RefCell::new(Info { name: String::new(), meta: String::new(), tags: String::new(), desc: String::new(), font: null_mut(), bold: null_mut(), scroll: 0, content: 0 }) };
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
    for (cls, proc_) in [(CLASS, proc_ as Proc), (PREVIEW_CLASS, preview_proc as Proc), (INFO_CLASS, info_proc as Proc)] {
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
        let mut rc = RECT { left: 0, top: 0, right: s(860), bottom: s(600) };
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
        // 左邊：搜尋框＋清單（主題多了用滾的找不到）
        let search = put(create_ctrl(win, "EDIT", "", WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_SEARCH, font), 12, 12, 250, 28);
        crate::skin::set_cue(search, &tr("tl.search"));
        SetWindowSubclass(search, Some(search_proc), SEARCH_SUBCLASS, 0);
        let list = put(create_ctrl(win, "LISTBOX", "", WS_TABSTOP | WS_VSCROLL | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32 | crate::skin::OWN_LIST_STYLE, WS_EX_CLIENTEDGE, IDC_LIST, font), 12, 46, 250, 492);
        crate::skin::own_list(list);
        let preview = put(CreateWindowExW(0, w(PREVIEW_CLASS).as_ptr(), null(), WS_CHILD | WS_VISIBLE, 0, 0, 0, 0, win, null_mut(), GetModuleHandleW(null()), null()), PREVIEW_X, PANE_TOP, PREVIEW_W, PREVIEW_MAX);
        // 預覽圖下面的文字：每一段要幾行就排幾行，位置和高度在 layout_right 決定
        let info = put(CreateWindowExW(0, w(INFO_CLASS).as_ptr(), null(), WS_CHILD | WS_VISIBLE | WS_VSCROLL, 0, 0, 0, 0, win, null_mut(), GetModuleHandleW(null()), null()), INFO_X, PANE_TOP + PREVIEW_MAX + PANE_GAP, INFO_W, PANE_H - PANE_GAP - PREVIEW_MAX);
        INFO.with(|c| *c.borrow_mut() = Info { name: String::new(), meta: String::new(), tags: String::new(), desc: String::new(), font, bold, scroll: 0, content: 0 });
        let status = put(create_ctrl(win, "STATIC", &tr("tl.loading"), 0x80 | 0x200, 0, 0, font), 12, 552, 380, 32);
        put(create_ctrl(win, "BUTTON", &tr("tl.submit"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SUBMIT, font), 400, 552, 136, 32);
        put(create_ctrl(win, "BUTTON", &tr("tl.open_web"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_WEB, font), 542, 552, 96, 32);
        let install = put(create_ctrl(win, "BUTTON", &tr("tl.install"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_INSTALL, font), 644, 552, 124, 32);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_CLOSE, font), 774, 552, 74, 32);
        EnableWindow(install, 0);
        if let Ok(mut p) = PREVIEW.lock() {
            p.clear();
        }
        ST.with(|c| *c.borrow_mut() = Some(St { font, bold, search, list, preview, info, status, install, items: Vec::new(), shown: Vec::new() }));
        crate::skin::apply(win);
        crate::skin::theme_scrollbars(info);
        layout_right();
        crate::skin::show_ready(win);
        // 一開就能直接打字找主題
        SetFocus(search);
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

/// 現在選的那一個：（在主題庫清單裡是第幾個, 內容）
fn selected() -> Option<(usize, Item)> {
    with(|st| {
        let row = unsafe { SendMessageW(st.list, LB_GETCURSEL, 0, 0) };
        let i = *usize::try_from(row).ok().and_then(|r| st.shown.get(r))?;
        st.items.get(i).cloned().map(|it| (i, it))
    })
    .flatten()
}

/// 照搜尋框的字重新列清單，已經裝的前面打勾。keep＝原本選的那一個，還列得出來就繼續選它，否則選第一列
fn fill_list(keep: Option<usize>) {
    with(|st| unsafe {
        st.shown = filter(&st.items, &crate::util::get_text(st.search));
        SendMessageW(st.list, WM_SETREDRAW, 0, 0);
        SendMessageW(st.list, LB_RESETCONTENT, 0, 0);
        for &i in &st.shown {
            let it = &st.items[i];
            let line = if installed(it) { format!("✓ {}", it.name) } else { it.name.clone() };
            SendMessageW(st.list, LB_ADDSTRING, 0, w(&line).as_ptr() as isize);
        }
        if !st.shown.is_empty() {
            let row = keep.and_then(|k| st.shown.iter().position(|&i| i == k)).unwrap_or(0);
            SendMessageW(st.list, LB_SETCURSEL, row, 0);
        }
        SendMessageW(st.list, WM_SETREDRAW, 1, 0);
        InvalidateRect(st.list, null(), 1);
    });
}

/// 選了某一個：右邊換成它的說明，預覽圖沒下載過就去抓。什麼都沒選（搜尋不到）就把右邊清空
fn show_selected() {
    let Some((i, it)) = selected() else {
        if let Ok(mut p) = PREVIEW.lock() {
            p.clear();
        }
        set_info(String::new(), String::new(), String::new(), String::new());
        with(|st| unsafe {
            set_text(st.install, &tr("tl.install"));
            EnableWindow(st.install, 0);
        });
        layout_right();
        return;
    };
    set_info(it.name.clone(), meta_line(&it), tags_line(&it), it.desc.clone());
    with(|st| unsafe {
        set_text(st.install, &tr(if installed(&it) { "tl.reinstall" } else { "tl.install" }));
        EnableWindow(st.install, 1);
    });
    let file = preview_file(&it);
    let have = file.is_file();
    if let Ok(mut p) = PREVIEW.lock() {
        *p = if have { file.to_string_lossy().into_owned() } else { String::new() };
    }
    layout_right();
    if !have && !it.preview.is_empty() {
        std::thread::spawn(move || {
            if let Ok(b) = fetch(&it.preview, MAX_PREVIEW) {
                let _ = std::fs::create_dir_all(cache_dir());
                if std::fs::write(&file, b).is_ok() {
                    drop_old_previews(&it, &file);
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

// ───────────── 預覽圖下面的文字 ─────────────

fn set_info(name: String, meta: String, tags: String, desc: String) {
    INFO.with(|c| {
        let mut i = c.borrow_mut();
        (i.name, i.meta, i.tags, i.desc) = (name, meta, tags, desc);
        i.scroll = 0;
    });
}

/// 自動換行；DT_EDITCONTROL：沒有空白可以斷的長字（網址之類）也照寬度折行，不會超出去
const INFO_FMT: u32 = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;

/// 照 width 的寬度把每一段排下去，回傳總高；draw 的話同時畫在 dc 上（第一段的頂端在 y0）
unsafe fn info_flow(dc: HDC, i: &Info, width: i32, y0: i32, draw: bool, dpi: u32) -> i32 {
    // （文字, 粗體, 和上一段的距離）：名稱、作者那一段、標籤、說明
    let blocks = [(&i.name, true, 0), (&i.meta, false, 4), (&i.tags, false, 2), (&i.desc, false, 8)];
    let (width, mut y, mut first) = (width.max(1), 0, true);
    for (text, bold, gap) in blocks {
        if text.is_empty() {
            continue;
        }
        if !first {
            y += sc(gap, dpi);
        }
        first = false;
        let old = SelectObject(dc, (if bold { i.bold } else { i.font }) as _);
        let t = w(text);
        let mut rc = RECT { left: 0, top: 0, right: width, bottom: 0 };
        DrawTextW(dc, t.as_ptr(), -1, &mut rc, INFO_FMT | DT_CALCRECT);
        let h = rc.bottom - rc.top;
        if draw {
            let mut at = RECT { left: 0, top: y0 + y, right: width, bottom: y0 + y + h };
            DrawTextW(dc, t.as_ptr(), -1, &mut at, INFO_FMT);
        }
        SelectObject(dc, old);
        y += h;
    }
    y
}

/// 文字用 width 的寬度排，需要多高
fn info_need(h: HWND, width: i32) -> i32 {
    unsafe {
        let dc = GetDC(h);
        let need = INFO.with(|c| info_flow(dc, &c.borrow(), width, 0, false, dpi_of(h)));
        ReleaseDC(h, dc);
        need
    }
}

/// 文字或大小變了：放得下就不要捲軸；放不下才顯示，文字改照扣掉捲軸的寬度排
unsafe fn info_sync(h: HWND) {
    let mut wr: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut wr);
    let (full, height) = (wr.right - wr.left, wr.bottom - wr.top);
    let mut need = info_need(h, full);
    let scrolls = need > height;
    if scrolls {
        need = info_need(h, full - GetSystemMetricsForDpi(SM_CXVSCROLL, dpi_of(h)));
    }
    let pos = INFO.with(|c| {
        let mut i = c.borrow_mut();
        i.content = need;
        i.scroll = i.scroll.clamp(0, (need - height).max(0));
        i.scroll
    });
    let mut si: SCROLLINFO = std::mem::zeroed();
    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
    si.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
    // 範圍是 0 的時候系統會把捲軸收起來
    si.nMax = if scrolls { need - 1 } else { 0 };
    si.nPage = if scrolls { height.max(0) as u32 } else { 0 };
    si.nPos = pos;
    SetScrollInfo(h, SB_VERT, &si, 1);
    InvalidateRect(h, null(), 1);
}

unsafe fn info_scroll_to(h: HWND, to: i32) {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    let pos = INFO.with(|c| {
        let mut i = c.borrow_mut();
        i.scroll = to.clamp(0, (i.content - rc.bottom).max(0));
        i.scroll
    });
    let mut si: SCROLLINFO = std::mem::zeroed();
    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
    si.fMask = SIF_POS;
    si.nPos = pos;
    SetScrollInfo(h, SB_VERT, &si, 1);
    InvalidateRect(h, null(), 0);
}

/// 右邊那一塊：文字要幾行給幾行，剩下的給預覽圖；文字多的時候預覽圖縮小讓出空間
fn layout_right() {
    with(|st| unsafe {
        let d = dpi_of(st.info);
        let s = |v: i32| sc(v, d);
        let need = info_need(st.info, s(INFO_W));
        let (ph, ih) = split_pane(s(PANE_H), s(PANE_GAP), s(PREVIEW_MAX), s(PREVIEW_MIN), need);
        MoveWindow(st.preview, s(PREVIEW_X), s(PANE_TOP), s(PREVIEW_W), ph, 1);
        MoveWindow(st.info, s(INFO_X), s(PANE_TOP) + ph + s(PANE_GAP), s(INFO_W), ih, 1);
        info_sync(st.info);
        InvalidateRect(st.preview, null(), 1);
    });
}

unsafe extern "system" fn info_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            // 先畫在記憶體裡再一次貼上去，捲動時不會閃
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, rc.right.max(1), rc.bottom.max(1));
            let old = SelectObject(mem, bmp as _);
            let p = crate::skin::pal();
            let b = CreateSolidBrush(p.bg);
            FillRect(mem, &rc, b);
            DeleteObject(b as _);
            SetBkMode(mem, TRANSPARENT as _);
            SetTextColor(mem, p.text);
            INFO.with(|c| {
                let i = c.borrow();
                info_flow(mem, &i, rc.right, -i.scroll, true, dpi_of(h));
            });
            BitBlt(dc, 0, 0, rc.right, rc.bottom, mem, 0, 0, SRCCOPY);
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            EndPaint(h, &ps);
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xffff) as u16 as i16 as i32;
            let now = INFO.with(|c| c.borrow().scroll);
            info_scroll_to(h, now - delta * sc(60, dpi_of(h)) / 120);
            0
        }
        WM_VSCROLL => {
            let mut si: SCROLLINFO = std::mem::zeroed();
            si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
            si.fMask = SIF_ALL;
            GetScrollInfo(h, SB_VERT, &mut si);
            let (line, page) = (sc(20, dpi_of(h)), si.nPage as i32);
            let to = match (wp & 0xffff) as i32 {
                SB_LINEUP => si.nPos - line,
                SB_LINEDOWN => si.nPos + line,
                SB_PAGEUP => si.nPos - page,
                SB_PAGEDOWN => si.nPos + page,
                SB_THUMBTRACK | SB_THUMBPOSITION => si.nTrackPos,
                SB_TOP => 0,
                SB_BOTTOM => si.nMax,
                _ => si.nPos,
            };
            info_scroll_to(h, to);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 搜尋框的子類別代號（和外觀用的那幾個分開）
const SEARCH_SUBCLASS: usize = 0x544C;

/// 在搜尋框裡按上下鍵、PageUp、PageDown：交給清單換選的那一個，不用先把游標移過去
unsafe extern "system" fn search_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    if msg == WM_KEYDOWN && [VK_UP, VK_DOWN, VK_PRIOR, VK_NEXT].contains(&(wp as u16)) {
        if let Some(list) = with(|st| st.list) {
            // 清單收到按鍵會自己送 LBN_SELCHANGE，右邊跟著換
            SendMessageW(list, WM_KEYDOWN, wp, lp);
        }
        return 0;
    }
    DefSubclassProc(h, msg, wp, lp)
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
                    fill_list(None);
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
                    fill_list(selected().map(|s| s.0));
                    show_selected();
                    status(&tr(if left.is_empty() { "tl.done" } else { "tl.bad_pack" }));
                    crate::skin::apply(h);
                    if let Some(info) = with(|st| st.info) {
                        crate::skin::theme_scrollbars(info);
                    }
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
                (IDC_SEARCH, EN_CHANGE) => {
                    // 邊打邊篩；原本選的那一個還在就繼續選它
                    fill_list(selected().map(|s| s.0));
                    show_selected();
                    if let Some((total, left)) = with(|st| (st.items.len(), st.shown.len())) {
                        if total > 0 {
                            status(&tr(if left == 0 { "tl.no_match" } else { "tl.note" }));
                        }
                    }
                }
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
        WM_MOUSEWHEEL => {
            // 焦點在搜尋框或清單時滾輪會送到這裡：游標在文字區上面就捲文字
            if let Some(info) = with(|st| st.info) {
                let pt = POINT { x: (lp & 0xffff) as u16 as i16 as i32, y: ((lp >> 16) & 0xffff) as u16 as i16 as i32 };
                let mut rc: RECT = std::mem::zeroed();
                GetWindowRect(info, &mut rc);
                if pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom {
                    return SendMessageW(info, WM_MOUSEWHEEL, wp, lp);
                }
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            WIN.store(0, Ordering::Relaxed);
            INFO.with(|c| {
                let mut i = c.borrow_mut();
                (i.font, i.bold) = (null_mut(), null_mut());
            });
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
    fn search_looks_at_name_author_tags_and_description() {
        let list = parse_index(INDEX, "zh-TW");
        // 沒打字、只有空白：全部列出來
        assert_eq!(filter(&list, ""), vec![0, 1]);
        assert_eq!(filter(&list, "  　"), vec![0, 1]);
        // 名稱、作者、標籤、說明、代號都找得到；英文不分大小寫
        assert_eq!(filter(&list, "貓耳"), vec![0]);
        assert_eq!(filter(&list, "格雷"), vec![0]);
        assert_eq!(filter(&list, "淺色"), vec![0]);
        assert_eq!(filter(&list, "海邊"), vec![0]);
        assert_eq!(filter(&list, "PLAIN"), vec![1]);
        assert_eq!(filter(&list, "NEKO"), vec![0]);
        // 好幾個字：每一個都要有（用半形或全形空白隔開）
        assert_eq!(filter(&list, "貓耳 深色"), vec![0]);
        assert_eq!(filter(&list, "貓耳　淺色"), vec![0]);
        assert!(filter(&list, "貓耳 plain").is_empty());
        assert!(filter(&list, "找不到的字").is_empty());
    }

    #[test]
    fn text_gets_the_room_it_needs_and_the_preview_gives_way() {
        // 平常（文字不多）：預覽圖用最大的高度，其餘給文字
        assert_eq!(split_pane(526, 8, 322, 150, 120), (322, 196));
        assert_eq!(split_pane(526, 8, 322, 150, 196), (322, 196));
        // 文字多幾行：預覽圖縮小，文字整段放得下
        assert_eq!(split_pane(526, 8, 322, 150, 240), (278, 240));
        assert_eq!(split_pane(526, 8, 322, 150, 368), (150, 368));
        // 再多：預覽圖不會小於下限，文字區拿到剩下的全部（這時才捲動）
        assert_eq!(split_pane(526, 8, 322, 150, 900), (150, 368));
        // 沒有文字
        assert_eq!(split_pane(526, 8, 322, 150, 0), (322, 196));
        // 兩塊加上間距永遠剛好是整塊的高度
        for need in [0, 50, 196, 197, 300, 368, 369, 5000] {
            let (p, t) = split_pane(526, 8, 322, 150, need);
            assert_eq!(p + 8 + t, 526, "{need}");
        }
    }

    #[test]
    fn tags_get_a_line_of_their_own() {
        let list = parse_index(INDEX, "zh-TW");
        // 標籤不接在作者那一行後面（接在後面會換行，第二行被說明切掉）
        assert_eq!(tags_text(&list[0]), "深色／淺色");
        assert!(tags_text(&list[1]).is_empty());
        let it = Item { updated: "2027-01-02".into(), size: 3 * 1024 * 1024, tags: vec!["深色".into(), "四季".into()], ..Default::default() };
        let meta = meta_line(&it);
        assert_eq!(meta, "2027-01-02　·　3.0 MB");
        assert!(!meta.contains("四季"));
    }

    #[test]
    fn preview_cache_name_changes_when_the_theme_is_updated() {
        let mut it = Item { id: "seasons".into(), preview: "themes/seasons/preview.jpg".into(), version: "1.0".into(), sha256: "5d04e970694d5157aa".into(), ..Default::default() };
        let v1 = preview_name(&it);
        assert_eq!(v1, "seasons-5d04e970.jpg");
        // 主題包換了（雜湊不同）：檔名不同，會重新下載預覽圖
        it.sha256 = "6f387f01b2b1ffee".into();
        assert_ne!(preview_name(&it), v1);
        // 清單沒有雜湊：用版本
        it.sha256.clear();
        assert_eq!(preview_name(&it), "seasons-1.0.jpg");
        it.version.clear();
        assert_eq!(preview_name(&it), "seasons.jpg");
        // 副檔名怪怪的一律當 jpg
        it.preview = "themes/seasons/preview.j/g".into();
        assert_eq!(preview_name(&it), "seasons.jpg");
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size_text(812345), "794 KB");
        assert_eq!(size_text(3 * 1024 * 1024 + 512 * 1024), "3.5 MB");
        assert_eq!(size_text(10), "1 KB");
    }
}
