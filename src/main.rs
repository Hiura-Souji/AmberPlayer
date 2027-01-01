#![windows_subsystem = "windows"]
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
//! 琥珀影音：Rust + Win32 外殼，底層動態載入 libmpv。
//! 更新 mpv＝直接覆蓋 libmpv-2.dll，不需要重新編譯。

mod about;
mod adjust;
mod rtx;
mod live;
mod droptarget;
mod shortcut;
mod leanfonts;
mod loadlog;
mod app;
mod appcfg;
mod bar;
mod barbtns;
mod badge;
mod badgestyle;
mod bgwrite;
mod disc;
mod display;
mod outsig;
mod passthru;
mod srcinfo;
mod cast;
mod cleanup;
mod conf;
mod gcast;
mod gfx;
mod glass;
mod idle;
mod infocard;
mod input;
mod json;
mod keys;
mod lang;
mod library;
mod libui;
mod asstools;
mod autosync;
mod speechsync;
mod assoc;
mod audiofx;
mod bahaad;
mod bahamut;
mod help;
mod http;
mod hw;
mod secure;
mod menu;
mod menuaim;
mod decfilt;
mod dlna;
mod extras;
mod feats;
mod dl;
mod festival;
mod festival_art;
mod iptv;
mod macframe;
mod mascot;
mod media;
mod mkvsub;
mod more;
mod netlist;
mod qr;
mod remote;
mod fontidx;
mod fontorg;
mod netui;
mod upnp;
mod weblogin;
mod welcome;
mod mpv;
mod music;
mod palette;
mod playerr;
mod playlist;
mod partial;
mod prefs;
mod recent;
mod scene;
mod settings;
mod shaders;
mod side;
mod sites;
mod skin;
mod splash;
mod subdl;
mod subfonts;
mod subtime;
mod taskbar;
mod theme;
mod aictl;
mod figure;
mod appicon;
mod hpeq;
mod themeedit;
mod themelib;
mod themepack;
mod thumb;
mod tracks;
mod update;
mod vsynth;
mod janai;
mod util;
mod vocal;
mod aisub;
mod idlecfg;
mod idleui;
mod textedit;
mod listedit;
mod repair;
mod danmaku;

/// 當機時把原因寫進 portable_config\_log\crash.log 並顯示，方便回報
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let msg = format!(
            "Amber Player {} 發生錯誤\r\n{}\r\n\r\n{}\r\n",
            env!("CARGO_PKG_VERSION"),
            info,
            bt.to_string().lines().filter(|l| l.contains("src") || l.contains("amber")).take(60).collect::<Vec<_>>().join("\r\n")
        );
        let path = util::log_file("crash.log");
        let _ = std::fs::write(&path, &msg);
        let short: String = format!("{}\n\n{}", info, path.display());
        util::msgbox(std::ptr::null_mut(), &short, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);
    }));
}

/// 原生例外（存取違規、堆疊溢位等，panic hook 抓不到的）：記錄例外代碼與呼叫位置到 crash.log
unsafe extern "system" fn seh_filter(info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleExW};
    let rec = &*(*info).ExceptionRecord;
    let mut frames = [std::ptr::null_mut::<core::ffi::c_void>(); 48];
    let n = windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(0, 48, frames.as_mut_ptr(), std::ptr::null_mut()) as usize;
    let describe = |a: usize| -> String {
        let mut m: windows_sys::Win32::Foundation::HMODULE = std::ptr::null_mut();
        // FROM_ADDRESS | UNCHANGED_REFCOUNT
        if GetModuleHandleExW(0x4 | 0x2, a as *const u16, &mut m) != 0 {
            let mut buf = [0u16; 260];
            let len = GetModuleFileNameW(m, buf.as_mut_ptr(), 260) as usize;
            let name = String::from_utf16_lossy(&buf[..len]);
            let short = name.rsplit('\\').next().unwrap_or("").to_string();
            format!("{short}+0x{:X}", a - m as usize)
        } else {
            format!("0x{a:X}")
        }
    };
    let mut s = format!(
        "Amber Player 原生例外 0x{:08X} 位置 {}\r\n最後步驟：{}\r\n最後訊息：0x{:04X}\r\n",
        rec.ExceptionCode as u32,
        describe(rec.ExceptionAddress as usize),
        app::STEP.lock().map(|g| *g).unwrap_or("?"),
        app::LAST_MSG.load(std::sync::atomic::Ordering::Relaxed)
    );
    for f in frames.iter().take(n) {
        s.push_str(&describe(*f as usize));
        s.push_str("\r\n");
    }
    let _ = std::fs::write(util::log_file("crash.log"), s);
    0 // EXCEPTION_CONTINUE_SEARCH
}

fn main() {
    // AI 用戶端啟動的橋接程式：只講 MCP，不開視窗
    if std::env::args().skip(1).any(|a| a == "--mcp") {
        aictl::mcp_main();
        return;
    }
    app::start_begin();
    install_panic_hook();
    // 舊版散在設定資料夾、程式資料夾的記錄檔搬進 portable_config\_log（背景做，不拖慢啟動）
    std::thread::spawn(util::migrate_logs);
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(seh_filter));
        // 堆疊溢位時也要有空間寫記錄
        let mut g: u32 = 64 * 1024;
        windows_sys::Win32::System::Threading::SetThreadStackGuarantee(&mut g);
    }
    app::run();
    // 保險：還有排著沒寫的設定檔等它寫完再結束
    bgwrite::flush();
}
