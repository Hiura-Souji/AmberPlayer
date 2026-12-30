//! 只有一部影片也能用的自動對時（實驗性）。做法和 ffsubsync 一樣，不過是用 Rust 自己做的，不需要 Python：
//! 1. 影片的聲音（16 kHz 單聲道）交給 earshot（純 Rust 的小型類神經網路，模型 19 KB）判斷每 16 ms「像不像有人在說話」，
//!    再換成每 10 ms 一格的機率。
//! 2. 字幕也每 10 ms 一格，看這一格「有沒有對白」。
//! 3. 兩條序列用 FFT 互相關，找整份字幕要平移多少；順便試幾種影格率比例（23.976↔25 之類）。
//! 4. 高峰不夠明顯就不寫檔：寧可說找不到，也不要寫出一份錯的。
//!
//! 和「一般源→BD」那個模式（autosync.rs，比對兩部影片的聲音、逐段位移）不同：這裡只有一個整體位移加一個速度比，
//! 處理不了中間插了廣告、片頭長度不同這種「每一段位移都不一樣」的情況。
//!
//! 人聲偵測試過三種（真人語音混合成配樂的測試素材，看互相關高峰比其他位置高幾個標準差）：
//! 自己寫的音量判斷 3～9、WebRTC（ffsubsync 預設用的）6～13、earshot 8～19。音量判斷會把鼓聲當成人聲，所以沒有留下來。

use crate::asstools::{self, Xform};
use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;
use std::path::{Path, PathBuf};

/// 人聲偵測要的取樣率
pub const RATE: usize = earshot::SAMPLE_RATE;
/// 每秒幾格（10 ms 一格）
pub const HZ: usize = 100;
/// 算「沒對上時的樣子」要避開高峰前後幾格（3 秒）
const AROUND: usize = 3 * HZ;
/// 高峰比其他位置高出幾個標準差才算數
pub const MIN_Z: f32 = 6.0;
/// 換一種速度比，分數至少要比「不變速」高這麼多倍才採用
const RATIO_GAIN: f32 = 1.08;

/// 「23.976」的精確值（和「轉換 FPS」那個功能用的一樣）
const NTSC: f64 = 24000.0 / 1001.0;
/// 會試的速度比：字幕時間 × 這個數。23.976／24／25 三種影格率兩兩互換
pub const RATIOS: [f64; 7] = [1.0, 25.0 / NTSC, NTSC / 25.0, 25.0 / 24.0, 24.0 / 25.0, 24.0 / NTSC, NTSC / 24.0];
/// 算「沒對上時的樣子」至少要看前後這麼多格（60 秒）：搜尋範圍設得很小時，樣本太少標準差會不準
const STAT_SPAN: usize = 60 * HZ;

const FRAME: usize = 256;

/// 人聲偵測，聲音可以一段一段餵（長片不用整部放進記憶體）
struct Vad {
    det: earshot::Detector,
    /// 還湊不滿一個框（16 ms）的尾巴
    rest: Vec<f32>,
    /// 每個框的機率
    prob: Vec<f32>,
    /// 一共餵了幾個取樣
    samples: usize,
}

impl Vad {
    fn new() -> Self {
        Vad { det: earshot::Detector::default(), rest: Vec::with_capacity(FRAME), prob: Vec::new(), samples: 0 }
    }

    fn push(&mut self, mut a: &[f32]) {
        self.samples += a.len();
        if !self.rest.is_empty() {
            let take = (FRAME - self.rest.len()).min(a.len());
            self.rest.extend_from_slice(&a[..take]);
            a = &a[take..];
            if self.rest.len() < FRAME {
                return;
            }
            let p = self.det.predict(self.rest.as_slice()).as_f32();
            self.prob.push(p);
            self.rest.clear();
        }
        let mut it = a.chunks_exact(FRAME);
        for f in &mut it {
            self.prob.push(self.det.predict(f).as_f32());
        }
        self.rest.extend_from_slice(it.remainder());
    }

    /// 16 ms 一格 → 10 ms 一格：每一格取它中間那個時間點所在的框
    fn finish(self) -> Vec<f32> {
        if self.prob.is_empty() {
            return Vec::new();
        }
        let n = self.samples * HZ / RATE;
        (0..n).map(|j| self.prob[((j * RATE / HZ + RATE / HZ / 2) / FRAME).min(self.prob.len() - 1)]).collect()
    }
}

/// 每 10 ms 一格「有人在說話」的機率（0～1）；a＝16 kHz 單聲道（整段都在記憶體裡的版本，測試用）
#[cfg(test)]
pub fn activity(a: &[f32]) -> Vec<f32> {
    let mut v = Vad::new();
    v.push(a);
    v.finish()
}

/// 同上，直接讀 16 kHz 單聲道 16-bit 的 WAV 檔，一次讀一小段（三小時的片子整部讀進來要 1 GB，這樣只要幾 MB）
pub fn activity_of_wav(path: &Path) -> Result<Vec<f32>, String> {
    use std::io::Read;
    let err = |e: std::io::Error| format!("{}：{e}", path.display());
    let mut f = std::io::BufReader::with_capacity(1 << 16, std::fs::File::open(path).map_err(err)?);
    // 檔頭一個區塊一個區塊跳過，停在聲音資料的開頭
    crate::autosync::wav_data_start(&mut f)?;
    let mut vad = Vad::new();
    let mut bytes: Vec<u8> = Vec::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut pcm: Vec<f32> = Vec::with_capacity(1 << 15);
    loop {
        // 湊成偶數個位元組再轉（一個取樣兩個位元組），多出來的一個留到下一輪
        let even = bytes.len() & !1;
        pcm.clear();
        pcm.extend(bytes[..even].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0));
        vad.push(&pcm);
        bytes.drain(..even);
        match f.read(&mut buf).map_err(err)? {
            0 => break,
            n => bytes.extend_from_slice(&buf[..n]),
        }
    }
    if vad.samples < RATE {
        return Err(format!("{}：沒有聲音", path.display()));
    }
    Ok(vad.finish())
}

/// 字幕 → 每 10 ms 一格的「有沒有對白」；時間先乘上 scale。len＝要幾格（超過的部分不管）
fn sub_signal(events: &[(i64, i64)], scale: f64, len: usize) -> Vec<f32> {
    let mut v = vec![0f32; len];
    for &(s, e) in events {
        let a = ((s as f64 * scale / 10.0).round().max(0.0) as usize).min(len);
        let b = ((e as f64 * scale / 10.0).round().max(0.0) as usize).min(len);
        for x in &mut v[a..b] {
            *x = 1.0;
        }
    }
    v
}

#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// 字幕要平移多少毫秒（先乘 scale 再加這個）
    pub shift_ms: i64,
    /// 字幕時間要乘的倍數（1＝不用變速）
    pub scale: f64,
    /// 高峰比其他位置高出幾個標準差（越大越可靠）
    pub z: f32,
    /// 對好之後，有對白的時間裡有多少比例真的有人聲（0～1）
    pub overlap: f32,
    /// 高峰貼在搜尋範圍的邊上：真正的位置可能在範圍外
    pub edge: bool,
}

impl Fit {
    pub fn reliable(&self) -> bool {
        self.z >= MIN_Z && !self.edge
    }
}

/// 找出字幕（events：每句的開始、結束毫秒）對上人聲（act）要怎麼平移；max_ms＝前後最多找多遠
pub fn fit(act: &[f32], events: &[(i64, i64)], max_ms: i64) -> Option<Fit> {
    let last = events.iter().map(|e| e.1).max()?;
    if act.len() < HZ || events.is_empty() {
        return None;
    }
    let lmax = ((max_ms.max(1000) / 10) as usize).min(act.len().saturating_sub(1)).max(1);
    let max_scale = RATIOS.iter().cloned().fold(1.0, f64::max);
    // 字幕比影片長很多也沒有意義：最多留到影片長度再多一個搜尋範圍
    let cap = act.len() + lmax;
    let n = (act.len() + (((last as f64 * max_scale / 10.0).ceil() as usize) + 1).min(cap) + 1).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let centred = |v: &[f32]| -> (Vec<Complex32>, f32) {
        let mean = v.iter().sum::<f32>() / v.len().max(1) as f32;
        let norm = v.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>().sqrt();
        let c = v.iter().map(|x| Complex32::new(x - mean, 0.0)).chain(std::iter::repeat(Complex32::new(0.0, 0.0))).take(n).collect();
        (c, norm)
    };
    let (mut fv, vnorm) = centred(act);
    if vnorm < 1e-3 {
        return None;
    }
    fwd.process(&mut fv);
    let mut best: Option<(f32, Fit)> = None;
    let mut unity: Option<(f32, Fit)> = None;
    for &scale in &RATIOS {
        // 長度照這個速度比實際的字幕長度算：平均值和能量才不會被別的速度比多出來的那一截空白拉走
        let ulen = (((last as f64 * scale / 10.0).ceil() as usize) + 1).min(cap);
        let u = sub_signal(events, scale, ulen);
        let (mut fu, unorm) = centred(&u);
        if unorm < 1e-3 {
            continue;
        }
        fwd.process(&mut fu);
        for (x, y) in fu.iter_mut().zip(fv.iter()) {
            *x = *y * x.conj();
        }
        inv.process(&mut fu);
        // c[k]＝Σ act[t+k]·sub[t]：k≥0 在第 k 格，k<0 在第 n+k 格
        let at = |k: i64| -> f32 { fu[if k >= 0 { k as usize } else { (n as i64 + k) as usize }].re / (n as f32 * vnorm * unorm) };
        let l = lmax as i64;
        let (mut pk, mut pv) = (0i64, f32::MIN);
        for k in -l..=l {
            let c = at(k);
            if c > pv {
                (pk, pv) = (k, c);
            }
        }
        // 高峰前後 3 秒以外的位置當作「沒對上時的樣子」。看的範圍至少前後 60 秒（不超過兩條序列重疊得到的範圍）：
        // 搜尋範圍設得很小（例如 5 秒）時，只看搜尋範圍裡剩下的那幾百格，標準差會不準
        let wide = l.max(STAT_SPAN as i64);
        let (lo, hi) = ((-wide).max(-(ulen as i64 - 1)), wide.min(act.len() as i64 - 1));
        let (mut sum, mut sq, mut cnt) = (0f64, 0f64, 0u32);
        for k in (lo..=hi).filter(|k| (k - pk).abs() > AROUND as i64) {
            let c = at(k) as f64;
            sum += c;
            sq += c * c;
            cnt += 1;
        }
        let z = if cnt >= 20 {
            let mean = sum / cnt as f64;
            let sd = (sq / cnt as f64 - mean * mean).max(0.0).sqrt();
            if sd > 1e-9 {
                ((pv as f64 - mean) / sd) as f32
            } else {
                0.0
            }
        } else {
            0.0
        };
        // 有對白的格子裡，對好之後有人聲的比例
        let (mut on, mut hit) = (0u32, 0u32);
        for (t, _) in u.iter().enumerate().filter(|(_, x)| **x > 0.5) {
            let j = t as i64 + pk;
            if j >= 0 && (j as usize) < act.len() {
                on += 1;
                hit += (act[j as usize] > 0.5) as u32;
            }
        }
        let f = Fit { shift_ms: pk * 10, scale, z, overlap: if on > 0 { hit as f32 / on as f32 } else { 0.0 }, edge: l - pk.abs() < (HZ / 2) as i64 && lmax + 1 < act.len() };
        if scale == 1.0 {
            unity = Some((pv, f));
        } else if best.is_none_or(|b| pv > b.0) {
            best = Some((pv, f));
        }
    }
    // 不變速優先；變速的要明顯比較好（分數和突出程度都要贏）才換。
    // 不變速的分數是負的時候當成 0 來比：負數乘 1.08 反而更小，會變成隨便一個都贏
    match (unity, best) {
        (Some(u), Some(b)) if b.0 > u.0.max(0.0) * RATIO_GAIN && b.1.z > u.1.z => Some(b.1),
        (Some(u), _) => Some(u.1),
        (None, b) => b.map(|x| x.1),
    }
}

/// 樣式名稱看起來是不是歌詞、招牌、製作名單這一類（不是對白）。
/// 英文照「單字」比（OP、ED-JP、Sign_Top、Staff2 都算；Top、Red、Speed 不算），中日文看有沒有那幾個字
fn style_is_not_speech(style: &str) -> bool {
    const WORDS: [&str; 22] = ["op", "ed", "opening", "ending", "lyric", "lyrics", "karaoke", "kara", "song", "insert", "staff", "credit", "credits", "sign", "signs", "title", "titles", "screen", "typeset", "ts", "note", "notes"];
    const CJK: [&str; 12] = ["歌詞", "歌词", "標題", "标题", "招牌", "註解", "注解", "註釋", "注释", "屏幕", "製作", "制作"];
    let low = style.to_lowercase();
    if CJK.iter().any(|w| low.contains(w)) {
        return true;
    }
    low.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| {
        // 後面的編號去掉：OP1、ED2、Sign3
        let t = tok.trim_end_matches(|c: char| c.is_ascii_digit());
        !t.is_empty() && WORDS.contains(&t)
    })
}

/// 一行 ASS 對白是不是真的「有人在講話」：樣式是歌詞／招牌那一類，或有定位、繪圖、卡拉 OK 特效的，都不算
fn ass_is_speech(line: &str) -> bool {
    // 欄位：Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text（內容在第 10 欄，裡面可以有逗號）
    let mut f = line.splitn(10, ',');
    let style = f.nth(3).unwrap_or("").trim().trim_start_matches('*');
    if style_is_not_speech(style) {
        return false;
    }
    let text = f.nth(5).unwrap_or("");
    // 只看 { } 裡面的特效標籤；外面的反斜線是 \N 換行之類，不是特效
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        let Some(len) = rest[a..].find('}') else { break };
        let block = &rest[a + 1..a + len];
        for tag in block.split('\\').skip(1) {
            let digit_after = |p: &str| tag.strip_prefix(p).and_then(|r| r.bytes().next()).is_some_and(|c| c.is_ascii_digit());
            if ["pos(", "move(", "org(", "clip(", "iclip("].iter().any(|p| tag.starts_with(p)) {
                return false;
            }
            // \k \K \kf \ko＋數字＝卡拉 OK；\p1 以上＝繪圖
            if ["kf", "ko", "k", "K"].iter().any(|p| digit_after(p)) || tag.strip_prefix('p').and_then(|r| r.bytes().next()).is_some_and(|c| (b'1'..=b'9').contains(&c)) {
                return false;
            }
        }
        rest = &rest[a + len + 1..];
    }
    true
}

/// 去掉 <i>、</font> 這類 HTML 標籤。只有「<」後面接字母或 /、而且同一行後面找得到「>」才當成標籤；
/// 對白裡寫的「1 < 2」不能把後面的字吃掉
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(a) = rest.find('<') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        let line_end = after.find('\n').unwrap_or(after.len());
        let is_tag = after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        match after[..line_end].find('>').filter(|_| is_tag) {
            Some(b) => rest = &after[b + 1..],
            None => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// SRT 一段的文字是不是對白：全是音效說明（[音樂]、（笑聲），外面包著 <i> 也算）或歌詞（♪）的不算
fn srt_is_speech(text: &str) -> bool {
    let plain = strip_tags(text);
    let t = plain.trim();
    if t.is_empty() || t.contains('♪') || t.contains('♫') {
        return false;
    }
    let pairs = [('[', ']'), ('(', ')'), ('（', '）'), ('【', '】')];
    !t.lines().map(str::trim).filter(|l| !l.is_empty()).all(|l| pairs.iter().any(|(a, b)| l.starts_with(*a) && l.ends_with(*b)))
}

/// 字幕裡拿來比對的句子（開始, 結束）：去掉招牌字、歌詞、太短或太長的；剩太少就全部都用
pub fn dialogue_events(text: &str, k: &str) -> Vec<(i64, i64)> {
    let all = asstools::events(text, k);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let speech = |i: usize| -> bool {
        if k == "srt" {
            let body: String = lines.iter().skip(i + 1).take_while(|l| !l.trim().is_empty()).cloned().collect();
            srt_is_speech(&body)
        } else {
            lines.get(i).is_some_and(|l| ass_is_speech(l))
        }
    };
    let keep: Vec<(i64, i64)> = all.iter().filter(|(i, s, e)| (200..=15_000).contains(&(e - s)) && speech(*i)).map(|(_, s, e)| (*s, *e)).collect();
    if keep.len() >= 10 && keep.len() * 5 >= all.len() {
        keep
    } else {
        all.iter().filter(|(_, s, e)| e > s).map(|(_, s, e)| (*s, *e)).collect()
    }
}

/// 速度比寫成容易懂的樣子（例如 25→23.976）；不變速回傳空字串
pub fn ratio_label(scale: f64) -> String {
    let fps = [(NTSC, "23.976"), (24.0, "24"), (25.0, "25")];
    for (a, an) in fps {
        for (b, bn) in fps {
            if a != b && (a / b - scale).abs() < 1e-6 {
                return format!("{an}→{bn}");
            }
        }
    }
    if (scale - 1.0).abs() < 1e-9 {
        String::new()
    } else {
        format!("×{scale:.5}")
    }
}

/// 整個流程：media＝要套用字幕的影片，subs＝要對時的字幕（可多個）。回傳（新檔, 說明）；全部都對不上回傳 Err(說明)
pub fn run(media: &str, subs: &[PathBuf], max_ms: i64, progress: &dyn Fn(String)) -> Result<(Vec<PathBuf>, String), String> {
    use crate::lang::{tr, trf};
    progress(trf("as.extract", &[&Path::new(media).file_name().unwrap_or_default().to_string_lossy()]));
    let wav = crate::autosync::extract_wav(media, RATE, &|_| {})?;
    progress(tr("as1.vad"));
    let act = activity_of_wav(&wav);
    let _ = std::fs::remove_file(&wav);
    let act = act?;
    let mut out = Vec::new();
    let mut report = String::new();
    for sub in subs {
        let k = asstools::kind_of(sub);
        if k.is_empty() {
            continue;
        }
        let name = sub.file_name().unwrap_or_default().to_string_lossy().to_string();
        progress(trf("as1.matching", &[&name]));
        let (text, enc) = asstools::read(sub)?;
        let ev = dialogue_events(&text, k);
        let Some(f) = fit(&act, &ev, max_ms) else {
            report.push_str(&trf("as1.none", &[&name]));
            report.push('\n');
            continue;
        };
        let z = format!("{:.1}", f.z);
        if !f.reliable() {
            report.push_str(&trf(if f.edge { "as1.edge" } else { "as1.weak" }, &[&name, &z, &format!("{:+.2}", f.shift_ms as f64 / 1000.0)]));
            report.push('\n');
            continue;
        }
        let new_text = asstools::transform(&text, k, Xform { shift: f.shift_ms, scale: f.scale, after: i64::MIN });
        let dst = asstools::tagged_path(sub, "synced");
        std::fs::write(&dst, asstools::encode(&new_text, enc)).map_err(|e| e.to_string())?;
        let ratio = ratio_label(f.scale);
        let speed = if ratio.is_empty() { String::new() } else { trf("as1.speed", &[&ratio]) };
        report.push_str(&trf("as1.report", &[&name, &format!("{:+.2}", f.shift_ms as f64 / 1000.0), &speed, &format!("{:.0}", f.overlap * 100.0), &z]));
        report.push('\n');
        out.push(dst);
    }
    if out.is_empty() {
        return Err(report.trim_end().to_string());
    }
    Ok((out, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 簡單的亂數（測試要每次一樣）
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> f32 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
        }
        fn range(&mut self, lo: f32, hi: f32) -> f32 {
            lo + (self.next() * 0.5 + 0.5) * (hi - lo)
        }
    }

    /// 一集的模擬素材：(每 10 ms 的人聲機率, 每句對白的開始結束毫秒)。
    /// 開頭 20 秒沒人講話；之後每隔一下講一句。偵測不是完美的：句子裡有斷掉的地方，
    /// 沒人講話的地方有誤判（還有一段 30 秒的「歌」整段被當成人聲），機率本身也有雜訊
    fn episode(seconds: usize, seed: u64) -> (Vec<f32>, Vec<(i64, i64)>) {
        let mut rng = Rng(seed);
        let n = seconds * HZ;
        let mut act: Vec<f32> = (0..n).map(|_| 0.12 + 0.1 * rng.next()).collect();
        let mut lines = Vec::new();
        let mut t = 20.0f32;
        while t + 6.0 < seconds as f32 {
            let len = rng.range(1.2, 4.5);
            let (a, b) = ((t * HZ as f32) as usize, ((t + len) * HZ as f32) as usize);
            for x in &mut act[a..b] {
                *x = 0.85 + 0.12 * rng.next();
            }
            // 句子中間換氣：斷 0.1～0.3 秒
            if len > 2.5 {
                let gap = a + ((b - a) as f32 * rng.range(0.3, 0.7)) as usize;
                for x in &mut act[gap..(gap + rng.range(10.0, 30.0) as usize).min(b)] {
                    *x = 0.2;
                }
            }
            // 字幕通常多留一下才消失
            lines.push(((t * 1000.0) as i64, ((t + len + rng.range(0.1, 0.4)) * 1000.0) as i64));
            t += len + rng.range(0.4, 5.0);
        }
        // 誤判：每 20 秒左右有一小段、另外有一段 30 秒的歌
        let mut f = 5.0f32;
        while (f as usize) < seconds - 2 {
            let a = (f * HZ as f32) as usize;
            for x in &mut act[a..(a + rng.range(20.0, 120.0) as usize).min(n)] {
                *x = x.max(0.8);
            }
            f += rng.range(8.0, 30.0);
        }
        if seconds > 120 {
            for x in &mut act[60 * HZ..90 * HZ] {
                *x = x.max(0.9);
            }
        }
        (act, lines)
    }

    #[test]
    fn detector_is_wired_to_the_right_format() {
        assert_eq!(RATE, 16_000);
        // 一秒的聲音 → 100 格；不滿一個框（16 ms）的 → 沒有
        assert_eq!(activity(&vec![0f32; RATE]).len(), HZ);
        assert_eq!(activity(&vec![0f32; RATE * 7 + 123]).len(), 700);
        assert!(activity(&[0f32; 100]).is_empty());
        assert!(activity(&[]).is_empty());
        // 沒聲音、或只有一個持續的音：不是人聲
        let quiet = activity(&vec![0f32; RATE * 5]);
        assert!(quiet.iter().all(|p| (0.0..=1.0).contains(p)));
        assert!(quiet[HZ..].iter().sum::<f32>() / ((quiet.len() - HZ) as f32) < 0.3, "{:?}", &quiet[HZ..HZ + 10]);
        let tone: Vec<f32> = (0..RATE * 5).map(|i| 0.3 * (2.0 * std::f32::consts::PI * 440.0 * i as f32 / RATE as f32).sin()).collect();
        let t = activity(&tone);
        assert!(t[HZ..].iter().sum::<f32>() / ((t.len() - HZ) as f32) < 0.3, "{:?}", &t[HZ..HZ + 10]);
    }

    #[test]
    fn finds_a_plain_offset() {
        let (act, lines) = episode(300, 11);
        for off in [-7340i64, -500, 0, 2340, 41_000] {
            // 字幕比聲音早 off 毫秒 → 要平移 +off 才對得上
            let subs: Vec<(i64, i64)> = lines.iter().map(|(s, e)| (s - off, e - off)).filter(|(s, _)| *s >= 0).collect();
            let f = fit(&act, &subs, 60_000).unwrap();
            assert!(f.reliable(), "off={off} {f:?}");
            assert_eq!(f.scale, 1.0, "off={off} {f:?}");
            // 字幕多留的那一下會讓結果偏早一點點，容許 0.2 秒
            assert!((f.shift_ms - off).abs() <= 200, "off={off} {f:?}");
            assert!(f.overlap > 0.7, "off={off} {f:?}");
        }
    }

    #[test]
    fn finds_a_frame_rate_change() {
        let (act, lines) = episode(600, 23);
        // 字幕是照 25fps 版做的（比較快），要套在 23.976 的影片上：時間要 ×25/23.976，另外還差 1.5 秒
        let k = 25.0 / NTSC;
        let subs: Vec<(i64, i64)> = lines.iter().map(|(s, e)| (((s - 1500) as f64 / k) as i64, ((e - 1500) as f64 / k) as i64)).collect();
        let f = fit(&act, &subs, 60_000).unwrap();
        assert!(f.reliable(), "{f:?}");
        assert!((f.scale - k).abs() < 1e-9, "{f:?}");
        assert!((f.shift_ms - 1500).abs() <= 200, "{f:?}");
        assert_eq!(ratio_label(f.scale), "25→23.976");
        // 反過來
        let k = NTSC / 25.0;
        let subs: Vec<(i64, i64)> = lines.iter().map(|(s, e)| (((s + 900) as f64 / k) as i64, ((e + 900) as f64 / k) as i64)).collect();
        let f = fit(&act, &subs, 60_000).unwrap();
        assert!(f.reliable() && (f.scale - k).abs() < 1e-9 && (f.shift_ms + 900).abs() <= 200, "{f:?}");
        // 本來就對的字幕不能被亂改速度
        let f = fit(&act, &lines, 60_000).unwrap();
        assert!(f.reliable() && f.scale == 1.0 && f.shift_ms.abs() <= 200, "{f:?}");
    }

    #[test]
    fn unrelated_subtitles_are_refused() {
        // 另一集的字幕：對不上，不能硬給一個答案
        for (s1, s2) in [(31u64, 977u64), (5, 6), (100, 200), (7, 70)] {
            let (act, _) = episode(300, s1);
            let (_, other) = episode(300, s2);
            let f = fit(&act, &other, 60_000).unwrap();
            assert!(!f.reliable(), "{s1}/{s2} {f:?}");
        }
    }

    #[test]
    fn a_small_search_range_still_gives_a_sound_verdict() {
        // 只准找前後 5 秒：扣掉高峰附近以後，搜尋範圍裡沒剩多少格可以估「沒對上時的樣子」，要看更寬的範圍才準
        let (act, lines) = episode(300, 11);
        let subs: Vec<(i64, i64)> = lines.iter().map(|(s, e)| (s - 2300, e - 2300)).collect();
        let f = fit(&act, &subs, 5_000).unwrap();
        assert!(f.reliable() && (f.shift_ms - 2300).abs() <= 200, "{f:?}");
        let wide = fit(&act, &subs, 60_000).unwrap();
        assert!((f.z - wide.z).abs() < 0.5, "小範圍 {f:?}／大範圍 {wide:?}");
        // 另一集的字幕，小範圍一樣要拒絕
        for (s1, s2) in [(31u64, 977u64), (5, 6), (100, 200), (7, 70)] {
            let (act, _) = episode(300, s1);
            let (_, other) = episode(300, s2);
            let f = fit(&act, &other, 5_000).unwrap();
            assert!(!f.reliable(), "{s1}/{s2} {f:?}");
        }
    }

    #[test]
    fn feeding_in_pieces_gives_the_same_result() {
        // 有起伏的聲音（不是真的人聲也沒關係，只要每一框的機率不一樣）
        let mut rng = Rng(3);
        let a: Vec<f32> = (0..RATE * 6 + 77).map(|i| (0.2 + 0.2 * (i as f32 / 900.0).sin()) * rng.next()).collect();
        let whole = activity(&a);
        let mut v = Vad::new();
        let mut at = 0;
        while at < a.len() {
            // 大小不一：有比一個框小的、剛好的、跨好幾個框的
            let n = [1usize, 100, 255, 256, 257, 1000, 4096][(rng.range(0.0, 6.99)) as usize].min(a.len() - at);
            v.push(&a[at..at + n]);
            at += n;
        }
        assert_eq!(v.finish(), whole);
        // 從 WAV 檔讀也一樣（檔頭多一個區塊、資料長度是奇數個位元組都要能讀）
        let pcm: Vec<i16> = a.iter().map(|x| (x * 32767.0) as i16).collect();
        let expect = activity(&pcm.iter().map(|x| *x as f32 / 32768.0).collect::<Vec<_>>());
        let mut wav: Vec<u8> = Vec::new();
        wav.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0LIST\x04\0\0\0abcddata\xff\xff\xff\xff");
        for x in &pcm {
            wav.extend_from_slice(&x.to_le_bytes());
        }
        wav.push(0x7f);
        let path = std::env::temp_dir().join(format!("amber-vad-test-{}.wav", std::process::id()));
        std::fs::write(&path, &wav).unwrap();
        let got = activity_of_wav(&path);
        let _ = std::fs::remove_file(&path);
        assert_eq!(got.unwrap(), expect);
        // 檔頭的說明文字裡剛好有「data」、而且比 4 KB 還長：照區塊走就不會認錯聲音的開頭
        let mut long: Vec<u8> = Vec::new();
        long.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0LIST");
        let info: Vec<u8> = b"INFOINAM".iter().copied().chain(b"my data backup ".iter().copied().cycle().take(6001)).collect();
        long.extend_from_slice(&(info.len() as u32).to_le_bytes());
        long.extend_from_slice(&info);
        long.push(0);
        long.extend_from_slice(b"data\xff\xff\xff\xff");
        for x in &pcm {
            long.extend_from_slice(&x.to_le_bytes());
        }
        std::fs::write(&path, &long).unwrap();
        assert_eq!(activity_of_wav(&path).unwrap(), expect);
        // 不到一秒的聲音、不是 WAV、檔頭壞掉：回報錯誤，不會當掉
        std::fs::write(&path, &wav[..2000]).unwrap();
        assert!(activity_of_wav(&path).is_err());
        std::fs::write(&path, b"not a wav file").unwrap();
        assert!(activity_of_wav(&path).is_err());
        std::fs::write(&path, b"RIFF\0\0\0\0WAVEjunk\xff\xff\xff\xffabc").unwrap();
        assert!(activity_of_wav(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn offset_outside_the_search_range_is_flagged() {
        let (act, lines) = episode(300, 11);
        let subs: Vec<(i64, i64)> = lines.iter().map(|(s, e)| (s + 45_000, e + 45_000)).collect();
        // 真正要 −45 秒，但只准找 ±20 秒：不能當成可靠
        let f = fit(&act, &subs, 20_000).unwrap();
        assert!(!f.reliable(), "{f:?}");
        // 範圍放大就找得到
        let f = fit(&act, &subs, 60_000).unwrap();
        assert!(f.reliable() && (f.shift_ms + 45_000).abs() <= 200, "{f:?}");
    }

    #[test]
    fn nothing_to_match_gives_none() {
        let (act, lines) = episode(60, 5);
        assert!(fit(&act, &[], 60_000).is_none());
        // 整段機率都一樣（沒有起伏可以比）
        assert!(fit(&vec![0.2f32; 60 * HZ], &lines, 60_000).is_none());
        assert!(fit(&[], &lines, 60_000).is_none());
    }

    #[test]
    fn signs_and_lyrics_are_left_out() {
        let mut ass = String::from("[Script Info]\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
        for i in 0..12 {
            ass.push_str(&format!("Dialogue: 0,0:00:{:02}.00,0:00:{:02}.00,Default,,0,0,0,,第 {i} 句，還有逗號\n", 10 + i * 3, 12 + i * 3));
        }
        ass.push_str("Dialogue: 0,0:01:00.00,0:01:05.00,Sign,,0,0,0,,{\\pos(320,40)}招牌\n");
        ass.push_str("Dialogue: 0,0:01:10.00,0:01:14.00,OP,,0,0,0,,{\\k20}ka{\\k30}ra\n");
        ass.push_str("Dialogue: 0,0:01:20.00,0:01:22.00,Default,,0,0,0,,{\\p1}m 0 0 l 10 0{\\p0}\n");
        ass.push_str("Dialogue: 0,0:00:00.00,0:23:40.00,Default,,0,0,0,,浮水印\n");
        ass.push_str("Dialogue: 0,0:01:30.00,0:01:32.00,Default,,0,0,0,,{\\an8\\fs40}上方的對白也算\n");
        // 沒有特效標籤、只靠樣式名稱區分的歌詞和製作名單
        ass.push_str("Dialogue: 0,0:01:40.00,0:01:43.00,ED-JP,,0,0,0,,歌詞沒有特效\n");
        ass.push_str("Dialogue: 0,0:01:45.00,0:01:47.00,Staff,,0,0,0,,製作名單\n");
        // 樣式名稱裡剛好有 op／ed 這幾個字母的對白要留著
        ass.push_str("Dialogue: 0,0:01:50.00,0:01:52.00,Top,,0,0,0,,樣式叫 Top 的對白\\N第二行\n");
        ass.push_str("Dialogue: 0,0:01:55.00,0:01:57.00,Red,,0,0,0,,文字裡寫 \\pos(1,2) 但不在大括號裡，還有 {\\i1}斜體{\\i0}\n");
        let ev = dialogue_events(&ass, "ass");
        assert_eq!(ev.len(), 15, "{ev:?}");
        assert_eq!(ev[0], (10_000, 12_000));
        assert_eq!(ev[12], (90_000, 92_000));
        assert_eq!(ev[13], (110_000, 112_000));
        assert_eq!(ev[14], (115_000, 117_000));
        let mut srt = String::new();
        for i in 0..11 {
            srt.push_str(&format!("{}\n00:00:{:02},000 --> 00:00:{:02},500\n第 {i} 句\n\n", i + 1, 10 + i * 3, 11 + i * 3));
        }
        srt.push_str("12\n00:01:00,000 --> 00:01:03,000\n[音樂]\n\n13\n00:01:05,000 --> 00:01:08,000\n♪ 歌詞 ♪\n\n14\n00:01:10,000 --> 00:01:12,000\n（笑聲）\n但是後面有講話\n\n");
        srt.push_str("15\n00:01:15,000 --> 00:01:17,000\n<i>[音樂]</i>\n\n16\n00:01:20,000 --> 00:01:22,000\n<i>斜體的對白</i>\n\n17\n00:01:25,000 --> 00:01:27,000\n<font color=\"#fff\">（門鈴聲）</font>\n\n");
        let ev = dialogue_events(&srt, "srt");
        assert_eq!(ev.len(), 13, "{ev:?}");
        assert_eq!(ev[11], (70_000, 72_000));
        assert_eq!(ev[12], (80_000, 82_000));
        // 過濾後剩太少（整份都是特效字）：全部都用，不要變成沒東西可比
        let few = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.00,S,,0,0,0,,{\\pos(1,1)}a\nDialogue: 0,0:00:03.00,0:00:04.00,S,,0,0,0,,{\\pos(1,1)}b\n";
        assert_eq!(dialogue_events(few, "ass").len(), 2);
    }

    #[test]
    fn ratio_labels() {
        assert_eq!(ratio_label(1.0), "");
        assert_eq!(ratio_label(NTSC / 25.0), "23.976→25");
        assert_eq!(ratio_label(24.0 / NTSC), "24→23.976");
        assert_eq!(ratio_label(25.0 / 24.0), "25→24");
        assert_eq!(ratio_label(1.5), "×1.50000");
        // 每一種會試的速度比都有名字
        for r in RATIOS.iter().skip(1) {
            assert!(ratio_label(*r).contains('→'), "{r}");
        }
    }

    #[test]
    fn html_tags_are_removed_but_a_plain_less_than_sign_stays() {
        assert_eq!(strip_tags("<i>[音樂]</i>"), "[音樂]");
        assert_eq!(strip_tags("<font color=\"#fff\">字</font>尾"), "字尾");
        assert_eq!(strip_tags("1 < 2 而且 3 > 2"), "1 < 2 而且 3 > 2");
        assert_eq!(strip_tags("a <b 沒有關起來\n下一行 > 不算"), "a <b 沒有關起來\n下一行 > 不算");
        assert_eq!(strip_tags("沒有標籤"), "沒有標籤");
        assert_eq!(strip_tags("<"), "<");
        assert!(srt_is_speech("如果 1 < 2 就對了"));
        assert!(!srt_is_speech("<i>（笑聲）</i>"));
    }

    #[test]
    fn style_names() {
        for s in ["OP", "ed", "OP-JP", "ED_CN", "Opening", "OP1", "ED2", "Sign", "Signs", "sign_top", "Staff", "Title", "Karaoke", "Insert Song", "Note", "Screen", "TS", "歌詞-日", "屏幕字", "標題"] {
            assert!(style_is_not_speech(s), "{s}");
        }
        for s in ["Default", "Top", "Red", "Speed", "Dialogue", "Main", "Ted", "Hope", "Italic", "對白", "旁白", "Default - Alt", "main2", ""] {
            assert!(!style_is_not_speech(s), "{s}");
        }
    }

    /// 用真的錄音檢查（平常不跑）：AMBER_SYNC_WAV＝16 kHz 單聲道 16-bit WAV，AMBER_SYNC_SRT＝對好時間的 SRT，
    /// AMBER_SYNC_OTHER＝另一集的 SRT（可以不給）。把字幕故意移開，再看找不找得回來；另一集的字幕要被拒絕
    #[test]
    #[ignore]
    fn real_recording() {
        let (Ok(wav), Ok(srt)) = (std::env::var("AMBER_SYNC_WAV"), std::env::var("AMBER_SYNC_SRT")) else { return };
        let data = std::fs::read(&wav).unwrap();
        assert_eq!(u32::from_le_bytes([data[24], data[25], data[26], data[27]]) as usize, RATE, "要 16 kHz");
        let pos = data.windows(4).position(|w| w == b"data").unwrap() + 8;
        let a: Vec<f32> = data[pos..].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
        let text = std::fs::read_to_string(&srt).unwrap();
        let ev = dialogue_events(&text, "srt");
        let t0 = std::time::Instant::now();
        let act = activity(&a);
        let took = t0.elapsed();
        let truth = sub_signal(&ev, 1.0, act.len());
        let on = act.iter().filter(|x| **x > 0.5).count() as f32;
        let both = act.iter().zip(&truth).filter(|(x, y)| **x > 0.5 && **y > 0.5).count() as f32;
        println!("{:.0}s audio, detector took {took:?}; speech={:.1}% subs={:.1}% recall={:.1}% precision={:.1}%", a.len() as f32 / RATE as f32, on / act.len() as f32 * 100.0, truth.iter().sum::<f32>() / act.len() as f32 * 100.0, both / truth.iter().sum::<f32>() * 100.0, both / on * 100.0);
        let mut bad = 0;
        for off in [0i64, -3200, 5730, -27_450, 48_100] {
            let subs: Vec<(i64, i64)> = ev.iter().map(|(s, e)| (s - off, e - off)).collect();
            let f = fit(&act, &subs, 60_000).unwrap();
            println!("off={off:+} -> {f:?} err={}", f.shift_ms - off);
            bad += (!f.reliable() || (f.shift_ms - off).abs() > 300 || f.scale != 1.0) as u32;
        }
        for (k, name) in [(25.0 / NTSC, "25->23.976"), (NTSC / 25.0, "23.976->25"), (24.0 / NTSC, "24->23.976")] {
            let subs: Vec<(i64, i64)> = ev.iter().map(|(s, e)| (((s - 2100) as f64 / k) as i64, ((e - 2100) as f64 / k) as i64)).collect();
            let f = fit(&act, &subs, 60_000).unwrap();
            println!("{name} -> {f:?} err={}", f.shift_ms - 2100);
            // 只差 0.1% 的那一種，認成不變速也可以，只要整體沒有差太多
            let scale_ok = (f.scale - k).abs() < 1e-9 || (name == "24->23.976" && f.scale == 1.0);
            bad += (!f.reliable() || !scale_ok || (f.shift_ms - 2100).abs() > 700) as u32;
        }
        if let Ok(other) = std::env::var("AMBER_SYNC_OTHER") {
            let ev2 = dialogue_events(&std::fs::read_to_string(&other).unwrap(), "srt");
            for off in [0i64, 7000, -19_000] {
                let subs: Vec<(i64, i64)> = ev2.iter().map(|(s, e)| (s - off, e - off)).collect();
                let f = fit(&act, &subs, 60_000).unwrap();
                println!("other episode off={off:+} -> {f:?}");
                bad += f.reliable() as u32;
            }
        }
        assert_eq!(bad, 0);
    }
}
