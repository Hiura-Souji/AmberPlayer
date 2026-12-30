//! 依音訊自動對時（類似 Sushi）：字幕原本配合 A 影片（例如 TV／Web 源），要用在 B 影片（例如 BD 源）。
//! 1. 用另一個 libmpv（編碼模式，不顯示畫面）把兩部影片的聲音轉成 8 kHz 單聲道 WAV。
//! 2. 字幕依時間分組，每組取 A 的那段聲音，在 B 的預期位置附近用正規化互相關（FFT）找最像的地方。
//!    找不到（例如 TV 版有廣告、片頭長度不同）就改用整部影片的音量包絡粗找，再精細比對。
//! 3. 平滑：去掉孤立的異常值，位移相近的連續區段取平均，沒聲音或找不到的句子沿用鄰近區段。
//! 4. 每一句套用所屬組的位移，另存新字幕。

use crate::asstools;
use crate::mpv::{Event, Mpv};
use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const RATE: usize = 8000;
/// 音量包絡的取樣率（每秒幾格）
const ENV_RATE: usize = 100;
const GOOD: f32 = 0.55;

/// 把影片的聲音轉成 8 kHz 單聲道（libmpv 編碼模式，速度遠快於播放）
pub fn extract(media: &str, progress: &dyn Fn(&str)) -> Result<Vec<f32>, String> {
    extract_at(media, RATE, progress)
}

/// 同上，取樣率自己指定
pub fn extract_at(media: &str, rate: usize, progress: &dyn Fn(&str)) -> Result<Vec<f32>, String> {
    let wav = extract_wav(media, rate, progress)?;
    let data = std::fs::read(&wav).map_err(|e| format!("{}：{e}", wav.display()));
    let _ = std::fs::remove_file(&wav);
    let data = data?;
    let pos = wav_data_start(&mut std::io::Cursor::new(&data[..]))? as usize;
    let pcm = &data[pos.min(data.len())..];
    let s: Vec<f32> = pcm.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect();
    if s.len() < rate {
        return Err(format!("{}：沒有聲音", media));
    }
    Ok(s)
}

/// WAV 檔裡聲音資料從第幾個位元組開始（讀完之後 r 剛好停在那裡）。
/// 照 RIFF 的格式一個區塊一個區塊走：每個區塊是 4 個字元的名稱＋4 個位元組的長度＋內容（長度是奇數時多補一個位元組）。
/// 不能直接在檔案裡找「data」這四個字：影片的標題之類會被寫進檔頭的 LIST 區塊，裡面可能剛好有這個字，也可能很長
pub fn wav_data_start(r: &mut impl std::io::Read) -> Result<u64, String> {
    let bad = || "bad wav".to_string();
    let mut head = [0u8; 12];
    r.read_exact(&mut head).map_err(|_| bad())?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err(bad());
    }
    let mut pos = 12u64;
    loop {
        let mut ch = [0u8; 8];
        r.read_exact(&mut ch).map_err(|_| bad())?;
        pos += 8;
        if &ch[..4] == b"data" {
            return Ok(pos);
        }
        let len = u32::from_le_bytes([ch[4], ch[5], ch[6], ch[7]]) as u64;
        let skip = len + (len & 1);
        // 檔頭的區塊都很小；長度不合理（例如壞掉的檔案）就不要傻傻地讀下去
        if skip > 1 << 24 || std::io::copy(&mut std::io::Read::take(&mut *r, skip), &mut std::io::sink()).map_err(|_| bad())? != skip {
            return Err(bad());
        }
        pos += skip;
    }
}

/// 把影片的聲音轉成單聲道 16-bit WAV 暫存檔（libmpv 編碼模式），回傳檔案路徑；用完要自己刪。
/// 長片不想整部讀進記憶體時用這個，自己一段一段讀（單片對時的人聲偵測就是這樣）
pub fn extract_wav(media: &str, rate: usize, progress: &dyn Fn(&str)) -> Result<PathBuf, String> {
    let m = Mpv::load()?;
    // first_pts=0：聲音比影片晚開始（mkv 常見的音軌延遲）時，前面補上靜音，輸出的第 0 秒才會是影片的第 0 秒；
    // 少了這個，延遲的那一段會被吃掉，對出來的字幕就差了那麼多
    let af = format!("lavfi=[aresample={rate}:first_pts=0,aformat=sample_fmts=s16:channel_layouts=mono]");
    let wav = std::env::temp_dir().join(format!("amber-sync-{}-{}-{rate}.wav", std::process::id(), media.len() ^ (media.as_ptr() as usize & 0xffff)));
    let _ = std::fs::remove_file(&wav);
    let w = wav.to_string_lossy().to_string();
    for (k, v) in [
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("terminal", "no"),
        ("o", w.as_str()),
        ("of", "wav"),
        ("oac", "pcm_s16le"),
        ("vid", "no"),
        ("sid", "no"),
        ("af", af.as_str()),
    ] {
        m.set_option(k, v).map_err(|e| format!("{k}: {e}"))?;
    }
    m.initialize()?;
    m.command(&["loadfile", media])?;
    let t0 = std::time::Instant::now();
    loop {
        match m.wait_event(1.0) {
            Event::EndFile | Event::Shutdown => break,
            _ => {}
        }
        if t0.elapsed().as_secs() > 1800 {
            break;
        }
        progress(&format!("{:.0}s", t0.elapsed().as_secs_f32()));
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    if !wav.is_file() {
        return Err(format!("{}：沒有聲音", media));
    }
    Ok(wav)
}

/// 音量包絡（10 ms 一格的 RMS，減去 1 秒平均），用來在整部影片裡粗找
fn envelope(a: &[f32]) -> Vec<f32> {
    let step = RATE / ENV_RATE;
    let rms: Vec<f32> = a.chunks(step).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let win = ENV_RATE;
    let mut pre = vec![0f32; rms.len() + 1];
    for (i, v) in rms.iter().enumerate() {
        pre[i + 1] = pre[i] + v;
    }
    (0..rms.len())
        .map(|i| {
            let (lo, hi) = (i.saturating_sub(win / 2), (i + win / 2).min(rms.len()));
            rms[i] - (pre[hi] - pre[lo]) / (hi - lo).max(1) as f32
        })
        .collect()
}

struct Corr {
    planner: FftPlanner<f32>,
}

impl Corr {
    /// 正規化互相關：seg 在 hay 裡最像的位置與分數（-1～1）
    fn best(&mut self, seg: &[f32], hay: &[f32], top: usize) -> Vec<(usize, f32)> {
        let l = seg.len();
        if l == 0 || hay.len() < l {
            return Vec::new();
        }
        let mean = seg.iter().sum::<f32>() / l as f32;
        let s: Vec<f32> = seg.iter().map(|x| x - mean).collect();
        let snorm = s.iter().map(|x| x * x).sum::<f32>().sqrt();
        if snorm < 1e-6 {
            return Vec::new();
        }
        let n = (hay.len() + l).next_power_of_two();
        let fft = self.planner.plan_fft_forward(n);
        let ifft = self.planner.plan_fft_inverse(n);
        let mut a: Vec<Complex32> = hay.iter().map(|x| Complex32::new(*x, 0.0)).chain(std::iter::repeat(Complex32::new(0.0, 0.0))).take(n).collect();
        let mut b: Vec<Complex32> = s.iter().map(|x| Complex32::new(*x, 0.0)).chain(std::iter::repeat(Complex32::new(0.0, 0.0))).take(n).collect();
        fft.process(&mut a);
        fft.process(&mut b);
        for (x, y) in a.iter_mut().zip(b.iter()) {
            *x *= y.conj();
        }
        ifft.process(&mut a);
        // hay 每個視窗的能量（減平均）
        let mut p1 = vec![0f64; hay.len() + 1];
        let mut p2 = vec![0f64; hay.len() + 1];
        for (i, v) in hay.iter().enumerate() {
            p1[i + 1] = p1[i] + *v as f64;
            p2[i + 1] = p2[i] + (*v as f64) * (*v as f64);
        }
        let mut res: Vec<(usize, f32)> = (0..=hay.len() - l)
            .map(|k| {
                let sum = p1[k + l] - p1[k];
                let e = ((p2[k + l] - p2[k]) - sum * sum / l as f64).max(0.0).sqrt() as f32;
                let c = a[k].re / n as f32;
                (k, if e > 1e-6 { c / (snorm * e) } else { 0.0 })
            })
            .collect();
        if top <= 1 {
            return res.into_iter().max_by(|x, y| x.1.total_cmp(&y.1)).into_iter().collect();
        }
        // 前幾名（彼此至少相隔一個片段長度）
        res.sort_by(|x, y| y.1.total_cmp(&x.1));
        let mut out: Vec<(usize, f32)> = Vec::new();
        for (k, v) in res {
            if out.iter().all(|(o, _)| (*o as i64 - k as i64).unsigned_abs() as usize > l) {
                out.push((k, v));
                if out.len() >= top {
                    break;
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct Group {
    pub start: i64,
    pub end: i64,
    pub lines: Vec<usize>,
    pub shift: i64,
    pub score: f32,
    pub ok: bool,
}

/// 字幕分組：時間重疊或相隔很近的句子一組（最長 8 秒）
fn groups(events: &[(usize, i64, i64)]) -> Vec<Group> {
    let mut ev: Vec<(usize, i64, i64)> = events.iter().filter(|e| e.2 > e.1).cloned().collect();
    ev.sort_by_key(|e| (e.1, e.2));
    let mut out: Vec<Group> = Vec::new();
    for (li, s, e) in ev {
        match out.last_mut() {
            Some(g) if s <= g.end + 150 && e.max(g.end) - g.start <= 8000 => {
                g.end = g.end.max(e);
                g.lines.push(li);
            }
            _ => out.push(Group { start: s, end: e, lines: vec![li], shift: 0, score: 0.0, ok: false }),
        }
    }
    out
}

fn ms2s(ms: i64) -> i64 {
    ms * RATE as i64 / 1000
}
fn s2ms(s: i64) -> i64 {
    s * 1000 / RATE as i64
}

/// 對齊：回傳每一組的位移
pub fn align(src: &[f32], dst: &[f32], events: &[(usize, i64, i64)], window_ms: i64, progress: &dyn Fn(usize, usize)) -> Vec<Group> {
    let mut gs = groups(events);
    let mut c = Corr { planner: FftPlanner::new() };
    let env_dst = envelope(dst);
    let env_src = envelope(src);
    let mut shift: i64 = 0;
    let mut first = true;
    let total = gs.len();
    for (gi, g) in gs.iter_mut().enumerate() {
        if gi % 5 == 0 {
            progress(gi, total);
        }
        // 片段至少 1.5 秒，太短的往兩邊補
        let mut a0 = g.start - 100;
        let mut a1 = g.end + 100;
        if a1 - a0 < 1500 {
            let pad = (1500 - (a1 - a0)) / 2;
            a0 -= pad;
            a1 += pad;
        }
        let (s0, s1) = (ms2s(a0).max(0) as usize, (ms2s(a1).max(0) as usize).min(src.len()));
        if s1 <= s0 + RATE / 2 {
            continue;
        }
        let seg = &src[s0..s1];
        // 幾乎沒聲音的片段無法比對
        if seg.iter().map(|x| x * x).sum::<f32>() / (seg.len() as f32) < 1e-7 {
            continue;
        }
        let try_local = |c: &mut Corr, center: i64, win: i64| -> Option<(i64, f32)> {
            let h0 = (ms2s(a0 + center - win)).max(0) as usize;
            let h1 = ((ms2s(a1 + center + win)).max(0) as usize).min(dst.len());
            if h1 <= h0 + seg.len() {
                return None;
            }
            c.best(seg, &dst[h0..h1], 1).first().map(|(k, v)| (s2ms((h0 + k) as i64) - a0 + (a0 - s2ms(s0 as i64)), *v))
        };
        let mut found = if first { None } else { try_local(&mut c, shift, window_ms).filter(|(_, v)| *v >= GOOD) };
        if found.is_none() {
            // 整部粗找：用音量包絡（片段太短時加長到 6 秒以提高辨識度）
            let e0 = (a0.min(g.start - 2000).max(0) as usize * ENV_RATE / 1000).min(env_src.len());
            let e1 = ((a1.max(g.end + 2000)) as usize * ENV_RATE / 1000).min(env_src.len());
            if e1 > e0 + 20 {
                let cands = c.best(&env_src[e0..e1], &env_dst, 5);
                let mut best: Option<(i64, f32)> = None;
                for (k, _) in cands {
                    let center = (k as i64 - e0 as i64) * 1000 / ENV_RATE as i64;
                    if let Some(r) = try_local(&mut c, center, 400) {
                        if best.is_none_or(|b| r.1 > b.1) {
                            best = Some(r);
                        }
                    }
                }
                found = best.filter(|(_, v)| *v >= GOOD);
            }
        }
        if let Some((sh, v)) = found {
            shift = sh;
            first = false;
            g.shift = sh;
            g.score = v;
            g.ok = true;
        }
    }
    progress(total, total);
    smooth(&mut gs);
    gs
}

fn median(v: &mut [i64]) -> i64 {
    v.sort();
    v[v.len() / 2]
}

/// 平滑：孤立異常值改成鄰近的值、相近的連續區段取平均、沒找到的沿用最近的區段
fn smooth(gs: &mut [Group]) {
    let ok: Vec<usize> = (0..gs.len()).filter(|i| gs[*i].ok).collect();
    if ok.is_empty() {
        return;
    }
    // 1. 異常值：和前後各兩個有效組的中位數差超過 0.5 秒，而且前後兩組彼此一致
    for (p, &i) in ok.iter().enumerate() {
        let lo = p.saturating_sub(2);
        let hi = (p + 3).min(ok.len());
        let mut near: Vec<i64> = ok[lo..hi].iter().filter(|&&j| j != i).map(|&j| gs[j].shift).collect();
        if near.len() < 2 {
            continue;
        }
        let m = median(&mut near);
        let consistent = near.iter().all(|x| (x - m).abs() <= 100);
        if (gs[i].shift - m).abs() > 500 && consistent {
            gs[i].shift = m;
            gs[i].score *= 0.5;
        }
    }
    // 2. 連續、位移相差 80 ms 以內的有效組合成區段，取分數加權平均
    let mut blocks: Vec<Vec<usize>> = Vec::new();
    for &i in &ok {
        match blocks.last_mut() {
            Some(b) if (gs[*b.last().unwrap()].shift - gs[i].shift).abs() <= 80 => b.push(i),
            _ => blocks.push(vec![i]),
        }
    }
    for b in &blocks {
        let wsum: f32 = b.iter().map(|&i| gs[i].score).sum();
        let avg = b.iter().map(|&i| gs[i].shift as f32 * gs[i].score).sum::<f32>() / wsum.max(1e-6);
        for &i in b {
            gs[i].shift = avg.round() as i64;
        }
    }
    // 3. 沒找到的：用時間上最近的有效組
    for i in 0..gs.len() {
        if gs[i].ok {
            continue;
        }
        let prev = (0..i).rev().find(|&j| gs[j].ok);
        let next = (i + 1..gs.len()).find(|&j| gs[j].ok);
        let pick = match (prev, next) {
            (Some(p), Some(n)) => {
                if gs[i].start - gs[p].end <= gs[n].start - gs[i].end {
                    p
                } else {
                    n
                }
            }
            (Some(p), None) => p,
            (None, Some(n)) => n,
            (None, None) => continue,
        };
        gs[i].shift = gs[pick].shift;
    }
}

/// 對時結果的區段說明：（開始, 結束, 位移）
pub fn segments(gs: &[Group]) -> Vec<(i64, i64, i64)> {
    let mut out: Vec<(i64, i64, i64)> = Vec::new();
    for g in gs {
        match out.last_mut() {
            Some(s) if s.2 == g.shift => s.1 = g.end,
            _ => out.push((g.start, g.end, g.shift)),
        }
    }
    out
}

/// 整個流程：subs 為要對時的字幕（可多個，同一個來源），回傳（新檔, 說明）
pub fn run(src_media: &str, dst_media: &str, subs: &[PathBuf], window_ms: i64, progress: &dyn Fn(String)) -> Result<(Vec<PathBuf>, String), String> {
    progress(crate::lang::trf("as.extract", &[&Path::new(src_media).file_name().unwrap_or_default().to_string_lossy()]));
    let a = extract(src_media, &|_| {})?;
    progress(crate::lang::trf("as.extract", &[&Path::new(dst_media).file_name().unwrap_or_default().to_string_lossy()]));
    let b = extract(dst_media, &|_| {})?;
    let mut out = Vec::new();
    let mut report = String::new();
    for sub in subs {
        let k = asstools::kind_of(sub);
        if k.is_empty() {
            continue;
        }
        let (text, enc) = asstools::read(sub)?;
        let ev = asstools::events(&text, k);
        let name = sub.file_name().unwrap_or_default().to_string_lossy().to_string();
        let gs = align(&a, &b, &ev, window_ms, &|i, n| progress(crate::lang::trf("as.matching", &[&name, &i.to_string(), &n.to_string()])));
        let mut map: HashMap<usize, i64> = HashMap::new();
        for g in &gs {
            for &l in &g.lines {
                map.insert(l, g.shift);
            }
        }
        let new_text = asstools::apply_shifts(&text, k, &map);
        let dst = asstools::tagged_path(sub, "synced");
        std::fs::write(&dst, asstools::encode(&new_text, enc)).map_err(|e| e.to_string())?;
        let ok = gs.iter().filter(|g| g.ok).count();
        report.push_str(&crate::lang::trf("as.report", &[&name, &ok.to_string(), &gs.len().to_string()]));
        report.push('\n');
        for (s, e, sh) in segments(&gs).iter().take(12) {
            report.push_str(&format!("  {}–{}：{:+.3}s\n", crate::util::fmt_time(*s as f64 / 1000.0), crate::util::fmt_time(*e as f64 / 1000.0), *sh as f64 / 1000.0));
        }
        out.push(dst);
    }
    Ok((out, report))
}
