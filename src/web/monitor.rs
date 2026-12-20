use super::*;
use std::sync::{
    Condvar,
    atomic::{AtomicBool, AtomicI64},
};
use std::{
    io::{Seek, SeekFrom},
    time::Instant,
};

static DUE_SEED: AtomicI64 = AtomicI64::new(0);
static DUE_REPAIR: AtomicI64 = AtomicI64::new(0);
static LOADED: Mutex<String> = Mutex::new(String::new());
static FAILED: Mutex<String> = Mutex::new(String::new());
static REQUEST: Mutex<Option<(String, String)>> = Mutex::new(None);
static CALLBACK_CFG: Mutex<Option<Option<String>>> = Mutex::new(None);
static CALLBACK_QUEUE: LazyLock<Mutex<CallbackQueue>> = LazyLock::new(|| {
    Mutex::new(CallbackQueue {
        pending: std::collections::BTreeSet::new(),
        window: Instant::now(),
        requests: 0,
    })
});
struct CallbackQueue {
    pending: std::collections::BTreeSet<String>,
    window: Instant,
    requests: usize,
}
pub fn set_callback(enabled: bool, token: Option<String>) {
    if let Ok(mut cfg) = CALLBACK_CFG.lock() {
        *cfg = enabled.then_some(token);
    }
}
pub(super) fn callback_config() -> Option<Option<String>> {
    CALLBACK_CFG.lock().ok().and_then(|c| c.clone())
}
pub(super) fn push_callback(hash: String) -> axum::http::StatusCode {
    let Ok(mut q) = CALLBACK_QUEUE.lock() else {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE;
    };
    if q.window.elapsed() >= Duration::from_secs(1) {
        q.requests = 0;
        q.window = Instant::now();
    }
    if q.requests >= 64 {
        return axum::http::StatusCode::TOO_MANY_REQUESTS;
    }
    q.requests += 1;
    if q.pending.len() >= 2048 && !q.pending.contains(&hash) {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE;
    }
    q.pending.insert(hash);
    drop(q);
    wake();
    axum::http::StatusCode::ACCEPTED
}
pub fn drain_callbacks() -> Vec<String> {
    CALLBACK_QUEUE
        .lock()
        .map(|mut q| std::mem::take(&mut q.pending).into_iter().collect())
        .unwrap_or_default()
}
static RELOAD: AtomicBool = AtomicBool::new(false);
static WOKEN: AtomicBool = AtomicBool::new(false);
static WAKE: LazyLock<(Mutex<u64>, Condvar)> = LazyLock::new(|| (Mutex::new(0), Condvar::new()));
static EVENTS: LazyLock<tokio::sync::watch::Sender<()>> =
    LazyLock::new(|| tokio::sync::watch::channel(()).0);
static STREAMS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(8);
pub fn changed() {
    let _ = EVENTS.send(());
}
fn wake() {
    if let Ok(mut seq) = WAKE.0.lock() {
        WOKEN.store(true, Ordering::Release);
        *seq = seq.wrapping_add(1);
        WAKE.1.notify_all();
    }
}
pub(super) fn trigger_reload() {
    RELOAD.store(true, Ordering::Release);
    if let Ok(mut failed) = FAILED.lock() {
        failed.clear();
    }
    wake();
    changed();
}
pub fn take_reload() -> bool {
    RELOAD.swap(false, Ordering::AcqRel)
}
pub fn reload_failed(source: &str) {
    if let Ok(mut failed) = FAILED.lock() {
        source.clone_into(&mut failed);
    }
    changed();
}
pub fn wait(timeout: Duration) {
    if STOP.load(Ordering::Relaxed)
        || RELOAD.load(Ordering::Acquire)
        || WOKEN.swap(false, Ordering::AcqRel)
    {
        return;
    }
    let Ok(seq) = WAKE.0.lock() else {
        std::thread::sleep(timeout);
        return;
    };
    if STOP.load(Ordering::Relaxed)
        || RELOAD.load(Ordering::Acquire)
        || WOKEN.swap(false, Ordering::AcqRel)
    {
        return;
    }
    let _ = WAKE.1.wait_timeout(seq, timeout);
    WOKEN.store(false, Ordering::Release);
}
pub(super) fn events() -> Response {
    use axum::response::{Sse, sse::Event};
    let Ok(permit) = STREAMS.try_acquire() else {
        return error(StatusCode::TOO_MANY_REQUESTS, "实时连接过多");
    };
    let stream = futures_util::stream::unfold(
        (EVENTS.subscribe(), permit, 0usize),
        |(mut receiver, permit, count)| async move {
            if count >= 120 || STOP.load(Ordering::Relaxed) {
                return None;
            }
            let event = if count == 0 {
                "ready"
            } else {
                tokio::time::sleep(Duration::from_millis(200)).await;
                match tokio::time::timeout(Duration::from_secs(2), receiver.changed()).await {
                    Ok(_) => "changed",
                    Err(_) => "ping",
                }
            };
            Some((
                Ok::<_, std::convert::Infallible>(Event::default().data(event)),
                (receiver, permit, count + 1),
            ))
        },
    );
    ([("x-accel-buffering", "no")], Sse::new(stream)).into_response()
}
fn to_epoch_ms(due: Option<Instant>) -> i64 {
    due.map(|d| {
        db::now().saturating_add(d.saturating_duration_since(Instant::now()).as_millis() as i64)
    })
    .unwrap_or_default()
}
pub fn schedule(
    seed_due: Option<Instant>,
    repair_due: Option<Instant>,
    source: &str,
    valid: bool,
) -> (bool, bool) {
    DUE_SEED.store(to_epoch_ms(seed_due), Ordering::Relaxed);
    DUE_REPAIR.store(to_epoch_ms(repair_due), Ordering::Relaxed);
    if valid {
        if let Ok(mut failed) = FAILED.lock()
            && !failed.is_empty()
        {
            failed.clear();
            changed();
        }
        if let Ok(mut loaded) = LOADED.lock()
            && *loaded != source
        {
            source.clone_into(&mut loaded);
            changed();
        }
    }
    let requested = REQUEST.lock().ok().and_then(|mut pending| pending.take());
    match requested {
        Some((rev, task)) if valid && rev == source => (
            task == "seed" && seed_due.is_some(),
            task == "repair" && repair_due.is_some(),
        ),
        _ => (false, false),
    }
}
pub(super) fn read(app: &App, route: &str, body: &Value, request_origin: &str) -> Result<Value> {
    let src = settings::read(&app.path)?;
    if matches!(route, "GET status" | "POST daemon/run") {
        let loaded = LOADED.lock().map_err(|_| anyhow::anyhow!("调度状态异常"))?;
        let failed = FAILED.lock().map_err(|_| anyhow::anyhow!("调度状态异常"))?;
        let rev = settings::revision(&src);
        let status = if !app.daemon {
            "off"
        } else if *loaded == rev && app.home.join("healthy").exists() {
            "active"
        } else if loaded.is_empty() {
            "waiting"
        } else if *failed == rev {
            "pending"
        } else {
            "reloading"
        };
        let next_seed = DUE_SEED.load(Ordering::Relaxed);
        let next_repair = DUE_REPAIR.load(Ordering::Relaxed);
        let next = match (next_seed, next_repair) {
            (0, r) => r,
            (s, 0) => s,
            (s, r) => s.min(r),
        };
        if route == "POST daemon/run" {
            let task = body["task"].as_str().unwrap_or("seed");
            ensure!(matches!(task, "seed" | "repair"), "未知定时任务类型");
            let due = if task == "repair" {
                next_repair
            } else {
                next_seed
            };
            ensure!(
                status == "active" && due > 0,
                "请启用对应定时任务并等待配置加载"
            );
            ensure!(
                body["confirm"] == true && body["revision"] == *loaded,
                "配置已改变，请重新加载并确认"
            );
            let mut pending = REQUEST.lock().map_err(|_| anyhow::anyhow!("调度异常"))?;
            ensure!(pending.is_none(), "巡检正在执行");
            *pending = Some((loaded.clone(), task.to_owned()));
            wake();
            return Ok(json!({"accepted":true,"task":task}));
        }
        return Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "daemon": status,
            "next": next,
            "nextSeed": next_seed,
            "nextRepair": next_repair,
            "origin": request_origin,
            "origins": super::available_origins(app, request_origin),
            "revision": rev
        }));
    }
    let cfg = Config::parse(&src)?;
    if route == "GET logs" {
        return logs(&app.home, &cfg);
    }
    let db = Db::open(&app.home, &cfg.cache)?;
    if route == "GET history" {
        return db.recent(500, false);
    }
    if route == "POST cache/clear" {
        let _lock = lock(&app.home.join("seed.lock"))?;
        let mode = body["scope"].as_str().context("请选择清理范围")?;
        ensure!(
            matches!(mode, "all" | "expired" | "pt" | "miss") && body["confirm"] == true,
            "请确认清理范围"
        );
        db.clear(mode)?;
        db.conn.execute_batch("VACUUM")?;
    }
    db.stats()
}

// Only export known events. Arbitrary error chains can contain private paths,
// remote responses and query strings, even when individual fields are masked.
fn event(text: &str, cfg: &Config) -> (String, String) {
    for prefix in ["调度任务 ", "本轮汇总 ", "Web 任务 "] {
        if let Some(data) = text.strip_prefix(prefix)
            && let Ok(v) = serde_json::from_str::<Value>(data)
        {
            let n = |key: &str| v[key].as_u64().unwrap_or_default();
            return (
                String::new(),
                if v.get("recheck_requested").is_some() {
                    format!(
                        "{prefix}修复扫描 {} · 已修复 {} · 失败 {}",
                        n("scanned"),
                        n("recheck_requested"),
                        n("failed")
                    )
                } else {
                    format!(
                        "{prefix}扫描 {} · 新增 {} · 接管 {} · 失败 {}",
                        n("scanned"),
                        n("added"),
                        n("taken_over"),
                        n("failed")
                    )
                },
            );
        }
    }
    for client in &cfg.clients {
        if let Some(tail) = text.strip_prefix(&format!("{} ", client.id))
            && let Some((hash, result)) = tail.split_once(' ')
            && domain::valid_hash(hash)
            && result.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        {
            return (client.id.clone(), format!("{}… {result}", &hash[..8]));
        }
    }
    let msg = match text {
        "进入待机，保存 config.yaml 后自动重试"
        | "配置验证通过，开始调度"
        | "通知发送失败，请检查通知地址和权限"
        | "失败通知发送失败"
        | "本次修改未生效，继续使用上次有效配置"
        | "已停止调度"
        | "配置加载完成" => text,
        _ => "详细诊断已隐藏，请在主机查看",
    };
    (String::new(), msg.into())
}
fn logs(home: &Path, cfg: &Config) -> Result<Value> {
    let mut lines = vec![];
    let dir = resolve(home, &cfg.logging.file_dir);
    if !dir.is_dir() || !cfg.logging.file_enabled {
        return Ok(json!({"lines":lines}));
    }
    let mut paths = vec![];
    for f in fs::read_dir(dir)? {
        let f = f?;
        let name = f.file_name().to_string_lossy().into_owned();
        if f.file_type()?.is_file()
            && let Some(date) = name
                .strip_prefix("ympt.")
                .and_then(|s| s.strip_suffix(".log"))
            && date.parse::<jiff::civil::Date>().is_ok()
        {
            paths.push((date.to_owned(), f.path()))
        }
    }
    paths.sort();
    for (date, path) in paths.iter().rev().take(7) {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(128 * 1024);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![];
        file.take(128 * 1024).read_to_end(&mut bytes)?;
        for line in String::from_utf8_lossy(&bytes).lines().rev() {
            let record = serde_json::from_str::<Value>(line).unwrap_or_default();
            let (level, msg) = if let Some(level) = record["level"].as_str() {
                (level, record["message"].as_str().unwrap_or(""))
            } else if let Some(pair) = line.strip_prefix('[').and_then(|s| s.split_once("] ")) {
                pair
            } else {
                continue;
            };
            if !matches!(level, "error" | "info" | "debug" | "warn" | "trace") {
                continue;
            }
            let (client, message) = event(msg, cfg);
            let time = record["time"]
                .as_str()
                .filter(|s| s.parse::<jiff::Timestamp>().is_ok())
                .unwrap_or(date);
            lines.push(json!({"time":time,"level":level,"client":client,"message":message}));
            if lines.len() == 500 {
                return Ok(json!({"lines":lines}));
            }
        }
    }
    Ok(json!({"lines":lines}))
}
