//! 媒體櫃：把指定資料夾裡的影片整理成一格一格的牆面，電影一格、影集一格（點進去是集數），
//! 記得每一部看到哪裡、看過沒有，可以直接從上次的地方接著看。
//!
//! 資料都來自電腦裡：片名取自資料夾和檔名，圖片用資料夾裡的海報（poster.jpg、folder.jpg、cover.jpg、
//! 同名-poster.jpg，和 Kodi 相同），沒有就從影片抓一格當縮圖；有 .nfo 的話用裡面的片名和年份。不連網查資料。
//! 這裡是資料和掃描，視窗在 libui.rs。

use crate::util::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// 一個檔案（電影本身，或影集的一集）
#[derive(Clone, Debug, PartialEq)]
pub struct Ep {
    pub path: PathBuf,
    /// 顯示的名稱（整理過的檔名）
    pub name: String,
    pub season: u32,
    pub num: Option<u32>,
}

/// 牆面上的一格：files 只有一個是電影，多個是影集
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    pub title: String,
    pub year: Option<u32>,
    pub files: Vec<Ep>,
    /// 資料夾裡的海報圖
    pub poster: Option<PathBuf>,
}

impl Item {
    /// 影集：有好幾集，或是季資料夾裡單獨的一集（有集數）
    pub fn is_series(&self) -> bool {
        self.files.len() > 1 || self.files.first().is_some_and(|e| e.num.is_some())
    }
}

/// 一個檔案看到哪裡
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    pub pos: f64,
    pub dur: f64,
    pub watched: bool,
    /// 最後一次播放的時間（Unix 秒）
    pub last: u64,
}

// ───────────── 檔名整理 ─────────────

const JUNK: &[&str] = &[
    "2160p", "1440p", "1080p", "1080i", "720p", "576p", "540p", "480p", "360p", "4k", "uhd", "hdr", "hdr10", "dv", "bluray", "blu-ray", "bdrip", "brrip", "bdremux", "remux", "web-dl", "webdl", "webrip", "web", "hdtv",
    "dvdrip", "x264", "x265", "h264", "h265", "h.264", "h.265", "hevc", "avc", "av1", "aac", "ac3", "eac3", "dts", "flac", "opus", "10bit", "8bit", "hi10p", "ma10p", "chs", "cht", "big5", "gb", "jpn", "sub", "baha", "bilibili",
];

fn fnv(s: &str) -> u64 {
    s.to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// 拿掉方括號裡的東西（字幕組、解析度、檢查碼），回傳剩下的；全部都在括號裡時回傳最長的那一段
fn strip_brackets(s: &str) -> String {
    let (mut out, mut depth, mut inner, mut best) = (String::new(), 0usize, String::new(), String::new());
    for c in s.chars() {
        match c {
            '[' | '【' | '「' => depth += 1,
            ']' | '】' | '」' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let t = inner.trim().to_string();
                    let junk = t.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '-' && c != '.').all(|w| w.is_empty() || JUNK.contains(&w) || w.chars().all(|c| c.is_ascii_hexdigit()));
                    if !junk && t.chars().count() > best.chars().count() {
                        best = t;
                    }
                    inner.clear();
                    out.push(' ');
                }
            }
            c if depth > 0 => inner.push(c),
            c => out.push(c),
        }
    }
    if out.trim().is_empty() {
        best
    } else {
        out
    }
}

/// 檔名（不含副檔名）或資料夾名稱 → 片名：去掉字幕組、解析度、編碼這些雜訊，回傳（片名, 年份）
pub fn clean_title(stem: &str) -> (String, Option<u32>) {
    let s = strip_brackets(stem);
    // 用點或底線當空白的檔名
    let s = if !s.trim().contains(' ') { s.replace(['.', '_'], " ") } else { s.replace('_', " ") };
    let mut words: Vec<String> = Vec::new();
    let mut year: Option<u32> = None;
    for w in s.split_whitespace() {
        let bare = w.trim_matches(|c: char| "()（）-–—".contains(c));
        if JUNK.contains(&bare.to_lowercase().as_str()) {
            break;
        }
        // 片名後面的年份；1917、2049 這種本身就是片名的，後面還會有真正的年份
        let y = (bare.len() == 4 && bare.chars().all(|c| c.is_ascii_digit())).then(|| bare.parse::<u32>().ok()).flatten().filter(|y| (1900..=2099).contains(y));
        if let (Some(y), false) = (y, words.is_empty()) {
            if let Some(old) = year.replace(y) {
                words.push(old.to_string());
            }
            continue;
        }
        // 「年份」後面還有字：那個數字其實是片名的一部分
        if let Some(old) = year.take() {
            words.push(old.to_string());
        }
        words.push(w.to_string());
    }
    let t = words.join(" ");
    let t = t.trim_matches(|c: char| c.is_whitespace() || "-–—._".contains(c)).to_string();
    (if t.is_empty() { stem.trim().to_string() } else { t }, year)
}

/// 只放一部電影的資料夾，片名要用資料夾名稱還是檔名：資料夾有年份、或檔名帶著解析度編碼這類雜訊時用資料夾
fn prefer_folder(dir_name: &str, stem: &str) -> bool {
    let low = stem.to_lowercase();
    let messy = low.split(|c: char| !c.is_alphanumeric() && c != '-').any(|w| JUNK.contains(&w));
    let (title, year) = clean_title(dir_name);
    title.chars().count() >= 2 && (year.is_some() || messy)
}

/// 季數：資料夾叫 Season 2、S02、第二季、第 2 季
pub fn season_of_dir(name: &str) -> Option<u32> {
    let n = name.trim().to_lowercase();
    if n == "specials" || n == "sp" || n == "特別篇" {
        return Some(0);
    }
    let digits = |s: &str| s.trim().parse::<u32>().ok().filter(|v| *v < 100);
    if let Some(r) = n.strip_prefix("season").or_else(|| n.strip_prefix("series")) {
        return digits(r);
    }
    if let Some(r) = n.strip_prefix('s').filter(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())) {
        return digits(r);
    }
    let r = n.strip_prefix('第')?.strip_suffix('季')?.trim();
    digits(r).or_else(|| "一二三四五六七八九十".chars().position(|c| r == c.to_string()).map(|i| i as u32 + 1))
}

/// 檔名裡的季數（S02E05、2x05）
fn season_of_name(stem: &str) -> Option<u32> {
    let n = stem.to_lowercase();
    let b = n.as_bytes();
    for i in 0..b.len() {
        if b[i] == b's' && (i == 0 || !b[i - 1].is_ascii_alphanumeric()) {
            let j = (i + 1..b.len()).find(|j| !b[*j].is_ascii_digit()).unwrap_or(b.len());
            if j > i + 1 && j - i <= 3 && j < b.len() && b[j] == b'e' {
                return n[i + 1..j].parse().ok();
            }
        }
    }
    None
}

/// 分組用的鍵：同一部影集的各集只差在集數，把括號、數字、標點拿掉後會一樣
fn series_key(stem: &str) -> String {
    strip_brackets(stem).to_lowercase().chars().filter(|c| c.is_alphabetic()).collect()
}

/// 資料夾裡的海報：同名-poster、poster、folder、cover（jpg／png／webp 以外 GDI+ 讀不了的不找）
fn find_poster(dir: &Path, stem: Option<&str>, names: &HashSet<String>) -> Option<PathBuf> {
    let mut c: Vec<String> = Vec::new();
    if let Some(s) = stem {
        let s = s.to_lowercase();
        c.extend([format!("{s}-poster"), format!("{s}-thumb"), s]);
    }
    c.extend(["poster", "folder", "cover"].map(String::from));
    for base in c {
        for ext in ["jpg", "jpeg", "png", "bmp"] {
            let f = format!("{base}.{ext}");
            if names.contains(&f) {
                return Some(dir.join(f));
            }
        }
    }
    None
}

/// .nfo 裡的片名和年份（Kodi 格式，只讀這兩樣）
fn read_nfo(path: &Path) -> (Option<String>, Option<u32>) {
    let Ok(b) = std::fs::read(path) else { return (None, None) };
    if b.len() > 2_000_000 {
        return (None, None);
    }
    let t = String::from_utf8_lossy(&b);
    let tag = |k: &str| -> Option<String> {
        let a = t.find(&format!("<{k}>"))? + k.len() + 2;
        let e = t[a..].find(&format!("</{k}>"))?;
        let v = t[a..a + e].trim().replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&apos;", "'").replace("&quot;", "\"");
        (!v.is_empty() && !v.contains('<')).then_some(v)
    };
    (tag("title"), tag("year").and_then(|y| y.parse().ok()).filter(|y| (1900..=2099).contains(y)))
}

fn is_video(name: &str) -> bool {
    crate::assoc::VIDEO.contains(&file_ext(name).as_str()) && file_ext(name) != "iso"
}

/// 範例、預告、花絮這些不算
fn skip_name(lower: &str) -> bool {
    ["sample", "trailer", "預告", "花絮", "ncop", "nced", "pv"].iter().any(|k| {
        lower.split(|c: char| !c.is_alphanumeric()).any(|w| w == *k || (k.chars().all(|c| !c.is_ascii()) && lower.contains(k)))
    })
}

/// 把一個資料夾裡的影片分成一格一格。files＝這個資料夾裡的影片檔名；names＝資料夾裡全部的檔名（小寫，找海報、nfo 用）；
/// parent＝上一層資料夾的名稱（這層是「Season 2」時片名要往上找）；root＝這層是不是媒體櫃的根資料夾
fn group_dir(dir: &Path, files: &[String], names: &HashSet<String>, parent: Option<&str>, root: bool) -> Vec<Item> {
    let dir_name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dir_season = season_of_dir(&dir_name);
    // 這個資料夾代表的片名：季資料夾往上一層找
    let folder_title = match (dir_season, parent) {
        (Some(_), Some(p)) => clean_title(p),
        _ => clean_title(&dir_name),
    };
    let mut groups: Vec<(String, Vec<&String>)> = Vec::new();
    for f in files {
        let stem = Path::new(f).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let key = series_key(&stem);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(f),
            None => groups.push((key, vec![f])),
        }
    }
    let whole = groups.len() == 1;
    let mut out = Vec::new();
    for (key, g) in groups {
        let stems: Vec<String> = g.iter().map(|f| Path::new(f.as_str()).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).collect();
        let nums: Vec<Option<u32>> = stems.iter().map(|s| crate::subdl::ep_num(s)).collect();
        // 好幾集才算影集；但「Season 2」這種季資料夾裡就算只有一集，也是影集的一部分
        let series = (g.len() > 1 || dir_season.is_some()) && nums.iter().all(|n| n.is_some());
        let make = |files: Vec<Ep>, title: (String, Option<u32>), poster: Option<PathBuf>, id_key: String| {
            let nfo = ["tvshow.nfo", "movie.nfo"].iter().find(|n| names.contains(**n)).map(|n| read_nfo(&dir.join(n))).unwrap_or((None, None));
            Item { id: fnv(&id_key), title: nfo.0.filter(|_| whole).unwrap_or(title.0), year: nfo.1.filter(|_| whole).or(title.1), files, poster }
        };
        if series {
            let mut eps: Vec<Ep> = g
                .iter()
                .zip(stems.iter().zip(&nums))
                .map(|(f, (stem, num))| Ep { path: dir.join(f.as_str()), name: clean_title(stem).0, season: dir_season.or_else(|| season_of_name(stem)).unwrap_or(1), num: *num })
                .collect();
            eps.sort_by(|a, b| (a.season, a.num, &a.name).cmp(&(b.season, b.num, &b.name)));
            // 整個資料夾都是同一部：片名用資料夾的；混在一起的用檔名
            let title = if whole && !root { folder_title.clone() } else { clean_title(&stems[0].replace(|c: char| c.is_ascii_digit(), " ")) };
            let poster = find_poster(dir, None, names).filter(|_| whole);
            // 季資料夾併到上一層的同一格：鍵用上一層的路徑
            let base = if dir_season.is_some() { dir.parent().unwrap_or(dir) } else { dir };
            out.push(make(eps, title, poster, format!("{}|{}", base.display(), if whole { String::new() } else { key })));
        } else {
            for (f, stem) in g.iter().zip(&stems) {
                // 一個資料夾只放一部電影、而且資料夾是為它取的名字（有年份，或檔名是一串雜訊）：片名用資料夾的
                let title = if files.len() == 1 && !root && prefer_folder(&dir_name, stem) { folder_title.clone() } else { clean_title(stem) };
                let poster = find_poster(dir, Some(stem), names).filter(|p| files.len() == 1 || p.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().starts_with(&stem.to_lowercase())));
                let ep = Ep { path: dir.join(f.as_str()), name: title.0.clone(), season: 1, num: None };
                out.push(make(vec![ep], title, poster, dir.join(f.as_str()).display().to_string()));
            }
        }
    }
    out
}

/// 掃描一個媒體櫃資料夾（最多往下 6 層）
fn scan_dir(root: &Path, stop: &AtomicBool) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let mut stack = vec![(root.to_path_buf(), 0u32)];
    while let Some((dir, depth)) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        let (mut videos, mut names, mut subs) = (Vec::new(), HashSet::new(), Vec::new());
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let lower = name.to_lowercase();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if lower.starts_with('.') || lower.starts_with('$') {
                continue;
            }
            if is_dir {
                if depth < 6 && !["extras", "sample", "samples", "trailers", "featurettes", "bdmv", "video_ts", "@eadir", "system volume information"].contains(&lower.as_str()) {
                    subs.push(e.path());
                }
            } else {
                if is_video(&name) && !skip_name(&lower) {
                    videos.push(name);
                }
                names.insert(lower);
            }
        }
        if names.contains(".nomedia") {
            continue;
        }
        stack.extend(subs.into_iter().map(|p| (p, depth + 1)));
        if videos.is_empty() {
            continue;
        }
        videos.sort_by_key(|a| a.to_lowercase());
        let parent = dir.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        for it in group_dir(&dir, &videos, &names, parent.as_deref(), dir == root) {
            // 同一部影集的各季（Season 1、Season 2 資料夾）併成一格
            match out.iter_mut().find(|x| x.id == it.id && x.is_series() && it.is_series()) {
                Some(x) => {
                    x.files.extend(it.files);
                    x.files.sort_by(|a, b| (a.season, a.num, &a.name).cmp(&(b.season, b.num, &b.name)));
                    x.poster = x.poster.take().or(it.poster);
                }
                None => out.push(it),
            }
        }
    }
    // 影集的海報也可能放在上一層（劇名資料夾）
    for it in out.iter_mut().filter(|i| i.poster.is_none() && i.is_series()) {
        let Some(up) = it.files[0].path.parent().and_then(|d| if season_of_dir(&d.file_name().unwrap_or_default().to_string_lossy()).is_some() { d.parent() } else { None }) else { continue };
        let names: HashSet<String> = std::fs::read_dir(up).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().to_lowercase()).collect()).unwrap_or_default();
        it.poster = find_poster(up, None, &names);
    }
    out
}

// ───────────── 狀態與存檔 ─────────────

#[derive(Default)]
struct State {
    loaded: bool,
    dirs: Vec<PathBuf>,
    progress: HashMap<String, Progress>,
    items: Vec<Item>,
    dirty: bool,
    saved_at: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static SCANNING: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
/// 每次內容有變就加一（視窗用來判斷要不要重畫）
static GEN: AtomicU64 = AtomicU64::new(1);

fn store_path() -> PathBuf {
    config_dir().join("library.dat")
}

fn key_of(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

fn parse_store(text: &str) -> (Vec<PathBuf>, HashMap<String, Progress>) {
    let (mut dirs, mut prog) = (Vec::new(), HashMap::new());
    for l in text.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        match f.as_slice() {
            ["dir", d] if !d.is_empty() => dirs.push(PathBuf::from(d)),
            ["p", path, pos, dur, w, last] => {
                let n = |s: &str| s.parse::<f64>().unwrap_or(0.0);
                prog.insert(path.to_string(), Progress { pos: n(pos), dur: n(dur), watched: *w == "1", last: last.parse().unwrap_or(0) });
            }
            _ => {}
        }
    }
    (dirs, prog)
}

fn format_store(dirs: &[PathBuf], prog: &HashMap<String, Progress>) -> String {
    let mut s: String = dirs.iter().map(|d| format!("dir\t{}\n", d.display())).collect();
    let mut v: Vec<_> = prog.iter().collect();
    v.sort_by(|a, b| a.0.cmp(b.0));
    for (k, p) in v {
        s.push_str(&format!("p\t{k}\t{:.1}\t{:.1}\t{}\t{}\n", p.pos, p.dur, p.watched as u8, p.last));
    }
    s
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(State::default);
    if !st.loaded {
        st.loaded = true;
        let (d, p) = parse_store(&std::fs::read_to_string(store_path()).unwrap_or_default());
        (st.dirs, st.progress) = (d, p);
    }
    f(st)
}

fn save(st: &mut State) {
    if st.dirty {
        let _ = std::fs::write(store_path(), format_store(&st.dirs, &st.progress));
        (st.dirty, st.saved_at) = (false, Some(Instant::now()));
    }
}

fn bump() {
    GEN.fetch_add(1, Ordering::Relaxed);
    crate::libui::notify();
}

pub fn generation() -> u64 {
    GEN.load(Ordering::Relaxed)
}

pub fn dirs() -> Vec<PathBuf> {
    with(|s| s.dirs.clone())
}

pub fn items() -> Vec<Item> {
    with(|s| s.items.clone())
}

pub fn scanning() -> bool {
    SCANNING.load(Ordering::Relaxed)
}

pub fn progress_of(p: &Path) -> Progress {
    with(|s| s.progress.get(&key_of(p)).copied().unwrap_or_default())
}

pub fn add_dir(d: &Path) {
    with(|s| {
        if !s.dirs.iter().any(|x| key_of(x) == key_of(d)) {
            s.dirs.push(d.to_path_buf());
            s.dirty = true;
            save(s);
        }
    });
    rescan();
}

pub fn remove_dir(d: &Path) {
    with(|s| {
        s.dirs.retain(|x| key_of(x) != key_of(d));
        s.dirty = true;
        save(s);
    });
    rescan();
}

/// 在背景重新掃描所有資料夾（外接硬碟沒接上的那個資料夾就是空的，看過的紀錄不會被清掉）
pub fn rescan() {
    if SCANNING.swap(true, Ordering::AcqRel) {
        return;
    }
    STOP.store(false, Ordering::Relaxed);
    bump();
    std::thread::spawn(|| {
        let mut all: Vec<Item> = Vec::new();
        for d in dirs() {
            all.extend(scan_dir(&d, &STOP));
        }
        all.sort_by_key(|a| a.title.to_lowercase());
        // 兩個媒體櫃資料夾重疊時同一格只留一個
        let mut seen = HashSet::new();
        all.retain(|i| seen.insert(i.id));
        with(|s| s.items = all);
        SCANNING.store(false, Ordering::Release);
        bump();
    });
}

/// 標記看過／沒看過（檔案們）
pub fn set_watched(paths: &[PathBuf], watched: bool) {
    with(|s| {
        for p in paths {
            let e = s.progress.entry(key_of(p)).or_default();
            (e.watched, e.pos) = (watched, 0.0);
        }
        s.dirty = true;
        save(s);
    });
    bump();
}

// ───────────── 播放進度 ─────────────

/// 目前播放的檔案（在媒體櫃的資料夾裡才記）和上次記錄的時間
static CUR: Mutex<Option<(PathBuf, Instant)>> = Mutex::new(None);

fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// 看完的標準：到 90%，或只剩不到 3 分鐘而且已經過半（片尾曲）
fn is_watched(pos: f64, dur: f64) -> bool {
    dur > 30.0 && (pos / dur >= 0.9 || (dur - pos < 180.0 && pos / dur >= 0.5 && dur > 600.0))
}

fn record(path: &Path, pos: f64, dur: f64) {
    if dur <= 0.0 || pos < 0.0 {
        return;
    }
    with(|s| {
        let e = s.progress.entry(key_of(path)).or_default();
        let done = is_watched(pos, dur);
        (e.dur, e.last) = (dur, now_unix());
        // 看完的下次從頭開始；還沒看完的記位置
        (e.pos, e.watched) = (if done { 0.0 } else { pos }, e.watched || done);
        s.dirty = true;
        if s.saved_at.is_none_or(|t| t.elapsed().as_secs() >= 60) {
            save(s);
        }
    });
}

/// 檔案載入時：在媒體櫃資料夾裡的本機檔案才追蹤（無痕播放不記）
pub fn on_file_loaded() {
    let path = crate::app::mpv().get_str("path").unwrap_or_default();
    let p = PathBuf::from(&path);
    let k = key_of(&p);
    let track = !path.contains("://") && !crate::recent::private() && with(|s| s.dirs.iter().any(|d| k.starts_with(&key_of(d))));
    *CUR.lock().unwrap_or_else(|e| e.into_inner()) = track.then(|| (p, Instant::now()));
}

/// 播放時間更新（很頻繁）：每 5 秒記一次
pub fn tick(pos: f64, dur: f64) {
    let mut g = CUR.lock().unwrap_or_else(|e| e.into_inner());
    let Some((p, at)) = g.as_mut() else { return };
    if at.elapsed().as_secs() < 5 {
        return;
    }
    *at = Instant::now();
    let p = p.clone();
    drop(g);
    record(&p, pos, dur);
}

/// 播完、換檔、結束程式：記下最後的位置並存檔
pub fn flush(pos: f64, dur: f64) {
    let cur = CUR.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((p, _)) = cur {
        // 換檔時播放器的時間可能已經歸零：那就留著上一次記的位置
        if pos > 0.0 {
            record(&p, pos, dur);
        }
        bump();
    }
    with(save);
}

// ───────────── 縮圖 ─────────────

pub const THUMB_W: usize = 384;
pub const THUMB_H: usize = 216;

pub struct Thumb {
    pub w: usize,
    pub h: usize,
    /// BGRX，由上到下
    pub px: Vec<u32>,
}

static THUMBS: Mutex<Option<HashMap<u64, Option<Arc<Thumb>>>>> = Mutex::new(None);
static QUEUE: Mutex<Option<std::sync::mpsc::Sender<Item>>> = Mutex::new(None);

fn thumb_dir() -> PathBuf {
    config_dir().join("_cache").join("library")
}

fn encode_thumb(t: &Thumb) -> Vec<u8> {
    let raw: Vec<u8> = t.px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let mut out = b"AMT1".to_vec();
    out.extend((t.w as u16).to_le_bytes());
    out.extend((t.h as u16).to_le_bytes());
    out.extend(miniz_oxide::deflate::compress_to_vec(&raw, 6));
    out
}

fn decode_thumb(b: &[u8]) -> Option<Thumb> {
    if b.len() < 8 || &b[..4] != b"AMT1" {
        return None;
    }
    let (w, h) = (u16::from_le_bytes([b[4], b[5]]) as usize, u16::from_le_bytes([b[6], b[7]]) as usize);
    let raw = miniz_oxide::inflate::decompress_to_vec_with_limit(&b[8..], 4096 * 4096 * 4).ok()?;
    (w > 0 && h > 0 && raw.len() == w * h * 4).then(|| Thumb { w, h, px: raw.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect() })
}

/// 等比例縮小到放得進 THUMB_W×THUMB_H（面積平均，縮很多也不會有鋸齒）
fn shrink(w: usize, h: usize, px: &[u32]) -> Thumb {
    let k = (THUMB_W as f64 / w as f64).min(THUMB_H as f64 / h as f64).min(1.0);
    let (nw, nh) = (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1));
    let mut out = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
            for yy in y0..y1 {
                for p in &px[yy * w + x0..yy * w + x1] {
                    b += p & 0xff;
                    g += (p >> 8) & 0xff;
                    r += (p >> 16) & 0xff;
                    n += 1;
                }
            }
            out.push((b / n) | (g / n) << 8 | (r / n) << 16);
        }
    }
    Thumb { w: nw, h: nh, px: out }
}

fn make_thumb(it: &Item, inst: &mut Option<crate::mpv::Mpv>) -> Option<Thumb> {
    let file = thumb_dir().join(format!("{:016x}.thm", it.id));
    if let Some(t) = std::fs::read(&file).ok().and_then(|b| decode_thumb(&b)) {
        return Some(t);
    }
    let t = match &it.poster {
        Some(p) => crate::gfx::render_image_fit(&p.to_string_lossy(), THUMB_W as i32, THUMB_H as i32, 0x0018_1818).map(|px| Thumb { w: THUMB_W, h: THUMB_H, px }),
        None => None,
    }
    .or_else(|| {
        if inst.is_none() {
            *inst = crate::thumb::new_instance();
        }
        let (w, h, px, dur) = crate::thumb::grab_frame(inst.as_ref()?, &it.files[0].path.to_string_lossy())?;
        // 順便記下片長（還沒播過的電影也能顯示多長）
        if dur > 0.0 {
            with(|s| {
                let e = s.progress.entry(key_of(&it.files[0].path)).or_default();
                if e.dur <= 0.0 {
                    (e.dur, s.dirty) = (dur, true);
                }
            });
        }
        Some(shrink(w, h, &px))
    })?;
    let _ = std::fs::create_dir_all(thumb_dir());
    let _ = std::fs::write(&file, encode_thumb(&t));
    Some(t)
}

/// 這一格的縮圖；還沒有的話排進背景去做，先回傳 None（做好會通知視窗重畫）
pub fn thumb(it: &Item) -> Option<Arc<Thumb>> {
    let mut g = THUMBS.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    if let Some(t) = m.get(&it.id) {
        return t.clone();
    }
    // 先記成「處理中」，同一格不重複排
    m.insert(it.id, None);
    drop(g);
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let tx = q.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Item>();
        std::thread::spawn(move || {
            let mut inst = None;
            while let Ok(it) = rx.recv() {
                let t = make_thumb(&it, &mut inst).map(Arc::new);
                let ok = t.is_some();
                if let Some(m) = THUMBS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    // 做不出來的留著 None，不再重試
                    m.insert(it.id, t);
                }
                if ok {
                    crate::libui::notify();
                }
            }
        });
        tx
    });
    let _ = tx.send(it.clone());
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> HashSet<String> {
        names.iter().map(|s| s.to_lowercase()).collect()
    }

    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("Parasite.2019.1080p.BluRay.x264-GROUP"), ("Parasite".into(), Some(2019)));
        assert_eq!(clean_title("寄生上流 (2019)"), ("寄生上流".into(), Some(2019)));
        // 片名本身是數字的
        assert_eq!(clean_title("1917.2019.1080p.WEB-DL"), ("1917".into(), Some(2019)));
        assert_eq!(clean_title("Blade.Runner.2049.2017.2160p.UHD"), ("Blade Runner 2049".into(), Some(2017)));
        assert_eq!(clean_title("[字幕組] 間諜家家酒 - 05 [1080p][ABCD1234]").0, "間諜家家酒 - 05");
        // 全部包在方括號裡的命名
        assert_eq!(clean_title("[字幕組][間諜家家酒][12][1080p]").0, "間諜家家酒");
        assert_eq!(clean_title("home_video_final"), ("home video final".into(), None));
    }

    #[test]
    fn seasons() {
        assert_eq!((season_of_dir("Season 2"), season_of_dir("S03"), season_of_dir("第二季"), season_of_dir("第 4 季")), (Some(2), Some(3), Some(2), Some(4)));
        assert_eq!((season_of_dir("Specials"), season_of_dir("Sonic"), season_of_dir("進擊的巨人")), (Some(0), None, None));
        assert_eq!((season_of_name("Show.S02E05.720p"), season_of_name("Show - 05")), (Some(2), None));
    }

    #[test]
    fn series_in_a_folder() {
        let dir = Path::new(r"D:\動畫\間諜家家酒");
        let files = strs(&["[組] 間諜家家酒 - 02 [1080p].mkv", "[組] 間諜家家酒 - 01 [1080p].mkv", "[組] 間諜家家酒 - 10 [1080p].mkv"]);
        let v = group_dir(dir, &files, &set(&["poster.jpg"]), Some("動畫"), false);
        assert_eq!(v.len(), 1);
        assert!(v[0].is_series());
        assert_eq!(v[0].title, "間諜家家酒");
        assert_eq!(v[0].files.iter().map(|e| e.num).collect::<Vec<_>>(), [Some(1), Some(2), Some(10)]);
        assert_eq!(v[0].poster.as_deref(), Some(dir.join("poster.jpg").as_path()));
    }

    #[test]
    fn season_folder_with_a_single_episode() {
        // 第二季只出了一集：一樣要併進同一格影集，不能變成一部「電影」
        let a = group_dir(Path::new(r"D:\TV\測試影集\Season 1"), &strs(&["[Test] 測試影集 - 01 [1080p][CHT].mkv", "[Test] 測試影集 - 02 [1080p][CHT].mkv"]), &set(&[]), Some("測試影集"), false);
        let b = group_dir(Path::new(r"D:\TV\測試影集\Season 2"), &strs(&["[Test] 測試影集 S2 - 01 [1080p][CHT].mkv"]), &set(&[]), Some("測試影集"), false);
        assert_eq!((a.len(), b.len()), (1, 1));
        assert!(a[0].is_series() && b[0].is_series());
        assert_eq!((b[0].title.as_str(), b[0].id), ("測試影集", a[0].id));
        assert_eq!((b[0].files[0].season, b[0].files[0].num), (2, Some(1)));
        // 一般資料夾裡單獨一部有數字的影片還是電影
        let m = group_dir(Path::new(r"D:\Movies\瞞天過海"), &strs(&["Ocean's 11.mkv"]), &set(&[]), Some("Movies"), false);
        assert!(!m[0].is_series());
    }

    #[test]
    fn season_folders_share_one_card() {
        let a = group_dir(Path::new(r"D:\TV\進擊的巨人\Season 1"), &strs(&["進擊的巨人 S01E01.mkv", "進擊的巨人 S01E02.mkv"]), &set(&[]), Some("進擊的巨人"), false);
        let b = group_dir(Path::new(r"D:\TV\進擊的巨人\Season 2"), &strs(&["進擊的巨人 S02E01.mkv", "進擊的巨人 S02E02.mkv"]), &set(&[]), Some("進擊的巨人"), false);
        assert_eq!((a.len(), b.len()), (1, 1));
        // 片名往上一層找，兩季是同一格
        assert_eq!((a[0].title.as_str(), a[0].id), ("進擊的巨人", b[0].id));
        assert_eq!((a[0].files[0].season, b[0].files[1].season, b[0].files[1].num), (1, 2, Some(2)));
    }

    #[test]
    fn movies_and_mixed_folders() {
        // 一個資料夾一部電影：片名用資料夾的
        let v = group_dir(Path::new(r"D:\電影\寄生上流 (2019)"), &strs(&["Parasite.2019.1080p.BluRay.mkv"]), &set(&["poster.jpg"]), Some("電影"), false);
        assert_eq!((v.len(), v[0].title.as_str(), v[0].year, v[0].is_series()), (1, "寄生上流", Some(2019), false));
        assert!(v[0].poster.is_some());
        // 資料夾只是分類用的名字：片名用檔名
        let v = group_dir(Path::new(r"D:\影片\其他"), &strs(&["家庭旅遊 2024.mkv"]), &set(&[]), Some("影片"), false);
        assert_eq!((v[0].title.as_str(), v[0].year), ("家庭旅遊", Some(2024)));
        // 檔名是一串雜訊：用資料夾的
        let v = group_dir(Path::new(r"D:\電影\沙丘"), &strs(&["Dune.2021.2160p.UHD.BluRay.x265.mkv"]), &set(&[]), Some("電影"), false);
        assert_eq!(v[0].title, "沙丘");
        // 根資料夾裡混著電影和一部影集
        let files = strs(&["Movie.One.2001.mkv", "Show - 01.mkv", "Show - 02.mkv", "Another Film (1999).mp4"]);
        let v = group_dir(Path::new(r"D:\Videos"), &files, &set(&[]), None, true);
        assert_eq!(v.len(), 3);
        let show = v.iter().find(|i| i.is_series()).unwrap();
        assert_eq!((show.title.as_str(), show.files.len()), ("Show", 2));
        assert!(v.iter().any(|i| i.title == "Movie One" && i.year == Some(2001)) && v.iter().any(|i| i.title == "Another Film"));
        // 不同的格子編號不同
        assert_eq!(v.iter().map(|i| i.id).collect::<HashSet<_>>().len(), 3);
    }

    #[test]
    fn skips_samples() {
        assert!(skip_name("movie-sample.mkv") && skip_name("trailer.mp4") && skip_name("電影預告.mp4") && skip_name("[組] 作品 ncop.mkv"));
        assert!(!skip_name("sampler of life.mkv") && !skip_name("pvz gameplay.mp4") && !skip_name("間諜家家酒 - 01.mkv"));
        assert!(is_video("a.MKV") && !is_video("a.srt") && !is_video("disc.iso"));
    }

    #[test]
    fn store_roundtrip() {
        let dirs = vec![PathBuf::from(r"D:\動畫"), PathBuf::from(r"E:\Movies")];
        let mut p = HashMap::new();
        p.insert(r"d:\動畫\a - 01.mkv".to_string(), Progress { pos: 123.4, dur: 1440.0, watched: false, last: 1_798_000_000 });
        p.insert(r"e:\movies\b.mp4".to_string(), Progress { pos: 0.0, dur: 7200.0, watched: true, last: 5 });
        let (d2, p2) = parse_store(&format_store(&dirs, &p));
        assert_eq!((d2, p2), (dirs, p));
        assert!(parse_store("garbage\np\tonly\n").1.is_empty());
    }

    #[test]
    fn watched_rule() {
        assert!(is_watched(1300.0, 1440.0) && is_watched(6900.0, 7200.0));
        // 片尾曲：剩不到 3 分鐘就算看完，但太短的影片不適用
        assert!(is_watched(1290.0, 1440.0) && !is_watched(200.0, 300.0));
        assert!(!is_watched(600.0, 1440.0) && !is_watched(10.0, 20.0));
    }

    #[test]
    fn thumb_file_roundtrip_and_shrink() {
        let px: Vec<u32> = (0..1920 * 1080).map(|i| if (i % 1920) < 960 { 0x00FF_0000 } else { 0x0000_00FF }).collect();
        let t = shrink(1920, 1080, &px);
        assert_eq!((t.w, t.h), (384, 216));
        assert_eq!((t.px[0], t.px[383]), (0x00FF_0000, 0x0000_00FF));
        let back = decode_thumb(&encode_thumb(&t)).unwrap();
        assert_eq!((back.w, back.h, back.px == t.px), (384, 216, true));
        assert!(decode_thumb(b"nope").is_none());
        // 直的影片照比例縮
        let v = shrink(1080, 1920, &vec![0; 1080 * 1920]);
        assert_eq!((v.w, v.h), (122, 216));
    }
}
