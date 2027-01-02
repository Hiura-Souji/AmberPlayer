//! 主視窗：嵌入 mpv、版面配置、全螢幕、檔案開啟、mpv 事件處理。
//!
//! 重入安全原則：持有 STATE 借用時，絕不呼叫會同步送訊息的 API
//! （SetWindowPos、ShowWindow、MessageBox、TrackPopupMenu、SetWindowText…）。

use crate::bar::{self, BarUi};
use crate::mpv::{Event, Mpv, Node};
use crate::util::*;
use crate::lang::{tr, trf};
use crate::{appcfg, assoc, conf, lang, menu, playlist, settings, theme};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const DOWNLOAD_URL: &str = "https://github.com/shinchiro/mpv-winbuild-cmake/releases";

pub const WM_MPV_WAKEUP: u32 = WM_APP + 1;
pub const WM_APP_TERMINATED: u32 = WM_APP + 2;
/// 動畫瘋背景工作完成（wParam 0＝集數清單在 lParam；1＝需要登入；2＝非付費會員）
pub const WM_APP_BAHAMUT: u32 = WM_APP + 40;
/// 主視窗外框被換成舊式外框時，修復（見 check_frame）
const WM_APP_FRAME: u32 = WM_APP + 45;

const MAIN_CLASS: &str = "AmberPlayerMain";
const VIDEO_CLASS: &str = "AmberPlayerVideo";
const TIMER_FSBAR: usize = 1;
const TIMER_CLOSE: usize = 2;
const TIMER_CURSOR: usize = 3;
const TIMER_PLAYLIST: usize = 4;
/// 關閉保險：開始關閉後 15 秒仍未完成，就結束視窗（含派送與清理，保證 20 秒內退出）。
/// 播放核心通知結束以後改成只再等 FORCE_QUIT_AFTER_SHUTDOWN_MS
const TIMER_FORCE_QUIT: usize = 5;
/// 網址解析中：每 100ms 重畫「正在解析網址…」
const TIMER_URL_LOAD: usize = 6;
const FORCE_QUIT_MS: u32 = 15_000;
/// 播放核心已經通知結束（播放位置這時已經存好）之後，最多再等這麼久讓它釋放資源。
/// 正常是幾毫秒到一兩秒；卡住的話（實際遇過卡超過 12 秒）不值得讓程序一直留著、檔案一直被占用
const FORCE_QUIT_AFTER_SHUTDOWN_MS: u32 = 5_000;
const TIMER_MPV_RETRY: usize = 0x4D50;

pub static MAIN: AtomicIsize = AtomicIsize::new(0);
pub static VIDEO: AtomicIsize = AtomicIsize::new(0);
pub static BAR: AtomicIsize = AtomicIsize::new(0);
/// 目前是否已套用全螢幕版面
static FS: AtomicBool = AtomicBool::new(false);
/// mpv 的 border=no：無邊框視窗（保留縮放、Aero Snap、陰影）
static BORDERLESS: AtomicBool = AtomicBool::new(false);
/// 影片長寬比（f64 bits），縮放視窗時保持比例用
static ASPECT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 全螢幕時控制列是否顯示
static FS_BAR: AtomicBool = AtomicBool::new(false);
static FRAME_TICK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static TERMINATING: AtomicBool = AtomicBool::new(false);

static MPV: OnceLock<Mpv> = OnceLock::new();

pub fn mpv() -> &'static Mpv {
    MPV.get().expect("mpv 尚未初始化")
}

/// 播放核心已初始化才回傳（啟動早期也能安全呼叫）
pub fn try_mpv() -> Option<&'static Mpv> {
    MPV.get()
}

pub fn hmain() -> HWND {
    MAIN.load(Ordering::Relaxed) as HWND
}

pub fn hvideo() -> HWND {
    VIDEO.load(Ordering::Relaxed) as HWND
}

pub fn hbar() -> HWND {
    BAR.load(Ordering::Relaxed) as HWND
}


pub struct State {
    pub time: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub mute: bool,
    pub speed: f64,
    pub loop_file: bool,
    pub loop_list: bool,
    pub title: String,
    pub idle: bool,
    pub resized: bool,
    pub closing: bool,
    force_quit_armed: bool,
    pub prev_style: isize,
    pub prev_place: WINDOWPLACEMENT,
    pub bar: BarUi,
}

thread_local! {
    pub static STATE: RefCell<State> = RefCell::new(State {
        time: 0.0,
        duration: 0.0,
        paused: false,
        volume: 100.0,
        mute: false,
        speed: 1.0,
        loop_file: false,
        loop_list: false,
        title: String::new(),
        idle: true,
        resized: false,
        closing: false,
        force_quit_armed: false,
        prev_style: 0,
        prev_place: unsafe { std::mem::zeroed() },
        bar: BarUi::default(),
    });
}

/// 短暫借用狀態；函式內不可呼叫會同步送訊息的 API
pub fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

unsafe extern "C" fn wakeup_cb(_: *mut std::ffi::c_void) {
    PostMessageW(hmain(), WM_MPV_WAKEUP, 0, 0);
}

fn register_class(hinst: HINSTANCE, name: &str, proc: WNDPROC, bg: HBRUSH, style: u32) {
    let cls = w(name);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: style as _,
            lpfnWndProc: proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: bg,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
    }
}

pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        // 資料夾選擇視窗需要 COM
        windows_sys::Win32::System::Com::CoInitializeEx(null(), windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED as u32);
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES | ICC_BAR_CLASSES,
        };
        InitCommonControlsEx(&icc);
    }
    conf::ensure_defaults();
    lang::set(&appcfg::get().lang);
    theme::ensure_sample();
    theme::set(&appcfg::get().theme);
    crate::bar::load_bar_prefs();
    crate::util::set_ui_font(&appcfg::ext("ui_font", ""), appcfg::ext("ui_scale", "100").parse().unwrap_or(100));
    crate::skin::set_app_mode();
    playlist::init_visible();

    // 命令列：檔案路徑，--enqueue 表示加入播放清單而不是立即播放
    // 也接受和 mpv.exe 相同的選項，例如 AmberPlayer.exe --fullscreen --sub-file=a.ass movie.mkv
    let mut raw: Vec<String> = std::env::args().skip(1).collect();
    // --new-window：「開新的播放器視窗」用，不交給已開啟的視窗
    let force_new = raw.iter().any(|a| a == "--new-window");
    raw.retain(|a| a != "--new-window");
    let (cli_opts, args, enqueue) = parse_cmdline(&raw);

    // 單一執行個體：已有播放器開著就把檔案交給它（帶 mpv 選項時開新視窗，選項才會生效）；
    // 沒帶檔案時（再點一次程式圖示）直接把原本的視窗帶到前面，不多開
    if !force_new && cli_opts.is_empty() && appcfg::get().single_instance {
        if !args.is_empty() && send_to_existing(&args, enqueue) {
            return;
        }
        if args.is_empty() && activate_existing() {
            return;
        }
        // 另一個琥珀影音還在啟動（電腦很忙時可能要幾十秒，主視窗還沒建立）：等它，不要再開一個
        if crate::splash::wait_for_other(|| !find_live().is_null()) {
            if !args.is_empty() && send_to_existing(&args, enqueue) {
                return;
            }
            if args.is_empty() && activate_existing() {
                return;
            }
        }
    }
    // 從這裡開始是真的要啟動：宣告「正在啟動」，並準備好啟動太久時要顯示的小視窗
    crate::splash::claim();
    crate::splash::start();
    // 測試用：模擬載入播放核心卡住（ini 寫 test_slow_start=毫秒）
    if let Ok(ms) = appcfg::ext("test_slow_start", "").parse::<u64>() {
        std::thread::sleep(std::time::Duration::from_millis(ms.min(120_000)));
    }

    // 待機畫面要用的字先在背景準備（和下面載入播放核心同時進行），視窗才不用等它。
    // 直接開檔案的時候看不到待機畫面，不用準備
    if args.is_empty() {
        crate::idle::prewarm();
    }
    // 顯示卡偵測也先在背景做（後面設定播放核心選項時要用，到時候直接拿結果）
    let _ = std::thread::Builder::new().name("hw".into()).spawn(|| {
        crate::hw::get();
    });

    // 一鍵更新下載好的新版 libmpv 在載入前換上
    start_watchdog();
    HEARTBEAT.store(unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() }.max(1), Ordering::Relaxed);
    step("apply_pending");
    crate::update::apply_pending();
    crate::update::cleanup_old_exe();
    step("vsynth_env");
    crate::vsynth::init_env();
    step("mpv_load");
    // 系統沒有 Vulkan 執行元件時，先載入隨程式附的那一份（libmpv 一定要它）
    crate::repair::preload_vulkan();
    crate::repair::self_test();
    let first = if crate::repair::test_cause().is_some() { Err("test".to_string()) } else { Mpv::load() };
    let m = match first {
        Ok(m) => m,
        Err(e) => {
            // 找出原因；少了 Vulkan 執行元件、libmpv 不見或不完整時，問過使用者後下載補上，再載入一次
            step("mpv_repair");
            crate::splash::done();
            if !crate::repair::on_load_failed(&e) {
                return;
            }
            match Mpv::load() {
                Ok(m) => m,
                Err(e2) => {
                    msgbox(null_mut(), &trf("app.err_load", &[&e2, DOWNLOAD_URL]), MB_ICONERROR);
                    return;
                }
            }
        }
    };

    unsafe {
        let hinst = GetModuleHandleW(null());
        let black = GetStockObject(BLACK_BRUSH) as HBRUSH;
        register_class(hinst, MAIN_CLASS, Some(main_proc), black, 0);
        register_class(hinst, VIDEO_CLASS, Some(video_proc), black, CS_DBLCLKS);
        bar::register(hinst);
        playlist::register(hinst);
        crate::side::register(hinst);
        crate::palette::register(hinst);
        crate::welcome::register(hinst);
        crate::about::register(hinst);
        crate::mascot::register(hinst);
        crate::cleanup::register(hinst);
        settings::register(hinst);
        crate::netui::register(hinst);
        crate::dlna::register(hinst);
        crate::adjust::register(hinst);
        crate::prefs::register(hinst);
        crate::bahamut::register(hinst);
        crate::weblogin::register(hinst);
        crate::update::register(hinst);
        crate::extras::register(hinst);
        crate::feats::register(hinst);
        crate::infocard::register(hinst);
        crate::more::register(hinst);
        crate::themelib::register(hinst);
        crate::keys::register(hinst);
        crate::subdl::register(hinst);
        crate::dl::register(hinst);
        crate::bahaad::register(hinst);
        crate::libui::register(hinst);
        crate::subfonts::register(hinst);
        crate::subtime::register(hinst);
        crate::barbtns::register(hinst);
        crate::fontorg::register(hinst);
        assoc::register_class(hinst);

        step("taskbar");
        crate::taskbar::init();
        let sdpi = GetDpiForSystem();
        let (cw, ch) = (sc(960, sdpi), sc(600, sdpi));
        let title = w(&app_name());
        let cls = w(MAIN_CLASS);
        let main = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            cw,
            ch,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        MAIN.store(main as isize, Ordering::Relaxed);
        // 主視窗有了：之後再開的琥珀影音找得到它，不用再等
        crate::splash::release();

        let vcls = w(VIDEO_CLASS);
        let video = CreateWindowExW(
            0,
            vcls.as_ptr(),
            null(),
            WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            10,
            10,
            main,
            null_mut(),
            hinst,
            null(),
        );
        VIDEO.store(video as isize, Ordering::Relaxed);
        let barw = bar::create(main, hinst);
        BAR.store(barw as isize, Ordering::Relaxed);
        playlist::create(main, hinst);
        crate::side::create(main, hinst);
        apply_theme_window(main);
        crate::appicon::refresh();
        crate::macframe::attach(main, true);
        step("placement");
        restore_placement(main);
        DragAcceptFiles(main, 1);
        // 網址列的網址、網頁上的連結、文字拖進來也能播（WM_DROPFILES 只收檔案）
        crate::droptarget::register(main);

        // mpv 初始化前的選項
        let cfg = appcfg::mpv_config_dir();
        step("options");
        add_tool_paths(&cfg);
        let _ = m.set_option("wid", &(video as isize as i64).to_string());
        let _ = m.set_option("config-dir", &cfg.to_string_lossy());
        let _ = m.set_option("config", "yes");
        // 快取統一放 _cache（mpv.conf 有寫的以 mpv.conf 為準）；舊的 cache、watch_later 併進來
        let _ = m.set_option("gpu-shader-cache-dir", "~~/_cache/shader");
        let _ = m.set_option("icc-cache-dir", "~~/_cache/icc");
        let _ = m.set_option("watch-later-dir", "~~/_cache/watch_later");
        // 字型資料夾先指到「用得到的字型」：要在腳本載入之前設好，有些腳本（例如 auto_sub_fonts_dir.lua）
        // 會記住一開始的值、每次開檔換回去
        crate::leanfonts::pre_init(&m);
        // 只整理琥珀影音自己的設定資料夾；外部 mpv 設定資料夾（例如 G:\mpv）不去動
        if cfg == crate::util::config_dir() {
            merge_old_cache(&cfg);
        }
        let _ = m.set_option("input-default-bindings", "yes");
        let _ = m.set_option("input-vo-keyboard", "yes");
        let _ = m.set_option("input-media-keys", "yes");
        let _ = m.set_option("idle", "yes");
        let _ = m.set_option("terminal", "no");
        if appcfg::get().builtin_thumbs {
            // uosc 改向琥珀影音內建縮圖要求；停用 thumb_engine（它需要 mpv.exe）
            let _ = m.set_option("script-opts-append", &format!("uosc-thumbnail_provider={}", crate::thumb::PROVIDER));
            let _ = m.set_option("script-opts-append", "thumb_engine-load=no");
        }
        // 代理伺服器：mpv 串流與 yt-dlp 都走它
        if let Some(p) = appcfg::proxy_url() {
            let _ = m.set_option("http-proxy", &p);
            let _ = m.set_option("ytdl-raw-options-append", &format!("proxy={p}"));
        }
        // 資料夾版 yt-dlp（不用每次解壓，啟動快很多）
        let ydir = exe_dir().join("yt-dlp").join("yt-dlp.exe");
        if ydir.exists() {
            let _ = m.set_option("script-opts-append", &format!("ytdl_hook-ytdl_path={}", ydir.display()));
        }
        // 影音網站登入（B站等）的 Cookie 交給 yt-dlp
        // 同資料夾的影片自動加入播放清單（PotPlayer 的行為）
        if appcfg::ext_on("folder_playlist", true) {
            let _ = m.set_option("autocreate-playlist", "filter");
            let _ = m.set_option("directory-filter-types", "video,audio");
        }
        // 不使用 uosc：只載入 uosc 以外的腳本，右鍵、控制列都用琥珀影音自己的
        if !appcfg::ext_on("use_uosc", false) {
            let sd = cfg.join("scripts");
            if sd.join("uosc").exists() {
                let _ = m.set_option("load-scripts", "no");
                let mut list: Vec<String> = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&sd) {
                    for e in rd.flatten() {
                        let p = e.path();
                        let name = e.file_name().to_string_lossy().to_lowercase();
                        if name == "uosc" || name == "thumb_engine" || name.starts_with('.') {
                            continue;
                        }
                        let ok = if p.is_dir() { p.join("main.lua").exists() || p.join("main.js").exists() } else { name.ends_with(".lua") || name.ends_with(".js") };
                        if ok {
                            list.push(p.to_string_lossy().into_owned());
                        }
                    }
                }
                // 路徑清單在 Windows 用分號分隔
                if !list.is_empty() {
                    let _ = m.set_option("scripts", &list.join(";"));
                }
                NO_UOSC.store(true, Ordering::Relaxed);
            }
        }
        step("sites");
        crate::sites::init_options(&m);
        // 依這台電腦的顯示卡、HDR、聲音裝置自動設定（mpv.conf 有寫的以使用者為準）
        step("hw");
        crate::hw::apply_startup(&m);
        // 命令列的 mpv 選項最後設定，優先權最高
        let mut bad = Vec::new();
        for (k, v) in &cli_opts {
            if let Err(e) = m.set_option(k, v) {
                bad.push(format!("--{k}={v}：{e}"));
            }
        }
        // 選項寫錯不用對話框擋住啟動：這時主視窗還沒顯示，對話框會被蓋住，看起來像程式沒有反應。
        // 改成視窗出來後在待機畫面和影片上提示
        if !bad.is_empty() {
            let text = bad.join("\n");
            crate::playerr::set_banner(format!("⚠  {}", tr("app.bad_cli")), text.clone());
            if let Ok(mut g) = BAD_CLI.lock() {
                *g = Some(format!("⚠ {}\n{text}", tr("app.bad_cli")));
            }
        }
        step("mpv_initialize");
        if let Err(e) = m.initialize() {
            crate::splash::done();
            msgbox(main, &trf("app.err_init", &[&e]), MB_ICONERROR);
            return;
        }
        step("observe");
        let _ = MPV.set(m);
        let m = mpv();
        // 原盤選單、音訊直通模式（舊版核心沒有的選項會自動略過）
        crate::disc::apply_option();
        crate::passthru::apply();
        if let Some(cp) = m.get_str("sub-codepage").and_then(|v| modern_codepage(&v)) {
            let _ = m.set_prop("sub-codepage", &cp);
        }
        // 字型改版後名稱帶版本號的（jf open 粉圓）：舊名稱找不到時改用附的那一版
        crate::subfonts::fix_renamed_fonts();
        for (i, p) in ["time-pos", "duration", "pause", "volume", "mute", "media-title", "fullscreen", "ontop", "idle-active", "playlist", "border", "window-scale", "window-maximized", "window-minimized", "speed", "loop-file", "loop-playlist", "stream-record", "audio-params", "eof-reached", "chapter", "sub-text", "chapter-list", "disc-menu-active", "sid", "input-ime", "audio-device", "audio-device-list", "user-data/mpv/console/open"]
            .iter()
            .enumerate()
        {
            if *p == "playlist" || *p == "sid" || *p == "audio-device-list" {
                m.observe_change(i as u64 + 1, p);
            } else {
                m.observe(i as u64 + 1, p);
            }
        }
        m.set_wakeup(wakeup_cb);
        // 記住使用者在選單切換的邊框（mpv.conf 的 border=no 不會每次都蓋回去）
        let b = appcfg::ext("border", "");
        if b == "yes" || b == "no" {
            let _ = mpv().set_prop("border", &b);
        }
        step("keybinds");
        add_rs_keybinds();
        step("restore_volume");
        crate::feats::restore_volume();
        crate::adjust::apply_saved();
        crate::hpeq::apply_saved();
        crate::audiofx::apply();
        crate::subdl::apply_layout();
        crate::feats::apply_margin();
        step("remote");
        crate::remote::init();
        step("iptv");
        crate::iptv::init();
        // 字型索引（背景），供字幕字型自動載入與字型檢查
        step("fontidx");
        crate::fontidx::init();
        // 只把用得到的字型交給 libass（其餘留在 fonts 資料夾，用到才載入）
        crate::leanfonts::apply();
        // 播放器視窗關掉輸入法，快捷鍵才不會被中文輸入法攔走
        crate::input::ime_sync();
        // AI 操作接口（設定有開才會接受連線）
        crate::aictl::sync();
        // 音訊裝置清單先在背景問好（右鍵選單要用，現問會頓一下）
        crate::extras::warm_audio_devices();
        crate::tracks::register_hook();
        crate::bahamut::register_hook();
        // 警告也記下來，播放失敗時判斷原因用（不會直接顯示）
        m.request_log("warn");
        SetTimer(main, TIMER_CURSOR, 250, None);
        if appcfg::get().builtin_thumbs {
            crate::thumb::start();
        }
        init_custom_title();
        step("geometry");
        apply_geometry(main);

        // 顯示前先套用 mpv.conf 的 border，避免先出現標題列再消失
        apply_border(mpv().get_str("options/border").as_deref() == Some("no"));
        step("layout");
        layout();
        // 先用 DWM 隱藏，整個視窗（待機畫面、控制列）畫好後再一次顯示，開啟時不會有空白框或殘影
        let on: i32 = 1;
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(main, 3, &on as *const _ as *const _, 4);
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(main, 13, &on as *const _ as *const _, 4);
        crate::more::apply_opacity();
        step("showwindow");
        ShowWindow(main, if START_MAXIMIZED.load(Ordering::Relaxed) { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        crate::skin::reveal_later(main);
        step("after_reveal");
        // 第一次執行：歡迎設定（語言、外觀、自動調整、檔案關聯）
        crate::welcome::maybe_show();
        crate::update::startup_check();
        if crate::recent::private() {
            crate::recent::apply_private();
        }
        crate::update::ensure_files();

        if !args.is_empty() {
            load_files_mode(&args, enqueue);
        }

        let mut msg: MSG = std::mem::zeroed();
        'msgloop: while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            HEARTBEAT.store(windows_sys::Win32::System::SystemInformation::GetTickCount().max(1), Ordering::Relaxed);
            LAST_MSG.store(msg.message, Ordering::Relaxed);
            step("loop");
            // 快捷鍵設定視窗擷取按鍵中
            if crate::keys::pre_translate(&msg) {
                continue;
            }
            // 內建文字編輯器：Ctrl+S、Ctrl+F、F3
            if crate::textedit::pre_translate(&msg) {
                continue;
            }
            let s = settings::hwnd();
            if !s.is_null() && IsDialogMessageW(s, &msg) != 0 {
                continue;
            }
            let a = assoc::hwnd();
            if !a.is_null() && IsDialogMessageW(a, &msg) != 0 {
                continue;
            }
            let u = crate::netui::url_hwnd();
            if !u.is_null() && IsDialogMessageW(u, &msg) != 0 {
                continue;
            }
            let d = crate::dlna::hwnd();
            if !d.is_null() && IsDialogMessageW(d, &msg) != 0 {
                continue;
            }
            let bh = crate::bahamut::hwnd();
            if !bh.is_null() && IsDialogMessageW(bh, &msg) != 0 {
                continue;
            }
            let pf = crate::prefs::hwnd();
            if !pf.is_null() && IsDialogMessageW(pf, &msg) != 0 {
                continue;
            }
            let j = crate::adjust::hwnd();
            if !j.is_null() && IsDialogMessageW(j, &msg) != 0 {
                continue;
            }
            for dlg in [crate::listedit::words_hwnd(), crate::listedit::places_hwnd(), crate::extras::jump_hwnd(), crate::update::hwnd(), crate::infocard::hwnd(), crate::keys::hwnd(), crate::subdl::hwnd(), crate::subfonts::hwnd(), crate::subtime::hwnd(), crate::fontorg::hwnd(), crate::feats::text_hwnd(), crate::more::list_hwnd(), crate::more::input_hwnd(), crate::welcome::hwnd(), crate::about::hwnd(), crate::cleanup::hwnd(), crate::dl::hwnd()] {
                if !dlg.is_null() && IsDialogMessageW(dlg, &msg) != 0 {
                    continue 'msgloop;
                }
            }
            if crate::input::pre_translate(&msg) {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    // 保險：若 mpv 還在就同步關閉
    let h = mpv().take_handle();
    mpv().destroy_handle(h);
}

/// 依視窗大小配置影片區與控制列
/// 播放清單目前佔的寬度（沒打開或全螢幕時是 0）；w＝主視窗寬度
pub fn panel_width(w: i32, d: u32) -> i32 {
    if playlist::visible() && !FS.load(Ordering::Relaxed) {
        playlist::width(d).min((w - sc(240, d)).max(0))
    } else {
        0
    }
}

pub fn layout() {
    let h = hmain();
    if h.is_null() {
        return;
    }
    unsafe {
        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(h, &mut rc);
        let (w, ht) = (rc.right, rc.bottom);
        let d = dpi_of(h);
        let bh = bar::height(d);
        let fs = FS.load(Ordering::Relaxed);
        let cfg = appcfg::get();
        let bar_on = cfg.show_bar && !MINI.load(Ordering::Relaxed);
        // 懸浮：使用者選擇懸浮，或全螢幕（全螢幕時控制列出現不會擠壓影片）
        let overlay = bar_on && (fs || cfg.bar_float);
        set_bar_mode(overlay);
        let show_bar = bar_on && !overlay;
        let show_pl = playlist::visible() && !fs;
        let pw = panel_width(w, d);
        let lw = w - pw;
        let vh = if show_bar { (ht - bh).max(0) } else { ht };
        // Modern X 左側工具列：停靠時佔影片左邊一條（懸浮時另外浮在影片上）
        let side_on = bar_on && crate::side::enabled();
        crate::side::set_overlay(overlay);
        let sw = if side_on && !overlay { crate::side::dock_width(d).min(lw / 4) } else { 0 };
        // 一次搬完所有子視窗，避免一塊一塊重畫造成的撕裂感
        let pl = playlist::hwnd();
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS;
        let mut dwp = BeginDeferWindowPos(4);
        let mut put = |hw: HWND, x: i32, y: i32, cx: i32, cy: i32, show: bool| {
            let f = flags | if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE };
            if !dwp.is_null() {
                dwp = DeferWindowPos(dwp, hw, null_mut(), x, y, cx, cy, f);
            } else {
                SetWindowPos(hw, null_mut(), x, y, cx, cy, f);
            }
        };
        put(hvideo(), sw, 0, lw - sw, vh, true);
        if !overlay {
            put(crate::side::hwnd(), 0, 0, sw, vh, sw > 0);
        } else if !side_on {
            crate::side::show_overlay(false, true);
        }
        if !overlay {
            put(hbar(), 0, ht - bh, lw, bh, show_bar);
        }
        put(pl, lw, 0, pw, ht, show_pl);
        if !dwp.is_null() {
            EndDeferWindowPos(dwp);
        }
        if overlay {
            position_overlay();
        }
        if console_open() {
            console_margins();
        }
        // 控制列和待機畫面的版面依寬度計算，縮小時也要整個重畫
        InvalidateRect(hbar(), null(), 0);
        InvalidateRect(hvideo(), null(), 0);
        crate::side::refresh();
        if show_pl {
            playlist::refresh();
        }
    }
}

/// 視窗模式開關播放清單時，把視窗加寬／縮窄面板寬度；做不到（最大化、全螢幕、螢幕放不下）回傳 false
pub fn resize_for_panel(show: bool) -> bool {
    let h = hmain();
    if FS.load(Ordering::Relaxed) || unsafe { IsZoomed(h) } != 0 {
        return false;
    }
    unsafe {
        let d = dpi_of(h);
        let pw = playlist::width(d);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let cur_w = r.right - r.left;
        let new_w = if show { cur_w + pw } else { cur_w - pw };
        if new_w > wa.right - wa.left || new_w < sc(400, d) {
            return false;
        }
        // 往右放不下就整個往左移
        let x = if r.left + new_w > wa.right { wa.right - new_w } else { r.left };
        SetWindowPos(h, null_mut(), x, r.top, new_w, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
    }
    true
}

/// 標題列配色（Windows 11 可自訂標題列顏色，Windows 10 只套用深色模式）
fn apply_theme_window(h: HWND) {
    let c = theme::cur();
    unsafe {
        let dark: i32 = c.dark as i32;
        DwmSetWindowAttribute(h, 20, &dark as *const _ as *const _, 4);
        let cap: u32 = c.bar_bg;
        DwmSetWindowAttribute(h, 35, &cap as *const _ as *const _, 4);
        let txt: u32 = c.bar_text;
        DwmSetWindowAttribute(h, 36, &txt as *const _ as *const _, 4);
    }
}

/// 切換佈景主題並重繪所有區塊
pub fn set_theme(id: &str) {
    theme::set(id);
    appcfg::update(|c| c.theme = theme::cur_id());
    crate::music::refresh();
    if !theme::cur().glass && !crate::music::active() {
        crate::glass::release();
    }
    crate::skin::set_app_mode();
    apply_theme_window(hmain());
    crate::appicon::refresh();
    crate::macframe::refresh_all();
    crate::macframe::attach(hmain(), true);
    crate::macframe::ensure_native(hmain());
    crate::skin::theme_scrollbars(playlist::hwnd());
    // 開著的媒體資訊等視窗也換配色
    let tw = crate::feats::text_hwnd();
    if !tw.is_null() {
        crate::skin::apply(tw);
    }
    let iw = crate::infocard::hwnd();
    if !iw.is_null() {
        crate::skin::apply(iw);
        crate::skin::theme_scrollbars(iw);
    }
    // 不同主題的控制列高度不同
    layout();
    unsafe {
        for hw in [hbar(), hvideo(), playlist::hwnd()] {
            InvalidateRect(hw, null(), 1);
        }
        SetWindowPos(hmain(), null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    // 新主題的下一張圖（人物或下一個場景）等畫面出來後先讀好
    crate::mascot::schedule_preload(900);
}

/// 即時切換介面語言
pub fn set_language(code: &str) {
    lang::set(code);
    appcfg::update(|c| c.lang = code.to_string());
    // 主題名稱也來自語言檔
    theme::set(&theme::cur_id());
    settings::close();
    crate::barbtns::close();
    unsafe {
        for hw in [hbar(), hvideo(), playlist::hwnd()] {
            InvalidateRect(hw, null(), 1);
        }
    }
}

pub fn invalidate_bar() {
    unsafe {
        InvalidateRect(hbar(), null(), 0);
    }
}

fn apply_fullscreen(on: bool) {
    if FS.load(Ordering::Relaxed) == on {
        return;
    }
    let h = hmain();
    unsafe {
        if on {
            let style = GetWindowLongPtrW(h, GWL_STYLE);
            let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
            wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
            GetWindowPlacement(h, &mut wp);
            with_state(|s| {
                s.prev_style = style;
                s.prev_place = wp;
            });
            FS.store(true, Ordering::Relaxed);
            FS_BAR.store(false, Ordering::Relaxed);
            let mon = crate::feats::fs_monitor().unwrap_or_else(|| MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST));
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(mon, &mut mi);
            let r = mi.rcMonitor;
            SetWindowLongPtrW(h, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW as isize));
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        } else {
            let (style, wp) = with_state(|s| (s.prev_style, s.prev_place));
            FS.store(false, Ordering::Relaxed);
            SetWindowLongPtrW(h, GWL_STYLE, style);
            SetWindowPlacement(h, &wp);
            SetWindowPos(
                h,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
            );
        }
    }
    layout();
}

fn apply_ontop(on: bool) {
    unsafe {
        SetWindowPos(
            hmain(),
            if on { HWND_TOPMOST } else { HWND_NOTOPMOST },
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// 全螢幕時滑鼠移到底部才顯示控制列
/// 懸浮控制列：滑鼠在視窗內移動或靠近下方時顯示，靜止一陣子後隱藏
fn fs_bar_tick() {
    let h = hmain();
    // 視窗已經收起來、正在結束：懸浮控制列不要再跑出來
    if !BAR_OVERLAY.load(Ordering::Relaxed) || CLOSING.load(Ordering::Acquire) {
        return;
    }
    unsafe {
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        let mut rc: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut rc);
        let mut br: RECT = std::mem::zeroed();
        GetWindowRect(hbar(), &mut br);
        let bh = bar::overlay_height(dpi_of(h));
        // 播放器被別的程式蓋住時，滑鼠座標雖然落在播放器的範圍裡，其實是在別人的視窗上：不算。
        // 以前照算，結果滑鼠在別的程式上移到控制列的位置，控制列就跳出來，還把整個播放器帶到最前面
        let on_us = cursor_on_player(pt);
        let inside = on_us && pt_in(&rc, pt.x, pt.y);
        let over_bar = on_us && ((IsWindowVisible(hbar()) != 0 && pt_in(&br, pt.x, pt.y)) || crate::side::mouse_over(pt));
        let dragging = STATE.with(|s| s.try_borrow().map(|s| s.bar.drag_seek.is_some() || s.bar.drag_vol).unwrap_or(true));
        // 只算影片區（播放清單面板下方不算）
        let mut vr: RECT = std::mem::zeroed();
        GetWindowRect(hvideo(), &mut vr);
        let in_video = if vr.right > vr.left { pt.x >= vr.left && pt.x < vr.right } else { true };
        let over_pl = {
            let pl = crate::playlist::hwnd();
            let mut pr: RECT = std::mem::zeroed();
            !pl.is_null() && IsWindowVisible(pl) != 0 && GetWindowRect(pl, &mut pr) != 0 && pt_in(&pr, pt.x, pt.y)
        };
        // 光碟選單開著時不叫出控制列（選單下方的按鈕會被擋住）
        let near_bottom = inside && in_video && !over_pl && pt.y >= rc.bottom - bh * 2 && !crate::disc::menu_active();
        // Modern X 左側工具列：靠近左邊也顯示
        let near_left = inside && crate::side::enabled() && pt.x <= rc.left + crate::side::dock_width(dpi_of(h)) * 2;
        // 只在靠近底部／停在控制列上／拖曳中才顯示（一般移動滑鼠不再叫出）
        // 沒有播放時一直顯示：初始頁已經替控制列留了位置，不會擋到項目
        let want = over_bar || dragging || near_bottom || near_left || idle_screen();
        let want = want && IsIconic(h) == 0 && IsWindowVisible(h) != 0;
        // 以實際可見狀態為準（旗標和視窗不同步、或被主視窗蓋住時也會修正）
        let shown = IsWindowVisible(hbar()) != 0;
        let buried = want && shown && FS.load(Ordering::Relaxed) && bar_below_main();
        // 右鍵選單開著時不動 Z 順序（避免把選單壓到下面）
        if crate::menu::menu_open() {
            return;
        }
        crate::srcinfo::tick();
        if want != FS_BAR.load(Ordering::Relaxed) || want != shown || buried {
            FS_BAR.store(want, Ordering::Relaxed);
            if want {
                position_overlay();
                // 主視窗是最上層（播放時置頂等）時控制列也要是最上層，否則會被影片蓋住
                // SWP_NOOWNERZORDER：只排控制列自己。少了它，Windows 會把擁有它的主視窗連同其他附屬視窗一起重排，
                // 主視窗可能被帶到別的程式前面
                SetWindowPos(hbar(), just_above(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER);
                InvalidateRect(hbar(), null(), 0);
            } else {
                ShowWindow(hbar(), SW_HIDE);
            }
            let idle = STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(true));
            crate::side::show_overlay(want, idle);
            sub_lift(want, bh);
            // 來源資訊列跟著控制列一起出現（待機畫面不用）
            crate::srcinfo::set_visible(want && !idle, bh);
        }
    }
}

/// 懸浮控制列出現時把字幕往上移到控制列之上（YouTube、PotPlayer 也是這樣），收起後放回原位。
/// 用 sub-pos（百分比，ASS 字幕也適用）；影片下方的黑邊夠高時不用移。
/// 控制列顯示期間使用者自己改了字幕位置，就不還原、以使用者的為準。
fn sub_lift(on: bool, bar_px: i32) {
    // （原本的 sub-pos, 原本的 secondary-sub-pos, 我們設定的 sub-pos）
    static SAVED: std::sync::Mutex<Option<(f64, f64, f64)>> = std::sync::Mutex::new(None);
    let Some(m) = try_mpv() else { return };
    let mut g = SAVED.lock().unwrap_or_else(|e| e.into_inner());
    if on {
        if g.is_some() || m.get_bool("idle-active") {
            return;
        }
        let h = m.get_f64("osd-dimensions/h").unwrap_or(0.0);
        let mb = m.get_f64("osd-dimensions/mb").unwrap_or(0.0);
        let mt = m.get_f64("osd-dimensions/mt").unwrap_or(0.0);
        let vid_h = h - mt - mb;
        // 控制列高度再多留一點空隙，扣掉下方黑邊
        let need = bar_px as f64 * 1.15 - mb;
        if vid_h <= 1.0 || need <= 0.0 {
            return;
        }
        let pct = (need / vid_h * 100.0).min(40.0);
        let base = m.get_f64("sub-pos").unwrap_or(100.0);
        let base2 = m.get_f64("secondary-sub-pos").unwrap_or(0.0);
        let lifted = (base - pct).max(0.0);
        let _ = m.set_prop("sub-pos", &format!("{lifted:.1}"));
        // 雙字幕放在下方時（位置 > 50）一起上移
        if base2 > 50.0 {
            let _ = m.set_prop("secondary-sub-pos", &format!("{:.1}", (base2 - pct).max(0.0)));
        }
        *g = Some((base, base2, lifted));
    } else if let Some((base, base2, lifted)) = g.take() {
        let now = m.get_f64("sub-pos").unwrap_or(lifted);
        if (now - lifted).abs() < 0.2 {
            let _ = m.set_prop("sub-pos", &format!("{base:.1}"));
            if base2 > 50.0 {
                let _ = m.set_prop("secondary-sub-pos", &format!("{base2:.1}"));
            }
        }
    }
}

/// 主視窗應該由 DWM 畫外框（不是 macOS 外框、無邊框、全螢幕）卻沒有時：記錄原因並修復
pub fn check_frame(why: &str) {
    let h = hmain();
    if h.is_null() {
        return;
    }
    unsafe {
        let mut on: i32 = 1;
        // 1＝DWMWA_NCRENDERING_ENABLED
        windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, 1, &mut on as *mut _ as *mut _, 4);
        if on == 0 {
            repair_frame(why);
        }
    }
}

fn repair_frame(why: &str) {
    let h = hmain();
    if crate::macframe::main_applies() || BORDERLESS.load(Ordering::Relaxed) || FS.load(Ordering::Relaxed) || MINI.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        // 記錄當時的狀態，方便找出是誰把外框弄壞（只記前幾次）
        static LOGGED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if LOGGED.fetch_add(1, Ordering::Relaxed) < 5 {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            let rk = GetWindowRgn(h, rgn);
            DeleteObject(rgn as _);
            let line = format!(
                "{} {why}: theme={} style={:08X} ex={:08X} rgn={rk} mac={}\r\n",
                crate::util::now_string(),
                theme::cur_id(),
                GetWindowLongW(h, GWL_STYLE) as u32,
                GetWindowLongW(h, GWL_EXSTYLE) as u32,
                crate::macframe::attached(h)
            );
            let p = crate::util::log_file("frame.log");
            let mut old = std::fs::read_to_string(&p).unwrap_or_default();
            old.push_str(&line);
            let _ = std::fs::write(&p, old);
        }
        crate::macframe::detach(h);
        SetWindowRgn(h, null_mut(), 1);
        let v: i32 = 2;
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(h, 2, &v as *const _ as *const _, 4);
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        RedrawWindow(h, null(), null_mut(), RDW_FRAME | RDW_INVALIDATE | RDW_UPDATENOW);
    }
}

/// 懸浮控制列是否在主視窗底下（Z 順序被蓋住）
/// 疊在主視窗「正上方」的位置（給 SetWindowPos 的 insert-after）：
/// 只蓋住影片，不會蓋住設定視窗、對話框這些也在主視窗上面的視窗
pub unsafe fn just_above(main: HWND) -> HWND {
    let topmost = |w: HWND| GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
    let mut prev = GetWindow(main, GW_HWNDPREV);
    // 正上方就是控制列自己：再往上一個
    if prev == hbar() {
        prev = GetWindow(prev, GW_HWNDPREV);
    }
    above_target(!prev.is_null(), topmost(main), !prev.is_null() && topmost(prev)).unwrap_or(prev)
}

/// 控制列要排在誰後面。回傳 None＝排在主視窗正上方那個視窗（prev）後面。
/// - 主視窗上面沒有別的視窗：放最上面（主視窗是最上層時要一起最上層，否則會被影片蓋住）
/// - 主視窗不是最上層、正上方那個卻是最上層視窗（主視窗已經是一般視窗裡最前面的）：排在它後面會跟著變成最上層，
///   暫停後明明取消了置頂，控制列一出現又浮到所有視窗上面——改放一般視窗的最前面
fn above_target(has_prev: bool, main_topmost: bool, prev_topmost: bool) -> Option<HWND> {
    if !has_prev {
        return Some(if main_topmost { HWND_TOPMOST } else { HWND_TOP });
    }
    if !main_topmost && prev_topmost {
        return Some(HWND_TOP);
    }
    None
}

/// 滑鼠底下是不是播放器自己的視窗（主視窗、控制列、提示、對話框…都算；別的程式的視窗不算）
unsafe fn cursor_on_player(pt: POINT) -> bool {
    let under = WindowFromPoint(pt);
    if under.is_null() {
        return false;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(under, &mut pid);
    pid == windows_sys::Win32::System::Threading::GetCurrentProcessId()
}

unsafe fn bar_below_main() -> bool {
    let main = hmain();
    let mut w = GetWindow(main, GW_HWNDPREV);
    // 從主視窗往上找，找到控制列就表示它在上面
    let mut n = 0;
    while !w.is_null() && n < 400 {
        if w == hbar() {
            return false;
        }
        w = GetWindow(w, GW_HWNDPREV);
        n += 1;
    }
    true
}

/// 控制列目前是否為懸浮的獨立視窗
static BAR_OVERLAY: AtomicBool = AtomicBool::new(false);

/// 切換控制列：停駐（主視窗的子視窗）或懸浮（半透明獨立視窗，疊在影片上）
fn set_bar_mode(overlay: bool) {
    if BAR_OVERLAY.swap(overlay, Ordering::Relaxed) == overlay {
        return;
    }
    bar::set_overlay_flag(overlay);
    let b = hbar();
    let h = hmain();
    unsafe {
        ShowWindow(b, SW_HIDE);
        if overlay {
            SetWindowLongPtrW(b, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize);
            SetWindowLongPtrW(b, GWL_STYLE, (WS_POPUP | WS_CLIPSIBLINGS) as isize);
            SetParent(b, null_mut());
            SetWindowLongPtrW(b, GWLP_HWNDPARENT, h as isize);
            SetLayeredWindowAttributes(b, 0, 232, LWA_ALPHA);
            FS_BAR.store(false, Ordering::Relaxed);
            SetTimer(h, TIMER_FSBAR, 150, None);
        } else {
            KillTimer(h, TIMER_FSBAR);
            SetWindowRgn(b, null_mut(), 0);
            SetWindowLongPtrW(b, GWL_EXSTYLE, 0);
            SetWindowLongPtrW(b, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS) as isize);
            SetParent(b, h);
        }
        SetWindowPos(b, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    reclaim_focus(b);
}

/// 控制列、側邊面板在「停駐／懸浮」之間切換時可能搶走焦點或變成作用中視窗，
/// 按鍵就送不到播放器（全螢幕後 Enter、Esc 沒反應，要點一下畫面才好）：搶回來給影片區
pub fn reclaim_focus(w: HWND) {
    unsafe {
        let active = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow();
        let f = GetFocus();
        let lost = |x: HWND| !x.is_null() && (x == w || IsChild(w, x) != 0);
        if lost(active) {
            SetForegroundWindow(hmain());
            focus_video();
        } else if lost(f) || (f.is_null() && GetForegroundWindow() == hmain()) {
            focus_video();
        }
    }
}

/// 懸浮控制列離影片區左右、下緣的距離
fn overlay_margins(th: &theme::Colors, d: u32) -> (i32, i32) {
    if th.bar == theme::BAR_IINA && !th.compact && th.float {
        (sc(14, d), sc(24, d))
    } else if th.bar == theme::BAR_ACG {
        // 和初始頁的卡片左右對齊
        (sc(10, d), sc(10, d))
    } else if th.float {
        (sc(14, d), sc(12, d))
    } else {
        (0, 0)
    }
}

/// 懸浮控制列蓋住影片區下方的高度；停駐或沒有控制列時是 0（初始頁排版用）
pub fn overlay_reserve() -> i32 {
    if !BAR_OVERLAY.load(Ordering::Relaxed) {
        return 0;
    }
    let d = dpi_of(hmain());
    bar::overlay_height(d) + overlay_margins(&crate::bar::cur_theme(), d).1
}

/// 把懸浮控制列放在影片區下方（浮動主題左右下留白並切成圓角）
fn position_overlay() {
    if !BAR_OVERLAY.load(Ordering::Relaxed) {
        return;
    }
    unsafe {
        let d = dpi_of(hmain());
        let th = crate::bar::cur_theme();
        let mut vr: RECT = std::mem::zeroed();
        GetClientRect(hvideo(), &mut vr);
        let mut tl = POINT { x: 0, y: 0 };
        ClientToScreen(hvideo(), &mut tl);
        let bh = bar::overlay_height(d);
        let iina = th.bar == theme::BAR_IINA && !th.compact && th.float;
        let (mx, mb) = overlay_margins(&th, d);
        // 浮動樣式：全螢幕時限制最大寬度（取 1100 或畫面 80% 較大者）；視窗模式和 ACG 拉滿；一般樣式拉滿整個寬度
        let wdt = if th.float && th.bar != theme::BAR_ACG && FS.load(Ordering::Relaxed) {
            (vr.right - mx * 2).min(sc(1100, d).max(vr.right * 8 / 10)).max(sc(200, d))
        } else if th.float {
            (vr.right - mx * 2).max(sc(200, d))
        } else {
            vr.right.max(sc(200, d))
        };
        // IINA 的面板比較透明
        SetLayeredWindowAttributes(hbar(), 0, if iina { 214 } else { 232 }, LWA_ALPHA);
        let x = tl.x + (vr.right - wdt) / 2;
        let y = tl.y + vr.bottom - bh - mb;
        SetWindowPos(hbar(), null_mut(), x, y, wdt, bh, SWP_NOZORDER | SWP_NOACTIVATE);
        let rad = sc(th.radius, d) * 2;
        let rgn = if th.float && rad > 0 { CreateRoundRectRgn(0, 0, wdt + 1, bh + 1, rad, rad) } else { null_mut() };
        SetWindowRgn(hbar(), rgn, 1);
        if IsWindowVisible(crate::side::hwnd()) != 0 {
            crate::side::position_overlay();
        }
    }
}

/// 載入影片時把視窗調整成影片大小（最多工作區的 80%），類似 PotPlayer
fn auto_resize() {
    let h = hmain();
    if FS.load(Ordering::Relaxed) || unsafe { IsZoomed(h) } != 0 {
        return;
    }
    if with_state(|s| std::mem::replace(&mut s.resized, true)) {
        return;
    }
    if MINI.load(Ordering::Relaxed) {
        return;
    }
    // 尊重 mpv.conf 的 auto-window-resize=no
    if mpv().get_str("options/auto-window-resize").as_deref() == Some("no") {
        return;
    }
    // 有指定 geometry（視窗大小／位置）時照它，不自動調整
    if !mpv().get_str("options/geometry").unwrap_or_default().trim().is_empty() {
        return;
    }
    let (Some(vw), Some(vh)) = (mpv().get_i64("dwidth"), mpv().get_i64("dheight")) else {
        return;
    };
    if vw <= 0 || vh <= 0 {
        return;
    }
    unsafe {
        let dpi = dpi_of(h);
        let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        let wa = mi.rcWork;
        let bh = if BAR_OVERLAY.load(Ordering::Relaxed) || !appcfg::get().show_bar { 0 } else { bar::height(dpi) };
        let (ww_, wh_) = ((wa.right - wa.left) as f64, (wa.bottom - wa.top) as f64);
        // mpv.conf 的 autofit-larger／autofit-smaller（例如 80%x70%）；未設定時最大 80%
        let (maxw, maxh) = parse_fit(&mpv().get_str("options/autofit-larger").unwrap_or_default(), ww_, wh_)
            .unwrap_or((ww_ * 0.8, wh_ * 0.8));
        let (minw, minh) = parse_fit(&mpv().get_str("options/autofit-smaller").unwrap_or_default(), ww_, wh_)
            .unwrap_or((sc(480, dpi) as f64, sc(270, dpi) as f64));
        let maxh = maxh - bh as f64;
        let scale = (maxw / vw as f64).min(maxh / vh as f64).min(1.0);
        let up = (minw / vw as f64).max(minh / vh as f64);
        let scale = scale.max(up.min(maxw / vw as f64).min(maxh / vh as f64));
        let cw = (vw as f64 * scale) as i32;
        let chh = (vh as f64 * scale) as i32 + bh;
        let mut rc = rect(0, 0, cw, chh);
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if !BORDERLESS.load(Ordering::Relaxed) {
            AdjustWindowRectExForDpi(&mut rc, style as _, 0, ex as _, dpi);
        }
        // 播放清單面板開著時，視窗要再加上面板寬度
        if playlist::visible() {
            rc.right += sc(appcfg::get().playlist_width, dpi);
        }
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let mut cur: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut cur);
        let cx = (cur.left + cur.right) / 2;
        let cy = (cur.top + cur.bottom) / 2;
        let x = (cx - ww / 2).clamp(wa.left, (wa.right - ww).max(wa.left));
        let y = (cy - wh / 2).clamp(wa.top, (wa.bottom - wh).max(wa.top));
        SetWindowPos(h, null_mut(), x, y, ww, wh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// 把 mpv 設定資料夾的上一層（通常放著 mpv.exe、ffmpeg.exe、yt-dlp.exe）加進 PATH，
/// 讓縮圖、yt-dlp 等需要外部程式的腳本找得到
fn add_tool_paths(cfg: &std::path::Path) {
    let mut dirs: Vec<std::path::PathBuf> = vec![exe_dir()];
    if let Some(parent) = cfg.parent() {
        if ["mpv.exe", "yt-dlp.exe", "ffmpeg.exe"].iter().any(|f| parent.join(f).exists()) {
            dirs.push(parent.to_path_buf());
        }
    }
    let old = std::env::var_os("PATH").unwrap_or_default();
    let mut all: Vec<std::path::PathBuf> = dirs;
    all.extend(std::env::split_paths(&old));
    if let Ok(p) = std::env::join_paths(all) {
        std::env::set_var("PATH", p);
    }
}

/// 琥珀影音自己的功能鍵：只綁定使用者 input.conf 沒用到的按鍵，不覆蓋原本的設定
fn add_rs_keybinds() {
    // 停用 uosc 時，input_uosc.conf 裡指向 uosc 的右鍵、雙擊要改回琥珀影音的
    if NO_UOSC.load(Ordering::Relaxed) {
        for (k, c) in [("MBTN_RIGHT", "script-message rs-menu"), ("MBTN_LEFT_DBL", "cycle fullscreen"), ("MENU", "script-message rs-menu")] {
            let _ = mpv().command(&["keybind", k, c]);
        }
    }
    // 沒載入 uosc 時，input.conf 裡指向 uosc 的按鍵按了沒有反應：當成沒定義，讓琥珀影音自己的功能綁上去
    let bound = conf::bound_keys(no_uosc());
    // 右鍵是琥珀影音的選單時（使用者沒有另外指定右鍵做別的事），在影片上按右鍵由介面直接開選單：
    // 不用等播放核心轉一手，核心正忙（載入、畫面跟不上）時選單才不會晚一兩秒出現
    crate::input::set_right_menu(NO_UOSC.load(Ordering::Relaxed) || conf::right_is_menu(no_uosc()));
    // 偏好設定指定了左鍵點一下的動作：設定檔裡寫給左鍵的指令讓開
    crate::input::apply_left_binding(false);
    for (key, cmd) in [
        ("F5", "script-message rs-settings"),
        ("F6", "script-message rs-playlist"),
        ("Ctrl+o", "script-message rs-open"),
        ("Ctrl+u", "script-message rs-open-url"),
        ("F7", "script-message rs-adjust"),
        ("Ctrl+m", "script-message rs-mini"),
        ("MBTN_RIGHT", "script-message rs-menu"),
        ("Ctrl+F5", "script-message rs-menu"),
        ("Ctrl+g", "script-message rs-jump"),
        ("Ctrl+i", "script-message rs-info"),
        // 貼上網址：只接受網址（不會把剪貼簿裡的其他文字、密碼加進播放清單）
        ("Ctrl+v", "script-message rs-paste"),
        ("Ctrl+b", "script-message rs-bookmark"),
        // 功能搜尋
        ("F1", "script-message rs-palette"),
        ("Ctrl+k", "script-message rs-palette"),
        ("Shift+F1", "script-message rs-help"),
        (".", "frame-step"),
        (",", "frame-back-step"),
    ] {
        if !bound.contains(&conf::normalize_key(key)) {
            let _ = mpv().command(&["keybind", key, cmd]);
        }
    }
}

/// 使用者在 mpv.conf 自訂了 title（例如 ${?filename:...}）就沿用
static CUSTOM_TITLE: OnceLock<Option<String>> = OnceLock::new();

fn init_custom_title() {
    let has = conf::ConfFile::load(conf::mpv_conf_path()).map().contains_key("title");
    let raw = if has { mpv().get_str("options/title") } else { None };
    let _ = CUSTOM_TITLE.set(raw.filter(|s| !s.is_empty()));
}

/// 解析 autofit 格式：W%xH%、W%、WxH（像素）
fn parse_fit(s: &str, ww: f64, wh: f64) -> Option<(f64, f64)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let one = |p: &str, total: f64| -> Option<f64> {
        let p = p.trim();
        match p.strip_suffix('%') {
            Some(n) => n.parse::<f64>().ok().map(|v| total * v / 100.0),
            None => p.parse::<f64>().ok(),
        }
    };
    match s.split_once('x') {
        Some((a, b)) => Some((one(a, ww)?, one(b, wh)?)),
        None => {
            let w = one(s, ww)?;
            let h = if s.ends_with('%') { one(s, wh)? } else { f64::MAX };
            Some((w, h))
        }
    }
}

pub fn refresh_title() {
    update_title();
}

fn update_title() {
    let (idle, title) = with_state(|s| (s.idle, s.title.clone()));
    let custom = CUSTOM_TITLE
        .get()
        .and_then(|o| o.as_ref())
        .and_then(|raw| mpv().command_ret(&["expand-text", raw]))
        .and_then(|n| n.as_str().map(|s| s.to_string()))
        .filter(|s| !s.is_empty());
    let t = match custom {
        Some(c) => c,
        None if idle || title.is_empty() => app_name(),
        None => format!("{title} - {}", app_name()),
    };
    // 無痕播放時在標題列提醒
    let t = if crate::recent::private() { format!("{t}　［{}］", tr("pv.tag")) } else { t };
    set_text(hmain(), &t);
    unsafe {
        InvalidateRect(hvideo(), null(), 1);
    }
}

// ───────────── 卡住偵測：主執行緒超過 4 秒沒回到訊息迴圈就寫 hang.log ─────────────
pub static HEARTBEAT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static LAST_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static STEP: std::sync::Mutex<&'static str> = std::sync::Mutex::new("");
static PROP: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn step(s: &'static str) {
    if let Ok(mut g) = STEP.lock() {
        *g = s;
    }
    // 正在量待機畫面重畫花多久的話，記下每一步開始的時間（見 paint_slow）
    PAINT_STEPS.with(|c| {
        if let Ok(mut v) = c.try_borrow_mut() {
            if let Some(v) = v.as_mut() {
                v.push((s, std::time::Instant::now()));
            }
        }
    });
    // 視窗出現以前的每一步都記時間（見 start_report）；出現以後只是一個旗標判斷
    if !START_DONE.load(Ordering::Relaxed) && s != "loop" {
        start_mark(s);
    }
}

// ── 待機畫面重畫花了多久 ──────────────────────────────────────────────────
// 待機畫面重畫一次超過 PAINT_SLOW_MS 就在 portable_config\_log\paint_slow.log 記一行，列出每一段花了幾毫秒。
// 「點了人物要等一下才換」「滑鼠移過去一頓一頓」這類問題，有這個才知道慢在哪一段。
// 一次執行最多記 PAINT_SLOW_MAX 行，免得動畫進行中每一格都寫檔

const PAINT_SLOW_MS: u64 = 60;
const PAINT_SLOW_MAX: u32 = 25;

thread_local! {
    /// 這一次重畫經過的每一步和開始時間（None＝沒有在量）
    static PAINT_STEPS: std::cell::RefCell<Option<Vec<(&'static str, std::time::Instant)>>> = const { std::cell::RefCell::new(None) };
}

fn paint_begin() {
    PAINT_STEPS.with(|c| *c.borrow_mut() = Some(vec![("開始", std::time::Instant::now())]));
}

/// 每一步花了幾毫秒（最後一步算到 end）
fn paint_laps(steps: &[(&'static str, std::time::Instant)], end: std::time::Instant) -> Vec<(&'static str, u64)> {
    steps.iter().enumerate().map(|(i, (name, t))| (*name, steps.get(i + 1).map_or(end, |n| n.1).duration_since(*t).as_millis() as u64)).collect()
}

/// 一行記錄的內容：總時間、視窗大小，和花了 5 毫秒以上的每一段
fn paint_text(total: u64, w: i32, h: i32, laps: &[(&'static str, u64)]) -> String {
    let parts: Vec<String> = laps.iter().filter(|l| l.1 >= 5).map(|(n, ms)| format!("{n} {ms}")).collect();
    format!("待機畫面重畫了 {total} ms（{w}×{h}；各段毫秒）：{}", if parts.is_empty() { "每一段都不到 5".to_string() } else { parts.join("、") })
}

fn paint_end(w: i32, h: i32) {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    static PRELOADED: AtomicBool = AtomicBool::new(false);
    // 待機畫面第一次畫出來之後：把「點一下會換成的那張圖」先讀好，第一次點也不用等
    if !PRELOADED.swap(true, Ordering::Relaxed) {
        crate::mascot::schedule_preload(900);
    }
    let Some(steps) = PAINT_STEPS.with(|c| c.borrow_mut().take()) else { return };
    let end = std::time::Instant::now();
    let total = steps.first().map_or(0, |s| end.duration_since(s.1).as_millis() as u64);
    if total < PAINT_SLOW_MS || COUNT.fetch_add(1, Ordering::Relaxed) >= PAINT_SLOW_MAX {
        return;
    }
    let line = format!("[{}] {} {}\r\n", crate::util::now_string(), env!("CARGO_PKG_VERSION"), paint_text(total, w, h, &paint_laps(&steps, end)));
    // 寫檔放到背景做：硬碟正忙的時候寫一行也可能等很久，不能讓畫面跟著等
    std::thread::spawn(move || {
        let p = crate::util::log_file("paint_slow.log");
        let fresh = std::fs::metadata(&p).map(|m| m.len() > 64 * 1024).unwrap_or(true);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&p) {
            use std::io::Write;
            let _ = f.write_all(if fresh { format!("\u{feff}{line}") } else { line }.as_bytes());
        }
    });
}

// ── 啟動花了多久 ────────────────────────────────────────────────────────────
// 從程式開始執行（Windows 建立程序的那一刻，包含把程式檔讀進記憶體的時間）到主視窗出現，
// 每一步開始時距離開頭幾毫秒。太慢（START_SLOW_MS 以上）就寫一行到 portable_config\_log\start.log，
// 和 close.log 一樣是找「為什麼慢」用的

/// 視窗已經出現（之後不再記）
static START_DONE: AtomicBool = AtomicBool::new(false);
/// 程序建立的時間（now_ms 的時間基準）
static START_T0: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static START_MARKS: std::sync::Mutex<Vec<(u64, &'static str)>> = std::sync::Mutex::new(Vec::new());
/// 啟動超過這麼久才記錄
const START_SLOW_MS: u64 = 1500;

/// 主視窗出現了沒
pub fn start_done() -> bool {
    START_DONE.load(Ordering::Relaxed)
}

/// 從程式開始執行到現在幾毫秒
pub fn start_elapsed_ms() -> u64 {
    match START_T0.load(Ordering::Relaxed) {
        0 => 0,
        t0 => now_ms().saturating_sub(t0),
    }
}

/// main 一開始呼叫：記下程序是什麼時候建立的
pub fn start_begin() {
    use windows_sys::Win32::Foundation::FILETIME;
    let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
    let (mut created, now) = (0u64, now_ms());
    // FILETIME：1601 年起算、單位 100 奈秒；換成 1970 年起算的毫秒
    let ok = unsafe { windows_sys::Win32::System::Threading::GetProcessTimes(windows_sys::Win32::System::Threading::GetCurrentProcess(), &mut t[0], &mut t[1], &mut t[2], &mut t[3]) };
    if ok != 0 {
        let ft = ((t[0].dwHighDateTime as u64) << 32) | t[0].dwLowDateTime as u64;
        created = (ft / 10_000).saturating_sub(11_644_473_600_000);
    }
    // 拿不到、或時間不合理（系統時間被調過）就從現在算
    if created == 0 || created > now || now - created > 600_000 {
        created = now;
    }
    START_T0.store(created, Ordering::Relaxed);
    start_mark("main");
}

fn start_mark(s: &'static str) {
    let t0 = START_T0.load(Ordering::Relaxed);
    if t0 == 0 {
        return;
    }
    if let Ok(mut g) = START_MARKS.lock() {
        if g.len() < 200 {
            g.push((now_ms().saturating_sub(t0), s));
        }
    }
}

/// 步驟的內部名稱換成看得懂的說明；同一類的會併成一項
fn start_label(s: &str) -> &'static str {
    match s {
        "main" => "讀設定、語言與主題",
        "apply_pending" | "vsynth_env" => "套用更新、補幀環境",
        "mpv_load" | "mpv_repair" => "載入播放核心（libmpv）",
        "taskbar" | "placement" => "建立視窗",
        "options" | "sites" => "準備播放核心的選項",
        "hw" => "偵測顯示卡、螢幕與聲音裝置",
        "mpv_initialize" => "播放核心初始化（讀 mpv.conf、載入腳本）",
        "observe" | "keybinds" | "restore_volume" => "套用快速鍵與上次的設定",
        "remote" | "iptv" | "fontidx" => "遙控、頻道表、字型索引",
        "geometry" | "layout" | "showwindow" => "排版面",
        "reveal_redraw" | "reveal_gdiflush" | "reveal_dwmflush" | "reveal_done" => "畫第一個畫面",
        "after_reveal" => "檢查更新與缺少的檔案、開啟要播的檔案",
        "playlist_paint" => "畫播放清單",
        "playlist_glass" => "播放清單：磨砂底",
        "playlist_mascot" => "播放清單：琥珀娘的圖",
        "playlist_done" => "等畫面顯示",
        "mpv_events" => "處理播放核心的事件",
        _ if s.starts_with("bar_") => "畫控制列",
        "idle_paint" | "idle_recent" => "待機畫面：讀設定與最近播放",
        "idle_layout" => "待機畫面：排版",
        "idle_canvas" => "待機畫面：背景圖（含磨砂）",
        "idle_gdip" | "idle_fonts" => "待機畫面：繪圖元件與字型",
        "idle_style" | "idle_cards" => "待機畫面：面板",
        "idle_mascot" => "待機畫面：看板娘",
        "idle_logo" => "待機畫面：標誌",
        "idle_mpvver" => "待機畫面：向播放核心問版本",
        "idle_title" | "idle_text" | "idle_items" | "idle_list" => "待機畫面：文字與最近播放清單",
        "idle_done" => "畫第一個畫面",
        _ if s.starts_with("idle_") => "待機畫面：其他",
        _ if s.starts_with("music_") => "畫音樂頁",
        _ => "其他",
    }
}

/// 每一步花了多久（同一類併在一起，不到 5 毫秒的不列）。marks：每一步開始的時間；total：視窗出現的時間
fn start_steps(total: u64, marks: &[(u64, &'static str)]) -> Vec<(&'static str, u64)> {
    let mut out: Vec<(&'static str, u64)> = Vec::new();
    // 程序建立到進入 main：Windows 把程式檔讀進記憶體（含防毒掃描）
    if let Some((t, _)) = marks.first() {
        out.push(("Windows 載入程式檔", *t));
    }
    for (i, (t, s)) in marks.iter().enumerate() {
        let end = marks.get(i + 1).map_or(total, |m| m.0);
        let (label, d) = (start_label(s), end.saturating_sub(*t));
        // 同一類的加在一起（畫面是控制列、待機畫面交錯著畫的）
        match out.iter_mut().find(|o| o.0 == label) {
            Some(o) => o.1 += d,
            None => out.push((label, d)),
        }
    }
    out.retain(|(_, d)| *d >= 5);
    out
}

fn start_line(total: u64, always: bool, marks: &[(u64, &'static str)]) -> Option<String> {
    if !always && total < START_SLOW_MS {
        return None;
    }
    let steps: Vec<String> = start_steps(total, marks).iter().map(|(w, d)| format!("{w} {d}")).collect();
    Some(format!("啟動花了 {total} ms（各步驟花的毫秒）：{}", steps.join("、")))
}

/// 主視窗第一次出現時呼叫
fn start_report() {
    if START_DONE.swap(true, Ordering::AcqRel) {
        return;
    }
    let t0 = START_T0.load(Ordering::Relaxed);
    if t0 == 0 {
        return;
    }
    let total = now_ms().saturating_sub(t0);
    let marks = START_MARKS.lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
    // 查問題用：portable_config\AmberPlayer.ini 寫 start_log=yes，每次啟動都記（平常只記慢的）
    let always = crate::appcfg::ext_on("start_log", false);
    if let Some(line) = start_line(total, always, &marks) {
        // 寫檔放到背景：不要為了記錄又拖慢啟動
        let line = format!("[{}] {} {line}", crate::util::now_string(), env!("CARGO_PKG_VERSION"));
        let _ = std::thread::Builder::new().spawn(move || {
            use std::io::Write;
            let path = crate::util::log_file("start.log");
            // 只留最近的記錄：超過 64 KB 就重新開始
            let fresh = std::fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false);
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path) {
                let _ = writeln!(f, "{line}");
            }
        });
    }
}

/// 命令列裡 mpv 不認得的選項（等有畫面後提示一次）
static BAD_CLI: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub static REPOSTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 啟動 3 秒後檢查主視窗：還被 DWM 隱藏就強制顯示，並把狀態寫進 diag.log
fn startup_check() {
    unsafe {
        let h = hmain();
        let mut cloaked: u32 = 0;
        windows_sys::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, 14, &mut cloaked as *mut _ as *mut _, 4);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut r);
        let vis = IsWindowVisible(h);
        let txt = format!(
            "Amber Player {} 啟動檢查\r\ncloaked={cloaked} visible={vis} iconic={} rect={},{},{},{}\r\n心跳距今 {} ms，最後訊息 0x{:04X}，步驟 {}，mpv 屬性 {}，重送次數 {}\r\n",
            env!("CARGO_PKG_VERSION"),
            IsIconic(h),
            r.left,
            r.top,
            r.right,
            r.bottom,
            windows_sys::Win32::System::SystemInformation::GetTickCount().wrapping_sub(HEARTBEAT.load(Ordering::Relaxed)),
            LAST_MSG.load(Ordering::Relaxed),
            STEP.lock().map(|g| *g).unwrap_or("?"),
            PROP.lock().map(|g| g.clone()).unwrap_or_default(),
            REPOSTS.load(Ordering::Relaxed),
        );
        let _ = std::fs::write(crate::util::log_file("diag.log"), txt);
        if cloaked != 0 {
            let off: i32 = 0;
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(h, 13, &off as *const _ as *const _, 4);
        }
    }
}

/// 每秒一次的執行緒計時器：只要主執行緒還在處理訊息就會被叫到。
/// 媒體櫃、下載視窗的右鍵選單或確認視窗開著時，跑的是它們自己的訊息迴圈、主視窗收不到訊息，
/// 沒有這個的話放著超過 4 秒就會被誤記成卡住
unsafe extern "system" fn beat_timer(_: HWND, _: u32, _: usize, _: u32) {
    HEARTBEAT.store(windows_sys::Win32::System::SystemInformation::GetTickCount().max(1), Ordering::Relaxed);
}

/// 舊版 mpv 的字幕編碼寫法（utf8:big5、enca:…）新版不認得，非 UTF-8 的字幕會整個變亂碼。
/// 回傳現在該用的值；本來就是新寫法時回 None
pub fn modern_codepage(v: &str) -> Option<String> {
    let low = v.trim().to_ascii_lowercase();
    let (head, tail) = low.split_once(':')?;
    let tail = tail.rsplit(':').next().unwrap_or("");
    Some(
        match (head, tail) {
            // 琥珀影音舊版的預設值：交給自動判斷（Big5、GBK、日文都認得）
            ("utf8" | "utf-8", "big5" | "cp950") => "auto",
            ("utf8" | "utf-8", "gbk" | "gb2312") => "cp936",
            ("utf8" | "utf-8", x) if !x.is_empty() => x,
            _ => "auto",
        }
        .to_string(),
    )
}

/// 系統的開檔／存檔／選資料夾視窗開著的期間。它自己常常會整個停住好幾秒（網路磁碟、休眠中的硬碟、
/// 預覽窗格在讀檔）；hang.log 裡註明這一點，才分得出是系統視窗慢還是琥珀影音卡住
pub struct SysDialog;
static SYS_DIALOGS: AtomicU32 = AtomicU32::new(0);

impl SysDialog {
    pub fn enter() -> Self {
        SYS_DIALOGS.fetch_add(1, Ordering::Relaxed);
        SysDialog
    }
}

impl Drop for SysDialog {
    fn drop(&mut self) {
        SYS_DIALOGS.fetch_sub(1, Ordering::Relaxed);
    }
}

fn start_watchdog() {
    unsafe {
        SetTimer(null_mut(), 0, 1000, Some(beat_timer));
    }
    std::thread::spawn(|| {
        let mut logged = 0u32;
        let mut ticks = 0;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(1000));
            ticks += 1;
            if ticks == 3 {
                startup_check();
            }
            let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() };
            let hb = HEARTBEAT.load(Ordering::Relaxed);
            // 0x0121 WM_ENTERIDLE：選單或對話框開著、等使用者操作（不是卡住）
            let modal_idle = LAST_MSG.load(Ordering::Relaxed) == 0x0121;
            if hb != 0 && !modal_idle && now.wrapping_sub(hb) > 4000 && logged != hb.wrapping_add(STEP.lock().map(|g| g.len() as u32).unwrap_or(0)) {
                logged = hb.wrapping_add(STEP.lock().map(|g| g.len() as u32).unwrap_or(0));
                let txt = format!(
                    "Amber Player {} 主執行緒卡住 {} 秒\r\n最後的視窗訊息：0x{:04X}\r\n最後步驟：{}\r\n最後的 mpv 屬性：{}\r\n{}",
                    env!("CARGO_PKG_VERSION"),
                    now.wrapping_sub(hb) / 1000,
                    LAST_MSG.load(Ordering::Relaxed),
                    STEP.lock().map(|g| *g).unwrap_or("?"),
                    PROP.lock().map(|g| g.clone()).unwrap_or_default(),
                    if SYS_DIALOGS.load(Ordering::Relaxed) > 0 { "當時系統的開檔／存檔視窗開著（多半是那個視窗自己在等磁碟或預覽）\r\n" } else { "" }
                );
                let _ = std::fs::write(crate::util::log_file("hang.log"), txt);
            }
        }
    });
}

fn on_prop(name: &str, v: Node) {
    if let Ok(mut g) = PROP.lock() {
        g.clear();
        g.push_str(name);
    }
    match name {
        // 換了字幕軌：內封 ASS 用到的字型補一下。
        // 開檔途中不問（播放核心這時候很忙，問它東西整個介面會跟著等）；開檔的那一次等第一個畫面出來再看
        "sid" => {
            if !crate::loadlog::active() {
                crate::subfonts::embedded_check();
            }
        }
        "time-pos" => with_state(|s| s.time = v.as_f64().unwrap_or(0.0)),
        "duration" => {
            let d = v.as_f64().unwrap_or(0.0);
            with_state(|s| s.duration = d);
            crate::live::on_duration(d);
        }
        "pause" => {
            with_state(|s| s.paused = v.as_bool().unwrap_or(false));
            crate::feats::on_pause_changed();
        }
        "volume" => {
            with_state(|s| s.volume = v.as_f64().unwrap_or(0.0));
            crate::feats::on_volume(v.as_f64(), None);
        }
        "mute" => {
            with_state(|s| s.mute = v.as_bool().unwrap_or(false));
            crate::feats::on_volume(None, v.as_bool());
        }
        "speed" => {
            let sp = v.as_f64().unwrap_or(1.0);
            with_state(|s| s.speed = sp);
            crate::music::toast(&format!("{sp:.2}x"), 1200);
            crate::bahamut::check_speed(sp);
        }
        "stream-record" => crate::bahamut::check_record(v.as_str().unwrap_or("")),
        "eof-reached" => {
            // 播完最後一個項目（keep-open=yes 時停在最後一格）→ 執行「播放完畢後」動作
            // 不完整的檔案播到缺少的地方：停下來等，不算播完
            if v.as_bool() == Some(true) && !crate::partial::on_eof() {
                let m = mpv();
                let pos = m.get_i64("playlist-pos").unwrap_or(0);
                let count = m.get_i64("playlist-count").unwrap_or(0);
                let looping = m.get_str("loop-playlist").is_some_and(|x| x != "no") || m.get_str("loop-file").is_some_and(|x| x != "no");
                if pos + 1 >= count && !looping {
                    crate::extras::on_playlist_end();
                }
            }
        }
        "audio-params" => crate::audiofx::on_channels(v.get("channel-count").and_then(|n| n.as_i64()).unwrap_or(0)),
        "loop-file" => with_state(|s| s.loop_file = v.is_on()),
        "chapter" => crate::feats::on_chapter(),
        "chapter-list" => bar::set_chapters(&v),
        "sub-text" => {
            crate::feats::on_sub_text(v.as_str().unwrap_or(""));
            crate::music::on_sub_text(v.as_str().unwrap_or(""));
        }
        "loop-playlist" => with_state(|s| s.loop_list = v.is_on()),
        "media-title" => {
            with_state(|s| s.title = crate::live::mask(v.as_str().unwrap_or("")));
            update_title();
        }
        "idle-active" => {
            let idle = v.as_bool().unwrap_or(false);
            with_state(|s| s.idle = idle);
            if idle {
                crate::display::update();
            }
            if !idle {
                crate::idle::hide_tip();
            } else {
                crate::music::on_idle();
                if bar::set_net(false) {
                    layout();
                }
            }
            crate::feats::on_pause_changed();
            sync_mpv_child_visibility(idle);
            update_title();
        }
        "fullscreen" => {
            apply_fullscreen(v.as_bool().unwrap_or(false));
            crate::display::update();
        }
        "disc-menu-active" => crate::disc::set_menu_active(v.as_bool().unwrap_or(false)),
        "ontop" => apply_ontop(v.as_bool().unwrap_or(false)),
        // 主控台、選擇清單開著時 mpv 會打開輸入法（要打中文），關掉時收回
        "input-ime" => crate::input::set_ime_wanted(v.as_bool().unwrap_or(false)),
        // 主控台、選擇清單開或關
        "user-data/mpv/console/open" => on_console(v.as_bool().unwrap_or(false)),
        // 輸出裝置可能換了（插拔耳機、改了輸出裝置）：「每個輸出裝置各記一套」開著時載入那個裝置的等化器
        "audio-device" | "audio-device-list" => crate::hpeq::device_maybe_changed(),
        // 播放清單一次加入幾千項時會連續變動幾千次：合併成 80ms 後讀一次
        "playlist" => unsafe {
            SetTimer(hmain(), TIMER_PLAYLIST, 80, None);
        },
        "border" => apply_border(!v.as_bool().unwrap_or(true)),
        "window-scale" => {
            // 第一次是初始值，之後才是 input.conf 的 set window-scale 等
            if WS_SEEN.swap(true, Ordering::Relaxed) {
                if let Some(s) = v.as_f64() {
                    set_window_scale(s);
                }
            }
        }
        "window-maximized" => unsafe {
            let want = v.as_bool().unwrap_or(false);
            if !FS.load(Ordering::Relaxed) && (IsZoomed(hmain()) != 0) != want {
                ShowWindow(hmain(), if want { SW_MAXIMIZE } else { SW_RESTORE });
            }
        },
        "window-minimized" => unsafe {
            let want = v.as_bool().unwrap_or(false);
            if (IsIconic(hmain()) != 0) != want {
                ShowWindow(hmain(), if want { SW_MINIMIZE } else { SW_RESTORE });
            }
        },
        _ => {}
    }
    if name == "time-pos" {
        crate::music::tick();
    }
    let (t, d, p, i) = STATE.with(|s| s.try_borrow().map(|s| (s.time, s.duration, s.paused, s.idle)).unwrap_or((0.0, 0.0, false, true)));
    if name == "time-pos" {
        crate::library::tick(t, d);
    }
    crate::taskbar::set_paused(p || i);
    crate::taskbar::set_progress(t, d, p, i);
    invalidate_bar();
}

static NO_UOSC: AtomicBool = AtomicBool::new(false);

/// 這次啟動沒有載入 uosc：用的是琥珀影音自己的控制列，或 scripts 資料夾裡根本沒有 uosc
pub fn no_uosc() -> bool {
    NO_UOSC.load(Ordering::Relaxed) || !appcfg::mpv_config_dir().join("scripts").join("uosc").exists()
}
static WAS_MIN: AtomicBool = AtomicBool::new(false);
static URL_LOADING: AtomicBool = AtomicBool::new(false);
/// 開始解析網址的時間（毫秒，給等候秒數用）
static URL_LOAD_START: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// 網址解析結束（有畫面、失敗或停止）：收起「正在解析」，把 mpv 的視窗顯示回來
fn url_loading_done() {
    if URL_LOADING.swap(false, Ordering::Relaxed) {
        mpv().cmd(&["show-text", "", "1"]);
        unsafe {
            KillTimer(hmain(), TIMER_URL_LOAD);
        }
        let idle = STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(false));
        sync_mpv_child_visibility(idle);
    }
}

fn handle_mpv_events() {
    step("mpv_events");
    // 若在借用狀態中被重入（系統在畫圖時處理訊息），稍後再處理
    if STATE.with(|s| s.try_borrow_mut().is_err()) {
        // 不要立刻重送（會一直排在最前面，計時器和重畫永遠輪不到），改用計時器稍後再處理
        REPOSTS.fetch_add(1, Ordering::Relaxed);
        unsafe { SetTimer(hmain(), TIMER_MPV_RETRY, 20, None) };
        return;
    }
    loop {
        let ev = mpv().wait_event(0.0);
        // 視窗已經收起來、正在結束：只處理收尾一定要的事件。介面不再更新，也不再向播放核心問東問西，讓它專心結束
        if CLOSING.load(Ordering::Acquire) {
            match ev {
                Event::None => break,
                Event::Shutdown => {
                    close_mark("核心通知結束");
                    on_core_shutdown();
                    begin_terminate();
                    break;
                }
                // 掛鉤一定要回覆，不然核心會一直等
                Event::Hook(_, id) => mpv().hook_continue(id),
                _ => {}
            }
            continue;
        }
        match ev {
            Event::None => break,
            Event::Shutdown => {
                close_mark("核心通知結束");
                on_core_shutdown();
                begin_terminate();
                break;
            }
            Event::Property(n, v) => {
                if crate::loadlog::active() {
                    crate::loadlog::timed(&format!("屬性 {n}"), || on_prop(&n, v));
                } else {
                    on_prop(&n, v);
                }
            }
            Event::StartFile => {
                let path = mpv().get_str("path").unwrap_or_default();
                crate::loadlog::start(&path);
                with_state(|s| s.resized = false);
                crate::loadlog::timed("feats", crate::feats::on_start_file);
                crate::loadlog::timed("aisub", crate::aisub::on_start_file);
                crate::loadlog::timed("danmaku", crate::danmaku::on_start_file);
                crate::loadlog::timed("playerr", || crate::playerr::on_start_file(&path));
                crate::partial::on_start_file(&path);
                crate::loadlog::timed("live", || crate::live::on_start_file(&path));
                // 網址要先經過 yt-dlp 解析，這段時間畫面是黑的：顯示「正在讀取」
                // mpv 的視窗這時是全黑的，先藏起來，由我們畫「正在解析網址…」和等候秒數
                if path.starts_with("http://") || path.starts_with("https://") {
                    URL_LOAD_START.store(now_ms(), Ordering::Relaxed);
                    URL_LOADING.store(true, Ordering::Relaxed);
                    sync_mpv_child_visibility(false);
                    unsafe {
                        SetTimer(hmain(), TIMER_URL_LOAD, 100, None);
                    }
                }
            }
            Event::VideoReconfig => {
                crate::loadlog::mark("影像設定（VideoReconfig）");
                url_loading_done();
                crate::input::hook_mpv_window();
                let a = match (mpv().get_f64("dwidth"), mpv().get_f64("dheight")) {
                    (Some(w), Some(h)) if w > 0.0 && h > 0.0 => w / h,
                    _ => 0.0,
                };
                // 音樂播放頁不照封面的大小改視窗
                let music = crate::music::evaluate();
                ASPECT.store(if music { 0.0f64 } else { a }.to_bits(), Ordering::Relaxed);
                if !music {
                    auto_resize();
                }
            }
            Event::Hook(name, id) if name == "on_load" => {
                crate::loadlog::mark("on_load 鉤子");
                crate::disc::on_load();
                crate::loadlog::timed("on_load 鉤子", || crate::bahamut::on_load(id));
            }
            Event::Log(prefix, level, text) => {
                crate::loadlog::on_log(&prefix, &level, &text);
                crate::vsynth::on_log(&prefix, &level, &text);
                crate::janai::on_log(&prefix, &level, &text);
                if matches!(level.as_str(), "warn" | "error" | "fatal") {
                    crate::playerr::on_log(&prefix, &level, &text);
                    crate::partial::on_log(&prefix, &text);
                    on_mpv_error(&prefix, &text);
                }
            }
            Event::Hook(name, id) => {
                crate::loadlog::mark(&format!("{name} 鉤子"));
                crate::loadlog::timed(&name.clone(), || crate::tracks::on_hook(&name, id));
            }
            Event::ClientMessage(args) => on_client_message(&args),
            Event::FileLoaded => {
                crate::loadlog::mark("檔案載入完成（FileLoaded）");
                crate::badge::on_file_loaded();
                crate::disc::on_file_loaded();
                crate::passthru::refresh_async();
                url_loading_done();
                crate::loadlog::timed("input::hook_mpv_window", crate::input::hook_mpv_window);
                crate::loadlog::timed("feats::smart_sub_select", crate::feats::smart_sub_select);
                crate::loadlog::timed("subdl::auto_secondary", crate::subdl::auto_secondary);
                crate::loadlog::timed("feats::on_file_loaded", crate::feats::on_file_loaded);
                crate::loadlog::timed("partial::on_file_loaded", crate::partial::on_file_loaded);
                crate::loadlog::timed("music::on_file_loaded", crate::music::on_file_loaded);
                crate::library::on_file_loaded();
                // 網路影片（受保護的串流除外）才把下載按鈕留在控制列上久一點
                let net = mpv().get_str("path").is_some_and(|p| p.contains("://")) && !crate::media::protected();
                if bar::set_net(net) {
                    layout();
                }
                crate::loadlog::timed("vocal::on_file_loaded", crate::vocal::on_file_loaded);
                crate::loadlog::timed("aisub::on_file_loaded", crate::aisub::on_file_loaded);
                crate::loadlog::timed("danmaku::on_file_loaded", crate::danmaku::on_file_loaded);
                crate::loadlog::timed("input::first_tip", crate::input::first_tip);
                crate::loadlog::timed("rtx::on_file_loaded", crate::rtx::on_file_loaded);
                crate::loadlog::timed("scene::on_file_loaded", crate::scene::on_file_loaded);
                crate::loadlog::timed("playerr::on_file_loaded", crate::playerr::on_file_loaded);
                crate::loadlog::timed("live::on_file_loaded", crate::live::on_file_loaded);
                crate::loadlog::timed("netlist::on_file_loaded", crate::netlist::on_file_loaded);
                let m = mpv();
                if let Some(p) = m.get_str("path") {
                    crate::recent::add(&p, &m.get_str("media-title").unwrap_or_default());
                }
            }
            Event::EndFile => {
                let (t, d) = with_state(|s| (s.time, s.duration));
                crate::library::flush(t, d);
                if mpv().last_end_file().0 != 5 {
                    crate::loadlog::finish("結束（沒有出現畫面）");
                }
                url_loading_done();
                // 光碟選單開不起來（例如藍光 BD-J 選單沒有 Java）：改成直接播正片再試一次
                let disc_retry = mpv().last_end_file().0 == 4 && crate::disc::on_end_file_error();
                if !disc_retry && !crate::live::on_end_file() {
                    crate::playerr::on_end_file();
                }
            }
            Event::PlaybackRestart => {
                // 命令列選項寫錯的提示：有畫面了才顯示得出來
                if let Some(t) = BAD_CLI.lock().ok().and_then(|mut g| g.take()) {
                    mpv().cmd(&["show-text", &t, "8000"]);
                }
                crate::loadlog::finish("開始播放（第一個畫面）");
                // 內封 ASS 字幕用到、字型包裡有的字型：字幕就緒後補上
                crate::subfonts::embedded_check();
                crate::aisub::on_playback_restart();
                crate::badge::on_playback_restart();
                crate::display::update();
            }
            Event::Seek => crate::partial::on_seek(),
            Event::Other => {}
        }
    }
}

/// mpv 的錯誤訊息：網址解析（yt-dlp）失敗時把原因顯示在畫面上，方便知道為什麼播不了
fn on_mpv_error(prefix: &str, text: &str) {
    if prefix == "ytdl_hook" && text.contains("not found") && text.contains("youtube-dl") {
        mpv().cmd(&["show-text", &tr("app.ytdlp_missing"), "8000"]);
    }
    // 其他錯誤在播放失敗時由 playerr 判斷原因、用白話顯示
}

fn on_client_message(args: &[String]) {
    match args.first().map(|s| s.as_str()) {
        Some("rs-menu") => {
            menu::show_context();
            crate::input::release_mouse_keys();
        }
        Some("rs-open") => open_dialog(),
        Some("rs-settings") => crate::prefs::open(),
        Some("rs-about") => about(),
        Some("rs-playlist") => playlist::toggle(),
        Some("rs-open-url") => crate::netui::open_url_dialog(),
        Some("rs-dlna") => crate::dlna::open(),
        Some("rs-adjust") => crate::adjust::open(),
        Some("rs-mini") => toggle_mini(),
        Some("rs-jump") => crate::extras::open_jump(),
        Some("rs-bookmark") => crate::extras::bookmark_add(),
        Some("rs-info") => crate::feats::show_media_info(),
        Some("rs-stats") => crate::feats::toggle_stats(),
        // 播放／暫停（空白鍵、遙控器）：與底列播放鍵同一套規則，待機時會重新播放
        Some("rs-playpause") => crate::menu::play_pause(),
        Some("rs-paste") => paste_url(),
        Some("rs-palette") => crate::palette::open(),
        Some("rs-help") => crate::help::open(args.get(1).map(|s| s.as_str())),
        // 任何選單指令（給 input.conf 綁定用）：script-message rs-cmd <選單編號>
        Some("rs-cmd") => {
            if let Some(id) = args.get(1).and_then(|s| s.parse::<u32>().ok()) {
                menu::run(id);
            }
        }
        Some("rs-shot-clip") => crate::media::shot_to_clipboard(),
        Some("rs-skip") => crate::feats::skip_seconds(),
        Some("rs-karaoke") => crate::feats::toggle_karaoke(),
        Some("rs-ai-karaoke") => crate::vocal::toggle(),
        Some("rs-translate") => crate::feats::toggle_translate(),
        _ => {}
    }
}

/// 在背景執行緒銷毀 mpv，主執行緒繼續處理訊息，避免 VO 視窗互等造成死結
/// 正在結束的主視窗掛這個屬性：再開一次程式時，不會把檔案交給這個快要消失的視窗
const CLOSING_PROP: &str = "AmberClosing";
/// 已經開始結束（視窗收起來了）
static CLOSING: AtomicBool = AtomicBool::new(false);
/// 視窗位置在收起來之前存過了
static PLACE_SAVED: AtomicBool = AtomicBool::new(false);

/// 關閉時先把視窗收起來。播放核心收尾（存播放位置、等腳本結束、釋放顯示卡資源）有時要好幾秒，
/// 這段時間不讓使用者對著一個關不掉的視窗等；收尾在背景繼續，最久 15 秒（TIMER_FORCE_QUIT）
fn hide_for_close() {
    if CLOSING.swap(true, Ordering::AcqRel) {
        return;
    }
    let h = hmain();
    if h.is_null() {
        return;
    }
    // 視窗位置趁還看得到的時候記下來（只記在記憶體，寫檔在視窗收起來以後）
    remember_placement();
    PLACE_SAVED.store(true, Ordering::Release);
    // 換過更新率、幫忙開過 HDR 的話現在就還原，不等播放核心結束
    crate::display::restore_all();
    unsafe {
        SetPropW(h, w(CLOSING_PROP).as_ptr(), 1 as HANDLE);
        // 會讓懸浮控制列、游標再動起來的計時器停掉
        for t in [TIMER_FSBAR, TIMER_CURSOR, TIMER_URL_LOAD, TIMER_PLAYLIST] {
            KillTimer(h, t);
        }
        // 屬於主視窗的其他視窗（偏好設定、編輯器、懸浮控制列…）一起收
        ShowOwnedPopups(h, 0);
        ShowWindow(h, SW_HIDE);
    }
    // 設定檔在視窗收起來以後才存，而且不等硬碟（appcfg::save 是交給背景執行緒寫）：
    // 以前是先寫完才收視窗，硬碟忙的時候視窗就卡在畫面上（實測待機 0.4 秒、播放中 1.8 秒）
    appcfg::save();
}

/// 關閉過程走到哪一步、距離開始關閉幾毫秒。平常不寫檔；關得慢或逾時才整理成一行寫進
/// portable_config\_log\close.log（diag.log 每次啟動都會重寫，留不住），才查得出是卡在哪一步
static CLOSE_T0: AtomicU64 = AtomicU64::new(0);
static CLOSE_MARKS: std::sync::Mutex<Vec<(u64, String)>> = std::sync::Mutex::new(Vec::new());
static CLOSE_FORCED: AtomicBool = AtomicBool::new(false);
/// 關閉超過這麼久（毫秒）就記錄
const CLOSE_SLOW_MS: u64 = 2000;

/// 記一步。任何執行緒都可以呼叫；第一次呼叫的時間當作起點
pub fn close_mark(what: &str) {
    let now = now_ms().max(1);
    let t0 = match CLOSE_T0.compare_exchange(0, now, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(_) => now,
        Err(v) => v,
    };
    if let Ok(mut g) = CLOSE_MARKS.lock() {
        g.push((now.saturating_sub(t0), what.to_string()));
    }
}

/// 整理成一行：「關閉花了 5210 ms：按下關閉 0 → 核心通知結束 480 → …」；不用記的時候回傳 None
fn close_line(total: u64, forced: bool, always: bool, marks: &[(u64, String)]) -> Option<String> {
    if !forced && !always && total < CLOSE_SLOW_MS {
        return None;
    }
    let steps: Vec<String> = marks.iter().map(|(t, w)| format!("{w} {t}")).collect();
    Some(format!("關閉花了 {total} ms{}：{}", if forced { "（逾時，強制結束）" } else { "" }, steps.join(" → ")))
}

fn close_report() {
    let t0 = CLOSE_T0.load(Ordering::SeqCst);
    if t0 == 0 {
        return;
    }
    let marks = CLOSE_MARKS.lock().map(|g| g.clone()).unwrap_or_default();
    // 查問題用：portable_config\AmberPlayer.ini 寫 close_log=yes，每次關閉都記（平常只記慢的）
    let always = crate::appcfg::ext_on("close_log", false);
    if let Some(line) = close_line(now_ms().saturating_sub(t0), CLOSE_FORCED.load(Ordering::Relaxed), always, &marks) {
        use std::io::Write;
        let path = crate::util::log_file("close.log");
        // 只留最近的記錄：超過 64 KB 就重新開始
        let fresh = std::fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&path) {
            let _ = writeln!(f, "[{}] {} {line}", crate::util::now_string(), env!("CARGO_PKG_VERSION"));
        }
    }
}

fn begin_terminate() {
    if TERMINATING.swap(true, Ordering::AcqRel) {
        return;
    }
    // 從 mpv 那邊結束的（按 q、腳本下 quit）不會經過 request_close：這裡也要收視窗
    hide_for_close();
    close_mark("開始銷毀核心");
    let h = mpv().take_handle() as usize;
    let force_quit_armed = arm_force_quit();
    if std::thread::Builder::new().spawn(move || {
        // 先等還在進行的呼叫回來（等太久的話 destroy_handle 自己會放棄並記錄）
        if mpv().wait_calls(30) {
            close_mark("進行中的呼叫都回來了");
        }
        mpv().destroy_handle(h as *mut std::ffi::c_void);
        close_mark("核心已結束");
        unsafe {
            PostMessageW(hmain(), WM_APP_TERMINATED, 0, 0);
        }
    }).is_err() {
        // 核心已取出，讓保險計時器結束程序並由系統回收。
        crate::util::diag_note("無法建立播放核心的銷毀執行緒");
        if !force_quit_armed {
            unsafe { DestroyWindow(hmain()) };
        }
    }
}

/// 播放核心通知結束了：保險計時器改短（見 FORCE_QUIT_AFTER_SHUTDOWN_MS）
static CORE_SHUTDOWN: AtomicBool = AtomicBool::new(false);

fn on_core_shutdown() {
    if CORE_SHUTDOWN.swap(true, Ordering::AcqRel) {
        return;
    }
    with_state(|s| {
        // 同一個計時器再設一次＝重新計時
        s.force_quit_armed = unsafe { SetTimer(hmain(), TIMER_FORCE_QUIT, FORCE_QUIT_AFTER_SHUTDOWN_MS, None) } != 0 || s.force_quit_armed;
    });
}

/// 逾時記錄的開頭：是哪一段等太久
fn timeout_text(after_shutdown: bool) -> String {
    if after_shutdown {
        format!("逾時：播放核心通知結束後 {} 秒還沒釋放完", FORCE_QUIT_AFTER_SHUTDOWN_MS / 1000)
    } else {
        format!("逾時：播放核心 {} 秒內沒有結束", FORCE_QUIT_MS / 1000)
    }
}

/// 關閉當時在做什麼（逾時才會寫進記錄）：只記種類，不記檔名和網址
fn close_context(idle: bool, paused: bool, url: Option<bool>, filters: &[&str]) -> String {
    let what = if idle {
        "沒有在播"
    } else {
        match (url, paused) {
            (Some(true), true) => "網路串流（暫停中）",
            (Some(true), false) => "網路串流",
            (_, true) => "本機檔案（暫停中）",
            (_, false) => "本機檔案",
        }
    };
    if filters.is_empty() {
        format!("當時：{what}")
    } else {
        format!("當時：{what}，開著 {}", filters.join("、"))
    }
}

static CLOSE_CONTEXT: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// 視訊濾鏡清單（mpv 的 vf 屬性文字）裡，我們自己加的、收尾比較花時間的那幾種
fn close_filters(vf: &str) -> Vec<&'static str> {
    let mut v = Vec::new();
    if vf.contains("rsjanai") {
        v.push("AI 超解析");
    }
    if vf.contains("rsmemc") || vf.contains("rsrife") {
        v.push("補幀");
    }
    v
}

fn arm_force_quit() -> bool {
    with_state(|s| {
        if !s.force_quit_armed {
            s.force_quit_armed = unsafe { SetTimer(hmain(), TIMER_FORCE_QUIT, FORCE_QUIT_MS, None) } != 0;
        }
        s.force_quit_armed
    })
}

static WS_SEEN: AtomicBool = AtomicBool::new(false);

/// 迷你模式：小視窗、無邊框、置頂、隱藏控制列與播放清單，放在螢幕右下角
static MINI: AtomicBool = AtomicBool::new(false);

struct MiniSaved {
    place: WINDOWPLACEMENT,
    border: bool,
    ontop: bool,
    playlist: bool,
}

thread_local! {
    static MINI_SAVED: std::cell::RefCell<Option<MiniSaved>> = const { std::cell::RefCell::new(None) };
}

pub fn is_mini() -> bool {
    MINI.load(Ordering::Relaxed)
}

pub fn toggle_mini() {
    let h = hmain();
    if !MINI.load(Ordering::Relaxed) {
        if FS.load(Ordering::Relaxed) {
            mpv().cmd(&["set", "fullscreen", "no"]);
            apply_fullscreen(false);
        }
        let mut wp: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
        wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        unsafe { GetWindowPlacement(h, &mut wp) };
        let saved = MiniSaved { place: wp, border: !BORDERLESS.load(Ordering::Relaxed), ontop: mpv().get_bool("ontop"), playlist: playlist::visible() };
        MINI_SAVED.with(|c| *c.borrow_mut() = Some(saved));
        MINI.store(true, Ordering::Relaxed);
        playlist::set_visible_temp(false);
        mpv().cmd(&["set", "border", "no"]);
        mpv().cmd(&["set", "ontop", "yes"]);
        unsafe {
            if IsZoomed(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
            let mut mi: MONITORINFO = std::mem::zeroed();
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(mon, &mut mi);
            let wa = mi.rcWork;
            let d = dpi_of(h);
            let aspect = f64::from_bits(ASPECT.load(Ordering::Relaxed));
            let aspect = if aspect > 0.0 { aspect } else { 16.0 / 9.0 };
            let ww = ((wa.right - wa.left) as f64 * 0.28).max(sc(320, d) as f64) as i32;
            let hh = (ww as f64 / aspect) as i32;
            let m = sc(16, d);
            SetWindowPos(h, null_mut(), wa.right - ww - m, wa.bottom - hh - m, ww, hh, SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        }
    } else {
        MINI.store(false, Ordering::Relaxed);
        if let Some(s) = MINI_SAVED.with(|c| c.borrow_mut().take()) {
            mpv().cmd(&["set", "border", if s.border { "yes" } else { "no" }]);
            mpv().cmd(&["set", "ontop", if s.ontop { "yes" } else { "no" }]);
            playlist::set_visible_temp(s.playlist);
            unsafe {
                SetWindowPlacement(h, &s.place);
            }
        }
    }
    layout();
}

/// 解析命令列：mpv 選項（--name=value、--no-name、--flag）、檔案、琥珀影音的 --enqueue
fn parse_cmdline(raw: &[String]) -> (Vec<(String, String)>, Vec<String>, bool) {
    let mut opts = Vec::new();
    let mut files = Vec::new();
    let mut enqueue = false;
    let mut only_files = false;
    for a in raw {
        if only_files || !a.starts_with("--") || a.len() < 3 {
            files.push(a.clone());
            continue;
        }
        if a == "--" {
            only_files = true;
            continue;
        }
        if a == "--enqueue" {
            enqueue = true;
            continue;
        }
        let body = &a[2..];
        match body.split_once('=') {
            Some((k, v)) => opts.push((k.to_string(), v.to_string())),
            None => match body.strip_prefix("no-") {
                Some(k) => opts.push((k.to_string(), "no".to_string())),
                None => opts.push((body.to_string(), "yes".to_string())),
            },
        }
    }
    (opts, files, enqueue)
}

/// mpv 的 window-scale：把影片區調整成影片原始大小 × 倍率
fn set_window_scale(scale: f64) {
    let h = hmain();
    if scale <= 0.0 || FS.load(Ordering::Relaxed) {
        return;
    }
    let (Some(vw), Some(vh)) = (mpv().get_f64("dwidth"), mpv().get_f64("dheight")) else { return };
    unsafe {
        if IsZoomed(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        let mut wr: RECT = std::mem::zeroed();
        let mut vr: RECT = std::mem::zeroed();
        GetWindowRect(h, &mut wr);
        GetClientRect(hvideo(), &mut vr);
        let ex = (wr.right - wr.left) - vr.right;
        let ey = (wr.bottom - wr.top) - vr.bottom;
        let nw = (vw * scale).round() as i32 + ex;
        let nh = (vh * scale).round() as i32 + ey;
        let cx = (wr.left + wr.right) / 2;
        let cy = (wr.top + wr.bottom) / 2;
        SetWindowPos(h, null_mut(), cx - nw / 2, cy - nh / 2, nw, nh, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// mpv 的 geometry（例如 1280x720、50%x50%、+100+50、50%:50%）：啟動時的視窗大小與位置
unsafe fn apply_geometry(h: HWND) {
    let g = mpv().get_str("options/geometry").unwrap_or_default();
    let g = g.trim();
    if g.is_empty() {
        return;
    }
    let mon = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(mon, &mut mi);
    let wa = mi.rcWork;
    let (sw, sh) = (wa.right - wa.left, wa.bottom - wa.top);
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(h, &mut r);
    let (mut w, mut ht) = (r.right - r.left, r.bottom - r.top);
    let num = |s: &str, total: i32| -> Option<i32> {
        let s = s.trim();
        match s.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok().map(|v| (total as f64 * v / 100.0) as i32),
            None => s.parse::<i32>().ok(),
        }
    };
    // 尺寸部分：在第一個 + 或 - 之前（不含 x:y 的位置寫法）
    let (size, pos) = match g.find(['+', '-']) {
        Some(i) => (&g[..i], &g[i..]),
        None if g.contains(':') => ("", g),
        None => (g, ""),
    };
    if !size.is_empty() {
        let (sw_, sh_) = size.split_once('x').map(|(a, b)| (a, Some(b))).unwrap_or((size, None));
        if let Some(v) = num(sw_, sw) {
            w = v;
            if sh_.is_none() {
                ht = (v as f64 * (r.bottom - r.top) as f64 / (r.right - r.left).max(1) as f64) as i32;
            }
        }
        if let Some(v) = sh_.and_then(|b| num(b, sh)) {
            ht = v;
        }
    }
    let (mut x, mut y) = (r.left, r.top);
    if let Some((a, b)) = pos.split_once(':') {
        // X%:Y%：視窗在螢幕中的相對位置
        if let (Some(px), Some(py)) = (a.trim().strip_suffix('%').and_then(|v| v.parse::<f64>().ok()), b.trim().strip_suffix('%').and_then(|v| v.parse::<f64>().ok())) {
            x = wa.left + ((sw - w) as f64 * px / 100.0) as i32;
            y = wa.top + ((sh - ht) as f64 * py / 100.0) as i32;
        }
    } else if !pos.is_empty() {
        // +X+Y／-X-Y：負號表示從右、下邊算
        let mut parts = Vec::new();
        let mut cur = String::new();
        for c in pos.chars() {
            if (c == '+' || c == '-') && !cur.is_empty() {
                parts.push(cur.clone());
                cur.clear();
            }
            cur.push(c);
        }
        if !cur.is_empty() {
            parts.push(cur);
        }
        let place = |p: &str, total: i32, size: i32, base: i32| -> Option<i32> {
            let v = num(&p[1..], total)?;
            Some(if p.starts_with('-') { base + total - size - v } else { base + v })
        };
        if let Some(px) = parts.first().and_then(|p| place(p, sw, w, wa.left)) {
            x = px;
        }
        if let Some(py) = parts.get(1).and_then(|p| place(p, sh, ht, wa.top)) {
            y = py;
        }
    }
    SetWindowPos(h, null_mut(), x, y, w.max(200), ht.max(150), SWP_NOZORDER | SWP_NOACTIVATE);
}

/// 還原上次關閉時的視窗位置與大小（螢幕已不存在就不還原）
unsafe fn restore_placement(h: HWND) {
    let v: Vec<i32> = appcfg::get().window.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() < 5 || v[2] < 200 || v[3] < 150 {
        return;
    }
    let r = rect(v[0], v[1], v[0] + v[2], v[1] + v[3]);
    if MonitorFromRect(&r, MONITOR_DEFAULTTONULL).is_null() {
        return;
    }
    let mut wp: WINDOWPLACEMENT = std::mem::zeroed();
    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    wp.showCmd = SW_HIDE as u32;
    wp.rcNormalPosition = r;
    SetWindowPlacement(h, &wp);
    if v[4] == 1 {
        START_MAXIMIZED.store(true, Ordering::Relaxed);
    }
}

static START_MAXIMIZED: AtomicBool = AtomicBool::new(false);

fn save_placement() {
    remember_placement();
    appcfg::save();
}

/// 把視窗位置記進設定（只改記憶體，不寫檔）
fn remember_placement() {
    let h = hmain();
    let mut wp: WINDOWPLACEMENT = unsafe { std::mem::zeroed() };
    wp.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
    if let Some(p) = MINI_SAVED.with(|c| c.borrow().as_ref().map(|m| m.place)) {
        wp = p;
    } else if FS.load(Ordering::Relaxed) {
        wp = with_state(|s| s.prev_place);
    } else if unsafe { GetWindowPlacement(h, &mut wp) } == 0 {
        return;
    }
    let r = wp.rcNormalPosition;
    let max = (wp.showCmd == SW_SHOWMAXIMIZED as u32) as i32;
    let s = format!("{},{},{},{},{}", r.left, r.top, r.right - r.left, r.bottom - r.top, max);
    appcfg::update_mem(|c| c.window = s);
}

/// mpv 的 border 屬性變化：切換無邊框
fn apply_border(borderless: bool) {
    if BORDERLESS.swap(borderless, Ordering::Relaxed) == borderless {
        return;
    }
    let h = hmain();
    unsafe {
        // 留 1 像素給 DWM 畫陰影
        let m = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 0, cyBottomHeight: borderless as i32 };
        windows_sys::Win32::Graphics::Dwm::DwmExtendFrameIntoClientArea(h, &m);
        SetWindowPos(h, null_mut(), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    layout();
}

pub fn is_borderless() -> bool {
    BORDERLESS.load(Ordering::Relaxed)
}

/// 無邊框時，滑鼠在視窗邊緣（螢幕座標）就回傳縮放用的 hit-test 值
pub fn border_hit(x: i32, y: i32) -> Option<u32> {
    let h = hmain();
    let mac = crate::macframe::main_applies();
    if !(BORDERLESS.load(Ordering::Relaxed) || mac) || FS.load(Ordering::Relaxed) || unsafe { IsZoomed(h) } != 0 {
        return None;
    }
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    let b = sc(6, dpi_of(h));
    let (l, rt, t, bt) = (x < r.left + b, x >= r.right - b, y < r.top + b, y >= r.bottom - b);
    Some(match (l, rt, t, bt) {
        (true, _, true, _) => HTTOPLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, ..) => HTLEFT,
        (_, true, ..) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        (.., true) => HTBOTTOM,
        _ => return None,
    })
}

/// 子視窗的 WM_NCHITTEST：在邊緣就讓給主視窗處理縮放
pub fn child_nchittest(lp: LPARAM) -> Option<LRESULT> {
    border_hit(x_lparam(lp), y_lparam(lp)).map(|_| HTTRANSPARENT as LRESULT)
}

/// 縮放視窗時保持影片比例（mpv 的 keepaspect-window）
unsafe fn keep_aspect(edge: u32, r: &mut RECT) {
    let aspect = f64::from_bits(ASPECT.load(Ordering::Relaxed));
    if aspect <= 0.0 || FS.load(Ordering::Relaxed) || !mpv().get_bool("keepaspect-window") {
        return;
    }
    let mut wr: RECT = std::mem::zeroed();
    let mut vr: RECT = std::mem::zeroed();
    GetWindowRect(hmain(), &mut wr);
    GetClientRect(hvideo(), &mut vr);
    let ex = (wr.right - wr.left) - vr.right;
    let ey = (wr.bottom - wr.top) - vr.bottom;
    let vw = (r.right - r.left - ex).max(1) as f64;
    let vh = (r.bottom - r.top - ey).max(1) as f64;
    match edge {
        WMSZ_TOP | WMSZ_BOTTOM => r.right = r.left + (vh * aspect).round() as i32 + ex,
        WMSZ_TOPLEFT | WMSZ_TOPRIGHT => r.top = r.bottom - (vw / aspect).round() as i32 - ey,
        _ => r.bottom = r.top + (vw / aspect).round() as i32 + ey,
    }
}

pub fn request_close() {
    if !with_state(|s| s.closing) {
        // 內建編輯器裡有還沒存的修改：先問要不要存（按取消就不關了）
        if !crate::textedit::close_for_exit() {
            return;
        }
        // 還有下載在跑：結束程式會中斷，先問一下
        if crate::dl::busy() {
            let ok = unsafe { MessageBoxW(hmain(), w(&tr("dl.quit_ask")).as_ptr(), w(&app_name()).as_ptr(), MB_YESNO | MB_ICONQUESTION) } == IDYES;
            if !ok {
                return;
            }
        }
        // 偏好設定還開著：當成按了取消（待機畫面那一頁改到一半的會還原）
        crate::prefs::close_for_exit();
    }
    let first = with_state(|s| !std::mem::replace(&mut s.closing, true));
    if first {
        close_mark("按下關閉");
        // 萬一逾時，記錄裡要看得出當時在做什麼（都是手邊已經有的狀態，不去問播放核心）
        let (idle, paused) = with_state(|s| (s.idle, s.paused));
        if let Ok(mut g) = CLOSE_CONTEXT.lock() {
            *g = close_context(idle, paused, playlist::current_is_url(), &[]);
        }
    }
    // 視窗馬上收起來，收尾在背景做
    hide_for_close();
    if first {
        close_mark("視窗已收起");
    }
    if first && mpv().alive() {
        if !arm_force_quit() {
            begin_terminate();
            return;
        }
        let grace = unsafe { SetTimer(hmain(), TIMER_CLOSE, 3000, None) };
        // 正常 quit 仍可儲存播放位置，送出指令時讓 UI 繼續派送訊息。
        let ((idle, paused), url) = (with_state(|s| (s.idle, s.paused)), playlist::current_is_url());
        let quit = move || {
            // 開著哪些會拖慢收尾的濾鏡（要問播放核心，所以在這條執行緒問，不擋住介面）
            if let Some(vf) = mpv().get_str("vf") {
                if let Ok(mut g) = CLOSE_CONTEXT.lock() {
                    *g = close_context(idle, paused, url, &close_filters(&vf));
                }
            }
            close_mark("送出 quit");
            mpv().cmd(&["quit"]);
            close_mark("quit 指令回來");
        };
        if grace == 0 || std::thread::Builder::new().spawn(quit).is_err() {
            begin_terminate();
        }
    } else {
        begin_terminate();
    }
}

/// 啟動時取得前景：視窗是先隱藏（DWM cloak）畫好才顯示的，啟動較久時 Windows 不一定讓它變成作用中視窗，
/// 要點一下才能用鍵盤。暫時掛上目前前景視窗的輸入佇列再切換（Windows 允許的作法）
fn take_foreground(h: HWND) {
    unsafe {
        use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        let fg = GetForegroundWindow();
        // 前景已經是我們自己的視窗（例如第一次執行的歡迎設定）：不要搶它的焦點
        let mut pid = 0u32;
        if !fg.is_null() {
            GetWindowThreadProcessId(fg, &mut pid);
        }
        if fg != h && pid == std::process::id() {
            return;
        }
        if fg != h && !fg.is_null() {
            let fg_tid = GetWindowThreadProcessId(fg, null_mut());
            let me = GetCurrentThreadId();
            let attached = fg_tid != 0 && fg_tid != me && AttachThreadInput(me, fg_tid, 1) != 0;
            BringWindowToTop(h);
            SetForegroundWindow(h);
            if attached {
                AttachThreadInput(me, fg_tid, 0);
            }
        } else {
            SetForegroundWindow(h);
        }
        focus_video();
    }
}

/// mpv 的視窗是停用的，鍵盤焦點放在影片區（再由 input.rs 轉給 mpv）
fn focus_video() {
    unsafe {
        SetFocus(hvideo());
    }
}

pub fn is_fullscreen() -> bool {
    FS.load(Ordering::Relaxed)
}

pub fn mpv_ready() -> Option<&'static Mpv> {
    MPV.get()
}

const COPYDATA_PLAY: usize = 1;
const COPYDATA_ENQUEUE: usize = 2;
static LAST_COPYDATA: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 把檔案交給已在執行的琥珀影音；成功回傳 true
/// 把已開啟的播放器帶到前面（沒有就回傳 false）
/// 已經開著的主視窗；正在結束（視窗已經收起來）的不算
fn find_live() -> HWND {
    let (cls, prop) = (w(MAIN_CLASS), w(CLOSING_PROP));
    unsafe {
        let mut h: HWND = null_mut();
        loop {
            h = FindWindowExW(null_mut(), h, cls.as_ptr(), null());
            if h.is_null() || GetPropW(h, prop.as_ptr()).is_null() {
                return h;
            }
        }
    }
}

fn activate_existing() -> bool {
    unsafe {
        let h = find_live();
        if h.is_null() {
            return false;
        }
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
        true
    }
}

/// 開新的播放器視窗（不受「只開一個視窗」限制）
pub fn open_new_window() {
    // 新視窗啟動時會讀設定檔：先等還沒寫完的寫進去
    appcfg::flush();
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--new-window").spawn();
    }
}

pub fn toggle_single_instance() {
    let on = !appcfg::get().single_instance;
    appcfg::update(|c| c.single_instance = on);
    mpv().cmd(&["show-text", &tr(if on { "mi.single_on" } else { "mi.single_off" }), "3000"]);
}

fn send_to_existing(files: &[String], enqueue: bool) -> bool {
    unsafe {
        let h = find_live();
        if h.is_null() {
            return false;
        }
        let mut data: Vec<u16> = Vec::new();
        for f in files {
            // 相對路徑轉成絕對路徑（另一個行程的工作目錄可能不同）
            let p = std::path::Path::new(f);
            let full = if f.contains("://") || p.is_absolute() {
                f.clone()
            } else {
                std::env::current_dir().map(|d| d.join(p).to_string_lossy().into_owned()).unwrap_or_else(|_| f.clone())
            };
            data.extend(full.encode_utf16());
            data.push(0);
        }
        let cds = COPYDATASTRUCT {
            dwData: if enqueue { COPYDATA_ENQUEUE } else { COPYDATA_PLAY },
            cbData: (data.len() * 2) as u32,
            lpData: data.as_ptr() as *mut _,
        };
        let r = SendMessageW(h, WM_COPYDATA, 0, &cds as *const _ as isize);
        // 對方沒收（剛好正在結束）：自己開
        if r == 0 {
            return false;
        }
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
        r != 0
    }
}

fn on_copydata(cds: &COPYDATASTRUCT) {
    if cds.lpData.is_null() || cds.cbData < 2 {
        return;
    }
    let slice = unsafe { std::slice::from_raw_parts(cds.lpData as *const u16, cds.cbData as usize / 2) };
    let files: Vec<String> = slice
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect();
    // 在檔案總管選多個檔案按 Enter 會連續啟動多個行程：
    // 1.5 秒內陸續送來的「播放」改成加入清單，避免互相取代
    let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() };
    let last = LAST_COPYDATA.swap(now, Ordering::Relaxed);
    let burst = now.wrapping_sub(last) < 1500;
    let enqueue = cds.dwData == COPYDATA_ENQUEUE || burst;
    load_files_mode(&files, enqueue);
}

/// 帶單檔選項載入（例如 ytdl-format）。mpv 0.38 起 loadfile 多了 index 參數，舊版沒有，依序嘗試
pub fn loadfile_with_opts(url: &str, mode: &str, opts: &str) {
    if crate::bahamut::sn_of(url).is_some() {
        crate::bahamut::open(url, mode != "replace");
        return;
    }
    if opts.is_empty() {
        mpv().cmd(&["loadfile", url, mode]);
        return;
    }
    if mpv().command(&["loadfile", url, mode, "-1", opts]).is_ok() {
        return;
    }
    if mpv().command(&["loadfile", url, mode, opts]).is_ok() {
        return;
    }
    mpv().cmd(&["loadfile", url, mode]);
}

/// 播放一組（標題, 網址），寫成暫存 m3u 讓播放清單顯示正確名稱
pub fn play_titled(items: &[(String, String)], append: bool) {
    if items.is_empty() {
        return;
    }
    let mut s = String::from("#EXTM3U\n");
    for (t, u) in items {
        let t = t.replace(['\r', '\n'], " ");
        s.push_str(&format!("#EXTINF:-1,{t}\n{u}\n"));
    }
    static N: AtomicU32 = AtomicU32::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    // 放在自己專用的資料夾：直接放系統暫存資料夾的話，「同資料夾影片自動加入清單」
    // 會把暫存資料夾裡別的程式留下的影片（例如瀏覽器的廣告暫存檔）全部加進來
    let dir = std::env::temp_dir().join(format!("amber-pl-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let path = dir.join(format!("list-{n}.m3u8"));
    if std::fs::write(&path, s).is_err() {
        // 寫不出暫存檔就直接載入網址
        for (i, (_, u)) in items.iter().enumerate() {
            let mode = if append { "append-play" } else if i == 0 { "replace" } else { "append" };
            mpv().cmd(&["loadfile", u, mode]);
        }
        return;
    }
    let p = path.to_string_lossy().into_owned();
    mpv().cmd(&["loadfile", &p, if append { "append-play" } else { "replace" }]);
}

/// 拖放進來的檔案或網址（WM_DROPFILES 與 droptarget 共用）：pt 是螢幕座標
/// 拖到播放清單面板上＝加入清單，拖到畫面上＝立即播放
pub fn on_drop(files: &[String], pt: POINT) {
    if files.is_empty() {
        return;
    }
    let pl = playlist::hwnd();
    let mut over_pl = false;
    unsafe {
        if playlist::visible() && IsWindowVisible(pl) != 0 {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(pl, &mut r);
            over_pl = pt_in(&r, pt.x, pt.y);
        }
    }
    // 照 mpv 的 drag-and-drop 選項：no＝不處理、append／insert-next＝加入清單
    match mpv().get_str("options/drag-and-drop").as_deref() {
        Some("no") => {}
        Some("append") | Some("insert-next") => load_files_mode(files, true),
        _ => load_files_mode(files, over_pl),
    }
    unsafe {
        SetForegroundWindow(hmain());
    }
}

pub fn load_files(files: &[String]) {
    load_files_mode(files, false);
}

/// append=true 時一律加到播放清單尾端，不取代目前播放
pub fn load_files_mode(files: &[String], append: bool) {
    // 捷徑（.url 網址捷徑、.lnk 檔案捷徑）：換成它指向的網址或檔案
    let files: Vec<String> = files.iter().map(|f| crate::shortcut::resolve(f).unwrap_or_else(|| f.clone())).collect();
    // 主題包（.ambertheme、裝著主題的 zip 或資料夾）：裝起來並套用，不當成影片開
    let files = crate::themepack::take(&files);
    if files.is_empty() {
        return;
    }
    let files = &files[..];
    // 動畫瘋播放頁：解析整季集數後播放
    let (baha, files): (Vec<&String>, Vec<&String>) = files.iter().partition(|f| crate::bahamut::sn_of(f).is_some());
    for (i, f) in baha.iter().enumerate() {
        crate::bahamut::open(f, append || i > 0 || !files.is_empty());
    }
    let files: Vec<String> = files.into_iter().cloned().collect();
    let files = &files[..];
    let (subs, media): (Vec<&String>, Vec<&String>) = files.iter().partition(|f| assoc::SUBTITLE.contains(&file_ext(f).as_str()));
    // 只開了字幕檔、又沒有正在播放：找同資料夾中檔名相符的影片一起播
    if media.is_empty() && !subs.is_empty() && mpv().get_bool("idle-active") {
        play_with_subtitles(&subs);
        return;
    }
    for (i, f) in media.iter().enumerate() {
        let mode = if append {
            "append-play"
        } else if i == 0 {
            "replace"
        } else {
            "append"
        };
        mpv().cmd(&["loadfile", f, mode]);
    }
    for f in subs {
        mpv().cmd(&["sub-add", f, "select"]);
    }
}

pub fn file_dialog(filter: &[&str], multi: bool) -> Vec<String> {
    file_dialog_for(hmain(), filter, multi)
}

/// 同上，指定開在哪個視窗上面（從偏好設定按出來的，要開在偏好設定上面）
pub fn file_dialog_for(owner: HWND, filter: &[&str], multi: bool) -> Vec<String> {
    let mut buf = vec![0u16; 65536];
    let filt = w_multi(filter);
    unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = if owner.is_null() { hmain() } else { crate::skin::top_owner(owner) };
        ofn.lpstrFilter = filt.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY;
        if multi {
            ofn.Flags |= OFN_ALLOWMULTISELECT;
        }
        let _d = SysDialog::enter();
        if GetOpenFileNameW(&mut ofn) == 0 {
            return Vec::new();
        }
    }
    // 多選格式：資料夾\0檔1\0檔2\0\0；單選：完整路徑\0\0
    let mut parts = Vec::new();
    let mut start = 0;
    for i in 0..buf.len() {
        if buf[i] == 0 {
            if i == start {
                break;
            }
            parts.push(String::from_utf16_lossy(&buf[start..i]));
            start = i + 1;
        }
    }
    if parts.len() <= 1 {
        return parts;
    }
    let dir = std::path::PathBuf::from(&parts[0]);
    parts[1..].iter().map(|f| dir.join(f).to_string_lossy().into_owned()).collect()
}

/// 以字幕檔名尋找對應影片（影片檔名是字幕檔名的開頭，例如 movie.mkv ↔ movie.zh-TW.srt）
fn find_video_for(sub: &str) -> Option<String> {
    let p = std::path::Path::new(sub);
    let dir = p.parent()?;
    let stem = p.file_stem()?.to_string_lossy().to_lowercase();
    let mut best: Option<(usize, String)> = None;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let path = e.path();
        let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !assoc::VIDEO.contains(&ext.as_str()) {
            continue;
        }
        let vstem = path.file_stem().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !vstem.is_empty() && stem.starts_with(&vstem) && best.as_ref().is_none_or(|(l, _)| vstem.len() > *l) {
            best = Some((vstem.len(), path.to_string_lossy().into_owned()));
        }
    }
    best.map(|(_, p)| p)
}

fn play_with_subtitles(subs: &[&String]) {
    let Some(video) = find_video_for(subs[0]) else {
        msgbox(hmain(), &trf("app.no_video_for_sub", &[subs[0]]), MB_ICONINFORMATION);
        return;
    };
    // 字幕以「本檔專用選項」附加，避免影片還沒載入時 sub-add 失敗
    let mut args: Vec<String> = vec!["loadfile".into(), video.clone(), "replace".into(), "-1".into()];
    let opts: Vec<String> = subs.iter().map(|s| format!("sub-files-append=%{}%{}", s.len(), s)).collect();
    args.push(opts.join(","));
    let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    if mpv().command(&refs).is_err() {
        // 舊版 mpv（0.38 以前）沒有 index 參數
        let mut old = refs.clone();
        old.remove(3);
        if mpv().command(&old).is_err() {
            mpv().cmd(&["loadfile", &video, "replace"]);
        }
    }
}

pub fn open_dialog() {
    // 壓縮檔（zip／rar／7z／cbz）mpv 可以直接讀裡面的影片與圖片
    let filt = format!("{};*.zip;*.rar;*.7z;*.cbz;*.cbr", assoc::media_filter());
    let files = file_dialog(&[&tr("app.filter_media"), &filt, &tr("app.filter_all"), "*.*"], true);
    if !files.is_empty() {
        load_files(&files);
    }
}

/// 選擇外部 mpv 設定資料夾
pub fn pick_config_folder() {
    let Some(picked) = pick_folder(hmain(), &tr("app.pick_conf_title")) else { return };
    let Some(dir) = appcfg::resolve_config_folder(std::path::Path::new(&picked)) else {
        msgbox(hmain(), &trf("app.conf_not_found", &[&picked]), MB_ICONWARNING);
        return;
    };
    appcfg::update(|c| c.mpv_config = dir.to_string_lossy().into_owned());
    ask_restart();
}

pub fn use_own_config() {
    appcfg::update(|c| c.mpv_config.clear());
    ask_restart();
}

/// 設定資料夾要在 mpv 初始化前決定，所以需要重新啟動
fn ask_restart() {
    if msgbox(hmain(), &tr("app.restart_needed"), MB_YESNO | MB_ICONQUESTION) == IDYES {
        // 新的那個一啟動就讀設定檔：剛改的設定要先確實寫進去
        appcfg::flush();
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).spawn();
        }
        request_close();
    }
}

pub fn toggle_builtin_thumbs() {
    appcfg::update(|c| c.builtin_thumbs = !c.builtin_thumbs);
    ask_restart();
}

pub fn toggle_bar() {
    appcfg::update(|c| c.show_bar = !c.show_bar);
    layout();
}

pub fn open_dialog_append() {
    let files = file_dialog(&[&tr("app.filter_media"), &assoc::media_filter(), &tr("app.filter_all"), "*.*"], true);
    if !files.is_empty() {
        load_files_mode(&files, true);
    }
}

pub fn open_sub_dialog() {
    let files = file_dialog(&[&tr("app.filter_sub"), &assoc::subtitle_filter(), &tr("app.filter_all"), "*.*"], false);
    for f in files {
        mpv().cmd(&["sub-add", &f, "select"]);
    }
}

/// Ctrl+V：剪貼簿裡的網址或路徑。待機時直接播放；播放中加到清單並立刻切過去。
/// 沒有網址就只提示，不會把任意文字加進播放清單。
pub fn paste_url() {
    let text = clipboard_text(hmain());
    let urls = extract_urls(&text);
    if urls.is_empty() {
        mpv().cmd(&["show-text", &tr("app.no_url"), "2500"]);
        return;
    }
    let m = mpv();
    if m.get_bool("idle-active") {
        load_files(&urls);
        return;
    }
    let start = m.get_i64("playlist-count").unwrap_or(0);
    for u in &urls {
        let _ = m.command(&["loadfile", u, "append"]);
    }
    m.cmd(&["set", "playlist-pos", &start.to_string()]);
}

/// 開啟剪貼簿中的網址（mpv 透過 yt-dlp 支援各大影音網站）
pub fn open_clipboard_url() {
    const CF_UNICODETEXT: u32 = 13;
    let text = unsafe {
        if OpenClipboard(hmain()) == 0 {
            return;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut s = String::new();
        if !h.is_null() {
            let p = GlobalLock(h as _) as *const u16;
            if !p.is_null() {
                let mut n = 0;
                while *p.add(n) != 0 {
                    n += 1;
                }
                s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                GlobalUnlock(h as _);
            }
        }
        CloseClipboard();
        s
    };
    // 分享文字裡常夾著標題（「【標題】 https://b23.tv/xxxx」），只取出網址
    let urls = extract_urls(&text);
    if urls.is_empty() {
        msgbox(hmain(), &tr("app.no_url"), MB_ICONINFORMATION);
    } else {
        load_files(&urls);
    }
}

pub fn about() {
    crate::about::open();
}

unsafe extern "system" fn main_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // 右鍵選單、對話框、拖曳視窗時，Windows 用它們自己的訊息迴圈，主迴圈不會跑；
    // 主視窗還收得到訊息（例如選單閒置時的 WM_ENTERIDLE）就表示沒有卡住，不要誤報 hang.log
    HEARTBEAT.store(windows_sys::Win32::System::SystemInformation::GetTickCount().max(1), Ordering::Relaxed);
    LAST_MSG.store(msg, Ordering::Relaxed);
    if msg != 0 && msg == crate::taskbar::created_msg() {
        crate::taskbar::on_button_created();
        return 0;
    }
    match msg {
        // AI 操作接口：管道執行緒交過來的請求，在主執行緒執行
        crate::aictl::WM_AI_RUN => {
            crate::aictl::on_run(wp as u64);
            0
        }
        WM_NCCALCSIZE if wp != 0 && BORDERLESS.load(Ordering::Relaxed) && !FS.load(Ordering::Relaxed) => {
            // 無邊框：整個視窗都是工作區；最大化時扣掉超出螢幕的外框
            if IsZoomed(h) != 0 {
                let p = &mut *(lp as *mut NCCALCSIZE_PARAMS);
                let d = dpi_of(h);
                let fx = GetSystemMetricsForDpi(SM_CXSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                let fy = GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d);
                let r = &mut p.rgrc[0];
                r.left += fx;
                r.right -= fx;
                r.top += fy;
                r.bottom -= fy;
            }
            0
        }
        WM_NCHITTEST if BORDERLESS.load(Ordering::Relaxed) && !FS.load(Ordering::Relaxed) => {
            match border_hit(x_lparam(lp), y_lparam(lp)) {
                Some(ht) => ht as LRESULT,
                None => HTCLIENT as LRESULT,
            }
        }
        WM_SIZING => {
            keep_aspect(wp as u32, &mut *(lp as *mut RECT));
            1
        }
        WM_COMMAND if crate::taskbar::on_command(wp) => 0,
        WM_APPCOMMAND => {
            // 遙控器、多媒體鍵盤、滑鼠側鍵送來的指令（mpv 的 input-media-keys）
            let cmd = hiword(lp as usize) & !0xF000;
            let key = match cmd {
                14 => "PLAYPAUSE",
                46 => "PLAYONLY",
                47 => "PAUSEONLY",
                13 => "STOP",
                11 => "NEXT",
                12 => "PREV",
                49 => "FORWARD",
                50 => "REWIND",
                1 => "GO_BACK",
                2 => "GO_FORWARD",
                _ => "",
            };
            if !key.is_empty() && mpv().get_bool("input-media-keys") {
                mpv().cmd(&["keypress", key]);
                return 1;
            }
            DefWindowProcW(h, msg, wp, lp)
        }
        // 筆電插拔電源：情境模式依新的電源狀態重新調整
        // 0x031F＝WM_DWMNCRENDERINGCHANGED：DWM 不再畫外框（會變成舊式標題列）→ 稍後修復
        0x031F if wp == 0 => {
            PostMessageW(h, WM_APP_FRAME, 0, 0);
            0
        }
        WM_APP_FRAME => {
            repair_frame("ncrendering");
            0
        }
        WM_POWERBROADCAST if wp as u32 == 0x000A => {
            crate::scene::on_power_change();
            1
        }
        // 切到別的程式時，長按加速要恢復（收不到放開的按鍵）
        WM_ACTIVATEAPP if wp == 0 => {
            crate::input::hold_reset();
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_SIZE => {
            let min = wp == SIZE_MINIMIZED as usize;
            if WAS_MIN.swap(min, Ordering::Relaxed) != min {
                crate::feats::on_minimized(min);
            }
            layout();
            0
        }
        WM_MOVE => {
            position_overlay();
            0
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lp as *mut MINMAXINFO);
            let d = dpi_of(h);
            mmi.ptMinTrackSize = POINT { x: sc(400, d), y: sc(260, d) };
            0
        }
        WM_COPYDATA => {
            // 正在結束：不收，讓對方自己開一個新的
            if CLOSING.load(Ordering::Acquire) {
                return 0;
            }
            on_copydata(&*(lp as *const COPYDATASTRUCT));
            1
        }
        WM_MPV_WAKEUP => {
            handle_mpv_events();
            0
        }
        crate::remote::WM_RENDERERS => {
            crate::remote::on_renderers();
            0
        }
        WM_APP_TERMINATED => {
            DestroyWindow(h);
            0
        }
        WM_SETFOCUS => {
            focus_video();
            0
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            // 焦點在主視窗時滾輪訊息會到這裡；游標在影片區就交給影片區（mpv 的 WHEEL_UP 等）
            let mut pt = POINT { x: x_lparam(lp), y: y_lparam(lp) };
            let mut vr: RECT = std::mem::zeroed();
            GetWindowRect(hvideo(), &mut vr);
            if pt_in(&vr, pt.x, pt.y) {
                ScreenToClient(hvideo(), &mut pt);
                return video_proc(hvideo(), msg, wp, ((pt.y as u16 as isize) << 16) | (pt.x as u16 as isize));
            }
            if msg == WM_MOUSEWHEEL {
                let delta = hiword(wp) as u16 as i16;
                mpv().cmd_str(if delta > 0 { "no-osd add volume 5" } else { "no-osd add volume -5" });
            }
            0
        }
        crate::extras::WM_APP_ACTION => {
            crate::extras::run_action(wp as u32);
            0
        }
        WM_APP_BAHAMUT => {
            if wp == 0 {
                crate::bahamut::on_open_msg(lp);
            } else {
                crate::bahamut::on_notice(wp);
            }
            0
        }
        crate::input::WM_APP_DRAG => {
            crate::input::begin_drag();
            0
        }
        WM_DROPFILES => {
            let hd = wp as HDROP;
            let n = DragQueryFileW(hd, 0xFFFF_FFFF, null_mut(), 0);
            let mut files = Vec::new();
            for i in 0..n {
                let len = DragQueryFileW(hd, i, null_mut(), 0);
                let mut buf = vec![0u16; len as usize + 1];
                DragQueryFileW(hd, i, buf.as_mut_ptr(), buf.len() as u32);
                files.push(from_wide(&buf));
            }
            let mut pt: POINT = std::mem::zeroed();
            DragQueryPoint(hd, &mut pt);
            DragFinish(hd);
            ClientToScreen(h, &mut pt);
            on_drop(&files, pt);
            0
        }
        WM_TIMER => {
            match wp {
                TIMER_FSBAR => fs_bar_tick(),
                TIMER_URL_LOAD => {
                    InvalidateRect(hvideo(), null(), 0);
                }
                TIMER_FORCE_QUIT => {
                    // 照正常流程關掉視窗（WM_DESTROY 的清理、存視窗位置都會做），
                    // 主程式返回時整個程序結束，卡住的銷毀執行緒也一起結束
                    KillTimer(h, TIMER_FORCE_QUIT);
                    // 記下這時候還有哪些呼叫沒回來（要在取出 handle 之前問）
                    let m = mpv();
                    let pending = m.pending();
                    let ctx = CLOSE_CONTEXT.lock().map(|g| g.clone()).unwrap_or_default();
                    close_mark(&format!("{}，還沒回來的呼叫 {} 個{}{}（{ctx}）", timeout_text(CORE_SHUTDOWN.load(Ordering::Acquire)), m.inflight_count(), if pending.is_empty() { "" } else { "：" }, pending.join("、")));
                    CLOSE_FORCED.store(true, Ordering::Relaxed);
                    // 若寬限期尚未處理，避免離開訊息迴圈後同步銷毀核心。
                    m.take_handle();
                    DestroyWindow(h);
                }
                TIMER_PLAYLIST => {
                    KillTimer(h, TIMER_PLAYLIST);
                    if let Some(n) = mpv().get_node("playlist") {
                        playlist::set_items(&n);
                    }
                }
                crate::skin::TIMER_REVEAL => {
                    crate::skin::reveal_now(h);
                    crate::splash::done();
                    start_report();
                    // 第一次顯示：搶到前景並把鍵盤焦點放在影片區（開啟後就能直接 Ctrl+V 貼網址、用鍵盤操作）
                    static FIRST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
                    if FIRST.swap(false, Ordering::Relaxed) {
                        take_foreground(h);
                    }
                }
                TIMER_MPV_RETRY => {
                    KillTimer(h, TIMER_MPV_RETRY);
                    handle_mpv_events();
                }
                TIMER_CURSOR => {
                    let idle = STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(true));
                    crate::input::cursor_tick(idle, FS.load(Ordering::Relaxed));
                    crate::partial::tick();
                    // 每 2 秒檢查一次外框（DWM 外框被關掉時會變成舊式標題列）
                    let n = FRAME_TICK.fetch_add(1, Ordering::Relaxed);
                    if n.is_multiple_of(8) {
                        crate::macframe::ensure_native(h);
                    }
                }
                TIMER_CLOSE => {
                    KillTimer(h, TIMER_CLOSE);
                    if !TERMINATING.load(Ordering::Acquire) {
                        close_mark("等了 3 秒核心沒有通知");
                    }
                    begin_terminate();
                }
                _ => {}
            }
            0
        }
        WM_DPICHANGED => {
            let r = &*(lp as *const RECT);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            bar::on_dpi_changed();
            layout();
            0
        }
        WM_CLOSE => {
            request_close();
            0
        }
        WM_DESTROY => {
            close_mark("視窗銷毀");
            let (t, d) = with_state(|s| (s.time, s.duration));
            crate::library::flush(t, d);
            crate::dl::shutdown();
            crate::remote::shutdown();
            crate::recent::cleanup_private();
            crate::sites::cleanup();
            crate::subfonts::cleanup();
            crate::aisub::shutdown();
            crate::danmaku::cleanup();
            // 視窗收起來之前已經存過位置的話不要再存（藏起來以後問到的狀態不一定準）
            if !PLACE_SAVED.load(Ordering::Acquire) {
                save_placement();
            }
            crate::taskbar::shutdown();
            // 排著的設定檔、最近播放等它們確實寫進硬碟
            crate::bgwrite::flush();
            close_mark("設定已存檔");
            close_mark("清理完成");
            close_report();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 待機中（沒有播放）且 mpv 沒有自己的視窗時，由琥珀影音畫待機畫面並處理滑鼠
pub fn idle_screen() -> bool {
    let idle = STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(false));
    idle && unsafe { GetWindow(hvideo(), GW_CHILD).is_null() || IsWindowVisible(GetWindow(hvideo(), GW_CHILD)) == 0 }
}

/// mpv 的主控台（或選擇清單）現在開著
static CONSOLE_OPEN: AtomicBool = AtomicBool::new(false);
/// 為了顯示主控台而暫時打開 force-window 之前的值（None＝沒動過）
static CONSOLE_FORCED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// 目前告訴腳本的下方留白（佔影片區高度的比例 × 10000）
static CONSOLE_MARGIN: AtomicU32 = AtomicU32::new(0);

pub fn console_open() -> bool {
    CONSOLE_OPEN.load(Ordering::Relaxed)
}

/// 主控台輸入列下面被懸浮控制列佔去的比例（0～0.5）
pub fn console_margin() -> f64 {
    CONSOLE_MARGIN.load(Ordering::Relaxed) as f64 / 10000.0
}

/// 懸浮控制列佔影片區下方多少比例（主控台要讓開的高度）；停駐的控制列不在影片區裡，是 0
fn console_margin_for(overlay: bool, reserve_px: i32, gap_px: i32, video_h: i32) -> u32 {
    if !overlay || video_h <= 0 {
        return 0;
    }
    (((reserve_px + gap_px) as f64 / video_h as f64).clamp(0.0, 0.5) * 10000.0).round() as u32
}

/// 主控台開著時，把懸浮控制列的高度告訴 mpv 的腳本（user-data/osc/margins，主控台會讀）：
/// 輸入列排在控制列上面，控制列跑出來也不會蓋住正在打的字。主控台關了就還原
fn console_margins() {
    let Some(m) = try_mpv() else { return };
    let want = if console_open() {
        let d = dpi_of(hmain());
        let mut vr: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hvideo(), &mut vr) };
        // 控制列上面那排來源資訊（解析度、編碼…）也要讓開
        let reserve = overlay_reserve().max(bar::overlay_height(d) + crate::srcinfo::rise(vr.bottom, d));
        console_margin_for(BAR_OVERLAY.load(Ordering::Relaxed), reserve, sc(6, d), vr.bottom)
    } else {
        0
    };
    if CONSOLE_MARGIN.swap(want, Ordering::Relaxed) != want {
        let _ = m.set_map_f64("user-data/osc/margins", &[("l", 0.0), ("r", 0.0), ("t", 0.0), ("b", want as f64 / 10000.0)]);
    }
    crate::input::ime_place();
}

/// 主控台（或選擇清單）開了／關了
fn on_console(open: bool) {
    if CONSOLE_OPEN.swap(open, Ordering::Relaxed) == open {
        return;
    }
    if let Some(m) = try_mpv() {
        let mut forced = CONSOLE_FORCED.lock().unwrap_or_else(|e| e.into_inner());
        if open {
            // 還沒播放、或只播音樂時 mpv 沒有畫面可以畫主控台：先讓它開一個，關掉主控台時還原
            let no_window = m.get_str("current-vo").unwrap_or_default().is_empty();
            // 用不等結果的方式送：mpv 開、關畫面時要跟這個執行緒（影片區的視窗）講話，
            // 在這裡等它做完會兩邊互等，整個程式卡死
            if no_window && forced.is_none() {
                *forced = Some(m.get_str("force-window").unwrap_or_else(|| "no".into()));
                m.command_async(&["set", "force-window", "yes"]);
            }
        } else if let Some(old) = forced.take() {
            m.command_async(&["set", "force-window", &old]);
        }
    }
    sync_child();
    console_margins();
    crate::input::console_changed(open);
    unsafe {
        InvalidateRect(hvideo(), null(), 0);
    }
}

/// 待機時隱藏 mpv 的視窗（force-window=yes 時仍會存在），讓待機畫面顯示出來
fn sync_mpv_child_visibility(idle: bool) {
    // 網址解析中也先藏著（不然是一片黑），解析完再顯示
    // 主控台開著時一定要看得到 mpv 的畫面（主控台是畫在它上面的），不然按了快捷鍵什麼都沒出現、按鍵卻全被主控台收走
    let hide = (idle || URL_LOADING.load(Ordering::Relaxed) || crate::music::active()) && !console_open();
    unsafe {
        let child = GetWindow(hvideo(), GW_CHILD);
        if !child.is_null() {
            ShowWindowAsync(child, if hide { SW_HIDE } else { SW_SHOWNA });
        }
        InvalidateRect(hvideo(), null(), 0);
    }
}

/// 現在是不是待機畫面（沒有在播放）。用的是已經記下來的狀態，不用問播放核心
pub fn is_idle() -> bool {
    STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(false))
}

pub fn sync_child() {
    let idle = STATE.with(|s| s.try_borrow().map(|s| s.idle).unwrap_or(false));
    sync_mpv_child_visibility(idle);
}

/// 音樂播放頁：mpv 建立視窗的時間不一定，出現了就再藏起來
pub fn hide_child_if_shown() {
    unsafe {
        let child = GetWindow(hvideo(), GW_CHILD);
        if !child.is_null() && IsWindowVisible(child) != 0 {
            sync_mpv_child_visibility(false);
        }
    }
}

/// 影片區：mpv 的視窗被設成停用，滑鼠和鍵盤都會落到這裡，轉送給 mpv（見 input.rs）
unsafe extern "system" fn video_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = (x_lparam(lp), y_lparam(lp));
    let idle = idle_screen();
    match msg {
        WM_NCHITTEST => match child_nchittest(lp) {
            Some(r) => r,
            None => DefWindowProcW(h, msg, wp, lp),
        },
        // 按住畫面不動一下：改成拖曳視窗
        WM_TIMER if wp == crate::input::TIMER_HOLD => {
            crate::input::hold_tick();
            0
        }
        WM_TIMER if wp == crate::input::TIMER_CLICK => {
            crate::input::click_tick();
            0
        }
        // 輸入法開始組字（主控台裡打中文）：先把組字框移到輸入列，再照預設處理
        WM_IME_STARTCOMPOSITION => {
            crate::input::ime_replace();
            DefWindowProcW(h, msg, wp, lp)
        }
        WM_MOUSEMOVE => {
            if idle {
                crate::input::note_move();
                crate::idle::mouse_move(x, y);
            } else {
                crate::music::mouse_move(x, y);
                crate::input::mouse_move(x, y);
            }
            0
        }
        WM_MOUSELEAVE => {
            crate::idle::mouse_leave();
            crate::music::mouse_leave();
            crate::input::mouse_leave();
            0
        }
        WM_SETCURSOR if loword(lp as usize) == HTCLIENT => {
            let done = if idle { crate::idle::set_cursor() } else { crate::music::set_cursor() || crate::input::set_cursor() };
            if !done {
                SetCursor(LoadCursorW(null_mut(), IDC_ARROW));
            }
            1
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if idle => {
            SetFocus(h);
            // 在空白處連點兩下＝開啟檔案；連點的是按鈕或琥珀娘就當成一般的點（不然連點換穿搭會跳出開檔視窗）
            if msg == WM_LBUTTONDBLCLK && !crate::idle::over_item(x, y) {
                open_dialog();
            } else {
                crate::idle::lbutton_down(x, y);
            }
            0
        }
        WM_LBUTTONUP if idle => {
            crate::idle::lbutton_up(x, y);
            0
        }
        WM_RBUTTONUP if idle => {
            menu::show_context();
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if crate::music::lbutton_down(x, y) => {
            SetFocus(h);
            0
        }
        WM_LBUTTONUP if crate::music::lbutton_up() => 0,
        // 左鍵「點一下」的動作（偏好設定）：這裡只記錄按下，不會攔下訊息
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if crate::input::click_down(x, y, msg == WM_LBUTTONDBLCLK) => 0,
        WM_LBUTTONDBLCLK if crate::input::side_double_click(x) => 0,
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            crate::input::button("MBTN_LEFT", true, x, y);
            0
        }
        WM_LBUTTONUP => {
            crate::input::click_up(x, y);
            crate::input::button("MBTN_LEFT", false, x, y);
            0
        }
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => {
            crate::input::button("MBTN_RIGHT", true, x, y);
            0
        }
        WM_RBUTTONUP => {
            crate::input::button("MBTN_RIGHT", false, x, y);
            0
        }
        // 中鍵、側鍵：偏好設定裡指定了動作就由那邊處理，沒有才照 input.conf
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK if crate::input::mouse_button("mid", true) => 0,
        WM_MBUTTONUP if crate::input::mouse_button("mid", false) => 0,
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => {
            crate::input::button("MBTN_MID", true, x, y);
            0
        }
        WM_MBUTTONUP => {
            crate::input::button("MBTN_MID", false, x, y);
            0
        }
        WM_XBUTTONDOWN | WM_XBUTTONDBLCLK | WM_XBUTTONUP => {
            let back = hiword(wp) == 1;
            let pressed = msg != WM_XBUTTONUP;
            if !crate::input::mouse_button(if back { "back" } else { "fwd" }, pressed) {
                crate::input::button(if back { "MBTN_BACK" } else { "MBTN_FORWARD" }, pressed, x, y);
            }
            1
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = hiword(wp) as u16 as i16 as i32;
            if idle {
                mpv().cmd_str(if delta > 0 { "no-osd add volume 5" } else { "no-osd add volume -5" });
            } else {
                crate::input::wheel(delta, msg == WM_MOUSEHWHEEL);
            }
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(h, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let (w, ht) = (rc.right.max(1), rc.bottom.max(1));
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, w, ht);
            let oldb = SelectObject(dc, bmp as _);
            if idle {
                paint_begin();
                crate::idle::paint(dc, &rc, dpi_of(h));
                crate::idle::paint_error_banner(dc, &rc, dpi_of(h));
                crate::music::paint_idle_toast(dc, &rc, dpi_of(h));
                step("idle_blit");
            } else {
                FillRect(dc, &rc, GetStockObject(BLACK_BRUSH) as HBRUSH);
                if crate::music::active() && !URL_LOADING.load(Ordering::Relaxed) {
                    crate::music::paint(dc, &rc, dpi_of(h));
                }
                if URL_LOADING.load(Ordering::Relaxed) {
                    let secs = now_ms().saturating_sub(URL_LOAD_START.load(Ordering::Relaxed)) / 1000;
                    crate::idle::paint_loading(dc, &rc, dpi_of(h), secs);
                    crate::idle::paint_error_banner(dc, &rc, dpi_of(h));
                }
            }
            BitBlt(hdc, 0, 0, w, ht, dc, 0, 0, SRCCOPY);
            SelectObject(dc, oldb);
            DeleteObject(bmp as _);
            DeleteDC(dc);
            EndPaint(h, &ps);
            if idle {
                paint_end(w, ht);
            }
            0
        }
        WM_ERASEBKGND => 1,
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 把設定資料夾裡舊的 cache\（著色器快取）、watch_later\（續播位置）搬進 _cache\ 裡對應的資料夾，
/// 已經有同名檔就保留新的，搬完舊資料夾空了就刪掉
fn merge_old_cache(cfg: &std::path::Path) {
    let conf = std::fs::read_to_string(cfg.join("mpv.conf")).unwrap_or_default();
    for (old, new, key) in [("cache", "shader", "gpu-shader-cache-dir"), ("watch_later", "watch_later", "watch-later-dir")] {
        let src = cfg.join(old);
        if !src.is_dir() {
            continue;
        }
        // mpv.conf 明確指定要用這個舊資料夾的話就不搬
        if crate::feats::conf_value(&conf, key).is_some_and(|v| v.trim_matches('"').trim_start_matches("~~/").trim_start_matches("~~\\").starts_with(old)) {
            continue;
        }
        let dst = cfg.join("_cache").join(new);
        let _ = std::fs::create_dir_all(&dst);
        if let Ok(rd) = std::fs::read_dir(&src) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    // 子資料夾（例如字幕字型的暫存 rsfonts）搬到 _cache 底下同名的位置
                    let to = cfg.join("_cache").join(e.file_name());
                    if (to.exists() || std::fs::rename(&p, &to).is_err()) && e.file_name() == "rsfonts" {
                        let _ = std::fs::remove_dir_all(&p);
                    }
                    continue;
                }
                let to = dst.join(e.file_name());
                if to.exists() || std::fs::rename(&p, &to).is_err() {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        let _ = std::fs::remove_dir(&src);
    }
}

#[cfg(test)]
mod codepage_tests {
    use super::modern_codepage;

    #[test]
    fn old_codepage_syntax() {
        // 舊版預設值：新版 mpv 會報「Error opening iconv」，Big5 字幕整個亂碼
        assert_eq!(modern_codepage("utf8:big5").as_deref(), Some("auto"));
        assert_eq!(modern_codepage("UTF-8:CP950").as_deref(), Some("auto"));
        assert_eq!(modern_codepage("utf8:gbk").as_deref(), Some("cp936"));
        assert_eq!(modern_codepage("utf8:shift_jis").as_deref(), Some("shift_jis"));
        assert_eq!(modern_codepage("enca:zh:cp950").as_deref(), Some("auto"));
        // 現在的寫法不動
        assert_eq!(modern_codepage("auto"), None);
        assert_eq!(modern_codepage("cp950"), None);
        assert_eq!(modern_codepage("+cp936"), None);
    }
}

#[cfg(test)]
mod close_tests {
    #[test]
    fn close_line_only_when_slow_or_forced() {
        let marks = vec![(0u64, "按下關閉".to_string()), (480, "核心通知結束".to_string())];
        // 關得快：不記
        assert_eq!(super::close_line(900, false, false, &marks), None);
        // 慢：記下每一步
        assert_eq!(super::close_line(5210, false, false, &marks).as_deref(), Some("關閉花了 5210 ms：按下關閉 0 → 核心通知結束 480"));
        // 逾時：再快也記
        assert!(super::close_line(100, true, false, &marks).unwrap().contains("逾時，強制結束"));
        // 設定成每次都記
        assert!(super::close_line(900, false, true, &marks).is_some());
    }

    #[test]
    fn start_steps_show_where_the_time_went() {
        // 程序建立後 300 ms 才進 main（讀程式檔），載入核心 1200 ms，其餘很快
        let marks: Vec<(u64, &'static str)> = vec![(300, "main"), (340, "apply_pending"), (342, "vsynth_env"), (350, "mpv_load"), (1550, "taskbar"), (1560, "placement"), (1570, "options"), (1572, "sites"), (1574, "hw"), (1700, "mpv_initialize"), (1900, "observe"), (1902, "keybinds"), (1990, "showwindow")];
        let steps = super::start_steps(2100, &marks);
        assert_eq!(steps[0], ("Windows 載入程式檔", 300));
        assert!(steps.contains(&("載入播放核心（libmpv）", 1200)));
        assert!(steps.contains(&("偵測顯示卡、螢幕與聲音裝置", 126)));
        assert!(steps.contains(&("播放核心初始化（讀 mpv.conf、載入腳本）", 200)));
        // 同一類的併成一項（不相鄰的也是）；不到 5 毫秒的不列
        assert!(steps.contains(&("建立視窗", 20)));
        let paint: Vec<(u64, &'static str)> = vec![(0, "main"), (10, "reveal_redraw"), (20, "bar_paint"), (30, "idle_paint"), (90, "idle_gdip"), (200, "reveal_gdiflush")];
        let p = super::start_steps(260, &paint);
        assert!(p.contains(&("畫第一個畫面", 70)) && p.contains(&("畫控制列", 10)), "{p:?}");
        assert!(p.contains(&("待機畫面：讀設定與最近播放", 60)), "{p:?}");
        assert!(p.contains(&("待機畫面：繪圖元件與字型", 110)), "{p:?}");
        assert!(!steps.iter().any(|(w, _)| *w == "準備播放核心的選項"));
        // 每一步加起來就是全部（扣掉沒列出來的零頭）
        let sum: u64 = steps.iter().map(|(_, d)| d).sum();
        assert!((2090..=2100).contains(&sum), "{sum}");
    }

    #[test]
    fn start_line_only_when_slow() {
        let marks: Vec<(u64, &'static str)> = vec![(100, "main"), (150, "mpv_load")];
        assert_eq!(super::start_line(900, false, &marks), None);
        assert_eq!(super::start_line(900, true, &marks).as_deref(), Some("啟動花了 900 ms（各步驟花的毫秒）：Windows 載入程式檔 100、讀設定、語言與主題 50、載入播放核心（libmpv） 750"));
        assert!(super::start_line(3000, false, &marks).is_some());
    }

    #[test]
    fn timeout_record_says_which_wait_ran_out() {
        // 核心通知結束以後只再等 5 秒，還沒通知的照舊 15 秒
        assert_eq!(super::timeout_text(true), "逾時：播放核心通知結束後 5 秒還沒釋放完");
        assert_eq!(super::timeout_text(false), "逾時：播放核心 15 秒內沒有結束");
        const { assert!(super::FORCE_QUIT_AFTER_SHUTDOWN_MS < super::FORCE_QUIT_MS) };
    }

    #[test]
    fn close_context_names_the_kind_only() {
        assert_eq!(super::close_context(true, false, None, &[]), "當時：沒有在播");
        assert_eq!(super::close_context(false, false, Some(false), &[]), "當時：本機檔案");
        assert_eq!(super::close_context(false, true, Some(true), &[]), "當時：網路串流（暫停中）");
        assert_eq!(super::close_context(false, false, Some(true), &["AI 超解析"]), "當時：網路串流，開著 AI 超解析");
    }

    #[test]
    fn close_filters_finds_our_own_filters() {
        assert!(super::close_filters("").is_empty());
        assert_eq!(super::close_filters("@rsjanai:vapoursynth=file=x.vpy"), vec!["AI 超解析"]);
        assert_eq!(super::close_filters("@rsmemc:vapoursynth=file=y.vpy"), vec!["補幀"]);
        // 使用者自己加的一般濾鏡不算
        assert!(super::close_filters("hflip,@mine:vflip").is_empty());
    }
}

#[cfg(test)]
mod paint_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn slow_repaints_are_broken_down_by_step() {
        let t0 = Instant::now();
        let steps = [("開始", t0), ("idle_canvas", t0 + Duration::from_millis(3)), ("idle_mascot", t0 + Duration::from_millis(90)), ("idle_items", t0 + Duration::from_millis(130))];
        let laps = paint_laps(&steps, t0 + Duration::from_millis(134));
        assert_eq!(laps, [("開始", 3), ("idle_canvas", 87), ("idle_mascot", 40), ("idle_items", 4)]);
        // 不到 5 毫秒的那幾段不列
        assert_eq!(paint_text(134, 1200, 700, &laps), "待機畫面重畫了 134 ms（1200×700；各段毫秒）：idle_canvas 87、idle_mascot 40");
        assert_eq!(paint_text(61, 800, 600, &[("a", 2), ("b", 3)]), "待機畫面重畫了 61 ms（800×600；各段毫秒）：每一段都不到 5");
    }

    #[test]
    fn the_console_leaves_room_for_the_floating_bar() {
        // 停駐的控制列不在影片區裡：不用讓
        assert_eq!(console_margin_for(false, 80, 6, 720), 0);
        // 懸浮：控制列高 80、再留 6，影片區高 720 → 約一成二
        assert_eq!(console_margin_for(true, 80, 6, 720), 1194);
        // 視窗很矮也最多讓一半；高度還沒出來（0）不算
        assert_eq!(console_margin_for(true, 400, 6, 500), 5000);
        assert_eq!(console_margin_for(true, 80, 6, 0), 0);
    }

    #[test]
    fn the_floating_bar_goes_just_above_the_player_without_becoming_topmost() {
        // 主視窗上面沒有別的視窗：放最前面；主視窗是最上層時要跟著最上層
        assert_eq!(above_target(false, false, false), Some(HWND_TOP));
        assert_eq!(above_target(false, true, false), Some(HWND_TOPMOST));
        // 一般情況：排在主視窗正上方那個視窗後面
        assert_eq!(above_target(true, false, false), None);
        assert_eq!(above_target(true, true, true), None);
        // 主視窗已經取消置頂、上面那個是最上層視窗：不能排在它後面（會跟著變成最上層）
        assert_eq!(above_target(true, false, true), Some(HWND_TOP));
    }
}
