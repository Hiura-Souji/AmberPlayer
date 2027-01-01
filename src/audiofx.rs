//! 聲音加強：解決「整體太小聲」「人聲太小、配樂太大」。
//! - 人聲加強：多聲道（5.1／7.1）片源把對白所在的中置聲道加重後再混成雙聲道；
//!   雙聲道片源用 FFmpeg 的 dialoguenhance（抽出中間的人聲加強）；單聲道只做語音頻段 EQ。
//! - 音量平衡：dynaudnorm 動態調整，小聲的地方放大、大聲的地方壓低（夜間模式）。
//!
//! 兩者串成一個 @rsfx 濾鏡（人聲在前），聲道數改變時自動重建。設定存在 AmberPlayer.ini 的 audio_fx=。

use crate::app::mpv;
use crate::appcfg;
use crate::lang::tr;
use std::sync::atomic::{AtomicI64, Ordering};

const LABEL: &str = "@rsfx";
static LAST_CH: AtomicI64 = AtomicI64::new(-1);

/// 情境模式暫時覆蓋（不寫進設定）：0＝照設定、1＝關、2＝開
static SCENE_VOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
static SCENE_NORM: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn ov(a: &std::sync::atomic::AtomicU8, saved: bool) -> bool {
    match a.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => saved,
    }
}

/// 情境模式用：None＝照使用者設定
pub fn set_scene(voice: Option<bool>, norm: Option<bool>) {
    let enc = |v: Option<bool>| match v {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    };
    SCENE_VOICE.store(enc(voice), Ordering::Relaxed);
    SCENE_NORM.store(enc(norm), Ordering::Relaxed);
    apply();
}

fn saved_voice() -> bool {
    appcfg::get().audio_fx.split(',').any(|s| s == "voice")
}

fn saved_norm() -> bool {
    appcfg::get().audio_fx.split(',').any(|s| s == "norm")
}

pub fn voice_on() -> bool {
    ov(&SCENE_VOICE, saved_voice())
}

pub fn norm_on() -> bool {
    ov(&SCENE_NORM, saved_norm())
}

fn save(voice: bool, norm: bool) {
    let mut v = Vec::new();
    if voice {
        v.push("voice");
    }
    if norm {
        v.push("norm");
    }
    let s = v.join(",");
    appcfg::update(|c| c.audio_fx = s);
}

fn chain(ch: i64) -> Vec<&'static str> {
    let mut c = Vec::new();
    if voice_on() {
        if ch > 2 {
            // 先統一成 5.1（7.1 的側後聲道會併入），中置聲道（對白）加重、低音聲道減輕，正規化避免爆音
            c.push("aformat=channel_layouts=5.1");
            c.push("pan=stereo|FL<1.0*FL+1.6*FC+0.6*BL+0.3*LFE|FR<1.0*FR+1.6*FC+0.6*BR+0.3*LFE");
        } else if ch == 2 {
            c.push("dialoguenhance=original=0.6:enhance=2:voice=4");
        }
        // 語音頻段（約 1～4 kHz）稍微拉高，低頻轟隆聲稍微降低
        c.push("equalizer=f=2500:t=o:w=1.5:g=4");
        c.push("equalizer=f=120:t=o:w=1:g=-3");
    }
    if norm_on() {
        c.push("dynaudnorm=f=250:g=15:p=0.9:m=10:s=8");
    }
    c
}

/// 重新套用（設定改變、聲道數改變時）
pub fn apply() {
    // 重建濾鏡時 audio-params 會短暫無值，所以沿用上次知道的聲道數
    let ch = mpv().get_i64("audio-params/channel-count").filter(|c| *c > 0).unwrap_or_else(|| LAST_CH.load(Ordering::Relaxed).max(2));
    apply_ch(ch);
}

fn apply_ch(ch: i64) {
    let m = mpv();
    LAST_CH.store(ch, Ordering::Relaxed);
    // 非同步：重建濾鏡時不卡住介面（mpv 依序處理）
    // 沒有掛著就不用移除（移除不存在的濾鏡，mpv 會在主控台印一行找不到的錯誤訊息）
    if crate::hpeq::has_af(LABEL) {
        m.command_async(&["af", "remove", LABEL]);
    }
    let c = chain(ch);
    if !c.is_empty() {
        m.command_async(&["af", "add", &format!("{LABEL}:lavfi=[{}]", c.join(","))]);
    }
}

/// audio-params/channel-count 改變時（app.rs 的 on_prop）
pub fn on_channels(ch: i64) {
    if ch <= 0 || ch == LAST_CH.load(Ordering::Relaxed) {
        return;
    }
    if voice_on() {
        apply_ch(ch);
    } else {
        LAST_CH.store(ch, Ordering::Relaxed);
    }
}

pub fn toggle_voice() {
    let on = !voice_on();
    SCENE_VOICE.store(0, Ordering::Relaxed);
    save(on, saved_norm());
    apply();
    mpv().cmd(&["show-text", &tr(if on { "afx.voice_on" } else { "afx.voice_off" })]);
}

pub fn toggle_norm() {
    let on = !norm_on();
    SCENE_NORM.store(0, Ordering::Relaxed);
    save(saved_voice(), on);
    apply();
    mpv().cmd(&["show-text", &tr(if on { "afx.norm_on" } else { "afx.norm_off" })]);
}
