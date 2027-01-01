//! 啟動時播放核心（libmpv-2.dll）載入不了：找出原因，能自動補的問過使用者後從網路下載補上，再載入一次。
//! - 少了 Vulkan 執行元件（vulkan-1.dll）：libmpv 一定要它才載得進來，但它是跟著顯示卡驅動程式裝的；
//!   沒裝驅動程式、太舊的顯示卡、虛擬機器、遠端桌面的電腦常常沒有。發行包在 runtime\ 附了一份，
//!   系統沒有時才用（系統有的那一份和驅動程式最搭，優先用它）；舊的發行包沒附，就下載官方的執行元件補上
//! - libmpv-2.dll 不見了或不完整（分卷壓縮檔沒解完整、下載中斷、被防毒軟體移走）→ 從發行頁下載補上
//! - Windows 太舊、少了其他系統元件：補不了，但把缺什麼講清楚
//!
//! 這時候主視窗和 mpv 都還沒有，只能用訊息方塊和一個小小的「下載中」視窗。

use crate::lang::{tr, trf};
use crate::util::*;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
use windows_sys::Win32::System::LibraryLoader::LoadLibraryExW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Vulkan 官方（LunarG）的執行元件，裡面有 x64\vulkan-1.dll；可以隨程式散布
const VULKAN_URL: &str = "https://sdk.lunarg.com/sdk/download/latest/windows/vulkan-runtime-components.zip";
const VULKAN_PAGE: &str = "https://vulkan.lunarg.com/sdk/home";
const VULKAN_DLL: &str = "vulkan-1.dll";

#[derive(Debug, PartialEq)]
pub enum Cause {
    /// libmpv-2.dll 不在程式資料夾
    Missing,
    /// 檔案在，但不是完整的 DLL
    Corrupt,
    /// 只少了 Vulkan 執行元件
    NoVulkan,
    /// Windows 太舊：少了新版 Windows 才有的系統元件
    OldWindows(Vec<String>),
    /// 少了其他系統元件
    Deps(Vec<String>),
    /// 其他（Windows 錯誤碼）
    Other(u32),
}

fn le16(d: &[u8], o: usize) -> Option<usize> {
    Some(u16::from_le_bytes(d.get(o..o.checked_add(2)?)?.try_into().ok()?) as usize)
}

fn le32(d: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(d.get(o..o.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// 這個 DLL（PE 檔）要用到哪些其他 DLL。檔案不完整、不是 DLL 時回傳 None
pub fn pe_imports(d: &[u8]) -> Option<Vec<String>> {
    if d.get(0..2)? != b"MZ" {
        return None;
    }
    let pe = le32(d, 0x3c)?;
    if d.get(pe..pe + 4)? != b"PE\0\0" {
        return None;
    }
    // 檔案內容是外來的：位置的加法一律檢查溢位，算出界就當成不是完整的 DLL
    let nsec = le16(d, pe.checked_add(6)?)?;
    let opt = pe.checked_add(24)?;
    let opt_size = le16(d, pe.checked_add(20)?)?;
    // 0x20b＝64 位元；資料目錄的位置和 32 位元不一樣
    let dirs = opt.checked_add(if le16(d, opt)? == 0x20b { 112 } else { 96 })?;
    let imp_rva = le32(d, dirs.checked_add(8)?)?;
    // 區段表：（虛擬位址, 虛擬大小, 檔案位置, 檔案大小）
    let table = opt.checked_add(opt_size)?;
    let mut secs = Vec::with_capacity(nsec.min(96));
    for i in 0..nsec {
        let s = table.checked_add(i.checked_mul(40)?)?;
        let (vs, va, rs, ro) = (le32(d, s.checked_add(8)?)?, le32(d, s.checked_add(12)?)?, le32(d, s.checked_add(16)?)?, le32(d, s.checked_add(20)?)?);
        // 區段的內容超出檔案：檔案被截斷了（只下載、解壓縮到一半）
        if ro.checked_add(rs)? > d.len() {
            return None;
        }
        secs.push((va, vs.max(rs), ro));
    }
    let off = |rva: usize| secs.iter().find(|(va, size, _)| rva >= *va && rva < va.saturating_add(*size)).and_then(|(va, _, ro)| (rva - va).checked_add(*ro));
    let mut out = Vec::new();
    if imp_rva == 0 {
        return Some(out);
    }
    let mut o = off(imp_rva)?;
    // 匯入表：每筆 20 位元組，第 4 個欄位是 DLL 名稱的位置；全 0 結束
    while out.len() < 4096 {
        let name_rva = le32(d, o.checked_add(12)?)?;
        if name_rva == 0 {
            break;
        }
        let n = off(name_rva)?;
        let end = d.get(n..)?.iter().position(|b| *b == 0)?;
        out.push(String::from_utf8_lossy(d.get(n..n.checked_add(end)?)?).into_owned());
        o = o.checked_add(20)?;
    }
    Some(out)
}

/// 從「檔案在不在、是不是完整的 DLL、哪些元件載不進來、Windows 給的錯誤碼」判斷原因
pub fn classify(exists: bool, valid: bool, missing: &[String], code: u32) -> Cause {
    if !exists {
        return Cause::Missing;
    }
    if !valid {
        return Cause::Corrupt;
    }
    let low: Vec<String> = missing.iter().map(|m| m.to_ascii_lowercase()).collect();
    // api-ms-win-core-…（Windows 8 以上才有的那幾個）、shcore.dll（8.1 以上）不見＝Windows 太舊
    if low.iter().any(|m| m.starts_with("api-ms-win-core-") || m == "shcore.dll") {
        return Cause::OldWindows(missing.to_vec());
    }
    if low.len() == 1 && low[0] == VULKAN_DLL {
        return Cause::NoVulkan;
    }
    if !missing.is_empty() {
        return Cause::Deps(missing.to_vec());
    }
    match code {
        // 193＝不是有效的 Win32 應用程式；11＝格式不正確
        193 | 11 => Cause::Corrupt,
        c => Cause::Other(c),
    }
}

/// 試著載入一個 DLL；失敗回傳 Windows 的錯誤碼
fn try_load(name: &str) -> Result<(), u32> {
    unsafe {
        let h = LoadLibraryExW(w(name).as_ptr(), null_mut(), 0);
        if h.is_null() {
            return Err(GetLastError());
        }
        FreeLibrary(h);
        Ok(())
    }
}

/// 隨程式附的（或自動下載的）Vulkan 執行元件放在這裡。故意不放在 exe 旁邊：
/// 放旁邊的話 Windows 會優先用它，蓋過顯示卡驅動程式裝的那一份
fn vulkan_local() -> PathBuf {
    exe_dir().join("runtime").join(VULKAN_DLL)
}

/// 載入 libmpv 之前呼叫：系統沒有 Vulkan 執行元件、而程式資料夾有附的話，先把附的那一份載進來。
/// 之後 libmpv 要 vulkan-1.dll 時，Windows 會直接用這個已經載入的
pub fn preload_vulkan() {
    if system_has_vulkan() {
        return;
    }
    let p = vulkan_local();
    if p.is_file() {
        unsafe {
            // 載入後不釋放：libmpv 要用
            LoadLibraryExW(w(&p.to_string_lossy()).as_ptr(), null_mut(), 0);
        }
    }
}

/// 系統資料夾裡有沒有 vulkan-1.dll（顯示卡驅動程式裝的）
fn system_has_vulkan() -> bool {
    unsafe {
        // 0x800＝LOAD_LIBRARY_SEARCH_SYSTEM32：只看系統資料夾
        let sys = LoadLibraryExW(w(VULKAN_DLL).as_ptr(), null_mut(), 0x800);
        if sys.is_null() {
            return false;
        }
        FreeLibrary(sys);
        true
    }
}

/// 檔案有沒有有效的數位簽章，而且簽署者的名稱裡有 who。
/// 下載回來要載入執行的 DLL 先過這一關：連線雖然是 HTTPS，還是確認檔案真的是官方簽出來的
fn verify_signed(path: &Path, who: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Cryptography::{CertGetNameStringW, CERT_NAME_SIMPLE_DISPLAY_TYPE};
    use windows_sys::Win32::Security::WinTrust::*;
    unsafe {
        let wpath = w(&path.to_string_lossy());
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = wpath.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        // 不查憑證有沒有被撤銷：那要另外連到發證單位，連不上會讓啟動卡很久。
        // 憑證鏈本身照常檢查（要一路接到 Windows 信任的根憑證）
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        data.dwProvFlags = WTD_REVOCATION_CHECK_NONE;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let r = WinVerifyTrust(null_mut(), &mut action, &mut data as *mut WINTRUST_DATA as *mut _);
        let mut signer = String::new();
        if r == 0 {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            if !prov.is_null() {
                let sg = WTHelperGetProvSignerFromChain(prov, 0, 0, 0);
                if !sg.is_null() && !(*sg).pasCertChain.is_null() && (*sg).csCertChain > 0 {
                    let mut buf = [0u16; 256];
                    CertGetNameStringW((*(*sg).pasCertChain).pCert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, null(), buf.as_mut_ptr(), buf.len() as u32);
                    signer = from_wide(&buf);
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(null_mut(), &mut action, &mut data as *mut WINTRUST_DATA as *mut _);
        if r != 0 {
            return Err(format!("signature check failed (0x{:08X})", r as u32));
        }
        if !signer.to_lowercase().contains(&who.to_lowercase()) {
            return Err(format!("unexpected signer: {signer}"));
        }
        Ok(())
    }
}

/// 測試用：電腦上有 Vulkan、libmpv 也完整時，沒辦法實際遇到這些狀況。
/// 設環境變數 AMBER_REPAIR_TEST=vulkan 或 mpv 再啟動，會當成「少了 Vulkan」或「libmpv 不完整」走一次詢問和下載。
/// 正式版只認環境變數；用檔案當開關只有測試版（--features repair-test）才有
pub fn test_cause() -> Option<Cause> {
    let v = std::env::var("AMBER_REPAIR_TEST").ok().or_else(test_file)?;
    match v.trim() {
        "vulkan" => Some(Cause::NoVulkan),
        "mpv" => Some(Cause::Corrupt),
        _ => None,
    }
}

/// 測試版才有：程式資料夾的 repair_test.txt 也能當開關（沒辦法設環境變數時，在實機上測試用）
#[cfg(feature = "repair-test")]
fn test_file() -> Option<String> {
    std::fs::read_to_string(exe_dir().join("repair_test.txt")).ok()
}

#[cfg(not(feature = "repair-test"))]
fn test_file() -> Option<String> {
    None
}

/// 測試版才有：repair_test.txt 寫 verify 時，檢查數位簽章的判斷在這台電腦上對不對，顯示結果（不下載任何東西）
#[cfg(feature = "repair-test")]
pub fn self_test() {
    if test_file().as_deref().map(str::trim) != Some("verify") {
        return;
    }
    let v = vulkan_local();
    let exe = std::env::current_exe().unwrap_or_default();
    // 改掉一個位元組的副本：簽章要驗不過
    let bad = std::env::temp_dir().join("amber_vk_test.dll");
    let tampered = std::fs::read(&v).ok().and_then(|mut d| {
        let i = d.len() / 2;
        d[i] ^= 0xFF;
        std::fs::write(&bad, d).ok()
    });
    let r_bad = if tampered.is_some() { format!("{:?}", verify_signed(&bad, "LunarG")) } else { "（做不出測試檔）".to_string() };
    let _ = std::fs::remove_file(&bad);
    let text = format!(
        "簽章檢查測試\n\n1. {}，簽署者要是 LunarG\n→ {:?}\n\n2. 同一個檔案，簽署者要是 Microsoft（應該失敗）\n→ {:?}\n\n3. 改掉一個位元組的副本（應該失敗）\n→ {r_bad}\n\n4. {}（沒有簽章，應該失敗）\n→ {:?}",
        v.display(),
        verify_signed(&v, "LunarG"),
        verify_signed(&v, "Microsoft"),
        exe.display(),
        verify_signed(&exe, "LunarG")
    );
    msgbox(null_mut(), &text, MB_ICONINFORMATION);
}

#[cfg(not(feature = "repair-test"))]
pub fn self_test() {}

fn dll_path() -> PathBuf {
    crate::mpv::dll_candidates().into_iter().find(|p| p.exists()).unwrap_or_else(|| exe_dir().join("libmpv-2.dll"))
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_048_576.0)
}

/// libmpv 載入失敗時呼叫。回傳 true＝已經補好（或現在載得進來了），可以再載入一次；
/// false＝補不了或使用者不要補，已經用訊息方塊說明過，直接結束程式
pub fn on_load_failed(err: &str) -> bool {
    let path = dll_path();
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let (code, cause) = match test_cause() {
        Some(c) => (0, c),
        None => {
            let code = match try_load(&path.to_string_lossy()) {
                Ok(()) => return true,
                Err(c) => c,
            };
            let exists = path.exists();
            let imports = if exists { std::fs::read(&path).ok().and_then(|d| pe_imports(&d)) } else { None };
            let missing: Vec<String> = imports.iter().flatten().filter(|n| try_load(n).is_err()).cloned().collect();
            (code, classify(exists, imports.is_some(), &missing, code))
        }
    };
    crate::util::diag_note(&format!("libmpv load failed: code={code} cause={cause:?} size={size} path={}", path.display()));
    let ask = |text: &str| msgbox(null_mut(), text, MB_YESNO | MB_ICONWARNING) == IDYES;
    let fixed = match &cause {
        Cause::NoVulkan => {
            if !ask(&tr("fix.vulkan_q")) {
                return false;
            }
            fix_vulkan().map_err(|e| trf("fix.vulkan_fail", &[&e, VULKAN_PAGE]))
        }
        Cause::Missing | Cause::Corrupt => {
            let q = if cause == Cause::Missing { tr("fix.mpv_missing_q") } else { trf("fix.mpv_corrupt_q", &[&mb(size)]) };
            if !ask(&q) {
                return false;
            }
            fix_mpv(&path).map_err(|e| format!("{}\n\n{}", trf("fix.fail", &[&e]), trf("app.err_load", &[err, crate::app::DOWNLOAD_URL])))
        }
        Cause::OldWindows(m) => Err(trf("fix.old_windows", &[&m.join("\n")])),
        Cause::Deps(m) => Err(trf("fix.deps", &[&m.join("\n")])),
        Cause::Other(c) => Err(trf("fix.other", &[&path.to_string_lossy(), &c.to_string(), std::io::Error::from_raw_os_error(*c as i32).to_string().trim()])),
    };
    match fixed {
        Ok(()) => true,
        Err(text) => {
            msgbox(null_mut(), &text, MB_ICONERROR);
            false
        }
    }
}

// ───────────── 下載中的小視窗 ─────────────

struct Wait(HWND);

impl Wait {
    fn new() -> Wait {
        unsafe {
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let d = windows_sys::Win32::UI::HiDpi::GetDpiForSystem().max(96);
            let (ww, wh) = (sc(460, d), sc(110, d));
            // 用系統的 STATIC 當視窗（文字置中的一個小框），不用自己註冊視窗類別
            let h = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w("STATIC").as_ptr(),
                w("").as_ptr(),
                WS_POPUP | WS_DLGFRAME | WS_VISIBLE | 0x01 | 0x200,
                (sw - ww) / 2,
                (sh - wh) / 2,
                ww,
                wh,
                null_mut(),
                null_mut(),
                windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null()),
                null(),
            );
            let font = make_font(14, d, "Microsoft JhengHei UI");
            SendMessageW(h, WM_SETFONT, font as usize, 1);
            Wait(h)
        }
    }

    /// 換一行字，並處理累積的視窗訊息（不然 Windows 會把視窗標成「沒有回應」）
    fn set(&self, text: &str) {
        unsafe {
            SetWindowTextW(self.0, w(&format!("{}　{text}", app_name())).as_ptr());
            UpdateWindow(self.0);
            let mut msg: MSG = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // 讓「主執行緒卡住」的監看知道我們還活著
            crate::app::HEARTBEAT.store(windows_sys::Win32::System::SystemInformation::GetTickCount().max(1), std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Drop for Wait {
    fn drop(&mut self) {
        unsafe {
            let font = SendMessageW(self.0, WM_GETFONT, 0, 0);
            DestroyWindow(self.0);
            if font != 0 {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(font as _);
            }
        }
    }
}

/// 下載並顯示進度
fn download(url: &str, what: &str) -> Result<Vec<u8>, String> {
    let wait = Wait::new();
    wait.set(&trf("fix.downloading", &[what, ""]));
    let last = std::cell::Cell::new(u64::MAX);
    let data = crate::http::download_progress(url, &[], &|got, total| {
        // 每 1% 更新一次
        // 不知道總大小時顯示已經下載了多少
        let (step, text) = match (got * 100).checked_div(total) {
            Some(pct) => (pct, format!("{pct}%")),
            None => (got / 1_048_576, mb(got)),
        };
        if step != last.get() {
            last.set(step);
            wait.set(&trf("fix.downloading", &[what, &text]));
        }
    })?;
    Ok(data)
}

/// CRC-32（zip 用的那一種）
pub(crate) fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    !data.iter().fold(!0u32, |c, b| t[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8))
}

/// zip 裡所有檔案的（名稱, CRC-32）
fn zip_names(zip: &[u8]) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    let Some(eocd) = (0..zip.len().saturating_sub(21)).rev().take(70_000).find(|&i| zip[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]) else { return out };
    let (Some(size), Some(start)) = (le32(zip, eocd + 12), le32(zip, eocd + 16)) else { return out };
    let Some(cd) = zip.get(start..start + size) else { return out };
    let mut i = 0;
    while i + 46 <= cd.len() && cd[i..i + 4] == [0x50, 0x4b, 0x01, 0x02] {
        let (Some(n), Some(e), Some(c)) = (le16(cd, i + 28), le16(cd, i + 30), le16(cd, i + 32)) else { break };
        let Some(name) = cd.get(i + 46..i + 46 + n) else { break };
        out.push((String::from_utf8_lossy(name).into_owned(), le32(cd, i + 16).unwrap_or(0) as u32));
        i += 46 + n + e + c;
    }
    out
}

/// 從 zip 取出檔名（不含資料夾）是 file 的那個檔案；dir 有指定時，所在的資料夾名稱也要符合
fn zip_take(zip: &[u8], file: &str, dir: Option<&str>) -> Result<Vec<u8>, String> {
    let (name, crc) = zip_names(zip)
        .into_iter()
        .find(|(n, _)| {
            let mut parts = n.rsplit('/');
            parts.next().is_some_and(|f| f.eq_ignore_ascii_case(file)) && dir.is_none_or(|d| parts.next().is_some_and(|p| p.eq_ignore_ascii_case(d)))
        })
        .ok_or_else(|| format!("zip: {file} not found"))?;
    let data = crate::vocal::zip_extract(zip, &name)?;
    // 解出來的內容要和 zip 裡記的檢查碼一樣，而且是一個完整的 DLL（下載途中壞掉、被截斷的不收）
    if crc32(&data) != crc {
        return Err(format!("zip: {file} checksum mismatch"));
    }
    if pe_imports(&data).is_none() {
        return Err(format!("zip: {file} is not a complete DLL"));
    }
    Ok(data)
}

/// 下載 Vulkan 執行元件，把 vulkan-1.dll 放到程式資料夾的 runtime\ 並載入
fn fix_vulkan() -> Result<(), String> {
    let zip = download(VULKAN_URL, "Vulkan Runtime")?;
    let dll = zip_take(&zip, VULKAN_DLL, Some("x64"))?;
    let target = vulkan_local();
    if let Some(dir) = target.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    write_atomic(&target, &dll).map_err(|e| format!("{}：{e}", target.display()))?;
    // 載入之前先確認是 LunarG 簽出來的；不是就刪掉，不載入
    if let Err(e) = verify_signed(&target, "LunarG") {
        let _ = std::fs::remove_file(&target);
        return Err(format!("{VULKAN_DLL}：{e}"));
    }
    // 剛放好的這一份要載得進來才算數
    try_load(&target.to_string_lossy()).map_err(|c| format!("{VULKAN_DLL}：{}", std::io::Error::from_raw_os_error(c as i32)))?;
    preload_vulkan();
    Ok(())
}

/// 從琥珀影音的發行頁下載最新的發行包，取出 libmpv-2.dll（順便補 vulkan-1.dll）
/// 這一版發行包裡 libmpv-2.dll 的 SHA-256（十六進位）。發行流程打包時算出來、編進主程式；自己編譯的版本沒有
const MPV_SHA256: Option<&str> = option_env!("AMBER_MPV_SHA256");

/// SHA-256，回傳小寫十六進位。下載回來的播放核心要和編進主程式的雜湊一樣才收
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let block = |h: &mut [u32; 8], b: &[u8]| {
        let mut w = [0u32; 64];
        for (i, c) in b.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = *h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    };
    let mut chunks = data.chunks_exact(64);
    for b in &mut chunks {
        block(&mut h, b);
    }
    // 最後補上 0x80、補零、再接上原長度（位元數，大端）
    let mut tail = chunks.remainder().to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend(((data.len() as u64) * 8).to_be_bytes());
    for b in tail.chunks_exact(64) {
        block(&mut h, b);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

/// 發行頁上某一版（tag＝None 是最新版）的主程式壓縮檔網址
fn release_zip_url(tag: Option<&str>) -> Result<String, String> {
    let which = match tag {
        Some(t) => format!("tags/{t}"),
        None => "latest".to_string(),
    };
    let json = crate::http::github_api(&format!("https://api.github.com/repos/{}/releases/{which}", crate::update::APP_REPO))?;
    crate::update::asset_urls(&json)
        .into_iter()
        .find(|u| {
            let n = u.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
            n.starts_with("amberplayer") && n.ends_with("-win64.zip")
        })
        .ok_or_else(|| tr("upd.no_asset"))
}

/// 下載回來的 libmpv 要不要收：和編進主程式的雜湊比對。want＝None（自己編譯的版本、或拿的不是同一版的壓縮檔）就不比
fn mpv_hash_ok(dll: &[u8], want: Option<&str>) -> Result<(), String> {
    match want {
        Some(w) if !sha256_hex(dll).eq_ignore_ascii_case(w.trim()) => Err("libmpv-2.dll: SHA-256 mismatch".to_string()),
        _ => Ok(()),
    }
}

fn fix_mpv(path: &Path) -> Result<(), String> {
    // 先拿和這支主程式同一版的壓縮檔：裡面的 libmpv 就是編進來的雜湊對應的那一份。
    // 那一版的發行頁不在了才退而拿最新版（那就沒有雜湊可比，只剩壓縮檔的檢查碼和完整性檢查）
    let own = format!("v{}", env!("CARGO_PKG_VERSION"));
    let (url, want) = match release_zip_url(Some(&own)) {
        Ok(u) => (u, MPV_SHA256),
        Err(_) => (release_zip_url(None)?, None),
    };
    let zip = download(&url, "libmpv-2.dll")?;
    let dll = zip_take(&zip, "libmpv-2.dll", None)?;
    mpv_hash_ok(&dll, want)?;
    // 壞掉的那一份先改名留著（刪不掉也沒關係）
    if path.exists() {
        let bad = PathBuf::from(format!("{}.bad", path.display()));
        let _ = std::fs::remove_file(&bad);
        let _ = std::fs::rename(path, &bad);
    }
    write_atomic(path, &dll).map_err(|e| format!("{}：{e}", path.display()))?;
    // 發行包裡有附 vulkan-1.dll、而這台電腦的系統沒有、程式資料夾也還沒有的話一起補（一樣要過簽章檢查）
    let target = vulkan_local();
    if !system_has_vulkan() && !target.is_file() {
        if let Ok(v) = zip_take(&zip, VULKAN_DLL, None) {
            if let Some(dir) = target.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if write_atomic(&target, &v).is_ok() && verify_signed(&target, "LunarG").is_err() {
                let _ = std::fs::remove_file(&target);
            }
            preload_vulkan();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 做一個最小的 64 位元 PE：一個區段，匯入表列出 names
    fn fake_pe(names: &[&str]) -> Vec<u8> {
        let mut d = vec![0u8; 0x400];
        d[0..2].copy_from_slice(b"MZ");
        d[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        d[0x80..0x84].copy_from_slice(b"PE\0\0");
        d[0x86..0x88].copy_from_slice(&1u16.to_le_bytes()); // 區段數
        d[0x94..0x96].copy_from_slice(&240u16.to_le_bytes()); // 選用標頭大小
        let opt = 0x98;
        d[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        d[opt + 112 + 8..opt + 112 + 12].copy_from_slice(&0x1000u32.to_le_bytes()); // 匯入表的位置
        let sec = opt + 240;
        d[sec + 8..sec + 12].copy_from_slice(&0x200u32.to_le_bytes()); // 虛擬大小
        d[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes()); // 虛擬位址
        d[sec + 16..sec + 20].copy_from_slice(&0x200u32.to_le_bytes()); // 檔案大小
        d[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes()); // 檔案位置
        // 匯入表在檔案位置 0x200，名稱接在後面
        let mut name_at = 0x200 + (names.len() + 1) * 20;
        for (i, n) in names.iter().enumerate() {
            let rva = (name_at - 0x200 + 0x1000) as u32;
            d[0x200 + i * 20 + 12..0x200 + i * 20 + 16].copy_from_slice(&rva.to_le_bytes());
            d[name_at..name_at + n.len()].copy_from_slice(n.as_bytes());
            name_at += n.len() + 1;
        }
        d
    }

    #[test]
    fn reads_import_names() {
        let d = fake_pe(&["KERNEL32.dll", "vulkan-1.dll", "api-ms-win-core-path-l1-1-0.dll"]);
        assert_eq!(pe_imports(&d), Some(vec!["KERNEL32.dll".to_string(), "vulkan-1.dll".to_string(), "api-ms-win-core-path-l1-1-0.dll".to_string()]));
    }

    /// 手動檢查用：在放了 libmpv-2.dll 的資料夾執行（cargo test -- --ignored real_libmpv）。
    /// 確認真的 libmpv 讀得出匯入表，而且裡面有 vulkan-1.dll（這就是沒裝 Vulkan 的電腦開不起來的原因）
    #[test]
    #[ignore]
    fn real_libmpv_imports_vulkan() {
        let d = std::fs::read("libmpv-2.dll").expect("目前資料夾沒有 libmpv-2.dll");
        let names = pe_imports(&d).expect("讀不出匯入表");
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("vulkan-1.dll")), "{names:?}");
        assert!(names.iter().any(|n| n.eq_ignore_ascii_case("KERNEL32.dll")));
        // 截掉後半：要判成不完整
        assert_eq!(pe_imports(&d[..d.len() / 2]), None);
    }

    #[test]
    fn truncated_or_wrong_files_are_not_dlls() {
        let d = fake_pe(&["KERNEL32.dll"]);
        // 只下載到一半：區段的內容不在檔案裡
        assert_eq!(pe_imports(&d[..0x300]), None);
        assert_eq!(pe_imports(&d[..0x60]), None);
        assert_eq!(pe_imports(b"PK\x03\x04 this is a zip"), None);
        assert_eq!(pe_imports(&[]), None);
    }

    #[test]
    fn causes() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(classify(false, false, &[], 126), Cause::Missing);
        assert_eq!(classify(true, false, &[], 193), Cause::Corrupt);
        // 檔案完整、只少 vulkan-1.dll（大小寫不拘）
        assert_eq!(classify(true, true, &s(&["VULKAN-1.DLL"]), 126), Cause::NoVulkan);
        // Windows 7：少了一堆 api-ms-win-core，連帶 vulkan 也沒有
        let old = s(&["api-ms-win-core-path-l1-1-0.dll", "vulkan-1.dll"]);
        assert_eq!(classify(true, true, &old, 126), Cause::OldWindows(old.clone()));
        assert_eq!(classify(true, true, &s(&["SHCORE.dll"]), 126), Cause::OldWindows(s(&["SHCORE.dll"])));
        assert_eq!(classify(true, true, &s(&["vulkan-1.dll", "AVRT.dll"]), 126), Cause::Deps(s(&["vulkan-1.dll", "AVRT.dll"])));
        // 元件都在，Windows 說檔案格式不對
        assert_eq!(classify(true, true, &[], 193), Cause::Corrupt);
        assert_eq!(classify(true, true, &[], 5), Cause::Other(5));
    }

    #[test]
    fn zip_lookup_by_folder() {
        // 沒壓縮的 zip；crc_ok＝false 時故意寫錯檢查碼
        fn zip(files: &[(&str, &[u8])], crc_ok: bool) -> Vec<u8> {
            let (mut out, mut cd) = (Vec::new(), Vec::new());
            for (name, data) in files {
                let off = out.len() as u32;
                let (n, l) = (name.len() as u16, data.len() as u32);
                let crc = if crc_ok { crc32(data) } else { 1 };
                out.extend([0x50, 0x4b, 0x03, 0x04]);
                out.extend([0u8; 14]);
                out.extend(l.to_le_bytes());
                out.extend(l.to_le_bytes());
                out.extend(n.to_le_bytes());
                out.extend([0u8; 2]);
                out.extend(name.as_bytes());
                out.extend(*data);
                cd.extend([0x50, 0x4b, 0x01, 0x02]);
                cd.extend([0u8; 12]);
                cd.extend(crc.to_le_bytes());
                cd.extend(l.to_le_bytes());
                cd.extend(l.to_le_bytes());
                cd.extend(n.to_le_bytes());
                cd.extend([0u8; 12]);
                cd.extend(off.to_le_bytes());
                cd.extend(name.as_bytes());
            }
            let (start, size) = (out.len() as u32, cd.len() as u32);
            out.extend(cd);
            out.extend([0x50, 0x4b, 0x05, 0x06]);
            out.extend([0u8; 8]);
            out.extend(size.to_le_bytes());
            out.extend(start.to_le_bytes());
            out.extend([0u8; 2]);
            out
        }
        // 兩個同名檔案在不同資料夾，要拿 x64 的那個
        let (d32, d64) = (fake_pe(&["A32.dll"]), fake_pe(&["A64.dll"]));
        let files: &[(&str, &[u8])] = &[("RT/x86/vulkan-1.dll", &d32), ("RT/x64/vulkan-1.dll", &d64), ("RT/License.txt", b"text")];
        let z = zip(files, true);
        assert_eq!(zip_names(&z).len(), 3);
        assert_eq!(zip_take(&z, "vulkan-1.dll", Some("x64")).as_deref(), Ok(&d64[..]));
        assert_eq!(zip_take(&z, "VULKAN-1.DLL", None).as_deref(), Ok(&d32[..]));
        assert!(zip_take(&z, "libmpv-2.dll", None).is_err());
        // 不是 DLL 的內容不收
        assert!(zip_take(&z, "License.txt", None).is_err());
        // 檢查碼對不上（下載途中壞掉）不收
        assert!(zip_take(&zip(files, false), "vulkan-1.dll", Some("x64")).is_err());
    }

    /// 手動跑：AMBER_TEST_VULKAN 指向一份真的 vulkan-1.dll。確認簽章檢查認得 LunarG，也擋得住被改過的檔案
    #[test]
    #[ignore]
    fn real_vulkan_is_signed_by_lunarg() {
        let Ok(p) = std::env::var("AMBER_TEST_VULKAN") else { return };
        let p = std::path::PathBuf::from(p);
        assert_eq!(verify_signed(&p, "LunarG"), Ok(()));
        assert!(verify_signed(&p, "Microsoft").is_err());
        let mut d = std::fs::read(&p).unwrap();
        let i = d.len() / 2;
        d[i] ^= 0xFF;
        let bad = std::env::temp_dir().join("amber_vk_bad.dll");
        std::fs::write(&bad, d).unwrap();
        let r = verify_signed(&bad, "LunarG");
        let _ = std::fs::remove_file(&bad);
        assert!(r.is_err());
    }

    #[test]
    fn sha256_matches_known_values() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // 跨兩個區塊（56 個位元組，補位後剛好多出一塊）
        assert_eq!(sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
        // 一百萬個 a
        assert_eq!(sha256_hex(&vec![b'a'; 1_000_000]), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn mpv_hash_is_checked_only_when_known() {
        let abc = "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD";
        // 有雜湊：對的收（大小寫、前後空白不計），錯的不收
        assert!(mpv_hash_ok(b"abc", Some(abc)).is_ok());
        assert!(mpv_hash_ok(b"abc", Some(&format!(" {} ", abc.to_lowercase()))).is_ok());
        assert!(mpv_hash_ok(b"abd", Some(abc)).is_err());
        // 沒有雜湊可比（自己編譯的版本）：不擋
        assert!(mpv_hash_ok(b"abd", None).is_ok());
    }

    #[test]
    fn crc32_matches_known_values() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
