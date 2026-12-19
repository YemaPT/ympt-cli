use super::*;
use std::sync::atomic::AtomicI64;
use std::{
    io::{Seek, SeekFrom},
    time::Instant,
};

static DUE: AtomicI64 = AtomicI64::new(0);
static LOADED: Mutex<String> = Mutex::new(String::new());
pub fn schedule(due: Option<Instant>, source: &str, valid: bool) {
    DUE.store(
        due.map(|d| {
            db::now().saturating_add(d.saturating_duration_since(Instant::now()).as_millis() as i64)
        })
        .unwrap_or_default(),
        Ordering::Relaxed,
    );
    if valid
        && let Ok(mut loaded) = LOADED.lock()
        && *loaded != source
    {
        source.clone_into(&mut loaded)
    }
}
pub(super) fn read(app: &App, route: &str, body: &Value) -> Result<Value> {
    let src = settings::read(&app.path)?;
    if route == "GET status" {
        let loaded = LOADED.lock().map_err(|_| anyhow::anyhow!("调度状态异常"))?;
        let status = if !app.daemon {
            "off"
        } else if loaded.is_empty() {
            "waiting"
        } else if *loaded == src && app.home.join("healthy").exists() {
            "active"
        } else {
            "pending"
        };
        return Ok(
            json!({"version":env!("CARGO_PKG_VERSION"),"daemon":status,"next":DUE.load(Ordering::Relaxed),"revision":settings::revision(&src)}),
        );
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
                format!(
                    "{prefix}扫描 {} · 新增 {} · 接管 {} · 失败 {}",
                    n("scanned"),
                    n("added"),
                    n("taken_over"),
                    n("failed")
                ),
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
