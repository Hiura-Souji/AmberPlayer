//! 螢幕輸出訊號：顯示卡目前送給每個螢幕幾位元（8／10）、什麼格式（RGB／YCbCr），以及螢幕自己說最高支援幾位元（EDID）。
//! - 目前的位元數用 DXGI 的 BitsPerColor：mpv（d3d11）也是看這個數字，大於 8 就自動改用 10 位元畫面，
//!   所以這裡顯示「10 位元」時，播放器不用另外設定。
//! - 每次開「硬體資訊」都重新查（使用者可能剛到顯示卡控制面板改過設定）。
//! - 「輸出動態範圍」（完全／有限）Windows 沒有通用的查詢方式，這裡不顯示。

use crate::lang::{tr, trf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Enc {
    Rgb,
    Ycc444,
    Ycc422,
    Ycc420,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, Default)]
pub struct Output {
    /// 螢幕名稱（查不到時是空的）
    pub name: String,
    /// 目前每個顏色幾位元（0＝查不到）
    pub bits: u32,
    pub enc: Enc,
    /// 螢幕自己說最高支援幾位元（0＝查不到）
    pub max_bits: u32,
    /// 顯示卡廠牌（PCI 廠商代碼）
    pub vendor: u32,
    /// 播放器視窗所在的螢幕
    pub here: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// 已經是 10 位元以上
    On,
    /// 螢幕支援，顯示卡目前只送 8 位元
    CanEnable,
    /// 螢幕本身就是 8 位元
    Monitor8,
    /// 目前 8 位元，螢幕支不支援查不到
    Unknown8,
    /// 連目前幾位元都查不到
    NoInfo,
}

pub fn verdict(bits: u32, max_bits: u32) -> Verdict {
    if bits == 0 {
        Verdict::NoInfo
    } else if bits >= 10 {
        Verdict::On
    } else if max_bits >= 10 {
        Verdict::CanEnable
    } else if max_bits > 0 {
        Verdict::Monitor8
    } else {
        Verdict::Unknown8
    }
}

/// 從 EDID 讀螢幕最高支援的色深（位元）；看不出來回傳 0。
/// 來源：EDID 1.4 的數位輸入欄位、HDMI 的 Deep Color 旗標、HDR 靜態中繼資料（有 HDR 就至少收 10 位元）。
pub fn edid_depth(e: &[u8]) -> u32 {
    if e.len() < 128 || e[..8] != [0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0] {
        return 0;
    }
    let mut d = 0u32;
    if e[18] == 1 && e[19] >= 4 && e[20] & 0x80 != 0 {
        d = match (e[20] >> 4) & 7 {
            1 => 6,
            2 => 8,
            3 => 10,
            4 => 12,
            5 => 14,
            6 => 16,
            _ => 0,
        };
    }
    for b in 1..=(e[126] as usize) {
        let Some(blk) = e.get(b * 128..(b + 1) * 128) else { break };
        // CTA-861 延伸區塊
        if blk[0] != 0x02 {
            continue;
        }
        let end = (blk[2] as usize).min(127);
        let mut i = 4;
        while i < end {
            let (tag, len) = (blk[i] >> 5, (blk[i] & 0x1F) as usize);
            let body = &blk[i + 1..(i + 1 + len).min(128)];
            match tag {
                // HDMI 廠商資料區塊（OUI 00-0C-03）：Deep Color
                3 if body.len() >= 6 && body[..3] == [0x03, 0x0C, 0x00] => {
                    let f = body[5];
                    if f & 0x40 != 0 {
                        d = d.max(16);
                    } else if f & 0x20 != 0 {
                        d = d.max(12);
                    } else if f & 0x10 != 0 {
                        d = d.max(10);
                    }
                }
                // 延伸標籤 6＝HDR 靜態中繼資料
                7 if body.first() == Some(&0x06) => d = d.max(10),
                _ => {}
            }
            i += 1 + len;
        }
    }
    d
}

/// 螢幕裝置路徑（\\?\DISPLAY#BNQ7F6E#5&…#{…}）→ 登錄檔裡放 EDID 的機碼
pub fn edid_key(device_path: &str) -> Option<String> {
    let p: Vec<&str> = device_path.split('#').collect();
    if p.len() < 3 || !p[0].to_ascii_uppercase().ends_with("DISPLAY") || p[1].is_empty() || p[2].is_empty() {
        return None;
    }
    Some(format!("SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\{}\\{}\\Device Parameters", p[1], p[2]))
}

pub fn enc_name(e: Enc) -> &'static str {
    match e {
        Enc::Rgb => "RGB",
        Enc::Ycc444 => "YCbCr 4:4:4",
        Enc::Ycc422 => "YCbCr 4:2:2",
        Enc::Ycc420 => "YCbCr 4:2:0",
        Enc::Unknown => "",
    }
}

/// 「8 位元・RGB」
pub fn signal_text(o: &Output) -> String {
    let b = trf("hwc.out_bits", &[&o.bits.to_string()]);
    match enc_name(o.enc) {
        "" => b,
        n => format!("{b}・{n}"),
    }
}

/// 依顯示卡廠牌的開啟步驟
pub fn how_key(vendor: u32) -> &'static str {
    match vendor {
        0x10DE => "hwc.out_how_nv",
        0x1002 => "hwc.out_how_amd",
        0x8086 => "hwc.out_how_intel",
        _ => "hwc.out_how_other",
    }
}

/// 一個螢幕要顯示的說明：（是否打勾, 結論）＋後面接的說明行
pub fn advice(o: &Output) -> (Option<(bool, String)>, Vec<String>) {
    let mut lines = Vec::new();
    let head = match verdict(o.bits, o.max_bits) {
        Verdict::NoInfo => None,
        Verdict::On => {
            lines.push(tr("hwc.out_fs"));
            Some((true, tr("hwc.out_on")))
        }
        Verdict::CanEnable => {
            lines.push(tr(how_key(o.vendor)));
            lines.push(tr("hwc.out_no10"));
            lines.push(tr("hwc.out_after"));
            Some((false, tr("hwc.out_can")))
        }
        Verdict::Monitor8 => Some((true, tr("hwc.out_mon8"))),
        Verdict::Unknown8 => {
            lines.push(tr(how_key(o.vendor)));
            Some((false, tr("hwc.out_unk")))
        }
    };
    if matches!(o.enc, Enc::Ycc422 | Enc::Ycc420) {
        lines.push(trf("hwc.out_chroma", &[enc_name(o.enc)]));
    }
    (head, lines)
}

// ───────────── 查詢 ─────────────

#[repr(C)]
#[derive(Clone, Copy)]
struct Hdr {
    ty: u32,
    size: u32,
    adapter: windows_sys::Win32::Foundation::LUID,
    id: u32,
}

#[repr(C)]
struct SrcName {
    h: Hdr,
    gdi: [u16; 32],
}

#[repr(C)]
struct TgtName {
    h: Hdr,
    flags: u32,
    tech: u32,
    mfg: u16,
    prod: u16,
    inst: u32,
    friendly: [u16; 64],
    path: [u16; 128],
}

#[repr(C)]
struct AdvColor {
    h: Hdr,
    value: u32,
    enc: u32,
    bits: u32,
}

fn wstr(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]).trim().to_string()
}

/// （GDI 裝置名稱 \\.\DISPLAY1, 螢幕名稱, 裝置路徑, 訊號格式）
fn config_paths() -> Vec<(String, String, String, Enc)> {
    use windows_sys::Win32::Devices::Display::*;
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0u32, 0u32);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0 || np == 0 {
            return out;
        }
        let mut paths: Vec<DISPLAYCONFIG_PATH_INFO> = vec![std::mem::zeroed(); np as usize];
        let mut modes: Vec<DISPLAYCONFIG_MODE_INFO> = vec![std::mem::zeroed(); nm.max(1) as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return out;
        }
        for p in paths.iter().take(np as usize) {
            let mut s: SrcName = std::mem::zeroed();
            s.h = Hdr { ty: 1, size: std::mem::size_of::<SrcName>() as u32, adapter: p.sourceInfo.adapterId, id: p.sourceInfo.id };
            if DisplayConfigGetDeviceInfo(&mut s as *mut _ as *mut DISPLAYCONFIG_DEVICE_INFO_HEADER) != 0 {
                continue;
            }
            let mut t: TgtName = std::mem::zeroed();
            t.h = Hdr { ty: 2, size: std::mem::size_of::<TgtName>() as u32, adapter: p.targetInfo.adapterId, id: p.targetInfo.id };
            let named = DisplayConfigGetDeviceInfo(&mut t as *mut _ as *mut DISPLAYCONFIG_DEVICE_INFO_HEADER) == 0;
            let mut c: AdvColor = std::mem::zeroed();
            c.h = Hdr { ty: 9, size: std::mem::size_of::<AdvColor>() as u32, adapter: p.targetInfo.adapterId, id: p.targetInfo.id };
            let enc = if DisplayConfigGetDeviceInfo(&mut c as *mut _ as *mut DISPLAYCONFIG_DEVICE_INFO_HEADER) == 0 {
                match c.enc {
                    0 => Enc::Rgb,
                    1 => Enc::Ycc444,
                    2 => Enc::Ycc422,
                    3 => Enc::Ycc420,
                    _ => Enc::Unknown,
                }
            } else {
                Enc::Unknown
            };
            let (name, path) = if named { (wstr(&t.friendly), wstr(&t.path)) } else { (String::new(), String::new()) };
            out.push((wstr(&s.gdi), name, path, enc));
        }
    }
    out
}

fn read_edid(device_path: &str) -> Vec<u8> {
    use windows_sys::Win32::System::Registry::*;
    let Some(key) = edid_key(device_path) else { return Vec::new() };
    let (k, v) = (crate::util::w(&key), crate::util::w("EDID"));
    let mut buf = vec![0u8; 1024];
    let mut n = buf.len() as u32;
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, k.as_ptr(), v.as_ptr(), RRF_RT_REG_BINARY, std::ptr::null_mut(), buf.as_mut_ptr() as *mut _, &mut n) };
    if r != 0 {
        return Vec::new();
    }
    buf.truncate(n as usize);
    buf
}

/// 測試用：ini 寫 display_test=目前位元,螢幕最高位元,格式(0~3),廠商代碼（十進位），例如 8,10,0,4318
fn test_output() -> Option<Output> {
    let s = crate::appcfg::ext("display_test", "");
    let v: Vec<u32> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    if v.len() != 4 {
        return None;
    }
    let enc = [Enc::Rgb, Enc::Ycc444, Enc::Ycc422, Enc::Ycc420].get(v[2] as usize).copied().unwrap_or(Enc::Unknown);
    Some(Output { name: "Test Monitor".into(), bits: v[0], enc, max_bits: v[1], vendor: v[3], here: true })
}

/// 目前接著的每個螢幕（播放器所在的排最前面）
pub fn outputs() -> Vec<Output> {
    if let Some(t) = test_output() {
        return vec![t];
    }
    use windows::Win32::Graphics::Dxgi::*;
    let cfg = config_paths();
    let here = unsafe {
        windows_sys::Win32::Graphics::Gdi::MonitorFromWindow(crate::app::hmain(), windows_sys::Win32::Graphics::Gdi::MONITOR_DEFAULTTOPRIMARY) as isize
    };
    let mut v = Vec::new();
    unsafe {
        let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else { return v };
        let mut i = 0;
        while let Ok(a) = f.EnumAdapters1(i) {
            i += 1;
            let Ok(ad) = a.GetDesc1() else { continue };
            let mut j = 0;
            while let Ok(o) = a.EnumOutputs(j) {
                j += 1;
                let Ok(o6) = windows::core::Interface::cast::<IDXGIOutput6>(&o) else { continue };
                let Ok(od) = o6.GetDesc1() else { continue };
                if !od.AttachedToDesktop.as_bool() {
                    continue;
                }
                let gdi = wstr(&od.DeviceName);
                let mut out = Output { bits: od.BitsPerColor, vendor: ad.VendorId, here: od.Monitor.0 as isize == here, ..Default::default() };
                if let Some((_, name, path, enc)) = cfg.iter().find(|c| c.0.eq_ignore_ascii_case(&gdi)) {
                    out.name = name.clone();
                    out.enc = *enc;
                    out.max_bits = edid_depth(&read_edid(path));
                }
                v.push(out);
            }
        }
    }
    v.sort_by_key(|o| !o.here);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_edid(ver: u8, input: u8, ext: u8) -> Vec<u8> {
        let mut e = vec![0u8; 128 * (1 + ext as usize)];
        e[..8].copy_from_slice(&[0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0]);
        e[18] = 1;
        e[19] = ver;
        e[20] = input;
        e[126] = ext;
        e
    }

    #[test]
    fn edid_depth_reads_the_1_4_input_field() {
        // 數位輸入、10 位元（011）
        assert_eq!(edid_depth(&base_edid(4, 0x80 | (3 << 4), 0)), 10);
        assert_eq!(edid_depth(&base_edid(4, 0x80 | (2 << 4), 0)), 8);
        assert_eq!(edid_depth(&base_edid(4, 0x80 | (4 << 4), 0)), 12);
        // 沒寫色深、類比輸入、EDID 1.3（沒有這個欄位）都當查不到
        assert_eq!(edid_depth(&base_edid(4, 0x80, 0)), 0);
        assert_eq!(edid_depth(&base_edid(4, 3 << 4, 0)), 0);
        assert_eq!(edid_depth(&base_edid(3, 0x80 | (3 << 4), 0)), 0);
        // 不是 EDID、太短
        assert_eq!(edid_depth(&[0u8; 128]), 0);
        assert_eq!(edid_depth(&[0, 0xFF, 0xFF]), 0);
    }

    #[test]
    fn edid_depth_reads_hdmi_deep_color_and_hdr() {
        // EDID 1.3＋CTA 延伸：HDMI 廠商區塊 DC_30bit
        let mut e = base_edid(3, 0x80, 1);
        e[128] = 0x02;
        e[129] = 3;
        e[130] = 4 + 7; // 資料區塊到這裡為止
        e[132] = (3 << 5) | 6;
        e[133..139].copy_from_slice(&[0x03, 0x0C, 0x00, 0x10, 0x00, 0x10]);
        assert_eq!(edid_depth(&e), 10);
        e[138] = 0x20; // DC_36bit
        assert_eq!(edid_depth(&e), 12);
        e[138] = 0x00;
        assert_eq!(edid_depth(&e), 0);
        // HDR 靜態中繼資料（延伸標籤 6）
        let mut h = base_edid(4, 0x80 | (2 << 4), 1);
        h[128] = 0x02;
        h[130] = 4 + 4;
        h[132] = (7 << 5) | 3;
        h[133..136].copy_from_slice(&[0x06, 0x05, 0x01]);
        assert_eq!(edid_depth(&h), 10);
        // 延伸區塊被截斷：不當掉，用前面讀到的
        let mut cut = base_edid(4, 0x80 | (3 << 4), 1);
        cut.truncate(200);
        assert_eq!(edid_depth(&cut), 10);
    }

    #[test]
    fn edid_key_from_device_path() {
        assert_eq!(
            edid_key("\\\\?\\DISPLAY#BNQ7F6E#5&2c03a83a&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}").as_deref(),
            Some("SYSTEM\\CurrentControlSet\\Enum\\DISPLAY\\BNQ7F6E\\5&2c03a83a&0&UID4352\\Device Parameters")
        );
        assert_eq!(edid_key(""), None);
        assert_eq!(edid_key("\\\\?\\USB#VID_1#2#{x}"), None);
    }

    #[test]
    fn verdict_covers_every_case() {
        assert_eq!(verdict(0, 10), Verdict::NoInfo);
        assert_eq!(verdict(10, 10), Verdict::On);
        assert_eq!(verdict(12, 0), Verdict::On);
        assert_eq!(verdict(8, 10), Verdict::CanEnable);
        assert_eq!(verdict(8, 8), Verdict::Monitor8);
        assert_eq!(verdict(8, 0), Verdict::Unknown8);
        assert_eq!(verdict(6, 6), Verdict::Monitor8);
    }

    #[test]
    fn advice_picks_steps_by_vendor() {
        assert_eq!(how_key(0x10DE), "hwc.out_how_nv");
        assert_eq!(how_key(0x1002), "hwc.out_how_amd");
        assert_eq!(how_key(0x8086), "hwc.out_how_intel");
        assert_eq!(how_key(0x5333), "hwc.out_how_other");
        // 可以開：結論沒打勾，後面有三行說明
        let o = Output { bits: 8, max_bits: 10, vendor: 0x10DE, enc: Enc::Rgb, ..Default::default() };
        let (head, lines) = advice(&o);
        assert_eq!(head.map(|h| h.0), Some(false));
        assert_eq!(lines.len(), 3);
        // 已經開了：打勾
        let (head, _) = advice(&Output { bits: 10, max_bits: 10, ..Default::default() });
        assert_eq!(head.map(|h| h.0), Some(true));
        // 螢幕只有 8 位元：打勾（不用調），沒有步驟
        let (head, lines) = advice(&Output { bits: 8, max_bits: 8, enc: Enc::Rgb, ..Default::default() });
        assert_eq!((head.map(|h| h.0), lines.len()), (Some(true), 0));
        // 色度抽樣的輸出多一行提醒
        let (_, lines) = advice(&Output { bits: 8, max_bits: 8, enc: Enc::Ycc422, ..Default::default() });
        assert_eq!(lines.len(), 1);
        // 查不到：不顯示結論
        assert!(advice(&Output::default()).0.is_none());
    }
}
