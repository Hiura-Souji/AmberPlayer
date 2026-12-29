//! 簡易偏好設定：像一般播放器一樣用分頁＋勾選框、下拉選單、滑桿設定常用項目。
//! 每個項目對應一個 mpv 選項（寫入 mpv.conf）或琥珀影音自己的設定（AmberPlayer.ini）。
//! 想調整其他 mpv 選項時，按「進階（所有 mpv 選項）…」開啟完整的設定視窗。

use crate::app::{self, hmain, mpv};
use crate::conf::{self, ConfFile};
use crate::lang::{self, tr};
use crate::util::*;
use crate::{appcfg, theme};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{ChooseColorW, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "AmberPlayerPrefs";
const PAGE_CLASS: &str = "AmberPlayerPrefsPage";
const IDC_PAGES: u32 = 700;
const IDC_ADVANCED: u32 = 701;
const IDC_DEFAULTS: u32 = 702;
const IDC_APPLY: u32 = 703;
const ROW_BASE: u32 = 1000;
const TBM_GETPOS: u32 = WM_USER;

#[derive(Clone, Copy)]
enum Kind {
    /// 勾選：（勾選時的值, 不勾時的值）
    Check(&'static str, &'static str),
    /// 下拉：（值, 顯示文字或語言鍵）
    Choice(&'static [(&'static str, &'static str)]),
    /// 動態下拉（主題、語言、線上畫質）
    Dynamic(fn() -> Vec<(String, String)>),
    /// 滑桿：最小, 最大, 除數（1＝整數；100＝顯示百分比、存小數）, 單位
    Slider(i32, i32, i32, &'static str),
    Text,
    Folder,
    Font,
    Color,
    /// 按鈕：執行一個選單指令（檔案關聯、快捷鍵等原本在右鍵選單的功能）
    Action(u32),
}

#[derive(Clone, Copy)]
struct Item {
    /// mpv 選項名稱（多個用 | 分隔，取第一個存在的）；「app:xxx」為琥珀影音設定
    key: &'static str,
    /// 語言鍵：pf.<id> 為名稱、pf.<id>.d 為說明
    id: &'static str,
    kind: Kind,
}

const fn it(key: &'static str, id: &'static str, kind: Kind) -> Item {
    Item { key, id, kind }
}

const AUTOLOAD: &[(&str, &str)] = &[("no", "pf.al.no"), ("exact", "pf.al.exact"), ("fuzzy", "pf.al.fuzzy"), ("all", "pf.al.all")];

/// 一頁不用捲動能放幾項：分頁高 506、每項 62。超過的分頁會出現垂直捲軸（滾輪也能捲）
const VISIBLE_ROWS: usize = 8;
/// 一頁最多放幾項（測試會檢查）：再多就該拆成兩頁
#[cfg(test)]
const MAX_ROWS: usize = 12;

/// 左邊分頁清單的高度、每個分頁名稱的高度：清單不能捲動，分頁太多會看不到最後幾個（測試會檢查）
const NAV_AREA: i32 = 548;
const NAV_H: i32 = 26;
/// 每個項目「名稱」那一行的高度；說明文字緊接在它下面（而且疊在右邊控制項的上層）。
/// 右邊有邊框的控制項（按鈕、顏色鈕）高度不能超過這個值，否則下邊框會被說明文字蓋掉
const NAME_H: i32 = 29;

const PAGES: &[(&str, &[Item])] = &[
    // 順序：一般、播放｜影像、解碼、濾鏡、音訊｜字幕相關｜AI、彈幕｜視窗、外觀、提示、操作｜網路、下載｜設定檔
    (
        "pf.page.general",
        &[
            it("app:lang", "lang", Kind::Dynamic(langs)),
            it("app:single_instance", "single", Kind::Check("yes", "no")),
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
            it("app:font_dirs", "font_dirs", Kind::Text),
        ],
    ),
    (
        "pf.page.substyle",
        &[
            it("sub-font", "sub_font", Kind::Font),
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
            it("app:use_uosc", "use_uosc", Kind::Check("yes", "no")),
            it(
                "app:festival_logo",
                "festival_logo",
                Kind::Choice(&[
                    ("auto", "fest.auto"),
                    ("off", "fest.off"),
                    ("newyear", "fest.newyear"),
                    ("cny", "fest.cny"),
                    ("lantern", "fest.lantern"),
                    ("valentine", "fest.valentine"),
                    ("dragonboat", "fest.dragonboat"),
                    ("midautumn", "fest.midautumn"),
                    ("halloween", "fest.halloween"),
                    ("xmas", "fest.xmas"),
                ]),
            ),
            it("act:idle", "idle_cfg", Kind::Action(crate::menu::ID_IC_EDIT)),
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
        ],
    ),
    (
        "pf.page.control",
        &[
            it("app:wheel_mode", "wheel", Kind::Choice(&[("volume", "mo.wheel_volume"), ("seek", "mo.wheel_seek"), ("none", "mo.wheel_none")])),
            it("app:gestures", "gestures", Kind::Check("yes", "no")),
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
    initial: String,
}

struct P {
    win: HWND,
    pages: HWND,
    title: HWND,
    font: HFONT,
    bold: HFONT,
    small: HFONT,
    page: usize,
    /// 目前頁面建立的子視窗（換頁時刪除）
    owned: Vec<HWND>,
    descs: Vec<HWND>,
    rows: Vec<Row>,
    /// 目前分頁的容器
    panel: HWND,
    conf: ConfFile,
    brush: HBRUSH,
}

thread_local! {
    static ST: RefCell<Option<P>> = const { RefCell::new(None) };
}

static HWND_PREFS: AtomicIsize = AtomicIsize::new(0);
/// 版面的放大比例（%）。「介面大小」調大時字會變大，欄位、列高、視窗也要跟著放大，
/// 不然文字會被切掉；但最多放大到螢幕工作區放得下為止。開啟視窗時決定。
static ZOOM: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(100);

fn zoom() -> i32 {
    ZOOM.load(Ordering::Relaxed)
}

/// 版面尺寸：DPI 縮放再乘上 zoom()
fn zs(v: i32, dpi: u32) -> i32 {
    sc(v * zoom() / 100, dpi)
}

/// 字型：實際大小＝px × zoom()。make_font 會自己乘上「介面大小」，
/// 放大時先除回來，才不會在視窗放不下、zoom 比介面大小小的時候字比欄位大
fn zfont(px: i32, dpi: u32, face: &str) -> HFONT {
    let scale = ui_font().1.max(70);
    make_font(if scale > 100 { px * zoom() / scale } else { px }, dpi, face)
}

/// 依「介面大小」和螢幕工作區決定放大比例；回傳工作區（放大時用來把視窗擺在裡面）
unsafe fn pick_zoom(d: u32, style: u32) -> RECT {
    let mut mi: MONITORINFO = std::mem::zeroed();
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(hmain(), MONITOR_DEFAULTTONEAREST), &mut mi);
    let work = mi.rcWork;
    let mut z = ui_font().1.clamp(100, 200);
    if z > 100 {
        // 視窗外框不跟著放大，先扣掉再算放得下幾 %
        let mut nc = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        AdjustWindowRectExForDpi(&mut nc, style, 0, 0, d);
        let (ncw, nch) = (nc.right - nc.left, nc.bottom - nc.top);
        let fit_w = (work.right - work.left - ncw) * 100 / sc(BASE_W, d).max(1);
        let fit_h = (work.bottom - work.top - nch) * 100 / sc(BASE_H, d).max(1);
        z = z.min(fit_w).min(fit_h).max(100);
    }
    ZOOM.store(z, Ordering::Relaxed);
    work
}

/// 偏好設定視窗（100% 時）的內容大小
const BASE_W: i32 = 840;
const BASE_H: i32 = 620;

pub fn hwnd() -> HWND {
    HWND_PREFS.load(Ordering::Relaxed) as HWND
}

fn with<R>(f: impl FnOnce(&mut P) -> R) -> Option<R> {
    ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.as_mut().map(f)))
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
}

/// 分頁目前的捲動位置、最大位置
unsafe fn page_pos(h: HWND) -> (i32, i32) {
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
    let (top, bottom) = (r.top - zs(4, d), r.top + zs(62, d));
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

/// 分頁容器：控制項的通知轉給偏好設定視窗處理
unsafe extern "system" fn page_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        // 分頁自己的捲軸（lp＝0；滑桿的通知 lp 是滑桿的視窗，照舊轉給偏好設定視窗）
        WM_VSCROLL if lp == 0 => {
            let row = zs(62, dpi_of(h));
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
            page_scroll_to(h, pos - delta * zs(62, dpi_of(h)) / 120);
            0
        }
        WM_COMMAND | WM_HSCROLL | WM_VSCROLL | WM_DRAWITEM | WM_NOTIFY | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => SendMessageW(GetParent(h), msg, wp, lp),
        WM_ERASEBKGND => {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(h, &mut rc);
            FillRect(wp as HDC, &rc, crate::skin::bg_brush());
            1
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

pub fn open() {
    open_page(0);
}

/// 開啟指定分頁（語言鍵，例如 pf.page.sub2）；已開啟時切到該頁
pub fn open_named(key: &str) {
    let Some(i) = PAGES.iter().position(|(k, _)| *k == key) else { return open() };
    if !hwnd().is_null() {
        apply_page();
        build_page(i);
        if let Some(lb) = with(|p| p.pages) {
            unsafe {
                SendMessageW(lb, LB_SETCURSEL, i, 0);
            }
        }
    }
    open_page(i);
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
        let d = dpi_of(hmain());
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let work = pick_zoom(d, style);
        let s = |v: i32| zs(v, d);
        let mut rc = RECT { left: 0, top: 0, right: s(BASE_W), bottom: s(BASE_H) };
        AdjustWindowRectExForDpi(&mut rc, style, 0, 0, d);
        // 放大後視窗比較大，直接擺在工作區正中間，不會有一部分跑到螢幕外
        let (ww, wh) = (rc.right - rc.left, rc.bottom - rc.top);
        let (wx, wy) = if zoom() > 100 { ((work.left + work.right - ww) / 2, ((work.top + work.bottom - wh) / 2).max(work.top)) } else { (CW_USEDEFAULT, CW_USEDEFAULT) };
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
        let bold = zfont(20, d, face);
        let small = zfont(12, d, face);
        let pages = create_ctrl(
            win,
            "LISTBOX",
            "",
            WS_TABSTOP | (LBS_NOTIFY as u32) | (LBS_NOINTEGRALHEIGHT as u32) | (LBS_OWNERDRAWFIXED as u32) | (LBS_HASSTRINGS as u32),
            0,
            IDC_PAGES,
            font,
        );
        MoveWindow(pages, s(12), s(12), s(160), s(NAV_AREA), 0);
        SendMessageW(pages, LB_SETITEMHEIGHT, 0, s(NAV_H) as isize);
        for (k, _) in PAGES {
            let t = w(&tr(k));
            SendMessageW(pages, LB_ADDSTRING, 0, t.as_ptr() as isize);
        }
        let title = create_ctrl(win, "STATIC", "", 0x80, 0, 0, bold);
        MoveWindow(title, s(196), s(14), s(620), s(34), 0);
        let btn = |text: &str, id: u32, x: i32, wdt: i32, def: bool| {
            let b = create_ctrl(win, "BUTTON", text, WS_TABSTOP | if def { BS_DEFPUSHBUTTON as u32 } else { BS_PUSHBUTTON as u32 }, 0, id, font);
            MoveWindow(b, s(x), s(576), s(wdt), s(32), 0);
        };
        btn(&tr("pf.advanced"), IDC_ADVANCED, 12, 210, false);
        btn(&tr("pf.defaults"), IDC_DEFAULTS, 232, 130, false);
        btn(&tr("pf.ok"), 1, 528, 96, true);
        btn(&tr("pf.cancel"), 2, 630, 96, false);
        btn(&tr("pf.apply"), IDC_APPLY, 732, 96, false);
        let brush = CreateSolidBrush(GetSysColor(COLOR_WINDOW));
        let conf = ConfFile::load(conf::mpv_conf_path());
        ST.with(|c| {
            *c.borrow_mut() = Some(P {
                win,
                pages,
                title,
                font,
                bold,
                small,
                page,
                owned: Vec::new(),
                descs: Vec::new(),
                rows: Vec::new(),
                panel: null_mut(),
                conf,
                brush,
            })
        });
        SendMessageW(pages, LB_SETCURSEL, page, 0);
        build_page(page);
        crate::skin::apply(win);
        crate::skin::show_ready(win);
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
        "show_bar" => yn(c.show_bar),
        "bar_float" => yn(c.bar_float),
        "proxy" => c.proxy.clone(),
        "builtin_thumbs" => yn(c.builtin_thumbs),
        "prefer_external_sub" => yn(c.prefer_external_sub),
        "prefer_external_audio" => yn(c.prefer_external_audio),
        "afx_voice" => yn(crate::audiofx::voice_on()),
        "sub2_auto" => yn(c.sub2_auto),
        "font_autoload" => yn(c.font_autoload),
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
        "wheel_mode" => crate::more::wheel_mode(),
        "gestures" => yn(crate::input::gestures_on()),
        "hold_speed" => yn(crate::input::hold_on()),
        "pause_min" => yn(crate::feats::pause_minimize_on()),
        "festival_logo" => crate::festival::mode(),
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
        "fmt_badge" => crate::badge::mode(),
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

fn build_page(page: usize) {
    // 借用狀態時不能呼叫會同步重畫的 API（WM_CTLCOLORSTATIC 會再進來借用），先把要刪的視窗取出
    let Some((win, font, small, title, old_panel)) = with(|p| {
        p.descs.clear();
        p.rows.clear();
        p.owned.clear();
        p.page = page;
        (p.win, p.font, p.small, p.title, p.panel)
    }) else {
        return;
    };
    // 新的一頁先建在隱藏的容器裡，全部畫好後再一次換上，不會一個一個冒出來
    let d0 = dpi_of(win);
    let (ox, oy) = (zs(184, d0), zs(56, d0));
    // 項目比一頁放得下的多：分頁加上垂直捲軸
    let n_rows = PAGES[page].1.len();
    let scroll = n_rows > VISIBLE_ROWS;
    let panel = unsafe {
        let style = if scroll { WS_CLIPCHILDREN | WS_VSCROLL } else { WS_CLIPCHILDREN };
        let p = create_ctrl(win, PAGE_CLASS, "", style, WS_EX_CONTROLPARENT | WS_EX_COMPOSITED, 0, font);
        ShowWindow(p, SW_HIDE);
        MoveWindow(p, ox, oy, zs(650, d0), zs(506, d0), 0);
        p
    };
    let d = dpi_of(win);
    let s = |v: i32| zs(v, d);
    // 有捲軸時右邊讓出捲軸的寬度
    let sb = if scroll { (unsafe { GetSystemMetrics(SM_CXVSCROLL) }) + s(6) } else { 0 };
    let mut owned = Vec::new();
    let mut descs = Vec::new();
    let mut rows = Vec::new();
    for (i, item) in PAGES[page].1.iter().enumerate() {
        let name = if item.key.starts_with("app:") { item.key.to_string() } else { resolve(item.key) };
        let initial = ST.with(|c| c.borrow().as_ref().map(|p| current(p, &name)).unwrap_or_default());
        let y = s(60 + i as i32 * 62);
        let id = ROW_BASE + i as u32 * 4;
        unsafe {
            let lbl = create_ctrl(panel, "STATIC", &tr(&format!("pf.{}", item.id)), 0x80 | 0x200, 0, 0, font);
            MoveWindow(lbl, s(196) - ox, y - oy, s(280), s(NAME_H), 0);
            let desc = create_ctrl(panel, "STATIC", &tr(&format!("pf.{}.d", item.id)), 0x80, 0, 0, small);
            MoveWindow(desc, s(196) - ox, y + s(NAME_H) - oy, s(624) - sb, s(33), 0);
            owned.push(lbl);
            owned.push(desc);
            descs.push(desc);
            let (cx, cw) = (s(490), s(330) - sb);
            let mut row = Row { item: *item, name: name.clone(), ctrl: null_mut(), value_label: null_mut(), values: Vec::new(), color: 0, initial: initial.clone() };
            match item.kind {
                Kind::Check(on, _) => {
                    let c = create_ctrl(panel, "BUTTON", &tr("pf.enable"), WS_TABSTOP | BS_AUTOCHECKBOX as u32, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw, s(30), 0);
                    let checked = same(&initial, on) || (on == "inf" && initial != "no" && !initial.is_empty());
                    SendMessageW(c, BM_SETCHECK, if checked { BST_CHECKED as usize } else { 0 }, 0);
                    row.ctrl = c;
                }
                Kind::Choice(_) | Kind::Dynamic(_) => {
                    let list: Vec<(String, String)> = match item.kind {
                        Kind::Choice(l) => l.iter().map(|(v, k)| (v.to_string(), tr(k))).collect(),
                        Kind::Dynamic(f) => f(),
                        _ => Vec::new(),
                    };
                    let c = create_ctrl(panel, "COMBOBOX", "", WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw, s(320), 0);
                    let mut sel = None;
                    for (j, (v, label)) in list.iter().enumerate() {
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
                    let c = create_ctrl(panel, "msctls_trackbar32", "", WS_TABSTOP | TBS_NOTICKS, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw - s(60), s(30), 0);
                    SendMessageW(c, TBM_SETRANGEMIN, 0, min as isize);
                    SendMessageW(c, TBM_SETRANGEMAX, 0, max as isize);
                    SendMessageW(c, TBM_SETPAGESIZE, 0, ((max - min) / 10).max(1) as isize);
                    SendMessageW(c, TBM_SETPOS, 1, v.clamp(min, max) as isize);
                    let vl = create_ctrl(panel, "STATIC", &format!("{}{unit}", v.clamp(min, max)), 0x80 | 0x200 | 2, 0, 0, font);
                    MoveWindow(vl, cx + cw - s(60) - ox, y - oy, s(60), s(30), 0);
                    owned.push(vl);
                    row.ctrl = c;
                    row.value_label = vl;
                }
                Kind::Text => {
                    let c = create_ctrl(panel, "EDIT", &initial, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw, s(28), 0);
                    row.ctrl = c;
                }
                Kind::Folder => {
                    let c = create_ctrl(panel, "EDIT", &initial, WS_TABSTOP | ES_AUTOHSCROLL as u32, WS_EX_CLIENTEDGE, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw - s(44), s(28), 0);
                    let b = create_ctrl(panel, "BUTTON", "…", WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id + 1, font);
                    MoveWindow(b, cx + cw - s(40) - ox, y - oy, s(40), s(28), 0);
                    owned.push(b);
                    row.ctrl = c;
                }
                Kind::Font => {
                    let c = create_ctrl(panel, "COMBOBOX", &initial, WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32 | CBS_SORT as u32, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw, s(360), 0);
                    for f in font_names() {
                        let t = w(&f);
                        SendMessageW(c, CB_ADDSTRING, 0, t.as_ptr() as isize);
                    }
                    set_text(c, &initial);
                    row.ctrl = c;
                }
                Kind::Action(_) => {
                    let c = create_ctrl(panel, "BUTTON", &tr(&format!("pf.{}.b", item.id)), WS_TABSTOP | BS_PUSHBUTTON as u32, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, cw, s(NAME_H), 0);
                    row.ctrl = c;
                }
                Kind::Color => {
                    let c = create_ctrl(panel, "BUTTON", "", WS_TABSTOP | BS_OWNERDRAW as u32, 0, id, font);
                    MoveWindow(c, cx - ox, y - oy, s(150), s(NAME_H), 0);
                    row.color = parse_color(&initial);
                    row.ctrl = c;
                }
            }
            owned.push(row.ctrl);
            rows.push(row);
        }
    }
    with(|p| {
        p.owned = owned;
        p.descs = descs;
        p.rows = rows;
        p.panel = panel;
    });
    unsafe {
        crate::skin::apply(panel);
        if scroll {
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(panel, &mut rc);
            let si = SCROLLINFO {
                cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMin: 0,
                nMax: s(60 + n_rows as i32 * 62) - oy + s(6) - 1,
                nPage: rc.bottom.max(1) as u32,
                nPos: 0,
                nTrackPos: 0,
            };
            SetScrollInfo(panel, SB_VERT, &si, 1);
            crate::skin::theme_scrollbars(panel);
            // 滾輪交給分頁捲動（不要改到下拉選單、滑桿的值）；用 Tab 移到畫面外的項目時自動捲過去
            let ctrls: Vec<HWND> = with(|p| p.rows.iter().map(|r| r.ctrl).collect()).unwrap_or_default();
            for c in ctrls {
                if !c.is_null() {
                    windows_sys::Win32::UI::Shell::SetWindowSubclass(c, Some(row_sub), 91, 0);
                }
            }
        }
        set_text(title, &tr(PAGES[page].0));
        SetWindowPos(panel, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE);
        RedrawWindow(panel, null(), null_mut(), RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        if !old_panel.is_null() {
            DestroyWindow(old_panel);
        }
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
            Kind::Text | Kind::Folder | Kind::Font => get_text(r.ctrl).trim().to_string(),
            Kind::Color => color_str(r.color),
            Kind::Action(_) => r.initial.clone(),
        }
    }
}

/// 把目前頁面的變更套用到 mpv／琥珀影音並寫入設定檔
fn apply_page() {
    let changes: Vec<(String, String, Item)> = with(|p| {
        p.rows
            .iter()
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
    let mut errors = Vec::new();
    let mut reopen = false;
    for (name, v, _) in &changes {
        if let Some(k) = name.strip_prefix("app:") {
            match k {
                k if k.starts_with("dl_") => appcfg::set_ext(k, v.trim()),
                "single_instance" => appcfg::update(|c| c.single_instance = v == "yes"),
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
                "use_uosc" => {
                    appcfg::set_ext("use_uosc", v);
                    msgbox(hwnd(), &tr("ui.restart"), MB_ICONINFORMATION);
                }
                "wheel_mode" => appcfg::set_ext("wheel_mode", v),
                "gestures" => appcfg::set_ext("gestures", v),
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
                "fmt_badge" => crate::badge::set_mode(v),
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
        with(|p| p.conf.set(name, v));
    }
    if mpv_changed {
        if let Some(Err(e)) = with(|p| p.conf.save()) {
            errors.push(e.to_string());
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
        // 換語言後重建視窗，讓文字跟著換
        let page = with(|p| p.page).unwrap_or(0);
        close();
        open_page(page);
    }
}

/// 本頁恢復預設：從 mpv.conf 移除，並套用 mpv 的預設值
fn reset_page() {
    let names: Vec<String> = with(|p| p.rows.iter().filter(|r| !r.name.starts_with("app:") && !r.name.starts_with("act:")).map(|r| r.name.clone()).collect()).unwrap_or_default();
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
    let page = with(|p| p.page).unwrap_or(0);
    build_page(page);
}

unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = loword(wp);
            let code = hiword(wp);
            match id {
                IDC_PAGES if code == LBN_SELCHANGE => {
                    let sel = with(|p| SendMessageW(p.pages, LB_GETCURSEL, 0, 0)).unwrap_or(-1);
                    if let Ok(i) = usize::try_from(sel) {
                        // 換頁前先保留這一頁的修改
                        apply_page();
                        build_page(i);
                    }
                }
                IDC_ADVANCED => crate::settings::open(),
                IDC_DEFAULTS => {
                    if msgbox(h, &tr("pf.defaults_q"), MB_OKCANCEL | MB_ICONQUESTION) == IDOK {
                        reset_page();
                    }
                }
                IDC_APPLY => apply_page(),
                1 => {
                    apply_page();
                    close();
                }
                2 => close(),
                _ if id >= ROW_BASE => {
                    let row = ((id - ROW_BASE) / 4) as usize;
                    let sub = (id - ROW_BASE) % 4;
                    on_row_command(h, row, sub);
                }
                _ => {}
            }
            0
        }
        WM_HSCROLL => {
            let ctl = lp as HWND;
            with(|p| {
                if let Some(r) = p.rows.iter().find(|r| r.ctrl == ctl) {
                    if let Kind::Slider(_, _, _, unit) = r.item.kind {
                        let v = SendMessageW(ctl, TBM_GETPOS, 0, 0);
                        set_text(r.value_label, &format!("{v}{unit}"));
                    }
                }
            });
            0
        }
        WM_DRAWITEM if (*(lp as *const DRAWITEMSTRUCT)).CtlID == IDC_PAGES => {
            draw_page_item(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_DRAWITEM => {
            let di = &*(lp as *const DRAWITEMSTRUCT);
            let color = with(|p| p.rows.iter().find(|r| r.ctrl == di.hwndItem).map(|r| r.color)).flatten();
            if let Some(c) = color {
                let dc = di.hDC;
                let r = di.rcItem;
                let pl = crate::skin::pal();
                let (fill_c, line_c) = if di.itemState & ODS_SELECTED != 0 { (pl.sel, pl.accent) } else { (pl.ctl, pl.line) };
                let bb = CreateSolidBrush(fill_c);
                FillRect(dc, &r, bb);
                DeleteObject(bb as _);
                let lb = CreateSolidBrush(line_c);
                FrameRect(dc, &r, lb);
                DeleteObject(lb as _);
                let d = dpi_of(h);
                let sw = rect(r.left + zs(8, d), r.top + zs(6, d), r.left + zs(36, d), r.bottom - zs(6, d));
                let b = CreateSolidBrush(c);
                FillRect(dc, &sw, b);
                DeleteObject(b as _);
                FrameRect(dc, &sw, GetStockObject(GRAY_BRUSH) as HBRUSH);
                let mut tr_ = rect(sw.right + zs(8, d), r.top, r.right - zs(4, d), r.bottom);
                SetBkMode(dc, TRANSPARENT as _);
                SetTextColor(dc, crate::skin::pal().text);
                let t: Vec<u16> = color_str(c).encode_utf16().collect();
                if !t.is_empty() {
                    DrawTextW(dc, t.as_ptr(), t.len() as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
                }
                if di.itemState & ODS_FOCUS != 0 {
                    let mut fr = r;
                    InflateRect(&mut fr, -zs(4, d), -zs(4, d));
                    DrawFocusRect(dc, &fr);
                }
            }
            1
        }
        // 左側分頁清單的空白處和背景同色
        WM_CTLCOLORLISTBOX if with(|p| p.pages == lp as HWND).unwrap_or(false) => crate::skin::bg_brush() as LRESULT,
        WM_CTLCOLORSTATIC => {
            // 說明文字用次要色，其他交給 skin
            let r = crate::skin::handle(h, msg, wp, lp).unwrap_or(0);
            let is_desc = with(|p| p.descs.contains(&(lp as HWND))).unwrap_or(false);
            if is_desc {
                SetTextColor(wp as HDC, crate::skin::pal().dim);
            }
            r
        }
        _ if crate::skin::handle(h, msg, wp, lp).is_some() => crate::skin::handle(h, msg, wp, lp).unwrap_or(0),
        WM_CLOSE => {
            close();
            0
        }
        WM_DESTROY => {
            HWND_PREFS.store(0, Ordering::Relaxed);
            if let Some(p) = ST.with(|c| c.try_borrow_mut().ok().and_then(|mut g| g.take())) {
                for f in [p.font, p.bold, p.small] {
                    DeleteObject(f as _);
                }
                DeleteObject(p.brush as _);
            }
            SetForegroundWindow(hmain());
            0
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// 左側分頁清單：選取項目用圓角強調色
unsafe fn draw_page_item(di: &DRAWITEMSTRUCT) {
    if di.itemID == u32::MAX {
        return;
    }
    let pl = crate::skin::pal();
    let dc = di.hDC;
    let r = di.rcItem;
    let bg = CreateSolidBrush(pl.bg);
    FillRect(dc, &r, bg);
    DeleteObject(bg as _);
    let d = dpi_of(di.hwndItem);
    let sel = di.itemState & ODS_SELECTED != 0;
    let inner = rect(r.left + zs(2, d), r.top + zs(2, d), r.right - zs(2, d), r.bottom - zs(2, d));
    if sel {
        if let Some(g) = crate::gfx::G::new(dc) {
            g.round_rect(&inner, zs(6, d), crate::gfx::argb(pl.sel, 255));
            let bar = rect(inner.left, inner.top + zs(8, d), inner.left + zs(3, d), inner.bottom - zs(8, d));
            g.round_rect(&bar, zs(2, d), crate::gfx::argb(pl.accent, 255));
        }
    }
    let len = SendMessageW(di.hwndItem, LB_GETTEXTLEN, di.itemID as usize, 0);
    let mut buf = vec![0u16; len.max(0) as usize + 1];
    SendMessageW(di.hwndItem, LB_GETTEXT, di.itemID as usize, buf.as_mut_ptr() as isize);
    let mut tr_ = rect(inner.left + zs(14, d), inner.top, inner.right, inner.bottom);
    SetBkMode(dc, TRANSPARENT as _);
    SetTextColor(dc, if sel { pl.text } else { pl.dim });
    DrawTextW(dc, buf.as_ptr(), len as i32, &mut tr_, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
}

fn on_row_command(h: HWND, row: usize, sub: u32) {
    let Some((kind, ctrl, color)) = with(|p| p.rows.get(row).map(|r| (r.item.kind, r.ctrl, r.color))).flatten() else { return };
    match (kind, sub) {
        (Kind::Color, 0) => {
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
                    }
                });
                unsafe {
                    InvalidateRect(ctrl, null(), 1);
                }
            }
        }
        (Kind::Action(cmd), 0) => crate::menu::run(cmd),
        (Kind::Folder, 1) => {
            if let Some(dir) = pick_folder(h, &tr("pf.shot_dir")) {
                set_text(ctrl, &dir);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_fit_window() {
        for (key, items) in PAGES {
            assert!(items.len() <= MAX_ROWS, "{key} 有 {} 項，超過一頁的上限 {MAX_ROWS} 項（超過 {VISIBLE_ROWS} 項會出現捲軸）", items.len());
        }
    }

    #[test]
    fn page_list_fits_window() {
        assert!(PAGES.len() as i32 * NAV_H <= NAV_AREA, "分頁有 {} 個，左邊的清單放不下", PAGES.len());
    }

    #[test]
    fn items_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for (key, items) in PAGES {
            for it in items.iter() {
                assert!(seen.insert(it.key), "{} 重複出現（在 {key}）", it.key);
            }
        }
    }
}
