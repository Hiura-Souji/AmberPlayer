//! 動畫瘋：訪客（沒登入）和免費會員的播放。廣告照官方的方式看完，這裡不略過。
//!
//! 作法：在內建瀏覽器開官方的播放頁，分級確認、廣告都由官方播放器自己處理，使用者在那個視窗裡看。
//! 官方頁面看完廣告後會向伺服器要正片的位址（video_src.php）；伺服器給了，代表它同意開始播，
//! 這時才把正片接回琥珀影音。本程式不替使用者按任何按鈕，也不送出任何和廣告有關的要求。
//! 沒有登入資料時用暫存的無痕設定檔（關閉就刪除）；免費會員會帶上已儲存的登入資料，畫質和官方網站相同。

use crate::app::hmain;
use crate::bahamut::trace;
use crate::util::*;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, WebResourceResponseReceivedEventHandler, WebResourceResponseViewGetContentCompletedHandler};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerBahaAd";

/// 拿到正片位址（Some）或使用者自己關掉視窗（None）時呼叫，在主執行緒
type DoneFn = Box<dyn FnOnce(Option<String>)>;

/// 官方頁面回報的廣告狀態
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ad {
    /// 還沒開始（或這次不用看）
    None,
    Playing,
    Ended,
}

static HWND_AD: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
    static ON_DONE: RefCell<Option<DoneFn>> = const { RefCell::new(None) };
    static AD: Cell<Ad> = const { Cell::new(Ad::None) };
    /// 這次要播的集數
    static SN: RefCell<String> = const { RefCell::new(String::new()) };
    /// 伺服器已經給的正片位址（廣告還在播的話先放著）
    static PENDING: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn temp_profile() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("amber-bahaad-{}", std::process::id()))
}

pub fn hwnd() -> HWND {
    HWND_AD.load(Ordering::Relaxed) as HWND
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

fn loader_path() -> std::path::PathBuf {
    let d = exe_dir();
    [d.join("WebView2Loader.dll"), d.join("mpv").join("WebView2Loader.dll")].into_iter().find(|p| p.exists()).unwrap_or_else(|| d.join("WebView2Loader.dll"))
}

/// 這個網址是官方頁面回報廣告狀態用的嗎：Some(true)＝廣告播完、Some(false)＝廣告開始
fn ad_report(uri: &str) -> Option<bool> {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    path.ends_with("/ajax/videoCastcishu.php").then(|| query.split('&').any(|p| p == "ad=end"))
}

/// 官方頁面向伺服器要正片位址的要求，而且要的是 sn 這一集（使用者在視窗裡點到別集的不算）
fn is_video_src(uri: &str, sn: &str) -> bool {
    let (path, query) = uri.split_once('?').unwrap_or((uri, ""));
    path.ends_with("/anime/v1/video_src.php") && query.split('&').any(|p| p.strip_prefix("videoSn=") == Some(sn))
}

/// 伺服器給了正片位址、而且官方頁面沒有廣告正在播：可以接回去了
fn ready(ad: Ad, pending: bool) -> bool {
    pending && ad != Ad::Playing
}

fn finish_if_ready() {
    if !ready(AD.with(|a| a.get()), PENDING.with(|p| p.borrow().is_some())) {
        return;
    }
    let src = PENDING.with(|p| p.borrow_mut().take());
    let cb = ON_DONE.with(|c| c.borrow_mut().take());
    trace("廣告視窗：官方頁面已取得正片位址，接回琥珀影音播放");
    let h = hwnd();
    if !h.is_null() {
        // 馬上收掉官方播放器，不然兩邊會同時出聲。現在還在瀏覽器的回呼裡，視窗用訊息關，不直接銷毀
        unsafe {
            ShowWindow(h, SW_HIDE);
            PostMessageW(h, WM_CLOSE, 0, 0);
        }
    }
    if let (Some(cb), Some(src)) = (cb, src) {
        cb(Some(src));
    }
}

fn read_stream(s: &windows::Win32::System::Com::IStream) -> String {
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        let mut n = 0u32;
        let hr = unsafe { s.Read(buf.as_mut_ptr() as *mut c_void, buf.len() as u32, Some(&mut n)) };
        out.extend_from_slice(&buf[..(n as usize).min(buf.len())]);
        if n == 0 || hr.is_err() || out.len() > 4_000_000 {
            break;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// 官方頁面每收到一個回應就會到這裡：只看廣告狀態回報和正片位址這兩種
fn on_response(args: &ICoreWebView2WebResourceResponseReceivedEventArgs) -> windows::core::Result<()> {
    let uri = unsafe {
        let req = args.Request()?;
        let mut u = PWSTR::null();
        req.Uri(&mut u)?;
        take_pwstr(u)
    };
    if let Some(ended) = ad_report(&uri) {
        trace(if ended { "廣告視窗：官方頁面回報廣告播完" } else { "廣告視窗：官方頁面開始播廣告" });
        AD.with(|a| a.set(if ended { Ad::Ended } else { Ad::Playing }));
        finish_if_ready();
    } else if SN.with(|s| is_video_src(&uri, &s.borrow())) {
        let resp = unsafe { args.Response()? };
        let got = WebResourceResponseViewGetContentCompletedHandler::create(Box::new(move |hr, stream| {
            hr?;
            if let Some(s) = stream {
                let body = read_stream(&s);
                match crate::bahamut::main_src_of(&body) {
                    Some(src) => {
                        PENDING.with(|p| *p.borrow_mut() = Some(src));
                        finish_if_ready();
                    }
                    None => trace(&format!("廣告視窗：伺服器還沒給正片位址：{}", body.chars().take(160).collect::<String>())),
                }
            }
            Ok(())
        }));
        unsafe { resp.GetContent(&got)? };
    }
    Ok(())
}

/// 開啟官方播放頁。cookie＝已儲存的登入資料（「a=b; c=d」，免費會員用；空的＝訪客）
pub fn open(sn: &str, title: &str, cookie: &str, on_done: DoneFn) -> Result<(), String> {
    let existing = hwnd();
    if !existing.is_null() {
        // 上一集的視窗還開著：換成這一集
        unsafe {
            DestroyWindow(existing);
        }
    }
    let lib = unsafe { libloading::Library::new(loader_path()) }.map_err(|e| format!("WebView2Loader.dll：{e}"))?;
    type FnCreate = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut c_void, *mut c_void) -> windows::core::HRESULT;
    let create: FnCreate = unsafe { *lib.get::<FnCreate>(b"CreateCoreWebView2EnvironmentWithOptions\0").map_err(|e| e.to_string())? };
    // 載入器在整個程式期間保留
    std::mem::forget(lib);

    let win = unsafe {
        let d = dpi_of(hmain());
        CreateWindowExW(0, w(CLASS).as_ptr(), w(title).as_ptr(), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, sc(1040, d), sc(720, d), hmain(), null_mut(), GetModuleHandleW(null()), null())
    };
    if win.is_null() {
        return Err("CreateWindow".into());
    }
    HWND_AD.store(win as isize, Ordering::Relaxed);
    ON_DONE.with(|c| *c.borrow_mut() = Some(on_done));
    AD.with(|a| a.set(Ad::None));
    PENDING.with(|p| *p.borrow_mut() = None);
    SN.with(|s| *s.borrow_mut() = sn.to_string());
    crate::skin::title_bar(win);
    unsafe {
        crate::skin::center_on_main(win);
        ShowWindow(win, SW_SHOWNORMAL);
    }
    trace(&format!("廣告視窗：開啟 sn={sn}，{}", if cookie.is_empty() { "訪客" } else { "帶登入資料" }));

    let page = crate::bahamut::page_url(sn);
    let cookie = cookie.to_string();
    let _ = std::fs::remove_dir_all(temp_profile());
    let data_dir = w(&temp_profile().to_string_lossy());
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
        hr?;
        let Some(env) = env else { return Ok(()) };
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, controller| {
            hr?;
            let Some(controller) = controller else { return Ok(()) };
            // 還沒建好使用者就關掉視窗了
            if hwnd() != win {
                let _ = unsafe { controller.Close() };
                return Ok(());
            }
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(win, &mut rc);
                controller.SetBounds(windows::Win32::Foundation::RECT { left: 0, top: 0, right: rc.right, bottom: rc.bottom })?;
                let webview = controller.CoreWebView2()?;
                let wv2: ICoreWebView2_2 = webview.cast()?;
                // 免費會員：帶上登入資料，畫質和在官方網站看一樣
                if let Ok(mgr) = wv2.CookieManager() {
                    for kv in cookie.split(';') {
                        let Some((k, v)) = kv.trim().split_once('=') else { continue };
                        let (k, v, d, p) = (w(k.trim()), w(v.trim()), w(".gamer.com.tw"), w("/"));
                        if let Ok(c) = mgr.CreateCookie(PCWSTR(k.as_ptr()), PCWSTR(v.as_ptr()), PCWSTR(d.as_ptr()), PCWSTR(p.as_ptr())) {
                            let _ = mgr.AddOrUpdateCookie(&c);
                        }
                    }
                }
                let mut token = 0i64;
                let seen = WebResourceResponseReceivedEventHandler::create(Box::new(move |_sender, args| {
                    if let Some(a) = args {
                        // 單一回應讀不到不影響其他的
                        let _ = on_response(&a);
                    }
                    Ok(())
                }));
                wv2.add_WebResourceResponseReceived(&seen, &mut token)?;
                let url = w(&page);
                webview.Navigate(PCWSTR(url.as_ptr()))?;
            }
            CONTROLLER.with(|c| *c.borrow_mut() = Some(controller));
            Ok(())
        }));
        unsafe { env.CreateCoreWebView2Controller(windows::Win32::Foundation::HWND(win), &ctrl_handler) }
    }));
    let options = webview2_com::CoreWebView2EnvironmentOptions::default();
    if let Some(p) = crate::appcfg::proxy_hostport() {
        unsafe { options.set_additional_browser_arguments(format!("--proxy-server={p}")) };
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let hr = unsafe { create(PCWSTR::null(), PCWSTR(data_dir.as_ptr()), options.as_raw(), env_handler.as_raw()) };
    if hr.is_err() {
        ON_DONE.with(|c| c.borrow_mut().take());
        unsafe {
            DestroyWindow(win);
        }
        return Err(format!("WebView2：0x{:08X}", hr.0 as u32));
    }
    Ok(())
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            CONTROLLER.with(|c| {
                if let Some(ctrl) = c.borrow().as_ref() {
                    let mut rc: RECT = std::mem::zeroed();
                    GetClientRect(h, &mut rc);
                    let _ = ctrl.SetBounds(windows::Win32::Foundation::RECT { left: 0, top: 0, right: rc.right, bottom: rc.bottom });
                }
            });
            0
        }
        WM_DESTROY => {
            if hwnd() == h {
                HWND_AD.store(0, Ordering::Relaxed);
            }
            if let Some(ctrl) = CONTROLLER.with(|c| c.borrow_mut().take()) {
                let _ = ctrl.Close();
            }
            // 還沒拿到正片就關掉：使用者自己關的
            if let Some(cb) = ON_DONE.with(|c| c.borrow_mut().take()) {
                trace("廣告視窗：還沒看完就關閉了");
                cb(None);
            }
            // 瀏覽器程序關閉需要一點時間，稍後再刪暫存資料夾
            std::thread::spawn(|| {
                for _ in 0..20 {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if !hwnd().is_null() || std::fs::remove_dir_all(temp_profile()).is_ok() || !temp_profile().exists() {
                        break;
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ad_reports() {
        assert_eq!(ad_report("https://ani.gamer.com.tw/ajax/videoCastcishu.php?s=123&sn=53318"), Some(false));
        assert_eq!(ad_report("https://ani.gamer.com.tw/ajax/videoCastcishu.php?s=123&sn=53318&ad=end"), Some(true));
        assert_eq!(ad_report("https://ani.gamer.com.tw/ajax/token.php?adID=1&sn=53318&ad=end"), None);
        let u = "https://api.gamer.com.tw/anime/v1/video_src.php?videoSn=53318&deviceid=abc&deviceTypeUseCases=1";
        assert!(is_video_src(u, "53318"));
        // 別集的、別的 API 都不算
        assert!(!is_video_src(u, "5331") && !is_video_src(u, "53319"));
        assert!(!is_video_src("https://api.gamer.com.tw/anime/v1/video.php?videoSn=53318", "53318"));
    }

    #[test]
    fn hand_over_only_after_ad() {
        // 沒有正片位址不接；廣告還在播不接；廣告播完或這次不用看廣告才接
        assert!(!ready(Ad::None, false) && !ready(Ad::Ended, false));
        assert!(!ready(Ad::Playing, true));
        assert!(ready(Ad::Ended, true) && ready(Ad::None, true));
    }
}
