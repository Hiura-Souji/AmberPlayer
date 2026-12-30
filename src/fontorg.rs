//! 字型整理：找出重複字型（移到資源回收筒）、依字型內部名稱重新命名檔案、依廠商分類到子資料夾。
//! 先預覽，再執行；每次執行都會寫紀錄檔，可以復原（重複的字型在資源回收筒，可從那裡還原）。

use crate::app::hmain;
use crate::fontidx;
use crate::lang::{tr, trf};
use crate::util::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc", "otc"];
const LOG_PREFIX: &str = "_字型整理紀錄_";

const DEFAULT_RULES: &str = "\
# 琥珀影音字型分類規則：分類名稱=關鍵字1|關鍵字2|…
# 比對字型的各語言名稱、PostScript 名稱、製造商與版權字串，不分大小寫。
# 關鍵字前加 ^ 表示「名稱開頭是」。由上往下，第一個符合的分類為準。
# 「西文字型」是內建判斷（不含中日文字），沒有符合任何分類的歸到最後一行的「其他」。
華康=華康|华康|DynaComware|DynaLab|^DF|^DFP|^DFG|^DFKai
中國龍=中國龍|中国龙|China Dragon|^CD
書法家=書法家|书法家|Calligrapher
文鼎=文鼎|Arphic|^AR PL|^ARPL|^AR
王漢宗=王漢宗|王汉宗|WangHanZong|^wt0|^WCL-
方正=方正|Founder|^FZ
漢儀=漢儀|汉仪|Hanyi|^HY
蒙納=蒙納|蒙纳|Monotype|^M Hei|^M Yuen|^M Ming
思源・Noto=思源|Source Han|Noto Sans CJK|Noto Serif CJK|Noto Sans TC|Noto Sans SC|Noto Sans JP
微軟=Microsoft|微軟|微软|^Microsoft
蘋果=Apple Inc|PingFang|蘋方|苹方|冬青|Hiragino|ヒラギノ
日文字型=Fontworks|^FOT-|Morisawa|モリサワ|^A-OTF|Iwata|イワタ|Motoya|モトヤ|TypeBank|字游工房|Jiyukobo|Ryobi|リョービ|Kozuka|小塚|源ノ|Fontworks
獅尾・開源=獅尾|狮尾|jf open|jf-openhuninn|粉圓|霞鶩|霞鹜|LXGW|Klee|GenSen|源泉|源樣|源様|GenYo|GenJyuu|源柔|Iansui|芫荽
其他（魔改／自製）=
";

fn rules_path() -> PathBuf {
    config_dir().join("fontcat.txt")
}

/// （分類, 關鍵字）；第一次使用時寫出預設規則
fn rules() -> Vec<(String, Vec<String>)> {
    let p = rules_path();
    if !p.exists() {
        let _ = std::fs::write(&p, [&[0xEF, 0xBB, 0xBF][..], DEFAULT_RULES.replace('\n', "\r\n").as_bytes()].concat());
    }
    let text = std::fs::read_to_string(&p).unwrap_or_else(|_| DEFAULT_RULES.into());
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}'))
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.split('|').map(|x| x.to_lowercase()).filter(|x| !x.trim().is_empty()).collect()))
        .collect()
}

#[derive(Clone)]
struct Item {
    path: PathBuf,
    size: u64,
    /// 顯示名稱（繁中優先）
    name: String,
    category: String,
    /// 重複的話：保留的那個檔案
    dup_of: Option<usize>,
    /// 預計的新路徑（None＝不動）
    target: Option<PathBuf>,
}

// ───────────── 分析 ─────────────

const LANG_ORDER: &[u16] = &[0x0404, 0x0C04, 0x1404, 0x0804, 0x1004, 0x0411, 0x0412, 0x0409];

fn pick_name(recs: &[(u16, u16, u16, String)], nid: u16) -> Option<String> {
    for l in LANG_ORDER {
        if let Some(r) = recs.iter().find(|r| r.0 == 3 && r.1 == *l && r.2 == nid && !r.3.is_empty()) {
            return Some(r.3.clone());
        }
    }
    recs.iter().find(|r| r.2 == nid && !r.3.is_empty()).map(|r| r.3.clone())
}

/// 顯示名稱：完整名稱（含粗細），沒有就用家族名＋樣式
fn display_name(recs: &[(u16, u16, u16, String)]) -> String {
    pick_name(recs, 4)
        .or_else(|| {
            let fam = pick_name(recs, 16).or_else(|| pick_name(recs, 1))?;
            let sub = pick_name(recs, 17).or_else(|| pick_name(recs, 2)).unwrap_or_default();
            Some(if sub.is_empty() || sub.eq_ignore_ascii_case("regular") { fam } else { format!("{fam} {sub}") })
        })
        .unwrap_or_default()
}

fn has_cjk(path: &Path, face: u32) -> bool {
    let f = fontidx::Face { path: path.to_path_buf(), index: face, names: Vec::new(), system: false };
    match fontidx::charset(&f) {
        Some(cs) => fontidx::covers(&cs, '中') || fontidx::covers(&cs, 'あ') || fontidx::covers(&cs, '한'),
        None => true,
    }
}

fn categorize(recs: &[(u16, u16, u16, String)], path: &Path, rules: &[(String, Vec<String>)]) -> String {
    // 比對：名稱（1,2,4,6,16）、製造商（8）、版權（0）、設計師（9）
    let texts: Vec<String> = recs.iter().filter(|r| matches!(r.2, 0 | 1 | 4 | 6 | 8 | 9 | 16)).map(|r| r.3.to_lowercase()).collect();
    let fname = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    for (cat, keys) in rules {
        if keys.is_empty() {
            continue;
        }
        let hit = keys.iter().any(|k| match k.strip_prefix('^') {
            Some(p) => texts.iter().chain(std::iter::once(&fname)).any(|t| t.starts_with(p)),
            None => texts.iter().any(|t| t.contains(k.as_str())),
        });
        if hit {
            return cat.clone();
        }
    }
    if !has_cjk(path, 0) {
        return tr("fo.cat_latin");
    }
    rules.last().map(|r| r.0.clone()).filter(|_| rules.last().is_some_and(|r| r.1.is_empty())).unwrap_or_else(|| tr("fo.cat_other"))
}

/// 檔名不能用的字元換成全形
fn sanitize(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| match c {
            '\\' => '＼',
            '/' => '／',
            ':' => '：',
            '*' => '＊',
            '?' => '？',
            '"' => '＂',
            '<' => '＜',
            '>' => '＞',
            '|' => '｜',
            c if (c as u32) < 32 => ' ',
            c => c,
        })
        .collect();
    let t = t.trim().trim_end_matches('.').to_string();
    t.chars().take(120).collect()
}

fn hash_file(p: &Path) -> u64 {
    // FNV-1a 64
    let mut h: u64 = 0xcbf29ce484222325;
    let Ok(mut f) = std::fs::File::open(p) else { return 0 };
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match f.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                for b in &buf[..n] {
                    h ^= *b as u64;
                    h = h.wrapping_mul(0x100000001b3);
                }
            }
        }
    }
    h
}

#[derive(Clone, Copy)]
struct Opts {
    dedupe: bool,
    rename: bool,
    classify: bool,
    /// PostScript 名稱與版本相同也視為重複
    same_name: bool,
}

fn analyze(root: &Path, o: Opts, progress: &dyn Fn(usize, usize)) -> Vec<Item> {
    let mut files = Vec::new();
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| FONT_EXTS.contains(&x.to_string_lossy().to_ascii_lowercase().as_str())) {
                    out.push(p);
                }
            }
        }
    }
    walk(root, &mut files);
    files.sort();
    let rules = rules();
    let total = files.len();
    let mut items: Vec<Item> = Vec::new();
    let mut ident: Vec<String> = Vec::new();
    for (i, p) in files.iter().enumerate() {
        if i % 20 == 0 {
            progress(i, total);
        }
        let recs = fontidx::read_name_records(p, 0);
        let name = display_name(&recs);
        let faces = fontidx::face_count(p);
        let ps = pick_name(&recs, 6).unwrap_or_default();
        let ver = pick_name(&recs, 5).unwrap_or_default();
        ident.push(if ps.is_empty() { String::new() } else { format!("{ps}|{ver}|{faces}") });
        items.push(Item {
            path: p.clone(),
            size: std::fs::metadata(p).map(|m| m.len()).unwrap_or(0),
            category: categorize(&recs, p, &rules),
            name,
            dup_of: None,
            target: None,
        });
    }
    // 重複：內容完全相同（先比大小再比雜湊）；選項：名稱＋版本相同
    if o.dedupe {
        let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, it) in items.iter().enumerate() {
            by_size.entry(it.size).or_default().push(i);
        }
        let mut seen: HashMap<(u64, u64), usize> = HashMap::new();
        for (_, idxs) in by_size.iter().filter(|(_, v)| v.len() > 1) {
            for &i in idxs {
                let h = hash_file(&items[i].path);
                match seen.get(&(items[i].size, h)) {
                    Some(&k) => items[i].dup_of = Some(k),
                    None => {
                        seen.insert((items[i].size, h), i);
                    }
                }
            }
        }
        if o.same_name {
            let mut first: HashMap<String, usize> = HashMap::new();
            for i in 0..items.len() {
                if items[i].dup_of.is_some() || ident[i].is_empty() {
                    continue;
                }
                match first.get(&ident[i]) {
                    Some(&k) => items[i].dup_of = Some(k),
                    None => {
                        first.insert(ident[i].clone(), i);
                    }
                }
            }
        }
    }
    // 新路徑
    let mut taken: HashMap<String, usize> = HashMap::new();
    for it in items.iter().filter(|it| it.dup_of.is_none()) {
        taken.insert(it.path.to_string_lossy().to_lowercase(), 1);
    }
    for it in items.iter_mut() {
        if it.dup_of.is_some() {
            continue;
        }
        let ext = it.path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let dir = if o.classify { root.join(sanitize(&it.category)) } else { it.path.parent().unwrap_or(root).to_path_buf() };
        let stem = if o.rename && !it.name.is_empty() { sanitize(&it.name) } else { it.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default() };
        let mut cand = dir.join(format!("{stem}.{ext}"));
        if cand.to_string_lossy().eq_ignore_ascii_case(&it.path.to_string_lossy()) {
            continue;
        }
        let mut n = 2;
        while taken.contains_key(&cand.to_string_lossy().to_lowercase()) || (cand.exists() && !cand.to_string_lossy().eq_ignore_ascii_case(&it.path.to_string_lossy())) {
            cand = dir.join(format!("{stem} ({n}).{ext}"));
            n += 1;
        }
        taken.remove(&it.path.to_string_lossy().to_lowercase());
        taken.insert(cand.to_string_lossy().to_lowercase(), 1);
        it.target = Some(cand);
    }
    progress(total, total);
    items
}

// ───────────── 執行／復原 ─────────────

/// 移到資源回收筒
fn recycle(paths: &[PathBuf]) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    if paths.is_empty() {
        return true;
    }
    let mut from: Vec<u16> = Vec::new();
    for p in paths {
        from.extend(p.to_string_lossy().encode_utf16());
        from.push(0);
    }
    from.push(0);
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.hwnd = hwnd();
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
    unsafe { SHFileOperationW(&mut op) == 0 }
}

fn execute(root: &Path, items: &[Item]) -> (usize, usize, Vec<String>) {
    let stamp = {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        t.to_string()
    };
    let mut log = String::new();
    let mut errs = Vec::new();
    let dups: Vec<PathBuf> = items.iter().filter(|i| i.dup_of.is_some()).map(|i| i.path.clone()).collect();
    for i in items.iter().filter(|i| i.dup_of.is_some()) {
        log.push_str(&format!("RECYCLE\t{}\r\n", i.path.display()));
    }
    let recycled = if recycle(&dups) { dups.len() } else {
        errs.push(tr("fo.recycle_fail"));
        0
    };
    let mut moved = 0;
    for it in items.iter().filter(|i| i.dup_of.is_none()) {
        let Some(t) = &it.target else { continue };
        if let Some(d) = t.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        match std::fs::rename(&it.path, t) {
            Ok(_) => {
                moved += 1;
                log.push_str(&format!("MOVE\t{}\t{}\r\n", it.path.display(), t.display()));
            }
            Err(e) => errs.push(format!("{}：{e}", it.path.display())),
        }
    }
    // 移空的子資料夾
    prune(root);
    let _ = std::fs::write(root.join(format!("{LOG_PREFIX}{stamp}.txt")), [&[0xEF, 0xBB, 0xBF][..], log.as_bytes()].concat());
    (recycled, moved, errs)
}

fn prune(d: &Path) {
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            if e.path().is_dir() {
                prune(&e.path());
                let _ = std::fs::remove_dir(e.path());
            }
        }
    }
}

/// 用最新的紀錄檔把改名／移動還原（回收的請從資源回收筒還原）
fn undo(root: &Path) -> Result<usize, String> {
    let mut logs: Vec<PathBuf> = std::fs::read_dir(root)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(LOG_PREFIX)))
        .collect();
    logs.sort();
    let log = logs.pop().ok_or_else(|| tr("fo.no_log"))?;
    let text = std::fs::read_to_string(&log).map_err(|e| e.to_string())?;
    let mut n = 0;
    for line in text.lines().rev() {
        let p: Vec<&str> = line.trim_start_matches('\u{feff}').split('\t').collect();
        if p.len() == 3 && p[0] == "MOVE" {
            if let Some(d) = Path::new(p[1]).parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if std::fs::rename(p[2], p[1]).is_ok() {
                n += 1;
            }
        }
    }
    let _ = std::fs::rename(&log, log.with_extension("undone.txt"));
    prune(root);
    Ok(n)
}

// ───────────── 視窗 ─────────────

const CLASS: &str = "AmberPlayerFontOrg";
const WM_PROG: u32 = WM_APP + 74;
const WM_DONE: u32 = WM_APP + 75;
const IDC_DIR: u32 = 100;
const IDC_BROWSE: u32 = 101;
const IDC_DEDUPE: u32 = 102;
const IDC_RENAME: u32 = 103;
const IDC_CLASSIFY: u32 = 104;
const IDC_SAMENAME: u32 = 105;
const IDC_PREVIEW: u32 = 106;
const IDC_RUN: u32 = 107;
const IDC_UNDO: u32 = 108;
const IDC_RULES: u32 = 109;
const IDC_LIST: u32 = 110;
const IDC_STATUS: u32 = 111;

struct S {
    dir: HWND,
    checks: [HWND; 4],
    list: HWND,
    status: HWND,
    font: HFONT,
    items: Vec<Item>,
    root: PathBuf,
    busy: bool,
}

thread_local! {
    static ST: RefCell<Option<S>> = const { RefCell::new(None) };
}
static HWND_FO: AtomicIsize = AtomicIsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);

pub fn hwnd() -> HWND {
    HWND_FO.load(Ordering::Relaxed) as HWND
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
        let mut rc = RECT { left: 0, top: 0, right: s(820), bottom: s(560) };
        windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        let win = CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&tr("fo.title")).as_ptr(),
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
        HWND_FO.store(win as isize, Ordering::Relaxed);
        let font = make_font(14, d, crate::theme::font_face(&crate::theme::cur()));
        let put = |h: HWND, x: i32, y: i32, cx: i32, cy: i32| {
            MoveWindow(h, s(x), s(y), s(cx), s(cy), 0);
            h
        };
        let first = crate::appcfg::get().font_dirs.split(';').map(|x| x.trim().to_string()).find(|x| !x.is_empty()).unwrap_or_default();
        put(create_ctrl(win, "STATIC", &tr("fo.folder"), 0, 0, 0, font), 16, 16, 90, 24);
        let dir = put(create_ctrl(win, "EDIT", &first, WS_TABSTOP | 0x80, WS_EX_CLIENTEDGE, IDC_DIR, font), 106, 12, 600, 30);
        put(create_ctrl(win, "BUTTON", "…", WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_BROWSE, font), 712, 12, 92, 30);
        let mut checks = [null_mut(); 4];
        for (i, (id, k, on)) in [(IDC_DEDUPE, "fo.dedupe", true), (IDC_RENAME, "fo.rename", true), (IDC_CLASSIFY, "fo.classify", true), (IDC_SAMENAME, "fo.same_name", false)].iter().enumerate() {
            let x = 16 + (i as i32 % 2) * 400;
            let y = 52 + (i as i32 / 2) * 28;
            let c = put(create_ctrl(win, "BUTTON", &tr(k), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, *id, font), x, y, 390, 26);
            SendMessageW(c, BM_SETCHECK, *on as usize, 0);
            checks[i] = c;
        }
        let list = put(
            create_ctrl(win, "SysListView32", "", WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS, WS_EX_CLIENTEDGE, IDC_LIST, font),
            16,
            114,
            788,
            336,
        );
        SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as isize);
        for (i, (k, wd)) in [("fo.col_file", 250), ("fo.col_action", 90), ("fo.col_new", 300), ("fo.col_cat", 130)].iter().enumerate() {
            let t = w(&tr(k));
            let mut col: LVCOLUMNW = std::mem::zeroed();
            col.mask = LVCF_TEXT | LVCF_WIDTH;
            col.cx = s(*wd);
            col.pszText = t.as_ptr() as *mut u16;
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &col as *const _ as isize);
        }
        let status = put(create_ctrl(win, "STATIC", &tr("fo.hint"), 0x80, 0, IDC_STATUS, font), 16, 456, 788, 44);
        put(create_ctrl(win, "BUTTON", &tr("fo.preview"), WS_TABSTOP | BS_DEFPUSHBUTTON as u32, 0, IDC_PREVIEW, font), 16, 510, 120, 34);
        put(create_ctrl(win, "BUTTON", &tr("fo.run"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_RUN, font), 142, 510, 120, 34);
        put(create_ctrl(win, "BUTTON", &tr("fo.undo"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_UNDO, font), 268, 510, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr("fo.rules"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_RULES, font), 424, 510, 150, 34);
        put(create_ctrl(win, "BUTTON", &tr("dlna.close"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, 2, font), 704, 510, 100, 34);
        ST.with(|c| *c.borrow_mut() = Some(S { dir, checks, list, status, font, items: Vec::new(), root: PathBuf::new(), busy: false }));
        crate::skin::apply(win);
        crate::skin::show_ready(win);
    }
}

fn status(t: &str) {
    if let Some(h) = with(|s| s.status) {
        set_text(h, t);
    }
}

fn opts() -> Opts {
    let c = with(|s| s.checks).unwrap_or([null_mut(); 4]);
    let on = |h: HWND| unsafe { SendMessageW(h, BM_GETCHECK, 0, 0) } == 1;
    Opts { dedupe: on(c[0]), rename: on(c[1]), classify: on(c[2]), same_name: on(c[3]) }
}

/// 系統字型資料夾不可以整理
fn forbidden(p: &Path) -> bool {
    let s = p.to_string_lossy().to_lowercase();
    fontidx::system_dirs().iter().any(|d| s.starts_with(&d.to_string_lossy().to_lowercase())) || s.trim_end_matches('\\').len() <= 3
}

fn preview() {
    let Some((dir, busy)) = with(|s| (get_text(s.dir), s.busy)) else { return };
    if busy {
        return;
    }
    let root = PathBuf::from(dir.trim());
    if !root.is_dir() {
        status(&tr("fo.bad_dir"));
        return;
    }
    if forbidden(&root) {
        status(&tr("fo.forbidden"));
        return;
    }
    let o = opts();
    let g = GEN.fetch_add(1, Ordering::AcqRel) + 1;
    with(|s| {
        s.busy = true;
        s.root = root.clone();
    });
    let h = hwnd() as isize;
    std::thread::spawn(move || {
        let prog = |i: usize, n: usize| unsafe {
            PostMessageW(h as HWND, WM_PROG, i, n as isize);
        };
        let items = analyze(&root, o, &prog);
        let raw = Box::into_raw(Box::new((g, items)));
        unsafe {
            if PostMessageW(h as HWND, WM_DONE, 0, raw as isize) == 0 {
                drop(Box::from_raw(raw));
            }
        }
    });
}

fn fill(items: Vec<Item>) {
    let Some((list, root)) = with(|s| {
        s.items = items.clone();
        s.busy = false;
        (s.list, s.root.clone())
    }) else {
        return;
    };
    let rel = |p: &Path| p.strip_prefix(&root).map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string_lossy().to_string());
    let (mut dups, mut moves) = (0, 0);
    unsafe {
        SendMessageW(list, WM_SETREDRAW, 0, 0);
        SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        let mut row = 0;
        for it in &items {
            let (action, new) = match (it.dup_of, &it.target) {
                (Some(k), _) => {
                    dups += 1;
                    (tr("fo.a_dup"), trf("fo.dup_of", &[&rel(&items[k].path)]))
                }
                (None, Some(t)) => {
                    moves += 1;
                    (tr("fo.a_move"), rel(t))
                }
                // 不動的不列出，清單比較好看
                (None, None) => continue,
            };
            let t = w(&rel(&it.path));
            let mut lv: LVITEMW = std::mem::zeroed();
            lv.mask = LVIF_TEXT;
            lv.iItem = row;
            lv.pszText = t.as_ptr() as *mut u16;
            let r = SendMessageW(list, LVM_INSERTITEMW, 0, &lv as *const _ as isize) as usize;
            for (col, text) in [(1, action), (2, new), (3, it.category.clone())] {
                let k = w(&text);
                let mut sub: LVITEMW = std::mem::zeroed();
                sub.iSubItem = col;
                sub.pszText = k.as_ptr() as *mut u16;
                SendMessageW(list, LVM_SETITEMTEXTW, r, &sub as *const _ as isize);
            }
            row += 1;
        }
        SendMessageW(list, WM_SETREDRAW, 1, 0);
        InvalidateRect(list, null(), 1);
    }
    // 各分類數量
    let mut cats: Vec<(String, usize)> = Vec::new();
    for it in items.iter().filter(|i| i.dup_of.is_none()) {
        match cats.iter_mut().find(|c| c.0 == it.category) {
            Some(c) => c.1 += 1,
            None => cats.push((it.category.clone(), 1)),
        }
    }
    let cat_text = cats.iter().map(|(c, n)| format!("{c} {n}")).collect::<Vec<_>>().join("、");
    status(&trf("fo.summary", &[&items.len().to_string(), &dups.to_string(), &moves.to_string(), &cat_text]));
}

fn run() {
    let Some((items, root, busy)) = with(|s| (s.items.clone(), s.root.clone(), s.busy)) else { return };
    if busy || items.is_empty() {
        status(&tr("fo.need_preview"));
        return;
    }
    let dups = items.iter().filter(|i| i.dup_of.is_some()).count();
    let moves = items.iter().filter(|i| i.dup_of.is_none() && i.target.is_some()).count();
    if msgbox(hwnd(), &trf("fo.confirm", &[&dups.to_string(), &moves.to_string()]), MB_OKCANCEL | MB_ICONQUESTION) != IDOK {
        return;
    }
    let (r, m, errs) = execute(&root, &items);
    with(|s| s.items.clear());
    let mut msg = trf("fo.done", &[&r.to_string(), &m.to_string()]);
    if !errs.is_empty() {
        msg.push_str(&format!("（{}）", errs.iter().take(3).cloned().collect::<Vec<_>>().join("；")));
    }
    status(&msg);
    // 檔案位置變了：重建字型索引
    fontidx::init();
    if let Some(list) = with(|s| s.list) {
        unsafe {
            SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
        }
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if let Some(r) = crate::skin::handle(h, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_COMMAND => {
            match loword(wp) {
                IDC_BROWSE => {
                    if let Some(d) = pick_folder(h, &tr("fo.folder")) {
                        if let Some(e) = with(|s| s.dir) {
                            set_text(e, &d);
                        }
                    }
                }
                IDC_PREVIEW | 1 => preview(),
                IDC_RUN => run(),
                IDC_UNDO => {
                    let dir = with(|s| get_text(s.dir)).unwrap_or_default();
                    match undo(Path::new(dir.trim())) {
                        Ok(n) => {
                            status(&trf("fo.undone", &[&n.to_string()]));
                            fontidx::init();
                        }
                        Err(e) => status(&e),
                    }
                }
                IDC_RULES => {
                    // 檔案不存在時 rules() 會先寫出預設規則
                    let _ = rules();
                    crate::textedit::open(&rules_path(), crate::textedit::Kind::FontRules);
                }
                2 => {
                    DestroyWindow(h);
                }
                _ => {}
            }
            0
        }
        WM_PROG => {
            status(&trf("fo.scanning", &[&wp.to_string(), &lp.to_string()]));
            0
        }
        WM_DONE => {
            let (g, items) = *Box::from_raw(lp as *mut (u64, Vec<Item>));
            if g == GEN.load(Ordering::Acquire) {
                fill(items);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(h);
            0
        }
        WM_DESTROY => {
            HWND_FO.store(0, Ordering::Relaxed);
            GEN.fetch_add(1, Ordering::AcqRel);
            if let Some(s) = ST.with(|c| c.borrow_mut().take()) {
                DeleteObject(s.font as _);
            }
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
