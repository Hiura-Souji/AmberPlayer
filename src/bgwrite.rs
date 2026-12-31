//! 背景安全寫檔。
//! 設定檔、最近播放這類小檔案每次變更都要完整寫進硬碟（write_atomic 會等硬碟確實寫入），
//! 硬碟忙的時候一次要零點幾秒到一兩秒；在介面執行緒上等的話，每改一個設定、每開一部影片畫面就頓一下
//! （實測關閉時寫設定檔：待機 0.3 秒、播放中 0.7～1.8 秒）。
//! 這裡改成排進佇列、由一條背景執行緒照順序寫；同一個檔案還沒寫的只留最新的一份。
//!
//! 記憶體裡的才是最新的：
//! - 要「讀檔 → 改 → 寫回」的人先用 pending() 看有沒有還沒寫進去的內容，才不會讀到舊的
//! - 結束程式、啟動另一個自己之前呼叫 flush() 等它寫完
//! - 要刪檔之前呼叫 cancel()，不然排著的那一份會把檔案又寫回來

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 寫入失敗時呼叫（在背景執行緒上）
pub type OnErr = fn(&std::io::Error);

struct Job {
    path: PathBuf,
    data: Vec<u8>,
    on_err: OnErr,
}

struct State {
    queue: Vec<Job>,
    /// 正在寫的那一份（還沒確定寫進硬碟）
    writing: Option<(PathBuf, Vec<u8>)>,
    started: bool,
}

static STATE: Mutex<State> = Mutex::new(State { queue: Vec::new(), writing: None, started: false });
/// 有新的工作
static WAKE: Condvar = Condvar::new();
/// 寫完一份了
static DONE: Condvar = Condvar::new();

/// flush／cancel 最多等這麼久（硬碟整個卡住時不要讓程式關不掉）
const WAIT_MAX: Duration = Duration::from_secs(20);

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 排進佇列就回來，不等硬碟。同一個檔案已經排著的話換成這一份
pub fn queue(path: &Path, data: Vec<u8>, on_err: OnErr) {
    let mut g = lock();
    match g.queue.iter_mut().find(|j| j.path == path) {
        Some(j) => {
            j.data = data;
            j.on_err = on_err;
        }
        None => g.queue.push(Job { path: path.to_path_buf(), data, on_err }),
    }
    if !g.started {
        if std::thread::Builder::new().name("bgwrite".into()).spawn(run).is_ok() {
            g.started = true;
        } else {
            // 開不了執行緒：照舊當場寫
            let jobs = std::mem::take(&mut g.queue);
            drop(g);
            for j in &jobs {
                write(j);
            }
            return;
        }
    }
    drop(g);
    WAKE.notify_one();
}

fn write(j: &Job) {
    if let Err(e) = crate::util::write_atomic(&j.path, &j.data) {
        (j.on_err)(&e);
    }
}

fn run() {
    loop {
        let job = {
            let mut g = lock();
            while g.queue.is_empty() {
                g = WAKE.wait(g).unwrap_or_else(|e| e.into_inner());
            }
            let j = g.queue.remove(0);
            g.writing = Some((j.path.clone(), j.data.clone()));
            j
        };
        write(&job);
        lock().writing = None;
        DONE.notify_all();
    }
}

/// 這個檔案還沒確定寫進硬碟的最新內容（排著的優先，其次是正在寫的）；都沒有就是 None，硬碟上的就是最新的
pub fn pending(path: &Path) -> Option<Vec<u8>> {
    let g = lock();
    g.queue.iter().find(|j| j.path == path).map(|j| j.data.clone()).or_else(|| g.writing.as_ref().filter(|(p, _)| p == path).map(|(_, d)| d.clone()))
}

/// 等到 busy 回傳 false；等太久（WAIT_MAX）就放棄，回傳 false
fn wait_until(busy: impl Fn(&State) -> bool) -> bool {
    let t0 = Instant::now();
    let mut g = lock();
    while busy(&g) {
        let left = WAIT_MAX.saturating_sub(t0.elapsed());
        if left.is_zero() {
            return false;
        }
        g = DONE.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    true
}

/// 等排著的都寫完。沒有東西在排就馬上回來
pub fn flush() -> bool {
    wait_until(|s| !s.queue.is_empty() || s.writing.is_some())
}

/// 這個檔案排著的那一份不寫了；剛好正在寫的話等它寫完。之後刪檔才不會又被寫回來
pub fn cancel(path: &Path) -> bool {
    lock().queue.retain(|j| j.path != path);
    wait_until(|s| s.writing.as_ref().is_some_and(|(p, _)| p == path))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("amber_bgwrite_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn ignore(_: &std::io::Error) {}

    #[test]
    fn latest_content_wins_and_flush_waits() {
        let d = dir("latest");
        let (a, b) = (d.join("a.ini"), d.join("b.txt"));
        for i in 0..50 {
            queue(&a, format!("a{i}").into_bytes(), ignore);
            queue(&b, format!("b{i}").into_bytes(), ignore);
        }
        assert!(flush());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "a49");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "b49");
        // 都寫完了：沒有還沒寫的內容，也沒有留下暫存檔
        assert_eq!(pending(&a), None);
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pending_shows_what_is_not_on_disk_yet() {
        let d = dir("pending");
        let p = d.join("recent.txt");
        queue(&p, b"new".to_vec(), ignore);
        // 寫進硬碟之前讀得到新的內容；寫完以後硬碟上也是它
        if let Some(v) = pending(&p) {
            assert_eq!(v, b"new");
        }
        assert!(flush());
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn cancel_keeps_a_deleted_file_deleted() {
        let d = dir("cancel");
        let p = d.join("gone.txt");
        queue(&p, b"x".to_vec(), ignore);
        assert!(cancel(&p));
        let _ = std::fs::remove_file(&p);
        assert!(flush());
        assert!(!p.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn failure_is_reported() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static FAILED: AtomicBool = AtomicBool::new(false);
        fn mark(_: &std::io::Error) {
            FAILED.store(true, Ordering::SeqCst);
        }
        // 資料夾不存在：寫不進去
        let p = dir("fail").join("no_such_dir").join("x.ini");
        queue(&p, b"x".to_vec(), mark);
        assert!(flush());
        assert!(FAILED.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(p.parent().unwrap().parent().unwrap());
    }
}
