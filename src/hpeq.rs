//! 耳機校正：照耳機型號的量測結果把頻率響應修平（資料來自開放原始碼的 AutoEq 計畫，需要時才下載），
//! 也可以匯入自己的 Equalizer APO／AutoEq 設定檔。和 10 段等化器分開，兩個可以同時用。
//!
//! 另外可以「每個輸出裝置各記一套」：換到耳機用耳機那一套（等化器＋耳機校正），換回喇叭用喇叭那一套。
//!
//! 做法：設定檔（Preamp＋幾個 PK／LSC／HSC 濾波器，或 GraphicEQ）換成一串 ffmpeg 濾鏡，
//! 掛成 mpv 的 @rshp 音訊濾鏡。設定檔放在 portable_config\headphone_eq\，一個型號一個 .txt。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::{tr, trf};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

const LABEL: &str = "@rshp";
const INDEX_URLS: &[&str] = &["https://raw.githubusercontent.com/jaakkopasanen/AutoEq/master/results", "https://cdn.jsdelivr.net/gh/jaakkopasanen/AutoEq@master/results"];
/// 型號清單多久重新下載一次
const INDEX_MAX_AGE_DAYS: u64 = 30;

// ───────────── 設定檔：解析、換成濾鏡 ─────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Filter {
    pub kind: Kind,
    pub fc: f64,
    pub gain: f64,
    pub q: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Profile {
    /// 前級增益（dB），通常是負的，避免加強後破音
    pub preamp: f64,
    pub filters: Vec<Filter>,
    /// GraphicEQ 那種寫法：（頻率, 增益）
    pub graphic: Vec<(f64, f64)>,
}

/// 「Gain 6.5 dB」→ 6.5：抓關鍵字後面的第一個數字
fn number_after(line: &str, key: &str) -> Option<f64> {
    let lower = line.to_ascii_lowercase();
    let at = lower.find(&key.to_ascii_lowercase())? + key.len();
    let rest = line.get(at..)?.trim_start();
    let end = rest.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// 解析 Equalizer APO／AutoEq 的設定檔。沒有任何可用的濾波器回傳 None
pub fn parse(text: &str) -> Option<Profile> {
    let mut p = Profile::default();
    for raw in text.lines() {
        let line = raw.trim().trim_start_matches('\u{feff}');
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("preamp") {
            p.preamp = number_after(line, ":").unwrap_or(0.0).clamp(-30.0, 12.0);
        } else if lower.starts_with("filter") {
            let Some((_, body)) = line.split_once(':') else { continue };
            let words: Vec<&str> = body.split_whitespace().collect();
            if words.first().is_some_and(|w| w.eq_ignore_ascii_case("off")) {
                continue;
            }
            let kind = match words.get(1).map(|w| w.to_ascii_uppercase()).as_deref() {
                Some("PK" | "PEQ" | "MODAL") => Kind::Peak,
                Some("LS" | "LSC" | "LSQ") => Kind::LowShelf,
                Some("HS" | "HSC" | "HSQ") => Kind::HighShelf,
                _ => continue,
            };
            let (Some(fc), Some(gain)) = (number_after(body, "Fc"), number_after(body, "Gain")) else { continue };
            // 沒寫 Q 的棚架濾波器：用常見的 0.71
            let q = number_after(body, " Q").unwrap_or(0.71);
            if !(10.0..=24000.0).contains(&fc) || !(0.05..=50.0).contains(&q) || gain.abs() > 30.0 || gain == 0.0 {
                continue;
            }
            p.filters.push(Filter { kind, fc, gain, q });
        } else if lower.starts_with("graphiceq") {
            let Some((_, body)) = line.split_once(':') else { continue };
            for pair in body.split(';') {
                let mut it = pair.split_whitespace();
                if let (Some(f), Some(g)) = (it.next().and_then(|v| v.parse::<f64>().ok()), it.next().and_then(|v| v.parse::<f64>().ok())) {
                    if (10.0..=24000.0).contains(&f) && g.abs() <= 30.0 {
                        p.graphic.push((f, g));
                    }
                }
            }
        }
    }
    (!p.filters.is_empty() || p.graphic.len() >= 2).then_some(p)
}

fn num(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// 換成 ffmpeg 的濾鏡串（放在 mpv 的 lavfi=[…] 裡）
pub fn to_lavfi(p: &Profile) -> String {
    let mut parts = Vec::new();
    if p.preamp != 0.0 {
        parts.push(format!("volume={}dB", num(p.preamp)));
    }
    for f in &p.filters {
        let name = match f.kind {
            Kind::Peak => "equalizer",
            Kind::LowShelf => "bass",
            Kind::HighShelf => "treble",
        };
        parts.push(format!("{name}=f={}:t=q:w={}:g={}", num(f.fc), num(f.q), num(f.gain)));
    }
    if p.graphic.len() >= 2 {
        let entries: Vec<String> = p.graphic.iter().map(|(f, g)| format!("entry({},{})", num(*f), num(*g))).collect();
        parts.push(format!("firequalizer=gain_entry='{}'", entries.join(";")));
    }
    parts.join(",")
}

// ───────────── 目前的狀態 ─────────────

pub fn dir() -> PathBuf {
    crate::util::config_dir().join("headphone_eq")
}

/// （開著嗎, 設定檔名稱）。AmberPlayer.ini 的 hp_eq＝「on|名稱」或「off|名稱」
pub fn state() -> (bool, String) {
    split_state(&appcfg::ext("hp_eq", ""))
}

fn split_state(s: &str) -> (bool, String) {
    match s.split_once('|') {
        Some((on, name)) => (on == "on" && !name.is_empty(), name.to_string()),
        None => (false, String::new()),
    }
}

fn join_state(on: bool, name: &str) -> String {
    if name.is_empty() {
        String::new()
    } else {
        format!("{}|{name}", if on { "on" } else { "off" })
    }
}

fn profile_of(name: &str) -> Option<Profile> {
    parse(&String::from_utf8_lossy(&std::fs::read(dir().join(format!("{name}.txt"))).ok()?))
}

/// mpv 的音訊濾鏡裡現在有沒有這個標籤（沒有就不用移除，免得主控台多一行找不到的訊息）
pub fn has_af(label: &str) -> bool {
    let want = label.trim_start_matches('@');
    mpv().get_node("af").unwrap_or_default().as_array().iter().any(|f| f.get("label").and_then(|l| l.as_str()) == Some(want))
}

/// 套用到 mpv
pub fn apply(on: bool, name: &str) {
    let m = mpv();
    if has_af(LABEL) {
        let _ = m.command(&["af", "remove", LABEL]);
    }
    if !on {
        return;
    }
    if let Some(p) = profile_of(name) {
        let chain = to_lavfi(&p);
        if !chain.is_empty() {
            let _ = m.command(&["af", "add", &format!("{LABEL}:lavfi=[{chain}]")]);
        }
    }
}

/// 啟動時：套用上次的耳機校正
pub fn apply_saved() {
    let (on, name) = state();
    if on {
        apply(true, &name);
    }
}

/// 改狀態：存檔、套用、通知調整視窗更新
pub fn set_state(on: bool, name: &str) {
    appcfg::set_ext("hp_eq", &join_state(on, name));
    apply(on, name);
    remember();
    crate::adjust::refresh_hp();
}

/// 把一份設定檔存成某個名稱並啟用。內容解析不出來回傳 false
pub fn install(name: &str, text: &str) -> bool {
    if parse(text).is_none() {
        return false;
    }
    let name = crate::themepack::safe_name(name, "headphone");
    if std::fs::create_dir_all(dir()).is_err() || std::fs::write(dir().join(format!("{name}.txt")), text).is_err() {
        return false;
    }
    set_state(true, &name);
    true
}

/// 「匯入設定檔…」：選一個 Equalizer APO／AutoEq 的 .txt
pub fn import_dialog(owner: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONWARNING;
    let filter = format!("{} (*.txt)", tr("hp.filter"));
    let Some(path) = crate::util::open_dialog(owner, &[&filter, "*.txt"], &tr("hp.import")) else { return };
    let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let stem = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    // AutoEq 的檔名是「型號 ParametricEQ.txt」：名稱只留型號
    let name = ["ParametricEQ", "FixedBandEQ", "GraphicEQ"].iter().fold(stem, |n, suffix| n.trim_end_matches(suffix).trim().to_string());
    if install(&name, &text) {
        mpv().cmd(&["show-text", &trf("hp.applied", &[&name]), "3000"]);
    } else {
        crate::util::msgbox(owner, &tr("hp.bad_file"), MB_ICONWARNING);
    }
}

// ───────────── AutoEq 的型號清單 ─────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    /// 量測來源（oratory1990、crinacle…），有寫量測設備的話一起
    pub source: String,
    /// 清單裡的相對路徑（已經是網址編碼）
    pub path: String,
}

/// INDEX.md 的每一行：「- [型號](./來源/類型/型號) by 來源 on 設備」
pub fn parse_index(md: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    for line in md.lines() {
        let Some(rest) = line.trim().strip_prefix("- [") else { continue };
        let Some((name, rest)) = rest.split_once("](") else { continue };
        let Some((path, rest)) = rest.split_once(')') else { continue };
        // 型號本身有括號（「(ANC On)」）：路徑裡的括號沒有編碼，要找最後一個「) by 」
        let (path, rest) = match line.rfind(") by ") {
            Some(i) => {
                let start = line.find("](").map(|s| s + 2).unwrap_or(0);
                (&line[start..i], &line[i + 1..])
            }
            None => (path, rest),
        };
        let source = rest.trim().strip_prefix("by ").unwrap_or("").replace(" on ", " · ");
        let path = path.trim_start_matches("./").to_string();
        if name.is_empty() || path.is_empty() || path.contains("..") {
            continue;
        }
        out.push(Entry { name: name.to_string(), source, path });
    }
    out
}

/// 這個型號的設定檔網址（相對於 results）：路徑＋「/型號 ParametricEQ.txt」
pub fn profile_path(e: &Entry) -> String {
    let last = e.path.rsplit('/').next().unwrap_or("");
    format!("{}/{}%20ParametricEQ.txt", e.path, last)
}

fn index_file() -> PathBuf {
    crate::util::config_dir().join("_cache").join("autoeq_index.md")
}

fn index_is_fresh() -> bool {
    std::fs::metadata(index_file()).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age.as_secs() < INDEX_MAX_AGE_DAYS * 86400)
}

fn fetch(rel: &str) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for base in INDEX_URLS {
        match crate::http::download(&format!("{base}/{rel}")) {
            Ok(b) if !b.is_empty() => return Ok(b),
            Ok(_) => last = "empty".into(),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// 型號清單：快取還新就用快取，不然下載（下載失敗而有舊快取時用舊的）。在背景執行緒呼叫
pub fn load_index() -> Result<Vec<Entry>, String> {
    let file = index_file();
    if !index_is_fresh() {
        match fetch("INDEX.md") {
            Ok(b) => {
                if let Some(d) = file.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                let _ = std::fs::write(&file, &b);
            }
            Err(e) if !file.is_file() => return Err(e),
            Err(_) => {}
        }
    }
    let list = parse_index(&String::from_utf8_lossy(&std::fs::read(&file).map_err(|e| e.to_string())?));
    if list.is_empty() {
        return Err("empty list".into());
    }
    Ok(list)
}

/// 選了一個型號：在背景下載它的設定檔並套用
pub fn pick(e: Entry) {
    std::thread::spawn(move || {
        let text = fetch(&profile_path(&e)).map(|b| String::from_utf8_lossy(&b).into_owned());
        let name = format!("{} ({})", e.name, e.source.split(" · ").next().unwrap_or(""));
        match text {
            Ok(t) if install(&name, &t) => mpv().cmd(&["show-text", &trf("hp.applied", &[&e.name]), "3000"]),
            Ok(_) => mpv().cmd(&["show-text", &tr("hp.bad_file"), "4000"]),
            Err(err) => mpv().cmd(&["show-text", &trf("hp.dl_fail", &[&err]), "5000"]),
        }
    });
}

// ───────────── 每個輸出裝置各記一套 ─────────────

static CUR_DEV: Mutex<String> = Mutex::new(String::new());
static GEN: AtomicU32 = AtomicU32::new(0);

pub fn per_device_on() -> bool {
    appcfg::ext_on("eq_per_device", false)
}

fn dev_file() -> PathBuf {
    crate::util::config_dir().join("eq_devices.ini")
}

/// eq_devices.ini：一行一個裝置，「裝置名稱<Tab>等化器<Tab>耳機校正」
fn dev_parse(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split('\t');
            Some((it.next()?.trim().to_string(), it.next()?.to_string(), it.next().unwrap_or("").to_string()))
        })
        .filter(|(n, _, _)| !n.is_empty())
        .collect()
}

fn dev_upsert(list: &mut Vec<(String, String, String)>, name: &str, eq: &str, hp: &str) {
    match list.iter_mut().find(|e| e.0 == name) {
        Some(e) => {
            e.1 = eq.to_string();
            e.2 = hp.to_string();
        }
        None => list.push((name.to_string(), eq.to_string(), hp.to_string())),
    }
}

fn dev_text(list: &[(String, String, String)]) -> String {
    list.iter().map(|(n, e, h)| format!("{n}\t{e}\t{h}\r\n")).collect()
}

fn dev_all() -> Vec<(String, String, String)> {
    dev_parse(&std::fs::read_to_string(dev_file()).unwrap_or_default())
}

/// 目前輸出裝置的名稱（調整視窗顯示用）
pub fn current_device() -> String {
    CUR_DEV.lock().map(|g| g.clone()).unwrap_or_default()
}

/// 等化器或耳機校正改了：記到目前這個裝置名下
pub fn remember() {
    if !per_device_on() {
        return;
    }
    let dev = current_device();
    if dev.is_empty() {
        return;
    }
    let mut list = dev_all();
    dev_upsert(&mut list, &dev, &appcfg::get().eq, &appcfg::ext("hp_eq", ""));
    let _ = std::fs::write(dev_file(), dev_text(&list));
}

/// 現在聲音從哪個裝置出去：指定了裝置就是它，「自動」就是 Windows 的預設播放裝置
fn detect_device() -> String {
    let sel = mpv().get_str("audio-device").unwrap_or_default();
    if !sel.is_empty() && sel != "auto" {
        if let Some((_, desc, _)) = crate::extras::audio_devices().into_iter().find(|(n, _, _)| *n == sel) {
            return desc;
        }
    }
    crate::hw::detect_audio().map(|a| a.name).unwrap_or_default()
}

/// 換裝置時要做什麼（純判斷，方便測試）：回傳要套用的（等化器, 耳機校正），None＝維持現在的
fn on_switch(prev: &str, saved: Option<(String, String)>, cur_eq: &str) -> Option<(String, String)> {
    match saved {
        Some(s) => Some(s),
        // 第一次看到這個裝置：剛啟動（或剛打開這個功能）時沿用目前的設定；中途換過來的從關閉開始（增益留著）
        None if prev.is_empty() => None,
        None => Some((format!("off|{}", cur_eq.split_once('|').map(|x| x.1).unwrap_or("")), String::new())),
    }
}

/// 輸出裝置可能換了（啟動、裝置清單變動、使用者改了輸出裝置）：稍等一下再確認，換了就載入那個裝置的設定
pub fn device_maybe_changed() {
    if !per_device_on() {
        return;
    }
    let gen = GEN.fetch_add(1, Ordering::Relaxed) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(600));
        // 這段時間內又有變動：讓最後那一次處理
        if GEN.load(Ordering::Relaxed) != gen {
            return;
        }
        let dev = detect_device();
        if dev.is_empty() {
            return;
        }
        let prev = {
            let Ok(mut g) = CUR_DEV.lock() else { return };
            if *g == dev {
                return;
            }
            std::mem::replace(&mut *g, dev.clone())
        };
        let cur_eq = appcfg::get().eq;
        let mut list = dev_all();
        // 先把離開的那個裝置的設定記下來
        if !prev.is_empty() {
            dev_upsert(&mut list, &prev, &cur_eq, &appcfg::ext("hp_eq", ""));
        }
        let saved = list.iter().find(|e| e.0 == dev).map(|e| (e.1.clone(), e.2.clone()));
        if let Some((eq, hp)) = on_switch(&prev, saved, &cur_eq) {
            appcfg::update(|c| c.eq = eq.clone());
            appcfg::set_ext("hp_eq", &hp);
            crate::adjust::apply_saved();
            let (on, name) = split_state(&hp);
            apply(on, &name);
            if !prev.is_empty() {
                mpv().cmd(&["show-text", &trf("hp.dev_switched", &[&dev]), "3000"]);
            }
        }
        dev_upsert(&mut list, &dev, &appcfg::get().eq, &appcfg::ext("hp_eq", ""));
        let _ = std::fs::write(dev_file(), dev_text(&list));
        crate::adjust::refresh_hp();
    });
}

/// 打開或關掉「每個輸出裝置各記一套」
pub fn set_per_device(on: bool) {
    appcfg::set_ext("eq_per_device", if on { "yes" } else { "no" });
    if on {
        if let Ok(mut g) = CUR_DEV.lock() {
            g.clear();
        }
        device_maybe_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD600: &str = "Preamp: -6.3 dB\nFilter 1: ON LSC Fc 105 Hz Gain 6.5 dB Q 0.70\nFilter 2: ON PK Fc 125 Hz Gain -2.7 dB Q 0.55\nFilter 3: OFF PK Fc 8445 Hz Gain 3.3 dB Q 1.61\nFilter 6: ON HSC Fc 10000 Hz Gain -3.1 dB Q 0.70\nFilter 7: ON LP Fc 18000 Hz\n";

    #[test]
    fn apo_profile_is_parsed() {
        let p = parse(HD600).unwrap();
        assert_eq!(p.preamp, -6.3);
        // OFF 的和不認得的類型（LP）略過
        assert_eq!(p.filters.len(), 3);
        assert_eq!(p.filters[0], Filter { kind: Kind::LowShelf, fc: 105.0, gain: 6.5, q: 0.7 });
        assert_eq!(p.filters[1], Filter { kind: Kind::Peak, fc: 125.0, gain: -2.7, q: 0.55 });
        assert_eq!(p.filters[2].kind, Kind::HighShelf);
        // 不是設定檔
        assert!(parse("hello\nworld").is_none() && parse("").is_none());
        // 數值離譜的濾波器不收
        assert!(parse("Filter 1: ON PK Fc 5 Hz Gain 99 dB Q 0.7").is_none());
    }

    #[test]
    fn profile_becomes_an_ffmpeg_filter_chain() {
        let p = parse(HD600).unwrap();
        assert_eq!(to_lavfi(&p), "volume=-6.3dB,bass=f=105:t=q:w=0.7:g=6.5,equalizer=f=125:t=q:w=0.55:g=-2.7,treble=f=10000:t=q:w=0.7:g=-3.1");
        // GraphicEQ
        let g = parse("GraphicEQ: 20 -1.5; 1000 0; 20000 -3").unwrap();
        assert_eq!(to_lavfi(&g), "firequalizer=gain_entry='entry(20,-1.5);entry(1000,0);entry(20000,-3)'");
    }

    #[test]
    fn index_lines_give_name_source_and_path() {
        let md = "# Index\n- [Sennheiser HD 600](./oratory1990/over-ear/Sennheiser%20HD%20600) by oratory1990\n- [1MORE Aero (ANC On)](./HypetheSonics/GRAS%20RA0045%20in-ear/1MORE%20Aero%20(ANC%20On)) by HypetheSonics on GRAS RA0045\n- [bad](../x) by y\n";
        let list = parse_index(md);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0], Entry { name: "Sennheiser HD 600".into(), source: "oratory1990".into(), path: "oratory1990/over-ear/Sennheiser%20HD%20600".into() });
        assert_eq!(profile_path(&list[0]), "oratory1990/over-ear/Sennheiser%20HD%20600/Sennheiser%20HD%20600%20ParametricEQ.txt");
        // 型號有括號的
        assert_eq!(list[1].name, "1MORE Aero (ANC On)");
        assert_eq!(list[1].path, "HypetheSonics/GRAS%20RA0045%20in-ear/1MORE%20Aero%20(ANC%20On)");
        assert_eq!(list[1].source, "HypetheSonics · GRAS RA0045");
    }

    #[test]
    fn state_string_round_trips() {
        assert_eq!(split_state("on|HD 600 (oratory1990)"), (true, "HD 600 (oratory1990)".to_string()));
        assert_eq!(split_state("off|X"), (false, "X".to_string()));
        assert_eq!(split_state(""), (false, String::new()));
        assert_eq!(join_state(true, "X"), "on|X");
        assert_eq!(join_state(true, ""), "");
    }

    #[test]
    fn each_device_keeps_its_own_settings() {
        let mut list = dev_parse("Speakers\ton|1,2,3\t\r\nHeadphones\toff|0\ton|HD 600\r\n");
        assert_eq!(list.len(), 2);
        assert_eq!(list[1], ("Headphones".to_string(), "off|0".to_string(), "on|HD 600".to_string()));
        dev_upsert(&mut list, "Speakers", "off|1,2,3", "");
        dev_upsert(&mut list, "TV", "on|5", "");
        assert_eq!(dev_parse(&dev_text(&list)), list);
        assert_eq!(list[0].1, "off|1,2,3");
        // 換到記過的裝置：用它那一套
        assert_eq!(on_switch("Speakers", Some(("on|9".into(), "on|X".into())), "on|1"), Some(("on|9".into(), "on|X".into())));
        // 剛啟動、第一次看到：沿用目前的
        assert_eq!(on_switch("", None, "on|1,2"), None);
        // 中途換到沒看過的裝置：從關閉開始，增益留著
        assert_eq!(on_switch("Speakers", None, "on|1,2"), Some(("off|1,2".into(), String::new())));
    }
}
