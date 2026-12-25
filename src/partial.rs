//! 不完整／受損的影音檔（下載到一半、中間缺一段、被截斷）。
//!
//! mpv 遇到壞資料會自己找下一段繼續播（MKV、TS），這裡補上播放器該做的事：
//! - 找出缺少的區段，畫在進度列上
//! - 跳過缺少的片段時提示跳了多少；MP4 這類照索引讀取的格式幫忙跳過
//! - 後面都還沒有資料時停下來等，不當成「播完了」跳到下一個檔案；檔案補齊後自動接著播
//!
//! 「缺少」的判斷：BT 等下載軟體會先配置整個檔案，還沒下載的地方讀出來全是 0；
//! 影音資料經過壓縮，不會出現大片的 0。被截斷的檔案則看容器（MKV／MP4）裡記載的大小。

use crate::app::mpv;
use crate::lang::{tr, trf};
use crate::util::fmt_time;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const BLOCK: usize = 4096;
/// 小於這個大小的空白不算缺少（容器本身的填充區）
const MIN_HOLE: u64 = 128 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    /// 檔案目前的大小
    pub size: u64,
    /// 完整時應有的大小（容器裡記載的；檔案被截斷時比 size 大）
    pub expect: u64,
    /// 缺少的區段（位元組，已排序、不重疊）；最後一段到 expect＝尾端缺少
    pub holes: Vec<(u64, u64)>,
}

impl Map {
    /// 尾端缺少的那一段
    fn tail(&self) -> Option<(u64, u64)> {
        self.holes.last().copied().filter(|h| h.1 >= self.expect)
    }

    /// pos 落在哪一段中間的缺口（不含尾端那段）
    fn middle_at(&self, pos: u64) -> Option<(u64, u64)> {
        self.holes.iter().copied().find(|h| pos >= h.0 && pos < h.1 && h.1 < self.expect)
    }
}

// ───────────── 掃描檔案 ─────────────

fn read_full(f: &mut File, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

/// 第 block 個 4KB 區塊是不是全空
fn is_zero(f: &mut File, block: u64, buf: &mut [u8; BLOCK]) -> Option<bool> {
    f.seek(SeekFrom::Start(block * BLOCK as u64)).ok()?;
    let n = read_full(f, buf);
    (n > 0).then(|| buf[..n].iter().all(|b| *b == 0))
}

/// lo、hi 兩個區塊的狀態不同：找出第一個狀態和 hi 相同的區塊
fn edge(f: &mut File, mut lo: u64, mut hi: u64, hi_zero: bool, buf: &mut [u8; BLOCK]) -> u64 {
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if is_zero(f, mid, buf) == Some(hi_zero) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// 網路磁碟機、區網路徑：讀取比較慢，少取一些樣本
fn is_remote(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s.starts_with("\\\\") || s.starts_with("//") {
        return true;
    }
    let root: Vec<u16> = s.chars().take(3).collect::<String>().encode_utf16().chain(std::iter::once(0)).collect();
    // DRIVE_REMOTE
    s.as_bytes().get(1) == Some(&b':') && unsafe { GetDriveTypeW(root.as_ptr()) } == 4
}

#[link(name = "kernel32")]
extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
}

/// 取樣找出檔案裡的空白區段。讀取量很小（最多約一千個 4KB），大檔案也只要一下子；
/// 讀取太慢（雲端硬碟之類）就放棄，不拖累播放
pub fn scan(path: &Path) -> Option<Map> {
    scan_with(path, if is_remote(path) { 200 } else { 1000 }, Duration::from_secs(4))
}

fn scan_with(path: &Path, max_samples: u64, budget: Duration) -> Option<Map> {
    let began = Instant::now();
    let mut f = File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    if size < 1 << 20 {
        return None;
    }
    let expect = expected_size(&mut f, size).filter(|e| *e > size + 64 * 1024 && *e / 200 < size).unwrap_or(size);
    let blocks = size / BLOCK as u64;
    let n = (size >> 21).clamp(64, max_samples.max(64)).min(blocks);
    let mut buf = [0u8; BLOCK];
    let mut holes = Vec::new();
    let mut prev: Option<(u64, bool)> = None;
    let mut start: Option<u64> = None;
    for i in 0..n {
        if began.elapsed() > budget {
            return None;
        }
        let b = i * (blocks - 1) / (n - 1);
        let z = is_zero(&mut f, b, &mut buf)?;
        match prev {
            None if z => start = Some(0),
            Some((pb, pz)) if pz != z => {
                let e = edge(&mut f, pb, b, z, &mut buf) * BLOCK as u64;
                if z {
                    start = Some(e);
                } else if let Some(s) = start.take() {
                    holes.push((s, e));
                }
            }
            _ => {}
        }
        prev = Some((b, z));
    }
    if let Some(s) = start {
        holes.push((s, size));
    }
    holes.retain(|h| h.1 - h.0 >= MIN_HOLE);
    // 被截斷：檔尾到「應有的大小」之間也算缺少
    if expect > size {
        match holes.last_mut() {
            Some(h) if h.1 >= size => h.1 = expect,
            _ => holes.push((size, expect)),
        }
    }
    Some(Map { size, expect, holes })
}

/// 容器裡記載的檔案大小（看得出來才有）
fn expected_size(f: &mut File, size: u64) -> Option<u64> {
    let mut head = [0u8; 4096];
    f.seek(SeekFrom::Start(0)).ok()?;
    let n = read_full(f, &mut head);
    let h = &head[..n];
    if h.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return mkv_expected(h);
    }
    if is_mp4(h) {
        return mp4_walk(f, size).filter(|w| w.end > size).map(|w| w.end);
    }
    None
}

/// EBML 的可變長度整數：（數值, 佔幾個位元組, 是不是「長度不明」）
fn vint(b: &[u8]) -> Option<(u64, usize, bool)> {
    let first = *b.first()?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    let rest = b.get(1..len)?;
    let mask = (1u64 << (8 - len)) - 1;
    let mut v = first as u64 & mask;
    let mut ones = v == mask;
    for x in rest {
        v = (v << 8) | *x as u64;
        ones &= *x == 0xFF;
    }
    Some((v, len, ones))
}

/// MKV：EBML 檔頭後面的 Segment 記載了整個檔案的長度
fn mkv_expected(h: &[u8]) -> Option<u64> {
    let (hl, n, _) = vint(h.get(4..)?)?;
    let mut p = 4 + n + hl as usize;
    for _ in 0..4 {
        if h.get(p..p + 4)? == [0x18, 0x53, 0x80, 0x67] {
            let (sz, n, unknown) = vint(h.get(p + 4..)?)?;
            return (!unknown).then_some((p + 4 + n) as u64 + sz);
        }
        // Segment 前面的 Void 填充
        if *h.get(p)? != 0xEC {
            return None;
        }
        let (sz, n, _) = vint(h.get(p + 1..)?)?;
        p += 1 + n + sz as usize;
    }
    None
}

fn is_mp4(h: &[u8]) -> bool {
    h.len() >= 12 && matches!(&h[4..8], b"ftyp" | b"styp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip")
}

struct Mp4 {
    /// 最後一個區塊照記載的結尾位置（超過檔案大小＝被截斷）
    end: u64,
    /// 有沒有找到索引（moov）
    moov: bool,
}

/// MP4／MOV：沿著最上層的區塊走一遍
fn mp4_walk(f: &mut File, size: u64) -> Option<Mp4> {
    let (mut pos, mut moov) = (0u64, false);
    let mut hd = [0u8; 16];
    for _ in 0..4096 {
        if pos + 8 > size {
            break;
        }
        f.seek(SeekFrom::Start(pos)).ok()?;
        let n = read_full(f, &mut hd);
        if n < 8 {
            break;
        }
        let typ = &hd[4..8];
        // 讀到空白或亂碼：後面的結構看不出來
        if !typ.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' ' || *c == 0xA9) {
            return Some(Mp4 { end: size, moov });
        }
        let len = match u32::from_be_bytes([hd[0], hd[1], hd[2], hd[3]]) {
            0 => size - pos,
            1 if n >= 16 => u64::from_be_bytes([hd[8], hd[9], hd[10], hd[11], hd[12], hd[13], hd[14], hd[15]]),
            v => v as u64,
        };
        if len < 8 {
            return Some(Mp4 { end: size, moov });
        }
        moov |= typ == b"moov";
        pos = pos.saturating_add(len);
    }
    Some(Mp4 { end: pos.max(size), moov })
}

/// 檔案開頭是空的（還沒下載到）
pub fn head_missing(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let mut buf = vec![0u8; 64 * 1024];
    let n = read_full(&mut f, &mut buf);
    n == buf.len() && buf.iter().all(|b| *b == 0)
}

/// MP4 的索引（moov）還沒下載到：這類檔案把索引放在最後面
pub fn mp4_index_missing(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let Ok(size) = f.metadata().map(|m| m.len()) else { return false };
    let mut head = [0u8; 16];
    let n = read_full(&mut f, &mut head);
    is_mp4(&head[..n]) && mp4_walk(&mut f, size).is_some_and(|w| !w.moov)
}

// ───────────── 播放中的處理 ─────────────

struct St {
    gen: u64,
    path: String,
    map: Option<Map>,
    scanning: bool,
    last_scan: Option<Instant>,
    /// 把 keep-open 改成 always 之前的值（Some＝目前由這裡接管播到結尾的處理）
    keep_open: Option<String>,
    /// 停在缺少的地方等資料
    wait: Option<Wait>,
    wait_shown: Option<Instant>,
    /// 重新載入後要跳到的時間
    resume: Option<f64>,
    /// 照索引讀取的格式（MP4／MOV）：不會自己跳過缺口
    mov: bool,
    /// 讀取位置進到缺口時，畫面預計在這個時間播到缺口
    edge_at: Option<f64>,
    edge_since: Option<Instant>,
    /// 正在跳過中間的缺口：（起點時間, 已經跳了幾次）
    skip: Option<(f64, u32)>,
    last_pos: f64,
    /// 最近一次有人下指令跳轉的時間
    last_seek: Option<Instant>,
    /// mpv 回報過資料損毀（MKV 讀到壞資料、改找下一段）。
    /// 回報的時間是「讀取」到那裡的時候，可能比畫面播到那裡早很多（有預讀），所以只記有沒有發生過
    corrupt: bool,
}

#[derive(Clone, Copy)]
struct Wait {
    /// 要接著播的時間
    at: f64,
    /// 開始等的時候，尾端缺口的起點（沒有尾端缺口＝None）與檔案大小
    tail: Option<u64>,
    size: u64,
    since: Instant,
}

impl St {
    const fn new() -> St {
        St {
            gen: 0,
            path: String::new(),
            map: None,
            scanning: false,
            last_scan: None,
            keep_open: None,
            wait: None,
            wait_shown: None,
            resume: None,
            mov: false,
            edge_at: None,
            edge_since: None,
            skip: None,
            last_pos: 0.0,
            last_seek: None,
            corrupt: false,
        }
    }
}

static ST: Mutex<St> = Mutex::new(St::new());

fn lock() -> std::sync::MutexGuard<'static, St> {
    ST.lock().unwrap_or_else(|e| e.into_inner())
}

fn osd(text: &str, ms: u32) {
    mpv().cmd(&["show-text", text, &ms.to_string()]);
}

fn scannable(path: &str) -> bool {
    if path.contains("://") || crate::live::is_live(path) || !crate::appcfg::ext_on("partial_files", true) {
        return false;
    }
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    // 光碟映像檔、純音訊（WAV 的靜音本來就是一片 0）不看
    ext != "iso" && !crate::assoc::AUDIO.contains(&ext.as_str())
}

pub fn on_start_file(path: &str) {
    let mut g = lock();
    let keep = g.keep_open.take();
    let resume = if g.path == path { g.resume.take() } else { None };
    let gen = g.gen + 1;
    *g = St::new();
    g.gen = gen;
    g.path = path.to_string();
    g.resume = resume;
    drop(g);
    // 還原上一個檔案改過的設定
    if let Some(k) = keep {
        let _ = mpv().set_prop("keep-open", &k);
    }
}

pub fn on_file_loaded() {
    let m = mpv();
    let mov = m.get_str("file-format").is_some_and(|f| f.contains("mp4") || f.contains("mov"));
    let (path, gen, resume) = {
        let mut g = lock();
        g.mov = mov;
        (g.path.clone(), g.gen, g.resume.take())
    };
    if let Some(t) = resume {
        m.cmd(&["seek", &format!("{t:.3}"), "absolute"]);
    }
    if scannable(&path) {
        spawn_scan(path, gen);
    }
}

fn spawn_scan(path: String, gen: u64) {
    {
        let mut g = lock();
        if g.scanning {
            return;
        }
        g.scanning = true;
        g.last_scan = Some(Instant::now());
    }
    let _ = std::thread::Builder::new().name("partial-scan".into()).spawn(move || {
        let map = scan(Path::new(&path));
        let mut g = lock();
        g.scanning = false;
        if g.gen != gen {
            return;
        }
        let changed = g.map != map;
        let take_over = map.as_ref().is_some_and(|m| !m.holes.is_empty()) && g.keep_open.is_none();
        g.map = map;
        drop(g);
        if take_over {
            // 播到缺口不能自動跳到下一個檔案：結尾改由 on_eof 判斷
            let old = mpv().get_str("keep-open").unwrap_or_else(|| "no".into());
            let mut g = lock();
            if g.gen == gen && g.keep_open.is_none() {
                g.keep_open = Some(old);
                drop(g);
                let _ = mpv().set_prop("keep-open", "always");
            }
        }
        if changed {
            crate::app::invalidate_bar();
        }
    });
}

/// 進度列上要標出來的缺少區段（0～1）
pub fn holes() -> Vec<(f64, f64)> {
    let g = lock();
    let Some(m) = g.map.as_ref() else { return Vec::new() };
    let e = m.expect.max(1) as f64;
    m.holes.iter().map(|h| ((h.0 as f64 / e).clamp(0.0, 1.0), (h.1 as f64 / e).clamp(0.0, 1.0))).collect()
}

/// mpv 開始執行跳轉指令（使用者拖進度列、按快轉、章節跳轉、循環…）
pub fn on_seek() {
    lock().last_seek = Some(Instant::now());
}

/// mpv 的錯誤訊息：MKV 讀到壞資料時會說明正在找下一段
pub fn on_log(prefix: &str, text: &str) {
    if prefix == "mkv" && text.contains("Corrupt file detected") {
        lock().corrupt = true;
    }
}

/// 停在 pos 等資料
fn enter_wait(pos: f64, dur: f64) {
    let m = mpv();
    let at = (pos - 0.5).max(0.0);
    let _ = m.set_prop("pause", "yes");
    if (m.get_f64("time-pos").unwrap_or(at) - at).abs() > 1.5 {
        m.cmd(&["seek", &format!("{at:.3}"), "absolute"]);
    }
    let mut g = lock();
    let (tail, size) = g.map.as_ref().map_or((None, 0), |m| (m.tail().map(|t| t.0), m.size));
    g.wait = Some(Wait { at, tail, size, since: Instant::now() });
    g.wait_shown = Some(Instant::now());
    g.edge_at = None;
    g.edge_since = None;
    g.skip = None;
    drop(g);
    osd(&trf("pt.wait", &[&fmt_time(at), &fmt_time(dur)]), 3_600_000);
}

/// 每 250 毫秒呼叫一次（UI 執行緒）
pub fn tick() {
    let mut g = lock();
    let has_holes = g.map.as_ref().is_some_and(|m| !m.holes.is_empty());
    if !has_holes && !g.corrupt && g.wait.is_none() {
        return;
    }
    let m = mpv();
    if m.get_bool("idle-active") {
        return;
    }
    let paused = m.get_bool("pause");
    let pos = m.get_f64("time-pos").unwrap_or(0.0);
    let dur = m.get_f64("duration").unwrap_or(0.0);
    // 下載中的檔案會慢慢補齊：定期重新掃描
    let every = if g.wait.is_some() { 3 } else { 20 };
    if has_holes && !g.scanning && g.last_scan.is_none_or(|t| t.elapsed() >= Duration::from_secs(every)) {
        let (p, gen) = (g.path.clone(), g.gen);
        drop(g);
        spawn_scan(p, gen);
        g = lock();
    }
    let map = g.map.clone().unwrap_or_default();

    // 停著等資料
    if let Some(w) = g.wait {
        let resume = w.at;
        // 剛停下來時自己做的跳轉不算
        if !paused || g.last_seek.is_some_and(|t| t > w.since + Duration::from_secs(2)) {
            // 使用者自己按了播放，或跳到別的地方
            g.wait = None;
            drop(g);
            osd("", 1);
            return;
        }
        let step = (map.expect / 200).max(2 << 20);
        let grew = match (w.tail, map.tail()) {
            (Some(old), Some(t)) => t.0 >= old + step,
            (Some(_), None) => true,
            (None, _) => map.size >= w.size + step,
        };
        if grew {
            g.wait = None;
            g.resume = Some(resume);
            drop(g);
            osd(&tr("pt.resume"), 3000);
            // 重新載入：檔案後面的索引、長度可能也補上了
            m.cmd(&["playlist-play-index", "current"]);
            let _ = m.set_prop("pause", "no");
        } else if g.wait_shown.is_none_or(|t| t.elapsed() >= Duration::from_secs(30)) {
            g.wait_shown = Some(Instant::now());
            drop(g);
            osd(&trf("pt.wait", &[&fmt_time(resume), &fmt_time(dur)]), 3_600_000);
        }
        return;
    }
    if paused {
        g.last_pos = pos;
        return;
    }
    // 剛下過跳轉指令：時間的變化是使用者要的。跳轉還在進行就繼續等（慢的硬碟、網路磁碟機可能要好幾秒）
    let seeking = m.get_bool("seeking");
    let user_seek = g.last_seek.is_some_and(|t| t.elapsed() < Duration::from_secs(2));
    if seeking {
        if user_seek {
            g.last_seek = Some(Instant::now());
            g.last_pos = pos;
        }
        return;
    }
    let sp = m.get_i64("stream-pos").filter(|v| *v >= 0).map(|v| v as u64);

    // 讀取位置進到缺口：畫面會在「目前時間＋已經讀進來的長度」播到那裡
    let in_tail = sp.zip(map.tail()).filter(|(sp, t)| *sp >= t.0).map(|(_, t)| t);
    let in_mid = sp.and_then(|sp| map.middle_at(sp).map(|h| (sp, h)));
    if in_tail.is_some() || in_mid.is_some() {
        let ahead = m.get_f64("demuxer-cache-duration").unwrap_or(0.0).clamp(0.0, 30.0);
        let at = *g.edge_at.get_or_insert(pos + ahead);
        let since = *g.edge_since.get_or_insert_with(Instant::now);
        // 剛載入時 mpv 會到檔尾讀索引，讀取位置只是路過：要持續半秒以上才算
        let reached = since.elapsed() >= Duration::from_millis(500) && (pos >= at - 0.15 || since.elapsed() >= Duration::from_secs_f64(ahead + 6.0));
        if in_tail.is_some() {
            if reached {
                drop(g);
                enter_wait(pos.min(at), dur);
                return;
            }
        } else if let Some((sp, h)) = in_mid {
            // MKV、TS 會自己找到下一段；MP4 照索引讀，要幫它跳。其他格式卡太久也幫忙跳
            if reached && (g.mov || since.elapsed() >= Duration::from_secs(4)) {
                let (from, n) = g.skip.unwrap_or((pos, 0));
                if n < 20 && dur > 0.0 {
                    g.skip = Some((from, n + 1));
                    let remain = (h.1 - sp) as f64 / map.expect.max(1) as f64 * dur;
                    let target = pos + remain.max(1.0) + 0.5;
                    drop(g);
                    if target < dur - 0.5 {
                        m.cmd(&["seek", &format!("{target:.3}"), "absolute+keyframes"]);
                    } else {
                        enter_wait(from, dur);
                    }
                    return;
                }
            }
        }
        g.last_pos = pos;
        return;
    }
    g.edge_at = None;
    g.edge_since = None;

    if let Some((from, _)) = g.skip.take() {
        // 剛跳出缺口
        if pos > from + 1.0 {
            g.last_pos = pos;
            drop(g);
            osd(&trf("pt.skipped", &[&fmt_time(from), &fmt_time(pos)]), 5000);
            return;
        }
    } else if !user_seek && g.last_pos > 0.0 {
        // mpv 自己找到下一段（MKV、TS）：沒有人按跳轉，時間卻往前跳了一截
        let speed = m.get_f64("speed").unwrap_or(1.0).max(1.0);
        if pos - g.last_pos > 2.0 + speed {
            let from = g.last_pos;
            g.last_pos = pos;
            drop(g);
            osd(&trf("pt.skipped_kf", &[&fmt_time(from), &fmt_time(pos)]), 6000);
            return;
        }
    }
    g.last_pos = pos;
}

/// eof-reached 變成 true 時呼叫。回傳 true＝這裡處理掉了（不要當成播放清單播完）
pub fn on_eof() -> bool {
    let (orig, map) = {
        let g = lock();
        let Some(k) = g.keep_open.clone() else { return false };
        (k, g.map.clone().unwrap_or_default())
    };
    let m = mpv();
    let pos = m.get_f64("time-pos").unwrap_or(0.0);
    let dur = m.get_f64("duration").unwrap_or(0.0);
    let margin = (dur * 0.03).max(8.0);
    // 尾端缺口大約從哪個時間開始（缺得太少就當成正常播完）
    let tail = map.tail().map(|t| t.0 as f64 / map.expect.max(1) as f64 * dur).filter(|at| dur > 0.0 && *at < dur - margin);
    if let Some(at) = tail {
        enter_wait(pos.min(at + 2.0), dur);
        return true;
    }
    if dur > 0.0 && pos < dur - margin && !map.holes.is_empty() {
        // 還沒到片長就讀不下去了
        enter_wait(pos, dur);
        return true;
    }
    // 真的播完了。keep-open 是這裡改成 always 的，照使用者原本的設定接著做
    if orig == "always" {
        return false;
    }
    if m.get_str("loop-file").is_some_and(|v| v != "no") {
        m.cmd(&["seek", "0", "absolute"]);
        let _ = m.set_prop("pause", "no");
        return true;
    }
    let i = m.get_i64("playlist-pos").unwrap_or(0);
    let n = m.get_i64("playlist-count").unwrap_or(0);
    if i + 1 < n || m.get_str("loop-playlist").is_some_and(|v| v != "no") {
        if i + 1 < n {
            m.cmd(&["playlist-next", "force"]);
        } else {
            m.cmd(&["playlist-play-index", "0"]);
        }
        let _ = m.set_prop("pause", "no");
        return true;
    }
    if orig == "no" {
        m.cmd(&["stop"]);
        let _ = m.set_prop("pause", "no");
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, data: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("amber-partial-test-{}-{name}", std::process::id()));
        std::fs::write(&p, data).unwrap();
        p
    }

    /// 像壓縮過的影音資料：沒有成片的 0
    fn noise(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i as u32).wrapping_mul(2654435761).rotate_left(13) as u8 | 1).collect()
    }

    #[test]
    fn finds_holes() {
        let mut d = noise(8 << 20);
        for b in &mut d[(1 << 20)..(3 << 20)] {
            *b = 0;
        }
        for b in &mut d[(6 << 20)..] {
            *b = 0;
        }
        // 很小的空白（填充區）不算
        for b in &mut d[(4 << 20)..(4 << 20) + 20000] {
            *b = 0;
        }
        let p = temp("holes", &d);
        let m = scan(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(m.holes, vec![(1 << 20, 3 << 20), (6 << 20, 8 << 20)]);
        assert_eq!(m.tail(), Some((6 << 20, 8 << 20)));
        assert_eq!(m.middle_at(2 << 20), Some((1 << 20, 3 << 20)));
        assert_eq!(m.middle_at(7 << 20), None);
        assert_eq!(m.middle_at(5 << 20), None);
    }

    #[test]
    fn complete_file() {
        let p = temp("full", &noise(3 << 20));
        let m = scan(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert!(m.holes.is_empty());
        assert_eq!(m.expect, m.size);
    }

    #[test]
    fn mkv_truncated() {
        // EBML 檔頭（內容 4 位元組）＋ Segment，長度記載 16 MB，實際只有 2 MB
        let mut d = vec![0x1A, 0x45, 0xDF, 0xA3, 0x84, 1, 2, 3, 4, 0x18, 0x53, 0x80, 0x67, 0x01, 0, 0, 0, 0x01, 0, 0, 0];
        d.extend(noise(2 << 20));
        let p = temp("cut.mkv", &d);
        let m = scan(&p).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(m.expect, 21 + (16 << 20));
        assert_eq!(m.holes, vec![(m.size, m.expect)]);
        assert!(m.tail().is_some());
        // 長度不明（串流用的 MKV）：不判斷
        assert_eq!(vint(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]).map(|v| v.2), Some(true));
        assert_eq!(vint(&[0x81]), Some((1, 1, false)));
        assert_eq!(vint(&[0x40, 0x02]), Some((2, 2, false)));
    }

    fn atom(typ: &[u8; 4], body: usize) -> Vec<u8> {
        let mut v = ((body + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend(noise(body));
        v
    }

    #[test]
    fn mp4_index() {
        // 索引在最後面，檔案被截斷：沒有 moov
        let mut d = atom(b"ftyp", 16);
        d.extend(atom(b"mdat", 3 << 20));
        let full = d.len();
        d.extend(atom(b"moov", 4000));
        let cut = temp("cut.mp4", &d[..full - (1 << 20)]);
        assert!(mp4_index_missing(&cut));
        let m = scan(&cut).unwrap();
        assert_eq!(m.expect, full as u64);
        let _ = std::fs::remove_file(&cut);
        let ok = temp("ok.mp4", &d);
        assert!(!mp4_index_missing(&ok));
        assert!(scan(&ok).unwrap().holes.is_empty());
        let _ = std::fs::remove_file(&ok);
        // 不是 MP4 的檔案不管
        let other = temp("x.bin", &noise(4096));
        assert!(!mp4_index_missing(&other));
        assert!(!head_missing(&other));
        let _ = std::fs::remove_file(&other);
        let empty = temp("zero.mkv", &vec![0u8; 100_000]);
        assert!(head_missing(&empty));
        let _ = std::fs::remove_file(&empty);
    }
}
