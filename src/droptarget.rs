//! OLE 拖放目標：除了檔案，也接受從瀏覽器網址列、網頁連結、文字編輯器拖進來的網址。
//! （WM_DROPFILES 只收得到檔案，拖網址會出現禁止符號）
//! 註冊在主視窗；影片畫面播放中是 mpv 自己的拖放目標（也收網址），待機畫面、控制列、播放清單由這裡處理。

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{HWND, POINT, POINTL};
use windows_sys::Win32::System::Com::FORMATETC;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::{OleInitialize, RegisterDragDrop};

/// STGMEDIUM（只用 HGLOBAL）
#[repr(C)]
struct StgMedium {
    tymed: u32,
    h_global: *mut c_void,
    unk_for_release: *mut c_void,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn ReleaseStgMedium(m: *mut StgMedium);
}
use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

const S_OK: HRESULT = 0;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const DROPEFFECT_NONE: u32 = 0;
const DROPEFFECT_COPY: u32 = 1;
const CF_UNICODETEXT: u16 = 13;
const CF_HDROP: u16 = 15;
const TYMED_HGLOBAL: u32 = 1;
const DVASPECT_CONTENT: u32 = 1;

const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IID_IDROPTARGET: GUID = GUID::from_u128(0x00000122_0000_0000_c000_000000000046);

#[repr(C)]
struct Vtbl {
    query_interface: unsafe extern "system" fn(*mut Target, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut Target) -> u32,
    release: unsafe extern "system" fn(*mut Target) -> u32,
    drag_enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut Target, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut Target) -> HRESULT,
    drop: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

#[repr(C)]
struct Target {
    vtbl: *const Vtbl,
    refs: AtomicU32,
    /// 這次拖進來的東西能不能播
    ok: AtomicU32,
}

/// IDataObject 的函式表（只用到 GetData、QueryGetData）
#[repr(C)]
struct DataVtbl {
    _qi: usize,
    _add_ref: usize,
    _release: usize,
    get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut StgMedium) -> HRESULT,
    _get_data_here: usize,
    query_get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT,
}

static VTBL: Vtbl = Vtbl { query_interface, add_ref, release, drag_enter, drag_over, drag_leave, drop };

pub fn register(h: HWND) {
    unsafe {
        OleInitialize(std::ptr::null_mut());
        let t = Box::into_raw(Box::new(Target { vtbl: &VTBL, refs: AtomicU32::new(1), ok: AtomicU32::new(0) }));
        // RegisterDragDrop 自己會 AddRef；我們這一份一直留著（跟程式同壽命）
        RegisterDragDrop(h, t as *mut c_void);
    }
}

unsafe extern "system" fn query_interface(this: *mut Target, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let id = unsafe { &*iid };
    let same = |g: &GUID| g.data1 == id.data1 && g.data2 == id.data2 && g.data3 == id.data3 && g.data4 == id.data4;
    if same(&IID_IUNKNOWN) || same(&IID_IDROPTARGET) {
        unsafe {
            *out = this as *mut c_void;
            add_ref(this);
        }
        S_OK
    } else {
        unsafe { *out = std::ptr::null_mut() };
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut Target) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::AcqRel) + 1 }
}

unsafe extern "system" fn release(this: *mut Target) -> u32 {
    // 最少留一份，不會真的釋放
    unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel).saturating_sub(1).max(1) }
}

fn effect(ok: bool) -> u32 {
    if ok {
        DROPEFFECT_COPY
    } else {
        DROPEFFECT_NONE
    }
}

unsafe extern "system" fn drag_enter(this: *mut Target, data: *mut c_void, _keys: u32, _pt: POINTL, eff: *mut u32) -> HRESULT {
    let ok = !unsafe { read(data, false) }.is_empty();
    unsafe {
        (*this).ok.store(ok as u32, Ordering::Relaxed);
        *eff = effect(ok);
    }
    S_OK
}

unsafe extern "system" fn drag_over(this: *mut Target, _keys: u32, _pt: POINTL, eff: *mut u32) -> HRESULT {
    unsafe { *eff = effect((*this).ok.load(Ordering::Relaxed) != 0) };
    S_OK
}

unsafe extern "system" fn drag_leave(_this: *mut Target) -> HRESULT {
    S_OK
}

unsafe extern "system" fn drop(this: *mut Target, data: *mut c_void, _keys: u32, pt: POINTL, eff: *mut u32) -> HRESULT {
    let items = unsafe { read(data, true) };
    unsafe {
        (*this).ok.store(0, Ordering::Relaxed);
        *eff = effect(!items.is_empty());
    }
    if !items.is_empty() {
        crate::app::on_drop(&items, POINT { x: pt.x, y: pt.y });
    }
    S_OK
}

fn fmt(cf: u16) -> FORMATETC {
    FORMATETC { cfFormat: cf, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL }
}

fn url_format() -> u16 {
    let name: Vec<u16> = "UniformResourceLocatorW\0".encode_utf16().collect();
    unsafe { windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW(name.as_ptr()) as u16 }
}

/// 讀出拖進來的檔案或網址。full=false 時只檢查有沒有可以播的（拖曳中，判斷游標樣式）
unsafe fn read(data: *mut c_void, full: bool) -> Vec<String> {
    if data.is_null() {
        return Vec::new();
    }
    let vt = unsafe { &**(data as *mut *const DataVtbl) };
    let get = |cf: u16| -> Option<StgMedium> {
        let f = fmt(cf);
        if unsafe { (vt.query_get_data)(data, &f) } != S_OK {
            return None;
        }
        let mut m: StgMedium = unsafe { std::mem::zeroed() };
        (unsafe { (vt.get_data)(data, &f, &mut m) } == S_OK).then_some(m)
    };
    // 1. 檔案
    if let Some(mut m) = get(CF_HDROP) {
        let mut out = Vec::new();
        unsafe {
            let hg = m.h_global;
            let p = GlobalLock(hg);
            if !p.is_null() {
                let hd = p as HDROP;
                let n = DragQueryFileW(hd, 0xFFFF_FFFF, std::ptr::null_mut(), 0);
                for i in 0..n {
                    let len = DragQueryFileW(hd, i, std::ptr::null_mut(), 0);
                    let mut buf = vec![0u16; len as usize + 1];
                    DragQueryFileW(hd, i, buf.as_mut_ptr(), buf.len() as u32);
                    out.push(String::from_utf16_lossy(&buf[..len as usize]));
                }
                GlobalUnlock(hg);
            }
            ReleaseStgMedium(&mut m);
        }
        // 從瀏覽器拖曳時，瀏覽器常會另外附上暫存檔（例如頁面上正在播的廣告影片），
        // 這種情況以網址為準，不要把暫存檔當成要播的檔案
        if !out.is_empty() && !(out.iter().all(|f| is_temp_file(f)) && has_url(&get)) {
            return out;
        }
    }
    // 2. 網址（瀏覽器網址列、連結）、3. 一般文字
    for cf in [url_format(), CF_UNICODETEXT] {
        if let Some(mut m) = get(cf) {
            let text = unsafe {
                let hg = m.h_global;
                let p = GlobalLock(hg) as *const u16;
                let mut s = String::new();
                if !p.is_null() {
                    let mut n = 0;
                    while *p.add(n) != 0 && n < 65536 {
                        n += 1;
                    }
                    s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                    GlobalUnlock(hg);
                }
                ReleaseStgMedium(&mut m);
                s
            };
            let urls = crate::util::extract_urls(&text);
            if !urls.is_empty() {
                return if full { urls } else { vec![String::new()] };
            }
        }
    }
    Vec::new()
}

/// 系統暫存資料夾裡的檔案（瀏覽器拖曳時臨時產生的）
fn is_temp_file(f: &str) -> bool {
    let l = f.to_lowercase().replace('/', "\\");
    let tmp = std::env::temp_dir().to_string_lossy().to_lowercase();
    let tmp = tmp.trim_end_matches('\\');
    (!tmp.is_empty() && l.starts_with(tmp)) || l.contains("\\appdata\\local\\temp\\") || l.contains("\\temp\\")
}

/// 拖曳資料裡有 http(s) 網址
fn has_url(get: &dyn Fn(u16) -> Option<StgMedium>) -> bool {
    let Some(mut m) = get(url_format()) else { return false };
    let text = unsafe {
        let hg = m.h_global;
        let p = GlobalLock(hg) as *const u16;
        let mut s = String::new();
        if !p.is_null() {
            let mut n = 0;
            while *p.add(n) != 0 && n < 65536 {
                n += 1;
            }
            s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            GlobalUnlock(hg);
        }
        ReleaseStgMedium(&mut m);
        s
    };
    !crate::util::extract_urls(&text).is_empty()
}
