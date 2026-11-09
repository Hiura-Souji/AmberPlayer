//! 直接讀 MKV 檔取出文字字幕（SRT／ASS／SSA／WebVTT），給字幕清單用。
//! 只讀元素標頭，影音區塊直接跳過，比用播放器逐句跳快很多。
//! 支援字幕軌壓縮（zlib、標頭去除），不支援圖形字幕（PGS／VobSub 沒有文字）。

use std::fs::File;
use std::io::{BufReader, Read};

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_INFO: u32 = 0x1549_A966;
const ID_TIMECODE_SCALE: u32 = 0x2A_D7B1;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_CODEC_ID: u32 = 0x86;
const ID_CONTENT_ENCODINGS: u32 = 0x6D80;
const ID_CONTENT_ENCODING: u32 = 0x6240;
const ID_CONTENT_COMPRESSION: u32 = 0x5034;
const ID_COMP_ALGO: u32 = 0x4254;
const ID_COMP_SETTINGS: u32 = 0x4255;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_CLUSTER_TIMECODE: u32 = 0xE7;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;

#[derive(Default, Clone)]
struct Track {
    num: u64,
    codec: String,
    /// 0＝zlib、3＝標頭去除；None＝沒壓縮
    comp: Option<u64>,
    comp_settings: Vec<u8>,
}

struct R {
    f: BufReader<File>,
    pos: u64,
    len: u64,
}

impl R {
    fn byte(&mut self) -> Option<u8> {
        let mut b = [0u8; 1];
        self.f.read_exact(&mut b).ok()?;
        self.pos += 1;
        Some(b[0])
    }

    fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut v = vec![0u8; n];
        self.f.read_exact(&mut v).ok()?;
        self.pos += n as u64;
        Some(v)
    }

    fn skip(&mut self, n: u64) -> Option<()> {
        self.f.seek_relative(n as i64).ok()?;
        self.pos += n;
        Some(())
    }

    /// 元素 ID（保留長度標記位元）
    fn id(&mut self) -> Option<u32> {
        let b = self.byte()?;
        let n = b.leading_zeros() as usize + 1;
        if n > 4 {
            return None;
        }
        let mut v = b as u32;
        for _ in 1..n {
            v = (v << 8) | self.byte()? as u32;
        }
        Some(v)
    }

    /// 元素大小；None 表示讀不到，Some(u64::MAX) 表示「未知大小」
    fn size(&mut self) -> Option<u64> {
        let b = self.byte()?;
        let n = b.leading_zeros() as usize + 1;
        if n > 8 {
            return None;
        }
        let mask = if n == 8 { 0 } else { 0xFFu8 >> n };
        let mut v = (b & mask) as u64;
        let mut all_ones = v == mask as u64;
        for _ in 1..n {
            let x = self.byte()?;
            all_ones &= x == 0xFF;
            v = (v << 8) | x as u64;
        }
        Some(if all_ones { u64::MAX } else { v })
    }

    fn uint(&mut self, size: u64) -> Option<u64> {
        if size > 8 {
            self.skip(size)?;
            return Some(0);
        }
        let mut v = 0u64;
        for _ in 0..size {
            v = (v << 8) | self.byte()? as u64;
        }
        Some(v)
    }
}

fn vint(b: &[u8]) -> Option<(u64, usize)> {
    let first = *b.first()?;
    let n = first.leading_zeros() as usize + 1;
    if n > 8 || b.len() < n {
        return None;
    }
    let mask = if n == 8 { 0 } else { 0xFFu8 >> n };
    let mut v = (first & mask) as u64;
    for x in &b[1..n] {
        v = (v << 8) | *x as u64;
    }
    Some((v, n))
}

fn is_text(codec: &str) -> bool {
    matches!(codec, "S_TEXT/UTF8" | "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" | "S_TEXT/WEBVTT")
}

/// MKV 區塊內容 → 顯示用文字
fn block_text(codec: &str, data: &[u8]) -> String {
    let s = String::from_utf8_lossy(data);
    if codec.contains("ASS") || codec.contains("SSA") {
        // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text
        let text = s.splitn(9, ',').nth(8).unwrap_or("");
        crate::more::strip_ass(text)
    } else {
        crate::more::strip_ass(&s.replace('\n', " ").replace('\r', ""))
    }
}

/// 讀出某個字幕軌（TrackNumber＝mpv 的 src-id）的所有句子（秒, 文字）
/// 不是 MKV、找不到軌道或是圖形字幕時回傳 None（改用其他方法）
pub fn read(path: &str, track_num: u64) -> Option<Vec<(f64, String)>> {
    let f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    // 小緩衝：跳過大區塊時少讀一點
    let mut r = R { f: BufReader::with_capacity(16 * 1024, f), pos: 0, len };
    // EBML 檔頭
    if r.id()? != 0x1A45_DFA3 {
        return None;
    }
    let hs = r.size()?;
    r.skip(hs)?;
    let mut scale: u64 = 1_000_000;
    let mut tracks: Vec<Track> = Vec::new();
    let mut target: Option<Track> = None;
    let mut cluster_tc: u64 = 0;
    let mut rows: Vec<(f64, String)> = Vec::new();
    // 目前所在的容器（用來判斷子元素屬於誰）
    let mut in_track = false;
    let mut in_comp = false;
    while r.pos + 2 < r.len {
        let Some(id) = r.id() else { break };
        let Some(size) = r.size() else { break };
        let unknown = size == u64::MAX;
        match id {
            // 會進去讀子元素的容器
            ID_SEGMENT | ID_INFO | ID_TRACKS | ID_CLUSTER | ID_BLOCK_GROUP | ID_CONTENT_ENCODINGS | ID_CONTENT_ENCODING => {
                if id == ID_CLUSTER {
                    in_track = false;
                    if target.is_none() {
                        // 到影音資料了還沒找到軌道：放棄
                        target = tracks.iter().find(|t| t.num == track_num).cloned();
                        match &target {
                            Some(t) if is_text(&t.codec) => {}
                            _ => return None,
                        }
                    }
                }
                if id == ID_TRACKS {
                    in_track = false;
                }
            }
            ID_TRACK_ENTRY => {
                tracks.push(Track::default());
                in_track = true;
                in_comp = false;
            }
            ID_CONTENT_COMPRESSION if in_track => {
                in_comp = true;
                if let Some(t) = tracks.last_mut() {
                    t.comp = Some(0);
                }
            }
            ID_COMP_ALGO if in_comp => {
                let v = r.uint(size)?;
                if let Some(t) = tracks.last_mut() {
                    t.comp = Some(v);
                }
            }
            ID_COMP_SETTINGS if in_comp => {
                let v = r.bytes(size.min(4096) as usize)?;
                if let Some(t) = tracks.last_mut() {
                    t.comp_settings = v;
                }
            }
            ID_TIMECODE_SCALE => scale = r.uint(size)?.max(1),
            ID_TRACK_NUMBER if in_track => {
                let v = r.uint(size)?;
                if let Some(t) = tracks.last_mut() {
                    t.num = v;
                }
            }
            ID_CODEC_ID if in_track => {
                let v = r.bytes(size.min(256) as usize)?;
                if let Some(t) = tracks.last_mut() {
                    t.codec = String::from_utf8_lossy(&v).trim_end_matches('\0').to_string();
                }
            }
            ID_CLUSTER_TIMECODE => cluster_tc = r.uint(size)?,
            ID_SIMPLE_BLOCK | ID_BLOCK => {
                if unknown || size < 4 {
                    break;
                }
                // 先只讀軌道編號，不是要的就跳過
                let head = r.bytes(size.min(8) as usize)?;
                let (tn, n) = vint(&head)?;
                let t = match &target {
                    Some(t) if t.num == tn => t.clone(),
                    _ => {
                        r.skip(size - head.len() as u64)?;
                        continue;
                    }
                };
                if head.len() < n + 3 {
                    r.skip(size - head.len() as u64)?;
                    continue;
                }
                let rel = i16::from_be_bytes([head[n], head[n + 1]]) as i64;
                let flags = head[n + 2];
                let mut data = head[n + 3..].to_vec();
                data.extend(r.bytes((size - head.len() as u64) as usize)?);
                if flags & 0x06 != 0 {
                    // 有 lacing 的字幕很少見，略過
                    continue;
                }
                let data = match t.comp {
                    Some(0) => match miniz_oxide::inflate::decompress_to_vec_zlib(&data) {
                        Ok(d) => d,
                        Err(_) => continue,
                    },
                    Some(3) => {
                        let mut d = t.comp_settings.clone();
                        d.extend_from_slice(&data);
                        d
                    }
                    _ => data,
                };
                let tc = (cluster_tc as i64 + rel).max(0) as f64 * scale as f64 / 1e9;
                let text = block_text(&t.codec, &data);
                if !text.trim().is_empty() {
                    rows.push((tc, text.trim().to_string()));
                }
            }
            _ => {
                if unknown {
                    break;
                }
                r.skip(size)?;
            }
        }
    }
    target?;
    rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    Some(rows)
}
