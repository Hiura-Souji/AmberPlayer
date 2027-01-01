//! 字型索引：讀 TTF／OTF／TTC 的 name 表（各語言的字型名稱）與 cmap 表（支援哪些字）。
//! 只讀需要的表格，不載入整個檔案，掃描上千個字型也很快。
//! 索引存在 portable_config\fontindex.txt，下次啟動只處理有變動的檔案。

use crate::util::config_dir;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct Face {
    pub path: PathBuf,
    /// TTC 裡的第幾個字型
    pub index: u32,
    /// 字型名稱（家族名、完整名稱、PostScript 名稱，各語言）
    pub names: Vec<String>,
    /// 是否為系統字型資料夾（已安裝）
    pub system: bool,
}

const FONT_EXTS: &[&str] = &["ttf", "otf", "ttc", "otc"];

fn rd(f: &mut File, off: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(off)).ok()?;
    let mut b = vec![0u8; len];
    f.read_exact(&mut b).ok()?;
    Some(b)
}

fn u16be(b: &[u8], i: usize) -> u16 {
    u16::from_be_bytes([b[i], b[i + 1]])
}
fn u32be(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// 檔案裡每個字型的起始位置
fn face_offsets(f: &mut File) -> Vec<u64> {
    let Some(h) = rd(f, 0, 12) else { return Vec::new() };
    if &h[0..4] == b"ttcf" {
        let n = u32be(&h, 8).min(256) as usize;
        let Some(t) = rd(f, 12, n * 4) else { return Vec::new() };
        (0..n).map(|i| u32be(&t, i * 4) as u64).collect()
    } else {
        vec![0]
    }
}

/// 表格位置：（offset, length）
fn find_table(f: &mut File, base: u64, tag: &[u8; 4]) -> Option<(u64, u32)> {
    let h = rd(f, base, 12)?;
    let n = u16be(&h, 4).min(512) as usize;
    let dir = rd(f, base + 12, n * 16)?;
    (0..n).find_map(|i| {
        let e = &dir[i * 16..i * 16 + 16];
        (&e[0..4] == tag).then(|| (u32be(e, 8) as u64, u32be(e, 12)))
    })
}

fn decode_name(platform: u16, data: &[u8]) -> Option<String> {
    match platform {
        // Unicode／Windows：UTF-16BE
        0 | 3 => {
            let u: Vec<u16> = data.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            String::from_utf16(&u).ok()
        }
        // Mac Roman：只收 ASCII
        1 => data.iter().all(|b| b.is_ascii()).then(|| String::from_utf8_lossy(data).to_string()),
        _ => None,
    }
}

/// name 表的所有記錄：（平台, 語言, nameID, 文字）
pub fn read_name_records(path: &Path, face: u32) -> Vec<(u16, u16, u16, String)> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    let Some(base) = face_offsets(&mut f).get(face as usize).copied() else { return Vec::new() };
    let Some((off, len)) = find_table(&mut f, base, b"name") else { return Vec::new() };
    let Some(t) = rd(&mut f, off, len.min(1 << 20) as usize) else { return Vec::new() };
    if t.len() < 6 {
        return Vec::new();
    }
    let count = u16be(&t, 2) as usize;
    let str_off = u16be(&t, 4) as usize;
    let mut out = Vec::new();
    for i in 0..count {
        let r = 6 + i * 12;
        if r + 12 > t.len() {
            break;
        }
        let (pid, lang, nid, l, o) = (u16be(&t, r), u16be(&t, r + 4), u16be(&t, r + 6), u16be(&t, r + 8) as usize, u16be(&t, r + 10) as usize);
        let s = str_off + o;
        if s + l <= t.len() {
            if let Some(n) = decode_name(pid, &t[s..s + l]) {
                out.push((pid, lang, nid, n.trim().to_string()));
            }
        }
    }
    out
}

/// 檔案裡有幾個字型（TTC 會有多個）
pub fn face_count(path: &Path) -> usize {
    File::open(path).map(|mut f| face_offsets(&mut f).len()).unwrap_or(0)
}

fn read_names(f: &mut File, base: u64) -> Vec<String> {
    let Some((off, len)) = find_table(f, base, b"name") else { return Vec::new() };
    let Some(t) = rd(f, off, len.min(1 << 20) as usize) else { return Vec::new() };
    if t.len() < 6 {
        return Vec::new();
    }
    let count = u16be(&t, 2) as usize;
    let str_off = u16be(&t, 4) as usize;
    let mut out: Vec<String> = Vec::new();
    for i in 0..count {
        let r = 6 + i * 12;
        if r + 12 > t.len() {
            break;
        }
        let (pid, nid, l, o) = (u16be(&t, r), u16be(&t, r + 6), u16be(&t, r + 8) as usize, u16be(&t, r + 10) as usize);
        // 1＝家族名 4＝完整名稱 6＝PostScript 名稱 16＝排版家族名
        if !matches!(nid, 1 | 4 | 6 | 16) {
            continue;
        }
        let s = str_off + o;
        if s + l > t.len() {
            continue;
        }
        if let Some(n) = decode_name(pid, &t[s..s + l]) {
            let n = n.trim().to_string();
            if !n.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&n)) {
                out.push(n);
            }
        }
    }
    out
}

/// 索引裡有沒有這個字型檔（有的話，它裡面的字型名稱用 lookup 就查得到，不用再開檔讀）
pub fn knows_file(path: &Path) -> bool {
    let want = path.to_string_lossy().to_lowercase();
    idx().lock().unwrap_or_else(|e| e.into_inner()).iter().any(|f| f.path.to_string_lossy().to_lowercase() == want)
}

/// 這個字型檔裡所有字型的名稱（直接讀檔，不經過索引）
pub fn names_in_file(path: &Path) -> Vec<String> {
    scan_file(path, false).into_iter().flat_map(|f| f.names).collect()
}

fn scan_file(path: &Path, system: bool) -> Vec<Face> {
    let Ok(mut f) = File::open(path) else { return Vec::new() };
    face_offsets(&mut f)
        .into_iter()
        .enumerate()
        .filter_map(|(i, base)| {
            let names = read_names(&mut f, base);
            (!names.is_empty()).then(|| Face { path: path.to_path_buf(), index: i as u32, names, system })
        })
        .collect()
}

// ───────────── cmap（缺字檢查） ─────────────

/// 字型支援的字元（只解析 format 4 與 12）
pub fn charset(face: &Face) -> Option<Vec<(u32, u32)>> {
    let mut f = File::open(&face.path).ok()?;
    let base = *face_offsets(&mut f).get(face.index as usize)?;
    let (off, len) = find_table(&mut f, base, b"cmap")?;
    let t = rd(&mut f, off, len.min(8 << 20) as usize)?;
    let n = u16be(&t, 2) as usize;
    // 優先：Windows 完整 Unicode（3,10）→ Unicode（0,4／0,6）→ Windows BMP（3,1）→ 其他 Unicode
    let mut best: Option<(u32, usize)> = None;
    for i in 0..n {
        let r = 4 + i * 8;
        if r + 8 > t.len() {
            break;
        }
        let (pid, eid, so) = (u16be(&t, r), u16be(&t, r + 2), u32be(&t, r + 4) as usize);
        let rank = match (pid, eid) {
            (3, 10) => 5,
            (0, 4) | (0, 6) => 4,
            (3, 1) => 3,
            (0, _) => 2,
            _ => 0,
        };
        if rank > 0 && best.is_none_or(|(br, _)| rank > br) && so + 4 <= t.len() {
            best = Some((rank, so));
        }
    }
    let (_, so) = best?;
    let fmt = u16be(&t, so);
    let mut ranges = Vec::new();
    match fmt {
        4 => {
            let segx2 = u16be(&t, so + 6) as usize;
            let ends = so + 14;
            let starts = ends + segx2 + 2;
            let deltas = starts + segx2;
            let roffs = deltas + segx2;
            for s in 0..segx2 / 2 {
                if roffs + s * 2 + 2 > t.len() {
                    break;
                }
                let (st, en) = (u16be(&t, starts + s * 2) as u32, u16be(&t, ends + s * 2) as u32);
                if st == 0xFFFF {
                    continue;
                }
                let ro = u16be(&t, roffs + s * 2) as usize;
                if ro == 0 {
                    ranges.push((st, en));
                } else {
                    // 逐字檢查 glyph 是否為 0
                    let delta = u16be(&t, deltas + s * 2);
                    for c in st..=en {
                        let gi = roffs + s * 2 + ro + (c - st) as usize * 2;
                        if gi + 2 <= t.len() && u16be(&t, gi).wrapping_add(delta) != 0 && u16be(&t, gi) != 0 {
                            ranges.push((c, c));
                        }
                    }
                }
            }
        }
        12 => {
            let groups = u32be(&t, so + 12) as usize;
            for g in 0..groups {
                let r = so + 16 + g * 12;
                if r + 12 > t.len() {
                    break;
                }
                ranges.push((u32be(&t, r), u32be(&t, r + 4)));
            }
        }
        _ => return None,
    }
    Some(ranges)
}

pub fn covers(ranges: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    ranges.iter().any(|(a, b)| *a <= c && c <= *b)
}

// ───────────── 索引 ─────────────

static INDEX: OnceLock<Mutex<Vec<Face>>> = OnceLock::new();

fn idx() -> &'static Mutex<Vec<Face>> {
    INDEX.get_or_init(|| Mutex::new(Vec::new()))
}

fn index_path() -> PathBuf {
    config_dir().join("fontindex.txt")
}

pub fn system_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(PathBuf::from(w).join("Fonts"));
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(PathBuf::from(l).join("Microsoft").join("Windows").join("Fonts"));
    }
    v
}

/// 字型包資料夾：設定裡的（; 分隔）＋ mpv 的 sub-fonts-dir
pub fn pack_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = crate::appcfg::get().font_dirs.split(';').map(|s| PathBuf::from(s.trim())).filter(|p| p.is_dir()).collect();
    let fd = crate::appcfg::mpv_config_dir().join("fonts");
    if fd.is_dir() {
        v.push(fd);
    }
    v
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth < 8 {
                walk(&p, out, depth + 1);
            }
        } else if p.extension().is_some_and(|x| FONT_EXTS.contains(&x.to_string_lossy().to_ascii_lowercase().as_str())) {
            out.push(p);
        }
    }
}

fn stamp(p: &Path) -> (u64, u64) {
    std::fs::metadata(p)
        .map(|m| (m.len(), m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)))
        .unwrap_or((0, 0))
}

/// 建立／更新索引（背景執行緒呼叫），回傳字型數
pub fn rebuild() -> usize {
    // 舊索引：路徑 → (size, mtime, faces)
    let mut old: HashMap<String, (u64, u64, Vec<Face>)> = HashMap::new();
    for line in std::fs::read_to_string(index_path()).unwrap_or_default().lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() < 6 {
            continue;
        }
        let e = old.entry(p[0].to_string()).or_insert((p[1].parse().unwrap_or(0), p[2].parse().unwrap_or(0), Vec::new()));
        e.2.push(Face { path: PathBuf::from(p[0]), index: p[3].parse().unwrap_or(0), system: p[4] == "1", names: p[5].split('|').map(|s| s.to_string()).collect() });
    }
    let mut files: Vec<(PathBuf, bool)> = Vec::new();
    for d in system_dirs() {
        let mut v = Vec::new();
        walk(&d, &mut v, 7);
        files.extend(v.into_iter().map(|p| (p, true)));
    }
    for d in pack_dirs() {
        let mut v = Vec::new();
        walk(&d, &mut v, 0);
        files.extend(v.into_iter().map(|p| (p, false)));
    }
    let mut faces = Vec::new();
    let mut text = String::new();
    for (p, sys) in files {
        let key = p.to_string_lossy().to_string();
        let (size, mt) = stamp(&p);
        let fs = match old.remove(&key) {
            Some((s, m, f)) if s == size && m == mt => f.into_iter().map(|mut x| {
                x.system = sys;
                x
            }).collect(),
            _ => scan_file(&p, sys),
        };
        for f in &fs {
            text.push_str(&format!("{key}\t{size}\t{mt}\t{}\t{}\t{}\n", f.index, if sys { 1 } else { 0 }, f.names.join("|").replace(['\t', '\n'], " ")));
        }
        faces.extend(fs);
    }
    let _ = std::fs::write(index_path(), text);
    let n = faces.len();
    *idx().lock().unwrap_or_else(|e| e.into_inner()) = faces;
    n
}

/// 程式啟動：先讀上次的索引（馬上可用），再在背景更新
pub fn init() {
    let mut faces = Vec::new();
    for line in std::fs::read_to_string(index_path()).unwrap_or_default().lines() {
        let p: Vec<&str> = line.split('\t').collect();
        if p.len() >= 6 {
            faces.push(Face { path: PathBuf::from(p[0]), index: p[3].parse().unwrap_or(0), system: p[4] == "1", names: p[5].split('|').map(|s| s.to_string()).collect() });
        }
    }
    if !faces.is_empty() {
        *idx().lock().unwrap_or_else(|e| e.into_inner()) = faces;
    }
    std::thread::spawn(|| {
        rebuild();
    });
}

pub fn count() -> usize {
    idx().lock().map(|g| g.len()).unwrap_or(0)
}

/// 依字型名稱找字型（不分大小寫，忽略直排的 @）
pub fn lookup(name: &str) -> Vec<Face> {
    let n = name.trim().trim_start_matches('@').to_lowercase();
    let g = idx().lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<Face> = g.iter().filter(|f| f.names.iter().any(|x| x.to_lowercase() == n)).cloned().collect();
    // 系統字型優先
    v.sort_by_key(|f| !f.system);
    v
}
