//! DLNA 媒體伺服器瀏覽器視窗。網路動作在背景執行緒，結果用 PostMessage 送回視窗。

use crate::app::{self, hmain};
use crate::lang::{tr, trf};
use crate::upnp::{self, Entry, Kind, Server};
use crate::util::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_RETURN};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerDlna";
const WM_DLNA: u32 = WM_APP + 20;
const IDC_PATH: u32 = 501;
const IDC_UP: u32 = 502;
const IDC_REFRESH: u32 = 503;
const IDC_LIST: u32 = 504;
const IDC_STATUS: u32 = 505;
const IDC_PLAY: u32 = 506;
const IDC_ENQUEUE: u32 = 507;
const IDC_PLAYALL: u32 = 508;

static HWND_DLNA: AtomicIsize = AtomicIsize::new(0);
/// 每次發出網路要求就加一，舊的結果直接丟棄
static GEN: AtomicU32 = AtomicU32::new(0);

pub fn hwnd() -> HWND {
    HWND_DLNA.load(Ordering::Relaxed) as HWND
}

enum Msg {
    Servers(u32, Vec<Server>),
    Entries(u32, Result<Vec<Entry>, String>),
}

struct Level {
    server: usize,
    id: String,
    title: String,
    entries: Vec<Entry>,
}

struct D {
    win: HWND,
    path: HWND,
    list: HWND,
    status: HWND,
    btns: Vec<HWND>,
    font: HFONT,
    servers: Vec<Server>,
    stack: Vec<Level>,
}

thread_local! {
    static ST: RefCell<Option<D>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut D) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn post(m: Msg) {
    let h = hwnd();
    let raw = Box::into_raw(Box::new(m));
    let ok = !h.is_null() && unsafe { PostMessageW(h, WM_DLNA, 0, raw as isize) } != 0;
    if !ok {
        // 視窗已關閉：回收記憶體
        drop(unsafe { Box::from_raw(raw) });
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
        let cls = w(CLASS);
        let title = w(&tr("dlna.title"));
        let win = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(720, d),
            sc(540, d),
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_DLNA.store(win as isize, Ordering::Relaxed);
        let font = make_font(13, d, "Microsoft JhengHei UI");
        let path = create_ctrl(win, "STATIC", "", 0x80 | 0x4000 | 0x200, 0, IDC_PATH, font); // SS_NOPREFIX|SS_ENDELLIPSIS|SS_CENTERIMAGE
        let list = create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, IDC_LIST, font);
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("dlna.col_name", 480), ("dlna.col_type", 120)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = sc(*wd, d);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let status = create_ctrl(win, "STATIC", "", 0x80 | 0x4000, 0, IDC_STATUS, font);
        let mut btns = Vec::new();
        for (id, key) in [
            (IDC_UP, "dlna.up"),
            (IDC_REFRESH, "dlna.refresh"),
            (IDC_PLAY, "dlna.play"),
            (IDC_ENQUEUE, "dlna.enqueue"),
            (IDC_PLAYALL, "dlna.play_all"),
            (2, "dlna.close"),
        ] {
            btns.push(create_ctrl(win, "BUTTON", &tr(key), WS_TABSTOP | (BS_PUSHBUTTON as u32), 0, id, font));
        }
        ST.with(|c| {
            *c.borrow_mut() = Some(D { win, path, list, status, btns, font, servers: Vec::new(), stack: Vec::new() })
        });
        relayout();
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
    discover();
}

fn relayout() {
    let Some((win, path, list, status, btns)) = with(|s| (s.win, s.path, s.list, s.status, s.btns.clone())) else { return };
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(win, &mut rc);
        let d = dpi_of(win);
        let p = sc(10, d);
        let bh = sc(30, d);
        let bw = sc(104, d);
        // 上方：上一層、重新搜尋、路徑
        MoveWindow(btns[0], p, p, bw, bh, 1);
        MoveWindow(btns[1], p + bw + sc(6, d), p, bw, bh, 1);
        let px = p + (bw + sc(6, d)) * 2 + sc(4, d);
        MoveWindow(path, px, p, rc.right - px - p, bh, 1);
        // 下方：狀態、播放按鈕
        let by = rc.bottom - p - bh;
        let mut x = rc.right - p;
        for b in btns[2..].iter().rev() {
            x -= bw;
            MoveWindow(*b, x, by, bw, bh, 1);
            x -= sc(6, d);
        }
        MoveWindow(status, p, by + sc(6, d), (x - p).max(10), sc(22, d), 1);
        let ly = p + bh + sc(8, d);
        MoveWindow(list, p, ly, rc.right - p * 2, (by - sc(8, d) - ly).max(40), 1);
    }
}

fn set_status(text: &str) {
    if let Some(h) = with(|s| s.status) {
        set_text(h, text);
    }
}

fn discover() {
    let g = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    set_status(&tr("dlna.searching"));
    std::thread::spawn(move || post(Msg::Servers(g, upnp::discover())));
}

fn browse(server: Server, id: String) {
    let g = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    set_status(&tr("dlna.loading"));
    std::thread::spawn(move || post(Msg::Entries(g, upnp::browse(&server, &id))));
}

fn kind_label(k: &Kind) -> String {
    tr(match k {
        Kind::Folder => "dlna.type_folder",
        Kind::Video => "dlna.type_video",
        Kind::Audio => "dlna.type_audio",
        Kind::Image => "dlna.type_image",
        Kind::Other => "dlna.type_other",
    })
}

/// 依目前層級重畫清單與路徑
fn refresh_view(s: &mut D) {
    unsafe {
        SendMessageW(s.list, WM_SETREDRAW, 0, 0);
        SendMessageW(s.list, LVM_DELETEALLITEMS, 0, 0);
        let rows: Vec<(String, String)> = match s.stack.last() {
            None => s.servers.iter().map(|x| (x.name.clone(), tr("dlna.type_server"))).collect(),
            Some(l) => l.entries.iter().map(|e| (e.title.clone(), kind_label(&e.kind))).collect(),
        };
        for (i, (name, kind)) in rows.iter().enumerate() {
            let t = w(name);
            let mut it: LVITEMW = std::mem::zeroed();
            it.mask = LVIF_TEXT;
            it.iItem = i as i32;
            it.pszText = t.as_ptr() as *mut u16;
            let r = SendMessageW(s.list, LVM_INSERTITEMW, 0, &it as *const _ as isize) as usize;
            let k = w(kind);
            let mut sub: LVITEMW = std::mem::zeroed();
            sub.iSubItem = 1;
            sub.pszText = k.as_ptr() as *mut u16;
            SendMessageW(s.list, LVM_SETITEMTEXTW, r, &sub as *const _ as isize);
        }
        SendMessageW(s.list, WM_SETREDRAW, 1, 0);
        InvalidateRect(s.list, null(), 1);
    }
    let mut crumbs = vec![tr("dlna.root")];
    if let Some(first) = s.stack.first() {
        crumbs.push(s.servers.get(first.server).map(|x| x.name.clone()).unwrap_or_default());
    }
    crumbs.extend(s.stack.iter().skip(1).map(|l| l.title.clone()));
    set_text(s.path, &crumbs.join(" › "));
    let status = match s.stack.last() {
        None if s.servers.is_empty() => tr("dlna.none"),
        None => trf("dlna.found", &[&s.servers.len().to_string()]),
        Some(l) => trf("dlna.items", &[&l.entries.len().to_string()]),
    };
    set_text(s.status, &status);
}

fn selected(list: HWND) -> Vec<usize> {
    let mut v = Vec::new();
    let mut i: isize = -1;
    loop {
        i = unsafe { SendMessageW(list, LVM_GETNEXTITEM, i as usize, LVNI_SELECTED as isize) } as isize;
        if i < 0 {
            break;
        }
        v.push(i as usize);
    }
    v
}

/// 開啟：伺服器／資料夾就進入，項目就播放
fn activate(index: usize) {
    let action = with(|s| match s.stack.last() {
        None => s.servers.get(index).cloned().map(|srv| {
            s.stack.push(Level { server: index, id: "0".into(), title: srv.name.clone(), entries: Vec::new() });
            (Some((srv, "0".to_string())), None)
        }),
        Some(l) => {
            let server = l.server;
            l.entries.get(index).cloned().map(|e| {
                if e.kind == Kind::Folder {
                    let srv = s.servers[server].clone();
                    s.stack.push(Level { server, id: e.id.clone(), title: e.title.clone(), entries: Vec::new() });
                    (Some((srv, e.id)), None)
                } else {
                    (None, Some(e))
                }
            })
        }
    })
    .flatten();
    match action {
        Some((Some((srv, id)), _)) => {
            with(refresh_view);
            browse(srv, id);
        }
        Some((None, Some(e))) => play(&[e], false),
        _ => {}
    }
}

fn go_up() {
    let changed = with(|s| {
        if s.stack.pop().is_some() {
            refresh_view(s);
            true
        } else {
            false
        }
    });
    if changed == Some(true) {
        GEN.fetch_add(1, Ordering::Relaxed);
    }
}

fn play(items: &[Entry], append: bool) {
    let list: Vec<(String, String)> = items.iter().filter_map(|e| e.url.clone().map(|u| (e.title.clone(), u))).collect();
    if !list.is_empty() {
        app::play_titled(&list, append);
    }
}

fn play_selected(append: bool) {
    let Some((items, single_folder)) = with(|s| {
        let sel = selected(s.list);
        match s.stack.last() {
            None => (Vec::new(), sel.first().copied()),
            Some(l) => {
                let items: Vec<Entry> = sel.iter().filter_map(|&i| l.entries.get(i).cloned()).collect();
                let folder = if items.len() == 1 && items[0].kind == Kind::Folder { sel.first().copied() } else { None };
                (items, folder)
            }
        }
    }) else {
        return;
    };
    if let Some(i) = single_folder {
        activate(i);
        return;
    }
    play(&items, append);
}

fn play_all() {
    if let Some(items) = with(|s| {
        s.stack
            .last()
            .map(|l| l.entries.iter().filter(|e| matches!(e.kind, Kind::Video | Kind::Audio)).cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    }) {
        play(&items, false);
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
            mmi.ptMinTrackSize = POINT { x: sc(560, d), y: sc(360, d) };
            0
        }
        WM_DLNA => {
            let m = *Box::from_raw(lp as *mut Msg);
            let cur = GEN.load(Ordering::Relaxed);
            match m {
                Msg::Servers(g, list) if g == cur => {
                    with(|s| {
                        s.servers = list;
                        s.stack.clear();
                        refresh_view(s);
                    });
                }
                Msg::Entries(g, res) if g == cur => {
                    with(|s| match res {
                        Ok(entries) => {
                            if let Some(l) = s.stack.last_mut() {
                                l.entries = entries;
                            }
                            refresh_view(s);
                        }
                        Err(e) => {
                            s.stack.pop();
                            refresh_view(s);
                            set_text(s.status, &trf("dlna.error", &[&e]));
                        }
                    });
                }
                _ => {}
            }
            0
        }
        WM_NOTIFY => {
            let hdr = &*(lp as *const NMHDR);
            if hdr.idFrom == IDC_LIST as usize {
                if hdr.code == NM_DBLCLK {
                    let nm = &*(lp as *const NMITEMACTIVATE);
                    if nm.iItem >= 0 {
                        activate(nm.iItem as usize);
                    }
                } else if hdr.code == LVN_KEYDOWN {
                    let kd = &*(lp as *const NMLVKEYDOWN);
                    if kd.wVKey == VK_BACK {
                        go_up();
                    } else if kd.wVKey == VK_RETURN {
                        play_selected(false);
                    }
                }
            }
            0
        }
        WM_COMMAND => {
            match loword(wp) {
                IDC_UP => go_up(),
                IDC_REFRESH => {
                    if with(|s| s.stack.is_empty()).unwrap_or(true) {
                        discover();
                    } else if let Some((srv, id)) = with(|s| s.stack.last().map(|l| (s.servers[l.server].clone(), l.id.clone()))).flatten() {
                        browse(srv, id);
                    }
                }
                IDC_PLAY | 1 => play_selected(false),
                IDC_ENQUEUE => play_selected(true),
                IDC_PLAYALL => play_all(),
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            HWND_DLNA.store(0, Ordering::Relaxed);
            GEN.fetch_add(1, Ordering::Relaxed);
            if let Some(s) = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                DeleteObject(s.font as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
