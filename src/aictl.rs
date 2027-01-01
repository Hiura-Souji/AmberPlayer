//! AI 操作接口：讓 AI 助理（Claude、Codex、Gemini 這類支援 MCP 的用戶端）直接操作播放器——
//! 問現在播什麼、播放暫停、跳到某個時間、開檔或網址、排播放清單、換音軌字幕、執行選單裡的功能。
//!
//! 兩個部分：
//! - 播放器這一邊：設定打開時（預設關）開一個只限本機的具名管道，收「工具名稱＋參數」，在主執行緒執行後回傳文字。
//! - `AmberPlayer.exe --mcp`：AI 用戶端啟動的橋接程式，用標準輸入輸出講 MCP（JSON-RPC），把每次工具呼叫轉給上面的管道。
//!
//! 能做的事是固定的一份清單，沒有「直接送 mpv 指令」這種後門：
//! 每個動作都走和選單、快捷鍵一樣的路，所以動畫瘋不能下載、速度上限、受保護串流的限制照樣有效。

use crate::app::mpv;
use crate::json::Json;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

const PIPE: &str = r"\\.\pipe\AmberPlayer.ai";
/// 主視窗收到這個訊息就執行排著的那一個請求（wParam＝請求編號）
pub const WM_AI_RUN: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 96;
/// 一個請求最多等主執行緒多久
const WAIT_MS: u64 = 8000;
/// 這些選單指令不給 AI 執行：清除記錄、清除快取、整理設定檔這類刪東西的
const DENY: &[u32] = &[crate::menu::ID_RECENT_CLEAR, crate::menu::ID_BM_CLEAR, crate::menu::ID_CLEANUP, crate::menu::ID_CLEAN_CONF, crate::menu::ID_PL_CLEAR, crate::menu::ID_IC_RESET, crate::menu::ID_IC_BG_CLEAR];

/// 設定：AI 操作接口（預設關）
pub fn enabled() -> bool {
    crate::appcfg::ext_on("ai_control", false)
}

// ───────────── JSON 輸出 ─────────────

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// 把解析出來的 JSON 原樣寫回去（回覆裡要帶回對方給的 id）
pub fn dump(j: &Json) -> String {
    match j {
        Json::Null => "null".into(),
        Json::Bool(b) => b.to_string(),
        Json::Num(n) if n.fract() == 0.0 && n.abs() < 9e15 => format!("{}", *n as i64),
        Json::Num(n) => n.to_string(),
        Json::Str(s) => esc(s),
        Json::Arr(a) => format!("[{}]", a.iter().map(dump).collect::<Vec<_>>().join(",")),
        Json::Obj(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}:{}", esc(k), dump(v))).collect::<Vec<_>>().join(",")),
    }
}

// ───────────── 工具清單 ─────────────

struct Tool {
    name: &'static str,
    desc: &'static str,
    /// JSON Schema 的 properties（不含外層大括號），空字串＝沒有參數
    props: &'static str,
    required: &'static str,
}

const TOOLS: &[Tool] = &[
    Tool { name: "get_status", desc: "What Amber Player is doing now: file or URL, title, position and duration in seconds, paused, volume, speed, playlist position, current audio and subtitle tracks.", props: "", required: "" },
    Tool { name: "play", desc: "Resume playback.", props: "", required: "" },
    Tool { name: "pause", desc: "Pause playback.", props: "", required: "" },
    Tool { name: "seek", desc: "Jump to a position. mode: absolute (seconds from the start, default), relative (seconds from the current position, negative goes back) or percent (0-100).", props: r#""seconds":{"type":"number"},"mode":{"type":"string","enum":["absolute","relative","percent"]}"#, required: r#""seconds""# },
    Tool { name: "set_volume", desc: "Set the volume in percent (0-130).", props: r#""volume":{"type":"number"}"#, required: r#""volume""# },
    Tool { name: "set_speed", desc: "Set the playback speed (0.25-4). Some streaming sources have a lower maximum; the player enforces it.", props: r#""speed":{"type":"number"}"#, required: r#""speed""# },
    Tool { name: "open", desc: "Open a local file, a folder or a URL. append=true adds it to the end of the playlist instead of playing it now.", props: r#""target":{"type":"string"},"append":{"type":"boolean"}"#, required: r#""target""# },
    Tool { name: "get_playlist", desc: "List the playlist: index (0-based), name, and which entry is playing. Long lists are cut to the 200 entries around the current one.", props: "", required: "" },
    Tool { name: "playlist_jump", desc: "Play a playlist entry by its 0-based index. Use next or previous with which for the neighbouring entry.", props: r#""index":{"type":"integer"},"which":{"type":"string","enum":["next","previous"]}"#, required: "" },
    Tool { name: "get_tracks", desc: "List the video, audio and subtitle tracks of the current file with their ids, languages, titles and which are selected.", props: "", required: "" },
    Tool { name: "set_track", desc: "Select an audio or subtitle track by id (from get_tracks). For subtitles, id 0 turns them off.", props: r#""kind":{"type":"string","enum":["audio","subtitle"]},"id":{"type":"integer"}"#, required: r#""kind","id""# },
    Tool { name: "find_commands", desc: "Search the player's menu commands (same list as the F1 command search) by words in Chinese or English. Returns command ids for run_command. Without a query the most common ones are listed.", props: r#""query":{"type":"string"}"#, required: "" },
    Tool { name: "run_command", desc: "Run a menu command by id (from find_commands), exactly as if the user picked it from the menu. Commands that delete history, caches or settings are not available.", props: r#""id":{"type":"integer"}"#, required: r#""id""# },
    Tool { name: "show_message", desc: "Show a short message on the video for a few seconds.", props: r#""text":{"type":"string"}"#, required: r#""text""# },
];

fn tools_json() -> String {
    let items: Vec<String> = TOOLS
        .iter()
        .map(|t| format!(r#"{{"name":{},"description":{},"inputSchema":{{"type":"object","properties":{{{}}},"required":[{}]}}}}"#, esc(t.name), esc(t.desc), t.props, t.required))
        .collect();
    format!("[{}]", items.join(","))
}

// ───────────── 播放器這一邊：執行工具（主執行緒） ─────────────

fn secs(t: f64) -> String {
    format!("{:.1}", t)
}

/// 速度：1、1.25、2 這樣寫，不要 1.000000
fn speed_text(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn status_text() -> String {
    let m = mpv();
    if m.get_bool("idle-active") {
        return "Idle: nothing is playing.".into();
    }
    let g = |p: &str| m.get_str(p).unwrap_or_default();
    let mut lines = vec![
        format!("title: {}", g("media-title")),
        format!("path: {}", g("path")),
        format!("position: {} s of {} s", secs(m.get_f64("time-pos").unwrap_or(0.0)), secs(m.get_f64("duration").unwrap_or(0.0))),
        format!("paused: {}", m.get_bool("pause")),
        format!("volume: {}%{}", g("volume").split('.').next().unwrap_or(""), if m.get_bool("mute") { " (muted)" } else { "" }),
        format!("speed: {}", speed_text(m.get_f64("speed").unwrap_or(1.0))),
        format!("playlist: entry {} of {}", m.get_i64("playlist-pos").unwrap_or(0) + 1, m.get_i64("playlist-count").unwrap_or(0)),
        format!("audio track id: {}; subtitle track id: {}", g("aid"), g("sid")),
    ];
    let (w, h) = (m.get_i64("width").unwrap_or(0), m.get_i64("height").unwrap_or(0));
    if w > 0 {
        lines.push(format!("video: {w}x{h}"));
    }
    lines.join("\n")
}

fn playlist_text() -> String {
    let m = mpv();
    let n = m.get_i64("playlist-count").unwrap_or(0);
    if n <= 0 {
        return "The playlist is empty.".into();
    }
    let cur = m.get_i64("playlist-pos").unwrap_or(-1);
    let (from, to) = window(n, cur, 200);
    let mut out = vec![format!("{n} entries; playing index {cur}.")];
    for i in from..to {
        let title = m.get_str(&format!("playlist/{i}/title")).filter(|s| !s.is_empty());
        let file = m.get_str(&format!("playlist/{i}/filename")).unwrap_or_default();
        let name = title.unwrap_or_else(|| file.rsplit(['\\', '/']).next().unwrap_or(&file).to_string());
        out.push(format!("{}{i}: {name}", if i == cur { "> " } else { "  " }));
    }
    out.join("\n")
}

/// 長清單只列目前這一項前後共 max 項：回傳 [from, to)
fn window(n: i64, cur: i64, max: i64) -> (i64, i64) {
    if n <= max {
        return (0, n);
    }
    let from = (cur.max(0) - max / 2).clamp(0, n - max);
    (from, from + max)
}

fn tracks_text() -> String {
    let m = mpv();
    let n = m.get_i64("track-list/count").unwrap_or(0);
    if n <= 0 {
        return "No tracks (nothing is playing).".into();
    }
    (0..n)
        .map(|i| {
            let g = |k: &str| m.get_str(&format!("track-list/{i}/{k}")).unwrap_or_default();
            let mut s = format!("{} id {}", g("type"), g("id"));
            for (k, label) in [("lang", "lang"), ("title", "title"), ("codec", "codec")] {
                let v = g(k);
                if !v.is_empty() {
                    s.push_str(&format!(", {label} {v}"));
                }
            }
            if g("external") == "yes" {
                s.push_str(", external file");
            }
            if g("selected") == "yes" {
                s.push_str("  [selected]");
            }
            s
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 指令搜尋：每個詞都要出現在名稱、所在選單或另一種語言的名稱裡
fn matches(words: &[String], hay: &str) -> bool {
    let h = hay.to_lowercase();
    words.iter().all(|w| h.contains(w))
}

fn commands_text(query: &str) -> String {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let all = crate::menu::commands();
    let hits: Vec<String> = all
        .iter()
        .filter(|c| !DENY.contains(&c.id))
        .filter(|c| matches(&words, &format!("{} {} {}", c.label, c.path, c.alt)))
        .take(60)
        .map(|c| format!("{}: {}{}{}", c.id, if c.path.is_empty() { String::new() } else { format!("{} › ", c.path) }, c.label, if c.checked { "  [on]" } else { "" }))
        .collect();
    if hits.is_empty() {
        "No matching command. Try fewer or different words.".into()
    } else {
        hits.join("\n")
    }
}

/// 執行一個工具。Ok＝給 AI 看的文字
fn run_tool(name: &str, a: &Json) -> Result<String, String> {
    let m = mpv();
    let idle = || m.get_bool("idle-active");
    let need_file = || if idle() { Err("Nothing is playing.".to_string()) } else { Ok(()) };
    match name {
        "get_status" => Ok(status_text()),
        "play" | "pause" => {
            need_file()?;
            let _ = m.set_prop("pause", if name == "pause" { "yes" } else { "no" });
            Ok(format!("{}.", if name == "pause" { "Paused" } else { "Playing" }))
        }
        "seek" => {
            need_file()?;
            let s = a.get("seconds").num();
            let mode = match a.get("mode").str().as_str() {
                "relative" => "relative",
                "percent" => "absolute-percent",
                _ => "absolute",
            };
            m.cmd(&["seek", &format!("{s:.3}"), mode]);
            Ok(format!("Seeked ({mode}) to {s}."))
        }
        "set_volume" => {
            let v = a.get("volume").num().clamp(0.0, 130.0);
            let _ = m.set_prop("volume", &format!("{v:.0}"));
            Ok(format!("Volume {v:.0}%."))
        }
        "set_speed" => {
            let v = a.get("speed").num().clamp(0.25, 4.0);
            // 動畫瘋的速度上限由播放器自己把關（bahamut::check_speed 會把超過的改回去）
            let _ = m.set_prop("speed", &format!("{v:.2}"));
            crate::bahamut::check_speed(v);
            Ok(format!("Speed is now {}.", speed_text(m.get_f64("speed").unwrap_or(v))))
        }
        "open" => {
            let t = a.get("target").str();
            let t = t.trim();
            if t.is_empty() {
                return Err("target is empty.".into());
            }
            let is_url = t.contains("://");
            if !is_url && !std::path::Path::new(t).exists() {
                return Err(format!("File or folder not found: {t}"));
            }
            let append = matches!(a.get("append"), Json::Bool(true));
            crate::app::load_files_mode(&[t.to_string()], append);
            Ok(if append { "Added to the playlist.".into() } else { "Opening.".into() })
        }
        "get_playlist" => Ok(playlist_text()),
        "playlist_jump" => {
            let n = m.get_i64("playlist-count").unwrap_or(0);
            match a.get("which").str().as_str() {
                "next" => m.cmd(&["playlist-next"]),
                "previous" => m.cmd(&["playlist-prev"]),
                _ => {
                    let i = a.get("index").num() as i64;
                    if !matches!(a.get("index"), Json::Num(_)) || i < 0 || i >= n {
                        return Err(format!("index must be 0..{} (the playlist has {n} entries).", (n - 1).max(0)));
                    }
                    let _ = m.set_prop("playlist-pos", &i.to_string());
                }
            }
            Ok("Done.".into())
        }
        "get_tracks" => Ok(tracks_text()),
        "set_track" => {
            need_file()?;
            let id = a.get("id").num() as i64;
            let (prop, off) = match a.get("kind").str().as_str() {
                "audio" => ("aid", false),
                "subtitle" => ("sid", true),
                _ => return Err("kind must be audio or subtitle.".into()),
            };
            let v = if id <= 0 && off { "no".to_string() } else { id.to_string() };
            if m.set_prop(prop, &v).is_err() {
                return Err(format!("No {} track with id {id}.", a.get("kind").str()));
            }
            Ok(format!("{prop} = {v}."))
        }
        "find_commands" => Ok(commands_text(&a.get("query").str())),
        "run_command" => {
            let id = a.get("id").num() as u32;
            if DENY.contains(&id) {
                return Err("This command is not available to the AI interface.".into());
            }
            let Some(c) = crate::menu::commands().into_iter().find(|c| c.id == id) else {
                return Err("No such command right now (it may be unavailable for the current file). Use find_commands.".into());
            };
            crate::menu::run(id);
            Ok(format!("Ran: {}", c.label))
        }
        "show_message" => {
            let t: String = a.get("text").str().chars().take(200).collect();
            m.cmd(&["show-text", &t, "4000"]);
            Ok("Shown.".into())
        }
        _ => Err(format!("Unknown tool: {name}")),
    }
}

// ───────────── 播放器這一邊：管道 ─────────────

struct Slot {
    req: HashMap<u64, (String, Json)>,
    res: HashMap<u64, String>,
}

static SLOT: Mutex<Option<Slot>> = Mutex::new(None);
static DONE: Condvar = Condvar::new();
static NEXT: AtomicU64 = AtomicU64::new(1);
static RUNNING: AtomicBool = AtomicBool::new(false);

fn reply(ok: bool, text: &str) -> String {
    format!(r#"{{"ok":{ok},"text":{}}}"#, esc(text))
}

/// 主視窗收到 WM_AI_RUN：執行那個請求，把結果放回去
pub fn on_run(id: u64) {
    let job = SLOT.lock().ok().and_then(|mut g| g.as_mut().and_then(|s| s.req.remove(&id)));
    let Some((name, args)) = job else { return };
    let out = match run_tool(&name, &args) {
        Ok(t) => reply(true, &t),
        Err(e) => reply(false, &e),
    };
    if let Ok(mut g) = SLOT.lock() {
        if let Some(s) = g.as_mut() {
            s.res.insert(id, out);
        }
    }
    DONE.notify_all();
}

/// 管道執行緒：把一行請求交給主執行緒，等結果
fn handle_line(line: &str) -> String {
    let Some(j) = crate::json::parse(line) else { return reply(false, "bad request") };
    let name = j.get("tool").str();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    {
        let Ok(mut g) = SLOT.lock() else { return reply(false, "busy") };
        g.get_or_insert_with(|| Slot { req: HashMap::new(), res: HashMap::new() }).req.insert(id, (name, j.get("args").clone()));
    }
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(crate::app::hmain(), WM_AI_RUN, id as usize, 0);
    }
    let Ok(g) = SLOT.lock() else { return reply(false, "busy") };
    let (mut g, _) = match DONE.wait_timeout_while(g, std::time::Duration::from_millis(WAIT_MS), |s| s.as_ref().is_none_or(|s| !s.res.contains_key(&id))) {
        Ok(r) => r,
        Err(_) => return reply(false, "busy"),
    };
    match g.as_mut().and_then(|s| s.res.remove(&id)) {
        Some(r) => r,
        None => {
            if let Some(s) = g.as_mut() {
                s.req.remove(&id);
            }
            reply(false, "The player did not answer in time (it may be busy opening a file).")
        }
    }
}

/// 照設定開始或停止接受連線（啟動時、設定改了時呼叫）
pub fn sync() {
    if enabled() && !RUNNING.swap(true, Ordering::SeqCst) {
        std::thread::spawn(serve);
    } else if !enabled() && RUNNING.load(Ordering::SeqCst) {
        // 管道執行緒正卡在等連線：自己連一下讓它醒來，它看到設定關了就結束
        let _ = std::fs::OpenOptions::new().read(true).write(true).open(PIPE);
    }
}

fn serve() {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Pipes::*;
    let name: Vec<u16> = PIPE.encode_utf16().chain(std::iter::once(0)).collect();
    // 3＝PIPE_ACCESS_DUPLEX
    const DUPLEX: u32 = 3;
    while enabled() {
        let h = unsafe { CreateNamedPipeW(name.as_ptr(), DUPLEX, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, 1, 65536, 65536, 0, std::ptr::null()) };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            // 另一個琥珀影音視窗已經開著這個管道：這一個就不接了
            break;
        }
        let connected = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
        // 交給 File：用完自動關閉
        let file = unsafe { std::fs::File::from_raw_handle(h as _) };
        if !connected || !enabled() {
            continue;
        }
        let Ok(read) = file.try_clone() else { continue };
        let mut write = file;
        let mut lines = BufReader::new(read.take(1024 * 1024)).lines();
        while let Some(Ok(line)) = lines.next() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let out = handle_line(line);
            if write.write_all(out.as_bytes()).is_err() || write.write_all(b"\n").is_err() || write.flush().is_err() {
                break;
            }
        }
        unsafe {
            DisconnectNamedPipe(h);
        }
    }
    RUNNING.store(false, Ordering::SeqCst);
}

// ───────────── 橋接程式（AmberPlayer.exe --mcp） ─────────────

/// 一次工具呼叫的結果：Ok＝（成功嗎, 給 AI 看的文字），Err＝連不上播放器
pub type CallResult = Result<(bool, String), String>;

/// 把一次工具呼叫送給執行中的播放器。Err＝連不上
fn call_player(tool: &str, args: &Json) -> CallResult {
    let req = format!(r#"{{"tool":{},"args":{}}}"#, esc(tool), dump(args));
    let mut last = String::new();
    // 管道一次只接一個連線：剛好有別的呼叫在用就稍等再試
    for _ in 0..40 {
        match std::fs::OpenOptions::new().read(true).write(true).open(PIPE) {
            Ok(mut f) => {
                f.write_all(req.as_bytes()).and_then(|_| f.write_all(b"\n")).map_err(|e| e.to_string())?;
                let mut line = String::new();
                BufReader::new(f).read_line(&mut line).map_err(|e| e.to_string())?;
                let j = crate::json::parse(line.trim()).ok_or("bad answer")?;
                return Ok((matches!(j.get("ok"), Json::Bool(true)), j.get("text").str()));
            }
            // 231＝ERROR_PIPE_BUSY
            Err(e) if e.raw_os_error() == Some(231) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => {
                last = e.to_string();
                break;
            }
        }
    }
    Err(last)
}

/// 播放器沒開：設定有打開的話幫忙啟動，等它把管道開好
fn start_player() -> bool {
    if !enabled() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    if std::process::Command::new(exe).spawn().is_err() {
        return false;
    }
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if std::fs::metadata(PIPE).is_ok() {
            return true;
        }
    }
    false
}

const OFF_TEXT: &str = "Amber Player is not reachable. Its AI control interface is off by default: open Amber Player, go to Preferences > General and turn on \"AI control interface\", then try again. (琥珀影音沒有在執行，或沒有開啟「AI 操作接口」：偏好設定 › 一般。)";

fn tool_result(text: &str, is_error: bool) -> String {
    format!(r#"{{"content":[{{"type":"text","text":{}}}],"isError":{is_error}}}"#, esc(text))
}

/// 處理一則 MCP 訊息。回傳要寫回去的那一行（通知類的訊息不用回）
pub fn mcp_handle(line: &str, call: &dyn Fn(&str, &Json) -> CallResult) -> Option<String> {
    let j = crate::json::parse(line)?;
    let id = j.get("id");
    let method = j.get("method").str();
    // 沒有 id 的是通知：不回
    if matches!(id, Json::Null) {
        return None;
    }
    let ok = |result: String| Some(format!(r#"{{"jsonrpc":"2.0","id":{},"result":{result}}}"#, dump(id)));
    match method.as_str() {
        "initialize" => {
            // 用戶端要求的協定版本照樣回給它（我們用到的部分各版本都一樣）
            let ver = j.path("params/protocolVersion").str();
            let ver = if ver.is_empty() { "2024-11-05".to_string() } else { ver };
            ok(format!(r#"{{"protocolVersion":{},"capabilities":{{"tools":{{}}}},"serverInfo":{{"name":"amber-player","version":{}}},"instructions":"Controls the Amber Player video player on this computer. Call get_status first to see what is playing."}}"#, esc(&ver), esc(env!("CARGO_PKG_VERSION"))))
        }
        "ping" => ok("{}".into()),
        "tools/list" => ok(format!(r#"{{"tools":{}}}"#, tools_json())),
        "tools/call" => {
            let name = j.path("params/name").str();
            let args = j.path("params/arguments");
            if !TOOLS.iter().any(|t| t.name == name) {
                return ok(tool_result(&format!("Unknown tool: {name}"), true));
            }
            match call(&name, args) {
                Ok((good, text)) => ok(tool_result(&text, !good)),
                Err(_) => ok(tool_result(OFF_TEXT, true)),
            }
        }
        _ => Some(format!(r#"{{"jsonrpc":"2.0","id":{},"error":{{"code":-32601,"message":"Method not found"}}}}"#, dump(id))),
    }
}

/// `AmberPlayer.exe --mcp`：從標準輸入讀 MCP 訊息（一行一則），回覆寫到標準輸出
pub fn mcp_main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let call = |tool: &str, args: &Json| match call_player(tool, args) {
        Ok(r) => Ok(r),
        // 連不上：播放器可能沒開，啟動後再試一次
        Err(e) => {
            if start_player() {
                call_player(tool, args)
            } else {
                Err(e)
            }
        }
    };
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(resp) = mcp_handle(line, &call) {
            if out.write_all(resp.as_bytes()).is_err() || out.write_all(b"\n").is_err() || out.flush().is_err() {
                break;
            }
        }
    }
}

/// 給 AI 用戶端的設定片段（偏好設定的「複製設定」按鈕）
pub fn client_config() -> String {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "AmberPlayer.exe".into());
    format!("{{\n  \"mcpServers\": {{\n    \"amber-player\": {{\n      \"command\": {},\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}", esc(&exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped_and_json_round_trips() {
        assert_eq!(esc("a\"b\\c\n中文\u{1}"), "\"a\\\"b\\\\c\\n中文\\u0001\"");
        let j = crate::json::parse(r#"{"id":7,"s":"x\ny","a":[1,2.5,true,null],"o":{"k":"v"}}"#).unwrap();
        assert_eq!(dump(&j), r#"{"id":7,"s":"x\ny","a":[1,2.5,true,null],"o":{"k":"v"}}"#);
        // 字串型的 id 也原樣帶回
        assert_eq!(dump(crate::json::parse(r#"{"id":"abc-1"}"#).unwrap().get("id")), "\"abc-1\"");
    }

    #[test]
    fn tool_list_is_valid_json_with_schemas() {
        let j = crate::json::parse(&tools_json()).expect("工具清單要是合法的 JSON");
        assert_eq!(j.arr().len(), TOOLS.len());
        for t in j.arr() {
            assert!(!t.get("name").str().is_empty() && !t.get("description").str().is_empty());
            assert_eq!(t.path("inputSchema/type").str(), "object");
        }
        // seek 的 seconds 是必填
        let seek = j.arr().iter().find(|t| t.get("name").str() == "seek").unwrap();
        assert_eq!(seek.path("inputSchema/required").arr()[0].str(), "seconds");
    }

    #[test]
    fn mcp_handshake_list_and_call() {
        let call = |tool: &str, args: &Json| -> CallResult {
            if tool == "seek" {
                Ok((true, format!("seek {}", args.get("seconds").num())))
            } else {
                Err("no pipe".into())
            }
        };
        let init = mcp_handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}"#, &call).unwrap();
        let j = crate::json::parse(&init).unwrap();
        assert_eq!(j.path("result/protocolVersion").str(), "2025-06-18");
        assert_eq!(j.path("result/serverInfo/name").str(), "amber-player");
        assert_eq!(j.get("id").num(), 1.0);
        // 通知不回
        assert!(mcp_handle(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, &call).is_none());
        let list = crate::json::parse(&mcp_handle(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, &call).unwrap()).unwrap();
        assert_eq!(list.path("result/tools").arr().len(), TOOLS.len());
        // 呼叫成功
        let r = crate::json::parse(&mcp_handle(r#"{"jsonrpc":"2.0","id":"x","method":"tools/call","params":{"name":"seek","arguments":{"seconds":90}}}"#, &call).unwrap()).unwrap();
        assert_eq!(r.get("id").str(), "x");
        assert_eq!(r.path("result/content").arr()[0].get("text").str(), "seek 90");
        assert!(matches!(r.path("result/isError"), Json::Bool(false)));
        // 播放器連不上：回說明怎麼打開，不是協定錯誤
        let r = crate::json::parse(&mcp_handle(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"play","arguments":{}}}"#, &call).unwrap()).unwrap();
        assert!(matches!(r.path("result/isError"), Json::Bool(true)));
        assert!(r.path("result/content").arr()[0].get("text").str().contains("AI control interface"));
        // 不認得的工具、不認得的方法
        let r = crate::json::parse(&mcp_handle(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"rm","arguments":{}}}"#, &call).unwrap()).unwrap();
        assert!(matches!(r.path("result/isError"), Json::Bool(true)));
        let r = crate::json::parse(&mcp_handle(r#"{"jsonrpc":"2.0","id":5,"method":"resources/list"}"#, &call).unwrap()).unwrap();
        assert_eq!(r.path("error/code").num(), -32601.0);
    }

    #[test]
    fn long_playlists_are_listed_around_the_current_entry() {
        assert_eq!(window(50, 10, 200), (0, 50));
        assert_eq!(window(1000, 500, 200), (400, 600));
        assert_eq!(window(1000, 5, 200), (0, 200));
        assert_eq!(window(1000, 999, 200), (800, 1000));
    }

    #[test]
    fn speeds_read_naturally() {
        assert_eq!(speed_text(1.0), "1");
        assert_eq!(speed_text(1.25), "1.25");
        assert_eq!(speed_text(2.0), "2");
        assert_eq!(speed_text(0.5), "0.5");
    }

    #[test]
    fn command_search_needs_every_word() {
        let w = |q: &str| q.to_lowercase().split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert!(matches(&w("截圖 字幕"), "截圖（含字幕） 截圖與匯出 Screenshot with subtitles"));
        assert!(matches(&w("SCREENSHOT"), "截圖 Screenshot"));
        assert!(!matches(&w("截圖 下載"), "截圖 Screenshot"));
        assert!(matches(&w(""), "anything"));
    }

    #[test]
    fn client_config_is_json_that_points_at_this_program() {
        let j = crate::json::parse(&client_config()).unwrap();
        assert_eq!(j.path("mcpServers/amber-player/args").arr()[0].str(), "--mcp");
        assert!(!j.path("mcpServers/amber-player/command").str().is_empty());
    }
}
