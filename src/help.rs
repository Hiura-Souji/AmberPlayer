//! 使用說明：res/help*.html（由 tools/make_help.py 從各語言的 README 產生）內嵌在程式裡，
//! 開啟時寫到暫存資料夾再用預設瀏覽器開啟（離線可用，不會有 CHM 被 Windows 封鎖的問題）。

const HTML: &str = include_str!("../res/help.html");
const HTML_CN: &str = include_str!("../res/help.zh-CN.html");
const HTML_EN: &str = include_str!("../res/help.en.html");
const HTML_JA: &str = include_str!("../res/help.ja.html");

/// 語言分類：正體中文、简体中文、日本語，其餘用英文
#[derive(Clone, Copy, PartialEq, Debug)]
enum DocLang {
    Tw,
    Cn,
    Ja,
    En,
}

fn doc_lang(lang: &str) -> DocLang {
    let l = lang.to_ascii_lowercase();
    if l.is_empty() || l == "zh" || l.starts_with("zh-tw") || l.starts_with("zh-hk") || l.starts_with("zh-mo") || l.starts_with("zh-hant") {
        DocLang::Tw
    } else if l.starts_with("zh") {
        DocLang::Cn
    } else if l.starts_with("ja") {
        DocLang::Ja
    } else {
        DocLang::En
    }
}

/// 目前介面語言的使用說明網頁
fn guide(lang: &str) -> &'static str {
    match doc_lang(lang) {
        DocLang::Tw => HTML,
        DocLang::Cn => HTML_CN,
        DocLang::Ja => HTML_JA,
        DocLang::En => HTML_EN,
    }
}

/// 各語言操作手冊的檔名，依優先順序（CHM 的目錄只能用一種編碼，所以一種語言一個檔）：
/// 正體中文 AmberPlayer.chm、简体 AmberPlayer.zh-CN.chm、English AmberPlayer.en.chm、日本語 AmberPlayer.ja.chm。
/// 沒有該語言的手冊時：中文退回正體中文，其他語言先找英文
pub fn manual_names(lang: &str) -> Vec<&'static str> {
    const TW: &str = "AmberPlayer.chm";
    const CN: &str = "AmberPlayer.zh-CN.chm";
    const EN: &str = "AmberPlayer.en.chm";
    const JA: &str = "AmberPlayer.ja.chm";
    match doc_lang(lang) {
        DocLang::Tw => vec![TW],
        DocLang::Cn => vec![CN, TW],
        DocLang::Ja => vec![JA, EN, TW],
        DocLang::En => vec![EN, TW],
    }
}

/// 目前介面語言要開的操作手冊（和主程式放在一起；一本都沒有就不顯示選單項目）
pub fn manual() -> Option<std::path::PathBuf> {
    let dir = crate::util::exe_dir();
    manual_names(&crate::lang::code()).into_iter().map(|n| dir.join(n)).find(|p| p.is_file())
}

/// 目前介面語言自己的那一本在不在（不在的話啟動時會自動補檔）
pub fn manual_missing() -> bool {
    let dir = crate::util::exe_dir();
    manual_names(&crate::lang::code()).first().is_some_and(|n| !dir.join(n).is_file())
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
    let mut page = guide(&crate::lang::code()).to_string();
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

#[cfg(test)]
mod tests {
    use super::manual_names;

    #[test]
    fn manual_follows_the_interface_language() {
        assert_eq!(manual_names("zh-TW"), ["AmberPlayer.chm"]);
        assert_eq!(manual_names(""), ["AmberPlayer.chm"]);
        assert_eq!(manual_names("zh-CN")[0], "AmberPlayer.zh-CN.chm");
        assert_eq!(manual_names("en")[0], "AmberPlayer.en.chm");
        assert_eq!(manual_names("ja")[0], "AmberPlayer.ja.chm");
        // 沒有自己語言的手冊：日文先退英文，最後才是正體中文
        assert_eq!(manual_names("ja"), ["AmberPlayer.ja.chm", "AmberPlayer.en.chm", "AmberPlayer.chm"]);
        assert_eq!(manual_names("ko"), ["AmberPlayer.en.chm", "AmberPlayer.chm"]);
        assert_eq!(manual_names("zh-CN").last(), Some(&"AmberPlayer.chm"));
    }

    #[test]
    fn user_guide_follows_the_interface_language() {
        use super::guide;
        assert!(guide("zh-TW").contains("<html lang=\"zh-Hant\">"));
        assert!(guide("").contains("<html lang=\"zh-Hant\">"));
        assert!(guide("zh-CN").contains("<html lang=\"zh-Hans\">"));
        assert!(guide("ja").contains("<html lang=\"ja\">"));
        assert!(guide("en").contains("<html lang=\"en\">"));
        assert!(guide("fr").contains("<html lang=\"en\">"));
        // 每一份都要有播放器塞搜尋關鍵字用的 <script>
        for l in ["zh-TW", "zh-CN", "ja", "en"] {
            assert!(guide(l).contains("<script>"), "{l}");
        }
    }
}
