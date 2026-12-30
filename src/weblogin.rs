//! 內建無痕瀏覽器登入（WebView2，暫存設定檔，關閉即刪除）：在官方登入頁登入（含 reCAPTCHA、兩步驟驗證），
//! 登入後讀取動畫瘋的 Cookie 交給琥珀影音使用。程式本身不接觸密碼。
//! WebView2Loader.dll 放在 AmberPlayer.exe 旁邊；WebView2 執行階段 Windows 11 內建。

use crate::app::hmain;
use crate::util::*;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{take_pwstr, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler, NavigationCompletedEventHandler};
use windows::core::{Interface, PCWSTR, PWSTR};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{COLOR_WINDOW, HBRUSH};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerWebLogin";
/// 一個 Cookie 的完整資料（寫成 yt-dlp 用的 Netscape 格式也需要）
#[derive(Clone, Debug)]
pub struct Cookie {
    pub domain: String,
    pub path: String,
    pub secure: bool,
    pub expires: f64,
    pub name: String,
    pub value: String,
}

/// 要登入的網站
pub struct Login {
    pub title: String,
    pub url: String,
    /// 讀取哪些網址的 Cookie（同名以先讀到的為準）
    pub cookie_urls: Vec<String>,
    /// 出現這個 Cookie 就表示登入完成並自動關閉；None＝使用者自己關閉視窗時儲存
    pub done_cookie: Option<String>,
}

type DoneFn = Box<dyn FnOnce(Vec<Cookie>)>;

/// 無痕：每次用新的暫存資料夾，關閉後刪除，只保留琥珀影音加密保存的 Cookie
fn temp_profile() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("amber-weblogin-{}", std::process::id()))
}

static HWND_WEB: AtomicIsize = AtomicIsize::new(0);

thread_local! {
    static CONTROLLER: RefCell<Option<ICoreWebView2Controller>> = const { RefCell::new(None) };
    static ON_DONE: RefCell<Option<DoneFn>> = const { RefCell::new(None) };
    static LOGIN: RefCell<Option<(Vec<String>, Option<String>)>> = const { RefCell::new(None) };
    /// 關閉視窗前正在讀取 Cookie
    static CLOSING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn hwnd() -> HWND {
    HWND_WEB.load(Ordering::Relaxed) as HWND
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

/// 開啟登入視窗；登入完成時以 Cookie 呼叫 on_done（在主執行緒）
pub fn open(login: Login, on_done: DoneFn) -> Result<(), String> {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            SetForegroundWindow(existing);
        }
        return Ok(());
    }
    let lib = unsafe { libloading::Library::new(loader_path()) }.map_err(|e| format!("WebView2Loader.dll：{e}"))?;
    type FnCreate = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut c_void, *mut c_void) -> windows::core::HRESULT;
    let create: FnCreate = unsafe { *lib.get::<FnCreate>(b"CreateCoreWebView2EnvironmentWithOptions\0").map_err(|e| e.to_string())? };
    // 載入器在整個程式期間保留
    std::mem::forget(lib);

    let win = unsafe {
        let d = dpi_of(hmain());
        CreateWindowExW(
            0,
            w(CLASS).as_ptr(),
            w(&login.title).as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            sc(520, d),
            sc(760, d),
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        )
    };
    if win.is_null() {
        return Err("CreateWindow".into());
    }
    HWND_WEB.store(win as isize, Ordering::Relaxed);
    ON_DONE.with(|c| *c.borrow_mut() = Some(on_done));
    LOGIN.with(|c| *c.borrow_mut() = Some((login.cookie_urls.clone(), login.done_cookie.clone())));
    CLOSING.with(|c| c.set(false));
    let login_url = login.url.clone();
    crate::skin::title_bar(win);
    unsafe {
        crate::skin::center_on_main(win);
        ShowWindow(win, SW_SHOWNORMAL);
    }

    let _ = std::fs::remove_dir_all(temp_profile());
    let data_dir = w(&temp_profile().to_string_lossy());
    let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |hr, env| {
        hr?;
        let Some(env) = env else { return Ok(()) };
        let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |hr, controller| {
            hr?;
            let Some(controller) = controller else { return Ok(()) };
            unsafe {
                let mut rc: RECT = std::mem::zeroed();
                GetClientRect(win, &mut rc);
                controller.SetBounds(windows::Win32::Foundation::RECT { left: 0, top: 0, right: rc.right, bottom: rc.bottom })?;
                let webview = controller.CoreWebView2()?;
                let mut token = 0i64;
                let nav = NavigationCompletedEventHandler::create(Box::new(move |sender, _args| {
                    if let Some(wv) = sender {
                        check_cookies(&wv);
                    }
                    Ok(())
                }));
                webview.add_NavigationCompleted(&nav, &mut token)?;
                let url = w(&login_url);
                webview.Navigate(PCWSTR(url.as_ptr()))?;
            }
            CONTROLLER.with(|c| *c.borrow_mut() = Some(controller));
            Ok(())
        }));
        unsafe { env.CreateCoreWebView2Controller(windows::Win32::Foundation::HWND(win), &ctrl_handler) }
    }));
    // 代理伺服器：交給 WebView2（Chromium）的 --proxy-server
    let options = webview2_com::CoreWebView2EnvironmentOptions::default();
    if let Some(p) = crate::appcfg::proxy_hostport() {
        unsafe { options.set_additional_browser_arguments(format!("--proxy-server={p}")) };
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let hr = unsafe { create(PCWSTR::null(), PCWSTR(data_dir.as_ptr()), options.as_raw(), env_handler.as_raw()) };
    if hr.is_err() {
        unsafe {
            DestroyWindow(win);
        }
        return Err(format!("WebView2：0x{:08X}", hr.0 as u32));
    }
    Ok(())
}

/// 每次頁面載入完成就檢查是否已登入
fn check_cookies(wv: &ICoreWebView2) {
    let Ok(wv2) = wv.cast::<ICoreWebView2_2>() else { return };
    let Ok(mgr) = (unsafe { wv2.CookieManager() }) else { return };
    collect(mgr, 0, Vec::new(), false);
}

fn finish(cookies: Vec<Cookie>) {
    let cb = ON_DONE.with(|c| c.borrow_mut().take());
    if let Some(cb) = cb {
        cb(cookies);
    }
}

/// 依序讀取各網址的 Cookie 並合併；closing＝使用者正在關閉視窗（讀完就儲存並關閉）
fn collect(mgr: ICoreWebView2CookieManager, idx: usize, mut acc: Vec<Cookie>, closing: bool) {
    let (urls, done) = LOGIN.with(|c| c.borrow().clone()).unwrap_or_default();
    if idx >= urls.len() {
        let logged = match &done {
            Some(name) => acc.iter().any(|c| c.name == *name),
            None => closing && !acc.is_empty(),
        };
        if logged {
            finish(acc);
            if !closing {
                let h = hwnd();
                if !h.is_null() {
                    unsafe {
                        PostMessageW(h, WM_CLOSE, 0, 0);
                    }
                }
            }
        }
        if closing {
            // 這裡是在 WebView2 的回呼裡面：不能直接銷毀視窗（WM_DESTROY 會關掉控制器，回呼返回後 WebView2
            // 還會用到已經釋放的東西，之後一有視窗訊息就當掉）。改成再送一次 WM_CLOSE，等回呼結束後才關
            let h = hwnd();
            if !h.is_null() {
                unsafe {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
            }
        }
        return;
    }
    let mgr2 = mgr.clone();
    let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
        hr?;
        if let Some(list) = list {
            let mut n = 0u32;
            unsafe { list.Count(&mut n)? };
            for i in 0..n {
                let c = unsafe { list.GetValueAtIndex(i)? };
                let (mut name, mut value, mut domain, mut path) = (PWSTR::null(), PWSTR::null(), PWSTR::null(), PWSTR::null());
                let mut secure = windows::core::BOOL(0);
                let mut expires = 0f64;
                unsafe {
                    c.Name(&mut name)?;
                    c.Value(&mut value)?;
                    c.Domain(&mut domain)?;
                    c.Path(&mut path)?;
                    let _ = c.IsSecure(&mut secure);
                    let _ = c.Expires(&mut expires);
                }
                let ck = Cookie { name: take_pwstr(name), value: take_pwstr(value), domain: take_pwstr(domain), path: take_pwstr(path), secure: secure.as_bool(), expires };
                if !acc.iter().any(|x| x.name == ck.name && x.domain == ck.domain) {
                    acc.push(ck);
                }
            }
        }
        collect(mgr2, idx + 1, acc, closing);
        Ok(())
    }));
    let url = w(&urls[idx]);
    let _ = unsafe { mgr.GetCookies(PCWSTR(url.as_ptr()), &handler) };
}

/// Cookie 轉成 HTTP 標頭用的字串（同名只取第一個）
pub fn header_of(cookies: &[Cookie]) -> String {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for c in cookies {
        if !seen.contains(&c.name) {
            seen.push(c.name.clone());
            out.push(format!("{}={}", c.name, c.value));
        }
    }
    out.join("; ")
}

/// 清除內建瀏覽器的登入資料（登出用）
pub fn clear_profile() {
    let _ = std::fs::remove_dir_all(temp_profile());
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // 關閉前先讀一次 Cookie（沒有自動判斷登入完成的網站，在這時候儲存）；
        // 讀完會再收到一次 WM_CLOSE（那時 CLOSING 已經是 true），走預設處理把視窗關掉
        WM_CLOSE if !CLOSING.with(|c| c.get()) => {
            let pending = ON_DONE.with(|c| c.borrow().is_some());
            let wv = CONTROLLER.with(|c| c.borrow().as_ref().and_then(|ctrl| ctrl.CoreWebView2().ok()));
            match (pending, wv) {
                (true, Some(wv)) => {
                    CLOSING.with(|c| c.set(true));
                    if let Some(mgr) = wv.cast::<ICoreWebView2_2>().ok().and_then(|w2| w2.CookieManager().ok()) {
                        collect(mgr, 0, Vec::new(), true);
                    } else {
                        DestroyWindow(h);
                    }
                }
                _ => {
                    DestroyWindow(h);
                }
            }
            0
        }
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
            if let Some(ctrl) = CONTROLLER.with(|c| c.borrow_mut().take()) {
                let _ = ctrl.Close();
            }
            ON_DONE.with(|c| c.borrow_mut().take());
            HWND_WEB.store(0, Ordering::Relaxed);
            // 瀏覽器程序關閉需要一點時間，稍後再刪暫存資料夾
            std::thread::spawn(|| {
                for _ in 0..20 {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if std::fs::remove_dir_all(temp_profile()).is_ok() || !temp_profile().exists() {
                        break;
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}
