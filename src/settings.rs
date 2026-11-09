//! 偏好設定視窗：介面由 mpv 的 option-info 自動產生。
//! mpv 新增或移除選項時，這裡不需要改程式就會跟著更新。

use crate::app::{hmain, mpv};
use crate::conf::{self, ConfFile};
use crate::lang::{self, tr, trf};
use crate::mpv::fmt_f64;
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SS_NOPREFIX: u32 = 0x80;
const SS_PATHELLIPSIS: u32 = 0x8000;

const CLASS: &str = "AmberPlayerSettings";
const IDC_CAT: u32 = 201;
const IDC_SEARCH: u32 = 202;
const IDC_LIST: u32 = 203;
const IDC_INFO: u32 = 204;
const IDC_FLAG: u32 = 205;
const IDC_COMBO: u32 = 206;
const IDC_EDIT: u32 = 207;
const IDC_APPLY: u32 = 208;
const IDC_SAVE: u32 = 209;
const IDC_RESET: u32 = 210;
const IDC_HELP: u32 = 211;
const IDC_STATUS: u32 = 212;

/// 下拉選單中「值」與「中文說明」的分隔
const SEP: &str = "　－　";

static HWND_SETTINGS: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    HWND_SETTINGS.load(Ordering::Relaxed) as HWND
}

/// 分類規則（代號對應語言檔 cat.<代號>）：結尾 * 表示前綴比對，其餘為完整名稱
const CATS: &[(&str, &[&str])] = &[
    ("play", &["start", "end", "length", "loop*", "speed", "pause", "keep-open*", "save-position-on-quit", "watch-later*",
        "resume-playback*", "playlist*", "shuffle", "ab-loop*", "hr-seek*", "chapter*", "rebase-start-time", "play-direction",
        "image-display-duration", "reset-on-next-file", "idle", "prefetch-playlist", "merge-files", "autoload-files",
        "directory-mode", "pitch-correction"]),
    ("video", &["vo", "hwdec*", "gpu-*", "vulkan-*", "d3d11*", "opengl-*", "video-*", "vd*", "vf", "deinterlace*", "scale*",
        "dscale*", "cscale*", "tscale*", "interpolation*", "dither*", "deband*", "tone-mapping*", "target-*", "hdr-*",
        "glsl-*", "icc-*", "correct-downscaling", "linear-*", "sigmoid-*", "brightness", "contrast", "saturation", "gamma",
        "hue", "panscan", "override-display-fps", "display-fps*", "framedrop", "libplacebo-*", "sws-*", "zimg-*",
        "temporal-dither*", "blend-subtitles", "background*", "fbo-format", "swapchain-depth", "vid", "vlang",
        "inverse-tone-mapping", "allow-delayed-peak-detect", "corner-rounding", "error-diffusion", "lut*", "image-lut*",
        "gamut-mapping-mode", "treat-srgb-as-power22", "native-fs", "vsync*", "video-sync*"]),
    ("audio", &["audio-*", "ao*", "volume*", "mute", "af", "alang", "aid", "replaygain*", "gapless-audio", "wasapi-*",
        "ad", "ad-*", "softvol*", "audio", "pipewire-*", "pulse-*", "openal-*"]),
    ("sub", &["sub-*", "sid", "slang", "secondary-*", "embeddedfonts", "stretch-image-subs-to-screen", "image-subs-*",
        "teletext-*", "subs-*", "sub", "blend-subtitles", "stretch-dvd-subs", "sub"]),
    ("osd", &["osd-*", "osc", "video-osd", "term-osd*", "load-osd-console", "load-stats-overlay", "load-select",
        "load-commands", "load-console", "load-positioning", "load-context-menu"]),
    ("window", &["fullscreen", "fs", "fs-*", "ontop*", "border", "title*", "geometry", "autofit*", "window-*", "keepaspect*",
        "force-window*", "snap-window", "cursor-autohide*", "screen*", "taskbar-progress", "focus-on*", "auto-window-resize",
        "hidpi-window-scale", "title-bar", "show-in-taskbar", "minimized", "maximized", "drag-and-drop", "backdrop-type",
        "window-corners", "window-affinity", "clipboard-*"]),
    ("shot", &["screenshot-*"]),
    ("net", &["cache*", "demuxer-*", "stream-*", "network-timeout", "user-agent", "referrer", "http-*", "tls-*",
        "ytdl*", "cookies*", "rtsp-*", "hls-*", "readahead*", "load-unsafe-playlists", "access-references"]),
    ("input", &["input-*", "native-keyrepeat", "load-auto-profiles"]),
    ("script", &["script*", "load-scripts", "osc", "ytdl-raw-options", "js-memory-report", "lua-*"]),
];

/// 不顯示（命令列專用或由琥珀影音管理）
const HIDDEN: &[&str] = &[
    "wid", "config", "config-dir", "include", "profile", "show-profile", "help", "h", "version", "v", "list-options",
    "list-properties", "list-protocols", "player-operation-mode", "dump-stats", "use-filedir-conf", "idle",
    "input-default-bindings", "input-vo-keyboard", "terminal",
];

fn cat_of(name: &str) -> usize {
    for (i, (_, pats)) in CATS.iter().enumerate() {
        for p in *pats {
            let hit = match p.strip_suffix('*') {
                Some(pre) => name.starts_with(pre),
                None => name == *p,
            };
            if hit {
                return i;
            }
        }
    }
    CATS.len() // 其他
}

struct Opt {
    name: String,
    /// 中文名稱（沒有翻譯時為空）
    cn: String,
    desc: String,
    typ: String,
    def: String,
    min: Option<f64>,
    max: Option<f64>,
    choices: Vec<String>,
    cat: usize,
}

struct St {
    win: HWND,
    cat: HWND,
    search: HWND,
    list: HWND,
    info: HWND,
    flag: HWND,
    combo: HWND,
    edit: HWND,
    apply: HWND,
    save: HWND,
    reset: HWND,
    help: HWND,
    status: HWND,
    font: HFONT,
    opts: Vec<Opt>,
    conf: ConfFile,
    confmap: HashMap<String, String>,
    sel: Option<usize>,
}

thread_local! {
    static ST: RefCell<Option<St>> = const { RefCell::new(None) };
}

/// 重入安全：若正在使用中（例如 SendMessage 觸發的通知）就略過
fn with<R>(f: impl FnOnce(&mut St) -> R) -> Option<R> {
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
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

fn load_opts() -> Vec<Opt> {
    let m = mpv();
    let names = m.get_node("options").unwrap_or_default();
    let mut v = Vec::new();
    for n in names.as_array() {
        let Some(name) = n.as_str() else { continue };
        if HIDDEN.contains(&name) {
            continue;
        }
        let info = m.get_node(&format!("option-info/{name}")).unwrap_or_default();
        let typ = info.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
        let def = info.get("default-value").map(|d| d.display()).unwrap_or_default();
        let choices = info
            .get("choices")
            .map(|c| c.as_array().iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();
        let tx = lang::opt(name);
        v.push(Opt {
            name: name.to_string(),
            cn: tx.as_ref().map(|t| t.name.clone()).unwrap_or_default(),
            desc: tx.as_ref().map(|t| t.desc.clone()).unwrap_or_default(),
            typ,
            def,
            min: info.get("min").and_then(|x| x.as_f64()),
            max: info.get("max").and_then(|x| x.as_f64()),
            choices,
            cat: cat_of(name),
        });
    }
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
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

/// 關閉設定視窗（切換語言時使用）
pub fn close() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            DestroyWindow(h);
        }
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
        let dpi = dpi_of(hmain());
        let cls = w(CLASS);
        let title = w(&tr("set.title"));
        let win = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(980, dpi),
            sc(660, dpi),
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_SETTINGS.store(win as isize, Ordering::Relaxed);
        let font = make_font(13, dpi, "Microsoft JhengHei UI");
        let tab = WS_TABSTOP;
        let cat = ctrl(win, "LISTBOX", "", tab | WS_VSCROLL | (LBS_NOTIFY as u32), WS_EX_CLIENTEDGE, IDC_CAT, font);
        let search = ctrl(win, "EDIT", "", tab | (ES_AUTOHSCROLL as u32), WS_EX_CLIENTEDGE, IDC_SEARCH, font);
        let cue = w(&tr("set.cue"));
        SendMessageW(search, EM_SETCUEBANNER, 1, cue.as_ptr() as isize);
        let list = ctrl(
            win,
            "SysListView32",
            "",
            tab | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
            WS_EX_CLIENTEDGE,
            IDC_LIST,
            font,
        );
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_GRIDLINES) as isize,
        );
        for (i, (key, wd)) in [("set.col_opt", 210), ("set.col_cn", 190), ("set.col_cur", 170), ("set.col_def", 140), ("set.col_type", 100)].iter().enumerate() {
            let name = tr(key);
            let t = w(&name);
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = sc(*wd, dpi);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let info = ctrl(win, "STATIC", &tr("set.hint"), SS_NOPREFIX, 0, IDC_INFO, font);
        let flag = ctrl(win, "BUTTON", &tr("set.flag"), tab | (BS_AUTOCHECKBOX as u32), 0, IDC_FLAG, font);
        let combo = ctrl(win, "COMBOBOX", "", tab | WS_VSCROLL | (CBS_DROPDOWN as u32) | (CBS_AUTOHSCROLL as u32), 0, IDC_COMBO, font);
        let edit = ctrl(win, "EDIT", "", tab | (ES_AUTOHSCROLL as u32), WS_EX_CLIENTEDGE, IDC_EDIT, font);
        let apply = ctrl(win, "BUTTON", &tr("set.apply"), tab | (BS_PUSHBUTTON as u32), 0, IDC_APPLY, font);
        let save = ctrl(win, "BUTTON", &tr("set.save"), tab | (BS_DEFPUSHBUTTON as u32), 0, IDC_SAVE, font);
        let reset = ctrl(win, "BUTTON", &tr("set.reset"), tab | (BS_PUSHBUTTON as u32), 0, IDC_RESET, font);
        let help = ctrl(win, "BUTTON", &tr("set.help"), tab | (BS_PUSHBUTTON as u32), 0, IDC_HELP, font);
        let status = ctrl(
            win,
            "STATIC",
            &trf("set.status", &[&lang::opt_count().to_string(), &conf::mpv_conf_path().display().to_string()]),
            SS_NOPREFIX | SS_PATHELLIPSIS,
            0,
            IDC_STATUS,
            font,
        );
        for (_, h) in [(0, flag), (0, combo), (0, edit)] {
            ShowWindow(h, SW_HIDE);
            EnableWindow(h, 0);
        }
        for b in [apply, save, reset, help] {
            EnableWindow(b, 0);
        }

        let mut names: Vec<String> = vec![tr("cat.all"), tr("cat.modified")];
        names.extend(CATS.iter().map(|(n, _)| tr(&format!("cat.{n}"))));
        names.push(tr("cat.other"));
        for n in names {
            let t = w(&n);
            SendMessageW(cat, LB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        SendMessageW(cat, LB_SETCURSEL, 0, 0);

        let conf = ConfFile::load(conf::mpv_conf_path());
        let confmap = conf.map();
        let st = St {
            win,
            cat,
            search,
            list,
            info,
            flag,
            combo,
            edit,
            apply,
            save,
            reset,
            help,
            status,
            font,
            opts: load_opts(),
            conf,
            confmap,
            sel: None,
        };
        ST.with(|c| *c.borrow_mut() = Some(st));
        relayout();
        with(fill);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn relayout() {
    // 先複製 HWND 再呼叫 MoveWindow，避免借用期間收到 WM_SIZE
    let Some((win, hs)) = with(|s| (s.win, [s.cat, s.search, s.list, s.info, s.flag, s.combo, s.edit, s.apply, s.save, s.reset, s.help, s.status])) else {
        return;
    };
    let [cat, search, list, info, flag, combo, edit, apply, save, reset, help, status] = hs;
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(win, &mut rc);
        let d = dpi_of(win);
        let (w, h) = (rc.right, rc.bottom);
        let p = sc(8, d);
        let catw = sc(140, d);
        let rowh = sc(26, d);
        let bottom_h = sc(200, d);
        let x1 = p + catw + p;
        let rw = (w - x1 - p).max(10);
        MoveWindow(cat, p, p, catw, h - p * 2 - sc(22, d), 1);
        MoveWindow(search, x1, p, rw, rowh, 1);
        let ly = p + rowh + p;
        let lh = (h - ly - bottom_h).max(10);
        MoveWindow(list, x1, ly, rw, lh, 1);
        let iy = ly + lh + p;
        MoveWindow(info, x1, iy, rw, sc(100, d), 1);
        let ey = iy + sc(104, d);
        MoveWindow(flag, x1, ey, rw, rowh, 1);
        MoveWindow(combo, x1, ey, rw, sc(300, d), 1);
        MoveWindow(edit, x1, ey, rw, rowh, 1);
        let by = ey + rowh + p;
        let bw = sc(100, d);
        let bh = sc(30, d);
        MoveWindow(apply, x1, by, bw, bh, 1);
        MoveWindow(save, x1 + bw + p, by, bw, bh, 1);
        MoveWindow(reset, x1 + (bw + p) * 2, by, bw, bh, 1);
        MoveWindow(help, x1 + rw - bw, by, bw, bh, 1);
        MoveWindow(status, p, h - sc(22, d), w - p * 2, sc(20, d), 1);
    }
}

fn cur_value(name: &str) -> String {
    mpv().get_str(&format!("options/{name}")).unwrap_or_default()
}

fn set_cell(list: HWND, row: i32, col: i32, text: &str) {
    let t = w(text);
    unsafe {
        let mut it: LVITEMW = std::mem::zeroed();
        it.iSubItem = col;
        it.pszText = t.as_ptr() as *mut u16;
        SendMessageW(list, LVM_SETITEMTEXTW, row as usize, &it as *const _ as isize);
    }
}

fn label(s: &St, i: usize) -> String {
    let o = &s.opts[i];
    if s.confmap.contains_key(&o.name) {
        format!("● {}", o.name)
    } else {
        o.name.clone()
    }
}

/// 依分類與搜尋字串重新填入清單
fn fill(s: &mut St) {
    unsafe {
        let catsel = SendMessageW(s.cat, LB_GETCURSEL, 0, 0) as i64;
        let q = get_text(s.search).to_lowercase();
        SendMessageW(s.list, WM_SETREDRAW, 0, 0);
        SendMessageW(s.list, LVM_DELETEALLITEMS, 0, 0);
        let mut row = 0i32;
        for i in 0..s.opts.len() {
            let o = &s.opts[i];
            let ok_cat = match catsel {
                0 | -1 => true,
                1 => s.confmap.contains_key(&o.name),
                c => o.cat == (c - 2) as usize,
            };
            let hit = q.is_empty()
                || o.name.to_lowercase().contains(&q)
                || o.cn.to_lowercase().contains(&q)
                || o.desc.to_lowercase().contains(&q);
            if !ok_cat || !hit {
                continue;
            }
            let t = w(&label(s, i));
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT | LVIF_PARAM;
            it.iItem = row;
            it.pszText = t.as_ptr() as *mut u16;
            it.lParam = i as isize;
            let r = SendMessageW(s.list, LVM_INSERTITEMW, 0, &it as *const _ as isize) as i32;
            set_cell(s.list, r, 1, &o.cn);
            set_cell(s.list, r, 2, &cur_value(&o.name));
            set_cell(s.list, r, 3, &o.def);
            set_cell(s.list, r, 4, &o.typ);
            row += 1;
        }
        SendMessageW(s.list, WM_SETREDRAW, 1, 0);
        InvalidateRect(s.list, null(), 1);
    }
    s.sel = None;
    show_editor(s, None);
}

fn find_row(s: &St, idx: usize) -> i32 {
    unsafe {
        let mut fi: LVFINDINFOW = std::mem::zeroed();
        fi.flags = LVFI_PARAM;
        fi.lParam = idx as isize;
        SendMessageW(s.list, LVM_FINDITEMW, usize::MAX, &fi as *const _ as isize) as i32
    }
}

fn update_row(s: &St, idx: usize) {
    let r = find_row(s, idx);
    if r >= 0 {
        set_cell(s.list, r, 0, &label(s, idx));
        set_cell(s.list, r, 2, &cur_value(&s.opts[idx].name));
    }
}

fn is_flag(o: &Opt) -> bool {
    o.typ == "Flag"
}

fn show_editor(s: &mut St, idx: Option<usize>) {
    unsafe {
        for h in [s.flag, s.combo, s.edit] {
            ShowWindow(h, SW_HIDE);
            EnableWindow(h, 0);
        }
        let on = idx.is_some() as i32;
        for b in [s.apply, s.save, s.reset, s.help] {
            EnableWindow(b, on);
        }
        let Some(i) = idx else {
            set_text(s.info, &tr("set.hint"));
            return;
        };
        let o = &s.opts[i];
        let cur = cur_value(&o.name);
        let title = if o.cn.is_empty() { o.name.clone() } else { format!("{}（{}）", o.cn, o.name) };
        let mut desc = format!("{title}　　{}", trf("set.type", &[&o.typ]));
        if let (Some(a), Some(b)) = (o.min, o.max) {
            desc.push_str(&format!("　{}", trf("set.range", &[&fmt_f64(a), &fmt_f64(b)])));
        }
        let def = if o.def.is_empty() { tr("set.empty") } else { o.def.clone() };
        desc.push_str(&format!("　{}", trf("set.default", &[&def])));
        if let Some(v) = s.confmap.get(&o.name) {
            desc.push_str(&format!("　｜　{}", trf("set.inconf", &[v])));
        }
        desc.push('\n');
        if o.desc.is_empty() {
            if o.cn.is_empty() {
                desc.push_str(&tr("set.no_desc"));
            }
        } else {
            desc.push_str(&o.desc);
        }
        set_text(s.info, &desc);
        let target = if is_flag(o) {
            SendMessageW(s.flag, BM_SETCHECK, if cur == "yes" { BST_CHECKED as usize } else { 0 }, 0);
            s.flag
        } else if !o.choices.is_empty() {
            SendMessageW(s.combo, CB_RESETCONTENT, 0, 0);
            let tx = lang::opt(&o.name);
            for c in &o.choices {
                let label = match tx.as_ref().and_then(|t| t.val(c)) {
                    Some(cn) => format!("{c}{SEP}{cn}"),
                    None => c.clone(),
                };
                let t = w(&label);
                SendMessageW(s.combo, CB_ADDSTRING, 0, t.as_ptr() as isize);
            }
            set_text(s.combo, &cur);
            s.combo
        } else {
            set_text(s.edit, &cur);
            s.edit
        };
        ShowWindow(target, SW_SHOW);
        EnableWindow(target, 1);
    }
}

fn editor_value(s: &St, o: &Opt) -> String {
    if is_flag(o) {
        let c = unsafe { SendMessageW(s.flag, BM_GETCHECK, 0, 0) } as u32;
        if c == BST_CHECKED { "yes" } else { "no" }.into()
    } else if !o.choices.is_empty() {
        // 下拉項目格式為「值　－　中文」，只取前面的值
        let t = get_text(s.combo);
        t.split(SEP).next().unwrap_or("").trim().to_string()
    } else {
        get_text(s.edit)
    }
}

fn apply(s: &mut St, save: bool) {
    let Some(i) = s.sel else { return };
    let name = s.opts[i].name.clone();
    let val = editor_value(s, &s.opts[i]);
    if let Err(e) = mpv().set_prop(&format!("options/{name}"), &val) {
        set_text(s.info, &trf("set.apply_fail", &[&name, &e]));
        return;
    }
    if save {
        s.conf.set(&name, &val);
        if let Err(e) = s.conf.save() {
            set_text(s.info, &trf("set.save_fail", &[&e.to_string()]));
            return;
        }
        s.confmap = s.conf.map();
    }
    update_row(s, i);
    show_editor(s, Some(i));
}

fn reset(s: &mut St) {
    let Some(i) = s.sel else { return };
    let name = s.opts[i].name.clone();
    let def = s.opts[i].def.clone();
    let _ = mpv().set_prop(&format!("options/{name}"), &def);
    s.conf.remove(&name);
    let _ = s.conf.save();
    s.confmap = s.conf.map();
    update_row(s, i);
    show_editor(s, Some(i));
}

fn on_select(s: &mut St) {
    let r = unsafe { SendMessageW(s.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize) } as i32;
    if r < 0 {
        return;
    }
    let idx = unsafe {
        let mut it: LVITEMW = std::mem::zeroed();
        it.mask = LVIF_PARAM;
        it.iItem = r;
        SendMessageW(s.list, LVM_GETITEMW, 0, &mut it as *mut _ as isize);
        it.lParam as usize
    };
    if idx < s.opts.len() && s.sel != Some(idx) {
        s.sel = Some(idx);
        show_editor(s, Some(idx));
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
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp as *mut MINMAXINFO);
            let d = dpi_of(h);
            mmi.ptMinTrackSize = POINT { x: sc(640, d), y: sc(460, d) };
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            0
        }
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match (id, code) {
                (IDC_SEARCH, EN_CHANGE) => {
                    with(fill);
                }
                (IDC_CAT, LBN_SELCHANGE) => {
                    with(fill);
                }
                (IDC_APPLY, _) => {
                    with(|s| apply(s, false));
                }
                (IDC_SAVE, _) | (1, _) => {
                    with(|s| apply(s, true));
                }
                (IDC_RESET, _) => {
                    with(reset);
                }
                (IDC_HELP, _) => {
                    if let Some(Some(n)) = with(|s| s.sel.map(|i| s.opts[i].name.clone())) {
                        shell_open(&format!("https://mpv.io/manual/stable/#options-{n}"), None);
                    }
                }
                (2, _) => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom == IDC_LIST as usize && hdr.code == LVN_ITEMCHANGED {
                let nm = &*(lp as *const NMLISTVIEW);
                if nm.uNewState & LVIS_SELECTED != 0 {
                    with(on_select);
                }
            }
            0
        }
        WM_DESTROY => {
            HWND_SETTINGS.store(0, Ordering::Relaxed);
            let old = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
            if let Some(s) = old {
                DeleteObject(s.font as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
