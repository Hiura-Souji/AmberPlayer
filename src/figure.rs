//! 自訂主題自己的看板人物。
//!
//! 內建的琥珀娘寫死在程式裡（圖檔在 mascot\、台詞在語言檔）。這裡讓自訂主題帶自己的人物，
//! 寫在主題的設定檔裡，檔案都放在主題自己的資料夾：
//!
//! ```text
//! figure=站姿1.png|站姿2.png|站姿3.png    待機畫面右邊的人物，點一下換下一張（要 idle=acg 的版面）
//! figure_list=睡著.png|醒來.png           播放清單是空的時候站在上面的小人物；第二張是被點到那幾秒的樣子，可以不寫
//! ```
//!
//! 另外，主題的背景圖可以寫好幾張當成「場景」（`bg_image=緣側.jpg|祭典.jpg|河邊.jpg`）：
//! 人物本來就畫在背景圖裡的主題，沒有另外的人物圖時，點待機畫面右邊就換下一個場景。
//!
//! 台詞寫在主題資料夾的 `figure.txt`，一行一句，點一下說下一句；
//! `figure.en.txt`、`figure.ja.txt`、`figure.zh-CN.txt` 是其他語言的（沒有就用 figure.txt）。
//! 偏好設定的「看板娘」開關關掉時，這些一樣不顯示。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::RwLock;

/// 一個主題最多幾張人物圖、幾句台詞（防呆：壞掉的設定檔不要塞爆）
const MAX_IMAGES: usize = 24;
const MAX_LINES: usize = 64;
const MAX_LINE_CHARS: usize = 160;
/// 認得的圖檔副檔名
pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "bmp", "gif"];

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Figure {
    /// 待機畫面的人物圖（完整路徑）
    pub main: Vec<String>,
    /// 空播放清單的人物：[平常, 被點到]
    pub list: Vec<String>,
    /// 台詞
    pub lines: Vec<String>,
    /// 主題有幾個場景（背景圖）
    pub scenes: usize,
}

static CUR: RwLock<Option<Figure>> = RwLock::new(None);
/// 點了幾下（決定說哪一句）
static CLICKS: AtomicUsize = AtomicUsize::new(0);

/// 設定檔裡的檔名清單（用 | 隔開）。只收單純的檔名或主題資料夾裡的相對路徑：
/// 主題包是別人做的，不能讓它指到資料夾外面去
pub fn names(raw: &str) -> Vec<String> {
    raw.split('|')
        .map(|s| s.trim().trim_matches('"').to_string())
        .filter(|s| !s.is_empty() && !s.contains("..") && !s.contains(':') && !s.starts_with(['\\', '/']))
        .take(MAX_IMAGES)
        .collect()
}

fn is_image(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| IMAGE_EXTS.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// 清單裡實際存在的圖檔（完整路徑）
fn files(dir: &Path, raw: &str) -> Vec<String> {
    names(raw).iter().map(|n| dir.join(n)).filter(|p| is_image(p) && p.is_file()).map(|p| p.to_string_lossy().into_owned()).collect()
}

/// 這個語言的台詞檔（沒有專屬的就用 figure.txt）
pub fn lines_file(dir: &Path, lang: &str) -> PathBuf {
    let own = dir.join(format!("figure.{lang}.txt"));
    if lang != "zh-TW" && own.is_file() {
        own
    } else {
        dir.join("figure.txt")
    }
}

/// 台詞檔的內容：一行一句；空行和 ; 或 # 開頭的行不算
pub fn parse_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty() && !l.starts_with(';') && !l.starts_with('#'))
        .map(|l| l.chars().take(MAX_LINE_CHARS).collect())
        .take(MAX_LINES)
        .collect()
}

/// 讀出一個主題的看板人物（dir＝主題資料夾；空白＝內建主題，沒有）。scenes＝主題有幾張背景圖
pub fn load(dir: &str, fig: &str, list: &str, scenes: usize, lang: &str) -> Figure {
    if dir.is_empty() || (fig.trim().is_empty() && list.trim().is_empty() && scenes < 2) {
        return Figure::default();
    }
    let d = Path::new(dir);
    let main = files(d, fig);
    // 有東西可以點（人物圖，或兩個以上的場景）才需要台詞
    let lines = if main.is_empty() && scenes < 2 { Vec::new() } else { std::fs::read_to_string(lines_file(d, lang)).map(|t| parse_lines(&t)).unwrap_or_default() };
    Figure { main, list: files(d, list).into_iter().take(2).collect(), lines, scenes }
}

/// 照目前的主題重新讀一次（換主題、在主題製作裡改了之後）
pub fn reload() {
    let (dir, fig, list) = crate::theme::figure_raw();
    let f = load(&dir, &fig, &list, crate::theme::scenes().len(), &crate::lang::code());
    if let Ok(mut g) = CUR.write() {
        *g = Some(f);
    }
}

fn cur() -> Figure {
    CUR.read().ok().and_then(|g| g.clone()).unwrap_or_default()
}

/// 換了主題：從第一張開始
pub fn theme_changed() {
    CLICKS.store(0, Ordering::Relaxed);
    if crate::appcfg::ext("figure_step", "0") != "0" {
        crate::appcfg::set_ext_mem("figure_step", "0");
    }
}

fn step() -> usize {
    crate::appcfg::ext("figure_step", "0").parse().unwrap_or(0)
}

/// 目前的主題有沒有自己的待機畫面人物
pub fn main_active() -> bool {
    CUR.read().ok().is_some_and(|g| g.as_ref().is_some_and(|f| !f.main.is_empty()))
}

/// 點待機畫面右邊是不是換場景：主題有兩個以上的場景、沒有另外的人物圖，
/// 而且使用者沒有自己另外選背景圖（選了就照使用者的，場景用不到）
pub fn scene_mode() -> bool {
    let by_theme = CUR.read().ok().is_some_and(|g| g.as_ref().is_some_and(|f| f.main.is_empty() && f.scenes > 1));
    by_theme && crate::idlecfg::background().is_none()
}

/// 待機畫面右邊現在是不是由這個主題自己的人物或場景接手（不是的話是內建的琥珀娘，或什麼都沒有）
pub fn active() -> bool {
    main_active() || scene_mode()
}

/// 第 n 張（超過就從頭輪）
fn pick(list: &[String], n: usize) -> Option<String> {
    (!list.is_empty()).then(|| list[n % list.len()].clone())
}

/// 待機畫面上現在要畫哪一張
pub fn main_file() -> Option<String> {
    pick(&cur().main, step())
}

/// 再點一下會換成哪一張人物圖（只有一張時沒有下一張）
pub fn next_main() -> Option<String> {
    let f = cur();
    (f.main.len() > 1).then(|| pick(&f.main, step() + 1)).flatten()
}

/// 被點到了：換下一張人物圖；沒有人物圖的主題換下一個場景。回傳有沒有台詞要說
pub fn click() -> bool {
    let f = cur();
    if f.main.len() > 1 {
        crate::appcfg::set_ext("figure_step", &((step() + 1) % f.main.len()).to_string());
    } else if f.main.is_empty() && scene_mode() {
        crate::theme::scene_next();
    }
    CLICKS.fetch_add(1, Ordering::Relaxed);
    !f.lines.is_empty()
}

/// 現在要說的那一句（還沒點過、或沒有台詞＝None）
pub fn line() -> Option<String> {
    let n = CLICKS.load(Ordering::Relaxed);
    if n == 0 {
        return None;
    }
    pick(&cur().lines, n - 1)
}

/// 空播放清單上要畫哪一張（awake＝剛被點到；沒有第二張就一直用第一張）。主題沒有自己的＝None
pub fn list_file(awake: bool) -> Option<String> {
    let f = cur();
    f.list.get(awake as usize).or(f.list.first()).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("amber_figure_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn file_lists_stay_inside_the_theme_folder() {
        assert_eq!(names("a.png| b.png |\"c d.png\""), ["a.png", "b.png", "c d.png"]);
        assert_eq!(names("sub\\a.png"), ["sub\\a.png"]);
        // 指到資料夾外面的、絕對路徑的都不收
        assert!(names("..\\..\\secret.png|C:\\x.png|\\\\host\\x.png|/etc/x.png").is_empty());
        assert!(names("").is_empty() && names(" | ").is_empty());
        // 再多也只收前 24 張
        assert_eq!(names(&vec!["x.png"; 40].join("|")).len(), MAX_IMAGES);
    }

    #[test]
    fn a_theme_brings_its_own_figure_pictures_and_lines() {
        let d = temp("load");
        for n in ["a.png", "b.png", "sleep.png", "wake.png", "notes.txt"] {
            std::fs::write(d.join(n), "x").unwrap();
        }
        std::fs::write(d.join("figure.txt"), "\u{feff}; 註解\r\n你好\r\n\r\n  今天想看什麼？  \r\n# 這行也不算\r\n").unwrap();
        std::fs::write(d.join("figure.en.txt"), "Hello\r\n").unwrap();
        let dir = d.to_string_lossy().into_owned();
        // 不存在的檔、不是圖片的檔跳過
        let f = load(&dir, "a.png|missing.png|notes.txt|b.png", "sleep.png|wake.png|a.png", 0, "zh-TW");
        assert_eq!(f.main.len(), 2);
        assert!(f.main[0].ends_with("a.png") && f.main[1].ends_with("b.png"));
        assert_eq!(f.list.len(), 2);
        assert_eq!(f.lines, ["你好", "今天想看什麼？"]);
        // 其他語言有自己的檔就用它，沒有就用 figure.txt
        assert_eq!(load(&dir, "a.png", "", 0, "en").lines, ["Hello"]);
        assert_eq!(load(&dir, "a.png", "", 0, "ja").lines, ["你好", "今天想看什麼？"]);
        // 只設了播放清單的人物：待機畫面沒有，也不讀台詞
        let only_list = load(&dir, "", "sleep.png", 1, "zh-TW");
        assert!(only_list.main.is_empty() && only_list.lines.is_empty() && only_list.list.len() == 1);
        // 內建主題（沒有資料夾）、什麼都沒寫：沒有
        assert_eq!(load("", "a.png", "", 3, "zh-TW"), Figure::default());
        assert_eq!(load(&dir, "", "", 1, "zh-TW"), Figure::default());
        // 沒有人物圖、但背景有好幾個場景：一樣有台詞（點了換場景時說）
        let scenes = load(&dir, "", "", 3, "zh-TW");
        assert!(scenes.main.is_empty() && scenes.scenes == 3);
        assert_eq!(scenes.lines.len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pictures_and_lines_take_turns() {
        let v: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        assert_eq!(pick(&v, 0).as_deref(), Some("a"));
        assert_eq!(pick(&v, 2).as_deref(), Some("c"));
        assert_eq!(pick(&v, 3).as_deref(), Some("a"));
        assert_eq!(pick(&[], 5), None);
        // 太長的句子裁掉，句數也有上限
        let long = "字".repeat(500);
        assert_eq!(parse_lines(&long)[0].chars().count(), MAX_LINE_CHARS);
        assert_eq!(parse_lines(&"a\n".repeat(200)).len(), MAX_LINES);
    }
}
