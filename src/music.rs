//! 音樂播放頁：播放純音訊（或只有封面）時，用模糊的封面當背景，顯示大封面、曲名和同步歌詞。
//! 封面向 mpv 拿（screenshot-raw），內嵌、資料夾裡的 cover.jpg、串流縮圖都適用。
//! 歌詞：同名 .lrc → 同資料夾 Lyrics／歌詞 子資料夾 → 檔案內嵌的歌詞；都沒有時顯示目前的字幕。
//! 點歌詞可以跳到那一句。

use crate::app::{self, hvideo, mpv, STATE};
use crate::gfx::{argb, mix, G};
use crate::theme;
use crate::util::*;
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// 封面最大邊長（再大畫面上也看不出差別）
const COVER_SIZE: usize = 900;
const ANIM_MS: f64 = 320.0;

pub struct Cover {
    pub id: u64,
    pub w: usize,
    pub h: usize,
    /// BGRX，由上到下
    pub px: Vec<u32>,
}

/// 逐字時間：這個字從 t 唱到 e，在 text 裡到 end 為止（UTF-16 位置，不含 end）
#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Word {
    t: f64,
    e: f64,
    end: u32,
}

#[derive(Clone, Default, Debug, PartialEq)]
struct Line {
    t: f64,
    text: String,
    /// 同一個時間的第二行（翻譯）
    sub: String,
    /// 逐字時間（增強型 LRC）；沒有就是空的，整句一起亮
    words: Vec<Word>,
}

#[derive(Clone, Default)]
struct Info {
    title: String,
    artist: String,
    album: String,
    lines: Vec<Line>,
    /// 有時間標記
    synced: bool,
    /// 換歌、歌詞更新時改變
    id: u64,
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 看統計資訊時暫時換回 mpv 的畫面
static SUSPEND: AtomicBool = AtomicBool::new(false);
static GEN: AtomicU64 = AtomicU64::new(0);
static IDS: AtomicU64 = AtomicU64::new(1);
static COVER: Mutex<Option<Arc<Cover>>> = Mutex::new(None);
static INFO: Mutex<Option<Arc<Info>>> = Mutex::new(None);
static SUB: Mutex<String> = Mutex::new(String::new());
static TOAST: Mutex<Option<(Msg, Instant)>> = Mutex::new(None);

#[derive(Clone)]
enum Msg {
    Text(String),
    /// 音量、上限、靜音
    Volume(f64, f64, bool),
}

/// 歌詞捲動狀態
#[derive(Clone, Copy, Default)]
struct Scroll {
    cur: Option<usize>,
    from: f64,
    to: f64,
    start: Option<Instant>,
}

/// 每句歌詞的高度快取
#[derive(Default)]
struct Heights {
    key: (u64, i32, u32, u8),
    /// （上緣, 高度, 主句高度）
    v: Vec<(i32, i32, i32)>,
}

thread_local! {
    static SCROLL: Cell<Scroll> = const { Cell::new(Scroll { cur: None, from: 0.0, to: 0.0, start: None }) };
    static HEIGHTS: RefCell<Heights> = const { RefCell::new(Heights { key: (0, 0, 0, 0), v: Vec::new() }) };
    /// 畫面上每句的位置（點選跳轉用）
    static RECTS: RefCell<Vec<(usize, RECT)>> = const { RefCell::new(Vec::new()) };
    static HOVER: Cell<Option<usize>> = const { Cell::new(None) };
    static PRESSED: Cell<bool> = const { Cell::new(false) };
    /// 縮放好的封面（封面編號, 寬, 高, 像素）
    static SCALED: RefCell<(u64, i32, i32, Vec<u32>)> = const { RefCell::new((0, 0, 0, Vec::new())) };
    /// （歌詞, 目前這句, 曲名）字型
    static FONTS: Cell<([HFONT; 3], u32, u8)> = const { Cell::new(([null_mut(); 3], 0, 255)) };
    /// 正在跑色的那一句（只重畫這一句用）
    static KARA: RefCell<Option<Kara>> = const { RefCell::new(None) };
    static KARA_ON: Cell<bool> = const { Cell::new(false) };
    /// （mpv 給的時間, 什麼時候拿到的, 上次顯示的時間）
    static CLOCK: Cell<(f64, Option<Instant>, f64)> = const { Cell::new((0.0, None, 0.0)) };
}

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

pub fn cover() -> Option<Arc<Cover>> {
    COVER.lock().ok().and_then(|g| g.clone())
}

fn info() -> Arc<Info> {
    INFO.lock().ok().and_then(|g| g.clone()).unwrap_or_default()
}

/// 使用者的選擇；沒選過就只有磨砂主題使用
pub fn enabled() -> bool {
    match crate::appcfg::ext("music_page", "").as_str() {
        "yes" => true,
        "no" => false,
        _ => theme::cur().glass,
    }
}

pub fn set_enabled(on: bool) {
    crate::appcfg::set_ext("music_page", if on { "yes" } else { "no" });
    refresh();
}

/// 歌詞跑色：word＝歌詞有逐字時間才跑（預設）、line＝一般歌詞也照每句長度估算、off＝整句一起亮
pub fn fill_mode() -> &'static str {
    match crate::appcfg::ext("lyrics_fill", "").as_str() {
        "line" => "line",
        "off" => "off",
        _ => "word",
    }
}

pub fn set_fill_mode(m: &str) {
    crate::appcfg::set_ext("lyrics_fill", m);
    if active() {
        load();
    }
}

fn redraw() {
    unsafe {
        InvalidateRect(hvideo(), null(), 0);
    }
}

/// 重新判斷要不要顯示音樂播放頁（檔案載入、換主題、改設定時）
pub fn evaluate() -> bool {
    let on = enabled() && !SUSPEND.load(Ordering::Relaxed) && !mpv().get_bool("idle-active") && crate::feats::audio_only(true).0;
    if ACTIVE.swap(on, Ordering::Relaxed) != on {
        app::sync_child();
        app::invalidate_bar();
        crate::side::refresh();
        crate::playlist::refresh();
    }
    on
}

/// 換主題或改設定：視覺效果和音樂播放頁二選一
pub fn refresh() {
    if app::try_mpv().is_none() || mpv().get_bool("idle-active") {
        return;
    }
    crate::feats::apply_viz();
    let was = active();
    if evaluate() && !was {
        load();
    }
    if !active() && !theme::cur().glass {
        crate::glass::release();
    }
}

/// 統計資訊是 mpv 畫的：打開時先換回 mpv 的畫面，再按一次回來
pub fn on_toggle_stats() {
    if active() || SUSPEND.load(Ordering::Relaxed) {
        SUSPEND.fetch_xor(true, Ordering::Relaxed);
        evaluate();
    }
}

pub fn on_idle() {
    ACTIVE.store(false, Ordering::Relaxed);
    kara_clear();
    GEN.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut g) = SUB.lock() {
        g.clear();
    }
    if let Ok(mut g) = COVER.lock() {
        *g = None;
    }
    if let Ok(mut g) = INFO.lock() {
        *g = None;
    }
}

pub fn on_file_loaded() {
    if evaluate() {
        load();
    }
}

/// 在背景讀標籤、歌詞和封面
fn load() {
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    if let Ok(mut g) = SUB.lock() {
        g.clear();
    }
    std::thread::spawn(move || {
        let cur = || GEN.load(Ordering::Relaxed) == gen;
        let i = read_info();
        if !cur() {
            return;
        }
        if let Ok(mut g) = INFO.lock() {
            *g = Some(Arc::new(i));
        }
        redraw();
        app::invalidate_bar();
        // 封面要等 mpv 解出第一格才拿得到
        let mut found = None;
        for n in 0..30 {
            std::thread::sleep(Duration::from_millis(if n < 5 { 60 } else { 200 }));
            if !cur() {
                return;
            }
            if mpv().get_node("current-tracks/video").is_none_or(|v| matches!(v, crate::mpv::Node::None)) {
                // 沒有封面；剛載入時軌道可能還沒選好，多看幾次
                if n >= 4 {
                    break;
                }
                continue;
            }
            found = grab_cover();
            if found.is_some() {
                break;
            }
        }
        if !cur() {
            return;
        }
        if let Ok(mut g) = COVER.lock() {
            *g = found.map(Arc::new);
        }
        redraw();
        app::invalidate_bar();
    });
}

fn grab_cover() -> Option<Cover> {
    let n = mpv().command_ret(&["screenshot-raw", "video", "bgra"])?;
    let num = |k: &str| n.get(k).and_then(|v| v.as_i64()).filter(|v| *v > 0).map(|v| v as usize);
    let (w, h, stride) = (num("w")?, num("h")?, num("stride")?);
    let Some(crate::mpv::Node::Bytes(data)) = n.get("data") else { return None };
    if stride < w * 4 || data.len() < stride * (h - 1) + w * 4 {
        return None;
    }
    let at = |x: usize, y: usize| {
        let o = y * stride + x * 4;
        [data[o] as u32, data[o + 1] as u32, data[o + 2] as u32]
    };
    let (w, h, px) = shrink(w, h, COVER_SIZE, at);
    Some(Cover { id: IDS.fetch_add(1, Ordering::Relaxed), w, h, px })
}

/// 縮小到 max 以內（取平均，不會有鋸齒）
fn shrink(w: usize, h: usize, max: usize, at: impl Fn(usize, usize) -> [u32; 3]) -> (usize, usize, Vec<u32>) {
    let k = (max as f64 / w.max(h) as f64).min(1.0);
    let (nw, nh) = (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1));
    resample(w, h, nw, nh, at)
}

fn resample(w: usize, h: usize, nw: usize, nh: usize, at: impl Fn(usize, usize) -> [u32; 3]) -> (usize, usize, Vec<u32>) {
    let mut px = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let (y0, y1) = (y * h / nh, ((y + 1) * h / nh).max(y * h / nh + 1).min(h));
        for x in 0..nw {
            let (x0, x1) = (x * w / nw, ((x + 1) * w / nw).max(x * w / nw + 1).min(w));
            let (mut s, mut n) = ([0u32; 3], 0);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let p = at(xx, yy);
                    (0..3).for_each(|i| s[i] += p[i]);
                    n += 1;
                }
            }
            let n = n.max(1);
            px.push((s[0] / n) | ((s[1] / n) << 8) | ((s[2] / n) << 16));
        }
    }
    (nw, nh, px)
}

// ───────────── 標籤與歌詞 ─────────────

fn read_info() -> Info {
    let m = mpv();
    let mut i = Info { id: IDS.fetch_add(1, Ordering::Relaxed), ..Default::default() };
    let mut embedded = String::new();
    if let Some(crate::mpv::Node::Map(v)) = m.get_node("metadata") {
        for (k, v) in &v {
            let v = v.as_str().unwrap_or("").trim();
            match k.to_ascii_lowercase().as_str() {
                "title" => i.title = v.to_string(),
                "artist" => i.artist = v.to_string(),
                "album_artist" if i.artist.is_empty() => i.artist = v.to_string(),
                "album" => i.album = v.to_string(),
                // 有好幾份歌詞時優先用有時間的
                k if (k.starts_with("lyrics") || k.starts_with("unsynced") || k == "syncedlyrics") && (embedded.is_empty() || (!has_time(&embedded) && has_time(v))) => embedded = v.to_string(),
                _ => {}
            }
        }
    }
    if i.title.is_empty() {
        i.title = crate::live::mask(&m.get_str("media-title").unwrap_or_default());
    }
    let path = m.get_str("path").unwrap_or_default();
    let text = find_lrc(&path).unwrap_or(embedded);
    (i.lines, i.synced) = parse_lyrics(&text);
    match fill_mode() {
        "off" => i.lines.iter_mut().for_each(|l| l.words.clear()),
        "line" if i.synced => estimate_words(&mut i.lines),
        _ => {}
    }
    i
}

fn find_lrc(path: &str) -> Option<String> {
    if path.is_empty() || path.contains("://") {
        return None;
    }
    let p = std::path::Path::new(path);
    let (dir, stem) = (p.parent()?, p.file_stem()?.to_string_lossy().into_owned());
    ["", "Lyrics", "歌詞", "歌词"].iter().find_map(|d| {
        let f = dir.join(d).join(format!("{stem}.lrc"));
        // 歌詞檔不會很大，太大的不是歌詞
        if std::fs::metadata(&f).ok()?.len() > 2_000_000 {
            return None;
        }
        std::fs::read(f).ok().map(|b| crate::asstools::decode(&b).0)
    })
}

/// 「mm:ss」「mm:ss.xx」「hh:mm:ss.xx」→ 秒
fn parse_time(s: &str) -> Option<f64> {
    let p: Vec<&str> = s.split(':').collect();
    let n = |x: &str| x.trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v >= 0.0 && v.is_finite());
    match p.as_slice() {
        [m, s] => Some(n(m)? * 60.0 + n(s)?),
        // 有些檔案把小數寫成冒號：[01:23:45]＝1 分 23.45 秒
        [m, s, c] if c.len() == 2 && !c.contains('.') => Some(n(m)? * 60.0 + n(s)? + n(c)? / 100.0),
        [h, m, s] => Some(n(h)? * 3600.0 + n(m)? * 60.0 + n(s)?),
        _ => None,
    }
}

/// 取出行首的 [時間]，回傳（時間們, 剩下的文字）
fn split_times(line: &str) -> (Vec<f64>, &str) {
    let mut v = Vec::new();
    let mut rest = line.trim();
    while let Some((tag, r)) = rest.strip_prefix('[').and_then(|x| x.split_once(']')) {
        let Some(t) = parse_time(tag) else { break };
        v.push(t);
        rest = r.trim_start();
    }
    (v, rest)
}

fn has_time(s: &str) -> bool {
    s.lines().any(|l| !split_times(l).0.is_empty())
}

/// 把一段文字接到 out 後面：連續的空白整理成一個，開頭不留空白
fn push_text(out: &mut String, seg: &str) {
    for c in seg.chars() {
        if !c.is_whitespace() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
}

fn len16(s: &str) -> u32 {
    s.trim_end().encode_utf16().count() as u32
}

/// 拆開逐字時間，回傳（文字, 逐字時間）。
/// 兩種寫法都認得：「<00:10.00>你<00:10.50>好<00:11.00>」和「你[00:10.50]好[00:11.00]」；
/// 每個時間是後面那個字的開始，最後一個時間是這句唱完的時間。沒寫結束時間的 e 先放 NaN。
fn split_words(s: &str, start: f64) -> (String, Vec<Word>) {
    let mut out = String::new();
    let mut words: Vec<Word> = Vec::new();
    let mut seg = String::new();
    let (mut t, mut tagged) = (start, false);
    let mut rest = s;
    let mut flush = |out: &mut String, seg: &mut String, t: f64, e: f64| {
        if !seg.trim().is_empty() {
            push_text(out, seg);
            words.push(Word { t, e, end: len16(out) });
        } else if !seg.is_empty() {
            push_text(out, seg);
        }
        seg.clear();
    };
    while let Some(i) = rest.find(['<', '[']) {
        let (a, b) = rest.split_at(i);
        seg.push_str(a);
        let close = if b.starts_with('<') { '>' } else { ']' };
        match b[1..].split_once(close).and_then(|(tag, r)| Some((parse_time(tag)?, r))) {
            Some((nt, r)) => {
                flush(&mut out, &mut seg, t, nt);
                (t, tagged, rest) = (nt, true, r);
            }
            None => {
                seg.push_str(&b[..1]);
                rest = &b[1..];
            }
        }
    }
    seg.push_str(rest);
    flush(&mut out, &mut seg, t, f64::NAN);
    out.truncate(out.trim_end().len());
    if !tagged {
        words.clear();
    }
    // 有些檔案的逐字時間是從這句開頭算起的
    if words.first().is_some_and(|w| w.t + 1.0 < start) {
        for w in &mut words {
            w.t += start;
            w.e += start;
        }
    }
    // 時間要一路往後；亂掉的就當成沒有逐字時間
    let ok = words.windows(2).all(|p| p[1].t + 0.001 >= p[0].t) && words.iter().all(|w| w.e.is_nan() || w.e + 0.001 >= w.t);
    if !ok {
        words.clear();
    }
    (out, words)
}

/// 補上沒寫的結束時間：到下一個字開始；最後一個字照字數估，但不超過下一句
fn close_words(words: &mut [Word], text: &str, next: f64) {
    let total = len16(text);
    for k in 0..words.len() {
        let from = if k == 0 { 0 } else { words[k - 1].end };
        let nt = words.get(k + 1).map(|w| w.t);
        let w = &mut words[k];
        w.end = w.end.min(total);
        if w.e.is_nan() {
            let est = w.t + (w.end.saturating_sub(from).max(1) as f64 * 0.35).clamp(0.4, 3.0);
            w.e = nt.unwrap_or(if next > w.t + 0.2 { est.min(next) } else { est });
        }
        w.e = w.e.min(nt.unwrap_or(f64::MAX)).max(w.t);
    }
}

/// 一般歌詞（沒有逐字時間）也跑色時用：整句當成一個字，照字數估要唱多久
fn estimate_words(lines: &mut [Line]) {
    let next: Vec<f64> = lines.iter().skip(1).map(|l| l.t).chain([f64::MAX]).collect();
    for (l, next) in lines.iter_mut().zip(next) {
        if !l.words.is_empty() || l.text == "♪" || l.text.is_empty() {
            continue;
        }
        // 中日韓文字一個字大約半秒，英文字母短很多
        let need: f64 = l.text.chars().map(|c| if c.is_whitespace() { 0.0 } else if (c as u32) >= 0x2E80 { 0.5 } else { 0.09 }).sum();
        let gap = next - l.t;
        let dur = if gap < f64::MAX / 2.0 { (gap * 0.9).min((need * 1.6).max(1.5)) } else { need.max(1.5) };
        l.words = vec![Word { t: l.t, e: l.t + dur.max(0.3), end: len16(&l.text) }];
    }
}

/// 這句在時間 t 唱到哪裡：（已經唱完的位置, 正在唱的字的結尾, 這個字唱了幾成）
fn sung(words: &[Word], t: f64) -> (u32, u32, f64) {
    let mut done = 0;
    for w in words {
        if t >= w.e {
            done = w.end;
        } else if t <= w.t {
            break;
        } else {
            return (done, w.end, ((t - w.t) / (w.e - w.t).max(0.001)).clamp(0.0, 1.0));
        }
    }
    (done, done, 0.0)
}

fn parse_lyrics(text: &str) -> (Vec<Line>, bool) {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if !has_time(&text) {
        let mut v: Vec<Line> = text.lines().map(|l| Line { text: l.trim().to_string(), ..Default::default() }).collect();
        while v.last().is_some_and(|l| l.text.is_empty()) {
            v.pop();
        }
        return (v, false);
    }
    let mut offset = 0.0;
    let mut all: Vec<(f64, String, Vec<Word>)> = Vec::new();
    for l in text.lines() {
        let l = l.trim().trim_start_matches('\u{feff}');
        if let Some(o) = l.strip_prefix("[offset:").and_then(|x| x.strip_suffix(']')) {
            // 正數＝歌詞提早
            offset = o.trim().trim_start_matches('+').parse::<f64>().unwrap_or(0.0) / 1000.0;
            continue;
        }
        let (ts, rest) = split_times(l);
        let (s, mut words) = split_words(rest, ts.first().copied().unwrap_or(0.0));
        if ts.len() != 1 {
            // 同一句用在好幾個時間：逐字時間只對得上一個，乾脆不用
            words.clear();
        }
        all.extend(ts.into_iter().map(|t| (t, s.clone(), words.clone())));
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut v: Vec<Line> = Vec::new();
    for (t, s, mut words) in all {
        let t = (t - offset).max(0.0);
        for w in &mut words {
            // 沒寫結束時間的（NaN）留著，後面再補
            w.t = (w.t - offset).max(0.0);
            w.e = if w.e.is_nan() { w.e } else { (w.e - offset).max(0.0) };
        }
        match v.last_mut() {
            Some(p) if (p.t - t).abs() < 0.02 => {
                // 同一個時間的第二句是翻譯
                if p.text.is_empty() {
                    (p.text, p.words) = (s, words);
                } else if !s.is_empty() && p.sub.is_empty() && p.text != s {
                    p.sub = s;
                }
            }
            _ => v.push(Line { t, text: s, sub: String::new(), words }),
        }
    }
    // 空白行是間奏：很短的略過，長的顯示音符
    let next: Vec<f64> = v.iter().skip(1).map(|l| l.t).chain([f64::MAX]).collect();
    let mut k = 0;
    v.retain(|l| {
        k += 1;
        !l.text.is_empty() || (next[k - 1] < f64::MAX && next[k - 1] - l.t >= 4.0)
    });
    v.iter_mut().filter(|l| l.text.is_empty()).for_each(|l| l.text = "♪".into());
    let next: Vec<f64> = v.iter().skip(1).map(|l| l.t).chain([f64::MAX]).collect();
    for (l, next) in v.iter_mut().zip(next) {
        close_words(&mut l.words, &l.text, next);
    }
    (v, true)
}

fn line_at(lines: &[Line], t: f64) -> Option<usize> {
    // 提早一點點換行，和歌聲比較合
    lines.partition_point(|l| l.t <= t + 0.15).checked_sub(1)
}

// ───────────── 時間、捲動 ─────────────

fn now() -> (f64, f64) {
    STATE.with(|s| s.try_borrow().map(|s| (s.time, s.duration)).unwrap_or((0.0, 0.0)))
}

/// 播放時間。mpv 一秒只報幾次，中間用經過的時間補上，跑色才會順
fn clock() -> f64 {
    let (base, at, shown) = CLOCK.with(|c| c.get());
    let (t, paused, speed) = STATE.with(|s| s.try_borrow().map(|s| (s.time, s.paused, s.speed)).unwrap_or((shown, true, 1.0)));
    let mut est = match at {
        Some(at) if !paused && (base - t).abs() < 1e-6 => t + at.elapsed().as_secs_f64().min(0.5) * if speed > 0.0 { speed.min(4.0) } else { 1.0 },
        _ => t,
    };
    // 新報的時間比剛才顯示的早一點點時不倒退（跳轉才會差很多）
    if !paused && est < shown && shown - est < 0.12 {
        est = shown;
    }
    CLOCK.with(|c| c.set((base, at, est)));
    est
}

const TIMER_ANIM: usize = 0x4D55;
const TIMER_TOAST: usize = 0x4D56;
const TIMER_KARA: usize = 0x4D57;
/// 字比歌聲早一點點亮，看起來比較合
const WORD_LEAD: f64 = 0.05;

unsafe extern "system" fn on_kara(h: HWND, _: u32, id: usize, _: u32) {
    if !kara_step() {
        KillTimer(h, id);
        KARA_ON.with(|c| c.set(false));
    }
}

/// 有句子在跑色時開始定時重畫那一句；step＝現在就先畫一次（時間剛更新）
fn kara_kick(step: bool) {
    if KARA.with(|k| k.try_borrow().map(|k| k.is_none()).unwrap_or(true)) {
        return;
    }
    unsafe {
        let go = if step { kara_step() } else { !STATE.with(|s| s.try_borrow().map(|s| s.paused).unwrap_or(true)) };
        if go && !KARA_ON.with(|c| c.replace(true)) {
            SetTimer(app::hmain(), TIMER_KARA, 33, Some(on_kara));
        }
    }
}

unsafe extern "system" fn on_anim(h: HWND, _: u32, id: usize, _: u32) {
    let s = SCROLL.with(|s| s.get());
    if s.start.is_none_or(|t| t.elapsed().as_secs_f64() * 1000.0 >= ANIM_MS) {
        KillTimer(h, id);
        SCROLL.with(|x| x.set(Scroll { from: s.to, start: None, ..s }));
    }
    redraw();
}

unsafe extern "system" fn on_toast_end(h: HWND, _: u32, id: usize, _: u32) {
    KillTimer(h, id);
    redraw();
}

/// 播放時間更新
pub fn tick() {
    if !active() {
        return;
    }
    CLOCK.with(|c| c.set((now().0, Some(Instant::now()), c.get().2)));
    app::hide_child_if_shown();
    let i = info();
    if i.lines.is_empty() {
        return;
    }
    if i.synced {
        if line_at(&i.lines, clock()) != SCROLL.with(|s| s.get()).cur {
            redraw();
        } else {
            kara_kick(true);
        }
    } else {
        // 沒有時間的歌詞：照播放進度慢慢往下捲，不用每次都重畫
        thread_local!(static LAST: Cell<Option<Instant>> = const { Cell::new(None) });
        if LAST.with(|l| l.get()).is_none_or(|t| t.elapsed().as_millis() > 300) {
            LAST.with(|l| l.set(Some(Instant::now())));
            redraw();
        }
    }
}

pub fn on_sub_text(s: &str) {
    if let Ok(mut g) = SUB.lock() {
        *g = s.to_string();
    }
    if active() {
        redraw();
    }
}

/// mpv 的 OSD 在這一頁看不到，提示文字改由我們畫
pub fn toast(s: &str, ms: u64) {
    if !active() {
        return;
    }
    let s = if s.contains("${") { mpv().command_ret(&["expand-text", s]).and_then(|n| n.as_str().map(String::from)).unwrap_or_default() } else { s.to_string() };
    if let Ok(mut g) = TOAST.lock() {
        *g = (!s.trim().is_empty()).then(|| (Msg::Text(s), Instant::now() + Duration::from_millis(ms.clamp(500, 10_000))));
    }
    redraw();
}

/// 待機畫面的提示文字
pub fn toast_idle(s: &str, ms: u64) {
    if !app::idle_screen() {
        return;
    }
    if let Ok(mut g) = TOAST.lock() {
        *g = Some((Msg::Text(s.to_string()), Instant::now() + Duration::from_millis(ms)));
    }
    redraw();
}

/// 音量提示；回傳 false＝目前是 mpv 的畫面，用原本的提示
pub fn show_volume(vol: f64, max: f64, muted: bool) -> bool {
    if !active() && !app::idle_screen() {
        return false;
    }
    if let Ok(mut g) = TOAST.lock() {
        *g = Some((Msg::Volume(vol, max.max(1.0), muted), Instant::now() + Duration::from_millis(1500)));
    }
    redraw();
    true
}

/// 控制列用：「曲名 － 演出者」
pub fn bar_title() -> Option<String> {
    let i = info();
    if !active() || i.title.is_empty() {
        return None;
    }
    Some(if i.artist.is_empty() { i.title.clone() } else { format!("{} － {}", i.title, i.artist) })
}

// ───────────── 滑鼠 ─────────────

fn hit(x: i32, y: i32) -> Option<usize> {
    if !active() || !info().synced {
        return None;
    }
    RECTS.with(|r| r.borrow().iter().find(|(_, r)| pt_in(r, x, y)).map(|(i, _)| *i))
}

pub fn mouse_move(x: i32, y: i32) {
    let h = hit(x, y);
    if HOVER.with(|c| c.replace(h)) != h {
        redraw();
    }
}

pub fn mouse_leave() {
    if HOVER.with(|c| c.replace(None)).is_some() {
        redraw();
    }
}

pub fn set_cursor() -> bool {
    if active() && HOVER.with(|c| c.get()).is_some() {
        unsafe {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
        }
        return true;
    }
    false
}

/// 按下：點到歌詞就跳過去；回傳 true＝已處理
pub fn lbutton_down(x: i32, y: i32) -> bool {
    let Some(i) = hit(x, y) else { return false };
    PRESSED.with(|p| p.set(true));
    if let Some(l) = info().lines.get(i) {
        mpv().cmd(&["seek", &format!("{:.3}", l.t), "absolute+exact"]);
    }
    true
}

pub fn lbutton_up() -> bool {
    PRESSED.with(|p| p.replace(false))
}

// ───────────── 畫面 ─────────────

fn fonts(dpi: u32, th: &theme::Colors) -> [HFONT; 3] {
    FONTS.with(|c| {
        let (f, d, k) = c.get();
        if d == font_key(dpi) && k == th.font && !f[0].is_null() {
            return f;
        }
        for x in f {
            if !x.is_null() {
                unsafe { DeleteObject(x as _) };
            }
        }
        let face = theme::font_face(th);
        let n = [make_font(18, dpi, face), make_font(25, dpi, face), make_font(15, dpi, face)];
        c.set((n, font_key(dpi), th.font));
        n
    })
}

unsafe fn text(dc: HDC, s: &str, r: &RECT, c: COLORREF, fmt: DRAW_TEXT_FORMAT) {
    let t: Vec<u16> = s.encode_utf16().collect();
    let mut rc = *r;
    SetTextColor(dc, c);
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, fmt | DT_NOPREFIX);
    }
}

unsafe fn text_h(dc: HDC, s: &str, w: i32) -> i32 {
    let t: Vec<u16> = s.encode_utf16().collect();
    let mut rc = rect(0, 0, w, 0);
    if t.is_empty() {
        return 0;
    }
    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut rc, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
    rc.bottom
}

/// 圓角封面（縮放一次後快取）；控制列小圖示也用這個
pub fn draw_cover(g: &G, c: &Cover, r: &RECT, radius: i32) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w <= 0 || h <= 0 {
        return false;
    }
    SCALED.with(|s| {
        let Ok(mut s) = s.try_borrow_mut() else { return false };
        let small = w < 100;
        let mut tmp;
        let px = if small {
            // 小圖直接算，不佔大封面的快取
            tmp = resample_cover(c, w as usize, h as usize);
            &mut tmp
        } else {
            if (s.0, s.1, s.2) != (c.id, w, h) {
                *s = (c.id, w, h, resample_cover(c, w as usize, h as usize));
            }
            &mut s.3
        };
        g.round_texture(r, radius, px.as_mut_ptr(), w, h, -r.left, -r.top)
    })
}

/// 裁成 nw:nh 的比例再縮放；放大時用雙線性
fn resample_cover(c: &Cover, nw: usize, nh: usize) -> Vec<u32> {
    let k = (c.w as f64 / nw as f64).min(c.h as f64 / nh as f64);
    let (cw, ch) = (((nw as f64 * k) as usize).clamp(1, c.w), ((nh as f64 * k) as usize).clamp(1, c.h));
    let (ox, oy) = ((c.w - cw) / 2, (c.h - ch) / 2);
    let at = |x: usize, y: usize| {
        let p = c.px[(oy + y.min(ch - 1)) * c.w + ox + x.min(cw - 1)];
        [p & 0xff, (p >> 8) & 0xff, (p >> 16) & 0xff]
    };
    if k >= 1.5 {
        return resample(cw, ch, nw, nh, at).2;
    }
    let mut v = Vec::with_capacity(nw * nh);
    for y in 0..nh {
        let fy = ((y as f64 + 0.5) * ch as f64 / nh as f64 - 0.5).max(0.0);
        let (y0, ty) = (fy as usize, fy.fract());
        for x in 0..nw {
            let fx = ((x as f64 + 0.5) * cw as f64 / nw as f64 - 0.5).max(0.0);
            let (x0, tx) = (fx as usize, fx.fract());
            let (a, b, d, e) = (at(x0, y0), at(x0 + 1, y0), at(x0, y0 + 1), at(x0 + 1, y0 + 1));
            let q = |i: usize| ((a[i] as f64 * (1.0 - tx) + b[i] as f64 * tx) * (1.0 - ty) + (d[i] as f64 * (1.0 - tx) + e[i] as f64 * tx) * ty + 0.5) as u32;
            v.push(q(0) | q(1) << 8 | q(2) << 16);
        }
    }
    v
}

pub unsafe fn paint(dc: HDC, rc: &RECT, dpi: u32) {
    app::step("music_paint");
    // 等一下畫到正在唱的那句時會重新記
    kara_clear();
    // 視窗大（全螢幕）時整頁跟著放大；每 10% 一級，拉視窗時不用一直重建字型
    let k = (rc.right as f32 / sc(960, dpi) as f32).min(rc.bottom as f32 / sc(520, dpi) as f32).clamp(1.0, 1.8);
    let dpi = (dpi as f32 * (k * 10.0).floor() / 10.0) as u32;
    let th = crate::idlecfg::themed();
    let s = |v: i32| sc(v, dpi);
    let b = CreateSolidBrush(th.idle_bg);
    FillRect(dc, rc, b);
    DeleteObject(b as _);
    crate::glass::backdrop(dc, hvideo(), rc);
    let g = G::new(dc);
    SetBkMode(dc, TRANSPARENT as _);
    let i = info();
    let cov = cover();
    let sub = SUB.lock().map(|g| g.trim().to_string()).unwrap_or_default();
    let (w, h) = (rc.right, (rc.bottom - app::overlay_reserve()).max(1));
    let has_text = !i.lines.is_empty() || !sub.is_empty();
    let [_, f_big, f_small] = fonts(dpi, &th);
    let old = SelectObject(dc, f_big as _);

    // 版面：夠寬而且有歌詞時左右分開，否則置中
    let split = has_text && w >= s(640);
    let col = if split { rect(s(28), 0, w * 42 / 100, h) } else { rect(s(20), 0, w - s(20), h) };
    let meta_h = s(34) + s(24) * (!i.artist.is_empty()) as i32 + s(22) * (!i.album.is_empty()) as i32;
    // 直排時下面要留三行歌詞
    let below = if has_text && !split { s(130) } else { 0 };
    let ratio = cov.as_ref().map(|c| (c.w as f64 / c.h as f64).clamp(0.75, 1.78)).unwrap_or(1.0);
    let max_h = (h - meta_h - below - s(64)).min(h * 66 / 100).min(s(560));
    let mut cw = ((max_h as f64 * ratio) as i32).min(col.right - col.left);
    let mut ch = (cw as f64 / ratio) as i32;
    if ch < s(56) {
        // 視窗太矮：不畫封面
        (cw, ch) = (0, 0);
    }
    let top = ((h - below - ch - meta_h - s(18)) / 2).max(s(10));
    let cx = (col.left + col.right) / 2;
    if ch > 0 {
        let r = rect(cx - cw / 2, top, cx - cw / 2 + cw, top + ch);
        let rad = s(14);
        if let Some(g) = &g {
            // 柔和的陰影
            for k in (1..=10).rev() {
                let e = s(k);
                g.round_rect(&rect(r.left - e, r.top - e + s(6), r.right + e, r.bottom + e + s(6)), rad + e, argb(0, if th.dark { 9 } else { 5 }));
            }
            if !cov.as_ref().is_some_and(|c| draw_cover(g, c, &r, rad)) {
                g.round_gradient(&r, rad, argb(mix(th.accent, 0xFFFFFF, 0.25), 255), argb(mix(th.accent, th.glow[2], 0.7), 255));
                let f = make_font(ch * 40 / 100 * 96 / dpi as i32, dpi, crate::bar::icon_font());
                let o = SelectObject(dc, f as _);
                text(dc, "\u{E8D6}", &r, 0xFFFFFF, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
                SelectObject(dc, o);
                DeleteObject(f as _);
            }
            g.round_outline(&r, rad, argb(0xFFFFFF, if th.dark { 38 } else { 120 }), 1.0);
        }
    }
    // 曲名、演出者、專輯
    let mut y = top + ch + s(18);
    let one = DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
    SelectObject(dc, f_big as _);
    text(dc, &i.title, &rect(col.left, y, col.right, y + s(34)), th.idle_text, one);
    y += s(34);
    SelectObject(dc, f_small as _);
    if !i.artist.is_empty() {
        text(dc, &i.artist, &rect(col.left, y, col.right, y + s(24)), mix(th.idle_text, th.idle_dim, 0.35), one);
        y += s(24);
    }
    if !i.album.is_empty() {
        text(dc, &i.album, &rect(col.left, y, col.right, y + s(22)), mix(th.idle_text, th.idle_dim, 0.8), one);
        y += s(22);
    }
    // 歌詞
    RECTS.with(|r| r.borrow_mut().clear());
    if has_text {
        let area = if split { rect(col.right + s(28), s(20), w - s(28), h - s(16)) } else { rect(s(20), y + s(8), w - s(20), h - s(8)) };
        if i.lines.is_empty() {
            // 只有字幕：置中顯示目前這句
            SelectObject(dc, f_big as _);
            let hh = text_h(dc, &sub, area.right - area.left);
            let y = area.top + ((area.bottom - area.top - hh) / 2).max(0);
            text(dc, &sub, &rect(area.left, y, area.right, area.bottom), th.idle_text, DT_CENTER | DT_WORDBREAK);
        } else {
            paint_lyrics(dc, &i, &area, dpi, &th, !split);
        }
    }
    paint_toast(dc, g.as_ref(), dpi, &th, w);
    SelectObject(dc, old);
}

unsafe fn paint_lyrics(dc: HDC, i: &Info, area: &RECT, dpi: u32, th: &theme::Colors, center: bool) {
    let s = |v: i32| sc(v, dpi);
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    if aw < s(60) || ah < s(24) {
        return;
    }
    let [f_line, f_big, f_small] = fonts(dpi, th);
    let key = (i.id, aw, font_key(dpi), th.font);
    let (pos, total) = HEIGHTS.with(|c| {
        let mut c = c.borrow_mut();
        if c.key != key {
            let gap = s(14);
            let mut y = 0;
            // 高度用大字型算：換到目前這句變大時，前後不會跳動
            let v = i
                .lines
                .iter()
                .map(|l| {
                    SelectObject(dc, if i.synced { f_big } else { f_line } as _);
                    // 會跑色的句子自己斷行，高度也要照自己的算
                    let a = if l.words.is_empty() { text_h(dc, if l.text.is_empty() { " " } else { &l.text }, aw) } else { wrap(dc, &l.text.encode_utf16().collect::<Vec<_>>(), aw).len() as i32 * line_h(dc) };
                    SelectObject(dc, f_small as _);
                    let b = if l.sub.is_empty() { 0 } else { text_h(dc, &l.sub, aw) + s(2) };
                    let r = (y, a + b, a);
                    y += a + b + if i.synced { gap } else { s(4) };
                    r
                })
                .collect();
            *c = Heights { key, v };
            SCROLL.with(|s| s.set(Scroll::default()));
        }
        let total = c.v.last().map(|x| x.0 + x.1).unwrap_or(0);
        (c.v.clone(), total)
    });
    let (t, dur) = (if i.synced { clock() } else { now().0 }, now().1);
    let mut sc_ = SCROLL.with(|x| x.get());
    let ease = |x: &Scroll| match x.start {
        Some(st) => {
            let k = (st.elapsed().as_secs_f64() * 1000.0 / ANIM_MS).clamp(0.0, 1.0);
            x.from + (x.to - x.from) * (1.0 - (1.0 - k).powi(3))
        }
        None => x.to,
    };
    let anchor = ah * if center { 50 } else { 42 } / 100;
    if i.synced {
        let cur = line_at(&i.lines, t);
        let target = cur.and_then(|c| pos.get(c)).or(pos.first()).map(|p| (p.0 + p.1 / 2 - anchor) as f64).unwrap_or(0.0);
        if (target - sc_.to).abs() > 0.5 || cur != sc_.cur {
            let first = sc_.cur.is_none() && sc_.start.is_none() && sc_.to == 0.0;
            sc_ = Scroll { cur, from: if first { target } else { ease(&sc_) }, to: target, start: (!first).then(Instant::now) };
            SCROLL.with(|x| x.set(sc_));
            if !first {
                SetTimer(app::hmain(), TIMER_ANIM, 15, Some(on_anim));
            }
        }
    } else {
        let k = if dur > 0.0 { (t / dur).clamp(0.0, 1.0) } else { 0.0 };
        sc_ = Scroll { to: ((total - ah).max(0) as f64 * k).round(), ..Default::default() };
        if total < ah {
            sc_.to = -((ah - total) / 2) as f64;
        }
    }
    let off = ease(&sc_).round() as i32;
    let hover = HOVER.with(|h| h.get());
    let save = SaveDC(dc);
    IntersectClipRect(dc, area.left, area.top, area.right, area.bottom);
    let al = if center { DT_CENTER } else { DT_LEFT } | DT_WORDBREAK;
    let mut rects = Vec::new();
    for (n, (l, (ly, lh, main))) in i.lines.iter().zip(&pos).enumerate() {
        let y = area.top + ly - off;
        if y + lh < area.top {
            continue;
        }
        if y > area.bottom {
            break;
        }
        let r = rect(area.left, y, area.right, y + lh);
        // 離中心越遠越淡，上下邊緣自然消失
        let mid = (y + lh / 2 - area.top) as f32 / ah as f32;
        let edge = (mid.min(1.0 - mid) / 0.16).clamp(0.0, 1.0);
        let is_cur = i.synced && sc_.cur == Some(n);
        let bg = crate::glass::color_at(hvideo(), area.left + aw / 4, y + lh / 2).unwrap_or(th.idle_bg);
        let base = if is_cur || !i.synced || hover == Some(n) { th.idle_text } else { mix(th.idle_text, th.idle_dim, 0.75) };
        let c = if is_cur { base } else { mix(mix(base, bg, 0.8), base, edge) };
        SelectObject(dc, if is_cur { f_big } else { f_line } as _);
        // 小字型在保留的高度裡上下置中
        let mh = if is_cur || !i.synced { *main } else { text_h(dc, &l.text, aw).min(*main) };
        let my = y + (main - mh) / 2;
        let hi = mix(th.accent, th.idle_text, 0.35);
        // 翻譯先畫：跑色的那句要連同它後面的畫面一起記下來
        if !l.sub.is_empty() {
            SelectObject(dc, f_small as _);
            text(dc, &l.sub, &rect(r.left, y + main + s(2), r.right, r.bottom + s(4)), if is_cur { base } else { mix(c, bg, 0.2) }, al);
            SelectObject(dc, if is_cur { f_big } else { f_line } as _);
        }
        if is_cur && !l.words.is_empty() {
            // 逐字跑色：唱過的用強調色，還沒唱的用一般文字色
            let t16: Vec<u16> = l.text.encode_utf16().collect();
            let rows = wrap(dc, &t16, aw);
            let lh = line_h(dc);
            let st = KaraStyle { left: area.left, width: aw, center, base: th.idle_text, hi };
            let kr = rect(area.left, (my - s(6)).max(area.top), area.right, (my + rows.len() as i32 * lh + s(6)).min(area.bottom));
            let strip = Strip::grab(dc, &kr);
            draw_rows(dc, &t16, &rows, my, lh, &st, fill_px(&rows, &l.words, t + WORD_LEAD));
            if let Some(strip) = strip {
                KARA.with(|k| *k.borrow_mut() = Some(Kara { id: i.id, line: n, r: kr, strip, y: my, lh, st, font: f_big, text: t16, rows }));
            }
        } else {
            text(dc, &l.text, &rect(r.left, my, r.right, my + mh + s(4)), if is_cur { hi } else { c }, al);
        }
        rects.push((n, rect(r.left, r.top.max(area.top), r.right, r.bottom.min(area.bottom))));
    }
    RestoreDC(dc, save);
    RECTS.with(|r| *r.borrow_mut() = rects);
    kara_kick(false);
}

// ───────────── 逐字跑色 ─────────────

/// 排好的一列：文字是 [a, a+n)，下一列從 next 開始（中間是列尾的空白）
struct Row {
    a: usize,
    n: usize,
    next: usize,
    w: i32,
    /// 列內每個字元右邊的位置
    dx: Vec<i32>,
}

struct KaraStyle {
    left: i32,
    width: i32,
    center: bool,
    /// 還沒唱的顏色、唱過的顏色
    base: COLORREF,
    hi: COLORREF,
}

/// 正在唱的那句後面的背景（還沒畫字），重畫那一句時先貼回去
struct Strip(HBITMAP);

impl Strip {
    unsafe fn grab(dc: HDC, r: &RECT) -> Option<Strip> {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return None;
        }
        let bmp = CreateCompatibleBitmap(dc, w, h);
        if bmp.is_null() {
            return None;
        }
        let m = CreateCompatibleDC(dc);
        let o = SelectObject(m, bmp as _);
        BitBlt(m, 0, 0, w, h, dc, r.left, r.top, SRCCOPY);
        SelectObject(m, o);
        DeleteDC(m);
        Some(Strip(bmp))
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.0 as _) };
    }
}

struct Kara {
    /// 歌詞編號、第幾句
    id: u64,
    line: usize,
    /// 這句在畫面上的範圍
    r: RECT,
    strip: Strip,
    y: i32,
    lh: i32,
    st: KaraStyle,
    font: HFONT,
    text: Vec<u16>,
    rows: Vec<Row>,
}

fn kara_clear() {
    KARA.with(|k| {
        if let Ok(mut k) = k.try_borrow_mut() {
            *k = None;
        }
    });
}

unsafe fn line_h(dc: HDC) -> i32 {
    let mut tm: TEXTMETRICW = std::mem::zeroed();
    GetTextMetricsW(dc, &mut tm);
    tm.tmHeight.max(1)
}

fn is_space(u: u16) -> bool {
    u == 0x20 || u == 0x3000
}

/// 可不可以在 t[j] 前面換行：空白處、中日韓文字之間可以，標點不放在列首（或列尾）
fn can_break(t: &[u16], j: usize) -> bool {
    let (p, c) = (t[j - 1], t[j]);
    if (0xDC00..=0xDFFF).contains(&c) {
        // 兩個單位組成的字不能拆開
        return false;
    }
    if is_space(p) || is_space(c) {
        return true;
    }
    let cjk = |u: u16| matches!(u, 0x2E80..=0xDFFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF);
    if !cjk(p) && !cjk(c) {
        return false;
    }
    const NO_START: &str = "、。，．！？：；）〕］｝〉》」』】…—ー々〜～’”％,.!?:;)]}";
    const NO_END: &str = "（〔［｛〈《「『【‘“([{";
    !NO_START.encode_utf16().any(|x| x == c) && !NO_END.encode_utf16().any(|x| x == p)
}

/// 照寬度斷行（規則和 DT_WORDBREAK 差不多），順便量出每個字的位置；要先選好字型
unsafe fn wrap(dc: HDC, t: &[u16], max_w: i32) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut a = 0;
    while a < t.len() {
        let len = t.len() - a;
        let mut dx = vec![0i32; len];
        let (mut fit, mut sz) = (0i32, SIZE { cx: 0, cy: 0 });
        GetTextExtentExPointW(dc, t[a..].as_ptr(), len as i32, max_w.max(1), &mut fit, dx.as_mut_ptr(), &mut sz);
        if fit <= 0 {
            // 連一個字都放不下：還是放一個
            GetTextExtentPoint32W(dc, t[a..].as_ptr(), 1, &mut sz);
            (fit, dx[0]) = (1, sz.cx);
        }
        let mut b = a + (fit as usize).min(len);
        if b < t.len() {
            match (a + 1..=b).rev().find(|&j| can_break(t, j)) {
                Some(j) => b = j,
                // 很長的英文字只能硬切，但不切在兩個單位組成的字中間
                None if (0xDC00..=0xDFFF).contains(&t[b]) => b = if b > a + 1 { b - 1 } else { b + 1 },
                None => {}
            }
        }
        let mut n = (b - a).min(fit as usize);
        while n > 0 && is_space(t[a + n - 1]) {
            n -= 1;
        }
        let mut next = b;
        while next < t.len() && is_space(t[next]) {
            next += 1;
        }
        dx.truncate(n);
        rows.push(Row { a, n, next, w: dx.last().copied().unwrap_or(0), dx });
        a = next;
    }
    rows
}

/// 把各列接成一長條後，位置 p 前面有多寬
fn flat(rows: &[Row], p: usize) -> i32 {
    let mut acc = 0;
    for r in rows {
        if p <= r.a {
            break;
        }
        if p < r.next {
            let k = p - r.a;
            return acc + if k >= r.n { r.w } else { r.dx[k - 1] };
        }
        acc += r.w;
    }
    acc
}

/// 時間 t 時唱到第幾個像素（各列接成一長條來算）
fn fill_px(rows: &[Row], words: &[Word], t: f64) -> f64 {
    let (done, cur, f) = sung(words, t);
    let a = flat(rows, done as usize) as f64;
    a + (flat(rows, cur as usize) as f64 - a) * f
}

/// 畫一句：前 fill 像素（唱過的）用 hi，其餘用 base；兩邊各自裁切，邊緣才不會有雜色
unsafe fn draw_rows(dc: HDC, t: &[u16], rows: &[Row], y: i32, lh: i32, st: &KaraStyle, fill: f64) {
    let al = SetTextAlign(dc, TA_LEFT | TA_TOP);
    let mut acc = 0;
    for (k, r) in rows.iter().enumerate() {
        let x = st.left + if st.center { (st.width - r.w) / 2 } else { 0 };
        let yy = y + k as i32 * lh;
        let fw = (fill - acc as f64).clamp(0.0, r.w as f64).round() as i32;
        acc += r.w;
        if r.n == 0 {
            continue;
        }
        // 字可能比量到的寬度多出一點（斜的筆畫），上下左右都留一些
        let (top, bottom, far) = (yy - lh / 4, yy + lh + lh / 4, lh);
        let parts = [(fw > 0, x - far, if fw >= r.w { x + r.w + far } else { x + fw }, st.hi), (fw < r.w, if fw > 0 { x + fw } else { x - far }, x + r.w + far, st.base)];
        for (on, l, rr, c) in parts {
            if on {
                let sv = SaveDC(dc);
                IntersectClipRect(dc, l, top, rr, bottom);
                SetTextColor(dc, c);
                ExtTextOutW(dc, x, yy, 0, null(), t[r.a..].as_ptr(), r.n as u32, null());
                RestoreDC(dc, sv);
            }
        }
    }
    SetTextAlign(dc, al);
}

/// 只重畫正在唱的那一句（整頁重畫太慢，跑色一秒要畫三十次）；回傳 false＝不用再跑
unsafe fn kara_step() -> bool {
    if !active() {
        kara_clear();
        return false;
    }
    let i = info();
    let t = clock();
    let paused = STATE.with(|s| s.try_borrow().map(|s| s.paused).unwrap_or(false));
    KARA.with(|k| {
        let Ok(k) = k.try_borrow() else { return true };
        let Some(k) = k.as_ref() else { return false };
        let Some(l) = i.lines.get(k.line).filter(|_| i.id == k.id) else { return false };
        if line_at(&i.lines, t) != Some(k.line) {
            // 換句了：整頁重畫（會捲動）
            redraw();
            return !paused;
        }
        // 捲動的動畫本來就一直在整頁重畫；字型換過的話等整頁重畫
        if SCROLL.with(|s| s.get()).start.is_some() || FONTS.with(|f| f.get().0[1]) != k.font {
            return true;
        }
        // 上面有提示（音量）蓋著時整頁重畫，不然會把提示蓋掉
        if k.r.top < k.lh * 3 && TOAST.lock().map(|t| t.is_some()).unwrap_or(false) {
            redraw();
            return !paused;
        }
        let hv = hvideo();
        if IsWindowVisible(hv) != 0 {
            let (w, h) = (k.r.right - k.r.left, k.r.bottom - k.r.top);
            let wdc = GetDC(hv);
            let m = CreateCompatibleDC(wdc);
            let bmp = CreateCompatibleBitmap(wdc, w, h);
            let ob = SelectObject(m, bmp as _);
            let sdc = CreateCompatibleDC(wdc);
            let os = SelectObject(sdc, k.strip.0 as _);
            BitBlt(m, 0, 0, w, h, sdc, 0, 0, SRCCOPY);
            SelectObject(sdc, os);
            DeleteDC(sdc);
            // 用畫面座標畫
            SetViewportOrgEx(m, -k.r.left, -k.r.top, null_mut());
            SetBkMode(m, TRANSPARENT as _);
            let of = SelectObject(m, k.font as _);
            draw_rows(m, &k.text, &k.rows, k.y, k.lh, &k.st, fill_px(&k.rows, &l.words, t + WORD_LEAD));
            SelectObject(m, of);
            SetViewportOrgEx(m, 0, 0, null_mut());
            BitBlt(wdc, k.r.left, k.r.top, w, h, m, 0, 0, SRCCOPY);
            SelectObject(m, ob);
            DeleteObject(bmp as _);
            DeleteDC(m);
            ReleaseDC(hv, wdc);
        }
        !paused
    })
}

/// 初始頁的提示（目前只有音量）
pub unsafe fn paint_idle_toast(dc: HDC, rc: &RECT, dpi: u32) {
    let g = G::new(dc);
    SetBkMode(dc, TRANSPARENT as _);
    let old = SelectObject(dc, fonts(dpi, &theme::cur())[2] as _);
    paint_toast(dc, g.as_ref(), dpi, &crate::idlecfg::themed(), rc.right);
    SelectObject(dc, old);
}

/// 音量：圖示、音量條（超過 100% 用橘色）、數字
unsafe fn paint_volume(dc: HDC, g: Option<&G>, dpi: u32, th: &theme::Colors, w: i32, (vol, max, muted): (f64, f64, bool)) {
    let s = |v: i32| sc(v, dpi);
    let pw = s(300).min(w - s(20));
    let r = rect((w - pw) / 2, s(14), (w + pw) / 2, s(58));
    match g {
        Some(g) => {
            g.round_rect(&r, s(22), argb(th.idle_card, 240));
            g.round_outline(&r, s(22), argb(th.accent, 120), 1.0);
        }
        None => {
            let b = CreateSolidBrush(th.idle_card);
            FillRect(dc, &r, b);
            DeleteObject(b as _);
        }
    }
    let f = make_font(18, dpi, crate::bar::icon_font());
    let old = SelectObject(dc, f as _);
    let mute = muted || vol < 0.5;
    text(dc, if mute { "\u{E74F}" } else { "\u{E767}" }, &rect(r.left + s(12), r.top, r.left + s(40), r.bottom), th.idle_text, DT_CENTER | DT_SINGLELINE | DT_VCENTER);
    SelectObject(dc, old);
    DeleteObject(f as _);
    let label = if muted { crate::lang::tr("vo.muted") } else { format!("{vol:.0}%") };
    text(dc, &label, &rect(r.right - s(74), r.top, r.right - s(16), r.bottom), th.idle_text, DT_RIGHT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    let cy = (r.top + r.bottom) / 2;
    let bar = rect(r.left + s(50), cy - s(3), r.right - s(84), cy + s(3));
    let len = (bar.right - bar.left) as f64;
    let x = |v: f64| bar.left + (len * (v / max).clamp(0.0, 1.0)) as i32;
    if let Some(g) = g {
        g.round_rect(&bar, s(3), argb(th.idle_dim, 80));
        let end = x(vol);
        if end > bar.left + s(2) {
            if !muted && vol > 100.5 {
                g.round_rect(&rect(bar.left, bar.top, end, bar.bottom), s(3), argb(0x002A_9DF5, 255));
            }
            let c = if muted { th.idle_dim } else { th.accent };
            g.round_rect(&rect(bar.left, bar.top, x(vol.min(100.0)), bar.bottom), s(3), argb(c, 255));
        }
    }
}

/// 上方的提示文字
unsafe fn paint_toast(dc: HDC, g: Option<&G>, dpi: u32, th: &theme::Colors, w: i32) {
    let msg = {
        let Ok(mut t) = TOAST.lock() else { return };
        match t.as_ref() {
            Some((_, end)) if *end <= Instant::now() => {
                *t = None;
                return;
            }
            Some((m, end)) => (m.clone(), end.saturating_duration_since(Instant::now())),
            None => return,
        }
    };
    let s = |v: i32| sc(v, dpi);
    SetTimer(app::hmain(), TIMER_TOAST, msg.1.as_millis() as u32 + 20, Some(on_toast_end));
    SelectObject(dc, fonts(dpi, th)[2] as _);
    let txt = match msg.0 {
        Msg::Volume(v, m, q) => return paint_volume(dc, g, dpi, th, w, (v, m, q)),
        Msg::Text(t) => t,
    };
    let t: Vec<u16> = txt.encode_utf16().collect();
    let mut m = rect(0, 0, (w - s(80)).max(s(100)), 0);
    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut m, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX);
    let x = (w - m.right) / 2;
    let r = rect(x - s(16), s(14), x + m.right + s(16), s(14) + m.bottom + s(16));
    if let Some(g) = g {
        g.round_rect(&r, s(14), argb(th.idle_card, 235));
        g.round_outline(&r, s(14), argb(th.accent, 120), 1.0);
    }
    text(dc, &txt, &rect(x, r.top + s(8), x + m.right, r.bottom), th.idle_text, DT_LEFT | DT_WORDBREAK);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_basic() {
        let (v, s) = parse_lyrics("[ti:x]\n[00:12.50]第一句\n[00:05.00][01:05.00]重複\n[00:12.50]first line\n");
        assert!(s);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].t, v[0].text.as_str()), (5.0, "重複"));
        assert_eq!((v[1].text.as_str(), v[1].sub.as_str()), ("第一句", "first line"));
        assert_eq!(v[2].t, 65.0);
        assert_eq!(line_at(&v, 0.0), None);
        assert_eq!(line_at(&v, 6.0), Some(0));
        assert_eq!(line_at(&v, 99.0), Some(2));
    }

    #[test]
    fn lrc_words_offset_gaps() {
        let (v, _) = parse_lyrics("[offset:+500]\r\n[00:10.00]<00:10.00>你 <00:10.50>好 a<b\r\n[00:12.00]\r\n[00:13.00]短\r\n[00:20.00]\r\n[00:30.00]長\r\n[00:40.00]\r\n");
        assert_eq!(v[0].t, 9.5);
        assert_eq!(v[0].text, "你 好 a<b");
        let t: Vec<&str> = v.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(t, ["你 好 a<b", "短", "♪", "長"]);
    }

    #[test]
    fn lrc_word_times() {
        // 角括號寫法：最後一個時間是整句結束
        let (v, _) = parse_lyrics("[00:10.00]<00:10.00>When <00:10.50>the <00:11.00>truth<00:12.00>\n[00:10.00]翻譯\n[00:20.00]一般的句子\n");
        assert_eq!(v[0].text, "When the truth");
        assert_eq!(v[0].sub, "翻譯");
        assert_eq!(v[0].words, [Word { t: 10.0, e: 10.5, end: 4 }, Word { t: 10.5, e: 11.0, end: 8 }, Word { t: 11.0, e: 12.0, end: 14 }]);
        assert!(v[1].words.is_empty());
        // 方括號寫法、沒寫結束時間：最後一個字照字數估，不超過下一句
        let (v, _) = parse_lyrics("[00:10.00]你[00:10.30]好[00:10.60]嗎\n[00:10.80]下一句\n");
        assert_eq!(v[0].text, "你好嗎");
        assert_eq!(v[0].words, [Word { t: 10.0, e: 10.3, end: 1 }, Word { t: 10.3, e: 10.6, end: 2 }, Word { t: 10.6, e: 10.8, end: 3 }]);
        // 字和字中間有停頓：<結束><開始>
        let (v, _) = parse_lyrics("[00:10.00]<00:10.00>你<00:10.30><00:11.00>好<00:11.50>");
        assert_eq!(v[0].words, [Word { t: 10.0, e: 10.3, end: 1 }, Word { t: 11.0, e: 11.5, end: 2 }]);
        // 從句首算起的時間、offset
        let (v, _) = parse_lyrics("[offset:1000]\n[01:00.00]<00:00.00>a<00:00.50>b<00:01.00>");
        assert_eq!(v[0].words, [Word { t: 59.0, e: 59.5, end: 1 }, Word { t: 59.5, e: 60.0, end: 2 }]);
        // 時間倒退、重複用在好幾個時間的句子：當成沒有逐字時間
        assert!(parse_lyrics("[00:10.00]<00:12.00>a<00:11.00>b").0[0].words.is_empty());
        assert!(parse_lyrics("[00:10.00][00:30.00]<00:10.00>a<00:11.00>b").0.iter().all(|l| l.words.is_empty() && l.text == "ab"));
        // 表情符號佔兩個 UTF-16 單位
        let (v, _) = parse_lyrics("[00:01.00]<00:01.00>😀<00:02.00>好<00:03.00>");
        assert_eq!(v[0].words.iter().map(|w| w.end).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn sung_progress() {
        let w = [Word { t: 10.0, e: 10.5, end: 2 }, Word { t: 11.0, e: 12.0, end: 5 }];
        assert_eq!(sung(&w, 9.0), (0, 0, 0.0));
        assert_eq!(sung(&w, 10.25), (0, 2, 0.5));
        // 兩個字中間的停頓：停在前一個字的結尾
        assert_eq!(sung(&w, 10.8), (2, 2, 0.0));
        assert_eq!(sung(&w, 11.5), (2, 5, 0.5));
        assert_eq!(sung(&w, 99.0), (5, 5, 0.0));
        assert_eq!(sung(&[], 1.0), (0, 0, 0.0));
    }

    #[test]
    fn estimated_words() {
        let (mut v, _) = parse_lyrics("[00:10.00]傍晚的風吹過窗台\n[00:14.00]<00:14.00>有<00:14.50>了<00:15.00>\n[00:16.00]\n[00:30.00]最後一句\n");
        estimate_words(&mut v);
        // 八個字大約四秒，但只到下一句前
        assert_eq!(v[0].words.len(), 1);
        assert!(v[0].words[0].e > 12.0 && v[0].words[0].e <= 14.0 && v[0].words[0].end == 8);
        // 本來就有逐字時間的不動；間奏不跑
        assert_eq!(v[1].words.len(), 2);
        assert!(v[2].text == "♪" && v[2].words.is_empty());
        assert!(v[3].words[0].e > 30.5);
    }

    #[test]
    fn lrc_odd_times() {
        assert_eq!(parse_time("01:23:45"), Some(83.45));
        assert_eq!(parse_time("1:02:03.5"), Some(3723.5));
        assert_eq!(parse_time("ar:name"), None);
        assert_eq!(parse_time("-1:00"), None);
    }

    #[test]
    fn plain_lyrics() {
        let (v, s) = parse_lyrics("one\n\ntwo\n\n");
        assert!(!s);
        assert_eq!(v.len(), 3);
        assert_eq!(parse_lyrics("").0.len(), 0);
    }

    #[test]
    fn cover_resample_keeps_color() {
        let c = Cover { id: 1, w: 40, h: 20, px: vec![0x0011_2233; 800] };
        for (w, h) in [(7, 7), (100, 100), (1, 1), (64, 20)] {
            let v = resample_cover(&c, w, h);
            assert_eq!(v.len(), w * h);
            assert!(v.iter().all(|p| *p == 0x0011_2233));
        }
    }
}
