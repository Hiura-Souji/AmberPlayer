//! 主題製作：在偏好設定裡直接改目前的自訂主題，改了馬上看得到，不用自己編 .ini。
//!
//! 編的就是主題資料夾裡那個 .ini（portable_config\themes\<名稱>\theme.ini，淺色版是 theme_light.ini），
//! 所以用這裡做的和自己手改的是同一份檔，兩邊可以混著用；做好可以直接「匯出」成主題包。
//! 目前用的是內建主題時，第一次改就會以它為底建立一個新的自訂主題再改（內建主題本身不會被改到）。

use crate::lang::tr;
use crate::theme;
use std::path::{Path, PathBuf};

/// 可以個別指定的顏色（和 theme.rs 的 KEYS 相同，強調色 accent 另外放在第一頁）
pub const COLORS: &[&str] =
    &["bar_bg", "bar_text", "bar_icon", "track", "hover", "press", "panel_bg", "panel_text", "panel_dim", "panel_sel", "panel_hover", "idle_text", "idle_bg", "idle_card", "idle_dim", "outer"];

fn is_color(key: &str) -> bool {
    key == "accent" || COLORS.contains(&key)
}

/// 同一個項目在設定檔裡可能的寫法（名稱有中文和英文兩種）
fn aliases(key: &str) -> &[&str] {
    match key {
        "name" => &["名稱", "name"],
        "author" => &["作者", "author"],
        "link" => &["網址", "link"],
        _ => &[],
    }
}

fn key_of(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().trim_start_matches('\u{feff}');
    if t.starts_with(';') || t.starts_with('#') {
        return None;
    }
    t.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
}

fn matches_key(k: &str, key: &str) -> bool {
    k == key || aliases(key).contains(&k)
}

/// 設定檔裡這個項目的值（沒寫回傳 None）；同一個項目寫了好幾次時，後面的算數
pub fn get_line(text: &str, key: &str) -> Option<String> {
    text.lines().filter_map(key_of).filter(|(k, _)| matches_key(k, key)).map(|(_, v)| v.trim_matches('"').to_string()).next_back()
}

/// 把設定檔裡的這個項目改成 value（None＝拿掉，回到跟著底的主題）。其他行、註解原樣保留
pub fn set_line(text: &str, key: &str, value: Option<&str>) -> String {
    let eol = if text.contains("\r\n") || !text.contains('\n') { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut done = false;
    for line in text.lines() {
        match key_of(line) {
            Some((k, _)) if matches_key(k, key) => {
                // 只留一行：第一次出現的位置放新的值，重複的拿掉
                if let (Some(v), false) = (value, done) {
                    out.push(format!("{k}={v}"));
                }
                done = true;
            }
            _ => out.push(line.to_string()),
        }
    }
    if let (Some(v), false) = (value, done) {
        let k = aliases(key).first().copied().unwrap_or(key);
        out.push(format!("{k}={v}"));
    }
    let mut s = out.join(eol);
    if !s.is_empty() {
        s.push_str(eol);
    }
    s
}

/// 目前主題的設定檔（自訂主題才有）
fn cur_file() -> Option<PathBuf> {
    let id = theme::cur_id();
    theme::all().into_iter().find(|t| t.id == id)?.file
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

fn yn(b: bool) -> String {
    if b { "yes" } else { "no" }.to_string()
}

/// 偏好設定要顯示的值：設定檔有寫就用寫的；沒寫的話，開關、滑桿、樣式顯示目前實際的樣子，顏色顯示「預設」（空白）
pub fn value(key: &str) -> String {
    let c = theme::cur();
    let raw = cur_file().and_then(|p| get_line(&read(&p), key));
    match key {
        "name" => raw.unwrap_or_else(cur_name),
        "base" => raw.unwrap_or_else(|| if cur_file().is_some() { theme::DEFAULT_ID.to_string() } else { theme::cur_id() }),
        "bg_image" => raw.unwrap_or_default(),
        "glass" => raw.unwrap_or_else(|| yn(c.glass)),
        "float" => raw.unwrap_or_else(|| yn(c.float)),
        "glass_alpha" => raw.unwrap_or_else(|| c.glass_a.to_string()),
        "radius" => raw.unwrap_or_else(|| c.radius.to_string()),
        "bar" => raw.unwrap_or_else(|| theme::BAR_KEYS.get(c.bar as usize).copied().unwrap_or("classic").to_string()),
        "idle" => raw.unwrap_or_else(|| theme::IDLE_KEYS.get(c.idle as usize).copied().unwrap_or("logo").to_string()),
        k if is_color(k) => raw.map(|v| v.trim_start_matches('#').to_string()).unwrap_or_default(),
        _ => raw.unwrap_or_default(),
    }
}

fn cur_name() -> String {
    let id = theme::cur_id();
    theme::all().into_iter().find(|t| t.id == id).map(|t| t.name).unwrap_or_default()
}

/// 寫進設定檔的樣子：顏色加 #，空白的顏色和背景圖＝拿掉這一行
fn file_value(key: &str, value: &str) -> Option<String> {
    let v = value.trim();
    if is_color(key) {
        return theme::hex(v).map(|_| format!("#{}", v.trim_start_matches('#').to_uppercase()));
    }
    if v.is_empty() && matches!(key, "bg_image" | "name" | "author" | "link") {
        return None;
    }
    if key == "link" {
        // 只收 http／https 的網址，其他的當成沒填
        let l = theme::safe_link(v);
        return (!l.is_empty()).then_some(l);
    }
    Some(v.to_string())
}

/// 套用一項修改。回傳 true＝這次順便建立了新主題（整頁要重新整理）
pub fn set(key: &str, value: &str) -> bool {
    // 值沒變就不動（進到這一頁時，控制項初始化也會來問一次）
    if cur_file().is_some() && self::value(key) == value.trim() {
        return false;
    }
    let created = cur_file().is_none();
    let Some(file) = cur_file().or_else(|| create(&tr("te.default_name"))) else { return false };
    let text = read(&file);
    let new = set_line(&text, key, file_value(key, value).as_deref());
    if new != text {
        if let Err(e) = std::fs::write(&file, new) {
            crate::util::msgbox(crate::prefs::hwnd(), &format!("{}：{e}", file.display()), windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
            return created;
        }
    }
    reapply();
    created
}

/// 「本頁恢復預設」：把這些項目從主題檔拿掉（回到跟著底的主題）。名稱和底不動；目前是內建主題時沒有東西可以拿
pub fn reset(keys: &[String]) {
    let Some(file) = cur_file() else { return };
    let mut text = read(&file);
    for k in keys.iter().filter(|k| !matches!(k.as_str(), "name" | "base")) {
        text = set_line(&text, k, None);
    }
    if std::fs::write(&file, text).is_ok() {
        reapply();
    }
}

/// 重新讀一次目前的主題，主視窗和偏好設定都換上新的樣子
fn reapply() {
    crate::app::set_theme(&theme::cur_id());
    crate::prefs::retheme();
}

/// themes 裡還沒被用掉的資料夾：「名稱」「名稱 2」「名稱 3」…，連同用到第幾個
fn free_folder(name: &str) -> (PathBuf, u32) {
    let base = crate::themepack::safe_name(name, "theme");
    let root = theme::themes_dir();
    (1..1000).map(|i| (root.join(numbered(&base, i)), i)).find(|(p, _)| !p.exists()).unwrap_or_else(|| (root.join(&base), 1))
}

/// 第 2 個以後在名稱後面加編號
fn numbered(name: &str, i: u32) -> String {
    if i <= 1 { name.to_string() } else { format!("{name} {i}") }
}

/// 新主題的設定檔內容
fn new_ini(name: &str, base: &str) -> String {
    format!("; 琥珀影音自訂主題。可以在「偏好設定 › 主題製作」裡改，也可以直接改這個檔\r\n名稱={name}\r\nbase={base}\r\n")
}

/// 以目前的主題為底建立新主題並切換過去：內建主題當「底」，自訂主題則整份複製（含背景圖）。
/// 回傳新主題的設定檔
pub fn create(name: &str) -> Option<PathBuf> {
    let name = name.trim();
    let name = if name.is_empty() { tr("te.default_name") } else { name.to_string() };
    let light = !theme::cur().dark;
    let (dir, nth) = free_folder(&name);
    // 同名的已經有了：資料夾加了編號，顯示名稱也跟著加，選單裡才分得出來
    let name = numbered(&name, nth);
    let stem = if light { "theme_light" } else { "theme" };
    let file = dir.join(format!("{stem}.ini"));
    std::fs::create_dir_all(&dir).ok()?;
    let text = match cur_file() {
        // 從自訂主題複製：設定照搬，名稱換新的；它指定的背景圖也帶過來
        Some(src) => {
            let old = read(&src);
            if let (Some(bg), Some(from)) = (get_line(&old, "bg_image"), src.parent()) {
                if from.join(&bg).is_file() {
                    let _ = std::fs::copy(from.join(&bg), dir.join(&bg));
                }
            }
            // 另一個明暗的版本也一起複製（名稱裡原本的主題名換成新的）
            if let Some(other) = pair_file(&src).filter(|p| p.is_file()) {
                let t = read(&other);
                if let Some(bg) = get_line(&t, "bg_image") {
                    if from_dir(&src).join(&bg).is_file() && !dir.join(&bg).exists() {
                        let _ = std::fs::copy(from_dir(&src).join(&bg), dir.join(&bg));
                    }
                }
                let old_name = get_line(&old, "name").unwrap_or_default();
                let t = set_line(&t, "name", Some(&pair_name(&get_line(&t, "name").unwrap_or_default(), &old_name, &name, light)));
                let _ = std::fs::write(dir.join(format!("{}.ini", theme::pair_stem(stem))), t);
            }
            set_line(&old, "name", Some(&name))
        }
        None => new_ini(&name, &theme::cur_id()),
    };
    std::fs::write(&file, text).ok()?;
    let folder = dir.file_name()?.to_string_lossy().into_owned();
    crate::app::set_theme(&format!("file:{folder}/{stem}"));
    crate::prefs::retheme();
    Some(file)
}

fn from_dir(file: &Path) -> &Path {
    file.parent().unwrap_or(Path::new("."))
}

/// 複製主題時，另一個明暗版本的新名稱：原本的名稱裡有舊主題名就換成新的（「貓耳娘 淺色」→「我的貓 淺色」），
/// 沒有的話用「新名稱＋深色／淺色」。cur_light＝目前（被複製的那一版）是淺色，另一版就是深色
fn pair_name(pair_old: &str, old: &str, new: &str, cur_light: bool) -> String {
    let (dark, light) = (tr("menu.mode_dark"), tr("menu.mode_light"));
    // 舊名稱去掉「深色／淺色」後剩下的部分，才是兩個版本共用的名字
    let plain = old.trim_end_matches(dark.as_str()).trim_end_matches(light.as_str()).trim();
    let new_plain = new.trim_end_matches(dark.as_str()).trim_end_matches(light.as_str()).trim();
    if !plain.is_empty() && pair_old.contains(plain) {
        return pair_old.replacen(plain, new_plain, 1);
    }
    format!("{new_plain} {}", if cur_light { dark } else { light })
}

/// 選單／按鈕「建立新主題…」：問名稱，以目前的主題為底建立
pub fn create_dialog() {
    crate::more::input_box(&tr("te.new_title"), &tr("te.new_prompt"), &tr("te.default_name"), |name| {
        if create(&name).is_some() {
            crate::prefs::rebuild_theme_pages();
        }
    });
}

/// 成對的另一個檔名：theme.ini ↔ theme_light.ini
fn pair_file(file: &Path) -> Option<PathBuf> {
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    Some(file.with_file_name(format!("{}.ini", theme::pair_stem(&stem))))
}

/// 「建立另一個版本」：目前是深色就建立淺色版（反過來也一樣），已經有的話直接切過去。
/// 新的那一版以「底」的另一個版本為底，背景圖、磨砂這些設定照目前這一版帶過去
pub fn create_pair() {
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION;
    let Some(file) = cur_file() else {
        crate::util::msgbox(crate::prefs::hwnd(), &tr("te.need_custom"), MB_ICONINFORMATION);
        return;
    };
    let Some(other) = pair_file(&file) else { return };
    let id = theme::cur_id();
    let Some(key) = id.strip_prefix("file:") else { return };
    let other_id = format!("file:{}", theme::pair_stem(key));
    if !other.exists() {
        let text = read(&file);
        let to_light = !key.ends_with("_light");
        let base = get_line(&text, "base").unwrap_or_else(|| theme::DEFAULT_ID.to_string());
        let other_base = theme::sibling(&base).unwrap_or(base);
        let name = get_line(&text, "name").unwrap_or_default();
        let (dark, light) = (tr("menu.mode_dark"), tr("menu.mode_light"));
        // 名稱：拿掉原本的「深色／淺色」再加上新的
        let plain = name.trim_end_matches(dark.as_str()).trim_end_matches(light.as_str()).trim().to_string();
        let mut new = set_line(&text, "base", Some(&other_base));
        new = set_line(&new, "name", Some(&format!("{plain} {}", if to_light { &light } else { &dark })));
        // 個別指定的顏色是照原本那一版配的，換到另一個明暗會不搭：拿掉，回到跟著底
        for c in COLORS {
            new = set_line(&new, c, None);
        }
        if std::fs::write(&other, new).is_err() {
            return;
        }
    }
    crate::app::set_theme(&other_id);
    crate::prefs::retheme();
    crate::prefs::rebuild_theme_pages();
}

/// 選了一張背景圖：複製到主題資料夾裡（主題才帶得走），設定檔只記檔名。回傳記下的檔名
pub fn set_background(src: &str) -> Option<String> {
    let src = Path::new(src);
    let created = cur_file().is_none();
    let file = cur_file().or_else(|| create(&tr("te.default_name")))?;
    let dir = file.parent()?;
    let name = crate::themepack::safe_name(&src.file_name()?.to_string_lossy(), "background.jpg");
    let dst = dir.join(&name);
    if src != dst {
        std::fs::copy(src, &dst).ok()?;
    }
    let text = read(&file);
    std::fs::write(&file, set_line(&text, "bg_image", Some(&name))).ok()?;
    reapply();
    if created {
        crate::prefs::rebuild_theme_pages();
    }
    Some(name)
}

// ───────────── 場景、看板人物、主題圖示 ─────────────

/// 要改的主題檔和它的資料夾；目前是內建主題就先以它為底建立一個。第三個值＝這次順便建立了新主題
fn target() -> Option<(PathBuf, PathBuf, bool)> {
    let created = cur_file().is_none();
    let file = cur_file().or_else(|| create(&tr("te.default_name")))?;
    let dir = file.parent()?.to_path_buf();
    Some((file, dir, created))
}

/// 改完之後：整個程式換上新的樣子；剛剛才建立主題的話，偏好設定的主題頁也要重排
fn applied(created: bool) {
    reapply();
    if created {
        crate::prefs::rebuild_theme_pages();
    }
}

/// 把一個檔複製進主題資料夾（主題才帶得走），回傳存下的檔名。
/// 資料夾裡已經有同名但內容不同的檔，就在檔名後面加編號，不蓋掉原本的
fn copy_in(dir: &Path, src: &Path, fallback: &str) -> Option<String> {
    let name = crate::themepack::safe_name(&src.file_name()?.to_string_lossy(), fallback);
    let data = std::fs::read(src).ok()?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((a, b)) => (a.to_string(), format!(".{b}")),
        None => (name.clone(), String::new()),
    };
    for i in 1..200 {
        let cand = if i == 1 { name.clone() } else { format!("{stem}-{i}{ext}") };
        let dst = dir.join(&cand);
        match std::fs::read(&dst) {
            // 就是同一個檔（或內容一樣）：直接用
            Ok(old) if old == data => return Some(cand),
            Ok(_) => continue,
            Err(_) => return std::fs::write(&dst, &data).ok().map(|_| cand),
        }
    }
    None
}

/// 設定檔裡用 | 隔開的檔名清單
fn list_of(text: &str, key: &str) -> Vec<String> {
    get_line(text, key).map(|v| v.split('|').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default()
}

/// 把選的圖複製進主題資料夾，接在 key 那個清單後面。回傳（加了幾張, 現在共幾張）
fn append_images(key: &str, srcs: &[String], fallback: &str) -> Option<(usize, usize)> {
    let (file, dir, created) = target()?;
    let text = read(&file);
    let mut list = list_of(&text, key);
    let mut added = 0;
    for s in srcs {
        if let Some(name) = copy_in(&dir, Path::new(s), fallback) {
            if !list.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                list.push(name);
                added += 1;
            }
        }
    }
    if added > 0 {
        std::fs::write(&file, set_line(&text, key, Some(&list.join("|")))).ok()?;
    }
    applied(created);
    Some((added, list.len()))
}

/// 把 key 那一行從主題檔拿掉（圖檔留在資料夾裡，不刪）
fn drop_key(key: &str) {
    let Some(file) = cur_file() else { return };
    let text = read(&file);
    let new = set_line(&text, key, None);
    if new != text && std::fs::write(&file, new).is_ok() {
        reapply();
    }
}

fn image_filter() -> [String; 4] {
    [tr("te.filter_image"), "*.png;*.jpg;*.jpeg;*.bmp;*.gif".to_string(), tr("app.filter_all"), "*.*".to_string()]
}

fn pick_images(multi: bool) -> Vec<String> {
    let f = image_filter();
    crate::app::file_dialog_for(crate::prefs::hwnd(), &[&f[0], &f[1], &f[2], &f[3]], multi)
}

fn info(msg: &str) {
    crate::util::msgbox(crate::prefs::hwnd(), msg, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION);
}

fn warn(msg: &str) {
    crate::util::msgbox(crate::prefs::hwnd(), msg, windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING);
}

/// 「加入場景圖…」：背景圖可以有好幾張，在待機畫面右邊點一下換下一張
pub fn add_scenes_dialog() {
    let files = pick_images(true);
    if files.is_empty() {
        return;
    }
    match append_images("bg_image", &files, "scene.jpg") {
        Some((_, n)) => info(&tr("te.scene_added").replace("{0}", &n.to_string())),
        None => warn(&tr("te.copy_fail")),
    }
}

/// 「加入人物圖…」：待機畫面右邊的人物，點一下換下一張
pub fn add_figures_dialog() {
    let files = pick_images(true);
    if files.is_empty() {
        return;
    }
    match append_images("figure", &files, "figure.png") {
        Some((_, n)) => {
            // 人物只會出現在 ACG 的待機畫面版面上：不是的話提醒一聲
            let note = if theme::cur().idle == theme::IDLE_ACG { String::new() } else { format!("\n\n{}", tr("te.fig_need_acg")) };
            info(&format!("{}{note}", tr("te.fig_added").replace("{0}", &n.to_string())));
        }
        None => warn(&tr("te.copy_fail")),
    }
}

pub fn clear_figures() {
    drop_key("figure");
}

/// 「編輯台詞…」：打開主題資料夾裡的 figure.txt（沒有就先放一份帶說明的）
pub fn edit_lines() {
    let Some((_, dir, created)) = target() else { return };
    let p = dir.join("figure.txt");
    if !p.exists() {
        let _ = std::fs::write(&p, tr("te.lines_template").replace("\r\n", "\n").replace('\n', "\r\n"));
    }
    if created {
        applied(true);
    }
    crate::textedit::open(&p, crate::textedit::Kind::Lines);
}

/// 「空播放清單的人物」：slot 0＝平常、1＝被點到的那幾秒
pub fn list_figure_dialog(slot: usize) {
    let Some(src) = pick_images(false).into_iter().next() else { return };
    let done = (|| {
        let (file, dir, created) = target()?;
        let text = read(&file);
        let mut list = list_of(&text, "figure_list");
        let name = copy_in(&dir, Path::new(&src), "list.png")?;
        // 還沒設「平常」就先設「被點到」：兩張先用同一張
        while list.len() <= slot {
            list.push(name.clone());
        }
        list[slot] = name;
        list.truncate(2);
        std::fs::write(&file, set_line(&text, "figure_list", Some(&list.join("|")))).ok()?;
        applied(created);
        Some(())
    })();
    if done.is_none() {
        warn(&tr("te.copy_fail"));
    }
}

pub fn clear_list_figures() {
    drop_key("figure_list");
}

/// 「主題圖示…」：選 .ico 就直接用；選圖片就轉成各種尺寸的圖示。存成主題資料夾裡的 icon.ico
pub fn icon_dialog() {
    let (a, b) = (tr("te.filter_icon"), tr("app.filter_all"));
    let Some(src) = crate::app::file_dialog_for(crate::prefs::hwnd(), &[&a, "*.ico;*.png;*.jpg;*.jpeg;*.bmp;*.gif", &b, "*.*"], false).into_iter().next() else { return };
    let done = (|| {
        let (_, dir, created) = target()?;
        let data = if src.to_ascii_lowercase().ends_with(".ico") { std::fs::read(&src).ok()? } else { crate::appicon::image_to_ico(&src)? };
        std::fs::write(dir.join("icon.ico"), data).ok()?;
        applied(created);
        Some(())
    })();
    if done.is_none() {
        warn(&tr("te.icon_fail"));
    }
}

/// 拿掉主題自己的圖示（回到照強調色自動換色）
pub fn clear_icon() {
    let Some(file) = cur_file() else { return };
    if let Some(dir) = file.parent().filter(|d| *d != theme::themes_dir()) {
        let p = dir.join("icon.ico");
        if p.is_file() && std::fs::remove_file(&p).is_ok() {
            reapply();
        }
    }
}

/// 「關於這個主題…」：名稱、作者、網址；有網址的話問要不要開
pub fn about_dialog(owner: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONINFORMATION, MB_YESNO};
    let id = theme::cur_id();
    let Some(t) = theme::all().into_iter().find(|t| t.id == id) else { return };
    let mut msg = format!("{}：{}", tr("te.about_name"), t.name);
    msg.push_str(&format!("\n{}：{}", tr("te.about_author"), if t.author.is_empty() { tr("te.about_none") } else { t.author.clone() }));
    if t.link.is_empty() {
        crate::util::msgbox(owner, &msg, MB_ICONINFORMATION);
        return;
    }
    msg.push_str(&format!("\n{}：{}\n\n{}", tr("te.about_link"), t.link, tr("te.about_open")));
    if crate::util::msgbox(owner, &msg, MB_YESNO | MB_ICONINFORMATION) == IDYES {
        crate::util::shell_open(&t.link, None);
    }
}

/// 背景圖那一格打的是路徑（不是放在主題資料夾裡的檔名）
pub fn is_path(v: &str) -> bool {
    let v = v.trim().trim_matches('"');
    v.contains(['\\', '/', ':'])
}

/// 「以哪個主題為底」的清單：內建主題
pub fn bases() -> Vec<(String, String)> {
    theme::all().into_iter().filter(|t| t.file.is_none()).map(|t| (t.id, t.name)).collect()
}

/// 控制列樣式
pub fn bars() -> Vec<(String, String)> {
    theme::BAR_KEYS.iter().map(|k| (k.to_string(), crate::bar::BAR_STYLES.iter().find(|(id, _)| id == k).map(|(_, l)| tr(l)).unwrap_or_else(|| k.to_string()))).collect()
}

/// 待機畫面樣式
pub fn idles() -> Vec<(String, String)> {
    theme::IDLE_KEYS.iter().map(|k| (k.to_string(), tr(&format!("te.idle.{k}")))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "; 註解\r\n名稱=我的主題\r\nbase=acg\r\naccent=#6EC6FF\r\n; bar_bg=#000000\r\n";

    #[test]
    fn lines_are_read_replaced_added_and_removed() {
        assert_eq!(get_line(SAMPLE, "base").as_deref(), Some("acg"));
        assert_eq!(get_line(SAMPLE, "name").as_deref(), Some("我的主題"));
        // 註解掉的不算
        assert_eq!(get_line(SAMPLE, "bar_bg"), None);
        // 改：原地換掉，其他行不動
        let t = set_line(SAMPLE, "accent", Some("#FF8A4C"));
        assert_eq!(t, "; 註解\r\n名稱=我的主題\r\nbase=acg\r\naccent=#FF8A4C\r\n; bar_bg=#000000\r\n");
        // 加：放最後
        let t = set_line(SAMPLE, "glass", Some("yes"));
        assert!(t.ends_with("; bar_bg=#000000\r\nglass=yes\r\n"));
        // 拿掉
        let t = set_line(SAMPLE, "accent", None);
        assert!(!t.contains("accent=") && t.contains("base=acg"));
        // 名稱：中文、英文兩種寫法都認；原本用哪一種就照用，新寫的用中文
        assert_eq!(set_line("name=a\r\n", "name", Some("b")), "name=b\r\n");
        assert_eq!(set_line("", "name", Some("b")), "名稱=b\r\n");
        // 同一個項目寫了兩次：只留一行
        assert_eq!(set_line("base=a\nbase=b\n", "base", Some("c")), "base=c\n");
        assert_eq!(get_line("base=a\nbase=b\n", "base").as_deref(), Some("b"));
    }

    #[test]
    fn values_are_written_the_way_the_theme_file_expects() {
        assert_eq!(file_value("accent", "6ec6ff").as_deref(), Some("#6EC6FF"));
        assert_eq!(file_value("bar_bg", "#101010").as_deref(), Some("#101010"));
        // 顏色按了「預設」（空白）、背景圖清掉：拿掉那一行
        assert_eq!(file_value("accent", ""), None);
        assert_eq!(file_value("bg_image", " "), None);
        assert_eq!(file_value("glass", "yes").as_deref(), Some("yes"));
        assert_eq!(file_value("glass_alpha", "60").as_deref(), Some("60"));
    }

    #[test]
    fn the_other_variant_is_renamed_along_with_a_copied_theme() {
        let (dark, light) = (tr("menu.mode_dark"), tr("menu.mode_light"));
        // 共用的名字換成新的，後面的「淺色」留著
        assert_eq!(pair_name(&format!("貓耳娘 {light}"), "貓耳娘", "我的貓", false), format!("我的貓 {light}"));
        assert_eq!(pair_name("貓耳娘", &format!("貓耳娘 {light}"), "我的貓", true), "我的貓");
        // 兩個版本的名字沒有共通的部分：用新名稱加上明暗
        assert_eq!(pair_name("Day", "Night", "Sakura", false), format!("Sakura {light}"));
        assert_eq!(pair_name("Night", "Day", "Sakura", true), format!("Sakura {dark}"));
    }

    #[test]
    fn a_second_theme_of_the_same_name_gets_a_number() {
        assert_eq!(numbered("我的主題", 1), "我的主題");
        assert_eq!(numbered("我的主題", 2), "我的主題 2");
    }

    #[test]
    fn typed_background_paths_are_told_from_file_names() {
        assert!(is_path(r"D:\圖\wall.png") && is_path("\"C:/a b/wall.jpg\"") && is_path(r"..\wall.png"));
        assert!(!is_path("wall.png") && !is_path(" 夜櫻 2.jpg ") && !is_path(""));
    }

    #[test]
    fn a_new_theme_file_is_recognised_as_a_theme() {
        let t = new_ini("我的主題", "acg_light");
        assert!(crate::themepack::is_theme_ini(&t));
        assert_eq!(get_line(&t, "name").as_deref(), Some("我的主題"));
        assert_eq!(get_line(&t, "base").as_deref(), Some("acg_light"));
    }
}
