//! 檔案關聯與副檔名圖示。
//!
//! 全部寫在 HKEY_CURRENT_USER（不需要系統管理員權限）：
//!   Software\Classes\琥珀影音.<ext>          ProgID：說明、DefaultIcon、開啟／加入清單指令
//!   Software\Classes\.<ext>\OpenWithProgids  讓「開啟檔案」清單出現琥珀影音
//!   Software\琥珀影音\Capabilities           讓「預設應用程式」看得到琥珀影音
//! Windows 10／11 不允許程式直接改預設程式（UserChoice 有雜湊保護），
//! 所以註冊後要請使用者在「預設應用程式」選琥珀影音，圖示就會顯示。

use crate::app::hmain;
use crate::lang::{tr, trf};
use crate::util::*;
use crate::{appcfg, theme};
use std::cell::RefCell;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// 支援的副檔名（唯一來源：開檔篩選、檔案關聯、圖示都以此為準；tools/make_icons.py 須同步）
pub const VIDEO: &[&str] = &[
    "mkv", "mk3d", "mp4", "m4v", "avi", "mov", "qt", "wmv", "asf", "flv", "f4v", "webm", "ts", "m2ts", "mts", "m2t",
    "tp", "trp", "mpg", "mpeg", "mpe", "m1v", "m2v", "vob", "rmvb", "rm", "3gp", "3g2", "ogv", "ogm", "mxf", "dv",
    "nut", "y4m", "wtv", "dvr-ms", "h264", "h265", "hevc", "ivf", "iso", "divx", "evo", "m2p", "dav",
];
pub const AUDIO: &[&str] = &[
    "mp3", "mp2", "mp1", "flac", "wav", "w64", "aiff", "aif", "m4a", "m4b", "aac", "ogg", "oga", "opus", "spx", "wma",
    "ape", "wv", "tta", "tak", "mpc", "ac3", "eac3", "dts", "thd", "mlp", "mka", "amr", "au", "caf", "dsf", "dff",
    "m4r", "weba", "mpa", "ra", "aifc",
];
pub const PLAYLIST: &[&str] = &["m3u", "m3u8", "pls", "cue"];
pub const SUBTITLE: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "vtt", "sup", "smi", "lrc", "ytt", "srv3"];
/// 網址通訊協定（網路攝影機、直播）：點 rtsp:// 連結或捷徑時用琥珀影音開啟
pub const PROTOCOLS: &[&str] = &["rtsp", "rtsps", "rtmp", "rtmps", "srt", "mms"];
/// 清單／設定裡的代號（加上「://」，才不會跟 .srt 字幕檔撞名）
const PROTO_KEYS: &[&str] = &["rtsp://", "rtsps://", "rtmp://", "rtmps://", "srt://", "mms://"];

fn pattern(list: &[&str]) -> String {
    list.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";")
}

/// 開檔視窗的「媒體檔案」篩選
pub fn media_filter() -> String {
    let mut v: Vec<&str> = Vec::new();
    v.extend(VIDEO);
    v.extend(AUDIO);
    v.extend(PLAYLIST);
    pattern(&v)
}

pub fn subtitle_filter() -> String {
    pattern(SUBTITLE)
}

const APP_KEY: &str = "Software\\AmberPlayer";
const CAP_KEY: &str = "Software\\AmberPlayer\\Capabilities";
/// 改名前（RsPlayer）寫入的登錄機碼，清除時一起移除
const OLD_NAME: &str = "RsPlayer";

fn all_exts() -> Vec<(&'static str, &'static str)> {
    let mut v = Vec::new();
    v.extend(VIDEO.iter().map(|e| (*e, "video")));
    v.extend(AUDIO.iter().map(|e| (*e, "audio")));
    v.extend(PLAYLIST.iter().map(|e| (*e, "playlist")));
    v.extend(SUBTITLE.iter().map(|e| (*e, "subtitle")));
    // 琥珀影音自己的主題包：點兩下就安裝主題
    v.push((crate::themepack::EXT, "theme"));
    v.extend(PROTO_KEYS.iter().map(|e| (*e, "protocol")));
    v
}

fn reg_get(path: &str, name: Option<&str>) -> Option<String> {
    let p = w(path);
    let n = name.map(w);
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ref().map_or(null(), |x| x.as_ptr()), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut size)
    };
    if r != 0 {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..len.min(buf.len())]))
}

/// 清單上顯示的名稱：副檔名「.mkv」、通訊協定「rtsp://」
fn label_of(ext: &str, kind: &str) -> String {
    if kind == "protocol" {
        ext.to_string()
    } else {
        format!(".{ext}")
    }
}

fn exe_path() -> String {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default()
}

fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "AmberPlayer.exe".into())
}

pub fn icons_root() -> PathBuf {
    exe_dir().join("icons")
}

pub fn icon_path(style: &str, ext: &str) -> PathBuf {
    icons_root().join(style).join(format!("{ext}.ico"))
}

/// 圖示風格（資料夾名稱, 顯示名稱）
pub fn styles() -> Vec<(String, String)> {
    let mut v = Vec::new();
    let lc = crate::lang::code();
    if let Ok(rd) = std::fs::read_dir(icons_root()) {
        for e in rd.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let id = e.file_name().to_string_lossy().into_owned();
            let mut name = id.clone();
            let mut name_lang = None;
            if let Ok(t) = std::fs::read_to_string(p.join("info.ini")) {
                for line in t.lines() {
                    let Some((k, val)) = line.split_once('=') else { continue };
                    let (k, val) = (k.trim(), val.trim().to_string());
                    if k == "name" {
                        name = val;
                    } else if k == format!("name.{lc}") {
                        name_lang = Some(val);
                    }
                }
            }
            v.push((id, name_lang.unwrap_or(name)));
        }
    }
    // 內建風格固定順序，其他依名稱排序
    let order = ["flat", "document", "dark", "gradient", "acg", "macos"];
    v.sort_by_key(|(id, _)| (order.iter().position(|o| o == id).unwrap_or(99), id.clone()));
    v
}

// ───────────── 登錄機碼 ─────────────

fn reg_set(path: &str, name: Option<&str>, value: &str) {
    let p = w(path);
    let n = name.map(w);
    let v = w(value);
    unsafe {
        let mut hk: HKEY = null_mut();
        if RegCreateKeyExW(HKEY_CURRENT_USER, p.as_ptr(), 0, null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, null(), &mut hk, null_mut()) == 0 {
            RegSetValueExW(
                hk,
                n.as_ref().map_or(null(), |x| x.as_ptr()),
                0,
                REG_SZ,
                v.as_ptr() as *const u8,
                (v.len() * 2) as u32,
            );
            RegCloseKey(hk);
        }
    }
}

fn reg_delete_tree(path: &str) {
    let p = w(path);
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, p.as_ptr());
        RegDeleteKeyW(HKEY_CURRENT_USER, p.as_ptr());
    }
}

fn reg_delete_value(path: &str, name: &str) {
    let (p, n) = (w(path), w(name));
    unsafe {
        RegDeleteKeyValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr());
    }
}

fn notify_shell() {
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as _, SHCNF_IDLIST, null(), null());
    }
}

/// 移除本程式寫入的所有關聯（包含改名前的 RsPlayer）
pub fn unregister_all() {
    for proto in PROTOCOLS {
        let key = format!("Software\\Classes\\{proto}");
        // 只移除自己寫的（別的播放器的關聯不動）
        let cmd = reg_get(&format!("{key}\\shell\\open\\command"), None).unwrap_or_default().to_lowercase();
        if cmd.contains(&exe_name().to_lowercase()) {
            reg_delete_tree(&key);
        }
    }
    reg_delete_tree("Software\\Classes\\AmberPlayer.Url");
    for (ext, kind) in all_exts() {
        if kind == "protocol" {
            continue;
        }
        for name in ["AmberPlayer", OLD_NAME] {
            reg_delete_tree(&format!("Software\\Classes\\{name}.{ext}"));
            reg_delete_value(&format!("Software\\Classes\\.{ext}\\OpenWithProgids"), &format!("{name}.{ext}"));
        }
    }
    reg_delete_tree(APP_KEY);
    reg_delete_tree(&format!("Software\\{OLD_NAME}"));
    reg_delete_tree(&format!("Software\\Classes\\Applications\\{}", exe_name()));
    reg_delete_tree("Software\\Classes\\Applications\\rsplayer.exe");
    reg_delete_value("Software\\RegisteredApplications", "AmberPlayer");
    reg_delete_value("Software\\RegisteredApplications", OLD_NAME);
    appcfg::update(|c| c.assoc.clear());
    notify_shell();
}

/// 註冊選取的副檔名（先清除舊的再寫入）
pub fn register(exts: &[String], style: &str) -> usize {
    unregister_all();
    let exe = exe_path();
    let app_cls = format!("Software\\Classes\\Applications\\{}", exe_name());
    reg_set(CAP_KEY, Some("ApplicationName"), &app_name());
    reg_set(CAP_KEY, Some("ApplicationDescription"), &tr("assoc.title"));
    reg_set(CAP_KEY, Some("ApplicationIcon"), &format!("\"{exe}\",0"));
    reg_set("Software\\RegisteredApplications", Some("AmberPlayer"), CAP_KEY);
    reg_set(&app_cls, Some("FriendlyAppName"), &app_name());
    reg_set(&format!("{app_cls}\\shell\\open\\command"), None, &format!("\"{exe}\" \"%1\""));
    let kinds = all_exts();
    let mut n = 0;
    for ext in exts {
        let Some((_, kind)) = kinds.iter().find(|(e, _)| *e == ext) else { continue };
        if *kind == "protocol" {
            register_protocol(ext.trim_end_matches("://"), &exe);
            n += 1;
            continue;
        }
        let progid = format!("AmberPlayer.{ext}");
        let base = format!("Software\\Classes\\{progid}");
        let type_label = tr(&format!("assoc.type_{kind}"));
        let friendly = if *kind == "theme" { tr("tp.filter") } else { trf("assoc.friendly", &[&ext.to_uppercase(), &type_label]) };
        reg_set(&base, None, &friendly);
        let ico = icon_path(style, ext);
        let icon = if ico.exists() { format!("\"{}\"", ico.display()) } else { format!("\"{exe}\",0") };
        reg_set(&format!("{base}\\DefaultIcon"), None, &icon);
        reg_set(&format!("{base}\\shell"), None, "open");
        reg_set(&format!("{base}\\shell\\open"), None, &tr("assoc.verb_open"));
        reg_set(&format!("{base}\\shell\\open\\command"), None, &format!("\"{exe}\" \"%1\""));
        // 「加入播放清單」對主題包沒有意義
        if *kind != "theme" {
            reg_set(&format!("{base}\\shell\\enqueue"), None, &tr("assoc.verb_enqueue"));
            reg_set(&format!("{base}\\shell\\enqueue\\command"), None, &format!("\"{exe}\" --enqueue \"%1\""));
        }
        reg_set(&format!("Software\\Classes\\.{ext}\\OpenWithProgids"), Some(&progid), "");
        reg_set(&format!("{CAP_KEY}\\FileAssociations"), Some(&format!(".{ext}")), &progid);
        reg_set(&format!("{app_cls}\\SupportedTypes"), Some(&format!(".{ext}")), "");
        n += 1;
    }
    appcfg::update(|c| {
        c.assoc = exts.join(",");
        c.icon_style = style.to_string();
    });
    notify_shell();
    n
}

/// rtsp:// 等網址：Software\Classes\rtsp（URL Protocol），並登記在 Capabilities\URLAssociations，
/// 讓「預設應用程式 › 依通訊協定選擇」看得到琥珀影音
fn register_protocol(proto: &str, exe: &str) {
    let cmd = format!("\"{exe}\" \"%1\"");
    let url_cls = "Software\\Classes\\AmberPlayer.Url";
    reg_set(url_cls, None, &tr("assoc.url_friendly"));
    reg_set(url_cls, Some("URL Protocol"), "");
    reg_set(&format!("{url_cls}\\DefaultIcon"), None, &format!("\"{exe}\",0"));
    reg_set(&format!("{url_cls}\\shell\\open\\command"), None, &cmd);
    let key = format!("Software\\Classes\\{proto}");
    reg_set(&key, None, &format!("URL:{} Protocol", proto.to_uppercase()));
    reg_set(&key, Some("URL Protocol"), "");
    reg_set(&format!("{key}\\DefaultIcon"), None, &format!("\"{exe}\",0"));
    reg_set(&format!("{key}\\shell\\open\\command"), None, &cmd);
    reg_set(&format!("{CAP_KEY}\\URLAssociations"), Some(proto), "AmberPlayer.Url");
}

pub fn open_default_apps() {
    shell_open("ms-settings:defaultapps?registeredAppUser=AmberPlayer", None);
}

// ───────────── 對話視窗 ─────────────

const CLASS: &str = "AmberPlayerAssoc";
const IDC_STYLE: u32 = 301;
const IDC_LIST: u32 = 302;
const IDC_SEL_VIDEO: u32 = 310;
const IDC_SEL_AUDIO: u32 = 311;
const IDC_SEL_PL: u32 = 312;
const IDC_SEL_NONE: u32 = 313;
const IDC_SEL_SUB: u32 = 314;
const IDC_SEL_PROTO: u32 = 315;
const IDC_APPLY: u32 = 320;
const IDC_REMOVE: u32 = 321;
const IDC_DEFAPPS: u32 = 322;
const IDC_CLOSE: u32 = 323;
const PREVIEW: &[&str] = &["mkv", "mp4", "avi", "mp3", "flac", "m3u8"];

static HWND_ASSOC: AtomicIsize = AtomicIsize::new(0);

struct Dlg {
    win: HWND,
    desc: HWND,
    lbl: HWND,
    combo: HWND,
    list: HWND,
    btns: Vec<HWND>,
    font: HFONT,
    styles: Vec<(String, String)>,
    imgl: HIMAGELIST,
    preview: Vec<HICON>,
}

thread_local! {
    static DLG: RefCell<Option<Dlg>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Dlg) -> R) -> Option<R> {
    DLG.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

pub fn hwnd() -> HWND {
    HWND_ASSOC.load(Ordering::Relaxed) as HWND
}

pub fn register_class(hinst: HINSTANCE) {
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

unsafe fn ctrl(parent: HWND, class: &str, text: &str, style: u32, ex: u32, id: u32, font: HFONT) -> HWND {
    let c = w(class);
    let t = w(text);
    let h = CreateWindowExW(
        ex,
        c.as_ptr(),
        t.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        0,
        0,
        10,
        10,
        parent,
        id as usize as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(h, WM_SETFONT, font as usize, 1);
    h
}

fn load_icon(path: &std::path::Path, px: i32) -> HICON {
    let p = w(&path.to_string_lossy());
    unsafe { LoadImageW(null_mut(), p.as_ptr(), IMAGE_ICON, px, px, LR_LOADFROMFILE) as HICON }
}

fn cur_style(d: &Dlg) -> String {
    let i = unsafe { SendMessageW(d.combo, CB_GETCURSEL, 0, 0) } as i64;
    d.styles.get(i.max(0) as usize).map(|s| s.0.clone()).unwrap_or_else(|| "flat".into())
}

/// 依目前風格重新載入清單圖示與預覽圖示
fn reload_icons(d: &mut Dlg) {
    let style = cur_style(d);
    let dpi = dpi_of(d.win);
    let small = sc(24, dpi);
    unsafe {
        let iml = ImageList_Create(small, small, ILC_COLOR32 | ILC_MASK, 40, 4);
        for (ext, kind) in all_exts() {
            // 網址和主題包沒有副檔名圖示：用程式圖示（每一列都要有圖示，不然後面的圖示會錯位）
            let ic = if kind == "protocol" || kind == "theme" {
                LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, small, small, 0) as HICON
            } else {
                load_icon(&icon_path(&style, ext), small)
            };
            ImageList_ReplaceIcon(iml, -1, ic);
            if !ic.is_null() {
                DestroyIcon(ic);
            }
        }
        let old = SendMessageW(d.list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, iml as isize) as HIMAGELIST;
        if old != 0 {
            ImageList_Destroy(old);
        }
        d.imgl = iml;
        for ic in d.preview.drain(..) {
            if !ic.is_null() {
                DestroyIcon(ic);
            }
        }
        let big = sc(64, dpi);
        d.preview = PREVIEW.iter().map(|e| load_icon(&icon_path(&style, e), big)).collect();
        InvalidateRect(d.list, null(), 1);
        InvalidateRect(d.win, null(), 1);
    }
}

fn set_check(list: HWND, i: usize, on: bool) {
    unsafe {
        let mut it: LVITEMW = std::mem::zeroed();
        it.stateMask = LVIS_STATEIMAGEMASK;
        it.state = (if on { 2 } else { 1 }) << 12;
        SendMessageW(list, LVM_SETITEMSTATE, i, &it as *const _ as isize);
    }
}

fn get_check(list: HWND, i: usize) -> bool {
    unsafe { (SendMessageW(list, LVM_GETITEMSTATE, i, LVIS_STATEIMAGEMASK as isize) as u32 >> 12) == 2 }
}

fn preview_rect(win: HWND) -> RECT {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(win, &mut rc) };
    let d = dpi_of(win);
    let p = sc(12, d);
    let top = p + sc(66, d) + sc(34, d);
    rect(p, top, rc.right - p, top + sc(88, d))
}

pub fn open_dialog() {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    if !icons_root().exists() {
        msgbox(hmain(), &trf("assoc.no_icons", &[&icons_root().display().to_string()]), MB_ICONWARNING);
    }
    unsafe {
        let dpi = dpi_of(hmain());
        let cls = w(CLASS);
        let title = w(&tr("assoc.title"));
        let win = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(820, dpi),
            sc(760, dpi),
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_ASSOC.store(win as isize, Ordering::Relaxed);
        let font = make_font(13, dpi, "Microsoft JhengHei UI");
        let desc = ctrl(win, "STATIC", &tr("assoc.desc"), 0x80, 0, 0, font);
        let lbl = ctrl(win, "STATIC", &tr("assoc.style"), 0x80 | 0x200, 0, 0, font); // SS_NOPREFIX | SS_CENTERIMAGE
        let combo = ctrl(win, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | (CBS_DROPDOWNLIST as u32), 0, IDC_STYLE, font);
        let list = ctrl(
            win,
            "SysListView32",
            "",
            WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS,
            WS_EX_CLIENTEDGE,
            IDC_LIST,
            font,
        );
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize,
        );
        for (i, (key, wd)) in [("assoc.col_ext", 180), ("assoc.col_type", 200)].iter().enumerate() {
            let t = w(&tr(key));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = sc(*wd, dpi);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let mut btns = Vec::new();
        for (id, key) in [
            (IDC_SEL_VIDEO, "assoc.sel_video"),
            (IDC_SEL_AUDIO, "assoc.sel_audio"),
            (IDC_SEL_PL, "assoc.sel_playlist"),
            (IDC_SEL_SUB, "assoc.sel_subtitle"),
            (IDC_SEL_PROTO, "assoc.sel_protocol"),
            (IDC_SEL_NONE, "assoc.sel_none"),
            (IDC_APPLY, "assoc.apply"),
            (IDC_REMOVE, "assoc.remove"),
            (IDC_DEFAPPS, "assoc.defapps"),
            (IDC_CLOSE, "assoc.close"),
        ] {
            let style = if id == IDC_APPLY { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON } as u32;
            btns.push(ctrl(win, "BUTTON", &tr(key), WS_TABSTOP | style, 0, id, font));
        }

        let styles = styles();
        let saved = appcfg::get();
        let mut sel = 0;
        for (i, (id, name)) in styles.iter().enumerate() {
            let t = w(name);
            SendMessageW(combo, CB_ADDSTRING, 0, t.as_ptr() as isize);
            if *id == saved.icon_style {
                sel = i;
            }
        }
        SendMessageW(combo, CB_SETCURSEL, sel, 0);

        // 清單項目；已註冊的打勾（第一次開啟時預設勾選影片）
        let registered: Vec<String> = saved.assoc.split(',').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect();
        for (i, (ext, kind)) in all_exts().iter().enumerate() {
            let t = w(&label_of(ext, kind));
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT | LVIF_IMAGE;
            it.iItem = i as i32;
            it.iImage = i as i32;
            it.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTITEMW, 0, &it as *const _ as isize);
            let k = w(&tr(&format!("assoc.type_{kind}")));
            let mut sub: LVITEMW = std::mem::zeroed();
            sub.iSubItem = 1;
            sub.pszText = k.as_ptr() as *mut u16;
            SendMessageW(list, LVM_SETITEMTEXTW, i, &sub as *const _ as isize);
            // 第一次開啟時預設勾選影片和主題包（主題包是自己的副檔名，不會搶到別的程式的檔案）
            let on = if registered.is_empty() { matches!(*kind, "video" | "theme") } else { registered.iter().any(|r| r == ext) };
            set_check(list, i, on);
        }

        let mut d = Dlg {
            win,
            desc,
            lbl,
            combo,
            list,
            btns,
            font,
            styles,
            imgl: 0,
            preview: Vec::new(),
        };
        reload_icons(&mut d);
        DLG.with(|c| *c.borrow_mut() = Some(d));
        relayout();
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn relayout() {
    let Some((win, desc, lbl, combo, list, btns)) = with(|d| (d.win, d.desc, d.lbl, d.combo, d.list, d.btns.clone())) else {
        return;
    };
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(win, &mut rc);
        let dd = dpi_of(win);
        let p = sc(12, dd);
        let w = rc.right - p * 2;
        MoveWindow(desc, p, p, w, sc(66, dd), 1);
        let y = p + sc(66, dd);
        MoveWindow(lbl, p, y, sc(110, dd), sc(28, dd), 1);
        MoveWindow(combo, p + sc(112, dd), y, sc(220, dd), sc(300, dd), 1);
        let pr = preview_rect(win);
        let bh = sc(30, dd);
        let rows_y = rc.bottom - p - bh * 2 - sc(8, dd);
        MoveWindow(list, p, pr.bottom + sc(8, dd), w, (rows_y - pr.bottom - sc(16, dd)).max(sc(80, dd)), 1);
        // 第一列：選取按鈕（5 個）；第二列：動作按鈕（4 個）
        let per = 5;
        let bw = (w - sc(8, dd) * (per - 1)) / per;
        for (i, b) in btns.iter().enumerate() {
            let row = (i as i32) / per;
            let col = (i as i32) % per;
            MoveWindow(*b, p + col * (bw + sc(8, dd)), rows_y + row * (bh + sc(8, dd)), bw, bh, 1);
        }
        InvalidateRect(win, null(), 1);
    }
}

unsafe fn paint(h: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let dc = BeginPaint(h, &mut ps);
    let r = preview_rect(h);
    let d = dpi_of(h);
    let c = theme::cur();
    let bg = CreateSolidBrush(c.panel_bg);
    FillRect(dc, &r, bg);
    DeleteObject(bg as _);
    DLG.with(|cell| {
        let Ok(g) = cell.try_borrow() else { return };
        let Some(dl) = g.as_ref() else { return };
        let n = dl.preview.len().max(1) as i32;
        let big = sc(64, d);
        let slot = (r.right - r.left) / n;
        for (i, ic) in dl.preview.iter().enumerate() {
            if ic.is_null() {
                continue;
            }
            let x = r.left + slot * i as i32 + (slot - big) / 2;
            let y = r.top + (r.bottom - r.top - big) / 2;
            DrawIconEx(dc, x, y, *ic, big, big, 0, null_mut(), DI_NORMAL);
        }
    });
    EndPaint(h, &ps);
}

fn select_kind(kind: Option<&str>) {
    with(|d| {
        for (i, (_, k)) in all_exts().iter().enumerate() {
            match kind {
                Some(want) if *k == want => set_check(d.list, i, true),
                None => set_check(d.list, i, false),
                _ => {}
            }
        }
    });
}

fn apply() {
    let Some((exts, style, style_name)) = with(|d| {
        let exts: Vec<String> = all_exts()
            .iter()
            .enumerate()
            .filter(|(i, _)| get_check(d.list, *i))
            .map(|(_, (e, _))| e.to_string())
            .collect();
        let style = cur_style(d);
        let name = d.styles.iter().find(|s| s.0 == style).map(|s| s.1.clone()).unwrap_or_default();
        (exts, style, name)
    }) else {
        return;
    };
    let n = register(&exts, &style);
    let r = msgbox(hwnd(), &trf("assoc.done", &[&n.to_string(), &style_name]), MB_YESNO | MB_ICONINFORMATION);
    if r == IDYES {
        open_default_apps();
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_SIZE => {
            relayout();
            0
        }
        WM_PAINT => {
            paint(h);
            0
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp as *mut MINMAXINFO);
            let d = dpi_of(h);
            mmi.ptMinTrackSize = POINT { x: sc(560, d), y: sc(560, d) };
            0
        }
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match (id, code) {
                (IDC_STYLE, CBN_SELCHANGE) => {
                    with(reload_icons);
                }
                (IDC_SEL_VIDEO, _) => select_kind(Some("video")),
                (IDC_SEL_AUDIO, _) => select_kind(Some("audio")),
                (IDC_SEL_PL, _) => select_kind(Some("playlist")),
                (IDC_SEL_SUB, _) => select_kind(Some("subtitle")),
                (IDC_SEL_PROTO, _) => select_kind(Some("protocol")),
                (IDC_SEL_NONE, _) => select_kind(None),
                (IDC_APPLY, _) | (1, _) => apply(),
                (IDC_REMOVE, _) => {
                    unregister_all();
                    select_kind(None);
                    msgbox(h, &tr("assoc.removed"), MB_ICONINFORMATION);
                }
                (IDC_DEFAPPS, _) => open_default_apps(),
                (IDC_CLOSE, _) | (2, _) => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            HWND_ASSOC.store(0, Ordering::Relaxed);
            let old = DLG.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
            if let Some(d) = old {
                for ic in d.preview {
                    if !ic.is_null() {
                        DestroyIcon(ic);
                    }
                }
                // ListView 銷毀時會一併釋放影像清單
                let _ = d.imgl;
                DeleteObject(d.font as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
