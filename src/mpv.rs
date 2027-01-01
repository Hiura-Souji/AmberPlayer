//! libmpv 動態載入（執行時 LoadLibrary，不在編譯時連結）。
//! 好處：使用者直接替換 libmpv-2.dll 就能更新 mpv。

use libloading::Library;
use std::ffi::{c_char, c_int, c_ulong, c_void, CStr, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicPtr, Ordering};
use std::sync::Arc;

pub const FMT_STRING: c_int = 1;
pub const FMT_OSD_STRING: c_int = 2;
pub const FMT_FLAG: c_int = 3;
pub const FMT_INT64: c_int = 4;
pub const FMT_DOUBLE: c_int = 5;
pub const FMT_NODE: c_int = 6;
pub const FMT_NODE_ARRAY: c_int = 7;
pub const FMT_NODE_MAP: c_int = 8;
pub const FMT_BYTE_ARRAY: c_int = 9;

#[repr(C)]
struct RawByteArray {
    data: *mut c_void,
    size: usize,
}

#[repr(C)]
struct RawEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct RawEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct RawClientMessage {
    num_args: c_int,
    args: *const *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
union RawNodeU {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double_: f64,
    list: *mut RawNodeList,
    ba: *mut c_void,
}

#[repr(C)]
struct RawNode {
    u: RawNodeU,
    format: c_int,
}

#[repr(C)]
struct RawNodeList {
    num: c_int,
    values: *mut RawNode,
    keys: *mut *mut c_char,
}

/// mpv_node 的 Rust 版本
#[derive(Clone, Debug, Default)]
pub enum Node {
    #[default]
    None,
    Str(String),
    Flag(bool),
    Int(i64),
    Double(f64),
    Array(Vec<Node>),
    Map(Vec<(String, Node)>),
    Bytes(Vec<u8>),
}

unsafe fn cstr(p: *const c_char) -> String {
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

impl Node {
    unsafe fn from_raw(n: &RawNode) -> Node {
        match n.format {
            FMT_STRING | FMT_OSD_STRING => Node::Str(cstr(n.u.string)),
            FMT_FLAG => Node::Flag(n.u.flag != 0),
            FMT_INT64 => Node::Int(n.u.int64),
            FMT_DOUBLE => Node::Double(n.u.double_),
            FMT_NODE_ARRAY | FMT_NODE_MAP => {
                let l = n.u.list;
                if l.is_null() {
                    return Node::None;
                }
                let l = &*l;
                let cnt = l.num.max(0) as usize;
                if n.format == FMT_NODE_ARRAY {
                    let mut v = Vec::with_capacity(cnt);
                    for i in 0..cnt {
                        v.push(Node::from_raw(&*l.values.add(i)));
                    }
                    Node::Array(v)
                } else {
                    let mut v = Vec::with_capacity(cnt);
                    for i in 0..cnt {
                        let k = cstr(*l.keys.add(i));
                        v.push((k, Node::from_raw(&*l.values.add(i))));
                    }
                    Node::Map(v)
                }
            }
            FMT_BYTE_ARRAY => {
                let b = n.u.ba as *const RawByteArray;
                if b.is_null() || (*b).data.is_null() {
                    return Node::Bytes(Vec::new());
                }
                Node::Bytes(std::slice::from_raw_parts((*b).data as *const u8, (*b).size).to_vec())
            }
            _ => Node::None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Node::Str(s) => Some(s),
            _ => None,
        }
    }

    /// 循環這類「no／inf／次數」的選項是不是開著：no、false、0 以外都算開
    /// （mpv 回報時 no 是旗標 false，inf 是字串，次數是整數，三種都會出現）
    pub fn is_on(&self) -> bool {
        match self {
            Node::Flag(b) => *b,
            Node::Str(s) => s != "no" && s != "0",
            Node::Int(n) => *n != 0,
            Node::Double(f) => *f != 0.0,
            _ => false,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Node::Flag(b) => Some(*b),
            Node::Str(s) => Some(s == "yes"),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Node::Double(d) => Some(*d),
            Node::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Node::Int(i) => Some(*i),
            Node::Double(d) => Some(*d as i64),
            _ => None,
        }
    }

    pub fn as_array(&self) -> &[Node] {
        match self {
            Node::Array(a) => a,
            _ => &[],
        }
    }

    /// 轉成 mpv 選項字串格式（給設定畫面顯示預設值）
    pub fn display(&self) -> String {
        match self {
            Node::None => String::new(),
            Node::Str(s) => s.clone(),
            Node::Flag(b) => if *b { "yes" } else { "no" }.into(),
            Node::Int(i) => i.to_string(),
            Node::Double(d) => fmt_f64(*d),
            Node::Array(a) => a.iter().map(|n| n.display()).collect::<Vec<_>>().join(","),
            Node::Bytes(b) => format!("<{} bytes>", b.len()),
            Node::Map(m) => m
                .iter()
                .map(|(k, v)| format!("{k}={}", v.display()))
                .collect::<Vec<_>>()
                .join(","),
        }
    }
}

pub fn fmt_f64(d: f64) -> String {
    if d.fract() == 0.0 && d.abs() < 1e15 {
        format!("{}", d as i64)
    } else {
        let s = format!("{d:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[repr(C)]
struct RawLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct RawHook {
    name: *const c_char,
    id: u64,
}

pub enum Event {
    None,
    Shutdown,
    StartFile,
    EndFile,
    FileLoaded,
    VideoReconfig,
    /// 開始跳轉（由指令觸發；資料缺損造成的時間跳動不會有這個事件）
    Seek,
    PlaybackRestart,
    Property(String, Node),
    ClientMessage(Vec<String>),
    /// （hook 名稱, id）：處理完一定要呼叫 hook_continue(id)
    Hook(String, u64),
    /// （來源, 等級, 文字）
    Log(String, String, String),
    Other,
}

type FnVer = unsafe extern "C" fn() -> c_ulong;
type FnCreate = unsafe extern "C" fn() -> *mut c_void;
type FnCreateClient = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
type FnHandle = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnDestroy = unsafe extern "C" fn(*mut c_void);
type FnSetStr = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type FnCmd = unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> c_int;
type FnCmdAsync = unsafe extern "C" fn(*mut c_void, u64, *mut *const c_char) -> c_int;
type FnCmdRet = unsafe extern "C" fn(*mut c_void, *mut *const c_char, *mut RawNode) -> c_int;
type FnCmdStr = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type FnGetStr = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_char;
type FnGetProp = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type FnSetProp = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type FnObserve = unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int;
type FnWait = unsafe extern "C" fn(*mut c_void, f64) -> *mut RawEvent;
type WakeCb = unsafe extern "C" fn(*mut c_void);
type FnWakeup = unsafe extern "C" fn(*mut c_void, Option<WakeCb>, *mut c_void);
type FnFree = unsafe extern "C" fn(*mut c_void);
type FnFreeNode = unsafe extern "C" fn(*mut RawNode);
type FnErr = unsafe extern "C" fn(c_int) -> *const c_char;
type FnReqLog = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;
type FnHookAdd = unsafe extern "C" fn(*mut c_void, u64, *const c_char, c_int) -> c_int;
type FnHookCont = unsafe extern "C" fn(*mut c_void, u64) -> c_int;

struct Api {
    _lib: Library,
    create: FnCreate,
    create_client: FnCreateClient,
    destroy: FnDestroy,
    initialize: FnHandle,
    terminate_destroy: FnDestroy,
    set_option_string: FnSetStr,
    command: FnCmd,
    command_async: FnCmdAsync,
    command_string: FnCmdStr,
    command_ret: FnCmdRet,
    set_property_string: FnSetStr,
    get_property_string: FnGetStr,
    get_property: FnGetProp,
    set_property: FnSetProp,
    observe_property: FnObserve,
    wait_event: FnWait,
    set_wakeup_callback: FnWakeup,
    free: FnFree,
    free_node_contents: FnFreeNode,
    error_string: FnErr,
    hook_add: Option<FnHookAdd>,
    request_log: Option<FnReqLog>,
    hook_continue: Option<FnHookCont>,
}

static INITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PRE_KV: std::sync::Mutex<Vec<(String, Vec<String>)>> = std::sync::Mutex::new(Vec::new());
static DEFERRED: std::sync::Mutex<Vec<(String, String, String)>> = std::sync::Mutex::new(Vec::new());
/// key=value 清單型的選項
const KV_LISTS: &[&str] = &["script-opts", "ytdl-raw-options", "stream-lavf-o", "demuxer-lavf-o", "sws-o", "ao-defaults", "vo-defaults"];

/// 「名稱-append」→（名稱, append）
fn list_suffix(name: &str) -> Option<(&str, &str)> {
    // mpv.exe 命令列的單數別名（--sub-file＝sub-files-append 等）
    match name {
        "sub-file" => return Some(("sub-files", "append")),
        "audio-file" => return Some(("audio-files", "append")),
        "external-file" => return Some(("external-files", "append")),
        "glsl-shader" => return Some(("glsl-shaders", "append")),
        "script" => return Some(("scripts", "append")),
        "cover-art-file" => return Some(("cover-art-files", "append")),
        _ => {}
    }
    for op in ["append", "add", "pre", "set", "remove", "del", "clr", "toggle"] {
        if let Some(base) = name.strip_suffix(op).and_then(|b| b.strip_suffix('-')) {
            if !base.is_empty() {
                return Some((base, op));
            }
        }
    }
    None
}

/// 進行中的同步呼叫（只為了除錯）：關閉程式時播放核心遲遲不結束，要知道是哪個呼叫還沒回來
struct Flight {
    id: u64,
    /// 是哪一個 Mpv（位址）
    owner: usize,
    tid: u32,
    what: String,
    since: std::time::Instant,
}

static FLIGHTS: std::sync::Mutex<Vec<Flight>> = std::sync::Mutex::new(Vec::new());
static FLIGHT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// 指令的標籤：只留指令名稱；set／cycle 這類再加上屬性名稱。檔案路徑、網址不記
fn cmd_label(args: &[&str]) -> String {
    match args {
        [a, b, ..] if matches!(*a, "set" | "cycle" | "add" | "multiply" | "cycle-values" | "change-list" | "apply-profile" | "script-message" | "script-message-to" | "script-binding") => {
            format!("{a} {}", b.chars().take(40).collect::<String>())
        }
        [a, ..] => a.chars().take(40).collect(),
        [] => String::new(),
    }
}

pub struct Mpv {
    api: Arc<Api>,
    h: AtomicPtr<c_void>,
    /// 正在使用 handle 的呼叫數：關閉時先把 handle 換成 null，再等這個歸零才銷毀，
    /// 避免別的執行緒拿著舊 handle 呼叫到已經銷毀的核心
    inflight: std::sync::atomic::AtomicUsize,
    /// create_client 建立的用戶端：釋放時只關自己，不結束整個播放核心
    client: bool,
    pub dll_path: PathBuf,
    /// 最近一次 end-file 的（原因, 錯誤碼），原因 4＝播放失敗
    last_end: AtomicI64,
    last_failed_entry: AtomicI64,
}

/// mpv_event_end_file 的前綴，playlist_entry_id 自 client API 1.108 起提供
#[repr(C)]
struct RawEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
}

// libmpv 的 client API 本身是執行緒安全的
unsafe impl Send for Mpv {}
unsafe impl Sync for Mpv {}

/// 依序尋找 DLL 的位置
pub fn dll_candidates() -> Vec<PathBuf> {
    let d = crate::util::exe_dir();
    vec![
        d.join("libmpv-2.dll"),
        d.join("mpv").join("libmpv-2.dll"),
        d.join("mpv-2.dll"),
        d.join("mpv").join("mpv-2.dll"),
    ]
}

macro_rules! sym {
    ($lib:expr, $t:ty, $name:literal) => {{
        let s: libloading::Symbol<$t> = $lib
            .get(concat!($name, "\0").as_bytes())
            .map_err(|e| format!("symbol not found: {}: {e}", $name))?;
        *s
    }};
}

impl Mpv {
    pub fn load() -> Result<Mpv, String> {
        let path = dll_candidates()
            .into_iter()
            .find(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("libmpv-2.dll"));
        let lib = unsafe { Library::new(&path) }.map_err(|e| format!("{}\n{e}", path.display()))?;
        let ver: FnVer = unsafe { sym!(lib, FnVer, "mpv_client_api_version") };
        let v = unsafe { ver() } as u64;
        if v >> 16 != 2 {
            return Err(format!(
                "incompatible libmpv client API {}.{} (2.x required)",
                v >> 16,
                v & 0xffff
            ));
        }
        let api = unsafe {
            Api {
                create: sym!(lib, FnCreate, "mpv_create"),
                create_client: sym!(lib, FnCreateClient, "mpv_create_client"),
                destroy: sym!(lib, FnDestroy, "mpv_destroy"),
                initialize: sym!(lib, FnHandle, "mpv_initialize"),
                terminate_destroy: sym!(lib, FnDestroy, "mpv_terminate_destroy"),
                set_option_string: sym!(lib, FnSetStr, "mpv_set_option_string"),
                command: sym!(lib, FnCmd, "mpv_command"),
                command_async: sym!(lib, FnCmdAsync, "mpv_command_async"),
                command_string: sym!(lib, FnCmdStr, "mpv_command_string"),
                command_ret: sym!(lib, FnCmdRet, "mpv_command_ret"),
                set_property_string: sym!(lib, FnSetStr, "mpv_set_property_string"),
                get_property_string: sym!(lib, FnGetStr, "mpv_get_property_string"),
                get_property: sym!(lib, FnGetProp, "mpv_get_property"),
                set_property: sym!(lib, FnSetProp, "mpv_set_property"),
                observe_property: sym!(lib, FnObserve, "mpv_observe_property"),
                wait_event: sym!(lib, FnWait, "mpv_wait_event"),
                set_wakeup_callback: sym!(lib, FnWakeup, "mpv_set_wakeup_callback"),
                free: sym!(lib, FnFree, "mpv_free"),
                free_node_contents: sym!(lib, FnFreeNode, "mpv_free_node_contents"),
                error_string: sym!(lib, FnErr, "mpv_error_string"),
                hook_add: lib.get::<FnHookAdd>(b"mpv_hook_add\0").ok().map(|s| *s),
                request_log: lib.get::<FnReqLog>(b"mpv_request_log_messages\0").ok().map(|s| *s),
                hook_continue: lib.get::<FnHookCont>(b"mpv_hook_continue\0").ok().map(|s| *s),
                _lib: lib,
            }
        };
        let h = unsafe { (api.create)() };
        if h.is_null() {
            return Err("mpv_create failed".into());
        }
        Ok(Mpv { api: Arc::new(api), h: AtomicPtr::new(h), dll_path: path, last_end: AtomicI64::new(0), last_failed_entry: AtomicI64::new(0), inflight: std::sync::atomic::AtomicUsize::new(0), client: false })
    }

    /// 建立另一個具名用戶端（同一個播放核心），可接收 script-message-to <名稱>
    pub fn create_client(&self, name: &str) -> Option<Mpv> {
        let _g = self.h();
        let h = _g.p;
        let n = Self::c(name).ok()?;
        if h.is_null() {
            return None;
        }
        let c = unsafe { (self.api.create_client)(h, n.as_ptr()) };
        if c.is_null() {
            return None;
        }
        Some(Mpv { api: self.api.clone(), h: AtomicPtr::new(c), dll_path: self.dll_path.clone(), last_end: AtomicI64::new(0), last_failed_entry: AtomicI64::new(0), inflight: std::sync::atomic::AtomicUsize::new(0), client: true })
    }

    /// 釋放 create_client 建立的用戶端（不會結束播放核心）
    pub fn destroy_client(&self) {
        let h = self.take_handle();
        self.destroy_handle(h);
    }

    /// 取得 handle；回傳的保護物件存在期間，銷毀流程會等它用完。
    /// 先登記使用（SeqCst）再讀指標；關閉端先把指標換成 null（SeqCst）再看登記數，
    /// 兩邊都用 SeqCst，保證「讀到舊指標的呼叫」一定會被關閉端看到
    fn h(&self) -> HGuard<'_> {
        self.inflight.fetch_add(1, Ordering::SeqCst);
        HGuard { p: self.h.load(Ordering::SeqCst), n: &self.inflight, id: 0 }
    }

    /// 同 h()，另外把這次呼叫登記下來（會等播放核心回應的呼叫用這個），卡住時查得到是哪一個
    fn hn(&self, what: String) -> HGuard<'_> {
        self.inflight.fetch_add(1, Ordering::SeqCst);
        let p = self.h.load(Ordering::SeqCst);
        let mut id = 0;
        if !p.is_null() {
            if let Ok(mut f) = FLIGHTS.lock() {
                id = FLIGHT_ID.fetch_add(1, Ordering::Relaxed);
                let tid = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
                f.push(Flight { id, owner: self as *const Mpv as usize, tid, what, since: std::time::Instant::now() });
            }
        }
        HGuard { p, n: &self.inflight, id }
    }

    /// 還沒回來的呼叫數
    pub fn inflight_count(&self) -> usize {
        self.inflight.load(Ordering::SeqCst)
    }

    /// 還沒回來的呼叫：「名稱（執行緒 n，已經等 n ms）」
    pub fn pending(&self) -> Vec<String> {
        let me = self as *const Mpv as usize;
        FLIGHTS.lock().map(|f| f.iter().filter(|x| x.owner == me).map(|x| format!("{}（執行緒 {}，{} ms）", x.what, x.tid, x.since.elapsed().as_millis())).collect()).unwrap_or_default()
    }

    /// 等進行中的呼叫都結束；secs 秒內沒結束回傳 false
    pub fn wait_calls(&self, secs: u64) -> bool {
        let t0 = std::time::Instant::now();
        while self.inflight.load(Ordering::SeqCst) > 0 {
            if t0.elapsed() > std::time::Duration::from_secs(secs) {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        true
    }

    pub fn alive(&self) -> bool {
        !self.h().p.is_null()
    }

    fn check(&self, r: c_int) -> Result<(), String> {
        if r >= 0 {
            Ok(())
        } else {
            Err(unsafe { cstr((self.api.error_string)(r)) })
        }
    }

    fn c(s: &str) -> Result<CString, String> {
        CString::new(s).map_err(|_| "string contains NUL".to_string())
    }

    pub fn set_option(&self, name: &str, val: &str) -> Result<(), String> {
        let _g = self.h();
        let h = _g.p;
        if h.is_null() {
            return Err("mpv terminated".into());
        }
        // mpv.exe 命令列的「選項-append」這類寫法，libmpv 的 set_option 不接受（會回傳 option not found）
        if let Some((base, op)) = list_suffix(name) {
            return self.list_option(base, op, val);
        }
        let (n, v) = (Self::c(name)?, Self::c(val)?);
        self.check(unsafe { (self.api.set_option_string)(h, n.as_ptr(), v.as_ptr()) })
    }

    /// 清單型選項的操作（append／add／pre／set／remove／del／clr／toggle）
    /// - 初始化前的 key=value 清單 append：自己累積後整串設定（值用 %長度% 包起來，路徑裡有逗號也不會被拆開）
    /// - 其他情況：等 initialize() 之後用 change-list 指令處理
    fn list_option(&self, base: &str, op: &str, val: &str) -> Result<(), String> {
        let inited = INITED.load(std::sync::atomic::Ordering::Relaxed);
        if inited {
            return self.command(&["change-list", base, op, val]);
        }
        if (op == "append" || op == "add") && KV_LISTS.contains(&base) {
            let item = match val.split_once('=') {
                Some((k, v)) => format!("{k}=%{}%{v}", v.len()),
                None => val.to_string(),
            };
            let joined = {
                let mut g = PRE_KV.lock().unwrap_or_else(|e| e.into_inner());
                let list = match g.iter_mut().find(|(n, _)| n == base) {
                    Some((_, l)) => l,
                    None => {
                        g.push((base.to_string(), Vec::new()));
                        &mut g.last_mut().unwrap().1
                    }
                };
                list.push(item);
                list.join(",")
            };
            let (n, v) = (Self::c(base)?, Self::c(&joined)?);
            let g = self.h();
            if g.p.is_null() {
                return Err("mpv terminated".into());
            }
            return self.check(unsafe { (self.api.set_option_string)(g.p, n.as_ptr(), v.as_ptr()) });
        }
        DEFERRED.lock().unwrap_or_else(|e| e.into_inner()).push((base.to_string(), op.to_string(), val.to_string()));
        Ok(())
    }

    pub fn initialize(&self) -> Result<(), String> {
        {
            let g = self.h();
            if g.p.is_null() {
                return Err("mpv terminated".into());
            }
            self.check(unsafe { (self.api.initialize)(g.p) })?;
        }
        INITED.store(true, std::sync::atomic::Ordering::Relaxed);
        let list: Vec<_> = std::mem::take(&mut *DEFERRED.lock().unwrap_or_else(|e| e.into_inner()));
        for (base, op, val) in list {
            let _ = self.command(&["change-list", &base, &op, &val]);
        }
        Ok(())
    }

    fn argv(args: &[&str]) -> Result<Vec<CString>, String> {
        args.iter().map(|a| Self::c(a)).collect()
    }

    pub fn command(&self, args: &[&str]) -> Result<(), String> {
        let _g = self.hn(cmd_label(args));
        let h = _g.p;
        if h.is_null() {
            return Err("mpv terminated".into());
        }
        let cs = Self::argv(args)?;
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        self.check(unsafe { (self.api.command)(h, ptrs.as_mut_ptr()) })
    }

    pub fn command_async(&self, args: &[&str]) {
        let _g = self.h();
        let h = _g.p;
        if h.is_null() {
            return;
        }
        if let Ok(cs) = Self::argv(args) {
            let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
            ptrs.push(std::ptr::null());
            unsafe {
                (self.api.command_async)(h, 0, ptrs.as_mut_ptr());
            }
        }
    }

    /// 執行指令並取得結果（例如 expand-text）
    pub fn command_ret(&self, args: &[&str]) -> Option<Node> {
        let _g = self.hn(cmd_label(args));
        let h = _g.p;
        if h.is_null() {
            return None;
        }
        let cs = Self::argv(args).ok()?;
        let mut ptrs: Vec<*const c_char> = cs.iter().map(|c| c.as_ptr()).collect();
        ptrs.push(std::ptr::null());
        unsafe {
            let mut raw: RawNode = std::mem::zeroed();
            if (self.api.command_ret)(h, ptrs.as_mut_ptr(), &mut raw) < 0 {
                return None;
            }
            let n = Node::from_raw(&raw);
            (self.api.free_node_contents)(&mut raw);
            Some(n)
        }
    }

    /// 字串形式的指令，支援 osd-msg / osd-msg-bar 等前綴
    pub fn cmd_str(&self, s: &str) {
        let _g = self.hn(s.split_whitespace().next().unwrap_or("").chars().take(40).collect());
        let h = _g.p;
        if h.is_null() {
            return;
        }
        if let Ok(c) = Self::c(s) {
            unsafe {
                (self.api.command_string)(h, c.as_ptr());
            }
        }
    }

    pub fn cmd(&self, args: &[&str]) {
        if let ["show-text", s, rest @ ..] = args {
            let dur: Option<u64> = rest.first().and_then(|v| v.parse().ok());
            crate::music::toast(s, dur.unwrap_or(2000));
            crate::badge::on_osd_text(self, s, dur);
        }
        let _ = self.command(args);
    }

    pub fn set_prop(&self, name: &str, val: &str) -> Result<(), String> {
        let _g = self.hn(format!("set {name}"));
        let h = _g.p;
        if h.is_null() {
            return Err("mpv terminated".into());
        }
        let (n, v) = (Self::c(name)?, Self::c(val)?);
        self.check(unsafe { (self.api.set_property_string)(h, n.as_ptr(), v.as_ptr()) })
    }

    /// 把屬性設成「名稱→數字」的對照表（user-data 底下給腳本讀的資料，例如 user-data/osc/margins）。
    /// 一次整份寫進去：一個一個寫的話，腳本會先看到缺欄位的半成品
    pub fn set_map_f64(&self, name: &str, items: &[(&str, f64)]) -> Result<(), String> {
        let _g = self.hn(format!("set {name}"));
        let h = _g.p;
        if h.is_null() {
            return Err("mpv terminated".into());
        }
        let n = Self::c(name)?;
        let keys: Vec<CString> = items.iter().map(|(k, _)| Self::c(k)).collect::<Result<_, _>>()?;
        let mut key_ptrs: Vec<*mut c_char> = keys.iter().map(|k| k.as_ptr() as *mut c_char).collect();
        let mut values: Vec<RawNode> = items.iter().map(|(_, v)| RawNode { u: RawNodeU { double_: *v }, format: FMT_DOUBLE }).collect();
        let mut list = RawNodeList { num: items.len() as c_int, values: values.as_mut_ptr(), keys: key_ptrs.as_mut_ptr() };
        let mut node = RawNode { u: RawNodeU { list: &mut list }, format: FMT_NODE_MAP };
        // mpv 會自己複製一份，這裡的記憶體呼叫完就可以放掉
        self.check(unsafe { (self.api.set_property)(h, n.as_ptr(), FMT_NODE, &mut node as *mut _ as *mut c_void) })
    }

    pub fn get_str(&self, name: &str) -> Option<String> {
        let _g = self.hn(format!("get {name}"));
        let h = _g.p;
        if h.is_null() {
            return None;
        }
        let n = Self::c(name).ok()?;
        unsafe {
            let p = (self.api.get_property_string)(h, n.as_ptr());
            if p.is_null() {
                return None;
            }
            let s = cstr(p);
            (self.api.free)(p as *mut c_void);
            Some(s)
        }
    }

    pub fn get_node(&self, name: &str) -> Option<Node> {
        let _g = self.hn(format!("get {name}"));
        let h = _g.p;
        if h.is_null() {
            return None;
        }
        let n = Self::c(name).ok()?;
        unsafe {
            let mut raw: RawNode = std::mem::zeroed();
            let r = (self.api.get_property)(h, n.as_ptr(), FMT_NODE, &mut raw as *mut _ as *mut c_void);
            if r < 0 {
                return None;
            }
            let node = Node::from_raw(&raw);
            (self.api.free_node_contents)(&mut raw);
            Some(node)
        }
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        self.get_node(name)?.as_f64()
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        self.get_node(name)?.as_i64()
    }

    pub fn get_bool(&self, name: &str) -> bool {
        self.get_str(name).as_deref() == Some("yes")
    }

    pub fn observe(&self, id: u64, name: &str) {
        let _g = self.h();
        let h = _g.p;
        if let (false, Ok(n)) = (h.is_null(), Self::c(name)) {
            unsafe {
                (self.api.observe_property)(h, id, n.as_ptr(), FMT_NODE);
            }
        }
    }

    /// 只要變動通知、不要內容（播放清單很長時，每次變動都複製整份會很慢）
    pub fn observe_change(&self, id: u64, name: &str) {
        let _g = self.h();
        let h = _g.p;
        if let (false, Ok(n)) = (h.is_null(), Self::c(name)) {
            unsafe {
                (self.api.observe_property)(h, id, n.as_ptr(), 0);
            }
        }
    }

    pub fn set_wakeup(&self, cb: WakeCb) {
        let _g = self.h();
        let h = _g.p;
        if !h.is_null() {
            unsafe { (self.api.set_wakeup_callback)(h, Some(cb), std::ptr::null_mut()) }
        }
    }

    pub fn wait_event(&self, timeout: f64) -> Event {
        let _g = self.h();
        let h = _g.p;
        if h.is_null() {
            return Event::None;
        }
        unsafe {
            let ev = (self.api.wait_event)(h, timeout);
            if ev.is_null() {
                return Event::None;
            }
            let ev = &*ev;
            match ev.event_id {
                0 => Event::None,
                1 => Event::Shutdown,
                6 => Event::StartFile,
                7 => {
                    if !ev.data.is_null() {
                        let e = &*(ev.data as *const RawEndFile);
                        self.last_end.store(((e.reason as i64) << 32) | (e.error as u32 as i64), Ordering::Relaxed);
                        let failed = if e.reason == 4 { e.playlist_entry_id } else { 0 };
                        self.last_failed_entry.store(failed, Ordering::Relaxed);
                    }
                    Event::EndFile
                }
                8 => Event::FileLoaded,
                17 => Event::VideoReconfig,
                20 => Event::Seek,
                21 => Event::PlaybackRestart,
                16 if !ev.data.is_null() => {
                    let m = &*(ev.data as *const RawClientMessage);
                    let mut v = Vec::new();
                    for i in 0..m.num_args.max(0) as usize {
                        v.push(cstr(*m.args.add(i)));
                    }
                    Event::ClientMessage(v)
                }
                22 if !ev.data.is_null() => {
                    let p = &*(ev.data as *const RawEventProperty);
                    let val = if p.format == FMT_NODE && !p.data.is_null() {
                        Node::from_raw(&*(p.data as *const RawNode))
                    } else {
                        Node::None
                    };
                    Event::Property(cstr(p.name), val)
                }
                2 if !ev.data.is_null() => {
                    let lm = &*(ev.data as *const RawLogMessage);
                    Event::Log(cstr(lm.prefix), cstr(lm.level), cstr(lm.text).trim_end().to_string())
                }
                25 if !ev.data.is_null() => {
                    let hk = &*(ev.data as *const RawHook);
                    Event::Hook(cstr(hk.name), hk.id)
                }
                _ => Event::Other,
            }
        }
    }

    /// 接收 mpv 的記錄訊息（例如 "error"），用來顯示播放失敗的原因
    pub fn request_log(&self, level: &str) {
        let _g = self.h();
        if let (h, Some(f)) = (_g.p, self.api.request_log) {
            if !h.is_null() {
                let l = std::ffi::CString::new(level).unwrap_or_default();
                unsafe {
                    f(h, l.as_ptr());
                }
            }
        }
    }

    /// 註冊 hook（例如 on_preloaded）；priority 越大越晚執行
    pub fn hook_add(&self, name: &str, priority: i32) -> bool {
        let _g = self.h();
        let (h, Some(f)) = (_g.p, self.api.hook_add) else { return false };
        if h.is_null() {
            return false;
        }
        let n = std::ffi::CString::new(name).unwrap_or_default();
        unsafe { f(h, 0, n.as_ptr(), priority) >= 0 }
    }

    pub fn hook_continue(&self, id: u64) {
        let _g = self.h();
        if let (h, Some(f)) = (_g.p, self.api.hook_continue) {
            if !h.is_null() {
                unsafe {
                    f(h, id);
                }
            }
        }
    }

    /// 最近一次 end-file 的（原因, mpv 錯誤碼）：原因 0＝播完、2＝停止、3＝結束、4＝錯誤
    pub fn last_end_file(&self) -> (i32, i32) {
        let v = self.last_end.load(Ordering::Relaxed);
        ((v >> 32) as i32, v as u32 as i32)
    }

    pub fn last_failed_playlist_entry(&self) -> Option<i64> {
        let id = self.last_failed_entry.load(Ordering::Relaxed);
        (id > 0).then_some(id)
    }

    /// 取出 handle：之後所有新的呼叫都變成無作用。不等待、不阻塞，可以在 UI 執行緒呼叫；
    /// 真正銷毀交給 destroy_handle（在背景執行緒），它會等進行中的呼叫結束
    pub fn take_handle(&self) -> *mut c_void {
        self.h.swap(std::ptr::null_mut(), Ordering::SeqCst)
    }

    /// 銷毀 take_handle 取出的 handle。先等所有進行中的呼叫結束；
    /// 30 秒後還有呼叫沒回來就不銷毀（寧可留著也不要讓那個呼叫用到已釋放的記憶體），只記錄下來。
    /// 會阻塞，請在背景執行緒呼叫
    pub fn destroy_handle(&self, h: *mut c_void) {
        if h.is_null() {
            return;
        }
        if !self.wait_calls(30) {
            crate::util::diag_note(&format!("mpv：還有呼叫沒結束，略過銷毀播放核心：{}", self.pending().join("、")));
            return;
        }
        unsafe {
            if self.client {
                (self.api.destroy)(h)
            } else {
                (self.api.terminate_destroy)(h)
            }
        }
    }
}

/// 離開範圍時還沒釋放的核心自動釋放（匯出、縮圖表等在中途 return 時不會留下執行中的 mpv）。
/// 已經 take_handle 過的不會重複釋放
impl Drop for Mpv {
    fn drop(&mut self) {
        let h = self.take_handle();
        self.destroy_handle(h);
    }
}

/// 使用中的 handle；離開範圍時把使用數減回去
struct HGuard<'a> {
    p: *mut c_void,
    n: &'a std::sync::atomic::AtomicUsize,
    /// 登記在 FLIGHTS 裡的編號；0＝沒登記
    id: u64,
}

impl Drop for HGuard<'_> {
    fn drop(&mut self) {
        if self.id != 0 {
            if let Ok(mut f) = FLIGHTS.lock() {
                if let Some(i) = f.iter().position(|x| x.id == self.id) {
                    f.swap_remove(i);
                }
            }
        }
        self.n.fetch_sub(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::Node;

    #[test]
    fn cmd_labels_keep_names_but_not_paths() {
        assert_eq!(super::cmd_label(&["quit"]), "quit");
        assert_eq!(super::cmd_label(&["set", "ontop", "yes"]), "set ontop");
        // 檔案路徑、網址不會被記下來
        assert_eq!(super::cmd_label(&["loadfile", "D:\\影片\\私人.mkv", "replace"]), "loadfile");
        assert_eq!(super::cmd_label(&["sub-add", "https://example.com/a.srt"]), "sub-add");
        assert_eq!(super::cmd_label(&[]), "");
    }

    #[test]
    fn loop_values() {
        // 「inf」以前被當成關閉，控制列的循環按鈕因此永遠停在單曲循環
        assert!(Node::Str("inf".into()).is_on());
        assert!(Node::Str("yes".into()).is_on());
        assert!(Node::Flag(true).is_on());
        assert!(Node::Int(3).is_on());
        assert!(!Node::Str("no".into()).is_on());
        assert!(!Node::Flag(false).is_on());
        assert!(!Node::Int(0).is_on());
        assert!(!Node::None.is_on());
    }
}
