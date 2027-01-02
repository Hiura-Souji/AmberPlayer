//! PotPlayer 風格右鍵選單，所有指令都經過 run() 統一處理。

use crate::app::{self, hmain, mpv};
use crate::mpv::Node;
use crate::util::*;
use crate::lang::{tr, trf};
use crate::{assoc, conf, lang, playlist, settings, theme};
use std::ptr::null;
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const ID_OPEN: u32 = 100;
pub const ID_OPEN_URL: u32 = 101;
pub const ID_OPEN_SUB: u32 = 102;
pub const ID_PLAYPAUSE: u32 = 110;
pub const ID_STOP: u32 = 111;
pub const ID_PREV: u32 = 112;
pub const ID_NEXT: u32 = 113;
pub const ID_FWD: u32 = 114;
pub const ID_BACK: u32 = 115;
pub const ID_AB: u32 = 116;
pub const ID_LOOP_FILE: u32 = 117;
pub const ID_LOOP_LIST: u32 = 118;
pub const ID_SHUFFLE: u32 = 119;
pub const ID_PL_CLEAR: u32 = 120;
pub const ID_MUTE: u32 = 130;
pub const ID_VOL_UP: u32 = 131;
pub const ID_VOL_DN: u32 = 132;
pub const ID_ADELAY_UP: u32 = 133;
pub const ID_ADELAY_DN: u32 = 134;
pub const ID_ADELAY_RST: u32 = 135;
pub const ID_SUB_VIS: u32 = 140;
pub const ID_SDELAY_UP: u32 = 141;
pub const ID_SDELAY_DN: u32 = 142;
pub const ID_SDELAY_RST: u32 = 143;
pub const ID_SSCALE_UP: u32 = 144;
pub const ID_SSCALE_DN: u32 = 145;
pub const ID_SUB_OFF: u32 = 146;
pub const ID_DEINT: u32 = 150;
pub const ID_HWDEC: u32 = 151;
pub const ID_SHOT: u32 = 152;
pub const ID_SHOT_VIDEO: u32 = 153;
pub const ID_ASPECT: u32 = 160; // 160..=164
pub const ID_FULL: u32 = 170;
pub const ID_ONTOP: u32 = 171;
pub const ID_SETTINGS: u32 = 180;
pub const ID_CONF_DIR: u32 = 181;
pub const ID_EDIT_INPUT: u32 = 182;
pub const ID_EDIT_CONF: u32 = 183;
pub const ID_ABOUT: u32 = 184;
pub const ID_EXIT: u32 = 190;
pub const ID_PLAYLIST: u32 = 191;
pub const ID_THEME_DIR: u32 = 192;
pub const ID_LANG_DIR: u32 = 193;
pub const ID_ASSOC: u32 = 194;
const LANG_BASE: u32 = 5300;
pub const ID_PICK_CONF: u32 = 195;
pub const ID_OWN_CONF: u32 = 196;
pub const ID_SHOW_BAR: u32 = 197;
pub const ID_BUILTIN_THUMB: u32 = 198;
pub const ID_OPEN_URL_DLG: u32 = 103;
pub const ID_DLNA: u32 = 104;
pub const ID_LAN_ADD: u32 = 105;
pub const ID_LAN_EDIT: u32 = 106;
const LAN_BASE: u32 = 5600;
const RECENT_BASE: u32 = 5800;
const SITE_BASE: u32 = 6100;
/// YouTube Cookie：6180＝不讀瀏覽器、6181~＝各瀏覽器、6190＝匯入 cookies.txt、6191＝清除匯入
const YTB_BASE: u32 = 6180;
const ID_YT_IMPORT: u32 = 6190;
const ID_YT_CLEAR: u32 = 6191;
const CHAP_BASE: u32 = 5900;
pub const ID_RECENT_CLEAR: u32 = 107;
pub const ID_ADJUST: u32 = 108;
pub const ID_CHAP_PREV: u32 = 109;
pub const ID_CHAP_NEXT: u32 = 121;
pub const ID_PREF_EXT_SUB: u32 = 122;
pub const ID_PREF_EXT_AUDIO: u32 = 123;
pub const ID_BORDERLESS: u32 = 124;
pub const ID_SETTINGS_ADV: u32 = 125;
pub const ID_MINI: u32 = 126;
pub const ID_BAR_FLOAT: u32 = 127;
pub const ID_BAHAMUT: u32 = 128;
pub const ID_SH_OFF: u32 = 129;
pub const ID_SH_SAVE: u32 = 136;
pub const ID_SH_DIR: u32 = 137;
pub const ID_SH_USER: u32 = 161;
pub const ID_UPDATE: u32 = 138;
pub const ID_MEMC: u32 = 139;
pub const ID_RIFE: u32 = 162;
pub const ID_JANAI: u32 = 199;
const ID_JANAI_PERF: u32 = 210;
const ID_JANAI_BALANCED: u32 = 211;
const ID_JANAI_SHARP: u32 = 212;
pub const ID_RTX_VSR: u32 = 163;
pub const ID_RTX_HDR: u32 = 164;
pub const ID_AFX_VOICE: u32 = 147;
pub const ID_AFX_NORM: u32 = 148;
pub const ID_ROT_CW: u32 = 149;
pub const ID_ROT_CCW: u32 = 154;
pub const ID_HFLIP: u32 = 155;
pub const ID_VFLIP: u32 = 156;
pub const ID_ZOOM_IN: u32 = 157;
pub const ID_ZOOM_OUT: u32 = 158;
pub const ID_VIEW_RESET: u32 = 159;
pub const ID_PANSCAN: u32 = 165;
pub const ID_JUMP: u32 = 166;
pub const ID_BM_ADD: u32 = 167;
pub const ID_BM_CLEAR: u32 = 168;
pub const ID_DISC: u32 = 169;
pub const ID_FRAME_NEXT: u32 = 172;
pub const ID_FRAME_PREV: u32 = 173;
pub const ID_SUB2_OFF: u32 = 174;
pub const ID_TIMER_OFF: u32 = 175;
pub const ID_KEYS: u32 = 176;
pub const ID_SUBDL: u32 = 177;
pub const ID_SUB2_PREFS: u32 = 178;
pub const ID_SUBFONTS: u32 = 179;
pub const ID_SUBTIME: u32 = 185;
pub const ID_FONTORG: u32 = 186;
pub const ID_AUTOSYNC: u32 = 187;
pub const ID_THEME_TOGGLE: u32 = 188;
/// 自動對時：只有一部影片（依人聲；實驗性）
pub const ID_AUTOSYNC1: u32 = 189;
pub const ID_SKIP_OPED: u32 = 8600;
pub const ID_SKIP_SECS: u32 = 8601;
pub const ID_GESTURES: u32 = 8602;
pub const ID_SHOT_CLIP: u32 = 8603;
pub const ID_BURST: u32 = 8604;
pub const ID_SHEET: u32 = 8605;
pub const ID_CLIP_GIF: u32 = 8606;
pub const ID_CLIP_MP4: u32 = 8607;
pub const ID_CAST: u32 = 8608;
pub const ID_CAST_PLAY: u32 = 8609;
pub const ID_CAST_PAUSE: u32 = 8610;
pub const ID_CAST_STOP: u32 = 8611;
pub const ID_REMOTE: u32 = 8612;
pub const ID_REMOTE_URL: u32 = 8613;
pub const ID_REMOTE_TOKEN: u32 = 8614;
pub const ID_IPTV_FILE: u32 = 8615;
pub const ID_IPTV_URL: u32 = 8616;
pub const ID_IPTV_RELOAD: u32 = 8617;
pub const ID_KARAOKE: u32 = 8618;
pub const ID_AI_KARAOKE: u32 = 8670;
pub const ID_WH: u32 = 8700;
pub const ID_WH_AUTO: u32 = 8701;
pub const ID_WH_TR: u32 = 8702;
pub const ID_WH_SAVE: u32 = 8703;
pub const ID_WH_DIR: u32 = 8704;
pub const ID_WH_STATUS: u32 = 8705;
pub const WH_LANG_BASE: u32 = 8710;
pub const WH_MODEL_BASE: u32 = 8720;
pub const WH_DEV_BASE: u32 = 8730;
pub const WH_TL_BASE: u32 = 8740;
pub const ID_THEME_DARK: u32 = 8750;
pub const ID_THEME_LIGHT: u32 = 8751;
pub const ID_ACCENT_CUSTOM: u32 = 8752;
pub const ACCENT_BASE: u32 = 8760;
pub const ID_IC_LOGO: u32 = 8780;
pub const ID_DM: u32 = 8800;
pub const ID_DM_LOAD: u32 = 8801;
pub const ID_DM_RELOAD: u32 = 8802;
pub const ID_DM_AUTO: u32 = 8803;
pub const ID_DM_OVERLAP: u32 = 8804;
pub const ID_DM_HIDE_TOP: u32 = 8805;
pub const ID_DM_HIDE_BOTTOM: u32 = 8806;
pub const ID_DM_HIDE_COLOR: u32 = 8807;
pub const ID_DM_BLOCK: u32 = 8808;
pub const ID_DM_STATUS: u32 = 8809;
pub const ID_DM_SMOOTH: u32 = 8850;
pub const DM_OPA_BASE: u32 = 8810;
pub const DM_SIZE_BASE: u32 = 8820;
pub const DM_SPEED_BASE: u32 = 8830;
pub const DM_AREA_BASE: u32 = 8840;
pub const ID_IC_HIDE_LOGO: u32 = 8781;
pub const ID_IC_TITLE: u32 = 8782;
pub const ID_IC_HIDE_TITLE: u32 = 8783;
pub const ID_IC_HIDE_SUB: u32 = 8784;
pub const ID_IC_HIDE_HINT: u32 = 8785;
pub const ID_IC_BG: u32 = 8786;
pub const ID_IC_BG_CLEAR: u32 = 8787;
pub const ID_IC_RESET: u32 = 8788;
pub const ID_IC_EDIT: u32 = 8789;
/// 直接編輯 idle.ini（偏好設定「待機畫面」頁的按鈕）
pub const ID_IC_FILE: u32 = 8790;
/// 自訂主題：安裝主題包、把目前的自訂主題匯出成主題包
pub const ID_THEME_INSTALL: u32 = 8795;
pub const ID_THEME_EXPORT: u32 = 8796;
/// 主題製作：建立新主題、建立另一個（深／淺）版本、打開主題製作
pub const ID_THEME_NEW: u32 = 8797;
pub const ID_THEME_PAIR: u32 = 8798;
pub const ID_THEME_EDIT: u32 = 8799;
pub const ID_ICON_ADD_LNK: u32 = 8791;
pub const ID_THEME_LIB: u32 = 8792;
pub const ID_AI_COPY: u32 = 8793;
// 主題製作：場景、看板人物、主題圖示
pub const ID_FIG_ADD: u32 = 8794;
// 8870 起這一段沒有別的清單在用。不要排進 8810～8849：那是彈幕的透明度、大小、速度、範圍四個清單（DM_*_BASE＋第幾項），
// 排進去的話按鈕按下去會變成改彈幕設定
pub const ID_FIG_CLEAR: u32 = 8870;
pub const ID_FIG_LINES: u32 = 8871;
pub const ID_FIG_LIST_A: u32 = 8872;
pub const ID_FIG_LIST_B: u32 = 8873;
pub const ID_FIG_LIST_CLEAR: u32 = 8874;
pub const ID_THEME_SCENE_ADD: u32 = 8875;
pub const ID_THEME_ICON: u32 = 8876;
pub const ID_THEME_ICON_CLEAR: u32 = 8877;
pub const ID_THEME_ABOUT: u32 = 8878;
pub const ID_PALETTE: u32 = 8680;
const SCENE_BASE: u32 = 8690;
const ID_SCENE_AUTO: u32 = 8699;
const ID_SCENE_MEMC: u32 = 8706;
const ID_SIDE_BAR: u32 = 8707;
const ID_MUSIC_PAGE: u32 = 8708;
const ID_MANUAL: u32 = 8709;
/// 歌詞跑色：逐字、每句估算、關閉
const LYRIC_FILL_BASE: u32 = 8687;
const LYRIC_FILL: [&str; 3] = ["word", "line", "off"];
pub const ID_CLEANUP: u32 = 8890;
const ID_SHOT_DIR: u32 = 8891;
const ID_DL: u32 = 8892;
const ID_PRIVATE: u32 = 8893;
const ID_LIBRARY: u32 = 8894;
const ID_REVEAL: u32 = 8895;
const ID_BAR_BTNS: u32 = 8896;
const ID_PREFS_AI: u32 = 8897;
const ID_PREFS_DM: u32 = 8898;
const ID_BADGE: u32 = 8860;
const ID_DISC_MENU: u32 = 8861;
const ID_DISC_POPUP: u32 = 8862;
const ID_DISC_TITLE: u32 = 8863;
const ID_PREFS_HDR: u32 = 8866;
/// 控制列「⋯」選單：MORE_BASE + 在 ALL_BTNS 裡的位置
const MORE_BASE: u32 = 8950;
const ID_CAST_SYNC: u32 = 8659;
const CAST_TX_BASE: u32 = 8660;
const ID_CAST_BURN: u32 = 8663;
const CAST_Q_BASE: u32 = 8664;
/// 背景圖片資料夾裡的圖
const BG_BASE: u32 = 8900;
const ID_HW_INFO: u32 = 8697;
const ID_HW_AUTO: u32 = 8698;
const ID_HW_FIX: u32 = 8685;
const ID_HOLD: u32 = 8681;
const ID_SINGLE: u32 = 8682;
const ID_NEW_WINDOW: u32 = 8683;
pub const ID_HELP: u32 = 8684;
pub const ID_WELCOME: u32 = 8686;
const AI_MODEL_BASE: u32 = 8671;
const ID_AI_CPU: u32 = 8675;
const ID_AI_CLEAR: u32 = 8676;
const ID_AI_DIR: u32 = 8677;
const ID_AI_PREFETCH: u32 = 8678;
const ID_AI_STATUS: u32 = 8679;
pub const ID_COVER_FIRST: u32 = 8619;
pub const ID_TRANSLATE: u32 = 8620;
pub const ID_MEDIAINFO: u32 = 8621;
pub const ID_VR_OFF: u32 = 8622;
pub const ID_ONTOP_PLAYING: u32 = 8630;
pub const ID_UI_FONT: u32 = 8635;
pub const ID_USE_UOSC: u32 = 8636;
pub const ID_FOLDER_PL: u32 = 8637;
pub const ID_NET_PL: u32 = 8638;
pub const ID_STATS: u32 = 8639;
pub const ID_CLIP_MP3: u32 = 8640;
pub const ID_PREFS_FILTER: u32 = 8645;
pub const ID_DEBAND: u32 = 8641;
pub const ID_CROP_AUTO: u32 = 8642;
pub const ID_CROP_OFF: u32 = 8643;
pub const ID_3D_OFF: u32 = 8644;
const QFLT_BASE: u32 = 6900;
const CROP_BASE: u32 = 6920;
const S3D_BASE: u32 = 6930;
const UISCALE_BASE: u32 = 6880;
const TIMEMODE_BASE: u32 = 6890;
const BARSTYLE_BASE: u32 = 6950;
pub const ID_SUBLIST: u32 = 8650;
pub const ID_BM_MANAGE: u32 = 8651;
pub const ID_PITCH_RESET: u32 = 8652;
pub const ID_CH_NORMAL: u32 = 8653;
pub const ID_COL_NORMAL: u32 = 8654;
pub const ID_CONV_MP4: u32 = 8655;
pub const ID_CONV_MP3: u32 = 8656;
pub const ID_LIST_SAVE: u32 = 8657;
pub const ID_LIST_DIR: u32 = 8658;
const PITCH_BASE: u32 = 7700;
const CH_BASE: u32 = 7730;
const COL_BASE: u32 = 7740;
const OPA_BASE: u32 = 7750;
const WHEEL_BASE: u32 = 7760;
const MYLIST_BASE: u32 = 7800;
const BARBTN_BASE: u32 = 6960;
const UI_SCALES: &[i32] = &[90, 100, 110, 125, 150, 175];
pub const ID_PAUSE_MIN: u32 = 8631;
pub const ID_REMEMBER_VOL: u32 = 8632;
pub const ID_SMART_SUB: u32 = 8633;
pub const ID_CLEAN_CONF: u32 = 8634;
const SHEET_BASE: u32 = 6870;
const VIZ_BASE: u32 = 6800;
const MARGIN_BASE: u32 = 6820;
/// 字幕大小直接選（feats::SUB_SIZES）
const SUBSIZE_BASE: u32 = 7770;
const VR_BASE: u32 = 6830;
const FSMON_BASE: u32 = 6840;
const TRL_BASE: u32 = 6860;
const IPTV_BASE: u32 = 7000;
const IPTV_MAX: usize = 1500;
const ADEV_BASE: u32 = 6400;
const ADEV_MAX: usize = 40;
const SUB2_BASE: u32 = 6500;
const BM_BASE: u32 = 6600;
const BM_MAX: usize = 40;
const AFTER_BASE: u32 = 6700;
const TIMER_BASE: u32 = 6720;
const SHP_BASE: u32 = 6200;
const SHI_BASE: u32 = 6300;
const SHI_MAX: usize = 150;
const THEME_BASE: u32 = 5000;
const SPEED_BASE: u32 = 500;
const AID_BASE: u32 = 1000;
const SID_BASE: u32 = 2000;
const VID_BASE: u32 = 3000;
const PL_BASE: u32 = 4000;
const PL_MAX: usize = 60;

const SPEEDS: &[f64] = &[0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0];
const ASPECTS: &[&str] = &["no", "4:3", "16:9", "1.85:1", "2.35:1"];

struct M(HMENU);

impl M {
    fn new() -> M {
        M(unsafe { CreatePopupMenu() })
    }
    fn item(&self, id: u32, text: &str, checked: bool, enabled: bool) {
        let mut f = MF_STRING;
        if checked {
            f |= MF_CHECKED;
        }
        if !enabled {
            f |= MF_GRAYED;
        }
        let t = w(text);
        unsafe {
            AppendMenuW(self.0, f, id as usize, t.as_ptr());
        }
    }
    fn add(&self, id: u32, text: &str) {
        self.item(id, text, false, true);
    }
    fn sep(&self) {
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, null());
        }
    }
    fn sub(&self, text: &str, m: M) {
        let t = w(text);
        unsafe {
            AppendMenuW(self.0, MF_POPUP, m.0 as usize, t.as_ptr());
        }
    }
}

fn track_label(t: &Node) -> String {
    let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
    let mut s = format!("#{id}");
    if let Some(l) = t.get("lang").and_then(|n| n.as_str()) {
        s.push_str(&format!(" [{l}]"));
    }
    if let Some(ti) = t.get("title").and_then(|n| n.as_str()) {
        s.push_str(&format!(" {ti}"));
    }
    if let Some(c) = t.get("codec").and_then(|n| n.as_str()) {
        s.push_str(&format!("（{c}）"));
    }
    if t.get("external").and_then(|n| n.as_bool()) == Some(true) {
        s.push_str(&format!(" {}", tr("track.external")));
    }
    s.replace('&', "&&")
}

fn tracks_menu(tracks: &Node, kind: &str, base: u32) -> (M, bool) {
    let m = M::new();
    let mut any = false;
    for t in tracks.as_array() {
        if t.get("type").and_then(|n| n.as_str()) != Some(kind) {
            continue;
        }
        let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0) as u32;
        let sel = t.get("selected").and_then(|n| n.as_bool()).unwrap_or(false);
        m.item(base + id, &track_label(t), sel, true);
        any = true;
    }
    (m, any)
}

fn build() -> M {
    let mp = mpv();
    lap_reset();
    let tracks = mp.get_node("track-list").unwrap_or_default();
    let speed = mp.get_f64("speed").unwrap_or(1.0);
    let loaded = !mp.get_bool("idle-active");

    let root = M::new();
    root.add(ID_PALETTE, &format!("{}\tF1", tr("pal.menu")));
    root.sep();
    root.add(ID_OPEN, &format!("{}\tCtrl+O", tr("menu.open")));
    root.add(ID_OPEN_URL_DLG, &format!("{}\tCtrl+U", tr("menu.open_url_dlg")));
    root.add(ID_DISC, &tr("ext.disc"));
    let rec = M::new();
    let recent = crate::recent::list();
    if recent.is_empty() {
        rec.item(0, &tr("menu.recent_empty"), false, false);
    }
    for (i, (_, name)) in recent.iter().enumerate() {
        let key = if i < 9 { format!("&{} ", i + 1) } else { String::new() };
        rec.add(RECENT_BASE + i as u32, &format!("{key}{}", name.replace('&', "&&")));
    }
    rec.sep();
    rec.item(ID_PRIVATE, &tr("menu.private"), crate::recent::private(), true);
    rec.item(ID_RECENT_CLEAR, &tr("menu.recent_clear"), false, !recent.is_empty());
    root.sub(&tr("menu.recent"), rec);
    root.add(ID_LIBRARY, &tr("menu.library"));
    // 在檔案總管中顯示目前檔案（本機檔案才有）
    let path_now = mp.get_str("path").unwrap_or_default();
    root.item(ID_REVEAL, &tr("menu.reveal"), false, loaded && !path_now.is_empty() && !path_now.contains("://"));
    let net = M::new();
    net.add(ID_OPEN_URL, &tr("menu.open_url"));
    net.add(ID_DL, &tr("menu.dl"));
    net.add(ID_DLNA, &tr("menu.dlna"));
    // 影音網站登入：已登入的打勾。動畫瘋也放在這裡（點了開帳號視窗），其他網站是給 yt-dlp 用的、點一下可登出
    let sites = M::new();
    // YouTube：內建視窗登入、直接讀瀏覽器的 Cookie、匯入 cookies.txt 三選一（可並用）
    let yt = M::new();
    let br = crate::sites::browser();
    yt.item(YTB_BASE, &tr("site.yt_browser_none"), br.is_empty(), true);
    for (i, (k, n)) in crate::sites::BROWSERS.iter().enumerate() {
        yt.item(YTB_BASE + 1 + i as u32, &trf("site.yt_browser", &[n]), br == *k, true);
    }
    yt.sep();
    let imp = crate::sites::has_import();
    yt.item(ID_YT_IMPORT, &tr("site.yt_import_menu"), imp, true);
    yt.item(ID_YT_CLEAR, &tr("site.yt_import_clear"), false, imp);
    yt.sep();
    for (i, s) in crate::sites::SITES.iter().enumerate().filter(|(_, s)| s.key == "youtube") {
        let on = crate::sites::logged_in(s.key);
        yt.item(SITE_BASE + i as u32, &if on { tr("site.yt_web_out") } else { tr("site.yt_web_in") }, on, true);
    }
    sites.sub(&tr("site.youtube"), yt);
    sites.sep();
    let baha_on = crate::bahamut::logged_in();
    sites.item(ID_BAHAMUT, &if baha_on { tr("baha.menu_on") } else { trf("site.menu_in", &[&tr("baha.title")]) }, baha_on, true);
    for (i, s) in crate::sites::SITES.iter().enumerate().filter(|(_, s)| s.key != "youtube") {
        let on = crate::sites::logged_in(s.key);
        let label = if on { trf("site.menu_out", &[&tr(s.name)]) } else { trf("site.menu_in", &[&tr(s.name)]) };
        sites.item(SITE_BASE + i as u32, &label, on, true);
    }
    net.sub(&tr("menu.sites"), sites);
    net.sep();
    let cast = M::new();
    cast.item(ID_CAST, &tr("cast.menu_send"), false, loaded && !crate::media::protected());
    let casting = crate::remote::casting();
    cast.item(ID_CAST_PLAY, &tr("cast.play"), false, casting);
    cast.item(ID_CAST_PAUSE, &tr("cast.pause"), false, casting);
    cast.item(ID_CAST_SYNC, &tr("cast.sync"), false, casting);
    cast.item(ID_CAST_STOP, &tr("cast.stop"), false, casting);
    cast.sep();
    let tx = M::new();
    for (i, k) in crate::cast::MODES.iter().enumerate() {
        tx.item(CAST_TX_BASE + i as u32, &tr(&format!("cast.tx_{k}")), crate::cast::mode() == *k, true);
    }
    cast.sub(&tr("cast.tx"), tx);
    let q = M::new();
    for (i, h) in crate::cast::CAPS.iter().enumerate() {
        q.item(CAST_Q_BASE + i as u32, &tr(&format!("cast.q_{h}")), crate::cast::cap() == *h, true);
    }
    cast.sub(&tr("cast.q"), q);
    cast.item(ID_CAST_BURN, &tr("cast.burn"), crate::cast::burn(), true);
    net.sub(&tr("cast.menu"), cast);
    let rm = M::new();
    rm.item(ID_REMOTE, &tr("rm.toggle"), crate::remote::remote_on(), true);
    rm.item(ID_REMOTE_URL, &tr("rm.show"), false, crate::remote::remote_on());
    rm.item(ID_REMOTE_TOKEN, &tr("rm.new_token"), false, crate::remote::remote_on());
    net.sub(&tr("rm.menu"), rm);
    let tv = M::new();
    tv.add(ID_IPTV_FILE, &tr("iptv.open_file"));
    tv.add(ID_IPTV_URL, &tr("iptv.open_url"));
    tv.item(ID_IPTV_RELOAD, &tr("iptv.reload"), false, !crate::appcfg::ext("iptv_list", "").is_empty());
    let groups = crate::iptv::groups();
    if !groups.is_empty() {
        tv.sep();
    }
    let mut shown = 0usize;
    let cur_path = mpv().get_str("path").unwrap_or_default();
    for (g, chans) in groups.iter().take(100) {
        let gm = M::new();
        for (i, c) in chans {
            if shown >= IPTV_MAX {
                break;
            }
            gm.item(IPTV_BASE + *i as u32, &c.name.replace('&', "&&"), c.url == cur_path, true);
            shown += 1;
        }
        tv.sub(&format!("{} ({})", g.replace('&', "&&"), chans.len()), gm);
    }
    net.sub(&tr("iptv.menu"), tv);
    net.sep();
    let places = crate::netui::lan_places();
    if places.is_empty() {
        net.item(0, &tr("menu.lan_empty"), false, false);
    }
    for (i, (name, path)) in places.iter().take(200).enumerate() {
        net.add(LAN_BASE + i as u32, &format!("{}\t{}", name.replace('&', "&&"), path.replace('&', "&&")));
    }
    net.sep();
    net.add(ID_LAN_ADD, &tr("menu.lan_add"));
    net.add(ID_LAN_EDIT, &tr("menu.lan_edit"));
    root.sub(&tr("menu.network"), net);
    root.sep();

    let play = M::new();
    // 正在播光碟（DVD／藍光）而且有開原盤選單：導覽項目（沒開的話 mpv 不會回應這些指令）
    if loaded && crate::disc::is_disc() && crate::disc::supported() && crate::disc::boot_menu() {
        let dm = M::new();
        dm.add(ID_DISC_MENU, &tr("disc.root"));
        dm.add(ID_DISC_POPUP, &tr("disc.popup"));
        dm.add(ID_DISC_TITLE, &tr("disc.title"));
        play.sub(&tr("disc.menu"), dm);
        play.sep();
    }
    play.item(ID_PLAYPAUSE, &format!("{}\tSpace", tr("menu.playpause")), false, loaded);
    play.item(ID_STOP, &tr("menu.stop"), false, loaded);
    play.add(ID_PREV, &format!("{}\tPgUp", tr("menu.prev")));
    play.add(ID_NEXT, &format!("{}\tPgDn", tr("menu.next")));
    play.sep();
    play.item(ID_BACK, &format!("{}\t←", tr("menu.back")), false, loaded);
    play.item(ID_FWD, &format!("{}\t→", tr("menu.fwd")), false, loaded);
    play.sep();
    let sp = M::new();
    for (i, s) in SPEEDS.iter().enumerate() {
        sp.item(SPEED_BASE + i as u32, &format!("{s}x"), (speed - s).abs() < 0.001, true);
    }
    play.sub(&trf("menu.speed", &[&format!("{speed:.2}")]), sp);
    lap("音軌與字幕");
    let chapters = mp.get_node("chapter-list").unwrap_or_default();
    let chs = chapters.as_array();
    let ch = M::new();
    let cur_ch = mp.get_i64("chapter").unwrap_or(-1);
    for (i, c) in chs.iter().take(200).enumerate() {
        let t = c.get("time").and_then(|n| n.as_f64()).unwrap_or(0.0);
        let title = c.get("title").and_then(|n| n.as_str()).map(|s| s.to_string()).unwrap_or_else(|| trf("menu.chapter_n", &[&(i + 1).to_string()]));
        ch.item(CHAP_BASE + i as u32, &format!("{}\t{}", title.replace('&', "&&"), fmt_time(t)), i as i64 == cur_ch, true);
    }
    if !chs.is_empty() {
        ch.sep();
    }
    ch.item(ID_CHAP_PREV, &tr("menu.chapter_prev"), false, !chs.is_empty());
    ch.item(ID_CHAP_NEXT, &tr("menu.chapter_next"), false, !chs.is_empty());
    play.sub(&trf("menu.chapters", &[&chs.len().to_string()]), ch);
    play.sep();
    let ab = mp.get_str("ab-loop-a").is_some_and(|v| v != "no");
    play.item(ID_AB, &format!("{}\tL", tr("menu.ab")), ab, loaded);
    play.item(ID_LOOP_FILE, &tr("menu.loop_file"), mp.get_str("loop-file").is_some_and(|v| v != "no"), true);
    play.item(ID_LOOP_LIST, &tr("menu.loop_list"), mp.get_str("loop-playlist").is_some_and(|v| v != "no"), true);
    play.item(ID_SKIP_OPED, &tr("ft.skip_oped"), crate::feats::skip_oped_on(), true);
    play.item(ID_SKIP_SECS, &trf("ft.skip_secs", &[&crate::appcfg::ext("skip_secs", "85")]), false, loaded);
    play.sep();
    play.item(ID_JUMP, &format!("{}\tCtrl+G", tr("ext.jump")), false, loaded);
    play.item(ID_FRAME_NEXT, &format!("{}\t.", tr("ext.frame_next")), false, loaded);
    play.item(ID_FRAME_PREV, &format!("{}\t,", tr("ext.frame_prev")), false, loaded);
    let bm = M::new();
    bm.item(ID_BM_ADD, &format!("{}\tCtrl+B", tr("ext.bm_add")), false, loaded);
    let marks = crate::extras::bookmarks();
    if !marks.is_empty() {
        bm.sep();
    }
    for (i, (t, name)) in marks.iter().take(BM_MAX).enumerate() {
        bm.add(BM_BASE + i as u32, &format!("{}\t{}", name.replace('&', "&&"), fmt_time(*t)));
    }
    bm.sep();
    bm.item(ID_BM_MANAGE, &tr("mo.bm_title"), false, !marks.is_empty());
    bm.item(ID_BM_CLEAR, &tr("ext.bm_clear"), false, !marks.is_empty());
    play.sub(&tr("ext.bookmarks"), bm);
    let after = M::new();
    let cur_after = crate::extras::after_action();
    for (i, k) in crate::extras::ACTIONS.iter().enumerate() {
        after.item(AFTER_BASE + i as u32, &tr(k), cur_after == i as u32, true);
    }
    play.sub(&tr("ext.after"), after);
    let tm = M::new();
    let left = crate::extras::timer_left();
    for (i, mins) in crate::extras::TIMER_MINUTES.iter().enumerate() {
        tm.add(TIMER_BASE + i as u32, &trf("ext.timer_n", &[&mins.to_string()]));
    }
    tm.sep();
    tm.item(ID_TIMER_OFF, &tr("ext.timer_cancel"), false, left.is_some());
    let tlabel = match left {
        Some(n) => trf("ext.timer_left", &[&n.to_string()]),
        None => tr("ext.timer"),
    };
    play.sub(&tlabel, tm);
    root.sub(&tr("menu.play"), play);

    let vid = M::new();
    let (vt, vany) = tracks_menu(&tracks, "video", VID_BASE);
    vid.sub(&tr("menu.vtrack"), vt);
    if !vany {
        vid.item(0, &tr("menu.no_vtrack"), false, false);
    }
    vid.sep();
    let asp = M::new();
    let cur_asp = mp.get_str("video-aspect-override").unwrap_or_default();
    for (i, v) in ASPECTS.iter().enumerate() {
        let checked = *v == "no" && (cur_asp == "-1" || cur_asp == "no" || cur_asp.is_empty());
        let label = if *v == "no" { tr("menu.aspect_default") } else { v.to_string() };
        asp.item(ID_ASPECT + i as u32, &label, checked, true);
    }
    vid.sub(&tr("menu.aspect"), asp);
    vid.item(ID_DEINT, &tr("menu.deint"), mp.get_bool("deinterlace"), true);
    let hw = mp.get_str("hwdec").unwrap_or_default();
    vid.item(ID_HWDEC, &trf("menu.hwdec", &[&hw]), hw != "no", true);
    vid.sep();
    // 畫質增強（GLSL 著色器，不需要 Python）
    let sh = M::new();
    let act = crate::shaders::active();
    // 括號內是建議的顯示卡等級（以 1080p 放大到 4K 估計），一般人才知道該選哪個
    sh.item(0, &tr("sh.perf_note"), false, false);
    let builtin = crate::shaders::PRESETS.len();
    for (i, (name, files)) in crate::shaders::all_presets().iter().enumerate().take((SHI_BASE - SHP_BASE) as usize) {
        if i == builtin {
            sh.sep();
        }
        sh.item(SHP_BASE + i as u32, &name.replace('&', "&&"), crate::shaders::files_active(files), crate::shaders::files_available(files));
    }
    sh.item(ID_SH_OFF, &tr("sh.off"), act.is_empty(), true);
    sh.sep();
    let memc = crate::vsynth::installed() && crate::vsynth::memc_active();
    sh.item(ID_MEMC, &tr(if crate::vsynth::installed() { "vs.memc" } else { "vs.memc_install" }), memc, true);
    sh.item(ID_RIFE, &tr(if crate::vsynth::rife_installed() { "vs.rife" } else { "vs.rife_menu_install" }), crate::vsynth::rife_installed() && crate::vsynth::rife_active(), true);
    // AI 超解析（AnimeJaNai，實驗性）：裝好才顯示選模型的子選單
    let janai = crate::janai::installed();
    sh.item(ID_JANAI, &tr(if janai { "janai.menu" } else { "janai.menu_install" }), janai && crate::janai::active(), true);
    if janai {
        let jm = M::new();
        let p = crate::janai::profile();
        jm.item(ID_JANAI_PERF, &tr("janai.p_perf"), p == crate::janai::Profile::Perf, true);
        jm.item(ID_JANAI_BALANCED, &tr("janai.p_balanced"), p == crate::janai::Profile::Balanced, true);
        jm.sep();
        jm.item(ID_JANAI_SHARP, &tr("janai.sharp"), crate::janai::sharp(), true);
        sh.sub(&tr("janai.model_menu"), jm);
    }
    if crate::rtx::available() {
        sh.sep();
        sh.item(ID_RTX_VSR, &tr("rtx.vsr"), crate::rtx::vsr_on(), true);
        sh.item(ID_RTX_HDR, &tr("rtx.hdr"), crate::rtx::hdr_on(), true);
    }
    sh.sep();
    let each = M::new();
    let all = crate::shaders::all();
    if all.is_empty() {
        each.item(0, &tr("sh.none"), false, false);
    }
    for (i, rel) in all.iter().take(SHI_MAX).enumerate() {
        each.item(SHI_BASE + i as u32, &crate::shaders::label(rel).replace('&', "&&"), act.iter().any(|x| x == rel), true);
    }
    sh.sub(&tr("sh.each"), each);
    sh.item(ID_SH_SAVE, &tr("sh.save"), false, true);
    sh.add(ID_SH_USER, &tr("sh.user_edit"));
    sh.add(ID_SH_DIR, &tr("sh.dir"));
    sh.sep();
    sh.add(ID_UPDATE, &tr("sh.update"));
    vid.sub(&tr("sh.menu"), sh);
    let view = M::new();
    view.item(ID_ROT_CW, &tr("ext.rot_cw"), false, loaded);
    view.item(ID_ROT_CCW, &tr("ext.rot_ccw"), false, loaded);
    view.item(ID_HFLIP, &tr("ext.hflip"), crate::extras::flip_active("@rshflip"), loaded);
    view.item(ID_VFLIP, &tr("ext.vflip"), crate::extras::flip_active("@rsvflip"), loaded);
    view.sep();
    view.item(ID_ZOOM_IN, &format!("{}\tAlt++", tr("ext.zoom_in")), false, loaded);
    view.item(ID_ZOOM_OUT, &format!("{}\tAlt+-", tr("ext.zoom_out")), false, loaded);
    view.item(ID_PANSCAN, &tr("ext.panscan"), crate::extras::panscan_on(), loaded);
    view.sep();
    view.item(ID_VIEW_RESET, &format!("{}\tAlt+BS", tr("ext.view_reset_m")), false, loaded);
    vid.sub(&tr("ext.view"), view);
    // 比較少用的畫面功能
    let adv = M::new();
    let vr = M::new();
    let cur_vr = crate::feats::vr_mode();
    vr.item(ID_VR_OFF, &tr("ft.vr_none"), cur_vr.is_none(), true);
    for (i, (k, _)) in crate::feats::VR_MODES.iter().enumerate() {
        vr.item(VR_BASE + i as u32, &tr(k), cur_vr == Some(i), loaded);
    }
    vr.sep();
    vr.item(0, &tr("ft.vr_hint"), false, false);
    adv.sub(&tr("ft.vr"), vr);
    // 濾鏡（本次播放，要永久生效請到偏好設定的「濾鏡」頁）
    let qf = M::new();
    for (i, (key, on)) in crate::feats::quick_filters().iter().enumerate() {
        // 這裡只列視訊濾鏡；音訊的（耳機柔化）放在「音訊 › 音效」
        if crate::decfilt::FILTERS[i].1 == "vf" {
            qf.item(QFLT_BASE + i as u32, &tr(key), *on, loaded);
        }
    }
    qf.item(ID_DEBAND, &tr("qf.deband"), mp.get_bool("deband"), true);
    qf.sep();
    qf.add(ID_PREFS_FILTER, &tr("qf.prefs"));
    adv.sub(&tr("qf.menu"), qf);
    let colm = M::new();
    let cur_col = crate::more::color_mode();
    colm.item(ID_COL_NORMAL, &tr("mo.col_normal"), cur_col.is_none(), loaded);
    for (i, (k, _)) in crate::more::COLOR_MODES.iter().enumerate() {
        colm.item(COL_BASE + i as u32, &tr(k), cur_col == Some(i), loaded);
    }
    vid.sub(&tr("mo.col_menu"), colm);
    let cr = M::new();
    let crop_on = !mp.get_str("video-crop").unwrap_or_default().is_empty();
    cr.item(ID_CROP_OFF, &tr("crop.off"), !crop_on, loaded);
    cr.item(ID_CROP_AUTO, &tr("crop.auto"), false, loaded);
    for (i, (label, _)) in crate::feats::CROP_RATIOS.iter().enumerate() {
        cr.item(CROP_BASE + i as u32, label, false, loaded);
    }
    adv.sub(&tr("crop.menu"), cr);
    let s3 = M::new();
    let cur3 = crate::feats::stereo_mode();
    s3.item(ID_3D_OFF, &tr("s3d.off"), cur3.is_none(), loaded);
    for (i, (k, _)) in crate::feats::STEREO_MODES.iter().enumerate() {
        s3.item(S3D_BASE + i as u32, &tr(k), cur3 == Some(i), loaded);
    }
    adv.sub(&tr("s3d.menu"), s3);
    vid.sub(&tr("menu.adv_view"), adv);
    vid.sep();
    vid.add(ID_ADJUST, &format!("{}\tF7", tr("menu.adjust")));
    vid.sep();
    // 截圖與匯出（主選單）
    let exp = M::new();
    exp.item(ID_SHOT, &format!("{}\tCtrl+E", tr("menu.shot")), false, loaded);
    exp.item(ID_SHOT_VIDEO, &tr("menu.shot_video"), false, loaded);
    exp.item(ID_SHOT_CLIP, &tr("md.shot_clip_m"), false, loaded);
    exp.item(ID_BURST, &tr("md.burst"), false, loaded);
    let sg = M::new();
    let (gc, gr) = crate::feats::sheet_grid();
    for (i, (c, r)) in crate::feats::SHEET_GRIDS.iter().enumerate() {
        sg.item(SHEET_BASE + i as u32, &format!("{c} × {r}"), (gc, gr) == (*c, *r), loaded && !crate::media::protected());
    }
    exp.sub(&tr("md.sheet"), sg);
    exp.sep();
    exp.add(ID_SHOT_DIR, &tr("shot.open_dir"));
    exp.sep();
    let clip_ok = loaded && !crate::media::protected();
    let has_ab = crate::media::ab_range().is_some();
    exp.item(ID_CLIP_MP4, &tr(if has_ab { "md.clip_mp4" } else { "md.clip_mp4_need" }), false, clip_ok);
    exp.item(ID_CLIP_GIF, &tr(if has_ab { "md.clip_gif" } else { "md.clip_gif_need" }), false, clip_ok);
    exp.item(ID_CLIP_MP3, &tr(if has_ab { "md.clip_mp3" } else { "md.clip_mp3_need" }), false, clip_ok);
    exp.sep();
    exp.item(ID_CONV_MP4, &tr("mo.conv_mp4"), false, clip_ok);
    exp.item(ID_CONV_MP3, &tr("mo.conv_mp3"), false, clip_ok);
    vid.item(ID_MEDIAINFO, &format!("{}\tCtrl+I", tr("mi.menu")), false, loaded);
    vid.item(ID_STATS, &format!("{}\tI", tr("mi.stats")), false, loaded);
    vid.item(ID_BADGE, &tr("bd.menu"), false, loaded);
    vid.sep();
    vid.add(ID_PREFS_HDR, &tr("pf.hdr_dlg"));
    root.sub(&tr("menu.video"), vid);

    let aud = M::new();
    let (at, _) = tracks_menu(&tracks, "audio", AID_BASE);
    aud.sub(&tr("menu.atrack"), at);
    let dev = M::new();
    lap("章節與畫面");
    let adevs = crate::extras::audio_devices();
    lap("音訊裝置清單");
    for (i, (_, label, on)) in adevs.iter().take(ADEV_MAX).enumerate() {
        dev.item(ADEV_BASE + i as u32, &label.replace('&', "&&"), *on, true);
    }
    aud.sub(&tr("ext.adev"), dev);
    aud.item(ID_PREF_EXT_AUDIO, &tr("menu.pref_ext_audio"), crate::appcfg::get().prefer_external_audio, true);
    aud.sep();
    aud.item(ID_MUTE, &format!("{}\tM", tr("menu.mute")), mp.get_bool("mute"), true);
    aud.add(ID_VOL_UP, &format!("{}\t↑", tr("menu.vol_up")));
    aud.add(ID_VOL_DN, &format!("{}\t↓", tr("menu.vol_dn")));
    aud.item(ID_REMEMBER_VOL, &tr("ft.remember_vol"), crate::feats::remember_volume(), true);
    aud.sep();
    // 音效
    let fx = M::new();
    fx.item(ID_AFX_VOICE, &tr("afx.voice"), crate::audiofx::voice_on(), true);
    fx.item(ID_AFX_NORM, &tr("afx.norm"), crate::audiofx::norm_on(), true);
    // 音訊類的快速濾鏡（本次播放）：以前和視訊濾鏡一起列在「視訊 › 進階畫面 › 濾鏡」
    for (i, (key, on)) in crate::feats::quick_filters().iter().enumerate() {
        if crate::decfilt::FILTERS[i].1 == "af" {
            fx.item(QFLT_BASE + i as u32, &tr(key), *on, loaded);
        }
    }
    fx.add(ID_ADJUST, &format!("{}\tF7", tr("menu.eq")));
    fx.sep();
    let pm = M::new();
    let cur_p = crate::more::pitch();
    for k in (-6..=6).rev() {
        if k == 0 {
            pm.item(ID_PITCH_RESET, &tr("mo.pitch_reset"), cur_p == 0, loaded);
        } else {
            pm.item(PITCH_BASE + (k + 12) as u32, &format!("{k:+}"), cur_p == k, loaded);
        }
    }
    fx.sub(&trf("mo.pitch_menu", &[&format!("{cur_p:+}")]), pm);
    let chm = M::new();
    let cur_ch = crate::more::channel_mode();
    chm.item(ID_CH_NORMAL, &tr("mo.ch_normal"), cur_ch.is_none(), loaded);
    for (i, (k, _)) in crate::more::CHANNEL_MODES.iter().enumerate() {
        chm.item(CH_BASE + i as u32, &tr(k), cur_ch == Some(i), loaded);
    }
    fx.sub(&tr("mo.ch_menu"), chm);
    aud.sub(&tr("menu.afx"), fx);
    // 消人聲：快速（即時）與 AI 兩種放在一起
    let voc = M::new();
    voc.item(ID_KARAOKE, &tr("vocal.fast"), crate::feats::karaoke_on(), loaded);
    voc.item(ID_AI_KARAOKE, &tr("vocal.ai"), crate::vocal::enabled(), true);
    voc.sep();
    let aim = M::new();
    if let Some(st) = crate::vocal::status_text() {
        aim.item(ID_AI_STATUS, &st, false, false);
        aim.sep();
    }
    let cur_m = crate::vocal::model().key;
    for (i, m) in crate::vocal::MODELS.iter().enumerate() {
        aim.item(AI_MODEL_BASE + i as u32, &tr(&format!("ai.model_{}", m.key)), cur_m == m.key, true);
    }
    aim.sep();
    let dev = crate::vocal::device_label();
    let cpu_label = if dev.is_empty() { tr("ai.cpu_only") } else { format!("{}\t{}", tr("ai.cpu_only"), trf("ai.now", &[&dev])) };
    aim.item(ID_AI_CPU, &cpu_label, crate::vocal::cpu_only(), true);
    aim.item(ID_AI_PREFETCH, &tr("ai.prefetch"), crate::vocal::prefetch_on(), true);
    aim.sep();
    aim.add(ID_AI_CLEAR, &trf("ai.clear", &[&format!("{:.0}", crate::vocal::cache_mb())]));
    aim.add(ID_AI_DIR, &tr("ai.open_dir"));
    if PALETTE_BUILD.with(|c| c.get()) {
        voc.sub(&tr("ai.settings"), aim);
    } else {
        // 模型、只用 CPU、預先處理下一首是不常改的設定，放在偏好設定；選單只留會用到的動作
        unsafe {
            DestroyMenu(aim.0);
        }
        voc.add(ID_PREFS_AI, &tr("ai.settings_dlg"));
        voc.add(ID_AI_CLEAR, &trf("ai.clear", &[&format!("{:.0}", crate::vocal::cache_mb())]));
        voc.add(ID_AI_DIR, &tr("ai.open_dir"));
    }
    aud.sub(&tr("menu.vocal"), voc);
    let ad = M::new();
    ad.add(ID_ADELAY_UP, &tr("menu.adelay_up"));
    ad.add(ID_ADELAY_DN, &tr("menu.adelay_dn"));
    ad.add(ID_ADELAY_RST, &tr("menu.adelay_rst"));
    aud.sub(&tr("menu.adelay"), ad);
    aud.sep();
    let viz = M::new();
    let page = crate::music::enabled();
    viz.item(ID_MUSIC_PAGE, &tr("mu.page"), page, true);
    let lf = M::new();
    for (i, k) in LYRIC_FILL.iter().enumerate() {
        lf.item(LYRIC_FILL_BASE + i as u32, &tr(&format!("mu.fill_{k}")), crate::music::fill_mode() == *k, true);
    }
    viz.sub(&tr("mu.fill"), lf);
    viz.sep();
    let vm = if page { "off".to_string() } else { crate::feats::viz_mode() };
    for (i, (k, _)) in crate::feats::VIZ.iter().enumerate() {
        viz.item(VIZ_BASE + i as u32, &tr(&format!("ft.viz_{k}")), vm == *k, true);
    }
    viz.sep();
    viz.item(ID_COVER_FIRST, &tr("ft.cover_first"), crate::feats::cover_first(), true);
    aud.sub(&tr("ft.music"), viz);
    root.sub(&tr("menu.audio"), aud);

    let sub = M::new();
    let (st, _) = tracks_menu(&tracks, "sub", SID_BASE);
    let s2 = M::new();
    let sec = crate::extras::secondary_sid();
    for t in tracks.as_array() {
        if t.get("type").and_then(|n| n.as_str()) != Some("sub") {
            continue;
        }
        let id = t.get("id").and_then(|n| n.as_i64()).unwrap_or(0);
        s2.item(SUB2_BASE + id as u32, &track_label(t), id == sec, true);
    }
    s2.sep();
    s2.item(ID_SUB2_OFF, &tr("ext.sub2_none"), sec <= 0, true);
    s2.add(ID_SUB2_PREFS, &tr("subdl.sub2_prefs"));
    // 彈幕
    let dm = M::new();
    dm.item(ID_DM, &tr("dm.show"), crate::danmaku::on(), true);
    if let Some(st) = crate::danmaku::status() {
        dm.item(ID_DM_STATUS, &st, false, false);
    }
    dm.sep();
    dm.item(ID_DM_LOAD, &tr("dm.load"), false, loaded);
    dm.item(ID_DM_RELOAD, &tr("dm.reload"), false, loaded);
    dm.item(ID_DM_AUTO, &tr("dm.auto"), crate::danmaku::auto_on(), true);
    dm.sep();
    let sub_of = |base: u32, vals: &[i32], cur: i32, fmt: &dyn Fn(i32) -> String| {
        let m = M::new();
        for (i, v) in vals.iter().enumerate() {
            m.item(base + i as u32, &fmt(*v), cur == *v, true);
        }
        m
    };
    dm.sub(&tr("dm.opacity"), sub_of(DM_OPA_BASE, crate::danmaku::OPACITIES, crate::danmaku::opacity(), &|v| format!("{v}%")));
    dm.sub(&tr("dm.size"), sub_of(DM_SIZE_BASE, crate::danmaku::SIZES, crate::danmaku::size(), &|v| format!("{v}%")));
    dm.sub(&tr("dm.speed"), sub_of(DM_SPEED_BASE, crate::danmaku::SPEEDS, crate::danmaku::speed(), &|v| trf("dm.speed_s", &[&v.to_string()])));
    dm.sub(&tr("dm.area"), sub_of(DM_AREA_BASE, crate::danmaku::AREAS, crate::danmaku::area(), &|v| format!("{v}%")));
    dm.sep();
    dm.item(ID_DM_SMOOTH, &tr("dm.smooth"), crate::danmaku::smooth_on(), true);
    dm.item(ID_DM_OVERLAP, &tr("dm.overlap"), crate::danmaku::overlap(), true);
    dm.item(ID_DM_HIDE_TOP, &tr("dm.hide_top"), crate::danmaku::hide_top(), true);
    dm.item(ID_DM_HIDE_BOTTOM, &tr("dm.hide_bottom"), crate::danmaku::hide_bottom(), true);
    dm.item(ID_DM_HIDE_COLOR, &tr("dm.hide_color"), crate::danmaku::hide_color(), true);
    dm.add(ID_DM_BLOCK, &tr("dm.block"));
    dm.add(ID_PREFS_DM, &tr("dm.prefs"));
    let whm = M::new();
    if let Some(st) = crate::aisub::status_text() {
        whm.item(ID_WH_STATUS, &st, false, false);
        whm.sep();
    }
    whm.item(ID_WH_AUTO, &tr("wh.auto"), crate::aisub::auto_on(), true);
    whm.sep();
    let wl = crate::aisub::lang();
    for (i, l) in crate::aisub::LANGS.iter().enumerate() {
        whm.item(WH_LANG_BASE + i as u32, &tr(&format!("wh.lang_{l}")), wl == *l, true);
    }
    whm.item(ID_WH_TR, &tr("wh.translate"), crate::aisub::translate_on(), true);
    // 同時翻譯成第二字幕（例如中文影片加日文字幕）
    let tlm = M::new();
    let tl = crate::aisub::tl_lang();
    tlm.item(WH_TL_BASE, &tr("wh.tl_none"), tl.is_empty(), true);
    for (i, (code, name)) in crate::feats::TR_LANGS.iter().enumerate() {
        tlm.item(WH_TL_BASE + 1 + i as u32, name, tl == *code, true);
    }
    whm.sub(&tr("wh.tl_menu"), tlm);
    whm.sep();
    let wm = crate::aisub::model().key;
    for (i, m) in crate::aisub::MODELS.iter().enumerate() {
        whm.item(WH_MODEL_BASE + i as u32, &tr(&format!("wh.model_{}", m.key)), wm == m.key, true);
    }
    whm.sep();
    let wd = crate::aisub::device();
    let nv = crate::aisub::nvidia_name();
    for (i, d) in crate::aisub::DEVICES.iter().enumerate() {
        let label = match *d {
            "auto" => trf("wh.dev_auto", &[&crate::aisub::device_label()]),
            "cuda" => match &nv {
                Some(n) => trf("wh.dev_cuda", &[n]),
                None => format!("{}　{}", trf("wh.dev_cuda", &["NVIDIA"]), tr("wh.no_nvidia_short")),
            },
            _ => tr("wh.dev_cpu"),
        };
        whm.item(WH_DEV_BASE + i as u32, &label, wd == *d, true);
    }
    whm.sep();
    whm.item(ID_WH_SAVE, &tr("wh.save"), false, crate::aisub::active());
    whm.add(ID_WH_DIR, &tr("wh.open_dir"));
    let tools = M::new();
    tools.add(ID_SUBFONTS, &tr("sf.menu"));
    tools.add(ID_AUTOSYNC, &tr("as.menu"));
    tools.add(ID_AUTOSYNC1, &tr("as1.menu"));
    tools.add(ID_SUBTIME, &tr("st.menu"));
    tools.add(ID_FONTORG, &tr("fo.menu"));
    let trm = M::new();
    trm.item(ID_TRANSLATE, &tr("ft.tr_toggle"), crate::feats::translate_on(), true);
    trm.sep();
    let tl = crate::feats::translate_lang();
    for (i, (code, name)) in crate::feats::TR_LANGS.iter().enumerate() {
        trm.item(TRL_BASE + i as u32, name, tl == *code, true);
    }
    let mg = M::new();
    let mm = crate::feats::margin_mode();
    for (i, k) in crate::feats::MARGIN_MODES.iter().enumerate() {
        mg.item(MARGIN_BASE + i as u32, &tr(&format!("ft.margin_m_{k}")), mm == *k, true);
    }
    // 組合：開關與軌道｜載入與搜尋｜調整、AI、工具、彈幕｜選字幕的規則
    sub.item(ID_SUB_VIS, &tr("menu.sub_vis"), mp.get_bool("sub-visibility"), true);
    sub.sub(&tr("menu.strack"), st);
    sub.sub(&tr("ext.sub2"), s2);
    sub.sep();
    sub.add(ID_OPEN_SUB, &tr("menu.sub_load"));
    sub.item(ID_SUBDL, &tr("subdl.menu"), false, loaded);
    sub.item(ID_SUBLIST, &tr("mo.subs_menu"), false, loaded);
    sub.sep();
    let sadj = M::new();
    sadj.add(ID_SDELAY_UP, &tr("menu.sdelay_up"));
    sadj.add(ID_SDELAY_DN, &tr("menu.sdelay_dn"));
    sadj.add(ID_SDELAY_RST, &tr("menu.sdelay_rst"));
    sadj.sep();
    sadj.sub(&tr("ss.menu"), sub_of(SUBSIZE_BASE, crate::feats::SUB_SIZES, crate::feats::sub_size(), &crate::feats::sub_size_label));
    sadj.add(ID_SSCALE_UP, &tr("menu.sscale_up"));
    sadj.add(ID_SSCALE_DN, &tr("menu.sscale_dn"));
    sadj.sep();
    sadj.sub(&tr("ft.margin"), mg);
    sub.sub(&tr("menu.sub_adjust"), sadj);
    let sai = M::new();
    sai.item(ID_WH, &tr("wh.menu"), crate::aisub::active(), loaded);
    if PALETTE_BUILD.with(|c| c.get()) {
        sai.sub(&tr("wh.settings"), whm);
    } else {
        // 語言、模型、運算方式等 17 項設定搬到偏好設定的「AI 字幕與消人聲」分頁；選單只留動作
        unsafe {
            DestroyMenu(whm.0);
        }
        if let Some(st) = crate::aisub::status_text() {
            sai.item(ID_WH_STATUS, &st, false, false);
        }
        sai.item(ID_WH_SAVE, &tr("wh.save"), false, crate::aisub::active());
        sai.add(ID_WH_DIR, &tr("wh.open_dir"));
        sai.add(ID_PREFS_AI, &tr("wh.settings_dlg"));
    }
    sai.sep();
    sai.sub(&tr("ft.tr"), trm);
    sub.sub(&tr("menu.sub_ai"), sai);
    sub.sub(&tr("menu.subtools"), tools);
    sub.sub(&tr("dm.menu"), dm);
    sub.sep();
    sub.item(ID_PREF_EXT_SUB, &tr("menu.pref_ext_sub"), crate::appcfg::get().prefer_external_sub, true);
    sub.item(ID_SMART_SUB, &tr("ft.smart_sub"), crate::feats::smart_sub_on(), true);
    root.sub(&tr("menu.sub"), sub);

    let pl = M::new();
    lap("音訊選單");
    let list = mp.get_node("playlist").unwrap_or_default();
    let items = list.as_array();
    for (i, e) in items.iter().take(PL_MAX).enumerate() {
        let name = e
            .get("title")
            .and_then(|n| n.as_str())
            .map(|s| s.to_string())
            .or_else(|| e.get("filename").and_then(|n| n.as_str()).and_then(crate::bahamut::title_for))
            .unwrap_or_else(|| {
                let f = e.get("filename").and_then(|n| n.as_str()).unwrap_or("");
                std::path::Path::new(f).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| f.to_string())
            });
        let cur = e.get("current").and_then(|n| n.as_bool()).unwrap_or(false);
        pl.item(PL_BASE + i as u32, &format!("{}. {}", i + 1, name.replace('&', "&&")), cur, true);
    }
    if items.is_empty() {
        pl.item(0, &tr("menu.pl_empty"), false, false);
    } else if items.len() > PL_MAX {
        pl.item(0, &trf("menu.pl_more", &[&(items.len() - PL_MAX).to_string()]), false, false);
    }
    pl.sep();
    pl.item(ID_PLAYLIST, &format!("{}\tF6", tr("menu.pl_panel")), playlist::visible(), true);
    let ml = M::new();
    ml.item(ID_LIST_SAVE, &tr("mo.list_save"), false, !items.is_empty());
    let saved = crate::more::saved_lists();
    if !saved.is_empty() {
        ml.sep();
    }
    for (i, (name, _)) in saved.iter().take(100).enumerate() {
        ml.add(MYLIST_BASE + i as u32, &name.replace('&', "&&"));
    }
    ml.sep();
    ml.add(ID_LIST_DIR, &tr("mo.list_dir"));
    pl.sub(&tr("mo.lists"), ml);
    pl.item(ID_FOLDER_PL, &tr("ui.folder_pl"), crate::appcfg::ext_on("folder_playlist", true), true);
    pl.item(ID_NET_PL, &tr("nl.toggle"), crate::netlist::enabled(), true);
    pl.add(ID_SHUFFLE, &tr("menu.shuffle"));
    pl.add(ID_PL_CLEAR, &tr("menu.pl_clear"));
    root.sub(&tr("menu.playlist"), pl);
    // 情境模式（動畫／電影／音樂…一鍵套用）
    let scm = M::new();
    let cur_sc = crate::scene::current();
    scm.item(ID_SCENE_AUTO, &tr("sc.auto"), crate::scene::auto_on(), true);
    scm.sep();
    for (i, s) in crate::scene::ALL.iter().enumerate() {
        scm.item(SCENE_BASE + i as u32, &format!("{}\t{}", s.label(), tr(&format!("sc.h_{}", s.key()))), cur_sc == *s, true);
    }
    scm.sep();
    scm.item(ID_SCENE_MEMC, &tr("sc.memc_opt"), crate::scene::memc_opt(), true);
    scm.item(ID_HW_AUTO, &tr("hw.menu_auto"), crate::hw::auto_on(), true);
    let nfix = crate::hw::conflict_count();
    if nfix > 0 {
        scm.add(ID_HW_FIX, &trf("hw.menu_fix", &[&nfix.to_string()]));
    }
    scm.add(ID_HW_INFO, &tr("hw.menu_info"));
    root.sub(&trf("sc.menu", &[&cur_sc.label()]), scm);
    root.sub(&tr("menu.shot_export"), exp);

    root.sep();
    root.item(ID_FULL, &format!("{}\tEnter", tr("menu.full")), mp.get_bool("fullscreen"), true);
    let win = M::new();
    win.item(ID_ONTOP, &format!("{}\tCtrl+T", tr("menu.ontop")), mp.get_bool("ontop"), true);
    win.item(ID_ONTOP_PLAYING, &tr("ft.ontop_playing"), crate::feats::ontop_playing(), true);
    win.item(ID_MINI, &format!("{}\tCtrl+M", tr("menu.mini")), app::is_mini(), true);
    win.item(ID_BORDERLESS, &tr("menu.borderless"), app::is_borderless(), true);
    let fm = M::new();
    let cur_m = crate::feats::fs_monitor_index();
    fm.item(FSMON_BASE, &tr("ft.fs_auto"), cur_m == 0, true);
    lap("播放清單與其他");
    for (i, mo) in crate::feats::monitors().iter().enumerate().take(15) {
        let r = mo.rect;
        let label = format!("{} {}  ({}×{}){}", tr("ft.fs_monitor"), i + 1, r.right - r.left, r.bottom - r.top, if mo.primary { format!("  {}", tr("ft.fs_primary")) } else { String::new() });
        fm.item(FSMON_BASE + 1 + i as u32, &label, cur_m == i + 1, true);
    }
    win.sub(&tr("ft.fs_screen"), fm);
    win.sep();
    win.add(ID_NEW_WINDOW, &tr("mi.new_window"));
    root.sub(&tr("menu.window"), win);
    // 外觀：佈景主題（深色／淺色另外切換，每個主題只列一次；主題色可自訂）＋控制列、工具列
    let tm = M::new();
    let cur = theme::cur_id();
    let cur_dark = theme::cur().dark;
    let cur_fam = theme::family_of(&cur);
    let builtin = theme::FAMILIES.contains(&cur_fam.as_str());
    tm.item(ID_THEME_DARK, &tr("menu.mode_dark"), cur_dark, !builtin || theme::variant(&cur_fam, true).is_some());
    tm.item(ID_THEME_LIGHT, &tr("menu.mode_light"), !cur_dark, !builtin || theme::variant(&cur_fam, false).is_some());
    tm.sep();
    // 佈景主題清單收在子選單裡（標題帶著目前用的那一個），外觀這一層才不會太長
    lap("視窗");
    let all = theme::all();
    lap("佈景主題清單");
    let tl = M::new();
    for (n, fam) in theme::FAMILIES.iter().enumerate() {
        // 分隔：琥珀｜播放器風格｜網站風格｜配色
        if n == 2 || n == 9 || n == 11 {
            tl.sep();
        }
        let Some(id) = theme::variant(fam, cur_dark).or_else(|| theme::variant(fam, !cur_dark)) else { continue };
        let Some(i) = all.iter().position(|t| t.id == id) else { continue };
        tl.item(THEME_BASE + i as u32, &tr(&format!("tf.{fam}")), cur_fam == *fam && builtin, true);
    }
    let cur_name = if builtin { tr(&format!("tf.{cur_fam}")) } else { all.iter().find(|t| t.id == cur).map(|t| t.name.replace('&', "&&")).unwrap_or_default() };
    let tl_title = if cur_name.is_empty() { tr("menu.themes") } else { trf("menu.themes_cur", &[&cur_name]) };
    tm.sub(&tl_title, tl);
    // 主題色
    let am = M::new();
    let cur_acc = crate::appcfg::ext("accent", "").to_uppercase();
    am.item(ACCENT_BASE, &tr("menu.accent_theme"), cur_acc.is_empty(), true);
    am.sep();
    for (i, hx) in theme::ACCENTS.iter().enumerate() {
        am.item(ACCENT_BASE + 1 + i as u32, &tr(&format!("accent.{}", i)), cur_acc == *hx, true);
    }
    am.sep();
    let custom = !cur_acc.is_empty() && !theme::ACCENTS.contains(&cur_acc.as_str());
    let clabel = if custom { format!("{}　#{cur_acc}", tr("menu.accent_custom")) } else { tr("menu.accent_custom") };
    am.item(ID_ACCENT_CUSTOM, &clabel, custom, true);
    tm.sub(&tr("menu.accent"), am);
    // 磨砂主題：直接在這裡換背景圖
    if theme::cur().glass {
        tm.sub(&tr("ic.bg_menu"), bg_menu());
    }
    // 自訂主題（themes 資料夾）
    let cm = M::new();
    let mut has_custom = false;
    let mut cur_custom = false;
    for (i, t) in all.iter().enumerate().take(200) {
        if t.file.is_some() {
            has_custom = true;
            cur_custom |= t.id == cur;
            // 有寫作者的話帶在名稱後面
            let label = if t.author.is_empty() { t.name.clone() } else { format!("{}　— {}", t.name, t.author) };
            cm.item(THEME_BASE + i as u32, &label.replace('&', "&&"), t.id == cur, true);
        }
    }
    if has_custom {
        cm.sep();
    }
    cm.add(ID_THEME_EDIT, &tr("menu.theme_edit"));
    cm.add(ID_THEME_LIB, &tr("menu.theme_lib"));
    cm.add(ID_THEME_INSTALL, &tr("menu.theme_install"));
    // 匯出：目前用的是自訂主題才有東西可以包
    cm.item(ID_THEME_EXPORT, &tr("menu.theme_export"), false, cur_custom);
    cm.add(ID_THEME_DIR, &tr("menu.theme_dir"));
    // 這個主題是誰做的
    cm.item(ID_THEME_ABOUT, &tr("menu.theme_about"), false, cur_custom);
    let ctitle = if cur_custom { format!("{}　✓", tr("menu.tg_custom")) } else { tr("menu.tg_custom") };
    tm.sub(&ctitle, cm);
    tm.sep();
    let bs = M::new();
    let cur_bs = crate::bar::bar_style_key();
    for (i, (k, label)) in crate::bar::BAR_STYLES.iter().enumerate() {
        bs.item(BARSTYLE_BASE + i as u32, &tr(label), cur_bs == *k, true);
    }
    bs.sep();
    let bb = M::new();
    for (i, b) in crate::bar::ALL_BTNS.iter().enumerate() {
        bb.item(BARBTN_BASE + i as u32, &crate::bar::btn_label(*b).replace('&', "&&"), !crate::bar::btn_hidden(*b), *b != crate::bar::Btn::Play);
    }
    if PALETTE_BUILD.with(|c| c.get()) {
        bs.sub(&tr("bs.buttons"), bb);
    } else {
        unsafe {
            DestroyMenu(bb.0);
        }
    }
    tm.sub(&tr("bs.menu"), bs);
    // 24 顆按鈕放在選單裡每勾一次選單就關掉，改成一個可以連續勾選的視窗
    tm.add(ID_BAR_BTNS, &tr("bs.buttons_dlg"));
    tm.item(ID_SHOW_BAR, &tr("menu.show_bar"), crate::appcfg::get().show_bar, true);
    tm.item(ID_BAR_FLOAT, &tr("menu.bar_float"), crate::appcfg::get().bar_float, true);
    if crate::side::available() {
        tm.item(ID_SIDE_BAR, &tr("menu.side_bar"), crate::side::wanted(), true);
    }
    root.sub(&tr("menu.look"), tm);
    root.sep();
    root.add(ID_SETTINGS, &format!("{}\tF5", tr("menu.settings")));
    let hm = M::new();
    if crate::help::manual().is_some() {
        hm.add(ID_MANUAL, &tr("help.manual"));
    }
    hm.add(ID_HELP, &format!("{}\tShift+F1", tr("help.menu")));
    hm.add(ID_WELCOME, &tr("wel.menu"));
    hm.sep();
    hm.add(ID_UPDATE, &tr("menu.update"));
    hm.add(ID_CLEANUP, &tr("cu.menu"));
    hm.sep();
    hm.add(ID_ABOUT, &tr("menu.about"));
    root.sub(&tr("menu.help"), hm);
    // 指令面板（F1）額外搜尋得到的項目：已移到偏好設定，但用搜尋還是找得到
    if PALETTE_BUILD.with(|c| c.get()) {
        let extra = M::new();
        let tmm = M::new();
        let tm_cur = crate::bar::time_mode();
        for (i, k) in ["tm.elapsed", "tm.remaining", "tm.countdown"].iter().enumerate() {
            tmm.item(TIMEMODE_BASE + i as u32, &tr(k), tm_cur == i as u32, true);
        }
        extra.sub(&tr("menu.time_mode"), tmm);
        extra.item(ID_PAUSE_MIN, &tr("ft.pause_min"), crate::feats::pause_minimize_on(), true);
        extra.item(ID_HOLD, &tr("hold.menu"), crate::input::hold_on(), true);
        extra.add(ID_SUB_OFF, &tr("menu.sub_off"));
        // 待機畫面自訂（portable_config\idle.ini）
        let ic = M::new();
        let icfg = crate::idlecfg::get();
        let hidden = |v: &Option<String>| v.as_deref() == Some("");
        let has_logo = icfg.logo.as_deref().is_some_and(|p| !p.is_empty());
        ic.item(ID_IC_LOGO, &tr("ic.logo"), has_logo, true);
        ic.item(ID_IC_HIDE_LOGO, &tr("ic.hide_logo"), hidden(&icfg.logo), true);
        ic.sep();
        ic.item(ID_IC_TITLE, &tr("ic.title"), icfg.title.as_deref().is_some_and(|t| !t.is_empty()), true);
        ic.item(ID_IC_HIDE_TITLE, &tr("ic.hide_title"), hidden(&icfg.title), true);
        ic.item(ID_IC_HIDE_SUB, &tr("ic.hide_sub"), hidden(&icfg.subtitle), true);
        ic.item(ID_IC_HIDE_HINT, &tr("ic.hide_hint"), hidden(&icfg.hint), true);
        ic.sep();
        ic.sub(&tr("ic.bg_menu"), bg_menu());
        ic.sep();
        ic.add(ID_IC_EDIT, &tr("ic.edit"));
        ic.add(ID_IC_RESET, &tr("ic.reset"));
        extra.sub(&tr("ic.menu"), ic);
        extra.item(ID_GESTURES, &tr("ft.gestures"), crate::input::gestures_on(), true);
        let om = M::new();
        let cur_o = crate::more::opacity();
        for (i, v) in crate::more::OPACITY.iter().enumerate() {
            om.item(OPA_BASE + i as u32, &format!("{v}%"), cur_o == *v, true);
        }
        extra.sub(&tr("mo.opacity"), om);
        let wm = M::new();
        let cur_w = crate::more::wheel_mode();
        for (i, k) in crate::more::WHEEL_MODES.iter().enumerate() {
            wm.item(WHEEL_BASE + i as u32, &tr(&format!("mo.wheel_{k}")), cur_w == *k, true);
        }
        extra.sub(&tr("mo.wheel"), wm);
        let fs = M::new();
        let (uf, us) = crate::util::ui_font();
        fs.add(ID_UI_FONT, &trf("ui.font_pick", &[&if uf.is_empty() { tr("ui.font_theme") } else { uf.clone() }]));
        fs.sep();
        for (i, v) in UI_SCALES.iter().enumerate() {
            fs.item(UISCALE_BASE + i as u32, &format!("{v}%"), us == *v, true);
        }
        extra.sub(&tr("ui.font_menu"), fs);
        extra.item(ID_USE_UOSC, &tr("ui.use_uosc"), crate::appcfg::ext_on("use_uosc", false), true);
        extra.item(ID_BUILTIN_THUMB, &tr("menu.builtin_thumb"), crate::appcfg::get().builtin_thumbs, true);
        let lm = M::new();
        let lc = lang::code();
        for (i, (code, name)) in lang::available().iter().enumerate().take(200) {
            lm.item(LANG_BASE + i as u32, &format!("{name}　({code})"), *code == lc, true);
        }
        lm.sep();
        lm.add(ID_LANG_DIR, &tr("menu.lang_dir"));
        extra.sub(&tr("menu.lang"), lm);
        extra.add(ID_ASSOC, &tr("menu.assoc"));
        extra.add(ID_SETTINGS_ADV, &tr("menu.settings_adv"));
        extra.add(ID_KEYS, &tr("key.menu_item"));
        let cfg = M::new();
        let cur_dir = crate::appcfg::mpv_config_dir();
        cfg.item(0, &trf("menu.conf_current", &[&cur_dir.display().to_string()]).replace('&', "&&"), false, false);
        cfg.add(ID_PICK_CONF, &tr("menu.pick_conf"));
        cfg.item(ID_OWN_CONF, &tr("menu.own_conf"), false, crate::appcfg::is_external());
        cfg.sep();
        cfg.add(ID_EDIT_CONF, &tr("menu.edit_conf"));
        cfg.add(ID_EDIT_INPUT, &tr("menu.edit_input"));
        cfg.add(ID_CONF_DIR, &tr("menu.conf_dir"));
        cfg.sep();
        cfg.add(ID_CLEAN_CONF, &tr("cl.menu"));
        extra.sub(&tr("menu.conffiles"), cfg);
        extra.item(ID_SINGLE, &tr("mi.single"), crate::appcfg::get().single_instance, true);
        root.sub(&tr("menu.more_settings"), extra);
    }
    root.sep();
    root.add(ID_EXIT, &tr("menu.exit"));
    root
}

/// 顯示彈出選單（所有 TrackPopupMenu 都走這裡）。
/// 選單開著的期間每 50ms 確認一次選單視窗在最上層：主視窗置頂、控制列重排等改變 Z 順序時，
/// 選單有時會被主視窗蓋住，只露出視窗外的部分
pub unsafe fn track(menu: HMENU, flags: u32, x: i32, y: i32, owner: windows_sys::Win32::Foundation::HWND) -> i32 {
    unsafe extern "system" fn raise(_: windows_sys::Win32::Foundation::HWND, _: u32, _: usize, _: u32) {
        // 被工作列蓋到的選單搬回工作區裡（很長的子選單最下面幾項才點得到）
        crate::menuaim::keep_menus_in_work_area();
        // 每個選單視窗的外框上色：選單互相重疊時才分得出邊界
        crate::menuaim::outline_open_menus();
        // 從最上層往下走一遍 Z 順序：記下本程式的選單視窗（子選單也是一個），直到碰到主視窗為止。
        // 只有選單掉到主視窗底下時才處理，而且照原本的上下順序一起拉回去；
        // 每次都硬拉的話，主選單和子選單會輪流蓋來蓋去，重疊的地方就會閃爍
        let tid = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        let main = hmain();
        let mut menus = Vec::new();
        let mut below = false;
        let mut seen_main = false;
        let mut w = GetTopWindow(std::ptr::null_mut());
        let mut n = 0;
        while !w.is_null() && n < 2000 {
            n += 1;
            if w == main {
                seen_main = true;
            } else if GetWindowThreadProcessId(w, std::ptr::null_mut()) == tid && IsWindowVisible(w) != 0 {
                let mut buf = [0u16; 16];
                let k = GetClassNameW(w, buf.as_mut_ptr(), buf.len() as i32);
                if k > 0 && String::from_utf16_lossy(&buf[..k as usize]) == "#32768" {
                    menus.push(w);
                    below |= seen_main;
                }
            }
            w = GetWindow(w, GW_HWNDNEXT);
        }
        if !menus.is_empty() {
            menu_seen(below);
        }
        if !below {
            return;
        }
        // 由下往上拉到最上層，最後的上下順序和原本一樣（子選單仍在主選單上面）
        for &m in menus.iter().rev() {
            SetWindowPos(m, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        }
    }
    MENU_OPEN.store(true, std::sync::atomic::Ordering::Relaxed);
    let t = SetTimer(std::ptr::null_mut(), 0, 50, Some(raise));
    // 滑鼠斜著移向子選單時，不讓途中經過的項目把子選單換掉
    crate::menuaim::begin();
    let c = TrackPopupMenu(menu, flags, x, y, 0, owner, std::ptr::null());
    crate::menuaim::end();
    KillTimer(std::ptr::null_mut(), t);
    MENU_OPEN.store(false, std::sync::atomic::Ordering::Relaxed);
    c
}

static MENU_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 右鍵選單開著（控制列這時不要調整 Z 順序）
pub fn menu_open() -> bool {
    MENU_OPEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// 最後一個成功載入的清單項目（mpv 給每個清單項目的固定 id，清單重新排序或刪除其他項目也不會跑掉）
static LAST_ID: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);

/// 檔案成功載入時記下它的清單 id
pub fn note_loaded_pos() {
    let m = mpv();
    let pos = m.get_i64("playlist-playing-pos").filter(|p| *p >= 0).or_else(|| m.get_i64("playlist-pos"));
    if let Some(id) = pos.and_then(|p| m.get_i64(&format!("playlist/{p}/id"))) {
        LAST_ID.store(id, std::sync::atomic::Ordering::Relaxed);
    }
}

/// 播放鍵（底列、空白鍵、遙控器共用）：
/// - 正在播放或暫停中（含緩衝、載入中）：切換暫停
/// - 停止或播放失敗回到待機：重新播放最後一個成功載入的項目（用固定 id 找位置）；
///   找不到時：失敗項目仍在清單才請使用者選擇，否則播第一項；
///   清單是空的就接續最近播放
pub fn play_pause() {
    let m = mpv();
    if !m.get_bool("idle-active") {
        m.cmd(&["cycle", "pause"]);
        return;
    }
    let playlist = m.get_node("playlist").unwrap_or_default();
    let entries = playlist.as_array();
    if !entries.is_empty() {
        let want = LAST_ID.load(std::sync::atomic::Ordering::Relaxed);
        let entry_id = |entry: &crate::mpv::Node| entry.get("id").and_then(crate::mpv::Node::as_i64);
        let known = entries.iter().position(|entry| entry_id(entry) == Some(want));
        if known.is_none() && m.last_failed_playlist_entry().is_some_and(|failed| {
            entries.iter().any(|entry| entry_id(entry) == Some(failed))
        }) {
            m.cmd(&["show-text", &tr("pl.pick_one"), "3000"]);
            if !crate::playlist::visible() {
                crate::playlist::toggle();
            }
            return;
        }
        let idx = known.unwrap_or(0);
        let _ = m.set_prop("pause", "no");
        m.cmd(&["playlist-play-index", &idx.to_string()]);
        return;
    }
    if let Some((path, _)) = crate::recent::list().first() {
        crate::app::load_files(std::slice::from_ref(path));
    }
}

/// 在游標位置顯示右鍵選單
fn popup(m: M) {
    // mpv 的視窗會依系統設定改成深色選單，顯示前改回主題的亮／暗
    crate::skin::set_app_mode();
    let cmd = unsafe {
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hmain());
        let c = track(m.0, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_BOTTOMALIGN, pt.x, pt.y, hmain());
        DestroyMenu(m.0);
        c
    };
    if cmd > 0 {
        run(cmd as u32);
    }
}

/// 控制列的字幕／音軌按鈕：只列出該類軌道
pub fn show_tracks(kind: &str) {
    let tracks = mpv().get_node("track-list").unwrap_or_default();
    let (base, off_id) = if kind == "sub" { (SID_BASE, ID_SUB_OFF) } else { (AID_BASE, 0) };
    let (m, any) = tracks_menu(&tracks, kind, base);
    if !any {
        m.item(0, &tr(if kind == "sub" { "menu.no_strack" } else { "menu.no_atrack" }), false, false);
    }
    m.sep();
    if kind == "sub" {
        m.add(off_id, &tr("menu.sub_off"));
        m.add(ID_OPEN_SUB, &tr("menu.sub_load"));
        m.add(ID_SUBDL, &tr("subdl.menu"));
        m.item(ID_PREF_EXT_SUB, &tr("menu.pref_ext_sub"), crate::appcfg::get().prefer_external_sub, true);
    } else {
        m.item(ID_PREF_EXT_AUDIO, &tr("menu.pref_ext_audio"), crate::appcfg::get().prefer_external_audio, true);
        m.sep();
        m.item(ID_AFX_VOICE, &tr("afx.voice"), crate::audiofx::voice_on(), true);
        m.item(ID_AFX_NORM, &tr("afx.norm"), crate::audiofx::norm_on(), true);
        m.add(ID_ADJUST, &format!("{}\tF7", tr("menu.eq")));
    }
    popup(m);
}

/// 控制列的「⋯」按鈕：列出沒有顯示在控制列上的按鈕，點了等同按那個按鈕
pub fn show_bar_more() {
    let m = M::new();
    let hidden = crate::bar::hidden_list();
    for b in &hidden {
        if let Some(i) = crate::bar::ALL_BTNS.iter().position(|x| x == b) {
            m.add(MORE_BASE + i as u32, &crate::bar::btn_short(*b).replace('&', "&&"));
        }
    }
    if !hidden.is_empty() {
        m.sep();
    }
    m.add(ID_BAR_BTNS, &tr("bs.buttons_dlg"));
    popup(m);
}

/// 控制列的章節按鈕
pub fn show_chapters() {
    let mp = mpv();
    let chapters = mp.get_node("chapter-list").unwrap_or_default();
    let cur_ch = mp.get_i64("chapter").unwrap_or(-1);
    let ch = M::new();
    for (i, c) in chapters.as_array().iter().take(200).enumerate() {
        let t = c.get("time").and_then(|n| n.as_f64()).unwrap_or(0.0);
        let title = c.get("title").and_then(|n| n.as_str()).map(|s| s.to_string()).unwrap_or_else(|| trf("menu.chapter_n", &[&(i + 1).to_string()]));
        ch.item(CHAP_BASE + i as u32, &format!("{}\t{}", title.replace('&', "&&"), fmt_time(t)), i as i64 == cur_ch, true);
    }
    ch.sep();
    ch.item(ID_SKIP_OPED, &tr("ft.skip_oped"), crate::feats::skip_oped_on(), true);
    popup(ch);
}

/// 控制列的速度按鈕
pub fn show_speed() {
    let speed = mpv().get_f64("speed").unwrap_or(1.0);
    let m = M::new();
    for (i, s) in SPEEDS.iter().enumerate() {
        // 動畫瘋最高 2 倍
        let ok = !crate::bahamut::active() || *s <= crate::bahamut::MAX_SPEED;
        m.item(SPEED_BASE + i as u32, &format!("{s}x"), (speed - s).abs() < 0.001, ok);
    }
    popup(m);
}

/// 功能搜尋用：選單裡的一個指令
pub struct Cmd {
    pub id: u32,
    pub label: String,
    /// 所在的子選單（例如「影片 › 濾鏡」）
    pub path: String,
    /// 快捷鍵（選單項目 Tab 後面的文字）
    pub key: String,
    pub checked: bool,
    /// 另一種語言的名稱（中文介面時是英文，反之是中文），搜尋時也比對
    pub alt: String,
}

thread_local! {
    /// 建給指令面板用（多加只在搜尋時出現的項目）
    static PALETTE_BUILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn flatten() -> Vec<Cmd> {
    PALETTE_BUILD.with(|c| c.set(true));
    let m = build();
    PALETTE_BUILD.with(|c| c.set(false));
    let mut out = Vec::new();
    unsafe {
        walk(m.0, "", &mut out);
        DestroyMenu(m.0);
    }
    out
}

/// 把整個右鍵選單（含子選單）攤平成指令清單；不能用的（灰色）項目略過
/// 選單文字還原成一般文字：「&&」是真正的 & 符號（例如英文的「Screenshots && export」），單獨的 & 是快速鍵標記，拿掉
fn plain_label(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '&' {
            if it.peek() == Some(&'&') {
                it.next();
                out.push('&');
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn commands() -> Vec<Cmd> {
    let mut out = flatten();
    out.retain(|c| c.id != ID_PALETTE);
    // 同一個選單用另一種語言再建一次，依位置對應取得別名：英文以外的介面都能用英文搜尋，英文介面則加上中文
    let alt_lang = if crate::lang::code().starts_with("en") { "zh-TW" } else { "en" };
    let mut alt = crate::lang::with_lang(alt_lang, flatten);
    alt.retain(|c| c.id != ID_PALETTE);
    if alt.len() == out.len() {
        for (c, a) in out.iter_mut().zip(alt) {
            if c.id == a.id {
                c.alt = format!("{} {}", a.label, a.path);
            }
        }
    }
    out
}

unsafe fn walk(h: HMENU, path: &str, out: &mut Vec<Cmd>) {
    let n = GetMenuItemCount(h);
    for i in 0..n.max(0) {
        let mut mi: MENUITEMINFOW = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MENUITEMINFOW>() as u32;
        mi.fMask = MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING;
        if GetMenuItemInfoW(h, i as u32, 1, &mut mi) == 0 || mi.fType & MFT_SEPARATOR != 0 {
            continue;
        }
        let mut buf = vec![0u16; mi.cch as usize + 1];
        mi.dwTypeData = buf.as_mut_ptr();
        mi.cch += 1;
        if GetMenuItemInfoW(h, i as u32, 1, &mut mi) == 0 {
            continue;
        }
        let text = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
        let (label, key) = match text.split_once('\t') {
            Some((a, b)) => (plain_label(a), b.trim().to_string()),
            None => (plain_label(&text), String::new()),
        };
        let label = label.trim().trim_end_matches('…').trim_end_matches("...").trim().to_string();
        if label.is_empty() {
            continue;
        }
        if !mi.hSubMenu.is_null() {
            let p = if path.is_empty() { label.clone() } else { format!("{path} › {label}") };
            walk(mi.hSubMenu, &p, out);
        } else if mi.fState & MFS_DISABLED == 0 && mi.wID > 0 {
            out.push(Cmd { id: mi.wID, label, path: path.to_string(), key, checked: mi.fState & MFS_CHECKED != 0, alt: String::new() });
        }
    }
}

// ── 右鍵選單花了多久 ───────────────────────────────────────────────
// 建立選單超過 MENU_SLOW_MS 就在 portable_config\_log\menu_slow.log 記一行，列出每一段花了幾毫秒

const MENU_SLOW_MS: u64 = 150;
/// 從按下右鍵到選單真的出現在畫面上，超過這麼久就記一行（把「按下 → 開始準備 → 準備好 → 顯示出來」拆開）
const MENU_LATE_MS: u64 = 300;

/// 最近一次在影片上按下右鍵的時間（GetTickCount64；0＝沒有）
static RCLICK_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 這次選單：開始顯示的時間、顯示之前已經花掉的毫秒（按下到開始準備, 準備）、看到選單視窗了沒
static SHOW_AT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PRE_WAIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PRE_BUILD: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn tick() -> u64 {
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

/// 要叫出右鍵選單的那一刻：介面自己處理時是放開右鍵的時候，經過播放核心時是按下的時候
pub fn note_right_down() {
    RCLICK_AT.store(tick(), std::sync::atomic::Ordering::Relaxed);
}

/// 各階段花的時間寫成一句（純文字，方便測試）
fn late_text(wait: u64, build: u64, show: u64, was_below: bool) -> String {
    let below = if was_below { "；選單一開始被主視窗蓋住" } else { "" };
    format!("右鍵選單晚了 {} ms 才出現：按下到開始準備 {wait}、準備 {build}、顯示 {show}{below}", wait + build + show)
}

/// 選單視窗第一次出現在畫面上時呼叫（顯示選單期間的計時器）
fn menu_seen(was_below: bool) {
    use std::sync::atomic::Ordering::Relaxed;
    let t0 = SHOW_AT.swap(0, Relaxed);
    if t0 == 0 {
        return;
    }
    let (wait, build, show) = (PRE_WAIT.load(Relaxed), PRE_BUILD.load(Relaxed), tick().saturating_sub(t0));
    if wait + build + show >= MENU_LATE_MS {
        slow_line(&late_text(wait, build, show, was_below));
    }
}


/// （上一個記號的時間, 各段（名稱, 毫秒））
type Laps = (Option<std::time::Instant>, Vec<(&'static str, u64)>);

thread_local! {
    static LAPS: std::cell::RefCell<Laps> = const { std::cell::RefCell::new((None, Vec::new())) };
}

fn lap_reset() {
    LAPS.with(|c| *c.borrow_mut() = (Some(std::time::Instant::now()), Vec::new()));
}

/// 記下「從上一個記號到現在」花了多久，算在 name 這一段
fn lap(name: &'static str) {
    LAPS.with(|c| {
        let mut g = c.borrow_mut();
        let now = std::time::Instant::now();
        if let Some(t) = g.0 {
            let ms = now.duration_since(t).as_millis() as u64;
            g.1.push((name, ms));
        }
        g.0 = Some(now);
    });
}

/// 報告用的文字：只列 5 毫秒以上的段落，最後補「其餘」
fn lap_text(total: u64, laps: &[(&'static str, u64)]) -> String {
    let mut parts: Vec<String> = laps.iter().filter(|l| l.1 >= 5).map(|(n, ms)| format!("{n} {ms}")).collect();
    let rest = total.saturating_sub(laps.iter().map(|l| l.1).sum());
    if rest >= 5 {
        parts.push(format!("其餘 {rest}"));
    }
    parts.join("、")
}

fn menu_report(total: u64) {
    if total < MENU_SLOW_MS {
        return;
    }
    let laps = LAPS.with(|c| c.borrow().1.clone());
    slow_line(&format!("右鍵選單準備了 {total} ms（各段毫秒）：{}", lap_text(total, &laps)));
}

/// 和選單有關的某件事花了 ms 毫秒：超過門檻就記一行
pub fn slow_note(what: &str, ms: u64) {
    if ms >= MENU_SLOW_MS {
        slow_line(&format!("{what}花了 {ms} ms"));
    }
}

fn slow_line(text: &str) {
    let line = format!("[{}] {} {text}\r\n", crate::util::now_string(), env!("CARGO_PKG_VERSION"));
    let p = crate::util::log_file("menu_slow.log");
    let fresh = std::fs::metadata(&p).map(|m| m.len() > 64 * 1024).unwrap_or(true);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(!fresh).write(true).truncate(fresh).open(&p) {
        use std::io::Write;
        let _ = f.write_all(if fresh { format!("\u{feff}{line}") } else { line }.as_bytes());
    }
}

pub fn show_context() {
    crate::skin::set_app_mode();
    // 按下右鍵到現在過了多久（經過播放核心轉一手才到這裡；太久以前的不算這一次）
    let clicked = RCLICK_AT.swap(0, std::sync::atomic::Ordering::Relaxed);
    let wait = if clicked == 0 { 0 } else { tick().saturating_sub(clicked) };
    let t0 = std::time::Instant::now();
    let m = build();
    let build_ms = t0.elapsed().as_millis() as u64;
    menu_report(build_ms);
    PRE_WAIT.store(if wait < 10_000 { wait } else { 0 }, std::sync::atomic::Ordering::Relaxed);
    PRE_BUILD.store(build_ms, std::sync::atomic::Ordering::Relaxed);
    SHOW_AT.store(tick(), std::sync::atomic::Ordering::Relaxed);
    let cmd = unsafe {
        let mut pt: POINT = std::mem::zeroed();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hmain());
        let c = track(m.0, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY, pt.x, pt.y, hmain());
        DestroyMenu(m.0);
        crate::macframe::ensure_native(hmain());
        c
    };
    app::check_frame("menu");
    if cmd > 0 {
        run(cmd as u32);
    }
}

/// 在檔案總管中選取目前播放的檔案
fn reveal_current() {
    let p = mpv().get_str("path").unwrap_or_default();
    if p.is_empty() || p.contains("://") {
        return;
    }
    // mpv 給的可能是相對路徑或用正斜線
    let full = std::path::Path::new(&p).canonicalize().map(|x| x.display().to_string()).unwrap_or(p);
    // canonicalize 會加上 \\?\ 前綴，檔案總管不認得；區網路徑是 \\?\UNC\主機\分享
    let full = match full.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => full.trim_start_matches(r"\\?\").to_string(),
    }
    .replace('/', "\\");
    shell_open("explorer.exe", Some(&format!("/select,\"{full}\"")));
}

pub fn run(cmd: u32) {
    let m = mpv();
    match cmd {
        ID_PALETTE => crate::palette::open(),
        ID_MANUAL => crate::help::open_manual(),
        ID_CLEANUP => crate::cleanup::open(),
        ID_SHOT_DIR => crate::media::open_shot_dir(),
        ID_DL => crate::dl::open(),
        ID_PRIVATE => crate::recent::toggle_private(),
        ID_LIBRARY => crate::libui::open(),
        ID_HELP => crate::help::open(None),
        ID_WELCOME => crate::welcome::open(),
        ID_SCENE_AUTO => crate::scene::toggle_auto(),
        ID_MUSIC_PAGE => crate::music::set_enabled(!crate::music::enabled()),
        x if (LYRIC_FILL_BASE..LYRIC_FILL_BASE + 3).contains(&x) => crate::music::set_fill_mode(LYRIC_FILL[(x - LYRIC_FILL_BASE) as usize]),
        ID_SIDE_BAR => crate::side::toggle_wanted(),
        ID_SCENE_MEMC => crate::scene::toggle_memc_opt(),
        ID_HW_INFO => crate::hw::show_info(),
        ID_HW_AUTO => crate::hw::toggle_auto(),
        ID_HW_FIX => crate::hw::apply_conflicts(),
        x if (SCENE_BASE..SCENE_BASE + crate::scene::ALL.len() as u32).contains(&x) => crate::scene::choose(crate::scene::ALL[(x - SCENE_BASE) as usize]),
        ID_HOLD => crate::input::toggle_hold(),
        ID_SINGLE => app::toggle_single_instance(),
        ID_NEW_WINDOW => app::open_new_window(),
        ID_OPEN => app::open_dialog(),
        ID_OPEN_URL => app::open_clipboard_url(),
        ID_OPEN_SUB => app::open_sub_dialog(),
        ID_OPEN_URL_DLG => crate::netui::open_url_dialog(),
        ID_DLNA => crate::dlna::open(),
        ID_LAN_ADD => crate::netui::lan_add(),
        ID_RECENT_CLEAR => crate::recent::clear(),
        ID_ADJUST => crate::adjust::open(),
        ID_BORDERLESS => {
            let now_border = !app::is_borderless();
            let want = if now_border { "no" } else { "yes" };
            crate::appcfg::set_ext("border", want);
            m.cmd(&["set", "border", want]);
        }
        ID_MINI => app::toggle_mini(),
        ID_BAHAMUT => crate::bahamut::account_dialog(false),
        ID_SH_OFF => crate::shaders::clear(),
        ID_SH_SAVE => crate::shaders::save_default(),
        ID_SH_DIR => {
            let d = crate::shaders::dir();
            let _ = std::fs::create_dir_all(&d);
            shell_open(&d.to_string_lossy(), None);
        }
        ID_UPDATE => crate::update::open(),
        ID_MEMC => crate::vsynth::toggle_memc(),
        ID_RIFE => crate::vsynth::toggle_rife(),
        ID_JANAI => crate::janai::toggle(),
        ID_JANAI_PERF => crate::janai::set_profile(crate::janai::Profile::Perf),
        ID_JANAI_BALANCED => crate::janai::set_profile(crate::janai::Profile::Balanced),
        ID_JANAI_SHARP => crate::janai::toggle_sharp(),
        ID_RTX_VSR => crate::rtx::toggle_vsr(),
        ID_RTX_HDR => crate::rtx::toggle_hdr(),
        ID_AFX_VOICE => crate::audiofx::toggle_voice(),
        ID_ROT_CW => crate::extras::rotate(90),
        ID_ROT_CCW => crate::extras::rotate(-90),
        ID_HFLIP => crate::extras::flip(true),
        ID_VFLIP => crate::extras::flip(false),
        ID_ZOOM_IN => crate::extras::zoom(0.1),
        ID_ZOOM_OUT => crate::extras::zoom(-0.1),
        ID_VIEW_RESET => crate::extras::zoom(0.0),
        ID_PANSCAN => crate::extras::toggle_panscan(),
        ID_JUMP => crate::extras::open_jump(),
        ID_KEYS => crate::keys::open(),
        ID_SUBDL => crate::subdl::open(),
        ID_SUBFONTS => crate::subfonts::open(),
        ID_SUBTIME => crate::subtime::open(),
        ID_FONTORG => crate::fontorg::open(),
        ID_AUTOSYNC => crate::subtime::open_auto(),
        ID_AUTOSYNC1 => crate::subtime::open_auto1(),
        ID_SKIP_OPED => crate::feats::toggle_skip_oped(),
        ID_SKIP_SECS => crate::feats::skip_seconds(),
        ID_GESTURES => {
            let on = !crate::input::gestures_on();
            crate::appcfg::set_ext("gestures", if on { "yes" } else { "no" });
            m.cmd(&["show-text", &tr(if on { "ft.gestures_on" } else { "ft.gestures_off" })]);
        }
        ID_SHOT_CLIP => crate::media::shot_to_clipboard(),
        ID_BURST => crate::media::burst(10),
        ID_SHEET => {
            let (c, r) = crate::feats::sheet_grid();
            crate::media::contact_sheet(c, r);
        }
        ID_ONTOP_PLAYING => crate::feats::toggle_ontop_playing(),
        ID_UI_FONT => crate::feats::pick_ui_font(),
        ID_USE_UOSC => {
            let on = !crate::appcfg::ext_on("use_uosc", false);
            crate::appcfg::set_ext("use_uosc", if on { "yes" } else { "no" });
            msgbox(hmain(), &tr("ui.restart"), MB_ICONINFORMATION);
        }
        ID_NET_PL => crate::netlist::toggle(),
        ID_SUBLIST => crate::more::open_sub_list(),
        ID_BM_MANAGE => crate::more::open_bookmarks(),
        ID_PITCH_RESET => crate::more::set_pitch(0),
        ID_CH_NORMAL => crate::more::set_channel(None),
        ID_COL_NORMAL => crate::more::set_color(None),
        ID_CONV_MP4 => crate::more::convert_whole(0),
        ID_CONV_MP3 => crate::more::convert_whole(2),
        ID_LIST_SAVE => crate::more::save_current_list(),
        ID_LIST_DIR => crate::more::open_lists_dir(),
        c if (PITCH_BASE..PITCH_BASE + 25).contains(&c) => crate::more::set_pitch(c as i32 - PITCH_BASE as i32 - 12),
        c if (CH_BASE..CH_BASE + crate::more::CHANNEL_MODES.len() as u32).contains(&c) => crate::more::set_channel(Some((c - CH_BASE) as usize)),
        c if (COL_BASE..COL_BASE + crate::more::COLOR_MODES.len() as u32).contains(&c) => crate::more::set_color(Some((c - COL_BASE) as usize)),
        c if (OPA_BASE..OPA_BASE + crate::more::OPACITY.len() as u32).contains(&c) => crate::more::set_opacity(crate::more::OPACITY[(c - OPA_BASE) as usize]),
        c if (WHEEL_BASE..WHEEL_BASE + crate::more::WHEEL_MODES.len() as u32).contains(&c) => crate::appcfg::set_ext("wheel_mode", crate::more::WHEEL_MODES[(c - WHEEL_BASE) as usize]),
        c if (MYLIST_BASE..MYLIST_BASE + 100).contains(&c) => crate::more::open_list((c - MYLIST_BASE) as usize),
        c if (BARSTYLE_BASE..BARSTYLE_BASE + crate::bar::BAR_STYLES.len() as u32).contains(&c) => crate::bar::set_bar_style(crate::bar::BAR_STYLES[(c - BARSTYLE_BASE) as usize].0),
        c if (BARBTN_BASE..BARBTN_BASE + crate::bar::ALL_BTNS.len() as u32).contains(&c) => crate::bar::toggle_btn(crate::bar::ALL_BTNS[(c - BARBTN_BASE) as usize]),
        ID_STATS => crate::feats::toggle_stats(),
        ID_DEBAND => m.cmd(&["osd-msg", "cycle", "deband"]),
        ID_CROP_AUTO => crate::feats::auto_crop(),
        ID_CROP_OFF => crate::feats::set_crop_ratio(None),
        ID_3D_OFF => crate::feats::set_stereo(None),
        ID_PREFS_FILTER => crate::prefs::open_named("pf.page.filter"),
        ID_PREFS_AI => crate::prefs::open_named("pf.page.ai"),
        ID_PREFS_DM => crate::prefs::open_named("pf.page.dm"),
        ID_PREFS_HDR => crate::prefs::open_named("pf.page.hdr"),
        c if (MORE_BASE..MORE_BASE + crate::bar::ALL_BTNS.len() as u32).contains(&c) => crate::bar::press(crate::bar::ALL_BTNS[(c - MORE_BASE) as usize]),
        ID_BADGE => {
            if !crate::badge::show() {
                m.cmd(&["show-text", &tr("bd.none"), "2500"]);
            }
        }
        ID_DISC_MENU => crate::disc::nav("menu"),
        ID_DISC_POPUP => crate::disc::nav("popup"),
        ID_DISC_TITLE => crate::disc::nav("title-menu"),
        ID_BAR_BTNS => crate::barbtns::open(),
        ID_REVEAL => reveal_current(),
        c if (QFLT_BASE..QFLT_BASE + 20).contains(&c) => crate::feats::toggle_quick_filter((c - QFLT_BASE) as usize),
        c if (CROP_BASE..CROP_BASE + crate::feats::CROP_RATIOS.len() as u32).contains(&c) => crate::feats::set_crop_ratio(Some((c - CROP_BASE) as usize)),
        c if (S3D_BASE..S3D_BASE + crate::feats::STEREO_MODES.len() as u32).contains(&c) => crate::feats::set_stereo(Some((c - S3D_BASE) as usize)),
        c if (TIMEMODE_BASE..TIMEMODE_BASE + 3).contains(&c) => {
            crate::bar::set_time_mode(c - TIMEMODE_BASE);
            unsafe {
                windows_sys::Win32::Graphics::Gdi::InvalidateRect(app::hbar(), std::ptr::null(), 0);
            }
        }
        ID_FOLDER_PL => {
            let on = !crate::appcfg::ext_on("folder_playlist", true);
            crate::appcfg::set_ext("folder_playlist", if on { "yes" } else { "no" });
            let _ = m.set_prop("autocreate-playlist", if on { "filter" } else { "no" });
        }
        c if (UISCALE_BASE..UISCALE_BASE + UI_SCALES.len() as u32).contains(&c) => crate::feats::set_ui_scale(UI_SCALES[(c - UISCALE_BASE) as usize]),
        ID_PAUSE_MIN => crate::feats::toggle_pause_minimize(),
        ID_REMEMBER_VOL => crate::feats::toggle_remember_volume(),
        ID_SMART_SUB => crate::feats::toggle_smart_sub(),
        ID_CLEAN_CONF => crate::feats::clean_config(),
        c if (SHEET_BASE..SHEET_BASE + crate::feats::SHEET_GRIDS.len() as u32).contains(&c) => crate::feats::set_sheet_grid((c - SHEET_BASE) as usize),
        ID_CLIP_GIF => crate::media::export_clip(1),
        ID_CLIP_MP4 => crate::media::export_clip(0),
        ID_CLIP_MP3 => crate::media::export_clip(2),
        ID_CAST => crate::remote::cast_menu(),
        ID_CAST_PLAY => crate::remote::cast_control("Play"),
        ID_CAST_PAUSE => crate::remote::cast_control("Pause"),
        ID_CAST_STOP => crate::remote::cast_control("Stop"),
        ID_CAST_SYNC => crate::remote::cast_sync(),
        ID_CAST_BURN => crate::cast::toggle_burn(),
        x if (CAST_TX_BASE..CAST_TX_BASE + 3).contains(&x) => crate::cast::set_mode(crate::cast::MODES[(x - CAST_TX_BASE) as usize]),
        x if (CAST_Q_BASE..CAST_Q_BASE + 3).contains(&x) => crate::cast::set_cap(crate::cast::CAPS[(x - CAST_Q_BASE) as usize]),
        ID_REMOTE => crate::remote::toggle_remote(),
        ID_REMOTE_URL => crate::remote::show_url(),
        ID_REMOTE_TOKEN => crate::remote::new_token(),
        ID_IPTV_FILE => crate::iptv::open_file(),
        ID_IPTV_URL => crate::iptv::open_clipboard(),
        ID_IPTV_RELOAD => crate::iptv::reload(),
        ID_KARAOKE => crate::feats::toggle_karaoke(),
        ID_AI_KARAOKE => crate::vocal::toggle(),
        ID_WH => crate::aisub::toggle(),
        ID_WH_AUTO => crate::aisub::toggle_auto(),
        ID_WH_TR => crate::aisub::toggle_translate(),
        ID_WH_SAVE => crate::aisub::save_beside(),
        ID_WH_DIR => crate::aisub::open_dir(),
        x if (WH_LANG_BASE..WH_LANG_BASE + crate::aisub::LANGS.len() as u32).contains(&x) => crate::aisub::set_lang((x - WH_LANG_BASE) as usize),
        x if (WH_MODEL_BASE..WH_MODEL_BASE + crate::aisub::MODELS.len() as u32).contains(&x) => crate::aisub::set_model((x - WH_MODEL_BASE) as usize),
        x if (WH_DEV_BASE..WH_DEV_BASE + crate::aisub::DEVICES.len() as u32).contains(&x) => crate::aisub::set_device((x - WH_DEV_BASE) as usize),
        x if (WH_TL_BASE..=WH_TL_BASE + crate::feats::TR_LANGS.len() as u32).contains(&x) => crate::aisub::set_tl_lang((x - WH_TL_BASE) as usize),
        ID_AI_CPU => crate::vocal::toggle_cpu_only(),
        ID_AI_PREFETCH => crate::vocal::toggle_prefetch(),
        ID_AI_CLEAR => crate::vocal::clear_cache(),
        ID_AI_DIR => crate::vocal::open_dir(),
        x if (AI_MODEL_BASE..AI_MODEL_BASE + 4).contains(&x) => crate::vocal::set_model((x - AI_MODEL_BASE) as usize),
        ID_COVER_FIRST => crate::feats::toggle_cover_first(),
        ID_TRANSLATE => crate::feats::toggle_translate(),
        ID_MEDIAINFO => crate::feats::show_media_info(),
        ID_VR_OFF => crate::feats::set_vr(None),
        c if (VIZ_BASE..VIZ_BASE + crate::feats::VIZ.len() as u32).contains(&c) => crate::feats::choose_viz(crate::feats::VIZ[(c - VIZ_BASE) as usize].0),
        c if (SUBSIZE_BASE..SUBSIZE_BASE + crate::feats::SUB_SIZES.len() as u32).contains(&c) => crate::feats::set_sub_size(crate::feats::SUB_SIZES[(c - SUBSIZE_BASE) as usize]),
        c if (MARGIN_BASE..MARGIN_BASE + crate::feats::MARGIN_MODES.len() as u32).contains(&c) => crate::feats::set_margin(crate::feats::MARGIN_MODES[(c - MARGIN_BASE) as usize]),
        c if (VR_BASE..VR_BASE + crate::feats::VR_MODES.len() as u32).contains(&c) => crate::feats::set_vr(Some((c - VR_BASE) as usize)),
        c if (FSMON_BASE..FSMON_BASE + 16).contains(&c) => crate::feats::set_fs_monitor((c - FSMON_BASE) as usize),
        c if (TRL_BASE..TRL_BASE + crate::feats::TR_LANGS.len() as u32).contains(&c) => crate::feats::set_translate_lang(crate::feats::TR_LANGS[(c - TRL_BASE) as usize].0),
        c if (IPTV_BASE..IPTV_BASE + IPTV_MAX as u32).contains(&c) => crate::iptv::play((c - IPTV_BASE) as usize),
        ID_DM => crate::danmaku::toggle("dm_on", true),
        ID_DM_LOAD => crate::danmaku::load_file_dialog(),
        ID_DM_RELOAD => crate::danmaku::reload(),
        ID_DM_AUTO => crate::danmaku::toggle("dm_auto", true),
        ID_DM_SMOOTH => crate::danmaku::toggle("dm_smooth", true),
        ID_DM_OVERLAP => crate::danmaku::toggle("dm_overlap", false),
        ID_DM_HIDE_TOP => crate::danmaku::toggle("dm_hide_top", false),
        ID_DM_HIDE_BOTTOM => crate::danmaku::toggle("dm_hide_bottom", false),
        ID_DM_HIDE_COLOR => crate::danmaku::toggle("dm_hide_color", false),
        ID_DM_BLOCK => crate::danmaku::edit_block(),
        c if (DM_OPA_BASE..DM_OPA_BASE + crate::danmaku::OPACITIES.len() as u32).contains(&c) => crate::danmaku::set_num("dm_opacity", crate::danmaku::OPACITIES[(c - DM_OPA_BASE) as usize]),
        c if (DM_SIZE_BASE..DM_SIZE_BASE + crate::danmaku::SIZES.len() as u32).contains(&c) => crate::danmaku::set_num("dm_size", crate::danmaku::SIZES[(c - DM_SIZE_BASE) as usize]),
        c if (DM_SPEED_BASE..DM_SPEED_BASE + crate::danmaku::SPEEDS.len() as u32).contains(&c) => crate::danmaku::set_num("dm_speed", crate::danmaku::SPEEDS[(c - DM_SPEED_BASE) as usize]),
        c if (DM_AREA_BASE..DM_AREA_BASE + crate::danmaku::AREAS.len() as u32).contains(&c) => crate::danmaku::set_num("dm_area", crate::danmaku::AREAS[(c - DM_AREA_BASE) as usize]),
        ID_IC_LOGO => crate::idlecfg::choose_logo(),
        ID_IC_HIDE_LOGO => crate::idlecfg::toggle_hide_logo(),
        ID_IC_TITLE => crate::idlecfg::edit_title(),
        ID_IC_HIDE_TITLE => crate::idlecfg::toggle_hide_title(),
        ID_IC_HIDE_SUB => crate::idlecfg::toggle_hide_sub(),
        ID_IC_HIDE_HINT => crate::idlecfg::toggle_hide_hint(),
        c if (BG_BASE..BG_BASE + crate::idlecfg::BG_MAX as u32).contains(&c) => crate::idlecfg::use_background((c - BG_BASE) as usize),
        ID_IC_BG => crate::idlecfg::choose_background(),
        ID_IC_BG_CLEAR => crate::idlecfg::clear_background(),
        ID_IC_RESET => crate::idlecfg::reset(),
        ID_IC_EDIT => crate::prefs::open_named("pf.page.idle"),
        ID_IC_FILE => crate::idlecfg::edit_file(),
        ID_THEME_DARK | ID_THEME_LIGHT => {
            let want_dark = cmd == ID_THEME_DARK;
            let cur = theme::cur_id();
            if theme::cur().dark != want_dark {
                let id = theme::variant(&theme::family_of(&cur), want_dark).or_else(|| theme::sibling(&cur));
                if let Some(id) = id {
                    app::set_theme(&id);
                }
            }
        }
        c if (ACCENT_BASE..=ACCENT_BASE + theme::ACCENTS.len() as u32).contains(&c) => {
            let v = if c == ACCENT_BASE { "" } else { theme::ACCENTS[(c - ACCENT_BASE - 1) as usize] };
            crate::appcfg::set_ext("accent", v);
            app::set_theme(&theme::cur_id());
        }
        ID_ACCENT_CUSTOM => {
            if let Some(v) = crate::util::pick_color(hmain(), theme::cur().accent) {
                crate::appcfg::set_ext("accent", &v);
                app::set_theme(&theme::cur_id());
            }
        }
        ID_THEME_TOGGLE => {
            if let Some(id) = theme::sibling(&theme::cur_id()) {
                app::set_theme(&id);
            }
        }
        ID_SUB2_PREFS => crate::prefs::open_named("pf.page.sub2"),
        ID_BM_ADD => crate::extras::bookmark_add(),
        ID_BM_CLEAR => crate::extras::bookmark_clear(),
        ID_DISC => crate::extras::open_disc(),
        ID_FRAME_NEXT => m.cmd(&["frame-step"]),
        ID_FRAME_PREV => m.cmd(&["frame-back-step"]),
        ID_SUB2_OFF => crate::extras::set_secondary_sub(0),
        ID_TIMER_OFF => crate::extras::set_timer(0, 0),
        c if (BM_BASE..BM_BASE + BM_MAX as u32).contains(&c) => crate::extras::bookmark_go((c - BM_BASE) as usize),
        c if (ADEV_BASE..ADEV_BASE + ADEV_MAX as u32).contains(&c) => {
            if let Some((name, _, _)) = crate::extras::audio_devices().get((c - ADEV_BASE) as usize) {
                crate::extras::set_audio_device(name);
            }
        }
        c if (SUB2_BASE..SUB2_BASE + 100).contains(&c) => crate::extras::set_secondary_sub((c - SUB2_BASE) as i64),
        c if (AFTER_BASE..AFTER_BASE + crate::extras::ACTIONS.len() as u32).contains(&c) => crate::extras::set_after_action(c - AFTER_BASE),
        // 睡眠計時：時間到暫停播放（要關機等請搭配「播放完畢後」）
        c if (TIMER_BASE..TIMER_BASE + crate::extras::TIMER_MINUTES.len() as u32).contains(&c) => {
            let after = crate::extras::after_action();
            crate::extras::set_timer(crate::extras::TIMER_MINUTES[(c - TIMER_BASE) as usize], if after >= 2 { after } else { 1 });
        }
        ID_AFX_NORM => crate::audiofx::toggle_norm(),
        c if (SHP_BASE..SHI_BASE).contains(&c) => crate::shaders::apply_any((c - SHP_BASE) as usize),
        ID_SH_USER => crate::shaders::edit_user_presets(),
        c if (SHI_BASE..SHI_BASE + SHI_MAX as u32).contains(&c) => {
            if let Some(rel) = crate::shaders::all().get((c - SHI_BASE) as usize) {
                crate::shaders::toggle(rel);
            }
        }
        YTB_BASE => crate::sites::set_browser(""),
        c if (YTB_BASE + 1..YTB_BASE + 1 + crate::sites::BROWSERS.len() as u32).contains(&c) => {
            crate::sites::set_browser(crate::sites::BROWSERS[(c - YTB_BASE - 1) as usize].0);
        }
        ID_YT_IMPORT => crate::sites::import_cookies(),
        ID_YT_CLEAR => crate::sites::clear_import(),
        c if (SITE_BASE..SITE_BASE + crate::sites::SITES.len() as u32).contains(&c) => {
            let i = (c - SITE_BASE) as usize;
            if crate::sites::logged_in(crate::sites::SITES[i].key) {
                crate::sites::logout(i);
            } else {
                crate::sites::login(i);
            }
        }
        ID_BAR_FLOAT => {
            crate::appcfg::update(|c| c.bar_float = !c.bar_float);
            app::layout();
        }
        ID_PREF_EXT_SUB => crate::appcfg::update(|c| c.prefer_external_sub = !c.prefer_external_sub),
        ID_PREF_EXT_AUDIO => crate::appcfg::update(|c| c.prefer_external_audio = !c.prefer_external_audio),
        ID_CHAP_PREV => m.cmd_str("osd-msg add chapter -1"),
        ID_CHAP_NEXT => m.cmd_str("osd-msg add chapter 1"),
        c if (RECENT_BASE..RECENT_BASE + crate::recent::MAX as u32).contains(&c) => {
            if let Some((p, _)) = crate::recent::list().get((c - RECENT_BASE) as usize) {
                app::load_files(std::slice::from_ref(p));
            }
        }
        c if (CHAP_BASE..CHAP_BASE + 200).contains(&c) => m.cmd(&["set", "chapter", &(c - CHAP_BASE).to_string()]),
        ID_LAN_EDIT => crate::netui::lan_edit(),
        c if (LAN_BASE..LAN_BASE + 200).contains(&c) => {
            if let Some((_, p)) = crate::netui::lan_places().get((c - LAN_BASE) as usize) {
                crate::netui::lan_open(p);
            }
        }
        ID_PLAYPAUSE => play_pause(),
        ID_STOP => m.cmd(&["stop", "keep-playlist"]),
        ID_PREV => m.cmd_str("playlist-prev"),
        ID_NEXT => m.cmd_str("playlist-next"),
        ID_FWD => m.cmd_str("osd-msg-bar seek 5"),
        ID_BACK => m.cmd_str("osd-msg-bar seek -5"),
        ID_AB => m.cmd_str("osd-msg ab-loop"),
        ID_LOOP_FILE => m.cmd_str("osd-msg cycle-values loop-file inf no"),
        ID_LOOP_LIST => m.cmd_str("osd-msg cycle-values loop-playlist inf no"),
        ID_SHUFFLE => m.cmd_str("playlist-shuffle"),
        ID_PL_CLEAR => m.cmd_str("playlist-clear"),
        ID_MUTE => m.cmd_str("no-osd cycle mute"),
        ID_VOL_UP => m.cmd_str("no-osd add volume 5"),
        ID_VOL_DN => m.cmd_str("no-osd add volume -5"),
        ID_ADELAY_UP => m.cmd_str("osd-msg add audio-delay 0.1"),
        ID_ADELAY_DN => m.cmd_str("osd-msg add audio-delay -0.1"),
        ID_ADELAY_RST => m.cmd_str("osd-msg set audio-delay 0"),
        ID_SUB_VIS => m.cmd_str("osd-msg cycle sub-visibility"),
        ID_SDELAY_UP => m.cmd_str("osd-msg add sub-delay 0.1"),
        ID_SDELAY_DN => m.cmd_str("osd-msg add sub-delay -0.1"),
        ID_SDELAY_RST => m.cmd_str("osd-msg set sub-delay 0"),
        ID_SSCALE_UP => m.cmd_str("osd-msg add sub-scale 0.1"),
        ID_SSCALE_DN => m.cmd_str("osd-msg add sub-scale -0.1"),
        ID_SUB_OFF => m.cmd_str("osd-msg set sid no"),
        ID_DEINT => m.cmd_str("osd-msg cycle deinterlace"),
        ID_HWDEC => m.cmd_str("osd-msg cycle-values hwdec auto-safe no"),
        ID_SHOT => crate::media::shot(true),
        ID_SHOT_VIDEO => crate::media::shot(false),
        ID_FULL => m.cmd(&["cycle", "fullscreen"]),
        ID_ONTOP => m.cmd(&["cycle", "ontop"]),
        ID_SETTINGS => crate::prefs::open(),
        ID_SETTINGS_ADV => settings::open(),
        ID_CONF_DIR => shell_open(&crate::appcfg::mpv_config_dir().to_string_lossy(), None),
        ID_PICK_CONF => app::pick_config_folder(),
        ID_OWN_CONF => app::use_own_config(),
        ID_SHOW_BAR => app::toggle_bar(),
        ID_BUILTIN_THUMB => app::toggle_builtin_thumbs(),
        ID_EDIT_CONF => crate::textedit::open(&conf::mpv_conf_path(), crate::textedit::Kind::Mpv),
        ID_EDIT_INPUT => crate::textedit::open(&conf::input_conf_path(), crate::textedit::Kind::Input),
        ID_ABOUT => app::about(),
        ID_EXIT => app::request_close(),
        ID_PLAYLIST => playlist::toggle(),
        ID_THEME_DIR => shell_open(&theme::themes_dir().to_string_lossy(), None),
        ID_THEME_INSTALL => crate::themepack::install_dialog(),
        ID_THEME_EDIT => crate::prefs::open_theme_editor(),
        ID_THEME_LIB => crate::themelib::open(),
        ID_AI_COPY => {
            set_clipboard_text(crate::prefs::hwnd(), &crate::aictl::client_config());
            crate::util::msgbox(crate::prefs::hwnd(), &tr("ai.copied"), windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONINFORMATION);
        }
        ID_ICON_ADD_LNK => crate::appicon::add_shortcut_dialog(crate::prefs::hwnd()),
        ID_THEME_NEW => crate::themeedit::create_dialog(),
        ID_THEME_SCENE_ADD => crate::themeedit::add_scenes_dialog(),
        ID_FIG_ADD => crate::themeedit::add_figures_dialog(),
        ID_FIG_CLEAR => crate::themeedit::clear_figures(),
        ID_FIG_LINES => crate::themeedit::edit_lines(),
        ID_FIG_LIST_A => crate::themeedit::list_figure_dialog(0),
        ID_FIG_LIST_B => crate::themeedit::list_figure_dialog(1),
        ID_FIG_LIST_CLEAR => crate::themeedit::clear_list_figures(),
        ID_THEME_ICON => crate::themeedit::icon_dialog(),
        ID_THEME_ICON_CLEAR => crate::themeedit::clear_icon(),
        ID_THEME_ABOUT => crate::themeedit::about_dialog(hmain()),
        ID_THEME_PAIR => crate::themeedit::create_pair(),
        ID_THEME_EXPORT => crate::themepack::export_dialog(),
        ID_LANG_DIR => {
            let d = exe_dir().join("lang");
            let _ = std::fs::create_dir_all(&d);
            shell_open(&d.to_string_lossy(), None);
        }
        ID_ASSOC => assoc::open_dialog(),
        c if (LANG_BASE..LANG_BASE + 200).contains(&c) => {
            if let Some((code, _)) = lang::available().get((c - LANG_BASE) as usize) {
                app::set_language(code);
            }
        }
        c if (THEME_BASE..THEME_BASE + 200).contains(&c) => {
            if let Some(t) = theme::all().get((c - THEME_BASE) as usize) {
                app::set_theme(&t.id);
            }
        }
        c if (ID_ASPECT..ID_ASPECT + ASPECTS.len() as u32).contains(&c) => {
            m.cmd(&["set", "video-aspect-override", ASPECTS[(c - ID_ASPECT) as usize]]);
        }
        c if (SPEED_BASE..SPEED_BASE + SPEEDS.len() as u32).contains(&c) => {
            m.cmd_str(&format!("osd-msg set speed {}", SPEEDS[(c - SPEED_BASE) as usize]));
        }
        c if (AID_BASE..SID_BASE).contains(&c) => m.cmd(&["set", "aid", &(c - AID_BASE).to_string()]),
        c if (SID_BASE..VID_BASE).contains(&c) => m.cmd(&["set", "sid", &(c - SID_BASE).to_string()]),
        c if (VID_BASE..PL_BASE).contains(&c) => m.cmd(&["set", "vid", &(c - VID_BASE).to_string()]),
        c if (PL_BASE..PL_BASE + PL_MAX as u32).contains(&c) => {
            m.cmd(&["set", "playlist-pos", &(c - PL_BASE).to_string()]);
        }
        _ => {}
    }
}

/// 背景圖片：附的圖、使用者放在 backgrounds 資料夾的圖、自己選檔、移除
fn bg_menu() -> M {
    let m = M::new();
    let cur = crate::idlecfg::background();
    let list = crate::idlecfg::bg_list();
    let mut listed = false;
    for (i, (name, path)) in list.iter().enumerate() {
        let on = cur.as_deref().is_some_and(|c| c.replace('/', "\\").eq_ignore_ascii_case(&path.replace('/', "\\")));
        listed |= on;
        m.item(BG_BASE + i as u32, &name.replace('&', "&&"), on, true);
    }
    if !list.is_empty() {
        m.sep();
    }
    m.item(ID_IC_BG, &tr("ic.bg"), cur.is_some() && !listed, true);
    m.item(ID_IC_BG_CLEAR, &tr("ic.bg_clear"), false, cur.is_some());
    m
}

#[cfg(test)]
mod tests {
    #[test]
    fn menu_text_to_plain_label() {
        assert_eq!(super::plain_label("Screenshots && export"), "Screenshots & export");
        assert_eq!(super::plain_label("&Open file"), "Open file");
        assert_eq!(super::plain_label("截圖與匯出"), "截圖與匯出");
        assert_eq!(super::plain_label("A &&& B"), "A & B");
    }

    #[test]
    fn theme_maker_commands_do_not_fall_inside_an_option_list() {
        use super::*;
        // 選單裡「清單型」的項目是 基底＋第幾項。單獨的指令編號落在某個清單的範圍裡，
        // 按下去就會變成選那個清單的某一項（主題製作的按鈕曾經因此變成改彈幕透明度）
        let lists: [(u32, usize); 7] = [
            (DM_OPA_BASE, crate::danmaku::OPACITIES.len()),
            (DM_SIZE_BASE, crate::danmaku::SIZES.len()),
            (DM_SPEED_BASE, crate::danmaku::SPEEDS.len()),
            (DM_AREA_BASE, crate::danmaku::AREAS.len()),
            (ACCENT_BASE, crate::theme::ACCENTS.len()),
            (BG_BASE, 50),
            (MORE_BASE, 50),
        ];
        let ids = [
            ID_ICON_ADD_LNK,
            ID_THEME_LIB,
            ID_AI_COPY,
            ID_FIG_ADD,
            ID_THEME_INSTALL,
            ID_THEME_EXPORT,
            ID_THEME_NEW,
            ID_THEME_PAIR,
            ID_THEME_EDIT,
            ID_FIG_CLEAR,
            ID_FIG_LINES,
            ID_FIG_LIST_A,
            ID_FIG_LIST_B,
            ID_FIG_LIST_CLEAR,
            ID_THEME_SCENE_ADD,
            ID_THEME_ICON,
            ID_THEME_ICON_CLEAR,
            ID_THEME_ABOUT,
        ];
        for id in ids {
            for (base, n) in lists {
                assert!(!(base..base + n as u32).contains(&id), "{id} 落在 {base} 起的清單裡");
            }
        }
        // 彼此也不能重複
        let mut sorted = ids.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ids.len());
    }
}

#[cfg(test)]
mod lap_tests {
    use super::*;

    #[test]
    fn late_text_splits_the_wait_into_stages() {
        assert_eq!(late_text(900, 40, 60, false), "右鍵選單晚了 1000 ms 才出現：按下到開始準備 900、準備 40、顯示 60");
        assert!(late_text(0, 10, 400, true).ends_with("顯示 400；選單一開始被主視窗蓋住"));
    }

    #[test]
    fn lap_text_lists_the_slow_parts_and_the_rest() {
        let laps = [("音軌與字幕", 3u64), ("音訊裝置清單", 1200), ("佈景主題清單", 40)];
        assert_eq!(lap_text(1300, &laps), "音訊裝置清單 1200、佈景主題清單 40、其餘 57");
        assert_eq!(lap_text(1243, &laps), "音訊裝置清單 1200、佈景主題清單 40");
        assert_eq!(lap_text(0, &[]), "");
    }
}
