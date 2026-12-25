//! 「清除資料」視窗：快取、AI 快取、續播位置、最近播放、網址記錄、截圖。
//!
//! 只刪琥珀影音（mpv）自己產生的檔案：快取與續播位置看檔名格式，截圖在自己的設定資料夾以外時
//! 只挑檔名符合截圖範本的，而且一律移到資源回收筒。書籤、播放清單、設定不動。

use crate::app::hmain;
use crate::lang::{tr, trf};
use crate::app::mpv;
use crate::util::*;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerCleanup";
const IDC_CHECK0: u32 = 500;
const IDC_SIZE0: u32 = 520;
const IDC_SHOT_DIR: u32 = 540;
const IDC_CLEAR: u32 = 541;

static WIN: AtomicIsize = AtomicIsize::new(0);

pub fn hwnd() -> HWND {
    WIN.load(Ordering::Relaxed) as HWND
}

#[derive(Clone, Copy, PartialEq)]
enum What {
    Cache,
    Ai,
    Resume,
    Recent,
    Url,
    Shots,
}

/// （項目, 名稱鍵, 預設勾選）
const ITEMS: &[(What, &str, bool)] = &[
    (What::Cache, "cu.cache", true),
    (What::Ai, "cu.ai", false),
    (What::Resume, "cu.resume", false),
    (What::Recent, "cu.recent", false),
    (What::Url, "cu.url", false),
    (What::Shots, "cu.shots", false),
];

// ───────────── 找出要刪的檔案 ─────────────

/// mpv 選項指定的資料夾（展開 ~~/）
fn opt_dir(name: &str) -> Option<PathBuf> {
    let raw = mpv().get_str(name).filter(|s| !s.is_empty())?;
    let p = mpv().command_ret(&["expand-path", &raw])?.as_str()?.replace('/', "\\");
    let p = PathBuf::from(p);
    p.is_absolute().then_some(p)
}

fn files_in(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect()
}

fn name_of(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// dir 是不是設定資料夾底下、專門放這類檔案的子資料夾
fn own_dir(dir: &Path) -> bool {
    let low = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    let d = low(dir);
    [config_dir(), crate::appcfg::mpv_config_dir()].iter().any(|root| {
        d.strip_prefix(&format!("{}\\", low(root)))
            .is_some_and(|rel| !rel.split('\\').any(|s| s == "..") && !["backgrounds", "themes", "fonts", "shaders", "scripts", "script-opts", "playlists"].contains(&rel.split('\\').next().unwrap_or("")))
    })
}

/// 續播檔的檔名是 32 個十六進位字元
fn is_resume_name(n: &str) -> bool {
    n.len() == 32 && n.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 暫存資料夾裡以前執行留下的檔案（amber-xxx-程序編號）；一天內動過的可能還在用
fn is_old_temp(n: &str, age_secs: u64) -> bool {
    n.starts_with("amber-") && n.rsplit('-').next().is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())) && age_secs > 86400
}

fn cache_files() -> Vec<PathBuf> {
    let mut v = Vec::new();
    for (opt, prefix) in [("gpu-shader-cache-dir", "shader_"), ("icc-cache-dir", "")] {
        if let Some(d) = opt_dir(opt) {
            let own = own_dir(&d);
            v.extend(files_in(&d).into_iter().filter(|p| own || (!prefix.is_empty() && name_of(p).starts_with(prefix))));
        }
    }
    v
}

fn old_temps() -> Vec<PathBuf> {
    let now = std::time::SystemTime::now();
    std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| now.duration_since(t).ok()).map_or(0, |d| d.as_secs());
            is_old_temp(&e.file_name().to_string_lossy(), age)
        })
        .map(|e| e.path())
        .collect()
}

fn resume_files() -> Vec<PathBuf> {
    opt_dir("watch-later-dir").map(|d| files_in(&d).into_iter().filter(|p| is_resume_name(&name_of(p))).collect()).unwrap_or_default()
}

/// 截圖檔名範本切成固定文字（中間是可變的部分）；第一段與最後一段要對齊檔名頭尾
fn template_parts(t: &str) -> Vec<String> {
    let t = t.rsplit(['/', '\\']).next().unwrap_or("");
    let mut out = vec![String::new()];
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c != '%' {
            out.last_mut().unwrap().push(c);
            continue;
        }
        while it.peek().is_some_and(|c| *c == '#' || c.is_ascii_digit()) {
            it.next();
        }
        match it.next() {
            Some('%') => {
                out.last_mut().unwrap().push('%');
                continue;
            }
            // %wH、%tY：後面還有一個字
            Some('w' | 't') => {
                it.next();
            }
            // %X{…}、%{屬性}
            Some('{') => while it.next().is_some_and(|c| c != '}') {},
            Some('X') if it.peek() == Some(&'{') => while it.next().is_some_and(|c| c != '}') {},
            _ => {}
        }
        out.push(String::new());
    }
    out
}

fn matches_template(stem: &str, parts: &[String]) -> bool {
    // 固定文字太少（例如只有影片檔名）就分不出是不是截圖，不碰
    if parts.iter().flat_map(|p| p.chars()).filter(|c| c.is_alphanumeric()).count() < 3 {
        return false;
    }
    let (first, last) = (&parts[0], &parts[parts.len() - 1]);
    if parts.len() == 1 {
        return stem == first;
    }
    let Some(rest) = stem.strip_prefix(first.as_str()) else { return false };
    let Some(mut rest) = rest.strip_suffix(last.as_str()) else { return false };
    for p in &parts[1..parts.len() - 1] {
        match rest.find(p.as_str()) {
            Some(i) => rest = &rest[i + p.len()..],
            None => return false,
        }
    }
    true
}

fn shot_files() -> Vec<PathBuf> {
    let dir = PathBuf::from(crate::media::shot_dir());
    let own = own_dir(&dir);
    let parts = template_parts(&mpv().get_str("screenshot-template").unwrap_or_default());
    files_in(&dir)
        .into_iter()
        .filter(|p| {
            let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            ["png", "jpg", "jpeg", "webp", "jxl", "avif"].contains(&ext.as_str()) && (own || matches_template(&p.file_stem().unwrap_or_default().to_string_lossy(), &parts))
        })
        .collect()
}

// ───────────── 大小、數量 ─────────────

fn size_of(p: &Path) -> u64 {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size_of(&e.path())).sum(),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

fn size_text(b: u64) -> String {
    if b == 0 {
        "0 MB".into()
    } else if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / 1073741824.0)
    } else {
        format!("{:.1} MB", (b as f64 / 1048576.0).max(0.1))
    }
}

/// （有沒有東西, 顯示文字）
fn info(k: What) -> (bool, String) {
    let count = |n: usize| (n > 0, trf("cu.n", &[&n.to_string()]));
    match k {
        What::Cache => {
            let b: u64 = cache_files().iter().chain(&old_temps()).map(|p| size_of(p)).sum();
            (b > 0, size_text(b))
        }
        What::Ai => {
            let b = (crate::vocal::cache_mb() * 1048576.0) as u64;
            (b > 0, size_text(b))
        }
        What::Resume => count(resume_files().len()),
        What::Recent => count(crate::recent::list().len()),
        What::Url => count(crate::netui::history_len()),
        What::Shots => {
            let v = shot_files();
            let b = v.iter().map(|p| size_of(p)).sum();
            (!v.is_empty(), if v.is_empty() { trf("cu.n", &["0"]) } else { format!("{} · {}", trf("cu.n", &[&v.len().to_string()]), size_text(b)) })
        }
    }
}

// ───────────── 清除 ─────────────

/// 移到資源回收筒（磁碟沒有回收筒時 Windows 會先問）
fn recycle(owner: HWND, paths: &[PathBuf]) {
    use windows_sys::Win32::UI::Shell::*;
    if paths.is_empty() {
        return;
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.to_string_lossy().replace('/', "\\").encode_utf16());
        from.push(0);
    }
    from.push(0);
    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.hwnd = owner;
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING) as u16;
        SHFileOperationW(&mut op);
    }
}

fn clear(owner: HWND, k: What) {
    match k {
        // 正在使用的檔案刪不掉，會留著
        What::Cache => {
            for p in cache_files() {
                let _ = std::fs::remove_file(p);
            }
            for p in old_temps() {
                let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            }
        }
        What::Ai => crate::vocal::clear_cache(),
        What::Resume => {
            for p in resume_files() {
                let _ = std::fs::remove_file(p);
            }
        }
        What::Recent => crate::recent::clear(),
        What::Url => crate::netui::clear_history(),
        What::Shots => recycle(owner, &shot_files()),
    }
}

unsafe fn checked(h: HWND) -> Vec<usize> {
    (0..ITEMS.len()).filter(|i| SendMessageW(GetDlgItem(h, (IDC_CHECK0 + *i as u32) as i32), BM_GETCHECK, 0, 0) == 1).collect()
}

unsafe fn update_button(h: HWND) {
    windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(GetDlgItem(h, IDC_CLEAR as i32), !checked(h).is_empty() as i32);
}

/// 重新計算數量；空的項目不能勾
unsafe fn refresh(h: HWND) {
    for (i, (k, _, _)) in ITEMS.iter().enumerate() {
        let (has, text) = info(*k);
        let c = GetDlgItem(h, (IDC_CHECK0 + i as u32) as i32);
        if !has {
            SendMessageW(c, BM_SETCHECK, 0, 0);
        }
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(c, has as i32);
        set_text(GetDlgItem(h, (IDC_SIZE0 + i as u32) as i32), &text);
    }
    update_button(h);
}

unsafe fn run(h: HWND) {
    let sel = checked(h);
    if sel.is_empty() {
        return;
    }
    let mut list = String::new();
    for i in &sel {
        let (k, key, _) = ITEMS[*i];
        list.push_str(&format!("• {}（{}）\n", tr(key), info(k).1));
        if k == What::Shots {
            list.push_str(&format!("　　{}\n", trf("cu.shots_to", &[&crate::media::shot_dir()])));
        }
    }
    if msgbox(h, &trf("cu.confirm", &[&list]), MB_OKCANCEL | MB_ICONQUESTION | MB_DEFBUTTON2) != IDOK {
        return;
    }
    for i in &sel {
        clear(h, ITEMS[*i].0);
        SendMessageW(GetDlgItem(h, (IDC_CHECK0 + *i as u32) as i32), BM_SETCHECK, 0, 0);
    }
    refresh(h);
    // 還有剩的：正在使用中，或使用者在回收筒的提示按了取消
    let left: Vec<String> = sel.iter().filter(|i| info(ITEMS[**i].0).0).map(|i| tr(ITEMS[*i].1)).collect();
    let msg = if left.is_empty() { tr("cu.done") } else { trf("cu.left", &[&left.join("、")]) };
    msgbox(h, &msg, MB_ICONINFORMATION);
}

// ───────────── 視窗 ─────────────

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(proc_);
        wc.hInstance = hinst;
        wc.hIcon = LoadIconW(hinst, 1 as _);
        wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        wc.hbrBackground = (COLOR_BTNFACE + 1) as usize as HBRUSH;
        wc.lpszClassName = cls.as_ptr();
        RegisterClassExW(&wc);
    }
}

pub fn open() {
    unsafe {
        let old = hwnd();
        if !old.is_null() {
            refresh(old);
            SetForegroundWindow(old);
            return;
        }
        let d = dpi_of(hmain());
        let s = |v: i32| sc(v, d);
        let row = s(34);
        let n = ITEMS.len() as i32;
        let (cw, ch) = (s(500), s(20 + 30 + 10) + row * n + s(12 + 44 + 14 + 34 + 18));
        let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let mut wr = RECT { left: 0, top: 0, right: cw, bottom: ch };
        AdjustWindowRectEx(&mut wr, style, 0, 0);
        let (ww, wh) = (wr.right - wr.left, wr.bottom - wr.top);
        let mut pr: RECT = std::mem::zeroed();
        GetWindowRect(hmain(), &mut pr);
        let (x, y) = ((pr.left + pr.right - ww) / 2, ((pr.top + pr.bottom - wh) / 2).max(pr.top));
        let win = CreateWindowExW(0, w(CLASS).as_ptr(), w(&tr("cu.title")).as_ptr(), style, x, y, ww, wh, hmain(), null_mut(), GetModuleHandleW(null()), null());
        if win.is_null() {
            return;
        }
        WIN.store(win as isize, Ordering::Relaxed);
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(win, &mut rc);
        let cw = rc.right;
        let face = crate::theme::font_face(&crate::theme::cur());
        let font = make_font(15, d, face);
        let small = make_font(13, d, face);
        let pad = s(24);
        let mut y = s(20);
        let head = create_ctrl(win, "STATIC", &tr("cu.head"), 0, 0, 0, font);
        MoveWindow(head, pad, y, cw - pad * 2, s(30), 0);
        y += s(40);
        for (i, (_, key, on)) in ITEMS.iter().enumerate() {
            // BS_AUTOCHECKBOX
            let c = create_ctrl(win, "BUTTON", &tr(key), WS_TABSTOP | 0x0003, 0, IDC_CHECK0 + i as u32, font);
            MoveWindow(c, pad, y, cw - pad * 2 - s(170), s(28), 0);
            SendMessageW(c, BM_SETCHECK, *on as usize, 0);
            // SS_RIGHT | SS_CENTERIMAGE
            let z = create_ctrl(win, "STATIC", "", 0x0002 | 0x0200, 0, IDC_SIZE0 + i as u32, font);
            MoveWindow(z, cw - pad - s(165), y, s(165), s(28), 0);
            y += row;
        }
        y += s(12);
        let note = create_ctrl(win, "STATIC", &tr("cu.note"), 0, 0, 0, small);
        MoveWindow(note, pad, y, cw - pad * 2, s(44), 0);
        y += s(58);
        let (bh, bw) = (s(34), s(104));
        let b = create_ctrl(win, "BUTTON", &tr("shot.open_dir"), WS_TABSTOP, 0, IDC_SHOT_DIR, font);
        MoveWindow(b, pad, y, s(190), bh, 0);
        let go = create_ctrl(win, "BUTTON", &tr("cu.clear"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_CLEAR, font);
        MoveWindow(go, cw - pad - bw * 2 - s(8), y, bw, bh, 0);
        let c = create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP, 0, 2, font);
        MoveWindow(c, cw - pad - bw, y, bw, bh, 0);
        SetPropW(win, w("f1").as_ptr(), font as _);
        SetPropW(win, w("f2").as_ptr(), small as _);
        refresh(win);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match (wp & 0xffff) as u32 {
                2 => {
                    DestroyWindow(h);
                }
                IDC_CLEAR => run(h),
                IDC_SHOT_DIR => crate::media::open_shot_dir(),
                id if (IDC_CHECK0..IDC_CHECK0 + ITEMS.len() as u32).contains(&id) => update_button(h),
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
            for k in ["f1", "f2"] {
                let f = RemovePropW(h, w(k).as_ptr());
                if !f.is_null() {
                    DeleteObject(f as _);
                }
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template() {
        let ok = |t: &str, n: &str| matches_template(n, &template_parts(t));
        assert!(ok("mpv-shot%n", "mpv-shot0001"));
        assert!(ok("MPV-%P-N%n", "MPV-00_00_19.833-N0002"));
        assert!(!ok("MPV-%P-N%n", "家庭照片"));
        assert!(!ok("mpv-shot%n", "IMG_0001"));
        // 只有影片檔名、時間：分不出來就不刪
        assert!(!ok("%F-%n", "IMG-0001"));
        assert!(!ok("", "a"));
        assert!(ok("shots/%tY/shot-%#04n%%", "shot-0001%"));
        assert!(ok("cap-%{media-title}-%wH.%wM", "cap-片名-00.12"));
    }

    #[test]
    fn names() {
        assert!(is_resume_name("047FBEC79829BB76DC4EBDAD9DAD200B"));
        assert!(!is_resume_name("readme.txt"));
        assert!(is_old_temp("amber-dm-1234", 90000));
        assert!(!is_old_temp("amber-dm-1234", 60));
        assert!(!is_old_temp("amber-subs", 90000));
        assert!(!is_old_temp("other-1234", 90000));
    }

    #[test]
    fn own() {
        let c = config_dir();
        assert!(own_dir(&c.join("screenshots")));
        assert!(own_dir(&c.join("_cache").join("shader")));
        assert!(!own_dir(&c));
        assert!(!own_dir(&c.join("backgrounds")));
        assert!(!own_dir(&c.join("..").join("x")));
        assert!(!own_dir(Path::new("D:\\Pictures")));
    }
}
