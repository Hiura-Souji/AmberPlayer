//! 使用說明：res/help.html（由 tools/make_help.py 從 README 產生）內嵌在程式裡，
//! 開啟時寫到暫存資料夾再用預設瀏覽器開啟（離線可用，不會有 CHM 被 Windows 封鎖的問題）。

const HTML: &str = include_str!("../res/help.html");

/// 操作手冊（AmberPlayer.chm，和主程式放在一起；沒有這個檔就不顯示選單項目）
pub fn manual() -> Option<std::path::PathBuf> {
    let p = crate::util::exe_dir().join("AmberPlayer.chm");
    p.is_file().then_some(p)
}

pub fn open_manual() {
    if let Some(p) = manual() {
        // 從瀏覽器下載的壓縮檔解出來的 CHM 帶有「來自網際網路」標記，Windows 會擋住內容（右半邊空白）
        let _ = std::fs::remove_file(format!("{}:Zone.Identifier", p.display()));
        crate::util::shell_open(&p.to_string_lossy(), None);
    }
}

/// 開啟使用說明；query 有值時直接搜尋
pub fn open(query: Option<&str>) {
    let mut page = HTML.to_string();
    if let Some(q) = query.map(str::trim).filter(|q| !q.is_empty()) {
        // 字串放進 JS：跳脫反斜線、引號與 </script>
        let js = q.replace('\\', "\\\\").replace('"', "\\\"").replace('<', "\\u003c");
        page = page.replacen("<script>", &format!("<script>window.AMBER_Q = \"{js}\";\n"), 1);
    }
    let p = std::env::temp_dir().join("AmberPlayer-help.html");
    if std::fs::write(&p, page).is_ok() {
        crate::util::shell_open(&p.to_string_lossy(), None);
    }
}
