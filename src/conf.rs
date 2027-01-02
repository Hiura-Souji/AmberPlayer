//! mpv.conf / input.conf 讀寫。
//! 只改動最上層（第一個 [profile] 之前）的設定，保留使用者的註解和 profile。

use crate::appcfg;
use std::collections::HashMap;
use std::path::PathBuf;

pub fn mpv_conf_path() -> PathBuf {
    appcfg::mpv_config_dir().join("mpv.conf")
}

/// 展開 mpv 路徑前綴 ~~/（設定資料夾）
pub fn expand_path(p: &str) -> PathBuf {
    let p = p.trim().trim_matches('"');
    for pre in ["~~/", "~~\\"] {
        if let Some(rest) = p.strip_prefix(pre) {
            return appcfg::mpv_config_dir().join(rest);
        }
    }
    PathBuf::from(p)
}

/// 實際的快捷鍵設定檔：mpv.conf 有 input-conf 就用它，否則為設定資料夾的 input.conf
pub fn input_conf_path() -> PathBuf {
    let m = ConfFile::load(mpv_conf_path()).map();
    match m.get("input-conf") {
        Some(v) if !v.trim().is_empty() => expand_path(v),
        _ => appcfg::mpv_config_dir().join("input.conf"),
    }
}

/// input.conf 已定義的按鍵（修飾鍵不分大小寫）。
/// skip_uosc：沒有載入 uosc 時（用琥珀影音自己的控制列），指向 uosc 的那幾行按了不會有反應，不算已定義，
/// 這樣琥珀影音自己的功能（例如 Ctrl+I 媒體資訊）才綁得上去
pub fn bound_keys(skip_uosc: bool) -> Vec<String> {
    bound_keys_in(&std::fs::read_to_string(input_conf_path()).unwrap_or_default(), skip_uosc)
}

/// 這一行的指令是不是交給 uosc 的
pub fn is_uosc_cmd(cmd: &str) -> bool {
    let c = cmd.trim_start();
    c.starts_with("script-binding uosc/") || c.starts_with("script-message-to uosc ")
}

fn bound_keys_in(text: &str, skip_uosc: bool) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let t = l.trim().trim_start_matches('\u{feff}');
            if t.is_empty() || t.starts_with('#') {
                return None;
            }
            let mut it = t.splitn(2, char::is_whitespace);
            let key = it.next()?;
            if skip_uosc && is_uosc_cmd(it.next().unwrap_or("")) {
                return None;
            }
            Some(normalize_key(key))
        })
        .collect()
}

/// 設定檔裡這個按鍵指定的指令（同一個鍵寫了好幾次時，後面的算數）；沒指定回傳 None
fn command_of(text: &str, key: &str) -> Option<String> {
    let want = normalize_key(key);
    text.lines()
        .filter_map(|l| {
            let t = l.trim().trim_start_matches('\u{feff}');
            if t.is_empty() || t.starts_with('#') {
                return None;
            }
            let mut it = t.splitn(2, char::is_whitespace);
            let k = it.next()?;
            let cmd = it.next().unwrap_or("").split(" #").next().unwrap_or("").split("\t#").next().unwrap_or("").trim();
            (normalize_key(k) == want).then(|| cmd.to_string())
        })
        .next_back()
}

/// 右鍵（不加 Ctrl／Shift／Alt）是不是用來叫出琥珀影音的選單：
/// 設定檔沒指定、指給琥珀影音的選單，或指給沒有載入的 uosc
fn right_is_menu_in(text: &str, no_uosc: bool) -> bool {
    match command_of(text, "MBTN_RIGHT") {
        None => true,
        Some(c) => c == "script-message rs-menu" || (no_uosc && is_uosc_cmd(&c)),
    }
}

/// 按鍵設定檔裡這個鍵（不加修飾鍵）指定的指令；沒寫＝None
pub fn bound_command(key: &str) -> Option<String> {
    command_of(&std::fs::read_to_string(input_conf_path()).unwrap_or_default(), key)
}

pub fn right_is_menu(no_uosc: bool) -> bool {
    right_is_menu_in(&std::fs::read_to_string(input_conf_path()).unwrap_or_default(), no_uosc)
}

pub fn normalize_key(k: &str) -> String {
    let parts: Vec<&str> = k.split('+').collect();
    let n = parts.len();
    parts
        .iter()
        .enumerate()
        .map(|(i, p)| if i + 1 < n || p.len() > 1 { p.to_lowercase() } else { p.to_string() })
        .collect::<Vec<_>>()
        .join("+")
}

/// 預設的 mpv 設定（與發行包 portable_config 裡的相同）
const DEFAULT_MPV_CONF: &str = include_str!("../dist/portable_config/mpv.conf");
/// mpv.conf 引用的條件設定組
const DEFAULT_PROFILES_CONF: &str = include_str!("../dist/portable_config/profiles.conf");

const DEFAULT_INPUT_CONF: &str = "\
# 琥珀影音快捷鍵（PotPlayer 風格），語法與 mpv 的 input.conf 相同
# 這裡沒有定義的按鍵仍然使用 mpv 預設值
# script-message rs-xxx 是琥珀影音自己的功能

MBTN_RIGHT      script-message rs-menu
MBTN_LEFT_DBL   cycle fullscreen
MBTN_MID        no-osd cycle mute
WHEEL_UP        no-osd add volume 5
WHEEL_DOWN      no-osd add volume -5

SPACE           script-message rs-playpause
ENTER           cycle fullscreen
KP_ENTER        cycle fullscreen
ESC             set fullscreen no

LEFT            osd-msg-bar seek -5
RIGHT           osd-msg-bar seek 5
Ctrl+LEFT       osd-msg-bar seek -30
Ctrl+RIGHT      osd-msg-bar seek 30
UP              no-osd add volume 5
DOWN            no-osd add volume -5
PGUP            playlist-prev
PGDWN           playlist-next
m               no-osd cycle mute

c               osd-msg add speed 0.1
x               osd-msg add speed -0.1
z               osd-msg set speed 1

i               script-message rs-stats
Ctrl+e          screenshot
Ctrl+t          cycle ontop

Ctrl+o          script-message rs-open
F3              script-message rs-open
F5              script-message rs-settings
F6              script-message rs-playlist
";

/// 第一次執行時建立預設設定檔
pub fn ensure_defaults() {
    // 使用外部 mpv 設定時不建立任何檔案，以免影響使用者原本的設定
    if appcfg::is_external() {
        return;
    }
    let dir = appcfg::mpv_config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if !mpv_conf_path().exists() {
        let _ = std::fs::write(mpv_conf_path(), DEFAULT_MPV_CONF.replace("\r\n", "\n").replace('\n', "\r\n"));
    }
    // mpv.conf 用 include 引用；檔案不在的話 mpv 會報錯
    let profiles = dir.join("profiles.conf");
    if !profiles.exists() && std::fs::read_to_string(mpv_conf_path()).is_ok_and(|t| t.contains("~~/profiles.conf")) {
        let _ = std::fs::write(&profiles, DEFAULT_PROFILES_CONF);
    }
    if !input_conf_path().exists() {
        let _ = std::fs::write(input_conf_path(), DEFAULT_INPUT_CONF.replace('\n', "\r\n"));
    } else if dir == crate::util::config_dir() {
        // 舊版預設的音量鍵會讓 mpv 在左上角跳文字；現在右上角有自己的音量提示，改成不顯示文字（只動自己的設定資料夾）
        if let Ok(t) = std::fs::read_to_string(input_conf_path()) {
            let fixed: Vec<String> = t
                .lines()
                .map(|l| {
                    let l = l.replace("osd-msg add volume", "no-osd add volume");
                    // 「按鍵  cycle mute」→「按鍵  no-osd cycle mute」
                    let body = l.trim_end();
                    if body.ends_with(" cycle mute") && !body.contains("no-osd") && !body.trim_start().starts_with('#') {
                        format!("{}no-osd cycle mute", &body[..body.len() - "cycle mute".len()])
                    } else {
                        l
                    }
                })
                .collect();
            let nl = if t.contains("\r\n") { "\r\n" } else { "\n" };
            let mut out = fixed.join(nl);
            if t.ends_with('\n') {
                out.push_str(nl);
            }
            if out != t {
                let _ = std::fs::write(input_conf_path(), out);
            }
        }
    }
}

pub struct ConfFile {
    pub path: PathBuf,
    lines: Vec<String>,
}

/// 解析一行 mpv.conf，回傳（選項名稱, 值）
pub fn parse_line(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with('#') || t.starts_with('[') {
        return None;
    }
    let t = t.strip_prefix("--").unwrap_or(t);
    match t.find('=') {
        Some(i) => {
            let key = t[..i].trim().to_string();
            if key.is_empty() {
                return None;
            }
            Some((key, parse_value(&t[i + 1..])))
        }
        None => {
            let key = t.split('#').next().unwrap_or("").trim();
            if key.is_empty() {
                return None;
            }
            match key.strip_prefix("no-") {
                Some(k) => Some((k.to_string(), "no".into())),
                None => Some((key.to_string(), "yes".into())),
            }
        }
    }
}

fn parse_value(raw: &str) -> String {
    let v = raw.trim_start();
    if let Some(rest) = v.strip_prefix('"') {
        return rest.split('"').next().unwrap_or("").to_string();
    }
    if let Some(rest) = v.strip_prefix('\'') {
        return rest.split('\'').next().unwrap_or("").to_string();
    }
    // %長度%內容（長度以位元組計）
    if let Some(rest) = v.strip_prefix('%') {
        if let Some(p) = rest.find('%') {
            if let Ok(n) = rest[..p].parse::<usize>() {
                let body = &rest[p + 1..];
                if let Some(s) = body.get(..n.min(body.len())) {
                    return s.to_string();
                }
            }
        }
    }
    v.split('#').next().unwrap_or("").trim_end().to_string()
}

/// 取代既有的設定行：保留原本的縮排、「 = 」排版與行尾註解
fn restyle(old: &str, key: &str, value: &str) -> String {
    let indent: String = old.chars().take_while(|c| c.is_whitespace()).collect();
    let body = old.trim_start();
    let eq = body.find('=');
    let sep = match eq {
        Some(i) => {
            let before = &body[..i];
            let after = &body[i + 1..];
            let l = before.len() - before.trim_end().len();
            let r = after.len() - after.trim_start().len();
            format!("{}={}", " ".repeat(l.min(40)), " ".repeat(r.min(1)))
        }
        None => "=".into(),
    };
    // 找值後面、不在引號內的 # 註解（%n% 格式不處理）
    let mut comment = String::new();
    if let Some(i) = eq {
        let val = &body[i + 1..];
        if !val.trim_start().starts_with('%') {
            let mut in_q: Option<char> = None;
            for (j, ch) in val.char_indices() {
                match (in_q, ch) {
                    (None, '"') | (None, '\'') => in_q = Some(ch),
                    (Some(q), c) if c == q => in_q = None,
                    (None, '#') => {
                        let pre = &val[..j];
                        let pad = pre.len() - pre.trim_end().len();
                        comment = format!("{}{}", " ".repeat(pad.max(1)), &val[j..]);
                        break;
                    }
                    _ => {}
                }
            }
        }
    }
    let v = fmt_value(value);
    // 原本有引號就保留引號
    let quoted = eq.is_some_and(|i| body[i + 1..].trim_start().starts_with('"')) && !v.starts_with('%') && !value.contains('"');
    let v = if quoted { format!("\"{value}\"") } else { v };
    format!("{indent}{key}{sep}{v}{comment}")
}

fn fmt_value(v: &str) -> String {
    let need = v.contains('#')
        || v.contains('"')
        || v.contains('\'')
        || v.starts_with('%')
        || v.starts_with(' ')
        || v.ends_with(' ');
    if need {
        format!("%{}%{}", v.len(), v)
    } else {
        v.to_string()
    }
}

impl ConfFile {
    pub fn load(path: PathBuf) -> ConfFile {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let lines = text.lines().map(|l| l.to_string()).collect();
        ConfFile { path, lines }
    }

    /// 最上層區段的結束位置（第一個 [profile]）
    fn top_end(&self) -> usize {
        self.lines
            .iter()
            .position(|l| l.trim_start().starts_with('['))
            .unwrap_or(self.lines.len())
    }

    pub fn map(&self) -> HashMap<String, String> {
        let mut m = HashMap::new();
        for l in &self.lines[..self.top_end()] {
            if let Some((k, v)) = parse_line(l) {
                m.insert(k, v);
            }
        }
        m
    }

    pub fn set(&mut self, key: &str, value: &str) {
        let line = format!("{key}={}", fmt_value(value));
        let end = self.top_end();
        let found = (0..end)
            .rev()
            .find(|&i| parse_line(&self.lines[i]).is_some_and(|(k, _)| k == key));
        match found {
            Some(i) => self.lines[i] = restyle(&self.lines[i], key, value),
            None if end == self.lines.len() => self.lines.push(line),
            None => {
                let mut pos = end;
                while pos > 0 && self.lines[pos - 1].trim().is_empty() {
                    pos -= 1;
                }
                self.lines.insert(pos, line);
            }
        }
    }

    pub fn remove(&mut self, key: &str) {
        let end = self.top_end();
        let mut i = 0;
        let mut limit = end;
        while i < limit {
            if parse_line(&self.lines[i]).is_some_and(|(k, _)| k == key) {
                self.lines.remove(i);
                limit -= 1;
            } else {
                i += 1;
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let mut s = self.lines.join("\r\n");
        s.push_str("\r\n");
        std::fs::write(&self.path, s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn right_click_goes_to_our_menu_unless_the_user_bound_it_elsewhere() {
        // 沒寫、寫給琥珀影音的選單：由介面直接開選單
        assert!(right_is_menu_in("F5 script-message rs-settings\n", false));
        assert!(right_is_menu_in("MBTN_RIGHT      script-message rs-menu\n", false));
        assert!(right_is_menu_in("MBTN_RIGHT script-message rs-menu   # 選單\n", false));
        // 寫給 uosc：uosc 沒載入時才算我們的
        assert!(right_is_menu_in(" MBTN_RIGHT        script-binding uosc/menu\n", true));
        assert!(!right_is_menu_in(" MBTN_RIGHT        script-binding uosc/menu\n", false));
        // 使用者指給別的功能：照他的；加了修飾鍵的是另一個鍵，不影響
        assert!(!right_is_menu_in("MBTN_RIGHT cycle pause\n", true));
        assert!(right_is_menu_in("Ctrl+MBTN_RIGHT context-menu\n", false));
        // 寫了兩次：後面的算數
        assert!(!right_is_menu_in("MBTN_RIGHT script-message rs-menu\nMBTN_RIGHT ignore\n", false));
    }

    #[test]
    fn uosc_bindings_count_as_unbound_when_uosc_is_off() {
        let text = "\u{feff}# 註解\r\nCtrl+i   script-binding uosc/keybinds   #! 工具 > 按鍵綁定列表\r\nCTRL+O script-message rs-open\r\nm script-message-to uosc flash-elements volume\r\n.  frame-step\r\n";
        // 有載入 uosc：四個都算已定義
        assert_eq!(bound_keys_in(text, false), vec!["ctrl+i", "ctrl+O", "m", "."]);
        // 沒載入 uosc：指向 uosc 的兩行不算
        assert_eq!(bound_keys_in(text, true), vec!["ctrl+O", "."]);
        assert!(is_uosc_cmd("  script-binding uosc/menu"));
        assert!(!is_uosc_cmd("script-message rs-info"));
        assert!(!is_uosc_cmd("script-binding stats/display-stats"));
    }

    #[test]
    fn parse() {
        assert_eq!(parse_line("vo=gpu-next # x"), Some(("vo".into(), "gpu-next".into())));
        assert_eq!(parse_line("--fs"), Some(("fs".into(), "yes".into())));
        assert_eq!(parse_line("no-border"), Some(("border".into(), "no".into())));
        assert_eq!(parse_line("title=\"a # b\""), Some(("title".into(), "a # b".into())));
        assert_eq!(parse_line("title=%5%a # b"), Some(("title".into(), "a # b".into())));
        assert_eq!(parse_line("# c"), None);
    }

    #[test]
    fn restyle_keeps_layout() {
        assert_eq!(restyle(" osd-duration             = 2000        # 毫秒", "osd-duration", "3000"), " osd-duration             = 3000        # 毫秒");
        assert_eq!(restyle(" osd-font = \"A B\"  # x", "osd-font", "C D"), " osd-font = \"C D\"  # x");
        assert_eq!(restyle("vo=gpu", "vo", "gpu-next"), "vo=gpu-next");
        assert_eq!(normalize_key("CTRL+o"), "ctrl+o");
        assert_eq!(normalize_key("Ctrl+O"), "ctrl+O");
        assert_eq!(normalize_key("ENTER"), "enter");
    }

    #[test]
    fn set_remove() {
        let mut c = ConfFile {
            path: PathBuf::new(),
            lines: vec!["a=1".into(), "".into(), "[p]".into(), "a=9".into()],
        };
        c.set("a", "2");
        c.set("b", "x#y");
        assert_eq!(c.lines[0], "a=2");
        assert_eq!(c.lines[1], "b=%3%x#y");
        assert_eq!(c.map().get("b").unwrap(), "x#y");
        c.remove("a");
        assert_eq!(c.map().get("a"), None);
        assert_eq!(c.lines.last().unwrap(), "a=9");
    }
}
