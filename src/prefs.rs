//! 偏好設定：左邊是分類（可以搜尋），右邊是一張張圓角卡片，每張放幾個相關的設定。
//! 分類底下不只一頁時，右邊上方有標籤可以切換。
//! 每個項目對應一個 mpv 選項（寫入 mpv.conf）或琥珀影音自己的設定（AmberPlayer.ini）；
//! 「待機畫面」那一頁改的是 idle.ini，改了立刻生效，按「取消」會還原。
//! 想調整其他 mpv 選項時，按「進階（所有 mpv 選項）…」開啟完整的設定視窗。

use crate::app::{self, hmain, mpv};
use crate::conf::{self, ConfFile};
use crate::gfx::{argb, mix, G};
use crate::lang::{self, tr};
use crate::skin;
use crate::util::*;
use crate::{appcfg, theme};
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerPrefs";
const PAGE_CLASS: &str = "AmberPlayerPrefsPage";
const IDC_PAGES: u32 = 700;
const IDC_ADVANCED: u32 = 701;
const IDC_DEFAULTS: u32 = 702;
const IDC_APPLY: u32 = 703;
const IDC_SEARCH: u32 = 704;
const IDC_PREVIEW: u32 = 705;
const IDC_SEARCH_CLEAR: u32 = 706;
/// 分類底下各頁的標籤：IDC_TAB_BASE＋第幾頁
const IDC_TAB_BASE: u32 = 720;
const IDC_TAB_END: u32 = 740;
const ROW_BASE: u32 = 1000;
const TBM_GETPOS: u32 = WM_USER;
/// 「待機畫面」頁的內容變了（多了一張自訂背景、恢復預設）：整頁重排
const WM_IDLE_REBUILD: u32 = WM_APP + 41;

#[derive(Clone, Copy)]
enum Kind {
    /// 開關：（開的值, 關的值）
    Check(&'static str, &'static str),
    /// 下拉：（值, 顯示文字或語言鍵）
    Choice(&'static [(&'static str, &'static str)]),
    /// 動態下拉（主題、語言、線上畫質）
    Dynamic(fn() -> Vec<(String, String)>),
    /// 滑桿：最小, 最大, 除數（1＝整數；100＝顯示百分比、存小數）, 單位
    Slider(i32, i32, i32, &'static str),
    Text,
    Folder,
    /// 圖片檔的路徑＋「瀏覽」按鈕（留空＝用內建的）
    Image,
    Font,
    Color,
    /// 顏色，另外有「預設」按鈕可以回到跟著主題
    ColorOpt,
    /// 背景圖片的縮圖格（待機畫面）
    Tiles,
    /// 按鈕：執行一個選單指令（檔案關聯、快捷鍵等原本在右鍵選單的功能）
    Action(u32),
}

#[derive(Clone, Copy)]
struct Item {
    /// mpv 選項名稱（多個用 | 分隔，取第一個存在的）；「app:xxx」為琥珀影音設定；「idle:xxx」為待機畫面（idle.ini）
    key: &'static str,
    /// 語言鍵：pf.<id> 為名稱、pf.<id>.d 為說明
    id: &'static str,
    kind: Kind,
}

const fn it(key: &'static str, id: &'static str, kind: Kind) -> Item {
    Item { key, id, kind }
}

/// 滑鼠按鍵的動作（值要和 input::MOUSE_ACTIONS 一致，測試會檢查）。四顆鍵都一樣：預設照按鍵設定檔
const MOUSE_ACTS: &[(&str, &str)] = &[
    ("conf", "mo.mb_conf"),
    ("none", "mo.mb_none"),
    ("pause", "key.pause"),
    ("fullscreen", "key.fullscreen"),
    ("mute", "key.mute"),
    ("prev", "key.prev"),
    ("next", "key.next"),
    ("seek_b5", "key.seek_b5"),
    ("seek_f5", "key.seek_f5"),
    ("chap_prev", "key.chap_prev"),
    ("chap_next", "key.chap_next"),
    ("shot", "key.shot"),
    ("playlist", "key.playlist"),
    ("ontop", "key.ontop"),
];

const AUTOLOAD: &[(&str, &str)] = &[("no", "pf.al.no"), ("exact", "pf.al.exact"), ("fuzzy", "pf.al.fuzzy"), ("all", "pf.al.all")];

/// 一頁最多放幾項（測試會檢查）：再多就該拆成兩頁。超過視窗高度時分頁會出現垂直捲軸（滾輪也能捲）
#[cfg(test)]
const MAX_ROWS: usize = 18;

// ── 版面（100% 時的像素；實際大小＝DPI × 介面大小） ──
// 版面有兩種，使用者可以在「外觀」頁切換：
// 新版＝左邊分類（可搜尋）＋右邊卡片；傳統＝原本的樣子（左邊一長串分頁、每項固定高度）。
// 兩種共用同一套設定項目和套用的程式，只有排版不同；C_ 開頭的是傳統版面的尺寸。
/// 偏好設定視窗的內容大小
const BASE_W: i32 = 996;
const BASE_H: i32 = 640;
const C_BASE_W: i32 = 840;
const C_BASE_H: i32 = 620;
/// 傳統版面：左邊分頁清單的高度、每個分頁名稱的高度（清單不能捲動，測試會檢查放不放得下）
const C_NAV_AREA: i32 = 548;
const C_NAV_H: i32 = 21;
/// 傳統版面：分頁容器的位置，每一項的高度、名稱那一行的高度、右邊控制項的位置和寬度
const C_PANEL_X: i32 = 184;
const C_PANEL_Y: i32 = 56;
const C_PANEL_W: i32 = 650;
const C_PANEL_H: i32 = 506;
const C_ROW_H: i32 = 62;
const C_NAME_H: i32 = 29;
const C_CTL_X: i32 = 306;
const C_CTL_W: i32 = 330;
const C_PREVIEW_H: i32 = 150;
/// 左邊側欄的寬度
const SIDE_W: i32 = 232;
/// 側欄的分類清單從哪裡開始、每個分類和每個小標題的高度
const NAV_Y: i32 = 52;
const NAV_ENTRY_H: i32 = 32;
const NAV_CAP_H: i32 = 30;
/// 右邊內容區的位置
const CONTENT_X: i32 = 252;
const CONTENT_W: i32 = 724;
/// 標題、說明下面：標籤（有的話）、預覽（待機畫面）、設定卡片從這裡開始往下排
const TOP_Y: i32 = 72;
const TAB_H: i32 = 28;
const PREVIEW_H: i32 = 176;
/// 設定卡片那一區的下緣；再下面是按鈕
const PANEL_BOTTOM: i32 = 584;
const BTN_Y: i32 = 596;
/// 卡片：內距、卡片之間的距離；每一項上下留的空白、最小高度；名稱那一行的高度
const CARD_PAD: i32 = 18;
const CARD_GAP: i32 = 12;
const ROW_PAD: i32 = 9;
const ROW_MIN: i32 = 52;
const NAME_H: i32 = 22;
/// 右邊控制項的寬度（下拉選單、按鈕會依文字長短在範圍內調整）、和左邊文字的間距
const CTL_W: i32 = 260;
const CTL_MIN: i32 = 170;
const CTL_MAX: i32 = 330;
const COL_GAP: i32 = 20;

const PAGES: &[(&str, &[Item])] = &[
    // 這裡的順序不影響畫面：哪一頁放在側欄的哪個分類、排第幾，看下面的 NAV
    (
        "pf.page.general",
        &[
            it("app:lang", "lang", Kind::Dynamic(langs)),
            it("app:single_instance", "single", Kind::Check("yes", "no")),
            it("app:ai_control", "ai_control", Kind::Check("yes", "no")),
            it("act:ai_copy", "ai_copy", Kind::Action(crate::menu::ID_AI_COPY)),
            it("act:assoc", "assoc", Kind::Action(crate::menu::ID_ASSOC)),
            it("app:app_update_check", "upd_check", Kind::Check("yes", "no")),
            it("app:ytdlp_auto", "ytdlp_auto", Kind::Check("yes", "no")),
            it("act:update", "update", Kind::Action(crate::menu::ID_UPDATE)),
            it("act:welcome", "welcome", Kind::Action(crate::menu::ID_WELCOME)),
        ],
    ),
    (
        "pf.page.play",
        &[
            it("save-position-on-quit", "resume", Kind::Check("yes", "no")),
            it("keep-open", "keep_open", Kind::Choice(&[("no", "pf.ko.no"), ("yes", "pf.ko.yes"), ("always", "pf.ko.always")])),
            it("loop-playlist", "loop_list", Kind::Check("inf", "no")),
            it("loop-file", "loop_file", Kind::Check("inf", "no")),
            it("hr-seek", "hr_seek", Kind::Choice(&[("default", "pf.hs.default"), ("yes", "pf.hs.yes"), ("no", "pf.hs.no")])),
            it("app:pause_min", "pause_min", Kind::Check("yes", "no")),
            it("app:disc_menu", "disc_menu", Kind::Check("yes", "no")),
            it("screenshot-format", "shot_fmt", Kind::Choice(&[("png", "PNG"), ("jpg", "JPG"), ("webp", "WebP"), ("jxl", "JPEG XL")])),
            it("screenshot-directory", "shot_dir", Kind::Folder),
        ],
    ),
    (
        "pf.page.video",
        &[
            it("vo", "vo", Kind::Choice(&[("gpu-next", "pf.vo.next"), ("gpu", "pf.vo.gpu")])),
            it("gpu-api", "gpu_api", Kind::Choice(&[("auto", "pf.auto"), ("d3d11", "Direct3D 11"), ("vulkan", "Vulkan"), ("opengl", "OpenGL")])),
            it(
                "scale",
                "scale",
                Kind::Choice(&[("bilinear", "pf.sc.bilinear"), ("spline36", "pf.sc.spline36"), ("ewa_lanczos", "pf.sc.lanczos"), ("ewa_lanczossharp", "pf.sc.sharp")]),
            ),
            it("deband", "deband", Kind::Check("yes", "no")),
            it("deinterlace", "deint", Kind::Choice(&[("no", "pf.off"), ("yes", "pf.on"), ("auto", "pf.auto")])),
            it("video-sync", "vsync", Kind::Choice(&[("audio", "pf.vs.audio"), ("display-resample", "pf.vs.display")])),
            it("interpolation", "interp", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.hdr",
        &[
            it("target-colorspace-hint", "hdr_out", Kind::Choice(&[("auto", "pf.hdr_out.auto"), ("yes", "pf.hdr_out.yes"), ("no", "pf.hdr_out.no")])),
            it(
                "target-peak",
                "target_peak",
                Kind::Choice(&[("auto", "pf.auto"), ("100", "100 nits"), ("150", "150 nits"), ("203", "203 nits"), ("250", "250 nits"), ("300", "300 nits"), ("400", "400 nits"), ("600", "600 nits"), ("1000", "1000 nits")]),
            ),
            it(
                "tone-mapping",
                "tonemap",
                Kind::Choice(&[("auto", "pf.auto"), ("bt.2390", "BT.2390"), ("spline", "Spline"), ("bt.2446a", "BT.2446a"), ("st2094-40", "ST 2094-40"), ("hable", "Hable"), ("mobius", "Mobius"), ("clip", "pf.tm.clip")]),
            ),
            it("hdr-compute-peak", "hdr_peak", Kind::Choice(&[("auto", "pf.auto"), ("yes", "pf.on"), ("no", "pf.off")])),
            it("sub-hdr-peak", "sub_peak", Kind::Choice(&[("auto", "pf.auto"), ("sdr", "pf.sub_peak.sdr"), ("100", "100 nits"), ("150", "150 nits"), ("300", "300 nits")])),
            it("image-subs-hdr-peak", "imgsub_peak", Kind::Choice(&[("100", "100 nits"), ("150", "150 nits"), ("203", "203 nits"), ("300", "300 nits"), ("400", "400 nits"), ("1000", "pf.imgsub_peak.def")])),
            it("app:hdr_tip", "hdr_tip", Kind::Check("yes", "no")),
            it("app:auto_hdr", "auto_hdr", Kind::Check("yes", "no")),
            it("app:refresh_follow", "refresh_follow", Kind::Choice(&[("off", "pf.off"), ("fs", "pf.rf.fs"), ("always", "pf.rf.always")])),
        ],
    ),
    (
        "pf.page.decode",
        &[
            it(
                "hwdec",
                "hwdec",
                Kind::Choice(&[
                    ("auto-safe", "pf.hw.auto"),
                    ("auto-copy-safe", "pf.hw.copy"),
                    ("no", "pf.hw.no"),
                    ("d3d11va", "D3D11VA"),
                    ("d3d11va-copy", "D3D11VA（copy）"),
                    ("nvdec", "NVIDIA NVDEC"),
                    ("nvdec-copy", "NVIDIA NVDEC（copy）"),
                    ("vulkan", "Vulkan"),
                    ("dxva2-copy", "DXVA2（copy）"),
                ]),
            ),
            it("hwdec-codecs", "hwcodecs", Kind::Choice(&[("h264,vc1,hevc,vp8,vp9,av1,prores,prores_raw,ffv1", "pf.hwc.default"), ("all", "pf.hwc.all"), ("h264,hevc", "H.264／HEVC")])),
            it("dec:h264", "dec_h264", Kind::Dynamic(crate::decfilt::dec_h264)),
            it("dec:hevc", "dec_hevc", Kind::Dynamic(crate::decfilt::dec_hevc)),
            it("dec:av1", "dec_av1", Kind::Dynamic(crate::decfilt::dec_av1)),
            it("dec:vp9", "dec_vp9", Kind::Dynamic(crate::decfilt::dec_vp9)),
            it("vd-lavc-threads", "threads", Kind::Choice(&[("0", "pf.auto"), ("1", "1"), ("2", "2"), ("4", "4"), ("8", "8"), ("16", "16")])),
            it("app:spdif_mode", "spdif", Kind::Dynamic(crate::passthru::choices)),
        ],
    ),
    (
        "pf.page.filter",
        &[
            it("flt:denoise", "flt_denoise", Kind::Check("yes", "no")),
            it("flt:sharpen", "flt_sharpen", Kind::Check("yes", "no")),
            it("flt:deblock", "flt_deblock", Kind::Check("yes", "no")),
            it("flt:bwdif", "flt_bwdif", Kind::Check("yes", "no")),
            it("flt:vf_custom", "flt_vf", Kind::Text),
            it("app:afx_voice", "afx_voice", Kind::Check("yes", "no")),
            it("app:afx_norm", "afx_norm", Kind::Check("yes", "no")),
            it("flt:af_custom", "flt_af", Kind::Text),
        ],
    ),
    (
        "pf.page.audio",
        &[
            it("volume", "volume", Kind::Slider(0, 130, 1, "%")),
            it("volume-max", "volume_max", Kind::Choice(&[("100", "100%"), ("130", "130%"), ("150", "150%"), ("200", "200%")])),
            it(
                "audio-channels",
                "channels",
                Kind::Choice(&[("auto-safe", "pf.auto"), ("stereo", "pf.ch.stereo"), ("5.1", "pf.ch.51"), ("7.1", "pf.ch.71")]),
            ),
            it("alang", "alang", Kind::Text),
            it("audio-file-auto", "audio_auto", Kind::Choice(AUTOLOAD)),
            it("app:prefer_external_audio", "ext_audio", Kind::Check("yes", "no")),
            it("audio-pitch-correction", "pitch", Kind::Check("yes", "no")),
            it("audio-exclusive", "exclusive", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.sub",
        &[
            it("sub-auto", "sub_auto", Kind::Choice(AUTOLOAD)),
            it("slang", "slang", Kind::Text),
            it("app:prefer_external_sub", "ext_sub", Kind::Check("yes", "no")),
            it(
                "sub-codepage",
                "codepage",
                Kind::Choice(&[("auto", "pf.cp.auto"), ("utf-8", "UTF-8"), ("cp950", "pf.cp.big5"), ("cp936", "pf.cp.gbk"), ("shift_jis", "pf.cp.sjis")]),
            ),
            it(
                "sub-ass-override",
                "ass_override",
                Kind::Choice(&[("no", "pf.ao.no"), ("yes", "pf.ao.yes"), ("scale", "pf.ao.scale"), ("force", "pf.ao.force"), ("strip", "pf.ao.strip")]),
            ),
            it("sub-pos", "sub_pos", Kind::Slider(0, 150, 1, "")),
            it("sub-scale", "sub_scale", Kind::Slider(50, 250, 100, "%")),
            it("sub-visibility", "sub_vis", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.sub2",
        &[
            it("app:sub2_auto", "sub2_auto", Kind::Check("yes", "no")),
            it("app:sub2_lang", "sub2_lang", Kind::Text),
            it("app:sub2_layout", "sub2_layout", Kind::Choice(&[("top", "pf.s2.top"), ("stack", "pf.s2.stack"), ("stack2", "pf.s2.stack2")])),
            it("secondary-sub-scale", "sub2_scale", Kind::Slider(50, 200, 100, "%")),
        ],
    ),
    (
        "pf.page.subfont",
        &[
            it("app:subdl_langs", "subdl_langs", Kind::Text),
            it("app:assrt_token", "assrt_token", Kind::Text),
            it("app:opensub_key", "opensub_key", Kind::Text),
            it("app:font_autoload", "font_autoload", Kind::Check("yes", "no")),
            it("app:lean_fonts", "lean_fonts", Kind::Check("yes", "no")),
            it("app:font_dirs", "font_dirs", Kind::Text),
        ],
    ),
    (
        "pf.page.substyle",
        &[
            it("sub-font", "sub_font", Kind::Font),
            // 和下面的滑桿是同一個選項（一個直接選、一個微調）；每一項的 key 不能重複，所以這裡寫成「選項|選項」
            it("sub-font-size|sub-font-size", "sub_size_pick", Kind::Dynamic(sub_size_choices)),
            it("sub-font-size", "sub_size", Kind::Slider(20, 100, 1, "")),
            it("sub-color", "sub_color", Kind::Color),
            it("sub-outline-color|sub-border-color", "sub_border_color", Kind::Color),
            it("sub-outline-size|sub-border-size", "sub_border", Kind::Slider(0, 10, 1, "")),
            it("sub-shadow-offset", "sub_shadow", Kind::Slider(0, 10, 1, "")),
            it("sub-bold", "sub_bold", Kind::Check("yes", "no")),
            it("sub-margin-y", "sub_margin", Kind::Slider(0, 150, 1, "")),
        ],
    ),
    (
        "pf.page.ai",
        &[
            it("app:wh_auto", "wh_auto", Kind::Check("yes", "no")),
            it("app:wh_lang", "wh_lang", Kind::Dynamic(wh_lang_choices)),
            it("app:wh_translate", "wh_translate", Kind::Check("yes", "no")),
            it("app:wh_tl", "wh_tl", Kind::Dynamic(wh_tl_choices)),
            it("app:wh_model", "wh_model", Kind::Dynamic(wh_model_choices)),
            it("app:wh_device", "wh_device", Kind::Dynamic(wh_device_choices)),
            it("app:ai_model", "ai_model", Kind::Dynamic(ai_model_choices)),
            it("app:ai_cpu", "ai_cpu", Kind::Check("yes", "no")),
            it("app:ai_prefetch", "ai_prefetch", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.dm",
        &[
            it("app:dm_auto", "dm_auto", Kind::Check("yes", "no")),
            it("app:dm_opacity", "dm_opacity", Kind::Dynamic(dm_opacity_choices)),
            it("app:dm_size", "dm_size", Kind::Dynamic(dm_size_choices)),
            it("app:dm_speed", "dm_speed", Kind::Dynamic(dm_speed_choices)),
            it("app:dm_area", "dm_area", Kind::Dynamic(dm_area_choices)),
            it("app:dm_smooth", "dm_smooth", Kind::Check("yes", "no")),
            it("app:dm_overlap", "dm_overlap", Kind::Check("yes", "no")),
            it("app:dm_hide_top", "dm_hide_top", Kind::Check("yes", "no")),
            it("app:dm_hide_bottom", "dm_hide_bottom", Kind::Check("yes", "no")),
            it("app:dm_hide_color", "dm_hide_color", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.window",
        &[
            it("border", "border", Kind::Check("yes", "no")),
            it("ontop", "ontop", Kind::Check("yes", "no")),
            it("auto-window-resize", "auto_resize", Kind::Check("yes", "no")),
            it("keepaspect-window", "keepaspect", Kind::Check("yes", "no")),
            it("autofit-larger", "autofit", Kind::Choice(&[("", "pf.af.default"), ("60%x60%", "60%"), ("70%x70%", "70%"), ("80%x80%", "80%"), ("90%x90%", "90%"), ("100%x100%", "100%")])),
            it("cursor-autohide", "cursor", Kind::Choice(&[("1000", "pf.cur.1"), ("3000", "pf.cur.3"), ("no", "pf.cur.no"), ("always", "pf.cur.always")])),
            it("app:show_bar", "show_bar", Kind::Check("yes", "no")),
            it("app:bar_float", "bar_float", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.ui",
        &[
            it("app:theme", "theme", Kind::Dynamic(themes)),
            it("app:accent", "accent", Kind::Dynamic(accents)),
            it("act:ui_font", "ui_font", Kind::Action(crate::menu::ID_UI_FONT)),
            it("app:ui_scale", "ui_scale", Kind::Choice(&[("90", "90%"), ("100", "100%"), ("110", "110%"), ("125", "125%"), ("150", "150%"), ("175", "175%")])),
            it("app:opacity", "opacity", Kind::Choice(&[("100", "100%"), ("90", "90%"), ("80", "80%"), ("70", "70%"), ("60", "60%"), ("50", "50%")])),
            it("app:prefs_layout", "prefs_layout", Kind::Choice(&[("modern", "pf.pl.modern"), ("classic", "pf.pl.classic")])),
            it("app:ctl_style", "ctl_style", Kind::Choice(&[("modern", "pf.cs.modern"), ("classic", "pf.cs.classic")])),
            it("app:use_uosc", "use_uosc", Kind::Check("yes", "no")),
            it("app:theme_icon", "theme_icon", Kind::Check("yes", "no")),
            it("app:theme_icon_acg", "theme_icon_acg", Kind::Check("yes", "no")),
            it("app:theme_icon_lnk", "theme_icon_lnk", Kind::Check("yes", "no")),
            it("act:theme_icon_add", "theme_icon_add", Kind::Action(crate::menu::ID_ICON_ADD_LNK)),
            it(
                "app:festival_logo",
                "festival_logo",
                Kind::Choice(&[
                    ("auto", "fest.auto"),
                    ("off", "fest.off"),
                    // 照一年裡的先後排
                    ("newyear", "fest.newyear"),
                    ("cny", "fest.cny"),
                    ("setsubun", "fest.setsubun"),
                    ("lantern", "fest.lantern"),
                    ("valentine", "fest.valentine"),
                    ("hinamatsuri", "fest.hinamatsuri"),
                    ("children", "fest.children"),
                    ("mothers", "fest.mothers"),
                    ("dragonboat", "fest.dragonboat"),
                    ("tanabata", "fest.tanabata"),
                    ("natsumatsuri", "fest.natsumatsuri"),
                    ("midautumn", "fest.midautumn"),
                    ("teachers", "fest.teachers"),
                    ("doubleninth", "fest.doubleninth"),
                    ("halloween", "fest.halloween"),
                    ("xmas", "fest.xmas"),
                ]),
            ),
            it(
                "app:festival_region",
                "festival_region",
                Kind::Choice(&[("auto", "fr.auto"), ("tw", "fr.tw"), ("cn", "fr.cn"), ("jp", "fr.jp"), ("uk", "fr.uk"), ("intl", "fr.intl")]),
            ),
            it("app:mascot", "mascot", Kind::Check("yes", "no")),
        ],
    ),
    // 主題製作：改的是目前的自訂主題（改了立刻生效）；目前是內建主題時，第一次改會先以它為底建立新主題
    (
        "pf.page.theme",
        &[
            it("act:thm_new", "thm_new", Kind::Action(crate::menu::ID_THEME_NEW)),
            it("thm:name", "thm_name", Kind::Text),
            it("thm:author", "thm_author", Kind::Text),
            it("thm:link", "thm_link", Kind::Text),
            it("thm:base", "thm_base", Kind::Dynamic(crate::themeedit::bases)),
            it("thm:accent", "thm_accent", Kind::ColorOpt),
            it("thm:bg_image", "thm_bg", Kind::Image),
            it("thm:glass", "thm_glass", Kind::Check("yes", "no")),
            it("thm:glass_alpha", "thm_glass_alpha", Kind::Slider(0, 100, 1, "%")),
            it("thm:bar", "thm_bar", Kind::Dynamic(crate::themeedit::bars)),
            it("thm:idle", "thm_idle", Kind::Dynamic(crate::themeedit::idles)),
            it("thm:float", "thm_float", Kind::Check("yes", "no")),
            it("thm:radius", "thm_radius", Kind::Slider(0, 40, 1, "")),
            it("act:thm_pair", "thm_pair", Kind::Action(crate::menu::ID_THEME_PAIR)),
            it("act:thm_export", "thm_export", Kind::Action(crate::menu::ID_THEME_EXPORT)),
            it("act:thm_lib", "thm_lib", Kind::Action(crate::menu::ID_THEME_LIB)),
        ],
    ),
    // 主題製作（人物）：場景、看板人物和台詞、空播放清單的人物、主題圖示
    (
        "pf.page.themefigure",
        &[
            it("act:thm_scene_add", "thm_scene_add", Kind::Action(crate::menu::ID_THEME_SCENE_ADD)),
            it("act:thm_fig_add", "thm_fig_add", Kind::Action(crate::menu::ID_FIG_ADD)),
            it("act:thm_fig_clear", "thm_fig_clear", Kind::Action(crate::menu::ID_FIG_CLEAR)),
            it("act:thm_fig_lines", "thm_fig_lines", Kind::Action(crate::menu::ID_FIG_LINES)),
            it("act:thm_fig_list_a", "thm_fig_list_a", Kind::Action(crate::menu::ID_FIG_LIST_A)),
            it("act:thm_fig_list_b", "thm_fig_list_b", Kind::Action(crate::menu::ID_FIG_LIST_B)),
            it("act:thm_fig_list_clear", "thm_fig_list_clear", Kind::Action(crate::menu::ID_FIG_LIST_CLEAR)),
            it("act:thm_icon", "thm_icon", Kind::Action(crate::menu::ID_THEME_ICON)),
            it("act:thm_icon_clear", "thm_icon_clear", Kind::Action(crate::menu::ID_THEME_ICON_CLEAR)),
        ],
    ),
    (
        "pf.page.themecolors",
        &[
            it("thm:bar_bg", "thm_c_bar_bg", Kind::ColorOpt),
            it("thm:bar_text", "thm_c_bar_text", Kind::ColorOpt),
            it("thm:bar_icon", "thm_c_bar_icon", Kind::ColorOpt),
            it("thm:track", "thm_c_track", Kind::ColorOpt),
            it("thm:hover", "thm_c_hover", Kind::ColorOpt),
            it("thm:press", "thm_c_press", Kind::ColorOpt),
            it("thm:panel_bg", "thm_c_panel_bg", Kind::ColorOpt),
            it("thm:panel_text", "thm_c_panel_text", Kind::ColorOpt),
            it("thm:panel_dim", "thm_c_panel_dim", Kind::ColorOpt),
            it("thm:panel_sel", "thm_c_panel_sel", Kind::ColorOpt),
            it("thm:panel_hover", "thm_c_panel_hover", Kind::ColorOpt),
            it("thm:idle_text", "thm_c_idle_text", Kind::ColorOpt),
            it("thm:idle_bg", "thm_c_idle_bg", Kind::ColorOpt),
            it("thm:idle_card", "thm_c_idle_card", Kind::ColorOpt),
            it("thm:idle_dim", "thm_c_idle_dim", Kind::ColorOpt),
            it("thm:outer", "thm_c_outer", Kind::ColorOpt),
        ],
    ),
    (
        "pf.page.idle",
        &[
            it("idle:logo_on", "ic_logo_on", Kind::Check("yes", "no")),
            it("idle:logo", "ic_logo", Kind::Image),
            it("idle:logo_scale", "ic_logo_scale", Kind::Slider(30, 300, 1, "%")),
            it("idle:title_on", "ic_title_on", Kind::Check("yes", "no")),
            it("idle:title", "ic_title", Kind::Text),
            it("idle:title_size", "ic_title_size", Kind::Slider(50, 300, 1, "%")),
            it("idle:title_color", "ic_title_color", Kind::ColorOpt),
            it("idle:subtitle_on", "ic_sub_on", Kind::Check("yes", "no")),
            it("idle:subtitle", "ic_sub", Kind::Text),
            it("idle:hint_on", "ic_hint_on", Kind::Check("yes", "no")),
            it("idle:hint", "ic_hint", Kind::Text),
            it("idle:text_color", "ic_text_color", Kind::ColorOpt),
            it("idle:recent", "ic_recent", Kind::Check("yes", "no")),
            it("idle:background_image", "ic_bg", Kind::Tiles),
            it("idle:background", "ic_bg_color", Kind::ColorOpt),
            it("idle:background_dim", "ic_bg_dim", Kind::Slider(0, 90, 1, "%")),
            it("act:idle_file", "ic_file", Kind::Action(crate::menu::ID_IC_FILE)),
        ],
    ),
    (
        "pf.page.osd",
        &[
            it("osd-font-size", "osd_size", Kind::Slider(20, 80, 1, "")),
            it("osd-bar", "osd_bar", Kind::Check("yes", "no")),
            it("osd-duration", "osd_dur", Kind::Choice(&[("1000", "pf.sec1"), ("2000", "pf.sec2"), ("3000", "pf.sec3")])),
            it("osd-font", "osd_font", Kind::Font),
            it("app:time_mode", "time_mode", Kind::Choice(&[("0", "tm.elapsed"), ("1", "tm.remaining"), ("2", "tm.countdown")])),
            it("app:builtin_thumbs", "thumbs", Kind::Check("yes", "no")),
            it("app:src_strip", "src_strip", Kind::Check("yes", "no")),
            it("app:fmt_badge", "fmt_badge", Kind::Choice(&[("off", "pf.off"), ("special", "pf.fb.special"), ("always", "pf.fb.always")])),
            it(
                "app:fmt_badge_style",
                "fmt_badge_style",
                Kind::Choice(&[
                    ("auto", "pf.bs.auto"),
                    ("pill", "pf.bs.pill"),
                    ("plate", "pf.bs.plate"),
                    ("sticker", "pf.bs.sticker"),
                    ("bubble", "pf.bs.bubble"),
                    ("chain", "pf.bs.chain"),
                    ("title", "pf.bs.title"),
                    ("classic", "pf.bs.classic"),
                ]),
            ),
        ],
    ),
    (
        "pf.page.control",
        &[
            it("app:wheel_mode", "wheel", Kind::Choice(&[("volume", "mo.wheel_volume"), ("seek", "mo.wheel_seek"), ("none", "mo.wheel_none")])),
            it("app:gestures", "gestures", Kind::Check("yes", "no")),
            it("app:hold_drag", "hold_drag", Kind::Check("yes", "no")),
            it("app:mouse_left", "mouse_left", Kind::Choice(MOUSE_ACTS)),
            it("app:mouse_mid", "mouse_mid", Kind::Choice(MOUSE_ACTS)),
            it("app:mouse_back", "mouse_back", Kind::Choice(MOUSE_ACTS)),
            it("app:mouse_fwd", "mouse_fwd", Kind::Choice(MOUSE_ACTS)),
            it("app:ime_bypass", "ime_bypass", Kind::Check("yes", "no")),
            it("app:hold_speed", "hold_speed", Kind::Check("yes", "no")),
            it("act:keys", "keys", Kind::Action(crate::menu::ID_KEYS)),
            it("act:edit_input", "edit_input", Kind::Action(crate::menu::ID_EDIT_INPUT)),
        ],
    ),
    (
        "pf.page.net",
        &[
            it("ytdl-format", "ytdl", Kind::Dynamic(qualities)),
            it("cache", "cache", Kind::Choice(&[("auto", "pf.auto"), ("yes", "pf.on"), ("no", "pf.off")])),
            it("demuxer-max-bytes", "cache_size", Kind::Choice(&[("150MiB", "150 MB"), ("500MiB", "500 MB"), ("1GiB", "1 GB"), ("2GiB", "2 GB")])),
            it("demuxer-readahead-secs", "readahead", Kind::Choice(&[("1", "pf.sec1"), ("10", "10 s"), ("30", "30 s"), ("60", "60 s")])),
            it("app:proxy", "proxy", Kind::Text),
            it("rtsp-transport", "rtsp_transport", Kind::Choice(&[("tcp", "TCP"), ("udp", "UDP"), ("http", "HTTP"), ("lavf", "pf.auto")])),
            it("app:live_lowlat", "live_lowlat", Kind::Check("yes", "no")),
        ],
    ),
    (
        "pf.page.dl",
        &[
            it("app:dl_parallel", "dl_parallel", Kind::Choice(&[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")])),
            it(
                "app:dl_name",
                "dl_name",
                Kind::Choice(&[("list", "dl.name_list"), ("list_idx", "dl.name_list_idx"), ("title", "dl.name_title"), ("title_id", "dl.name_title_id"), ("uploader", "dl.name_uploader"), ("uploader_date", "dl.name_uploader_date")]),
            ),
            it("app:dl_subs", "dl_subs", Kind::Check("yes", "no")),
            it("app:dl_sub_langs", "dl_sub_langs", Kind::Text),
            it("app:dl_sub_auto", "dl_sub_auto", Kind::Check("yes", "no")),
            it("app:dl_sub_embed", "dl_sub_embed", Kind::Check("yes", "no")),
            it("app:dl_sub_fmt", "dl_sub_fmt", Kind::Choice(&[("srt", "SRT"), ("ass", "ASS"), ("vtt", "VTT")])),
        ],
    ),
    (
        "pf.page.dl2",
        &[
            it("app:dl_embed_thumb", "dl_embed_thumb", Kind::Check("yes", "no")),
            it("app:dl_embed_meta", "dl_embed_meta", Kind::Check("yes", "no")),
            it("app:dl_sponsor", "dl_sponsor", Kind::Choice(&[("off", "dl.sp_off"), ("mark", "dl.sp_mark"), ("remove", "dl.sp_remove")])),
            it("app:dl_no_playlist", "dl_no_playlist", Kind::Check("yes", "no")),
            it("app:dl_archive", "dl_archive", Kind::Check("yes", "no")),
            it("app:dl_frag", "dl_frag", Kind::Choice(&[("1", "1"), ("2", "2"), ("4", "4"), ("8", "8")])),
            it("app:dl_rate", "dl_rate", Kind::Text),
            it("app:dl_extra", "dl_extra", Kind::Text),
        ],
    ),
    (
        "pf.page.conf",
        &[
            it("act:pick_conf", "pick_conf", Kind::Action(crate::menu::ID_PICK_CONF)),
            it("act:own_conf", "own_conf", Kind::Action(crate::menu::ID_OWN_CONF)),
            it("act:edit_conf", "edit_conf", Kind::Action(crate::menu::ID_EDIT_CONF)),
            it("act:conf_dir", "conf_dir", Kind::Action(crate::menu::ID_CONF_DIR)),
            it("act:cleanup", "cleanup", Kind::Action(crate::menu::ID_CLEANUP)),
            it("act:clean_conf", "clean_conf", Kind::Action(crate::menu::ID_CLEAN_CONF)),
            it("act:lang_dir", "lang_dir", Kind::Action(crate::menu::ID_LANG_DIR)),
            it("act:theme_dir", "theme_dir", Kind::Action(crate::menu::ID_THEME_DIR)),
        ],
    ),
];

/// 側欄的一個分類：底下一頁或多頁（多頁時右邊上方有標籤可以切換）
struct Entry {
    /// 名稱的語言鍵；頁首那行說明是 <key>.d
    key: &'static str,
    /// 圖示（Segoe Fluent Icons／Segoe MDL2 Assets 的字碼）
    icon: u16,
    pages: &'static [&'static str],
    /// 這個分類前面的小標題（空字串＝沒有）
    cap: &'static str,
}

const fn en(key: &'static str, icon: u16, pages: &'static [&'static str], cap: &'static str) -> Entry {
    Entry { key, icon, pages, cap }
}

const NAV: &[Entry] = &[
    en("pf.page.general", 0xE713, &["pf.page.general"], "pf.cap.general"),
    en("pf.page.play", 0xE768, &["pf.page.play"], ""),
    en("pf.page.control", 0xE765, &["pf.page.control"], ""),
    en("pf.nav.video", 0xE7F4, &["pf.page.video", "pf.page.filter", "pf.page.decode", "pf.page.hdr"], "pf.cap.av"),
    en("pf.page.audio", 0xE767, &["pf.page.audio"], ""),
    en("pf.nav.sub", 0xED1E, &["pf.page.sub", "pf.page.sub2", "pf.page.subfont", "pf.page.substyle"], ""),
    en("pf.nav.ai", 0xE99A, &["pf.page.ai", "pf.page.dm"], ""),
    en("pf.nav.look", 0xE771, &["pf.page.ui", "pf.page.window"], "pf.cap.look"),
    en("pf.nav.theme", 0xE790, &["pf.page.theme", "pf.page.themefigure", "pf.page.themecolors"], ""),
    en("pf.page.idle", 0xE80F, &["pf.page.idle"], ""),
    en("pf.page.osd", 0xE8BD, &["pf.page.osd"], ""),
    en("pf.page.net", 0xE774, &["pf.page.net"], "pf.cap.net"),
    en("pf.nav.dl", 0xE896, &["pf.page.dl", "pf.page.dl2"], ""),
    en("pf.page.conf", 0xE8B7, &["pf.page.conf"], ""),
];

/// 一頁裡的設定分成幾張卡片：新的一張從第幾項開始（相關的放同一張，比較好找）
fn breaks(page_key: &str) -> &'static [usize] {
    match page_key {
        "pf.page.general" => &[3, 6],
        "pf.page.theme" => &[1, 7, 13],
        "pf.page.themecolors" => &[6, 11, 15],
        "pf.page.themefigure" => &[1, 4, 7],
        "pf.page.play" => &[6, 7],
        "pf.page.video" => &[2, 5],
        "pf.page.hdr" => &[4, 6],
        "pf.page.decode" => &[2, 7],
        "pf.page.filter" => &[5],
        "pf.page.audio" => &[3, 6],
        "pf.page.sub" => &[4],
        "pf.page.subfont" => &[3],
        "pf.page.substyle" => &[3, 7],
        "pf.page.ai" => &[6],
        "pf.page.dm" => &[5, 7],
        "pf.page.window" => &[5, 6],
        "pf.page.ui" => &[5, 8],
        "pf.page.idle" => &[3, 7, 12, 13, 16],
        "pf.page.osd" => &[4, 6],
        "pf.page.control" => &[3, 7],
        "pf.page.net" => &[1, 4],
        "pf.page.dl" => &[2],
        "pf.page.dl2" => &[3, 5],
        "pf.page.conf" => &[4, 6],
        _ => &[],
    }
}

/// 名稱後面標上「實驗性」的設定（做了但沒有設備可以實測）
const EXPERIMENTAL: &[&str] = &["app:auto_hdr", "app:refresh_follow", "app:disc_menu"];

fn page_index(key: &str) -> usize {
    PAGES.iter().position(|(k, _)| *k == key).unwrap_or(0)
}

/// 這一頁屬於側欄的哪個分類
fn entry_of(page: usize) -> usize {
    let key = PAGES[page].0;
    NAV.iter().position(|e| e.pages.contains(&key)).unwrap_or(0)
}

// ── 搜尋：名稱或說明裡有這些字就算符合（不分大小寫） ──

fn item_matches(item: &Item, q: &str) -> bool {
    tr(&format!("pf.{}", item.id)).to_lowercase().contains(q) || tr(&format!("pf.{}.d", item.id)).to_lowercase().contains(q)
}

fn page_matches(key: &str, q: &str) -> bool {
    tr(key).to_lowercase().contains(q) || PAGES[page_index(key)].1.iter().any(|i| item_matches(i, q))
}

fn entry_matches(e: &Entry, q: &str) -> bool {
    q.is_empty() || tr(e.key).to_lowercase().contains(q) || e.pages.iter().any(|k| page_matches(k, q))
}

/// 這個分類要先開哪一頁：正在搜尋時開第一個有符合項目的那頁
fn first_page(entry: usize, q: &str) -> usize {
    let pages = NAV[entry].pages;
    let key = if q.is_empty() { pages[0] } else { pages.iter().copied().find(|k| page_matches(k, q)).unwrap_or(pages[0]) };
    page_index(key)
}

fn accents() -> Vec<(String, String)> {
    let mut v = vec![(String::new(), tr("menu.accent_theme"))];
    for (i, hx) in theme::ACCENTS.iter().enumerate() {
        v.push((hx.to_string(), format!("{}　#{hx}", tr(&format!("accent.{i}")))));
    }
    v
}

fn themes() -> Vec<(String, String)> {
    theme::all().into_iter().map(|t| (t.id, t.name)).collect()
}

fn langs() -> Vec<(String, String)> {
    lang::available()
}

fn qualities() -> Vec<(String, String)> {
    crate::netui::QUALITIES.iter().map(|(v, k)| (v.to_string(), tr(k))).collect()
}

/// 一列控制項
struct Row {
    item: Item,
    /// 實際使用的 mpv 選項名稱
    name: String,
    ctrl: HWND,
    value_label: HWND,
    /// 下拉選單的值（含不在清單中的目前值）
    values: Vec<String>,
    color: COLORREF,
    /// 可以回到預設的顏色（ColorOpt）：現在有沒有指定顏色
    has_color: bool,
    initial: String,
}

struct P {
    win: HWND,
    nav: HWND,
    search: HWND,
    /// 搜尋框右邊的 ×（有字才顯示）
    search_clear: HWND,
    title: HWND,
    sub: HWND,
    /// 待機畫面的預覽（只有那一頁有）
    preview: HWND,
    /// 目前分類底下各頁的標籤（只有一頁時是空的）
    tabs: Vec<HWND>,
    /// 目前這一頁（PAGES 的索引）和它所屬的分類（NAV 的索引；usize::MAX＝還沒建立）
    page: usize,
    entry: usize,
    /// 側欄清單上次選的那一列（按上下鍵時用來跳過小標題）
    nav_sel: isize,
    /// 搜尋的字（已轉小寫）
    query: String,
    descs: Vec<HWND>,
    /// 符合搜尋的項目名稱（用強調色顯示）
    hits: Vec<HWND>,
    rows: Vec<Row>,
    /// 目前分頁的容器
    panel: HWND,
    conf: ConfFile,
}

thread_local! {
    static ST: RefCell<Option<P>> = const { RefCell::new(None) };
}

/// 視窗用的字型。另外放（不放在 P 裡）：重畫時隨時要用，不受 P 正在被借用影響
#[derive(Clone, Copy)]
struct Fonts {
    font: HFONT,
    bold: HFONT,
    small: HFONT,
    /// 圖示字型（系統沒有就是空的，側欄不畫圖示）
    icon: HFONT,
}

/// 分頁容器底下要畫的東西（位置都是捲動前的座標）
#[derive(Default, Clone)]
struct Decor {
    cards: Vec<RECT>,
    /// 項目之間的分隔線：（左, 右, y）
    lines: Vec<(i32, i32, i32)>,
    /// 「實驗性」標籤
    tags: Vec<RECT>,
}

thread_local! {
    static FONTS: Cell<Fonts> = const { Cell::new(Fonts { font: null_mut(), bold: null_mut(), small: null_mut(), icon: null_mut() }) };
    static DECOR: RefCell<Decor> = RefCell::new(Decor::default());
    /// 側欄、卡片的筆刷：（側欄筆刷, 側欄顏色, 卡片筆刷, 卡片顏色）；主題換了就重做
    static BRUSH: Cell<(HBRUSH, COLORREF, HBRUSH, COLORREF)> = const { Cell::new((null_mut(), 0, null_mut(), 0)) };
}

static HWND_PREFS: AtomicIsize = AtomicIsize::new(0);
/// 這次開的視窗用的是不是傳統版面（開啟視窗時決定）
static CLASSIC: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn classic() -> bool {
    CLASSIC.load(Ordering::Relaxed)
}

/// 設定裡選的版面：modern（預設）或 classic
pub fn layout_mode() -> String {
    let v = appcfg::ext("prefs_layout", "modern");
    if v == "classic" {
        v
    } else {
        "modern".into()
    }
}

/// 視窗內容的大小（100% 時）
fn base_size() -> (i32, i32) {
    if classic() {
        (C_BASE_W, C_BASE_H)
    } else {
        (BASE_W, BASE_H)
    }
}

/// 設定項目底下那一塊的顏色：新版是卡片的顏色，傳統版面就是視窗背景
pub fn surface_color() -> COLORREF {
    if classic() {
        skin::pal().bg
    } else {
        skin::card_color()
    }
}

/// 版面的縮放比例（%）。「介面大小」調大時字會變大，欄位、列高、視窗也要跟著放大，
/// 不然文字會被切掉；但最多放大到螢幕工作區放得下為止，螢幕太小放不下時反過來縮小。開啟視窗時決定。
static ZOOM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(100);

fn zoom() -> i32 {
    ZOOM.load(Ordering::Relaxed)
}

/// 版面尺寸：DPI 縮放再乘上 zoom()
pub fn zs(v: i32, dpi: u32) -> i32 {
    sc(v * zoom() / 100, dpi)
}

/// 字型：實際大小＝px × zoom()。make_font 會自己乘上「介面大小」，
/// 先除回來，才不會在視窗放不下、zoom 和介面大小不一樣的時候字比欄位大
fn zfont(px: i32, dpi: u32, face: &str) -> HFONT {
    let scale = ui_font().1.max(70);
    make_font(if scale > 100 || zoom() < 100 { px * zoom() / scale } else { px }, dpi, face)
}

/// 依「介面大小」和螢幕工作區決定縮放比例；回傳工作區（用來把視窗擺在裡面）
unsafe fn pick_zoom(d: u32, style: u32) -> RECT {
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(hmain(), MONITOR_DEFAULTTONEAREST), &mut mi);
    let work = mi.rcWork;
    // 視窗外框不跟著縮放，先扣掉再算放得下幾 %
    let mut nc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    AdjustWindowRectExForDpi(&mut nc, style, 0, 0, d);
    let (ncw, nch) = (nc.right - nc.left, nc.bottom - nc.top);
    let (bw, bh) = base_size();
    let fit_w = (work.right - work.left - ncw) * 100 / sc(bw, d).max(1);
    let fit_h = (work.bottom - work.top - nch) * 100 / sc(bh, d).max(1);
    let z = ui_font().1.clamp(100, 200).min(fit_w).min(fit_h).max(70);
    ZOOM.store(z, Ordering::Relaxed);
    work
}

pub fn hwnd() -> HWND {
    HWND_PREFS.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut P) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
}

fn fonts() -> Fonts {
    FONTS.with(|f| f.get())
}

/// 側欄的底色：比視窗背景稍微亮（淺色主題稍微暗）一點
fn side_color() -> COLORREF {
    let p = skin::pal();
    if p.dark {
        mix(p.bg, p.text, 0.03)
    } else {
        mix(p.bg, 0x000000, 0.04)
    }
}

/// （側欄筆刷, 卡片筆刷）
fn brushes() -> (HBRUSH, HBRUSH) {
    let (sc_, cc) = (side_color(), skin::card_color());
    BRUSH.with(|c| {
        let (sb, s0, cb, c0) = c.get();
        if !sb.is_null() && s0 == sc_ && c0 == cc {
            return (sb, cb);
        }
        unsafe {
            if !sb.is_null() {
                DeleteObject(sb as _);
                DeleteObject(cb as _);
            }
            let n = (CreateSolidBrush(sc_), CreateSolidBrush(cc));
            c.set((n.0, sc_, n.1, cc));
            n
        }
    })
}

pub fn register(hinst: HINSTANCE) {
    let cls = w(CLASS);
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfnWndProc: Some(proc_),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: LoadIconW(hinst, 1 as _),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as usize as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: null_mut(),
        };
        RegisterClassExW(&wc);
        let pc = w(PAGE_CLASS);
        let wc2 = WNDCLASSEXW { lpfnWndProc: Some(page_proc), lpszClassName: pc.as_ptr(), hIcon: null_mut(), ..wc };
        RegisterClassExW(&wc2);
    }
    crate::idleui::register(hinst);
}

/// 分頁目前的捲動位置、最大位置
unsafe fn page_pos(h: HWND) -> (i32, i32) {
    if GetWindowLongW(h, GWL_STYLE) as u32 & WS_VSCROLL == 0 {
        return (0, 0);
    }
    let mut si: SCROLLINFO = std::mem::zeroed();
    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
    si.fMask = SIF_ALL;
    GetScrollInfo(h, SB_VERT, &mut si);
    (si.nPos, (si.nMax - si.nPage as i32 + 1).max(0))
}

unsafe fn page_scroll_to(h: HWND, pos: i32) {
    let (cur, max) = page_pos(h);
    let np = pos.clamp(0, max);
    if np == cur {
        return;
    }
    ScrollWindowEx(h, 0, cur - np, null(), null(), null_mut(), null_mut(), SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE);
    let mut si: SCROLLINFO = std::mem::zeroed();
    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
    si.fMask = SIF_POS;
    si.nPos = np;
    SetScrollInfo(h, SB_VERT, &si, 1);
    UpdateWindow(h);
}

/// 讓某個控制項所在的那一項（名稱＋說明）完整出現在分頁裡
unsafe fn ensure_visible(panel: HWND, ctrl: HWND) {
    if GetWindowLongW(panel, GWL_STYLE) as u32 & WS_VSCROLL == 0 {
        return;
    }
    let mut r: RECT = std::mem::zeroed();
    GetWindowRect(ctrl, &mut r);
    MapWindowPoints(null_mut(), panel, &mut r as *mut RECT as *mut POINT, 2);
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(panel, &mut rc);
    let d = dpi_of(panel);
    // 控制項在那一項的中間，上下各多留一點才看得到整項
    let (top, bottom) = (r.top - zs(28, d), r.bottom.min(r.top + zs(40, d)) + zs(28, d));
    let (pos, _) = page_pos(panel);
    if top < 0 {
        page_scroll_to(panel, pos + top);
    } else if bottom > rc.bottom {
        page_scroll_to(panel, pos + bottom - rc.bottom);
    }
}

/// 可捲動分頁裡的控制項
unsafe extern "system" fn row_sub(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _id: usize, _data: usize) -> LRESULT {
    match msg {
        // 下拉選單展開時滾輪照常選項目，其他時候都拿來捲動分頁
        WM_MOUSEWHEEL if SendMessageW(h, CB_GETDROPPEDSTATE, 0, 0) == 0 => return SendMessageW(GetParent(h), WM_MOUSEWHEEL, wp, lp),
        WM_SETFOCUS => ensure_visible(GetParent(h), h),
        _ => {}
    }
    windows_sys::Win32::UI::Shell::DefSubclassProc(h, msg, wp, lp)
}

/// 分頁的底：一張張圓角卡片、項目之間的分隔線、「實驗性」標籤
unsafe fn paint_panel(h: HWND, dc: HDC) {
    let pl = skin::pal();
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    FillRect(dc, &rc, skin::bg_brush());
    let d = dpi_of(h);
    let (pos, _) = page_pos(h);
    let Some(dec) = DECOR.with(|c| c.try_borrow().ok().map(|g| g.clone())) else { return };
    let card = skin::card_color();
    let Some(g) = G::new(dc) else { return };
    let edge = mix(card, pl.text, 0.14);
    for c in &dec.cards {
        let r = rect(c.left, c.top - pos, c.right - 1, c.bottom - pos - 1);
        if r.bottom < 0 || r.top > rc.bottom {
            continue;
        }
        g.round_rect(&r, zs(10, d), argb(card, 255));
        g.round_outline(&r, zs(10, d), argb(edge, 255), 1.0);
    }
    let lb = CreateSolidBrush(mix(card, pl.text, if pl.dark { 0.11 } else { 0.12 }));
    for (l, r, y) in &dec.lines {
        FillRect(dc, &rect(*l, y - pos, *r, y - pos + 1), lb);
    }
    DeleteObject(lb as _);
    if !dec.tags.is_empty() {
        // 琥珀色：深色主題用亮的，淺色主題用暗的
        let (tc, bc) = if pl.dark { (0x0079_C8F2, 0x002E_8AB8) } else { (0x0000_5A8A, 0x002E_96C9) };
        let of = SelectObject(dc, fonts().small as _);
        SetBkMode(dc, TRANSPARENT as _);
        SetTextColor(dc, tc);
        let t: Vec<u16> = tr("pf.tag_exp").encode_utf16().collect();
        for tg in &dec.tags {
            let mut r = rect(tg.left, tg.top - pos, tg.right, tg.bottom - pos);
            g.round_outline(&rect(r.left, r.top, r.right - 1, r.bottom - 1), (r.bottom - r.top) / 2, argb(bc, 255), 1.0);
            DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        }
        SelectObject(dc, of);
    }
}

/// 分頁容器：控制項的通知轉給偏好設定視窗處理
unsafe extern "system" fn page_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // 分頁自己的捲軸（lp＝0；滑桿的通知 lp 是滑桿的視窗，照舊轉給偏好設定視窗）
        WM_VSCROLL if lp == 0 => {
            let row = zs(56, dpi_of(h));
            let (pos, max) = page_pos(h);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            let to = match loword(wp) as i32 {
                SB_LINEUP => pos - row,
                SB_LINEDOWN => pos + row,
                SB_PAGEUP => pos - rc.bottom,
                SB_PAGEDOWN => pos + rc.bottom,
                SB_TOP => 0,
                SB_BOTTOM => max,
                SB_THUMBTRACK | SB_THUMBPOSITION => {
                    let mut si: SCROLLINFO = std::mem::zeroed();
                    si.cbSize = std::mem::size_of::<SCROLLINFO>() as u32;
                    si.fMask = SIF_TRACKPOS;
                    GetScrollInfo(h, SB_VERT, &mut si);
                    si.nTrackPos
                }
                _ => pos,
            };
            page_scroll_to(h, to);
            0
        }
        WM_MOUSEWHEEL if GetWindowLongW(h, GWL_STYLE) as u32 & WS_VSCROLL != 0 => {
            let delta = ((wp >> 16) & 0xffff) as u16 as i16 as i32;
            let (pos, _) = page_pos(h);
            page_scroll_to(h, pos - delta * zs(64, dpi_of(h)) / 120);
            0
        }
        WM_COMMAND | WM_HSCROLL | WM_VSCROLL | WM_DRAWITEM | WM_NOTIFY | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => SendMessageW(GetParent(h), msg, wp, lp),
        WM_ERASEBKGND => {
            paint_panel(h, wp as HDC);
            1
        }
        // 開關、下拉選單等自己畫的控制項會來要「底下是什麼顏色」
        WM_PRINTCLIENT => {
            paint_panel(h, wp as HDC);
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

pub fn close() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            DestroyWindow(h);
        }
    }
}

/// 取消：待機畫面那一頁改的還沒寫進檔案（只在記憶體裡），丟掉就回到原來的樣子
fn cancel() {
    crate::idlecfg::end_preview();
    close();
}

/// 程式要結束了：偏好設定還開著就當成按了取消
pub fn close_for_exit() {
    if !hwnd().is_null() {
        cancel();
    }
}

pub fn open() {
    open_page(0);
}

/// 開啟指定分頁（語言鍵，例如 pf.page.sub2）；已開啟時切到該頁
pub fn open_named(key: &str) {
    let Some(i) = PAGES.iter().position(|(k, _)| *k == key) else { return open() };
    if !hwnd().is_null() && with(|p| p.page) != Some(i) {
        apply_page();
        build_page(i);
        nav_fill();
    }
    open_page(i);
}

/// 「待機畫面」的設定從別的地方改了（右鍵選單）：預覽跟著重畫
pub fn idle_changed() {
    if hwnd().is_null() {
        return;
    }
    if let Some(pv) = with(|p| p.preview) {
        if !pv.is_null() {
            unsafe {
                InvalidateRect(pv, null(), 0);
            }
        }
    }
}

/// mpv.conf 被別的地方改了（內建的文字編輯器存檔）：重新讀進來，這一頁的值也跟著更新。
/// 不重讀的話，之後在這裡按「套用」會用舊的內容把剛存的修改蓋掉
pub fn conf_changed() {
    if hwnd().is_null() {
        return;
    }
    if let Some(page) = with(|p| {
        p.conf = ConfFile::load(conf::mpv_conf_path());
        p.page
    }) {
        build_page(page);
    }
}

/// 「待機畫面」那一頁要整頁重排（背景圖多了一張、恢復預設）。
/// 用 PostMessage：呼叫的人可能就是那一頁上的控制項，等它的訊息處理完再重建
pub fn idle_rebuild() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            PostMessageW(h, WM_IDLE_REBUILD, 0, 0);
        }
    }
}

/// 側欄清單的內容：平常列出全部分類和小標題；搜尋時只列有符合項目的分類
fn nav_fill() {
    let Some((nav, q, entry, d)) = with(|p| (p.nav, p.query.clone(), p.entry, dpi_of(p.win))) else { return };
    unsafe {
        SendMessageW(nav, WM_SETREDRAW, 0, 0);
        SendMessageW(nav, LB_RESETCONTENT, 0, 0);
        let mut sel = -1isize;
        let add = |text: &str, data: isize, h: i32| -> isize {
            let t = w(text);
            let i = SendMessageW(nav, LB_ADDSTRING, 0, t.as_ptr() as isize);
            SendMessageW(nav, LB_SETITEMDATA, i as usize, data);
            SendMessageW(nav, LB_SETITEMHEIGHT, i as usize, h as isize);
            i
        };
        if classic() {
            // 傳統版面：所有分頁排成一串（entry 就是分頁的索引）
            for (i, (k, _)) in PAGES.iter().enumerate() {
                let idx = add(&tr(k), i as isize, zs(C_NAV_H, d));
                if i == entry {
                    sel = idx;
                }
            }
        } else {
            for (i, e) in NAV.iter().enumerate() {
                if !entry_matches(e, &q) {
                    continue;
                }
                if q.is_empty() && !e.cap.is_empty() {
                    add(&tr(e.cap), NAV_CAPTION, zs(NAV_CAP_H, d));
                }
                let idx = add(&tr(e.key), i as isize, zs(NAV_ENTRY_H, d));
                if i == entry {
                    sel = idx;
                }
            }
            // 搜尋沒有任何符合的：說一聲，不要留一片空白
            if !q.is_empty() && SendMessageW(nav, LB_GETCOUNT, 0, 0) == 0 {
                add(&tr("pf.search_none"), NAV_CAPTION, zs(NAV_ENTRY_H, d));
            }
        }
        SendMessageW(nav, LB_SETCURSEL, sel as usize, 0);
        SendMessageW(nav, WM_SETREDRAW, 1, 0);
        InvalidateRect(nav, null(), 1);
        with(|p| p.nav_sel = sel);
    }
}

/// 側欄清單裡小標題那一列的資料值（分類是 NAV 的索引，0 以上）
const NAV_CAPTION: isize = -2;

/// 在側欄選了一列
fn nav_select() {
    let Some((nav, last, cur, q)) = with(|p| (p.nav, p.nav_sel, p.entry, p.query.clone())) else { return };
    unsafe {
        let mut sel = SendMessageW(nav, LB_GETCURSEL, 0, 0);
        if sel < 0 {
            return;
        }
        let count = SendMessageW(nav, LB_GETCOUNT, 0, 0);
        let data = |i: isize| SendMessageW(nav, LB_GETITEMDATA, i as usize, 0);
        if data(sel) < 0 {
            // 小標題不能選：往移動的方向跳到下一個分類；那邊沒有了就留在原來那一列
            let step = if sel >= last { 1 } else { -1 };
            let mut i = sel + step;
            while i >= 0 && i < count && data(i) < 0 {
                i += step;
            }
            sel = if i >= 0 && i < count { i } else { last };
            SendMessageW(nav, LB_SETCURSEL, sel as usize, 0);
            if sel < 0 {
                return;
            }
        }
        with(|p| p.nav_sel = sel);
        let e = data(sel);
        if e < 0 || e as usize == cur {
            return;
        }
        let page = if classic() {
            e as usize
        } else if (e as usize) < NAV.len() {
            first_page(e as usize, &q)
        } else {
            return;
        };
        if page >= PAGES.len() {
            return;
        }
        // 換頁前先保留這一頁的修改
        apply_page();
        build_page(page);
    }
}

/// 搜尋框裡有字時，右邊讓出位置顯示 ×；沒字時 × 收起來、搜尋框佔滿
fn search_layout() {
    let Some((win, search, clear)) = with(|p| (p.win, p.search, p.search_clear)) else { return };
    if search.is_null() || clear.is_null() {
        return;
    }
    unsafe {
        let d = dpi_of(win);
        let s = |v: i32| zs(v, d);
        let has = GetWindowTextLengthW(search) > 0;
        if has == (IsWindowVisible(clear) != 0) {
            return;
        }
        let full = SIDE_W - 24;
        MoveWindow(search, s(12), s(12), s(if has { full - 30 } else { full }), s(28), 1);
        MoveWindow(clear, s(12 + full - 28), s(12), s(28), s(28), 1);
        ShowWindow(clear, if has { SW_SHOW } else { SW_HIDE });
    }
}

/// 清掉搜尋的字，游標回到搜尋框
fn search_clear() {
    let Some(search) = with(|p| p.search) else { return };
    if search.is_null() {
        return;
    }
    unsafe {
        SetWindowTextW(search, w("").as_ptr());
        on_search();
        SetFocus(search);
    }
}

/// 搜尋框的字變了
fn on_search() {
    search_layout();
    let Some((search, entry, page)) = with(|p| (p.search, p.entry, p.page)) else { return };
    let q = get_text(search).trim().to_lowercase();
    let same = with(|p| {
        let same = p.query == q;
        p.query = q.clone();
        same
    })
    .unwrap_or(true);
    if same {
        return;
    }
    // 目前這一頁有符合的就留在這頁；沒有就換到第一個有符合項目的分類
    let target = if q.is_empty() || PAGES[page].1.iter().any(|i| item_matches(i, &q)) {
        page
    } else if entry < NAV.len() && entry_matches(&NAV[entry], &q) {
        first_page(entry, &q)
    } else {
        NAV.iter().position(|e| entry_matches(e, &q)).map_or(page, |e| first_page(e, &q))
    };
    apply_page();
    build_page(target);
    nav_fill();
}

fn open_page(page: usize) {
    let existing = hwnd();
    if !existing.is_null() {
        unsafe {
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
        }
        return;
    }
    unsafe {
        CLASSIC.store(layout_mode() == "classic", Ordering::Relaxed);
        let old = classic();
        let (bw, bh) = base_size();
        let d = dpi_of(hmain());
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let work = pick_zoom(d, style);
        let s = |v: i32| zs(v, d);
        let mut rc = RECT { left: 0, top: 0, right: s(bw), bottom: s(bh) };
        AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        // 縮放過的視窗直接擺在工作區正中間，不會有一部分跑到螢幕外
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let (wx, wy) = if zoom() != 100 { ((work.left + work.right - ww) / 2, ((work.top + work.bottom - wh) / 2).max(work.top)) } else { (CW_USEDEFAULT, CW_USEDEFAULT) };
        let cls = w(CLASS);
        let title = w(&tr("pf.title"));
        let win = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            wx,
            wy,
            ww,
            wh,
            hmain(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        if win.is_null() {
            return;
        }
        HWND_PREFS.store(win as isize, Ordering::Relaxed);
        let face = theme::font_face(&theme::cur());
        let font = zfont(14, d, face);
        let small = zfont(12, d, face);
        // 頁首的標題：大一點；新版再粗一點
        let big = zfont(if old { 20 } else { 21 }, d, face);
        let bold = if old {
            big
        } else {
            let mut lf: LOGFONTW = std::mem::zeroed();
            GetObjectW(big as _, std::mem::size_of::<LOGFONTW>() as i32, &mut lf as *mut _ as *mut _);
            lf.lfWeight = 600;
            let b = CreateFontIndirectW(&lf);
            DeleteObject(big as _);
            b
        };
        let icon_face = crate::bar::icon_font();
        let icon = if !old && font_exists(icon_face) { make_font(16 * zoom() / 100, d, icon_face) } else { null_mut() };
        FONTS.with(|f| f.set(Fonts { font, bold, small, icon }));
        // 建立的順序就是按 Tab 鍵移動的順序：搜尋 → 分類 →（標籤、設定，換頁時插在這裡）→ 下面的按鈕
        let mut search = null_mut();
        let mut search_clear = null_mut();
        if !old {
            search = create_ctrl(win, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, IDC_SEARCH, font);
            MoveWindow(search, s(12), s(12), s(SIDE_W - 24), s(28), 0);
            skin::set_cue(search, &tr("pf.search"));
            // 清除搜尋的 ×：有字才顯示（位置在 search_layout 排）
            search_clear = create_ctrl(win, "BUTTON", &tr("pf.search_clear"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_SEARCH_CLEAR, font);
            skin::set_kind(search_clear, skin::KIND_CLOSE);
            ShowWindow(search_clear, SW_HIDE);
        }
        let nav = create_ctrl(
            win,
            "LISTBOX",
            "",
            WS_TABSTOP | (LBS_NOTIFY as u32) | (LBS_NOINTEGRALHEIGHT as u32) | (LBS_OWNERDRAWVARIABLE as u32) | (LBS_HASSTRINGS as u32),
            0,
            IDC_PAGES,
            font,
        );
        let title = create_ctrl(win, "STATIC", "", 0x80, 0, 0, bold);
        let mut sub = null_mut();
        let btn = |text: &str, id: u32, x: i32, y: i32, wdt: i32, def: bool| -> HWND {
            let b = create_ctrl(win, "BUTTON", text, WS_TABSTOP | if def { BS_DEFPUSHBUTTON as u32 } else { BS_PUSHBUTTON as u32 }, 0, id, font);
            MoveWindow(b, s(x), s(y), s(wdt), s(32), 0);
            b
        };
        if old {
            MoveWindow(nav, s(12), s(12), s(160), s(C_NAV_AREA), 0);
            MoveWindow(title, s(196), s(14), s(620), s(34), 0);
            btn(&tr("pf.advanced"), IDC_ADVANCED, 12, 576, 210, false);
            btn(&tr("pf.defaults"), IDC_DEFAULTS, 232, 576, 130, false);
            btn(&tr("pf.ok"), 1, 528, 576, 96, true);
            btn(&tr("pf.cancel"), 2, 630, 576, 96, false);
            btn(&tr("pf.apply"), IDC_APPLY, 732, 576, 96, false);
        } else {
            MoveWindow(nav, s(8), s(NAV_Y), s(SIDE_W - 16), s(BASE_H - NAV_Y - 8), 0);
            MoveWindow(title, s(CONTENT_X), s(12), s(CONTENT_W), s(30), 0);
            sub = create_ctrl(win, "STATIC", "", 0x80 | 0x4000, 0, 0, small);
            MoveWindow(sub, s(CONTENT_X), s(44), s(CONTENT_W), s(20), 0);
            // 左邊兩個是不常用的：沒有底色的文字按鈕
            let adv = btn(&tr("pf.advanced"), IDC_ADVANCED, CONTENT_X, BTN_Y, 216, false);
            let def = btn(&tr("pf.defaults"), IDC_DEFAULTS, CONTENT_X + 222, BTN_Y, 136, false);
            skin::set_kind(adv, skin::KIND_GHOST);
            skin::set_kind(def, skin::KIND_GHOST);
            let right = CONTENT_X + CONTENT_W;
            let ok = btn(&tr("pf.ok"), 1, right - 96 * 3 - 16, BTN_Y, 96, true);
            skin::set_kind(ok, skin::KIND_PRIMARY);
            btn(&tr("pf.cancel"), 2, right - 96 * 2 - 8, BTN_Y, 96, false);
            btn(&tr("pf.apply"), IDC_APPLY, right - 96, BTN_Y, 96, false);
        }
        let conf = ConfFile::load(conf::mpv_conf_path());
        ST.with(|c| {
            *c.borrow_mut() = Some(P {
                win,
                nav,
                search,
                search_clear,
                title,
                sub,
                preview: null_mut(),
                tabs: Vec::new(),
                page,
                entry: usize::MAX,
                nav_sel: -1,
                query: String::new(),
                descs: Vec::new(),
                hits: Vec::new(),
                rows: Vec::new(),
                panel: null_mut(),
                conf,
            })
        });
        // 待機畫面的修改從現在起先放在記憶體，按「確定」「套用」才寫檔
        crate::idlecfg::begin_preview();
        build_page(page);
        nav_fill();
        skin::apply(win);
        skin::show_ready(win);
    }
}

/// mpv 選項名稱（處理新舊名稱：例如 sub-outline-color／sub-border-color）
fn resolve(key: &str) -> String {
    let mut parts = key.split('|');
    let first = parts.next().unwrap_or(key).to_string();
    if !key.contains('|') {
        return first;
    }
    std::iter::once(first.clone())
        .chain(parts.map(|s| s.to_string()))
        .find(|n| mpv().get_node(&format!("option-info/{n}/name")).is_some())
        .unwrap_or(first)
}

fn app_value(key: &str) -> String {
    let c = appcfg::get();
    let yn = |b: bool| if b { "yes" } else { "no" }.to_string();
    if key.starts_with("dl_") {
        return appcfg::ext(key, crate::dl::default_of(key));
    }
    match key {
        "single_instance" => yn(c.single_instance),
        "ai_control" => yn(crate::aictl::enabled()),
        "show_bar" => yn(c.show_bar),
        "bar_float" => yn(c.bar_float),
        "proxy" => c.proxy.clone(),
        "builtin_thumbs" => yn(c.builtin_thumbs),
        "prefer_external_sub" => yn(c.prefer_external_sub),
        "prefer_external_audio" => yn(c.prefer_external_audio),
        "afx_voice" => yn(crate::audiofx::voice_on()),
        "sub2_auto" => yn(c.sub2_auto),
        "font_autoload" => yn(c.font_autoload),
        "lean_fonts" => yn(crate::leanfonts::enabled()),
        "font_dirs" => c.font_dirs.clone(),
        "sub2_lang" => c.sub2_lang.clone(),
        "sub2_layout" => c.sub2_layout.clone(),
        "subdl_langs" => c.subdl_langs.clone(),
        "assrt_token" => c.assrt_token.clone(),
        "opensub_key" => c.opensub_key.clone(),
        "afx_norm" => yn(crate::audiofx::norm_on()),
        "theme" => theme::cur_id(),
        "lang" => lang::code(),
        "accent" => appcfg::ext("accent", "").to_uppercase(),
        "ui_scale" => crate::util::ui_font().1.to_string(),
        "opacity" => crate::more::opacity().to_string(),
        "use_uosc" => yn(appcfg::ext_on("use_uosc", false)),
        "theme_icon" => yn(crate::appicon::enabled()),
        "theme_icon_lnk" => yn(crate::appicon::shortcuts_on()),
        "theme_icon_acg" => yn(crate::appicon::acg_on()),
        "prefs_layout" => layout_mode(),
        "ctl_style" => skin::style_mode(),
        "wheel_mode" => crate::more::wheel_mode(),
        "gestures" => yn(crate::input::gestures_on()),
        "hold_drag" => yn(crate::input::hold_drag_on()),
        "mouse_left" | "mouse_mid" | "mouse_back" | "mouse_fwd" => crate::input::mouse_action(&key["mouse_".len()..]).to_string(),
        "ime_bypass" => yn(crate::input::ime_bypass_on()),
        "hold_speed" => yn(crate::input::hold_on()),
        "pause_min" => yn(crate::feats::pause_minimize_on()),
        "festival_logo" => crate::festival::mode(),
        "festival_region" => crate::festival::region_mode(),
        "time_mode" => crate::bar::time_mode().to_string(),
        "app_update_check" => yn(appcfg::ext_on("app_update_check", true)),
        "ytdlp_auto" => yn(crate::update::ytdlp_auto_on()),
        "live_lowlat" => yn(crate::live::lowlat_on()),
        "wh_auto" => yn(crate::aisub::auto_on()),
        "wh_lang" => crate::aisub::lang(),
        "wh_translate" => yn(crate::aisub::translate_on()),
        "wh_tl" => crate::aisub::tl_lang(),
        "wh_model" => crate::aisub::model().key.to_string(),
        "wh_device" => crate::aisub::device(),
        "ai_model" => crate::vocal::model().key.to_string(),
        "ai_cpu" => yn(crate::vocal::cpu_only()),
        "spdif_mode" => crate::passthru::mode(),
        "refresh_follow" => crate::display::follow_mode(),
        "auto_hdr" => yn(crate::display::auto_hdr()),
        "hdr_tip" => yn(crate::badge::hdr_tip_on()),
        "mascot" => yn(crate::mascot::on()),
        "fmt_badge" => crate::badge::mode(),
        "fmt_badge_style" => crate::badgestyle::style(),
        "src_strip" => yn(crate::srcinfo::enabled()),
        "disc_menu" => yn(crate::disc::boot_menu()),
        "ai_prefetch" => yn(crate::vocal::prefetch_on()),
        "dm_opacity" => crate::danmaku::opacity().to_string(),
        "dm_size" => crate::danmaku::size().to_string(),
        "dm_speed" => crate::danmaku::speed().to_string(),
        "dm_area" => crate::danmaku::area().to_string(),
        k if DM_FLAGS.iter().any(|(n, _)| *n == k) => {
            let def = DM_FLAGS.iter().find(|(n, _)| *n == k).map(|(_, d)| *d).unwrap_or(false);
            yn(appcfg::ext_on(k, def))
        }
        _ => String::new(),
    }
}

/// 目前值：mpv.conf 有寫就用它，否則問 mpv
fn current(p: &P, name: &str) -> String {
    if let Some(v) = crate::decfilt::value(name, &p.conf) {
        return v;
    }
    if let Some(k) = name.strip_prefix("app:") {
        return app_value(k);
    }
    if let Some(k) = name.strip_prefix("idle:") {
        return crate::idleui::value(k);
    }
    if let Some(k) = name.strip_prefix("thm:") {
        return crate::themeedit::value(k);
    }
    if name.starts_with("act:") {
        return String::new();
    }
    if let Some(v) = p.conf.map().get(name) {
        return v.clone();
    }
    mpv().get_str(&format!("options/{name}")).unwrap_or_default()
}

fn parse_color(s: &str) -> COLORREF {
    let h = s.trim().trim_start_matches('#');
    let h = if h.len() == 8 { &h[2..] } else { h };
    theme::hex(h).unwrap_or(0xFFFFFF)
}

fn color_str(c: COLORREF) -> String {
    format!("#{:02X}{:02X}{:02X}", c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff)
}

fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    if a.eq_ignore_ascii_case(b) {
        return true;
    }
    matches!((a.parse::<f64>(), b.parse::<f64>()), (Ok(x), Ok(y)) if (x - y).abs() < 1e-6)
}

unsafe fn measure_w(dc: HDC, font: HFONT, t: &str) -> i32 {
    let u: Vec<u16> = t.encode_utf16().collect();
    let of = SelectObject(dc, font as _);
    let mut sz = SIZE { cx: 0, cy: 0 };
    if !u.is_empty() {
        GetTextExtentPoint32W(dc, u.as_ptr(), u.len() as i32, &mut sz);
    }
    SelectObject(dc, of);
    sz.cx
}

/// 寬 width 時這段文字（自動換行）要多高
unsafe fn measure_h(dc: HDC, font: HFONT, t: &str, width: i32) -> i32 {
    let u: Vec<u16> = t.encode_utf16().collect();
    if u.is_empty() {
        return 0;
    }
    let of = SelectObject(dc, font as _);
    let mut r = rect(0, 0, width.max(1), 0);
    DrawTextW(dc, u.as_ptr(), u.len() as i32, &mut r, DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EXPANDTABS);
    SelectObject(dc, of);
    r.bottom
}

/// 一項設定排在哪裡
struct Geo {
    /// 這一項的上緣、高度（捲動前的座標）
    top: i32,
    h: i32,
    /// 左邊文字欄的寬度、說明的高度
    lw: i32,
    dh: i32,
}

/// 標題、說明、分類底下各頁的標籤、待機畫面的預覽；回傳設定卡片那一區的上緣（100% 時的像素）
unsafe fn build_head(win: HWND, page: usize, entry: usize, entry_changed: bool) -> i32 {
    let d = dpi_of(win);
    let s = |v: i32| zs(v, d);
    let f = fonts();
    let Some((title, sub, nav, old_tabs, old_preview)) = with(|p| (p.title, p.sub, p.nav, if entry_changed { std::mem::take(&mut p.tabs) } else { Vec::new() }, p.preview)) else { return TOP_Y };
    if classic() {
        // 傳統版面：標題就是分頁名稱；沒有標籤
        set_text(title, &tr(PAGES[page].0));
        let mut top = C_PANEL_Y;
        if PAGES[page].0 == "pf.page.idle" {
            let pv = if old_preview.is_null() {
                let h = create_ctrl(win, "STATIC", "", 0x0D, 0, IDC_PREVIEW, f.font);
                with(|p| p.preview = h);
                h
            } else {
                old_preview
            };
            MoveWindow(pv, s(196), s(top), s(624), s(C_PREVIEW_H), 1);
            top += C_PREVIEW_H + 8;
        } else if !old_preview.is_null() {
            with(|p| p.preview = null_mut());
            DestroyWindow(old_preview);
        }
        return top;
    }
    let e = &NAV[entry];
    let mut top = TOP_Y;
    if entry_changed {
        set_text(title, &tr(e.key));
        set_text(sub, &tr(&format!("{}.d", e.key)));
        for t in old_tabs {
            DestroyWindow(t);
        }
        let mut tabs = Vec::new();
        if e.pages.len() > 1 {
            let dc = GetDC(win);
            let names: Vec<String> = e.pages.iter().map(|k| tr(k)).collect();
            let mut widths: Vec<i32> = names.iter().map(|n| measure_w(dc, f.font, n) + s(28)).collect();
            ReleaseDC(win, dc);
            // 標籤太多放不下時一起縮窄（文字會用…結尾）
            let gap = s(6);
            let total: i32 = widths.iter().sum::<i32>() + gap * (widths.len() as i32 - 1);
            if total > s(CONTENT_W) {
                let avail = s(CONTENT_W) - gap * (widths.len() as i32 - 1);
                let sum: i32 = widths.iter().sum();
                for wd in widths.iter_mut() {
                    *wd = *wd * avail / sum.max(1);
                }
            }
            let mut x = s(CONTENT_X);
            let mut after = nav;
            for (i, n) in names.iter().enumerate() {
                let b = create_ctrl(win, "BUTTON", n, WS_TABSTOP | BS_PUSHBUTTON as u32, 0, IDC_TAB_BASE + i as u32, f.font);
                MoveWindow(b, x, s(TOP_Y), widths[i], s(TAB_H), 0);
                skin::set_kind(b, skin::KIND_TAB);
                skin::apply_control(b);
                // Tab 鍵的順序：排在分類清單（或前一個標籤）後面
                SetWindowPos(b, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                after = b;
                x += widths[i] + gap;
                tabs.push(b);
            }
        }
        with(|p| p.tabs = tabs);
    }
    let (tabs, query) = with(|p| (p.tabs.clone(), p.query.clone())).unwrap_or_default();
    for (i, t) in tabs.iter().enumerate() {
        let key = e.pages.get(i).copied();
        // 搜尋中：另一個標籤裡也有符合的項目時，用強調色標出來，不會以為只有眼前這幾個
        let kind = if key == Some(PAGES[page].0) {
            skin::KIND_TAB_ON
        } else if !query.is_empty() && key.is_some_and(|k| page_matches(k, &query)) {
            skin::KIND_TAB_HIT
        } else {
            skin::KIND_TAB
        };
        skin::set_kind(*t, kind);
    }
    if !tabs.is_empty() {
        top += TAB_H + 8;
    }
    // 待機畫面：預覽固定在上面，不跟著設定一起捲動
    let want_preview = PAGES[page].0 == "pf.page.idle";
    if want_preview {
        let pv = if old_preview.is_null() {
            let h = create_ctrl(win, "STATIC", "", 0x0D, 0, IDC_PREVIEW, f.font);
            with(|p| p.preview = h);
            h
        } else {
            old_preview
        };
        MoveWindow(pv, s(CONTENT_X), s(top), s(CONTENT_W), s(PREVIEW_H), 1);
        // 預覽是固定的、下面的設定會捲動：中間多留一段，並畫一條分隔線（paint 時畫），捲到一半的卡片才不會像被切掉
        top += PREVIEW_H + CARD_GAP + 6;
    } else if !old_preview.is_null() {
        with(|p| p.preview = null_mut());
        DestroyWindow(old_preview);
    }
    top
}

fn build_page(page: usize) {
    // 借用狀態時不能呼叫會同步重畫的 API（WM_CTLCOLORSTATIC 會再進來借用），先把要用的東西取出
    let old = classic();
    // 傳統版面沒有分類：直接用分頁的索引
    let entry = if old { page } else { entry_of(page) };
    let Some((win, old_panel, old_entry, query)) = with(|p| {
        p.descs.clear();
        p.hits.clear();
        p.rows.clear();
        let old = p.entry;
        p.page = page;
        p.entry = entry;
        (p.win, p.panel, old, p.query.clone())
    }) else {
        return;
    };
    let f = fonts();
    let d = dpi_of(win);
    let s = |v: i32| zs(v, d);
    let page_key = PAGES[page].0;
    let items = PAGES[page].1;
    let top = unsafe { build_head(win, page, entry, old_entry != entry) };
    let (ox, oy, pw, ph) = if old { (s(C_PANEL_X), s(top), s(C_PANEL_W), s(C_PANEL_Y + C_PANEL_H - top)) } else { (s(CONTENT_X), s(top), s(CONTENT_W), s(PANEL_BOTTOM - top)) };
    let is_idle = page_key == "pf.page.idle";
    if is_idle {
        crate::idleui::reload();
    }

    // ── 先算好每一項的文字和控制項要多寬 ──
    let names: Vec<String> = items.iter().map(|i| tr(&format!("pf.{}", i.id))).collect();
    let descs: Vec<String> = items.iter().map(|i| tr(&format!("pf.{}.d", i.id))).collect();
    let lists: Vec<Vec<(String, String)>> = items
        .iter()
        .map(|i| match i.kind {
            Kind::Choice(l) => l.iter().map(|(v, k)| (v.to_string(), tr(k))).collect(),
            Kind::Dynamic(f) => f(),
            _ => Vec::new(),
        })
        .collect();
    let initials: Vec<(String, String)> = items
        .iter()
        .map(|item| {
            let name = if item.key.contains(':') { item.key.to_string() } else { resolve(item.key) };
            let initial = ST.with(|c| c.borrow().as_ref().map(|p| current(p, &name)).unwrap_or_default());
            (name, initial)
        })
        .collect();
    let dc = unsafe { GetDC(win) };
    let cws: Vec<i32> = items
        .iter()
        .enumerate()
        .map(|(i, item)| unsafe {
            match item.kind {
                // 傳統版面：控制項都一樣寬（實際寬度在排版時再扣掉捲軸）
                _ if old => s(C_CTL_W),
                Kind::Check(..) => s(46),
                // 下拉選單：放得下最長的那個選項
                Kind::Choice(_) | Kind::Dynamic(_) => {
                    let mut m = lists[i].iter().map(|(_, t)| measure_w(dc, f.font, t)).max().unwrap_or(0);
                    if !lists[i].iter().any(|(v, _)| same(v, &initials[i].1)) {
                        m = m.max(measure_w(dc, f.font, &format!("{}：{}", tr("pf.custom"), initials[i].1)));
                    }
                    (m + s(44)).clamp(s(CTL_MIN), s(CTL_MAX))
                }
                Kind::Action(_) => (measure_w(dc, f.font, &tr(&format!("pf.{}.b", item.id))) + s(36)).clamp(s(CTL_MIN), s(CTL_MAX)),
                Kind::Color => s(150),
                Kind::ColorOpt => s(150 + 8 + 68),
                Kind::Tiles => 0,
                _ => s(CTL_W),
            }
        })
        .collect();
    let tag_w = unsafe { measure_w(dc, f.small, &tr("pf.tag_exp")) } + s(16);
    let name_ws: Vec<i32> = names.iter().map(|n| unsafe { measure_w(dc, f.font, n) }).collect();
    let pad = if old { s(12) } else { s(CARD_PAD) };
    let brk: &[usize] = if old { &[] } else { breaks(page_key) };
    // 排版：sb＝右邊讓給捲軸的寬度。回傳每一項的位置、每張卡片的上下緣、整頁的高度
    let plan = |sb: i32| -> (Vec<Geo>, Vec<(i32, i32)>, i32) {
        let inner = pw - sb - pad * 2;
        let mut geos = Vec::new();
        let mut cards = Vec::new();
        if old {
            // 傳統版面：每一項固定高度，說明佔整列寬、兩行高；背景圖片的縮圖格排在說明下面
            let mut y = s(4);
            for item in items.iter() {
                let h = if matches!(item.kind, Kind::Tiles) { s(C_ROW_H) + crate::idleui::height(inner, d) + s(10) } else { s(C_ROW_H) };
                geos.push(Geo { top: y, h, lw: inner, dh: s(C_ROW_H - C_NAME_H) });
                y += h;
            }
            return (geos, cards, y + s(2));
        }
        let mut y = 0;
        let mut card_top = 0;
        for (i, item) in items.iter().enumerate() {
            if i > 0 && brk.contains(&i) {
                cards.push((card_top, y));
                y += s(CARD_GAP);
                card_top = y;
            }
            let full = matches!(item.kind, Kind::Tiles);
            let lw = if full { inner } else { inner - cws[i] - s(COL_GAP) };
            let dh = unsafe { measure_h(dc, f.small, &descs[i], lw) };
            let text_h = s(NAME_H) + dh;
            let h = if full {
                s(ROW_PAD) * 2 + text_h + s(8) + crate::idleui::height(inner, d)
            } else {
                (text_h.max(s(30)) + s(ROW_PAD) * 2).max(s(ROW_MIN))
            };
            geos.push(Geo { top: y, h, lw, dh });
            y += h;
        }
        cards.push((card_top, y));
        (geos, cards, y)
    };
    let (mut geos, mut cards, mut total) = plan(0);
    let scroll = total > ph;
    // 有捲軸時右邊讓出捲軸的寬度
    let sb = if scroll { (unsafe { GetSystemMetrics(SM_CXVSCROLL) }) + s(8) } else { 0 };
    if scroll {
        (geos, cards, total) = plan(sb);
    }
    unsafe {
        ReleaseDC(win, dc);
    }

    // 新的一頁先建在隱藏的容器裡，全部畫好後再一次換上，不會一個一個冒出來
    let panel = unsafe {
        let style = if scroll { WS_CLIPCHILDREN | WS_VSCROLL } else { WS_CLIPCHILDREN };
        let p = create_ctrl(win, PAGE_CLASS, "", style, WS_EX_CONTROLPARENT | WS_EX_COMPOSITED, 0, f.font);
        ShowWindow(p, SW_HIDE);
        MoveWindow(p, ox, oy, pw, ph, 0);
        p
    };
    let right = pw - sb - pad;
    let mut dec = Decor { cards: cards.iter().map(|(t, b)| rect(0, *t, pw - sb, *b)).collect(), ..Default::default() };
    let name_h = if old { s(C_NAME_H) } else { s(NAME_H) };
    let mut desc_wnds = Vec::new();
    let mut hits = Vec::new();
    let mut rows = Vec::new();
    let mut first_hit: HWND = null_mut();
    for (i, item) in items.iter().enumerate() {
        let g = &geos[i];
        let (name, initial) = initials[i].clone();
        let id = ROW_BASE + i as u32 * 4;
        // 同一張卡片裡，項目之間畫一條細線
        if !old && i > 0 && !brk.contains(&i) {
            dec.lines.push((pad, right, g.top));
        }
        let full = matches!(item.kind, Kind::Tiles);
        // 新版：文字（名稱＋說明）在這一項裡垂直置中，整列寬的項目從上面排起；傳統版面一律從上面排起
        let text_h = name_h + g.dh;
        let ty = if old {
            g.top
        } else if full {
            g.top + s(ROW_PAD)
        } else {
            g.top + (g.h - text_h) / 2
        };
        let exp = !old && EXPERIMENTAL.contains(&item.key);
        unsafe {
            // 先建說明、再建名稱、最後建控制項：螢幕閱讀程式會把緊接在控制項前面的文字當成它的名稱
            let desc = create_ctrl(panel, "STATIC", &descs[i], 0x80, 0, 0, f.small);
            MoveWindow(desc, pad, ty + name_h, g.lw, if old { g.dh } else { g.dh + s(2) }, 0);
            desc_wnds.push(desc);
            let nw = if old { s(280) } else { (name_ws[i] + s(4)).min(g.lw - if exp { tag_w + s(8) } else { 0 }) };
            let lbl = create_ctrl(panel, "STATIC", &names[i], 0x80 | 0x200 | 0x4000, 0, 0, f.font);
            MoveWindow(lbl, pad, ty, nw, name_h, 0);
            if exp {
                dec.tags.push(rect(pad + nw + s(6), ty + s(1), pad + nw + s(6) + tag_w, ty + name_h - s(1)));
            }
            if !query.is_empty() && item_matches(item, &query) {
                hits.push(lbl);
            }
            let mut row = Row { item: *item, name: name.clone(), ctrl: null_mut(), value_label: null_mut(), values: Vec::new(), color: 0, has_color: false, initial: initial.clone() };
            // 傳統版面：控制項在右邊固定的位置，和名稱同一行
            let cw = if old { cws[i] - sb } else { cws[i] };
            let cx = if old { s(C_CTL_X) } else { right - cw };
            // 控制項高 ch：新版在這一項裡垂直置中
            let mid = |ch: i32| if old { g.top } else { g.top + (g.h - ch) / 2 };
            match item.kind {
                Kind::Check(on, _) if old => {
                    let c = create_ctrl(panel, "BUTTON", &tr("pf.enable"), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, id, f.font);
                    MoveWindow(c, cx, g.top, cw, s(30), 0);
                    let checked = same(&initial, on) || (on == "inf" && initial != "no" && !initial.is_empty());
                    SendMessageW(c, BM_SETCHECK, if checked { BST_CHECKED as usize } else { 0 }, 0);
                    row.ctrl = c;
                }
                Kind::Check(on, _) => {
                    // 畫成開關；文字（給螢幕閱讀程式念的）是這一項的名稱
                    let c = create_ctrl(panel, "BUTTON", &names[i], WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, id, f.font);
                    MoveWindow(c, cx, mid(s(28)), cw, s(28), 0);
                    skin::set_kind(c, skin::KIND_SWITCH);
                    let checked = same(&initial, on) || (on == "inf" && initial != "no" && !initial.is_empty());
                    SendMessageW(c, BM_SETCHECK, if checked { BST_CHECKED as usize } else { 0 }, 0);
                    row.ctrl = c;
                }
                Kind::Choice(_) | Kind::Dynamic(_) => {
                    let c = create_ctrl(panel, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 0, id, f.font);
                    if !old {
                        // 收合時高 30（選取欄 24＋邊框），清單每一項高 28
                        SendMessageW(c, CB_SETITEMHEIGHT, usize::MAX, s(24) as isize);
                        SendMessageW(c, CB_SETITEMHEIGHT, 0, s(28) as isize);
                    }
                    MoveWindow(c, cx, mid(s(24) + 6), cw, s(360), 0);
                    let mut sel = None;
                    for (j, (v, label)) in lists[i].iter().enumerate() {
                        let t = w(label);
                        SendMessageW(c, CB_ADDSTRING, 0, t.as_ptr() as isize);
                        row.values.push(v.clone());
                        if sel.is_none() && same(v, &initial) {
                            sel = Some(j);
                        }
                    }
                    // 目前值不在清單裡：保留成「自訂」項目，避免存檔時被改掉
                    if sel.is_none() {
                        let t = w(&format!("{}：{}", tr("pf.custom"), if initial.is_empty() { tr("pf.empty") } else { initial.clone() }));
                        SendMessageW(c, CB_ADDSTRING, 0, t.as_ptr() as isize);
                        row.values.push(initial.clone());
                        sel = Some(row.values.len() - 1);
                    }
                    SendMessageW(c, CB_SETCURSEL, sel.unwrap_or(0), 0);
                    row.ctrl = c;
                }
                Kind::Slider(min, max, div, unit) => {
                    let v = (initial.parse::<f64>().unwrap_or(min as f64 / div as f64) * div as f64).round() as i32;
                    // 新版：圓鈕大一點（固定圓鈕長度，寬度是長度的一半左右）
                    let c = create_ctrl(panel, "msctls_trackbar32", "", WS_TABSTOP | TBS_NOTICKS | if old { 0 } else { TBS_FIXEDLENGTH }, 0, id, f.font);
                    MoveWindow(c, cx, mid(s(30)), cw - s(58), s(30), 0);
                    if !old {
                        SendMessageW(c, TBM_SETTHUMBLENGTH, s(26) as usize, 0);
                    }
                    SendMessageW(c, TBM_SETRANGEMIN, 0, min as isize);
                    SendMessageW(c, TBM_SETRANGEMAX, 0, max as isize);
                    SendMessageW(c, TBM_SETPAGESIZE, 0, ((max - min) / 10).max(1) as isize);
                    SendMessageW(c, TBM_SETPOS, 1, v.clamp(min, max) as isize);
                    let vl = create_ctrl(panel, "STATIC", &format!("{}{unit}", v.clamp(min, max)), 0x80 | 0x200 | 2, 0, 0, f.font);
                    MoveWindow(vl, cx + cw - s(58), mid(s(30)), s(58), s(30), 0);
                    row.ctrl = c;
                    row.value_label = vl;
                }
                Kind::Text => {
                    let c = create_ctrl(panel, "EDIT", &initial, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, id, f.font);
                    MoveWindow(c, cx, mid(s(28)), cw, s(28), 0);
                    row.ctrl = c;
                }
                Kind::Folder | Kind::Image => {
                    let c = create_ctrl(panel, "EDIT", &initial, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, id, f.font);
                    MoveWindow(c, cx, mid(s(28)), cw - s(44), s(28), 0);
                    let b = create_ctrl(panel, "BUTTON", "…", WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id + 1, f.font);
                    MoveWindow(b, cx + cw - s(38), mid(s(28)), s(38), s(28), 0);
                    row.ctrl = c;
                }
                Kind::Font => {
                    let c = create_ctrl(panel, "COMBOBOX", &initial, WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32 | CBS_SORT as u32, 0, id, f.font);
                    MoveWindow(c, cx, mid(s(28)), cw, s(360), 0);
                    for fname in font_names() {
                        let t = w(&fname);
                        SendMessageW(c, CB_ADDSTRING, 0, t.as_ptr() as isize);
                    }
                    set_text(c, &initial);
                    row.ctrl = c;
                }
                // 傳統版面：有邊框的按鈕高度不能超過名稱那一行，不然下邊框會被緊接在下面的說明文字蓋掉
                Kind::Action(_) => {
                    let c = create_ctrl(panel, "BUTTON", &tr(&format!("pf.{}.b", item.id)), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id, f.font);
                    let bh = if old { name_h } else { s(30) };
                    MoveWindow(c, cx, mid(bh), cw, bh, 0);
                    row.ctrl = c;
                }
                Kind::Color | Kind::ColorOpt => {
                    let c = create_ctrl(panel, "BUTTON", &names[i], WS_TABSTOP | BS_OWNERDRAW as u32, 0, id, f.font);
                    let bh = if old { name_h } else { s(30) };
                    MoveWindow(c, cx, mid(bh), s(150), bh, 0);
                    row.has_color = !initial.trim().is_empty();
                    row.color = parse_color(&initial);
                    if matches!(item.kind, Kind::ColorOpt) {
                        // 「預設」：不指定顏色，跟著主題
                        let b = create_ctrl(panel, "BUTTON", &tr("pf.color_default"), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id + 1, f.font);
                        MoveWindow(b, cx + s(158), mid(bh), s(68), bh, 0);
                    }
                    row.ctrl = c;
                }
                Kind::Tiles => {
                    // 容器自己不接焦點；裡面每一格是一個按鈕
                    let c = create_ctrl(panel, crate::idleui::TILES_CLASS, &names[i], WS_CLIPCHILDREN, WS_EX_CONTROLPARENT, id, f.small);
                    let th = crate::idleui::height(g.lw, d);
                    MoveWindow(c, pad, ty + text_h + if old { s(4) } else { s(8) }, g.lw, th, 0);
                    row.ctrl = c;
                }
            }
            // 輸入框裡沒填時顯示的提示（留空代表用預設的）
            if matches!(item.kind, Kind::Text | Kind::Image) && item.key.starts_with("idle:") {
                skin::set_cue(row.ctrl, &tr(&format!("pf.{}.cue", item.id)));
            }
            if first_hit.is_null() && hits.last() == Some(&lbl) {
                first_hit = row.ctrl;
            }
            rows.push(row);
        }
    }
    with(|p| {
        p.descs = desc_wnds;
        p.hits = hits;
        p.rows = rows;
        p.panel = panel;
    });
    DECOR.with(|c| *c.borrow_mut() = dec);
    unsafe {
        skin::apply(panel);
        if scroll {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(panel, &mut rc);
            let si = SCROLLINFO {
                cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMin: 0,
                // 最下面留一點空白，最後一張卡片的下緣才不會貼著邊
                nMax: total + s(4) - 1,
                nPage: rc.bottom.max(1) as u32,
                nPos: 0,
                nTrackPos: 0,
            };
            SetScrollInfo(panel, SB_VERT, &si, 1);
            skin::theme_scrollbars(panel);
            // 滾輪交給分頁捲動（不要改到下拉選單、滑桿的值）；用 Tab 移到畫面外的項目時自動捲過去
            let ctrls: Vec<HWND> = with(|p| p.rows.iter().map(|r| r.ctrl).collect()).unwrap_or_default();
            for c in ctrls {
                if !c.is_null() {
                    windows_sys::Win32::UI::Shell::SetWindowSubclass(c, Some(row_sub), 91, 0);
                }
            }
        }
        // Tab 鍵的順序：排在標籤（沒有標籤就是分類清單）後面、下面那排按鈕前面
        let after = with(|p| p.tabs.last().copied().unwrap_or(p.nav)).unwrap_or(null_mut());
        SetWindowPos(panel, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE);
        if !first_hit.is_null() {
            ensure_visible(panel, first_hit);
        }
        RedrawWindow(panel, null(), null_mut(), RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        if !old_panel.is_null() {
            DestroyWindow(old_panel);
        }
        // 標籤那一排、預覽可能出現或消失：上面那一塊重畫
        let head = if old { rect(s(C_PANEL_X), s(C_PANEL_Y - 4), s(C_BASE_W), oy) } else { rect(s(SIDE_W), s(TOP_Y - 4), s(BASE_W), oy) };
        RedrawWindow(win, &head, null_mut(), RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

/// 選單上的文字是「語言：中文」「模型：快速…」這種寫法；放進下拉選單時只要冒號後面那一段
fn after_colon(t: String) -> String {
    for sep in ["：", ": "] {
        if let Some(i) = t.find(sep) {
            return t[i + sep.len()..].trim().to_string();
        }
    }
    t
}

fn wh_lang_choices() -> Vec<(String, String)> {
    crate::aisub::LANGS.iter().map(|l| (l.to_string(), after_colon(tr(&format!("wh.lang_{l}"))))).collect()
}

fn wh_tl_choices() -> Vec<(String, String)> {
    let mut v = vec![(String::new(), tr("wh.tl_none"))];
    v.extend(crate::feats::TR_LANGS.iter().map(|(code, name)| (code.to_string(), name.to_string())));
    v
}

fn wh_model_choices() -> Vec<(String, String)> {
    crate::aisub::MODELS.iter().map(|m| (m.key.to_string(), after_colon(tr(&format!("wh.model_{}", m.key))))).collect()
}

fn wh_device_choices() -> Vec<(String, String)> {
    let nv = crate::aisub::nvidia_name();
    crate::aisub::DEVICES
        .iter()
        .map(|d| {
            let label = match *d {
                "auto" => crate::lang::trf("wh.dev_auto", &[&crate::aisub::device_label()]),
                "cuda" => match &nv {
                    Some(n) => crate::lang::trf("wh.dev_cuda", &[n]),
                    None => format!("{}　{}", crate::lang::trf("wh.dev_cuda", &["NVIDIA"]), tr("wh.no_nvidia_short")),
                },
                _ => tr("wh.dev_cpu"),
            };
            (d.to_string(), after_colon(label))
        })
        .collect()
}

fn ai_model_choices() -> Vec<(String, String)> {
    crate::vocal::MODELS.iter().map(|m| (m.key.to_string(), after_colon(tr(&format!("ai.model_{}", m.key))))).collect()
}

fn dm_choices(vals: &[i32], f: impl Fn(i32) -> String) -> Vec<(String, String)> {
    vals.iter().map(|v| (v.to_string(), f(*v))).collect()
}
fn dm_opacity_choices() -> Vec<(String, String)> {
    dm_choices(crate::danmaku::OPACITIES, |v| format!("{v}%"))
}
fn dm_size_choices() -> Vec<(String, String)> {
    dm_choices(crate::danmaku::SIZES, |v| format!("{v}%"))
}
fn dm_speed_choices() -> Vec<(String, String)> {
    dm_choices(crate::danmaku::SPEEDS, |v| crate::lang::trf("dm.speed_s", &[&v.to_string()]))
}
fn dm_area_choices() -> Vec<(String, String)> {
    dm_choices(crate::danmaku::AREAS, |v| format!("{v}%"))
}

/// 彈幕的開關：設定鍵和預設值（和右鍵選單用的一樣）
const DM_FLAGS: &[(&str, bool)] = &[("dm_auto", true), ("dm_smooth", true), ("dm_overlap", false), ("dm_hide_top", false), ("dm_hide_bottom", false), ("dm_hide_color", false)];

/// 系統字型清單（給字幕字型用）
fn font_names() -> Vec<String> {
    unsafe extern "system" fn cb(lf: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, lp: LPARAM) -> i32 {
        let v = &mut *(lp as *mut Vec<String>);
        let name = from_wide(&(*lf).lfFaceName);
        if !name.starts_with('@') && !v.contains(&name) {
            v.push(name);
        }
        1
    }
    let mut v: Vec<String> = Vec::new();
    unsafe {
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfCharSet = DEFAULT_CHARSET;
        let dc = GetDC(null_mut());
        EnumFontFamiliesExW(dc, &lf, Some(cb), &mut v as *mut Vec<String> as LPARAM, 0);
        ReleaseDC(null_mut(), dc);
    }
    v
}

fn row_value(r: &Row) -> String {
    unsafe {
        match r.item.kind {
            Kind::Check(on, off) => {
                if SendMessageW(r.ctrl, BM_GETCHECK, 0, 0) == BST_CHECKED as isize {
                    on.into()
                } else {
                    off.into()
                }
            }
            Kind::Choice(_) | Kind::Dynamic(_) => {
                let i = SendMessageW(r.ctrl, CB_GETCURSEL, 0, 0);
                usize::try_from(i).ok().and_then(|i| r.values.get(i).cloned()).unwrap_or_else(|| r.initial.clone())
            }
            Kind::Slider(_, _, div, _) => {
                let v = SendMessageW(r.ctrl, TBM_GETPOS, 0, 0) as i32;
                if div == 1 {
                    v.to_string()
                } else {
                    format!("{}", v as f64 / div as f64)
                }
            }
            Kind::Text | Kind::Folder | Kind::Image | Kind::Font => get_text(r.ctrl).trim().to_string(),
            Kind::Color => color_str(r.color),
            // idle.ini 的顏色寫 RRGGBB（不加 #）；沒指定＝空白
            Kind::ColorOpt => {
                if r.has_color {
                    color_str(r.color).trim_start_matches('#').to_string()
                } else {
                    String::new()
                }
            }
            Kind::Tiles => crate::idleui::selected(),
            Kind::Action(_) => r.initial.clone(),
        }
    }
}

fn is_theme_page(page: usize) -> bool {
    matches!(PAGES[page].0, "pf.page.theme" | "pf.page.themefigure" | "pf.page.themecolors")
}

/// 「主題製作」的某一項改了：立刻寫進主題檔，整個程式跟著換
fn theme_apply(row: usize) {
    let Some((key, value)) = with(|p| p.rows.get(row).map(|r| (r.item.key, row_value(r)))).flatten() else { return };
    let Some(k) = key.strip_prefix("thm:") else { return };
    // 這次順便建立了新主題（原本是內建主題）：名稱、底都變了，整頁重新整理
    if crate::themeedit::set(k, &value) {
        rebuild_theme_pages();
    }
}

/// 主題換了樣子（主題製作改了顏色）：偏好設定自己也重畫成新的樣子
pub fn retheme() {
    let h = hwnd();
    if h.is_null() {
        return;
    }
    let panel = with(|p| p.panel).unwrap_or(null_mut());
    unsafe {
        skin::apply(h);
        if !panel.is_null() {
            skin::apply(panel);
        }
        RedrawWindow(h, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME);
    }
}

/// 主題製作那幾頁整頁重新整理（建立了新主題、換了深淺版本）
pub fn rebuild_theme_pages() {
    let h = hwnd();
    if !h.is_null() {
        unsafe {
            PostMessageW(h, WM_IDLE_REBUILD, 0, 0);
        }
    }
}

/// 打開偏好設定的「主題製作」
pub fn open_theme_editor() {
    open_page(page_index("pf.page.theme"));
}

/// 「待機畫面」頁的某一項改了：立刻寫進 idle.ini，主視窗和預覽跟著變
fn idle_apply(row: usize) {
    let Some((key, kind, value)) = with(|p| p.rows.get(row).map(|r| (r.item.key, r.item.kind, row_value(r)))).flatten() else { return };
    let Some(k) = key.strip_prefix("idle:") else { return };
    match kind {
        // 最近播放只有開關，沒有搭配的文字：關掉寫 none，開著留空
        Kind::Check(..) if k == "recent" => crate::idlecfg::set("recent", if value == "yes" { "" } else { "none" }),
        // 「顯示」開關和它的文字（或圖片路徑）是一組：關掉寫 none，開著寫輸入框的內容（空白＝預設）
        Kind::Check(..) | Kind::Text | Kind::Image => idle_sync(k.strip_suffix("_on").unwrap_or(k)),
        Kind::Tiles => {
            let v = if value.is_empty() { String::new() } else { crate::idlecfg::portable_path(&value) };
            // 背景圖：琥珀娘主題有它自己的一格
            let slot = crate::idlecfg::bg_key();
            crate::idlecfg::set(if k == "background_image" { &slot } else { k }, &v);
        }
        _ => crate::idlecfg::set(k, &value),
    }
    crate::idlecfg::redraw();
}

fn idle_sync(base: &str) {
    let (on_key, text_key) = (format!("idle:{base}_on"), format!("idle:{base}"));
    let Some((on, text)) = with(|p| {
        let on = p.rows.iter().find(|r| r.item.key == on_key).map(|r| row_value(r) == "yes");
        let text = p.rows.iter().find(|r| r.item.key == text_key).map(row_value);
        (on, text)
    }) else {
        return;
    };
    let (Some(on), Some(text)) = (on, text) else { return };
    let v = if on { text } else { "none".to_string() };
    if crate::idlecfg::raw(base) != v {
        crate::idlecfg::set(base, &v);
    }
}

/// 按「確定」「套用」或換頁時：輸入框裡還沒寫進去的內容（圖片路徑是離開輸入框才寫）補寫一次
fn idle_flush() {
    if with(|p| PAGES[p.page].0 == "pf.page.idle") != Some(true) {
        return;
    }
    for base in ["logo", "title", "subtitle", "hint"] {
        idle_sync(base);
    }
    crate::idlecfg::redraw();
}

/// 把目前頁面的變更套用到 mpv／琥珀影音並寫入設定檔
fn apply_page() {
    idle_flush();
    let changes: Vec<(String, String, Item)> = with(|p| {
        p.rows
            .iter()
            // 待機畫面的項目改了就已經寫進 idle.ini；按鈕沒有值
            .filter(|r| !r.name.starts_with("idle:") && !r.name.starts_with("thm:") && !r.name.starts_with("act:"))
            .filter_map(|r| {
                let v = row_value(r);
                let changed = match r.item.kind {
                    Kind::Color => parse_color(&r.initial) != r.color,
                    _ => !same(&v, &r.initial),
                };
                changed.then(|| (r.name.clone(), v, r.item))
            })
            .collect()
    })
    .unwrap_or_default();
    if changes.is_empty() {
        return;
    }
    let mut mpv_changed = false;
    let mut fonts_changed = false;
    let mut osd_font_changed = false;
    let mut errors = Vec::new();
    let mut reopen = false;
    for (name, v, _) in &changes {
        if let Some(k) = name.strip_prefix("app:") {
            match k {
                k if k.starts_with("dl_") => appcfg::set_ext(k, v.trim()),
                "single_instance" => appcfg::update(|c| c.single_instance = v == "yes"),
                "ai_control" => {
                    appcfg::set_ext("ai_control", v);
                    crate::aictl::sync();
                }
                "prefer_external_sub" => appcfg::update(|c| c.prefer_external_sub = v == "yes"),
                "prefer_external_audio" => appcfg::update(|c| c.prefer_external_audio = v == "yes"),
                "proxy" => {
                    appcfg::update(|c| c.proxy = v.trim().to_string());
                    // mpv 立即改用；yt-dlp 的選項下次啟動生效
                    let _ = mpv().set_prop("options/http-proxy", &appcfg::proxy_url().unwrap_or_default());
                    if let Some(p) = appcfg::proxy_url() {
                        mpv().cmd(&["change-list", "ytdl-raw-options", "append", &format!("proxy={p}")]);
                    }
                }
                "bar_float" => {
                    appcfg::update(|c| c.bar_float = v == "yes");
                    app::layout();
                }
                "show_bar" => {
                    if (v == "yes") != appcfg::get().show_bar {
                        app::toggle_bar();
                    }
                }
                "builtin_thumbs" => {
                    if (v == "yes") != appcfg::get().builtin_thumbs {
                        app::toggle_builtin_thumbs();
                    }
                }
                "sub2_auto" => {
                    appcfg::update(|c| c.sub2_auto = v == "yes");
                    crate::subdl::auto_secondary();
                }
                "font_autoload" => appcfg::update(|c| c.font_autoload = v == "yes"),
                "lean_fonts" => {
                    appcfg::set_ext("lean_fonts", v);
                    crate::leanfonts::apply();
                }
                "font_dirs" => {
                    appcfg::update(|c| c.font_dirs = v.trim().to_string());
                    crate::fontidx::init();
                }
                "sub2_lang" => appcfg::update(|c| c.sub2_lang = v.trim().to_string()),
                "sub2_layout" => {
                    appcfg::update(|c| c.sub2_layout = v.to_string());
                    crate::subdl::apply_layout();
                }
                "subdl_langs" => appcfg::update(|c| c.subdl_langs = v.trim().to_string()),
                "assrt_token" => appcfg::update(|c| c.assrt_token = v.trim().to_string()),
                "opensub_key" => appcfg::update(|c| c.opensub_key = v.trim().to_string()),
                "afx_voice" => {
                    if (v == "yes") != crate::audiofx::voice_on() {
                        crate::audiofx::toggle_voice();
                    }
                }
                "afx_norm" => {
                    if (v == "yes") != crate::audiofx::norm_on() {
                        crate::audiofx::toggle_norm();
                    }
                }
                "theme" => app::set_theme(v),
                "accent" => {
                    appcfg::set_ext("accent", v);
                    app::set_theme(&theme::cur_id());
                }
                "ui_scale" => {
                    if let Ok(n) = v.parse::<i32>() {
                        crate::feats::set_ui_scale(n);
                    }
                }
                "opacity" => {
                    if let Ok(n) = v.parse::<u8>() {
                        crate::more::set_opacity(n);
                    }
                }
                "theme_icon" | "theme_icon_lnk" | "theme_icon_acg" => {
                    appcfg::set_ext(k, v);
                    crate::appicon::refresh();
                }
                "use_uosc" => {
                    appcfg::set_ext("use_uosc", v);
                    msgbox(hwnd(), &tr("ui.restart"), MB_ICONINFORMATION);
                }
                // 版面、控制項樣式：這個視窗自己也要換，重開一次
                "prefs_layout" | "ctl_style" => {
                    appcfg::set_ext(k, v);
                    skin::style_changed();
                    reopen = true;
                }
                "wheel_mode" => appcfg::set_ext("wheel_mode", v),
                "gestures" => appcfg::set_ext("gestures", v),
                "hold_drag" => appcfg::set_ext("hold_drag", v),
                "mouse_left" | "mouse_mid" | "mouse_back" | "mouse_fwd" => {
                    appcfg::set_ext(k, v);
                    if k == "mouse_left" {
                        crate::input::apply_left_binding(true);
                    }
                }
                "ime_bypass" => {
                    appcfg::set_ext("ime_bypass", v);
                    crate::input::ime_sync();
                }
                "hold_speed" => {
                    if (v == "yes") != crate::input::hold_on() {
                        crate::input::toggle_hold();
                    }
                }
                "pause_min" => appcfg::set_ext("pause_minimize", v),
                "festival_logo" => {
                    crate::festival::set_mode(v);
                    crate::idle::invalidate();
                }
                "festival_region" => {
                    crate::festival::set_region_mode(v);
                    crate::idle::invalidate();
                }
                "time_mode" => {
                    crate::bar::set_time_mode(v.parse().unwrap_or(0));
                    crate::app::invalidate_bar();
                }
                "app_update_check" => appcfg::set_ext("app_update_check", if v == "yes" { "1" } else { "0" }),
                "ytdlp_auto" => appcfg::set_ext("ytdlp_auto", if v == "yes" { "1" } else { "0" }),
                "live_lowlat" => appcfg::set_ext("live_lowlat", if v == "yes" { "1" } else { "0" }),
                "wh_auto" => {
                    if (v == "yes") != crate::aisub::auto_on() {
                        crate::aisub::toggle_auto();
                    }
                }
                "wh_lang" => {
                    if let Some(i) = crate::aisub::LANGS.iter().position(|l| *l == v) {
                        crate::aisub::set_lang(i);
                    }
                }
                "wh_translate" => {
                    if (v == "yes") != crate::aisub::translate_on() {
                        crate::aisub::toggle_translate();
                    }
                }
                "wh_tl" => {
                    let i = if v.is_empty() { Some(0) } else { crate::feats::TR_LANGS.iter().position(|(c, _)| *c == v).map(|i| i + 1) };
                    if let Some(i) = i {
                        crate::aisub::set_tl_lang(i);
                    }
                }
                "wh_model" => {
                    if let Some(i) = crate::aisub::MODELS.iter().position(|m| m.key == v) {
                        crate::aisub::set_model(i);
                    }
                }
                "wh_device" => {
                    if let Some(i) = crate::aisub::DEVICES.iter().position(|d| *d == v) {
                        crate::aisub::set_device(i);
                    }
                }
                "ai_model" => {
                    if let Some(i) = crate::vocal::MODELS.iter().position(|m| m.key == v) {
                        crate::vocal::set_model(i);
                    }
                }
                "spdif_mode" => crate::passthru::set_mode(v),
                "refresh_follow" => crate::display::set_follow_mode(v),
                "auto_hdr" => crate::display::set_auto_hdr(v == "yes"),
                "hdr_tip" => crate::badge::set_hdr_tip(v == "yes"),
                "mascot" => crate::mascot::set_on(v == "yes"),
                "fmt_badge" => crate::badge::set_mode(v),
                "fmt_badge_style" => {
                    crate::badgestyle::set_style(v);
                    // 播放中馬上顯示一次，看得到換成什麼樣子
                    if crate::badge::enabled() {
                        crate::badge::show();
                    }
                }
                "src_strip" => crate::srcinfo::set_enabled(v == "yes"),
                "disc_menu" => crate::disc::set_boot_menu(v == "yes"),
                "ai_cpu" => {
                    if (v == "yes") != crate::vocal::cpu_only() {
                        crate::vocal::toggle_cpu_only();
                    }
                }
                "ai_prefetch" => {
                    if (v == "yes") != crate::vocal::prefetch_on() {
                        crate::vocal::toggle_prefetch();
                    }
                }
                "dm_opacity" | "dm_size" | "dm_speed" | "dm_area" => {
                    if let Ok(n) = v.parse::<i32>() {
                        crate::danmaku::set_num(k, n);
                    }
                }
                k2 if DM_FLAGS.iter().any(|(n, _)| *n == k2) => {
                    let def = DM_FLAGS.iter().find(|(n, _)| *n == k2).map(|(_, d)| *d).unwrap_or(false);
                    if (v == "yes") != appcfg::ext_on(k2, def) {
                        crate::danmaku::toggle(k2, def);
                    }
                }
                "lang" => {
                    app::set_language(v);
                    reopen = true;
                }
                _ => {}
            }
            continue;
        }
        mpv_changed = true;
        if name.starts_with("dec:") || name.starts_with("flt:") {
            if let Some(Err(e)) = with(|p| crate::decfilt::apply(name, v, &mut p.conf)) {
                errors.push(e);
            }
            continue;
        }
        if let Err(e) = mpv().set_prop(&format!("options/{name}"), v) {
            errors.push(format!("{name}：{e}"));
        }
        fonts_changed |= matches!(name.as_str(), "sub-font" | "osd-font");
        osd_font_changed |= name == "osd-font";
        with(|p| p.conf.set(name, v));
    }
    if mpv_changed {
        if let Some(Err(e)) = with(|p| p.conf.save()) {
            errors.push(e.to_string());
        }
    }
    // 換了字幕或畫面提示的字型：把新字型補進「用得到的字型」，並重新載入字幕讓它馬上生效
    if fonts_changed {
        let added = crate::leanfonts::apply();
        crate::leanfonts::reinit_subs();
        // 畫面提示的文字引擎建立後不會再讀字型資料夾：新字型要重新啟動才會出現
        if added && osd_font_changed && crate::leanfonts::enabled() {
            msgbox(hwnd(), &tr("pf.osd_font_restart"), MB_ICONINFORMATION);
        }
    }
    // 套用後以新值為基準
    with(|p| {
        for r in p.rows.iter_mut() {
            if let Some((_, v, _)) = changes.iter().find(|(n, _, _)| *n == r.name) {
                r.initial = v.clone();
            }
        }
    });
    if !errors.is_empty() {
        msgbox(hwnd(), &format!("{}\n\n{}", tr("pf.apply_fail"), errors.join("\n")), MB_ICONWARNING);
    }
    if reopen {
        // 換語言、版面、控制項樣式後重建視窗，讓整個視窗跟著換（待機畫面的修改照留）
        let page = with(|p| p.page).unwrap_or(0);
        crate::idlecfg::commit();
        crate::idlecfg::end_preview();
        close();
        open_page(page);
    }
}


/// 本頁恢復預設：從 mpv.conf 移除，並套用 mpv 的預設值
fn reset_page() {
    let page = with(|p| p.page).unwrap_or(0);
    // 待機畫面：idle.ini 的值全部清空（跟著主題）
    if PAGES[page].0 == "pf.page.idle" {
        crate::idlecfg::reset();
        build_page(page);
        return;
    }
    // 主題製作：這一頁的項目從主題檔拿掉（回到跟著「底」的主題）；名稱和底不動
    if is_theme_page(page) {
        let keys: Vec<String> = with(|p| p.rows.iter().filter_map(|r| r.name.strip_prefix("thm:").map(|k| k.to_string())).collect()).unwrap_or_default();
        crate::themeedit::reset(&keys);
        build_page(page);
        return;
    }
    let names: Vec<String> =
        with(|p| p.rows.iter().filter(|r| !r.name.starts_with("app:") && !r.name.starts_with("act:") && !r.name.starts_with("idle:")).map(|r| r.name.clone()).collect()).unwrap_or_default();
    for n in &names {
        if n.starts_with("dec:") || n.starts_with("flt:") {
            let def = if matches!(n.as_str(), "flt:vf_custom" | "flt:af_custom") || n.starts_with("dec:") { "" } else { "no" };
            with(|p| crate::decfilt::apply(n, def, &mut p.conf));
            continue;
        }
        if let Some(def) = mpv().get_str(&format!("option-info/{n}/default-value")) {
            let _ = mpv().set_prop(&format!("options/{n}"), &def);
        }
        with(|p| p.conf.remove(n));
    }
    with(|p| {
        let _ = p.conf.save();
    });
    build_page(page);
}

/// 視窗的底：新版左邊側欄的顏色和右邊不一樣
unsafe fn paint_window(h: HWND, dc: HDC) {
    let mut rc: RECT = std::mem::zeroed();
    GetClientRect(h, &mut rc);
    FillRect(dc, &rc, skin::bg_brush());
    if !classic() {
        let d = dpi_of(h);
        let side = rect(0, 0, zs(SIDE_W, d), rc.bottom);
        FillRect(dc, &side, brushes().0);
        // 待機畫面那一頁：固定的預覽和下面會捲動的設定之間畫一條分隔線
        let pv = with(|p| p.preview).unwrap_or(null_mut());
        if !pv.is_null() && IsWindowVisible(pv) != 0 {
            let mut r: RECT = std::mem::zeroed();
            GetWindowRect(pv, &mut r);
            let mut pt = POINT { x: r.left, y: r.bottom };
            ScreenToClient(h, &mut pt);
            let pl = skin::pal();
            let y = pt.y + zs((CARD_GAP + 6) / 2, d);
            let b = CreateSolidBrush(mix(pl.bg, pl.text, if pl.dark { 0.14 } else { 0.16 }));
            FillRect(dc, &rect(zs(CONTENT_X, d), y, zs(CONTENT_X + CONTENT_W, d), y + 1), b);
            DeleteObject(b as _);
        }
    }
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match id {
                IDC_PAGES if code == LBN_SELCHANGE => nav_select(),
                IDC_SEARCH if code == EN_CHANGE => on_search(),
                IDC_SEARCH_CLEAR => search_clear(),
                IDC_TAB_BASE..IDC_TAB_END => {
                    let i = (id - IDC_TAB_BASE) as usize;
                    let target = with(|p| NAV.get(p.entry).and_then(|e| e.pages.get(i)).map(|k| (page_index(k), p.page))).flatten();
                    if let Some((page, cur)) = target {
                        if page != cur {
                            apply_page();
                            build_page(page);
                        }
                    }
                }
                IDC_ADVANCED => crate::settings::open(),
                IDC_DEFAULTS => {
                    let idle = with(|p| PAGES[p.page].0 == "pf.page.idle").unwrap_or(false);
                    if msgbox(h, &tr(if idle { "pf.defaults_idle_q" } else { "pf.defaults_q" }), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                        reset_page();
                    }
                }
                IDC_APPLY => {
                    apply_page();
                    // 待機畫面：寫進檔案；之後按「取消」只回到這裡
                    crate::idlecfg::commit();
                }
                1 => {
                    apply_page();
                    crate::idlecfg::commit();
                    crate::idlecfg::end_preview();
                    close();
                }
                2 => {
                    // Esc：游標在搜尋框、裡面有字時，先清掉搜尋；再按一次才關視窗
                    let search = with(|p| p.search).unwrap_or(null_mut());
                    if !search.is_null() && GetFocus() == search && GetWindowTextLengthW(search) > 0 {
                        search_clear();
                    } else {
                        cancel();
                    }
                }
                _ if id >= ROW_BASE => {
                    let row = ((id - ROW_BASE) / 4) as usize;
                    let sub = (id - ROW_BASE) % 4;
                    on_row_command(h, row, sub, code);
                }
                _ => {}
            }
            0
        }
        WM_HSCROLL => {
            let ctl = lp as HWND;
            let row = with(|p| {
                let i = p.rows.iter().position(|r| r.ctrl == ctl)?;
                let r = &p.rows[i];
                if let Kind::Slider(_, _, _, unit) = r.item.kind {
                    let v = SendMessageW(ctl, TBM_GETPOS, 0, 0);
                    set_text(r.value_label, &format!("{v}{unit}"));
                }
                Some((i, r.item.key.starts_with("idle:") || r.item.key.starts_with("thm:")))
            })
            .flatten();
            match row {
                // 待機畫面、主題製作的滑桿：拉的時候就看得到效果
                Some((i, true)) => {
                    idle_apply(i);
                    theme_apply(i);
                }
                // 同一項另外有「直接選」的下拉：跟著顯示同一個值
                Some((i, false)) => sync_twins(i),
                None => {}
            }
            0
        }
        WM_IDLE_REBUILD => {
            let st = with(|p| (p.page, p.panel));
            if let Some((page, panel)) = st {
                if PAGES[page].0 == "pf.page.idle" || is_theme_page(page) {
                    let (pos, _) = page_pos(panel);
                    build_page(page);
                    if let Some(np) = with(|p| p.panel) {
                        page_scroll_to(np, pos);
                    }
                }
            }
            0
        }
        WM_DRAWITEM if (*(lp as *const DRAWITEMSTRUCT)).CtlID == IDC_PAGES => {
            draw_nav_item(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_DRAWITEM if (*(lp as *const DRAWITEMSTRUCT)).CtlID == IDC_PREVIEW => {
            crate::idleui::draw_preview(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_DRAWITEM => {
            let di = &*(lp as *const DRAWITEMSTRUCT);
            let info = with(|p| p.rows.iter().find(|r| r.ctrl == di.hwndItem).map(|r| (r.color, r.has_color, matches!(r.item.kind, Kind::ColorOpt)))).flatten();
            if let Some((c, has, opt)) = info {
                draw_color_button(di, c, !opt || has);
            }
            1
        }
        WM_ERASEBKGND => {
            paint_window(h, wp as HDC);
            1
        }
        // 自己畫的控制項（搜尋框、按鈕）會來要「底下是什麼顏色」
        WM_PRINTCLIENT => {
            paint_window(h, wp as HDC);
            0
        }
        // 左側清單的空白處和側欄同色
        WM_CTLCOLORLISTBOX if with(|p| p.nav == lp as HWND).unwrap_or(false) => (if classic() { skin::bg_brush() } else { brushes().0 }) as LRESULT,
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let r = skin::handle(h, msg, wp, lp).unwrap_or(0);
            let c = lp as HWND;
            let dc = wp as HDC;
            let pl = skin::pal();
            let Some((panel, is_desc, is_hit, is_sub)) = with(|p| (p.panel, p.descs.contains(&c), p.hits.contains(&c), !p.sub.is_null() && p.sub == c)) else { return r };
            // 說明文字用次要色，再往文字色靠三成（深色主題下對比從 4.2:1 拉到 5.6:1，小字也看得清楚）；符合搜尋的項目名稱用強調色
            if is_desc || is_sub {
                SetTextColor(dc, mix(pl.dim, pl.text, 0.3));
            } else if is_hit {
                SetTextColor(dc, pl.accent);
            }
            // 卡片上的文字、滑桿：底色是卡片的顏色
            if !classic() && GetParent(c) == panel {
                SetBkColor(dc, skin::card_color());
                return brushes().1 as LRESULT;
            }
            r
        }
        _ if skin::handle(h, msg, wp, lp).is_some() => skin::handle(h, msg, wp, lp).unwrap_or(0),
        WM_CLOSE => {
            cancel();
            0
        }
        WM_DESTROY => {
            HWND_PREFS.store(0, Ordering::Relaxed);
            ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take()));
            let f = fonts();
            for x in [f.font, f.bold, f.small, f.icon] {
                if !x.is_null() {
                    DeleteObject(x as _);
                }
            }
            FONTS.with(|c| c.set(Fonts { font: null_mut(), bold: null_mut(), small: null_mut(), icon: null_mut() }));
            DECOR.with(|c| *c.borrow_mut() = Decor::default());
            crate::idleui::forget();
            // 視窗不管怎麼關的，待機畫面還沒寫進檔案的修改都到此為止
            crate::idlecfg::end_preview();
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 顏色按鈕：色塊＋色碼（set＝false 表示沒指定顏色，跟著主題）
unsafe fn draw_color_button(di: &DRAWITEMSTRUCT, c: COLORREF, set: bool) {
    let pl = skin::pal();
    let (dc, r) = (di.hDC, di.rcItem);
    let d = dpi_of(di.hwndItem);
    let surface = surface_color();
    let sb = CreateSolidBrush(surface);
    FillRect(dc, &r, sb);
    DeleteObject(sb as _);
    let pressed = di.itemState & ODS_SELECTED != 0;
    let focus = di.itemState & ODS_FOCUS != 0;
    let box_ = rect(r.left, r.top, r.right - 1, r.bottom - 1);
    let sw = rect(r.left + zs(7, d), r.top + zs(6, d), r.left + zs(37, d), r.bottom - zs(7, d));
    if let Some(g) = G::new(dc) {
        g.round_rect(&box_, zs(7, d), argb(if pressed { pl.sel } else { pl.ctl }, 255));
        g.round_outline(&box_, zs(7, d), argb(if focus || pressed { pl.accent } else { mix(pl.bg, pl.text, 0.25) }, 255), 1.0);
        if set {
            g.round_rect(&sw, zs(4, d), argb(c, 255));
        } else {
            // 沒指定：空的色塊畫一條斜線
            g.line(sw.left + zs(3, d), sw.bottom - zs(3, d), sw.right - zs(3, d), sw.top + zs(3, d), argb(pl.dim, 255), 1.4);
        }
        g.round_outline(&rect(sw.left, sw.top, sw.right - 1, sw.bottom - 1), zs(4, d), argb(mix(pl.ctl, pl.text, 0.35), 255), 1.0);
    }
    let mut tr_ = rect(sw.right + zs(8, d), r.top, r.right - zs(4, d), r.bottom);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, if set { pl.text } else { pl.dim });
    let t: Vec<u16> = if set { color_str(c) } else { tr("pf.color_theme") }.encode_utf16().collect();
    if !t.is_empty() {
        DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
    }
}

/// 左側清單的一列：分類（圖示＋名稱，選取時圓角底色加一條強調色）或小標題
unsafe fn draw_nav_item(di: &DRAWITEMSTRUCT) {
    if di.itemID == u32::MAX {
        return;
    }
    let pl = skin::pal();
    let f = fonts();
    let old = classic();
    let dc = di.hDC;
    let r = di.rcItem;
    FillRect(dc, &r, if old { skin::bg_brush() } else { brushes().0 });
    let d = dpi_of(di.hwndItem);
    let len = SendMessageW(di.hwndItem, LB_GETTEXTLEN, di.itemID as usize, 0);
    let mut buf = vec![0u16; len.max(0) as usize + 1];
    SendMessageW(di.hwndItem, LB_GETTEXT, di.itemID as usize, buf.as_mut_ptr() as isize);
    SetBkMode(dc, TRANSPARENT as _);
    let data = di.itemData as isize;
    if data < 0 {
        // 小標題：小字、次要色，靠下
        let of = SelectObject(dc, f.small as _);
        SetTextColor(dc, pl.dim);
        let mut tr_ = rect(r.left + zs(12, d), r.top, r.right, r.bottom - zs(5, d));
        DrawTextW(dc, buf.as_ptr(), len as i32, &mut tr_, DT_LEFT | DT_BOTTOM | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, of);
        return;
    }
    let sel = di.itemState & ODS_SELECTED != 0;
    let inner = rect(r.left + zs(2, d), r.top + zs(if old { 2 } else { 1 }, d), r.right - zs(2, d), r.bottom - zs(if old { 2 } else { 1 }, d));
    if let Some(g) = G::new(dc) {
        if sel {
            g.round_rect(&inner, zs(7, d), argb(pl.sel, 255));
            let inset = zs(if old { 5 } else { 8 }, d);
            let bar = rect(inner.left, inner.top + inset, inner.left + zs(3, d), inner.bottom - inset);
            g.round_rect(&bar, zs(2, d), argb(pl.accent, 255));
        }
        // 用鍵盤移動時看得到焦點在哪
        if di.itemState & ODS_FOCUS != 0 && di.itemState & ODS_NOFOCUSRECT == 0 {
            g.round_outline(&rect(inner.left, inner.top, inner.right - 1, inner.bottom - 1), zs(7, d), argb(pl.accent, 255), 1.0);
        }
    }
    SetTextColor(dc, if sel { pl.text } else { mix(pl.dim, pl.text, 0.35) });
    let mut x = inner.left + zs(14, d);
    // 圖示（只有新版；系統沒有圖示字型時不畫）
    let icon = if old { 0 } else { NAV.get(data as usize).map_or(0, |e| e.icon) };
    if icon != 0 && !f.icon.is_null() {
        let of = SelectObject(dc, f.icon as _);
        let mut ir = rect(inner.left + zs(10, d), inner.top, inner.left + zs(32, d), inner.bottom);
        DrawTextW(dc, [icon].as_ptr(), 1, &mut ir, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(dc, of);
        x = inner.left + zs(40, d);
    }
    let mut tr_ = rect(x, inner.top, inner.right - zs(4, d), inner.bottom);
    DrawTextW(dc, buf.as_ptr(), len as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS);
}

/// 字幕大小直接選的清單（右鍵選單也是這幾個）
fn sub_size_choices() -> Vec<(String, String)> {
    crate::feats::SUB_SIZES.iter().map(|v| (v.to_string(), crate::feats::sub_size_label(*v))).collect()
}

/// 下拉選單裡要選第幾項：值在清單裡就選它（數字 44 和 44.0 算同一個），不在就回傳 None（要用「自訂」那一項）
fn pick_index(values: &[String], value: &str) -> Option<usize> {
    values.iter().position(|v| same(v, value))
}

/// 同一個設定在這一頁有兩個控制項（下拉直接選＋滑桿微調）：其中一個改了，另一個跟著顯示同一個值
fn sync_twins(row: usize) {
    with(|p| {
        let Some((name, value)) = p.rows.get(row).filter(|r| !r.item.key.contains(':')).map(|r| (r.name.clone(), row_value(r))) else { return };
        for (i, r) in p.rows.iter_mut().enumerate() {
            if i == row || r.name != name || r.item.key.contains(':') {
                continue;
            }
            unsafe {
                match r.item.kind {
                    Kind::Slider(min, max, div, unit) => {
                        let v = ((value.parse::<f64>().unwrap_or(min as f64 / div as f64) * div as f64).round() as i32).clamp(min, max);
                        SendMessageW(r.ctrl, TBM_SETPOS, 1, v as isize);
                        // 整條重畫：只畫圓鈕的話，連續換好幾次會在舊的位置留下殘影
                        InvalidateRect(r.ctrl, null(), 1);
                        set_text(r.value_label, &format!("{v}{unit}"));
                    }
                    Kind::Choice(_) | Kind::Dynamic(_) => {
                        let listed = match r.item.kind {
                            Kind::Choice(l) => l.len(),
                            Kind::Dynamic(f) => f().len(),
                            _ => 0,
                        }
                        .min(r.values.len());
                        let sel = match pick_index(&r.values[..listed], &value) {
                            Some(j) => j,
                            None => {
                                // 不在清單裡的值：放在最後的「自訂」那一項（已經有就換掉）
                                if r.values.len() > listed {
                                    SendMessageW(r.ctrl, CB_DELETESTRING, listed, 0);
                                    r.values.truncate(listed);
                                }
                                let t = w(&format!("{}：{}", tr("pf.custom"), value));
                                SendMessageW(r.ctrl, CB_ADDSTRING, 0, t.as_ptr() as isize);
                                r.values.push(value.clone());
                                listed
                            }
                        };
                        SendMessageW(r.ctrl, CB_SETCURSEL, sel, 0);
                    }
                    _ => {}
                }
            }
        }
    });
}

fn on_row_command(h: HWND, row: usize, sub: u32, code: u32) {
    let Some((item, ctrl, color)) = with(|p| p.rows.get(row).map(|r| (r.item, r.ctrl, r.color))).flatten() else { return };
    let idle = item.key.starts_with("idle:");
    let thm = item.key.starts_with("thm:");
    match (item.kind, sub) {
        (Kind::Color | Kind::ColorOpt, 0) => {
            static mut CUSTOM: [COLORREF; 16] = [0xFFFFFF; 16];
            let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
            cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
            cc.hwndOwner = h;
            cc.rgbResult = color;
            cc.lpCustColors = std::ptr::addr_of_mut!(CUSTOM) as *mut COLORREF;
            cc.Flags = CC_RGBINIT | CC_FULLOPEN;
            if unsafe { ChooseColorW(&mut cc) } != 0 {
                with(|p| {
                    if let Some(r) = p.rows.get_mut(row) {
                        r.color = cc.rgbResult;
                        r.has_color = true;
                    }
                });
                unsafe {
                    InvalidateRect(ctrl, null(), 1);
                }
                if idle {
                    idle_apply(row);
                }
                if thm {
                    theme_apply(row);
                }
            }
        }
        // 「預設」：不指定顏色
        (Kind::ColorOpt, 1) => {
            with(|p| {
                if let Some(r) = p.rows.get_mut(row) {
                    r.has_color = false;
                }
            });
            unsafe {
                InvalidateRect(ctrl, null(), 1);
            }
            if idle {
                idle_apply(row);
            }
            if thm {
                theme_apply(row);
            }
        }
        (Kind::Action(cmd), 0) => crate::menu::run(cmd),
        (Kind::Folder, 1) => {
            if let Some(dir) = pick_folder(h, &tr("pf.shot_dir")) {
                set_text(ctrl, &dir);
            }
        }
        // 主題的背景圖：選的圖複製進主題資料夾，設定只記檔名
        (Kind::Image, 1) if thm => {
            if let Some(p) = crate::idlecfg::pick_image_file(h, "ic.pick_bg") {
                if let Some(name) = crate::themeedit::set_background(&p) {
                    set_text(ctrl, &name);
                }
            }
        }
        // 背景圖自己打了完整路徑：和用「…」選的一樣，複製進主題資料夾、設定只記檔名
        (Kind::Image, 0) if thm && code == EN_KILLFOCUS && crate::themeedit::is_path(&get_text(ctrl)) => {
            let path = get_text(ctrl).trim().trim_matches('"').to_string();
            match crate::themeedit::set_background(&path) {
                Some(name) => set_text(ctrl, &name),
                None => {
                    msgbox(h, &crate::lang::trf("te.bg_fail", &[&path]), MB_ICONWARNING);
                }
            }
        }
        // 名稱、背景圖檔名：打完離開輸入框才套用
        (Kind::Text | Kind::Image, 0) if thm && code == EN_KILLFOCUS => theme_apply(row),
        (Kind::Check(..), 0) if thm && code == BN_CLICKED => theme_apply(row),
        (Kind::Dynamic(_) | Kind::Choice(_), 0) if thm && code == CBN_SELCHANGE => theme_apply(row),
        (Kind::Dynamic(_) | Kind::Choice(_), 0) if !idle && code == CBN_SELCHANGE => sync_twins(row),
        (Kind::Image, 1) => {
            if let Some(p) = crate::idlecfg::pick_image_file(h, "ic.pick_logo") {
                set_text(ctrl, &crate::idlecfg::portable_path(&p));
                idle_apply(row);
            }
        }
        // 圖片路徑：打完離開輸入框才套用（打到一半的路徑讀不到圖）
        (Kind::Image, 0) if idle && code == EN_KILLFOCUS => idle_apply(row),
        (Kind::Text, 0) if idle && code == EN_CHANGE => idle_apply(row),
        (Kind::Check(..), 0) if idle && code == BN_CLICKED => idle_apply(row),
        (Kind::Tiles, 0) if idle => idle_apply(row),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_button_choices_match_the_actions_the_player_knows() {
        // 最前面兩項是「照按鍵設定」「不動作」，後面的每個動作播放器都認得，播放器認得的也都列在下拉裡
        assert_eq!(MOUSE_ACTS[0].0, "conf");
        assert_eq!(MOUSE_ACTS[1].0, "none");
        let acts: Vec<&str> = MOUSE_ACTS[2..].iter().map(|(v, _)| *v).collect();
        assert_eq!(acts, crate::input::MOUSE_ACTIONS);
    }

    #[test]
    fn a_value_typed_with_decimals_still_finds_its_preset() {
        let values: Vec<String> = ["28", "36", "44", "52"].iter().map(|v| v.to_string()).collect();
        assert_eq!(pick_index(&values, "44"), Some(2));
        assert_eq!(pick_index(&values, "44.000000"), Some(2));
        // 不在清單裡的大小：沒有對應的項目（畫面上會放進「自訂」）
        assert_eq!(pick_index(&values, "45"), None);
        assert_eq!(pick_index(&values, ""), None);
    }

    #[test]
    fn pages_fit_window() {
        for (key, items) in PAGES {
            assert!(items.len() <= MAX_ROWS, "{key} 有 {} 項，超過一頁的上限 {MAX_ROWS} 項", items.len());
            // 每一項的控制項 ID 佔 4 個，不能撞到別的 ID
            assert!(ROW_BASE + items.len() as u32 * 4 < 0x8000);
        }
    }

    /// 傳統版面：左邊的清單不能捲動，所有分頁要放得下
    #[test]
    fn classic_page_list_fits() {
        assert!(PAGES.len() as i32 * C_NAV_H <= C_NAV_AREA, "分頁有 {} 個，傳統版面左邊的清單放不下", PAGES.len());
    }

    /// 新版：側欄的分類和小標題要放得下
    #[test]
    fn nav_fits_window() {
        let caps = NAV.iter().filter(|e| !e.cap.is_empty()).count() as i32;
        let need = NAV.len() as i32 * NAV_ENTRY_H + caps * NAV_CAP_H;
        assert!(need <= BASE_H - NAV_Y - 8, "側欄要 {need}，放不下");
    }

    /// 每一頁都要掛在側欄的某一個分類底下，而且只掛一次
    #[test]
    fn every_page_is_in_nav() {
        for (key, _) in PAGES {
            let n = NAV.iter().filter(|e| e.pages.contains(key)).count();
            assert_eq!(n, 1, "{key} 在側欄出現 {n} 次");
        }
        for e in NAV {
            assert!(!e.pages.is_empty());
            for k in e.pages {
                assert!(PAGES.iter().any(|(p, _)| p == k), "側欄的 {k} 沒有這一頁");
            }
            assert!(e.pages.len() <= (IDC_TAB_END - IDC_TAB_BASE) as usize);
        }
    }

    /// 卡片的分界要在這一頁的項目範圍裡，而且由小到大
    #[test]
    fn card_breaks_are_valid() {
        for (key, items) in PAGES {
            let b = breaks(key);
            assert!(b.windows(2).all(|w| w[0] < w[1]), "{key} 的卡片分界沒有由小到大");
            assert!(b.iter().all(|i| *i > 0 && *i < items.len()), "{key} 的卡片分界超出範圍（共 {} 項）", items.len());
        }
    }

    #[test]
    fn items_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (key, items) in PAGES {
            for it in items.iter() {
                assert!(seen.insert(it.key), "{} 重複出現（在 {key}）", it.key);
            }
        }
        for k in EXPERIMENTAL {
            assert!(seen.contains(k), "標成實驗性的 {k} 不在任何一頁");
        }
    }

    /// 待機畫面的「顯示」開關要有對應的文字或圖片欄位（兩個是一組一起寫進 idle.ini）
    #[test]
    fn idle_switches_have_fields() {
        let items = PAGES[page_index("pf.page.idle")].1;
        for it in items.iter().filter(|i| i.key.ends_with("_on")) {
            let base = it.key.trim_end_matches("_on");
            assert!(items.iter().any(|i| i.key == base), "{} 沒有對應的 {base}", it.key);
        }
    }
}
