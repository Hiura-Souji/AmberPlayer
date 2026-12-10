//! AI 消人聲（卡拉 OK）：UVR MDX-Net 模型（ONNX），移植自 DC 機器人的 separate 模組。
//! 1. 執行環境：onnxruntime.dll（DirectML 版，有顯示卡就用顯示卡，沒有退回 CPU）＋ DirectML.dll，
//!    從 NuGet 套件裡只抓需要的那個檔（HTTP Range），不用下載整個 200 MB 的套件。
//! 2. 用另一個 libmpv 把目前影片的聲音轉成 44.1 kHz 立體聲 WAV。
//! 3. 一段一段讀檔：STFT（center、reflect、週期 Hann 窗）→ 模型 → iSTFT，伴奏與人聲各寫一個 WAV，
//!    記憶體用量固定，很長的影片也能處理。
//! 4. 完成後用 audio-add 加入「AI 伴奏」「AI 人聲」兩個音軌並切到伴奏；處理中先用濾鏡應急。
//!    結果有快取，同一個檔案下次直接用。
//!
//! 受保護的串流（動畫瘋等）不處理（等同把聲音另存下來）。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use crate::mpv::{Event, Mpv};
use crate::util::*;
use rustfft::num_complex::Complex32;
use rustfft::FftPlanner;
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

const RATE: u32 = 44100;
const HOP: usize = 1024;

/// 模型設定（取自 UVR 的 model_data）
pub struct Spec {
    pub key: &'static str,
    pub file: &'static str,
    pub n_fft: usize,
    pub dim_f: usize,
    pub dim_t: usize,
    pub compensate: f32,
    pub size_mb: u64,
}

pub const MODELS: &[Spec] = &[
    Spec { key: "hq3", file: "UVR-MDX-NET-Inst_HQ_3.onnx", n_fft: 6144, dim_f: 3072, dim_t: 256, compensate: 1.022, size_mb: 64 },
    Spec { key: "kara2", file: "UVR_MDXNET_KARA_2.onnx", n_fft: 5120, dim_f: 2048, dim_t: 256, compensate: 1.065, size_mb: 51 },
];

const MODEL_URLS: &[&str] = &[
    "https://huggingface.co/seanghay/uvr_models/resolve/main/",
    "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/",
];
const ORT_PKG: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime.directml/1.22.0/microsoft.ml.onnxruntime.directml.1.22.0.nupkg";
const ORT_ENTRY: &str = "runtimes/win-x64/native/onnxruntime.dll";
const DML_PKG: &str = "https://api.nuget.org/v3-flatcontainer/microsoft.ai.directml/1.15.4/microsoft.ai.directml.1.15.4.nupkg";
const DML_ENTRY: &str = "bin/x64-win/DirectML.dll";
pub(crate) const VCREDIST_URL: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";

/// 記錄到 ai\\ai.log（處理時間、錯誤）
fn log(line: &str) {
    let _ = std::fs::create_dir_all(ai_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(ai_dir().join("ai.log")) {
        let _ = writeln!(f, "{line}");
    }
}

fn osd(s: &str, ms: u32) {
    mpv().cmd(&["show-text", s, &ms.to_string()]);
}

pub fn ai_dir() -> PathBuf {
    exe_dir().join("ai")
}

fn cache_dir() -> PathBuf {
    ai_dir().join("cache")
}

pub fn model() -> &'static Spec {
    let k = appcfg::ext("ai_model", "hq3");
    MODELS.iter().find(|m| m.key == k).unwrap_or(&MODELS[0])
}

pub fn set_model(i: usize) {
    if let Some(m) = MODELS.get(i) {
        appcfg::set_ext("ai_model", m.key);
        // 換模型：放掉已載入的工作階段
        if let Ok(mut g) = SESSION.lock() {
            *g = None;
        }
    }
}

/// 只用 CPU（不用顯示卡）
pub fn cpu_only() -> bool {
    appcfg::ext_on("ai_cpu", false)
}

pub fn toggle_cpu_only() {
    appcfg::set_ext("ai_cpu", if cpu_only() { "no" } else { "yes" });
    if let Ok(mut g) = SESSION.lock() {
        *g = None;
    }
}

pub fn enabled() -> bool {
    appcfg::ext_on("ai_karaoke", false)
}

// ───────────── onnxruntime C API（動態載入） ─────────────

type St = *mut c_void;

struct Ort {
    _lib: libloading::Library,
    api: *const usize,
    env: *mut c_void,
}
unsafe impl Send for Ort {}
unsafe impl Sync for Ort {}

/// OrtApi 函式表的位置（onnxruntime_c_api.h 的宣告順序，舊版本相容）
mod ix {
    pub const GET_ERROR_MESSAGE: usize = 2;
    pub const CREATE_ENV: usize = 3;
    pub const CREATE_SESSION: usize = 7;
    pub const RUN: usize = 9;
    pub const CREATE_SESSION_OPTIONS: usize = 10;
    pub const SET_EXECUTION_MODE: usize = 13;
    pub const DISABLE_MEM_PATTERN: usize = 17;
    pub const SET_OPT_LEVEL: usize = 23;
    pub const SET_INTRA_THREADS: usize = 24;
    pub const GET_INPUT_NAME: usize = 36;
    pub const GET_OUTPUT_NAME: usize = 37;
    pub const CREATE_TENSOR_WITH_DATA: usize = 49;
    pub const GET_TENSOR_DATA: usize = 51;
    pub const CREATE_CPU_MEMORY_INFO: usize = 69;
    pub const ALLOCATOR_FREE: usize = 76;
    pub const GET_DEFAULT_ALLOCATOR: usize = 78;
    pub const RELEASE_STATUS: usize = 93;
    pub const RELEASE_MEMORY_INFO: usize = 94;
    pub const RELEASE_SESSION: usize = 95;
    pub const RELEASE_VALUE: usize = 96;
    pub const RELEASE_SESSION_OPTIONS: usize = 100;
    pub const GET_EP_API: usize = 195;
}

impl Ort {
    unsafe fn f<T: Copy>(&self, i: usize) -> T {
        std::mem::transmute_copy(&*self.api.add(i))
    }

    unsafe fn check(&self, st: St) -> Result<(), String> {
        if st.is_null() {
            return Ok(());
        }
        let msg: extern "system" fn(St) -> *const c_char = self.f(ix::GET_ERROR_MESSAGE);
        let s = CStr::from_ptr(msg(st)).to_string_lossy().into_owned();
        let rel: extern "system" fn(St) = self.f(ix::RELEASE_STATUS);
        rel(st);
        Err(s)
    }

    fn load(dir: &Path) -> Result<Ort, String> {
        let dll = dir.join("onnxruntime.dll");
        unsafe {
            // LOAD_WITH_ALTERED_SEARCH_PATH：相依的 DirectML.dll 從同一個資料夾找
            let lib = libloading::os::windows::Library::load_with_flags(&dll, 0x0000_0008).map_err(|e| {
                let s = e.to_string();
                if s.contains("126") {
                    tr("ai.need_vcredist")
                } else {
                    format!("onnxruntime.dll：{s}")
                }
            })?;
            let lib: libloading::Library = lib.into();
            type GetBase = extern "system" fn() -> *const usize;
            let base: libloading::Symbol<GetBase> = lib.get(b"OrtGetApiBase\0").map_err(|e| e.to_string())?;
            let base = base();
            if base.is_null() {
                return Err("OrtGetApiBase".into());
            }
            let get_api: extern "system" fn(u32) -> *const usize = std::mem::transmute_copy(&*base);
            let mut api = null();
            for v in (16..=22).rev() {
                api = get_api(v);
                if !api.is_null() {
                    break;
                }
            }
            if api.is_null() {
                return Err(tr("ai.ort_old"));
            }
            let mut o = Ort { _lib: lib, api, env: null_mut() };
            let create_env: extern "system" fn(i32, *const c_char, *mut *mut c_void) -> St = o.f(ix::CREATE_ENV);
            let mut env = null_mut();
            o.check(create_env(3, c"amber".as_ptr(), &mut env))?;
            o.env = env;
            Ok(o)
        }
    }
}

struct Session {
    ort: &'static Ort,
    sess: *mut c_void,
    input: CString,
    output: CString,
    gpu: bool,
    model: &'static str,
}
unsafe impl Send for Session {}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let rel: extern "system" fn(*mut c_void) = self.ort.f(ix::RELEASE_SESSION);
            rel(self.sess);
        }
    }
}

static ORT: std::sync::OnceLock<Result<Ort, String>> = std::sync::OnceLock::new();
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn ort() -> Result<&'static Ort, String> {
    match ORT.get_or_init(|| Ort::load(&ai_dir())) {
        Ok(o) => Ok(o),
        Err(e) => Err(e.clone()),
    }
}

fn new_session(o: &'static Ort, model_path: &Path, spec: &'static Spec, use_gpu: bool) -> Result<Session, String> {
    unsafe {
        let mut opts = null_mut();
        let cso: extern "system" fn(*mut *mut c_void) -> St = o.f(ix::CREATE_SESSION_OPTIONS);
        o.check(cso(&mut opts))?;
        let rel_opts: extern "system" fn(*mut c_void) = o.f(ix::RELEASE_SESSION_OPTIONS);
        let r = (|| {
            let lvl: extern "system" fn(*mut c_void, i32) -> St = o.f(ix::SET_OPT_LEVEL);
            o.check(lvl(opts, 99))?;
            // 留兩個核心給播放
            let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
            let threads = n.saturating_sub(2).max(1) as i32;
            let th: extern "system" fn(*mut c_void, i32) -> St = o.f(ix::SET_INTRA_THREADS);
            o.check(th(opts, threads))?;
            let mut gpu = false;
            if use_gpu {
                // DirectML 規定：關閉記憶體樣式、循序執行
                let dmp: extern "system" fn(*mut c_void) -> St = o.f(ix::DISABLE_MEM_PATTERN);
                let mode: extern "system" fn(*mut c_void, i32) -> St = o.f(ix::SET_EXECUTION_MODE);
                let get_ep: extern "system" fn(*const c_char, u32, *mut *const usize) -> St = o.f(ix::GET_EP_API);
                let mut dml: *const usize = null();
                if o.check(dmp(opts)).is_ok() && o.check(mode(opts, 0)).is_ok() && o.check(get_ep(c"DML".as_ptr(), 16, &mut dml)).is_ok() && !dml.is_null() {
                    let append: extern "system" fn(*mut c_void, i32) -> St = std::mem::transmute_copy(&*dml);
                    gpu = o.check(append(opts, 0)).is_ok();
                }
            }
            let cs: extern "system" fn(*mut c_void, *const u16, *mut c_void, *mut *mut c_void) -> St = o.f(ix::CREATE_SESSION);
            let mut sess = null_mut();
            let wp = w(&model_path.to_string_lossy());
            o.check(cs(o.env, wp.as_ptr(), opts, &mut sess))?;
            let mut alloc = null_mut();
            let ga: extern "system" fn(*mut *mut c_void) -> St = o.f(ix::GET_DEFAULT_ALLOCATOR);
            o.check(ga(&mut alloc))?;
            let free: extern "system" fn(*mut c_void, *mut c_void) -> St = o.f(ix::ALLOCATOR_FREE);
            let name = |idx: usize| -> Result<CString, String> {
                let f: extern "system" fn(*mut c_void, usize, *mut c_void, *mut *mut c_char) -> St = o.f(idx);
                let mut p = null_mut();
                o.check(f(sess, 0, alloc, &mut p))?;
                let s = CStr::from_ptr(p).to_owned();
                let _ = free(alloc, p as _);
                Ok(s)
            };
            let input = name(ix::GET_INPUT_NAME)?;
            let output = name(ix::GET_OUTPUT_NAME)?;
            Ok(Session { ort: o, sess, input, output, gpu, model: spec.key })
        })();
        rel_opts(opts);
        r
    }
}

impl Session {
    /// 輸入 [1, 4, dim_f, dim_t]，回傳同形狀的輸出
    fn run(&self, input: &mut [f32], dim_f: usize, dim_t: usize, out: &mut [f32]) -> Result<(), String> {
        let o = self.ort;
        unsafe {
            let cmi: extern "system" fn(i32, i32, *mut *mut c_void) -> St = o.f(ix::CREATE_CPU_MEMORY_INFO);
            let mut info = null_mut();
            o.check(cmi(1, 0, &mut info))?;
            let rel_info: extern "system" fn(*mut c_void) = o.f(ix::RELEASE_MEMORY_INFO);
            let rel_val: extern "system" fn(*mut c_void) = o.f(ix::RELEASE_VALUE);
            let shape: [i64; 4] = [1, 4, dim_f as i64, dim_t as i64];
            let ct: extern "system" fn(*mut c_void, *mut c_void, usize, *const i64, usize, i32, *mut *mut c_void) -> St = o.f(ix::CREATE_TENSOR_WITH_DATA);
            let mut val = null_mut();
            let r = o.check(ct(info, input.as_mut_ptr() as _, input.len() * 4, shape.as_ptr(), 4, 1, &mut val));
            rel_info(info);
            r?;
            let run: extern "system" fn(*mut c_void, *const c_void, *const *const c_char, *const *const c_void, usize, *const *const c_char, usize, *mut *mut c_void) -> St = o.f(ix::RUN);
            let in_names = [self.input.as_ptr()];
            let out_names = [self.output.as_ptr()];
            let ins = [val as *const c_void];
            let mut outv: *mut c_void = null_mut();
            let r = o.check(run(self.sess, null(), in_names.as_ptr(), ins.as_ptr(), 1, out_names.as_ptr(), 1, &mut outv));
            rel_val(val);
            r?;
            let gd: extern "system" fn(*mut c_void, *mut *mut c_void) -> St = o.f(ix::GET_TENSOR_DATA);
            let mut p = null_mut();
            let r = o.check(gd(outv, &mut p));
            if r.is_ok() {
                std::ptr::copy_nonoverlapping(p as *const f32, out.as_mut_ptr(), out.len());
            }
            rel_val(outv);
            r
        }
    }
}

// ───────────── 下載（NuGet 套件只抓單一檔案） ─────────────

fn le16(b: &[u8], i: usize) -> usize {
    u16::from_le_bytes([b[i], b[i + 1]]) as usize
}
fn le32(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize
}

fn range(url: &str, a: usize, b: usize, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    crate::http::download_progress(url, &[format!("Range: bytes={a}-{b}")], progress)
}

/// 用 HTTP Range 從遠端 zip 取出一個檔案
pub(crate) fn zip_fetch(url: &str, entry: &str, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    // 先抓最後 64 KB 找 EOCD（中央目錄的位置）
    let tail = crate::http::download_progress(url, &["Range: bytes=-65536".to_string()], &|_, _| {})?;
    let eocd = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x05, 0x06]).ok_or("zip: no EOCD")?;
    let cd_size = le32(&tail, eocd + 12);
    let cd_off = le32(&tail, eocd + 16);
    // 檔案總長＝中央目錄結尾＋EOCD（含註解）；中央目錄可能已在抓到的尾巴裡
    let file_len = cd_off + cd_size + (tail.len() - eocd);
    let tail_off = file_len.saturating_sub(tail.len());
    let cd: Vec<u8> = if cd_off >= tail_off {
        tail[cd_off - tail_off..cd_off - tail_off + cd_size].to_vec()
    } else {
        range(url, cd_off, cd_off + cd_size - 1, &|_, _| {})?
    };
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x01, 0x02] {
        let method = le16(&cd, i + 10);
        let csize = le32(&cd, i + 20);
        let usize_ = le32(&cd, i + 24);
        let nlen = le16(&cd, i + 28);
        let elen = le16(&cd, i + 30);
        let clen = le16(&cd, i + 32);
        let loff = le32(&cd, i + 42);
        let name = String::from_utf8_lossy(&cd[i + 46..i + 46 + nlen]);
        if name.eq_ignore_ascii_case(entry) {
            let head = range(url, loff, loff + 29, &|_, _| {})?;
            if head.len() < 30 || head[0..4] != [0x50, std::hint::black_box(0x4bu8), 0x03, 0x04] {
                return Err("zip: bad local header".into());
            }
            let start = loff + 30 + le16(&head, 26) + le16(&head, 28);
            let data = range(url, start, start + csize - 1, progress)?;
            if data.len() != csize {
                return Err(format!("zip: {} / {csize}", data.len()));
            }
            let out = match method {
                0 => data,
                8 => miniz_oxide::inflate::decompress_to_vec(&data).map_err(|e| format!("inflate: {e:?}"))?,
                m => return Err(format!("zip method {m}")),
            };
            if out.len() != usize_ {
                return Err("zip: size mismatch".into());
            }
            return Ok(out);
        }
        i += 46 + nlen + elen + clen;
    }
    Err(format!("zip: {entry} not found"))
}

/// 從已下載到記憶體的 zip 取出一個檔案
pub(crate) fn zip_extract(zip: &[u8], entry: &str) -> Result<Vec<u8>, String> {
    let eocd = (0..zip.len().saturating_sub(21)).rev().take(70_000).find(|&i| zip[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x05, 0x06]).ok_or("zip: no EOCD")?;
    let cd_size = le32(zip, eocd + 12);
    let cd_off = le32(zip, eocd + 16);
    let cd = zip.get(cd_off..cd_off + cd_size).ok_or("zip: bad central directory")?;
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x01, 0x02] {
        let method = le16(cd, i + 10);
        let csize = le32(cd, i + 20);
        let usize_ = le32(cd, i + 24);
        let nlen = le16(cd, i + 28);
        let elen = le16(cd, i + 30);
        let clen = le16(cd, i + 32);
        let loff = le32(cd, i + 42);
        let name = String::from_utf8_lossy(&cd[i + 46..i + 46 + nlen]);
        if name.eq_ignore_ascii_case(entry) {
            let head = zip.get(loff..loff + 30).ok_or("zip: bad local header")?;
            if head[0..4] != [0x50, std::hint::black_box(0x4bu8), 0x03, 0x04] {
                return Err("zip: bad local header".into());
            }
            let start = loff + 30 + le16(head, 26) + le16(head, 28);
            let data = zip.get(start..start + csize).ok_or("zip: truncated")?;
            let out = match method {
                0 => data.to_vec(),
                8 => miniz_oxide::inflate::decompress_to_vec(data).map_err(|e| format!("inflate: {e:?}"))?,
                m => return Err(format!("zip method {m}")),
            };
            if out.len() != usize_ {
                return Err("zip: size mismatch".into());
            }
            return Ok(out);
        }
        i += 46 + nlen + elen + clen;
    }
    Err(format!("zip: {entry} not found"))
}

/// 從磁碟上的 zip 取出一個檔案（只讀需要的部分；幾百 MB 的壓縮檔不整個讀進記憶體）
pub(crate) fn zip_extract_file(zip: &std::path::Path, entry: &str) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let tail_len = len.min(70_000);
    let mut tail = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(len - tail_len)).map_err(|e| e.to_string())?;
    f.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let eocd = (0..tail.len().saturating_sub(21)).rev().find(|&i| tail[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x05, 0x06]).ok_or("zip: no EOCD")?;
    let cd_size = le32(&tail, eocd + 12);
    let cd_off = le32(&tail, eocd + 16);
    let mut cd = vec![0u8; cd_size];
    f.seek(SeekFrom::Start(cd_off as u64)).map_err(|e| e.to_string())?;
    f.read_exact(&mut cd).map_err(|e| e.to_string())?;
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, std::hint::black_box(0x4bu8), 0x01, 0x02] {
        let method = le16(&cd, i + 10);
        let csize = le32(&cd, i + 20);
        let usize_ = le32(&cd, i + 24);
        let nlen = le16(&cd, i + 28);
        let elen = le16(&cd, i + 30);
        let clen = le16(&cd, i + 32);
        let loff = le32(&cd, i + 42);
        let name = String::from_utf8_lossy(&cd[i + 46..i + 46 + nlen]);
        if name.eq_ignore_ascii_case(entry) {
            let mut head = [0u8; 30];
            f.seek(SeekFrom::Start(loff as u64)).map_err(|e| e.to_string())?;
            f.read_exact(&mut head).map_err(|e| e.to_string())?;
            if head[0..4] != [0x50, std::hint::black_box(0x4bu8), 0x03, 0x04] {
                return Err("zip: bad local header".into());
            }
            let start = loff + 30 + le16(&head, 26) + le16(&head, 28);
            let mut data = vec![0u8; csize];
            f.seek(SeekFrom::Start(start as u64)).map_err(|e| e.to_string())?;
            f.read_exact(&mut data).map_err(|e| e.to_string())?;
            let out = match method {
                0 => data,
                8 => miniz_oxide::inflate::decompress_to_vec(&data).map_err(|e| format!("inflate: {e:?}"))?,
                m => return Err(format!("zip method {m}")),
            };
            if out.len() != usize_ {
                return Err("zip: size mismatch".into());
            }
            return Ok(out);
        }
        i += 46 + nlen + elen + clen;
    }
    Err(format!("zip: {entry} not found"))
}

pub(crate) fn mb(v: u64) -> String {
    format!("{:.1}", v as f64 / 1048576.0)
}

fn ensure_runtime(key: &str) -> Result<(), String> {
    let dir = ai_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    for (name, pkg, entry, min) in [("onnxruntime.dll", ORT_PKG, ORT_ENTRY, 10_000_000u64), ("DirectML.dll", DML_PKG, DML_ENTRY, 10_000_000)] {
        let p = dir.join(name);
        if p.metadata().map(|m| m.len() >= min).unwrap_or(false) {
            continue;
        }
        let prog = |got: u64, total: u64| {
            set_status(key, Stage::Download, if total > 0 { got as f32 / total as f32 } else { 0.0 });
            if fg(key) {
                osd(&trf("ai.dl_runtime", &[name, &mb(got), &mb(total)]), 1500);
            }
        };
        if fg(key) {
            osd(&trf("ai.dl_runtime", &[name, "0", "?"]), 2000);
        }
        let data = zip_fetch(pkg, entry, &prog)?;
        let tmp = p.with_extension("part");
        std::fs::write(&tmp, &data).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn ensure_model(spec: &Spec, key: &str) -> Result<PathBuf, String> {
    let dir = ai_dir().join("models");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let p = dir.join(spec.file);
    let min = spec.size_mb * 1024 * 1024 * 9 / 10;
    if p.metadata().map(|m| m.len() >= min).unwrap_or(false) {
        return Ok(p);
    }
    let mut last = String::new();
    for base in MODEL_URLS {
        let prog = |got: u64, total: u64| {
            let total = if total > 0 { total } else { spec.size_mb * 1048576 };
            set_status(key, Stage::Download, got as f32 / total as f32);
            if fg(key) {
                osd(&trf("ai.dl_model", &[&mb(got), &mb(if total > 0 { total } else { spec.size_mb * 1048576 })]), 1500);
            }
        };
        match crate::http::download_progress(&format!("{base}{}", spec.file), &[], &prog) {
            Ok(d) if d.len() as u64 >= min => {
                let tmp = p.with_extension("part");
                std::fs::write(&tmp, &d).map_err(|e| e.to_string())?;
                std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
                return Ok(p);
            }
            Ok(d) => last = format!("{} MB", mb(d.len() as u64)),
            Err(e) => last = e,
        }
    }
    Err(trf("ai.dl_fail", &[&last]))
}

// ───────────── 解碼／WAV ─────────────

/// 用另一個 libmpv 把聲音轉成 44.1 kHz 立體聲 16 位元 WAV
fn decode(src: &Src, out: &Path, key: &str) -> Result<(), String> {
    let m = Mpv::load()?;
    let _ = std::fs::remove_file(out);
    let o = out.to_string_lossy().to_string();
    let mut opts: Vec<(&str, String)> = vec![
        ("config", "no".into()),
        ("load-scripts", "no".into()),
        ("terminal", "no".into()),
        ("o", o),
        ("of", "wav".into()),
        ("oac", "pcm_s16le".into()),
        ("vid", "no".into()),
        ("sid", "no".into()),
        ("aid", src.aid.clone()),
        // 跟主播放器相同的音軌語言偏好，aid=auto 時會選到同一軌
        ("alang", mpv().get_str("alang").unwrap_or_default()),
        ("af", format!("lavfi=[aresample={RATE},aformat=sample_fmts=s16:channel_layouts=stereo]")),
    ];
    if src.url {
        match crate::update::ytdlp_path() {
            Some(p) => {
                opts.push(("ytdl", "yes".into()));
                opts.push(("script-opts", format!("ytdl_hook-ytdl_path={}", p.to_string_lossy())));
                opts.push(("ytdl-format", "bestaudio/best".into()));
            }
            None => opts.push(("ytdl", "no".into())),
        }
    } else {
        opts.push(("ytdl", "no".into()));
    }
    for (k, v) in &opts {
        m.set_option(k, v).map_err(|e| format!("{k}: {e}"))?;
    }
    m.initialize()?;
    m.command(&["loadfile", &src.path])?;
    let t0 = std::time::Instant::now();
    let mut last = std::time::Instant::now();
    let mut cancelled = false;
    loop {
        match m.wait_event(0.5) {
            Event::EndFile | Event::Shutdown => break,
            _ => {}
        }
        if !live(key) {
            cancelled = true;
            break;
        }
        if last.elapsed().as_millis() > 1500 && src.duration > 0.0 {
            last = std::time::Instant::now();
            let t = m.get_f64("time-pos").unwrap_or(0.0);
            set_status(key, Stage::Decode, (t / src.duration) as f32);
            if fg(key) {
                osd(&trf("ai.decoding", &[&format!("{:.0}", (t / src.duration * 100.0).clamp(0.0, 100.0))]), 4000);
            }
        }
        if t0.elapsed().as_secs() > 3 * 3600 {
            break;
        }
    }
    let h = m.take_handle();
    m.destroy_handle(h);
    if cancelled {
        let _ = std::fs::remove_file(out);
        return Err(String::new());
    }
    Ok(())
}

struct WavIn {
    f: std::fs::File,
    data: u64,
    /// 取樣數（每聲道）
    n: usize,
}

impl WavIn {
    fn open(p: &Path) -> Result<WavIn, String> {
        let mut f = std::fs::File::open(p).map_err(|e| format!("{}：{e}", p.display()))?;
        let mut head = vec![0u8; 4096];
        let got = f.read(&mut head).map_err(|e| e.to_string())?;
        head.truncate(got);
        let pos = head.windows(4).position(|w| w == b"data").ok_or("bad wav")?;
        let data = pos as u64 + 8;
        let len = f.metadata().map_err(|e| e.to_string())?.len().saturating_sub(data);
        Ok(WavIn { f, data, n: (len / 4) as usize })
    }

    /// 讀 [start, start+len) 的左右聲道；範圍外補 0
    fn read(&mut self, start: isize, l: &mut [f32], r: &mut [f32]) -> Result<(), String> {
        let len = l.len();
        l.fill(0.0);
        r.fill(0.0);
        let a = start.max(0) as usize;
        let b = ((start + len as isize).max(0) as usize).min(self.n);
        if b <= a {
            return Ok(());
        }
        let mut buf = vec![0u8; (b - a) * 4];
        self.f.seek(SeekFrom::Start(self.data + a as u64 * 4)).map_err(|e| e.to_string())?;
        self.f.read_exact(&mut buf).map_err(|e| e.to_string())?;
        let off = (a as isize - start) as usize;
        for (i, c) in buf.chunks_exact(4).enumerate() {
            l[off + i] = i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0;
            r[off + i] = i16::from_le_bytes([c[2], c[3]]) as f32 / 32768.0;
        }
        Ok(())
    }
}

struct WavOut {
    f: std::io::BufWriter<std::fs::File>,
    n: u64,
}

impl WavOut {
    fn create(p: &Path) -> Result<WavOut, String> {
        let f = std::fs::File::create(p).map_err(|e| format!("{}：{e}", p.display()))?;
        let mut w = WavOut { f: std::io::BufWriter::with_capacity(1 << 20, f), n: 0 };
        w.header()?;
        Ok(w)
    }

    fn header(&mut self) -> Result<(), String> {
        let bytes = (self.n * 4) as u32;
        let mut h = Vec::with_capacity(44);
        h.extend_from_slice(b"RIFF");
        h.extend_from_slice(&(36 + bytes).to_le_bytes());
        h.extend_from_slice(b"WAVEfmt ");
        h.extend_from_slice(&16u32.to_le_bytes());
        h.extend_from_slice(&1u16.to_le_bytes());
        h.extend_from_slice(&2u16.to_le_bytes());
        h.extend_from_slice(&RATE.to_le_bytes());
        h.extend_from_slice(&(RATE * 4).to_le_bytes());
        h.extend_from_slice(&4u16.to_le_bytes());
        h.extend_from_slice(&16u16.to_le_bytes());
        h.extend_from_slice(b"data");
        h.extend_from_slice(&bytes.to_le_bytes());
        self.f.write_all(&h).map_err(|e| e.to_string())
    }

    fn push(&mut self, l: &[f32], r: &[f32]) -> Result<(), String> {
        let mut buf = Vec::with_capacity(l.len() * 4);
        for i in 0..l.len() {
            buf.extend_from_slice(&((l[i] * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
            buf.extend_from_slice(&((r[i] * 32767.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
        }
        self.n += l.len() as u64;
        self.f.write_all(&buf).map_err(|e| e.to_string())
    }

    fn finish(mut self) -> Result<(), String> {
        self.f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
        self.header()?;
        self.f.flush().map_err(|e| e.to_string())
    }
}

// ───────────── 分離（與 DC 機器人 engine.js 相同的前後處理） ─────────────

/// 回報 (0..1)；回傳 false 表示取消
fn separate(sess: &Session, spec: &Spec, wav: &Path, inst_p: &Path, voc_p: &Path, progress: &dyn Fn(f32) -> bool) -> Result<(), String> {
    let (n_fft, dim_f, dim_t) = (spec.n_fft, spec.dim_f, spec.dim_t);
    let n_bins = n_fft / 2 + 1;
    let chunk = HOP * (dim_t - 1);
    let trim = n_fft / 2;
    let gen = chunk - 2 * trim;
    let mut src = WavIn::open(wav)?;
    let n = src.n;
    if n < RATE as usize {
        return Err(tr("ai.too_short"));
    }
    let steps = n.div_ceil(gen);

    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n_fft);
    let inv = planner.plan_fft_inverse(n_fft);
    let win: Vec<f32> = (0..n_fft).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n_fft as f64).cos()) as f32).collect();
    let padded = chunk + n_fft;
    let mut wsum = vec![0f32; padded];
    for t in 0..dim_t {
        for i in 0..n_fft {
            wsum[t * HOP + i] += win[i] * win[i];
        }
    }
    let plane = dim_f * dim_t;
    let mut input = vec![0f32; 4 * plane];
    let mut output = vec![0f32; 4 * plane];
    let mut buf = vec![Complex32::new(0.0, 0.0); n_fft];
    let mut frame = vec![0f32; padded];
    let mut ola = vec![0f32; padded];
    let (mut wl, mut wr) = (vec![0f32; chunk], vec![0f32; chunk]);
    let (mut il, mut ir) = (vec![0f32; gen], vec![0f32; gen]);
    let (mut vl, mut vr) = (vec![0f32; gen], vec![0f32; gen]);
    let mut out_i = WavOut::create(inst_p)?;
    let mut out_v = WavOut::create(voc_p)?;

    for s in 0..steps {
        let off = s * gen;
        // 這一段：原始訊號前後補 trim 個 0 之後的 [off, off+chunk)＝音訊的 [off-trim, off-trim+chunk)
        src.read(off as isize - trim as isize, &mut wl, &mut wr)?;
        for ch in 0..2 {
            let x = if ch == 0 { &wl } else { &wr };
            // center=True 的 reflect 補邊
            for (i, fr) in frame.iter_mut().enumerate() {
                let mut j = i as isize - trim as isize;
                if j < 0 {
                    j = -j;
                } else if j >= chunk as isize {
                    j = 2 * (chunk as isize - 1) - j;
                }
                *fr = x[j as usize];
            }
            let (br, bi) = (ch * 2 * plane, (ch * 2 + 1) * plane);
            for t in 0..dim_t {
                let st = t * HOP;
                for i in 0..n_fft {
                    buf[i] = Complex32::new(frame[st + i] * win[i], 0.0);
                }
                fwd.process(&mut buf);
                for f in 0..dim_f {
                    input[br + f * dim_t + t] = buf[f].re;
                    input[bi + f * dim_t + t] = buf[f].im;
                }
            }
        }
        sess.run(&mut input, dim_f, dim_t, &mut output)?;
        for ch in 0..2 {
            let (br, bi) = (ch * 2 * plane, (ch * 2 + 1) * plane);
            ola.fill(0.0);
            for t in 0..dim_t {
                for f in 0..n_bins {
                    let (re, im) = if f < dim_f { (output[br + f * dim_t + t], output[bi + f * dim_t + t]) } else { (0.0, 0.0) };
                    buf[f] = Complex32::new(re, if f == 0 || f == n_fft / 2 { 0.0 } else { im });
                    if f > 0 && f < n_fft - f {
                        buf[n_fft - f] = Complex32::new(re, -im);
                    }
                }
                inv.process(&mut buf);
                let st = t * HOP;
                let k = 1.0 / n_fft as f32;
                for i in 0..n_fft {
                    ola[st + i] += buf[i].re * k * win[i];
                }
            }
            let (dst, mix, voc) = if ch == 0 { (&mut il, &wl, &mut vl) } else { (&mut ir, &wr, &mut vr) };
            for i in 0..gen {
                let k = 2 * trim + i;
                let v = if wsum[k] > 1e-8 { ola[k] / wsum[k] } else { 0.0 } * spec.compensate;
                dst[i] = v;
                // 原曲在這段的位置：trim + i
                voc[i] = mix[trim + i] - v;
            }
        }
        let keep = gen.min(n - off);
        out_i.push(&il[..keep], &ir[..keep])?;
        out_v.push(&vl[..keep], &vr[..keep])?;
        if !progress((s + 1) as f32 / steps as f32) {
            return Err(String::new());
        }
    }
    out_i.finish()?;
    out_v.finish()
}

/// WAV 轉 FLAC（約一半大小）；失敗就保留 WAV
fn to_flac(wav: &Path) -> PathBuf {
    let flac = wav.with_extension("flac");
    let r = (|| -> Result<(), String> {
        let m = Mpv::load()?;
        for (k, v) in [("config", "no"), ("load-scripts", "no"), ("terminal", "no"), ("ytdl", "no"), ("of", "flac"), ("oac", "flac")] {
            m.set_option(k, v)?;
        }
        m.set_option("o", &flac.to_string_lossy())?;
        m.initialize()?;
        m.command(&["loadfile", &wav.to_string_lossy()])?;
        loop {
            match m.wait_event(1.0) {
                Event::EndFile | Event::Shutdown => break,
                _ => {}
            }
        }
        let h = m.take_handle();
        m.destroy_handle(h);
        Ok(())
    })();
    if r.is_ok() && flac.metadata().map(|m| m.len() > 1000).unwrap_or(false) {
        let _ = std::fs::remove_file(wav);
        flac
    } else {
        let _ = std::fs::remove_file(&flac);
        wav.to_path_buf()
    }
}

// ───────────── 快取 ─────────────

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub(crate) fn key_of(path: &str, aid: &str, model: &str) -> String {
    let mut id = format!("{path}|{aid}|{model}");
    if let Ok(md) = std::fs::metadata(path) {
        let t = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        id.push_str(&format!("|{}|{t}", md.len()));
    }
    format!("{:016x}", fnv(&id))
}

fn cached(key: &str) -> Option<(PathBuf, PathBuf)> {
    let d = cache_dir();
    for ext in ["flac", "wav"] {
        let i = d.join(format!("{key}-inst.{ext}"));
        let v = d.join(format!("{key}-voc.{ext}"));
        if i.exists() && v.exists() {
            return Some((i, v));
        }
    }
    None
}

pub fn cache_mb() -> f64 {
    std::fs::read_dir(cache_dir())
        .map(|rd| rd.filter_map(|e| e.ok()).filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum::<u64>())
        .unwrap_or(0) as f64
        / 1048576.0
}

pub fn clear_cache() {
    // 正在使用的檔案刪不掉，會留著
    if let Ok(rd) = std::fs::read_dir(cache_dir()) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    osd(&tr("ai.cache_cleared"), 2000);
}

pub fn open_dir() {
    let d = ai_dir();
    let _ = std::fs::create_dir_all(&d);
    crate::util::shell_open(&d.to_string_lossy(), None);
}

/// 超過上限時刪掉最久沒用的
fn trim_cache() {
    let limit = appcfg::ext("ai_cache_mb", "4096").parse::<u64>().unwrap_or(4096) * 1048576;
    let Ok(rd) = std::fs::read_dir(cache_dir()) else { return };
    let mut groups: std::collections::HashMap<String, (u64, std::time::SystemTime, Vec<PathBuf>)> = Default::default();
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        let key = p.file_name().map(|n| n.to_string_lossy().split(['.', '-']).next().unwrap_or("").to_string()).unwrap_or_default();
        let g = groups.entry(key).or_insert((0, std::time::UNIX_EPOCH, Vec::new()));
        g.0 += md.len();
        g.1 = g.1.max(md.modified().unwrap_or(std::time::UNIX_EPOCH));
        g.2.push(p);
    }
    let mut total: u64 = groups.values().map(|g| g.0).sum();
    let mut v: Vec<_> = groups.into_values().collect();
    v.sort_by_key(|g| g.1);
    for g in v {
        if total <= limit {
            break;
        }
        for p in &g.2 {
            let _ = std::fs::remove_file(p);
        }
        total -= g.0;
    }
}

// ───────────── 排程與播放端 ─────────────
// 一個背景執行緒依序處理佇列：目前播放的檔案優先，完成後預先處理播放清單的下一個。
// WANT 是還需要的工作，換檔或關閉功能時清掉，正在跑的工作看到自己不在裡面就停下。

struct Job {
    src: Src,
    key: String,
    spec: &'static Spec,
}

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Download,
    Decode,
    Separate,
}

static WANT: Mutex<Vec<String>> = Mutex::new(Vec::new());
static QUEUE: Mutex<std::collections::VecDeque<Job>> = Mutex::new(std::collections::VecDeque::new());
static WORKER: AtomicBool = AtomicBool::new(false);
/// 目前播放中檔案的工作代號
static CUR: Mutex<String> = Mutex::new(String::new());
/// 處理中的工作：（代號, 檔名, 階段, 進度）
static STATUS: Mutex<Option<(String, String, Stage, f32)>> = Mutex::new(None);
/// 檔案載入時 mpv 自動選的音軌（使用者沒換過就當成 auto，跟預先處理的結果共用快取）
static INIT_AID: AtomicU64 = AtomicU64::new(0);

fn live(key: &str) -> bool {
    WANT.lock().map(|w| w.iter().any(|k| k == key)).unwrap_or(false)
}

/// 是不是目前播放中的檔案（只有它才在畫面上顯示進度）
fn fg(key: &str) -> bool {
    CUR.lock().map(|c| *c == key).unwrap_or(false)
}

fn set_status(key: &str, stage: Stage, p: f32) {
    if let Ok(mut g) = STATUS.lock() {
        if let Some(st) = g.as_mut() {
            if st.0 == key {
                st.2 = stage;
                st.3 = p.clamp(0.0, 1.0);
            }
        }
    }
}

/// 選單顯示的狀態（沒有在處理就 None）
pub fn status_text() -> Option<String> {
    let g = STATUS.lock().ok()?;
    let (_, name, stage, p) = g.as_ref()?;
    let st = match stage {
        Stage::Download => tr("ai.st_download"),
        Stage::Decode => tr("ai.st_decode"),
        Stage::Separate => tr("ai.st_separate"),
    };
    Some(trf("ai.status", &[name, &st, &format!("{:.0}", p * 100.0)]))
}

pub fn prefetch_on() -> bool {
    appcfg::ext_on("ai_prefetch", true)
}

pub fn toggle_prefetch() {
    appcfg::set_ext("ai_prefetch", if prefetch_on() { "no" } else { "yes" });
}

#[derive(Clone)]
struct Src {
    path: String,
    aid: String,
    url: bool,
    duration: f64,
}

/// 目前播放中檔案的來源資訊；不能處理時回傳原因
fn current_src() -> Result<Src, String> {
    let m = mpv();
    if m.get_bool("idle-active") {
        return Err(String::new());
    }
    if crate::media::protected() {
        return Err(tr("ai.protected"));
    }
    let path = m.get_str("path").ok_or_else(String::new)?;
    let duration = m.get_f64("duration").unwrap_or(0.0);
    if duration <= 0.0 || duration > max_secs() {
        return Err(tr("ai.too_long"));
    }
    // 外部音軌（例如 B 站分開的音訊）就用那個檔；內嵌音軌用編號
    let tracks = m.get_node("track-list").unwrap_or_default();
    let mut aid = "auto".to_string();
    let mut path2 = path.clone();
    for t in tracks.as_array() {
        if t.get("type").and_then(|n| n.as_str()) == Some("audio") && t.get("selected").and_then(|n| n.as_bool()) == Some(true) {
            if is_ours(t) {
                // 已經是 AI 音軌：用自動選的音軌
                break;
            }
            if t.get("external").and_then(|n| n.as_bool()) == Some(true) {
                if let Some(f) = t.get("external-filename").and_then(|n| n.as_str()) {
                    path2 = f.to_string();
                }
            } else {
                let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
                if id as u64 != INIT_AID.load(Ordering::Relaxed) {
                    aid = id.to_string();
                }
            }
            break;
        }
    }
    let url = path2.contains("://");
    Ok(Src { path: path2, aid, url, duration })
}

fn max_secs() -> f64 {
    appcfg::ext("ai_max_min", "90").parse::<f64>().unwrap_or(90.0) * 60.0
}

fn is_ours(t: &crate::mpv::Node) -> bool {
    t.get("external-filename").and_then(|n| n.as_str()).map(|f| Path::new(f).starts_with(cache_dir())).unwrap_or(false)
}

pub fn toggle() {
    let on = !enabled();
    appcfg::set_ext("ai_karaoke", if on { "yes" } else { "no" });
    if on {
        start(true);
    } else {
        if let Ok(mut w) = WANT.lock() {
            w.clear();
        }
        if let Ok(mut q) = QUEUE.lock() {
            q.clear();
        }
        remove_tracks();
        if crate::feats::karaoke_on() {
            crate::feats::toggle_karaoke();
        }
        osd(&tr("ai.off"), 2000);
    }
}

/// 檔案載入時（app 呼叫）
pub fn on_file_loaded() {
    let aid = mpv().get_i64("current-tracks/audio/id").unwrap_or(0);
    INIT_AID.store(aid.max(0) as u64, Ordering::Relaxed);
    if let Ok(mut c) = CUR.lock() {
        c.clear();
    }
    if enabled() {
        start(false);
    } else if let Ok(mut w) = WANT.lock() {
        w.clear();
    }
}

/// 把我們加的 AI 音軌拿掉，切回原本的音軌
fn remove_tracks() {
    let m = mpv();
    let tracks = m.get_node("track-list").unwrap_or_default();
    let mut first: Option<i64> = None;
    let mut ours = Vec::new();
    for t in tracks.as_array() {
        if t.get("type").and_then(|n| n.as_str()) != Some("audio") {
            continue;
        }
        let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
        if is_ours(t) {
            ours.push(id);
        } else if first.is_none() {
            first = Some(id);
        }
    }
    let init = INIT_AID.load(Ordering::Relaxed) as i64;
    let back = if init > 0 && !ours.contains(&init) { Some(init) } else { first };
    if let Some(f) = back {
        m.cmd(&["set", "aid", &f.to_string()]);
    }
    for id in ours {
        m.cmd(&["audio-remove", &id.to_string()]);
    }
}

fn apply(inst: &Path, voc: &Path) {
    let m = mpv();
    // 已經加過就只切換
    let tracks = m.get_node("track-list").unwrap_or_default();
    let have = tracks.as_array().iter().find(|t| t.get("external-filename").and_then(|n| n.as_str()).map(|f| Path::new(f) == inst).unwrap_or(false)).and_then(|t| t.get("id").and_then(|n| n.as_i64()));
    match have {
        Some(id) => m.cmd(&["set", "aid", &id.to_string()]),
        None => {
            m.cmd(&["audio-add", &inst.to_string_lossy(), "select", &tr("ai.track_inst")]);
            m.cmd(&["audio-add", &voc.to_string_lossy(), "auto", &tr("ai.track_voc")]);
        }
    }
    if crate::feats::karaoke_on() {
        crate::feats::toggle_karaoke();
    }
    osd(&tr("ai.ready"), 3000);
}

fn start(manual: bool) {
    let src = match current_src() {
        Ok(s) => s,
        Err(e) => {
            if manual && !e.is_empty() {
                osd(&trf("ai.skip", &[&e]), 4000);
            }
            return;
        }
    };
    let spec = model();
    let key = key_of(&src.path, &src.aid, spec.key);
    if let Ok(mut c) = CUR.lock() {
        *c = key.clone();
    }
    if let Some((i, v)) = cached(&key) {
        if let Ok(mut w) = WANT.lock() {
            w.retain(|k| fg(k));
        }
        apply(&i, &v);
        prefetch_next();
        return;
    }
    // 處理中先用濾鏡應急
    if !crate::feats::karaoke_on() {
        crate::feats::toggle_karaoke();
    }
    // 只留目前這個（如果它就是正在預先處理的那個，會繼續做下去）
    if let Ok(mut w) = WANT.lock() {
        *w = vec![key.clone()];
    }
    let running = STATUS.lock().ok().and_then(|g| g.as_ref().map(|s| s.0.clone()));
    if running.as_deref() == Some(key.as_str()) {
        osd(&tr("ai.continue"), 3000);
        return;
    }
    enqueue(Job { src, key, spec }, true);
}

fn enqueue(job: Job, front: bool) {
    let Ok(mut q) = QUEUE.lock() else { return };
    q.retain(|j| j.key != job.key);
    if front {
        q.push_front(job);
    } else {
        q.push_back(job);
    }
    if !WORKER.swap(true, Ordering::AcqRel) {
        std::thread::spawn(worker);
    }
}

/// 預先處理播放清單的下一個（只限本機檔案）
fn prefetch_next() {
    if !enabled() || !prefetch_on() {
        return;
    }
    let m = mpv();
    let pos = m.get_i64("playlist-pos").unwrap_or(-1);
    let count = m.get_i64("playlist-count").unwrap_or(0);
    if pos < 0 || pos + 1 >= count {
        return;
    }
    let Some(path) = m.get_str(&format!("playlist/{}/filename", pos + 1)) else { return };
    if path.contains("://") || !Path::new(&path).is_file() {
        return;
    }
    let spec = model();
    let key = key_of(&path, "auto", spec.key);
    if cached(&key).is_some() {
        return;
    }
    if let Ok(mut w) = WANT.lock() {
        if !w.contains(&key) {
            w.push(key.clone());
        }
    }
    enqueue(Job { src: Src { path, aid: "auto".into(), url: false, duration: 0.0 }, key, spec }, false);
}

fn worker() {
    unsafe {
        use windows_sys::Win32::System::Threading::*;
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    loop {
        let job = {
            let Ok(mut q) = QUEUE.lock() else { break };
            match q.pop_front() {
                Some(j) => j,
                None => {
                    WORKER.store(false, Ordering::Release);
                    break;
                }
            }
        };
        if !live(&job.key) {
            continue;
        }
        let name = Path::new(&job.src.path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| job.src.path.clone());
        if let Ok(mut g) = STATUS.lock() {
            *g = Some((job.key.clone(), name, Stage::Decode, 0.0));
        }
        let r = match cached(&job.key) {
            Some(f) => Ok(f),
            None => process(&job.src, &job.key, job.spec),
        };
        if let Ok(mut g) = STATUS.lock() {
            *g = None;
        }
        match r {
            Ok((i, v)) => {
                if fg(&job.key) && enabled() {
                    apply(&i, &v);
                }
                if let Ok(mut w) = WANT.lock() {
                    w.retain(|k| *k != job.key);
                }
                prefetch_next();
            }
            Err(e) if e.is_empty() => {}
            Err(e) => {
                log(&format!("{}: {e}", job.src.path));
                if fg(&job.key) {
                    if e == tr("ai.need_vcredist") {
                        crate::util::shell_open(VCREDIST_URL, None);
                    }
                    osd(&trf("ai.fail", &[&e]), 6000);
                }
            }
        }
    }
}

fn process(src: &Src, key: &str, spec: &'static Spec) -> Result<(PathBuf, PathBuf), String> {
    let t0 = std::time::Instant::now();
    ensure_runtime(key)?;
    let model_path = ensure_model(spec, key)?;
    if !live(key) {
        return Err(String::new());
    }
    let o = ort()?;
    // 工作階段（載入模型）沿用
    let mut guard = SESSION.lock().map_err(|_| "lock")?;
    if guard.as_ref().map(|s| s.model != spec.key).unwrap_or(true) {
        *guard = None;
        if fg(key) {
            osd(&tr("ai.loading"), 3000);
        }
        let s = match new_session(o, &model_path, spec, !cpu_only()) {
            Ok(s) => s,
            // 顯示卡建立失敗就改用 CPU
            Err(_) if !cpu_only() => new_session(o, &model_path, spec, false)?,
            Err(e) => return Err(e),
        };
        *guard = Some(s);
    }
    let sess = guard.as_ref().ok_or("session")?;
    let dev = tr(if sess.gpu { "ai.gpu" } else { "ai.cpu" });
    let cd = cache_dir();
    std::fs::create_dir_all(&cd).map_err(|e| e.to_string())?;
    let wav = cd.join(format!("{key}-src.tmp.wav"));
    if fg(key) {
        osd(&trf("ai.decoding", &["0"]), 2000);
    }
    decode(src, &wav, key)?;
    let inst = cd.join(format!("{key}-inst.wav"));
    let voc = cd.join(format!("{key}-voc.wav"));
    let tmp_i = cd.join(format!("{key}-inst.tmp"));
    let tmp_v = cd.join(format!("{key}-voc.tmp"));
    // 預先處理的檔案事先不知道長度，解碼後再檢查
    let secs = WavIn::open(&wav).map(|w| w.n as f64 / RATE as f64).unwrap_or(0.0);
    if secs > max_secs() {
        let _ = std::fs::remove_file(&wav);
        return Err(if fg(key) { tr("ai.too_long") } else { String::new() });
    }
    let last = std::cell::Cell::new(-1i32);
    let r = separate(sess, spec, &wav, &tmp_i, &tmp_v, &|p| {
        if !live(key) {
            return false;
        }
        set_status(key, Stage::Separate, p);
        let pct = (p * 100.0) as i32;
        if fg(key) && pct / 5 != last.get() / 5 {
            last.set(pct);
            osd(&trf("ai.separating", &[&pct.to_string(), &dev]), 8000);
        }
        true
    });
    drop(guard);
    let _ = std::fs::remove_file(&wav);
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp_i);
        let _ = std::fs::remove_file(&tmp_v);
        return Err(e);
    }
    std::fs::rename(&tmp_i, &inst).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp_v, &voc).map_err(|e| e.to_string())?;
    let inst = to_flac(&inst);
    let voc = to_flac(&voc);
    log(&format!("{} ({secs:.0}s) {:.1}s {dev} {}", src.path, t0.elapsed().as_secs_f32(), spec.file));
    trim_cache();
    Ok((inst, voc))
}

/// 狀態文字（選單用）
pub fn device_label() -> String {
    match SESSION.lock().ok().and_then(|g| g.as_ref().map(|s| s.gpu)) {
        Some(true) => tr("ai.gpu"),
        Some(false) => tr("ai.cpu"),
        None => String::new(),
    }
}

#[cfg(test)]
mod zip_file_tests {
    /// 在測試裡自己組一個小 zip（一個不壓縮、一個 deflate），不依賴任何外部檔案
    fn make_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        fn crc32(d: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &b in d {
                c ^= b as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
                }
            }
            !c
        }
        let sig = |x: u8, y: u8| [0x50u8, 0x4b, x, y];
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data, deflate) in files {
            let packed = if *deflate { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
            let method: u16 = if *deflate { 8 } else { 0 };
            let off = out.len() as u32;
            let crc = crc32(data);
            out.extend_from_slice(&sig(3, 4));
            out.extend_from_slice(&[20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&packed);
            cd.extend_from_slice(&sig(1, 2));
            cd.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&[0; 4]);
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(packed.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0; 12]);
            cd.extend_from_slice(&off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&sig(5, 6));
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn extract_generated() {
        let big: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        let z = make_zip(&[("a/plain.txt", b"hello amber", false), ("Release/tool.exe", &big, true)]);
        assert_eq!(super::zip_extract(&z, "a/plain.txt").unwrap(), b"hello amber");
        assert_eq!(super::zip_extract(&z, "Release/tool.exe").unwrap(), big);
        let p = std::env::temp_dir().join("amber_zip_test.zip");
        std::fs::write(&p, &z).unwrap();
        assert_eq!(super::zip_extract_file(&p, "Release/tool.exe").unwrap(), big);
        assert!(super::zip_extract(&z, "missing").is_err());
        let _ = std::fs::remove_file(&p);
    }

    /// 用真實的 whisper.cpp 發行包測（要自己準備檔案）：cargo test -- --ignored
    #[test]
    #[ignore = "需要 Z:\\tmp\\whz\\wh.zip"]
    fn extract_from_file() {
        let p = std::path::Path::new("Z:\\tmp\\whz\\wh.zip");
        if !p.exists() {
            return;
        }
        let a = super::zip_extract_file(p, "Release/whisper-vad-speech-segments.exe").unwrap();
        let b = super::zip_extract(&std::fs::read(p).unwrap(), "Release/whisper-vad-speech-segments.exe").unwrap();
        assert_eq!(a, b);
        assert!(a.len() > 100_000);
    }
}
