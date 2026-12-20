use super::*;
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

fn delay(task: &Schedule) -> Duration {
    let seed = (db::now() as u64)
        .wrapping_mul(6364136223846793005)
        .wrapping_add(std::process::id() as u64);
    task.interval.duration() + Duration::from_millis(seed % (task.jitter.0 + 1))
}
fn wait() {
    #[cfg(feature = "web")]
    crate::web::wait(Duration::from_millis(500));
    #[cfg(not(feature = "web"))]
    thread::sleep(Duration::from_millis(500));
}
fn force_reload(reload: &AtomicBool) -> bool {
    let signal = reload.swap(false, Ordering::Relaxed);
    #[cfg(feature = "web")]
    {
        crate::web::take_reload() || signal
    }
    #[cfg(not(feature = "web"))]
    {
        signal
    }
}
fn notify(c: &Config, summary: &Value) -> Result<()> {
    send(c, summary, false)
}
pub(crate) fn send(c: &Config, summary: &Value, test: bool) -> Result<()> {
    let d = &c.daemon;
    let Some(url) = &d.webhook else { return Ok(()) };
    let changed = summary["added"] != 0 || summary["taken_over"] != 0;
    let failed = summary["failed"] != 0;
    if !test
        && !match d.notify_on {
            NotifyOn::Always => true,
            NotifyOn::Changes => changed || failed,
            NotifyOn::Failure => failed,
            NotifyOn::Success => changed && !failed,
        }
    {
        return Ok(());
    }
    let text = format!(
        "ympt 扫描 {}，新增 {}，接管 {}，失败 {}",
        summary["scanned"], summary["added"], summary["taken_over"], summary["failed"]
    );
    let text = if test {
        "YMPT 通知测试".to_owned()
    } else {
        text
    };
    let payload = match d.notify_format {
        NotifyFormat::Json => summary.clone(),
        NotifyFormat::Telegram => json!({"chat_id":d.chat_id,"text":text}),
        NotifyFormat::Bark => json!({"title":"ympt","body":text}),
        NotifyFormat::Wechat | NotifyFormat::Dingtalk => {
            json!({"msgtype":"text","text":{"content":text}})
        }
        NotifyFormat::Feishu => json!({"msg_type":"text","content":{"text":text}}),
        NotifyFormat::Discord => json!({"content":text}),
    };
    // A notification URL, response body and even headers may contain credentials.
    let mut builder = http::builder(c.yemapt.timeout.duration());
    if let Some(proxy) = &d.notify_proxy {
        builder = builder.proxy(
            reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("检查 daemon.notify_proxy"))?,
        );
    }
    let http = builder.build()?;
    let response = http
        .post(url)
        .json(&payload)
        .send()
        .map_err(|e| e.without_url())?;
    ensure!(response.status().is_success(), "通知失败");
    if !matches!(
        d.notify_format,
        NotifyFormat::Json | NotifyFormat::Discord | NotifyFormat::Bark
    ) {
        let v: Value = serde_json::from_slice(&http::bounded(response)?)?;
        ensure!(
            v["ok"] != false
                && ["errcode", "code", "StatusCode"]
                    .iter()
                    .all(|k| v[*k].as_i64().is_none_or(|n| n == 0)),
            "通知平台拒绝"
        );
    }
    Ok(())
}

fn stamp(path: &Path) -> Option<(std::time::SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}
struct Watch {
    stamp: Option<(std::time::SystemTime, u64)>,
    checked: Instant,
}
impl Watch {
    fn read(&mut self, path: &Path, last: &str, force: bool) -> Option<String> {
        let current = stamp(path);
        if !force && self.stamp == current && self.checked.elapsed() < Duration::from_secs(60) {
            return None;
        }
        if !force {
            thread::sleep(Duration::from_millis(200));
            if stamp(path) != current {
                return None;
            }
        }
        let Ok(text) = fs::read_to_string(path) else {
            return None;
        };
        if text.trim().is_empty() || stamp(path) != current {
            return None;
        }
        self.stamp = current;
        self.checked = Instant::now();
        (force || text != last).then_some(text)
    }
}

fn validate(
    src: &str,
    home: &Path,
    previous: Option<&std::net::TcpListener>,
) -> Result<(Config, Option<std::net::TcpListener>)> {
    let cfg = Config::parse(src)?;
    cfg.require(&[])?;
    check_storage(home, &cfg)?;
    Sessions::open(&cfg, &[], true)?.check()?;
    let listener = match cfg.daemon.listen {
        None => None,
        Some(addr) => Some(match previous {
            Some(socket) if socket.local_addr()? == addr => socket.try_clone()?,
            _ => std::net::TcpListener::bind(addr).context("daemon.listen 监听失败")?,
        }),
    };
    Ok((cfg, listener))
}
pub fn serve(cli: &Cli, home: &Path, path: &Path, health: bool) -> Result<()> {
    let marker = home.join("healthy");
    if health {
        let pid = fs::read_to_string(&marker).context("daemon 待机或配置无效")?;
        ensure!(File::open(pid)?.try_lock().is_err(), "daemon 未运行");
        print_value(cli, &json!({"healthy":true}))?;
        return Ok(());
    }
    if !path.exists() {
        init::save(path, init::TEMPLATE, false)?
    }
    let mut watch = Watch {
        stamp: stamp(path),
        checked: Instant::now(),
    };
    let mut last = fs::read_to_string(path)?;
    let initial = Config::parse(&last).or_else(|_| Config::parse(""))?;
    configure(cli, home, path, Some(&initial))?;
    let mut pid = resolve(home, &initial.daemon.pid_file);
    let mut guard = lock(&pid)?;
    let _ = fs::remove_file(&marker);
    let reload = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    signal_hook::flag::register(signal_hook::consts::SIGHUP, reload.clone())?;
    let mut pending = None;
    'outer: while !STOP.load(Ordering::Relaxed) {
        let (cfg, listener) = if let Some(cfg) = pending.take() {
            cfg
        } else {
            match validate(&last, home, None) {
                Ok(cfg) => cfg,
                Err(e) => {
                    #[cfg(feature = "web")]
                    crate::web::reload_failed(&crate::web::revision(&last));
                    diagnose(&e);
                    log("warn", "进入待机，保存 config.yaml 后自动重试");
                    let start = Instant::now();
                    while !STOP.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(60)
                    {
                        wait();
                        if let Some(new) = watch.read(path, &last, force_reload(&reload)) {
                            last = new;
                            break;
                        }
                    }
                    continue;
                }
            }
        };
        configure(cli, home, path, Some(&cfg))?;
        let next_pid = resolve(home, &cfg.daemon.pid_file);
        if next_pid != pid {
            guard = lock(&next_pid)?;
            pid = next_pid
        }
        let db = Db::open(home, &cfg.cache)?;
        let mut sessions = match Sessions::open(&cfg, &[], true) {
            Ok(x) => x,
            Err(e) => {
                diagnose(&e);
                wait();
                continue;
            }
        };
        let hooks = crate::hook::Hooks::open(&cfg.daemon, listener.as_ref())?;
        fs::write(&marker, pid.to_string_lossy().as_bytes())?;
        log("info", "配置验证通过，开始调度");
        let task = &cfg.daemon.tasks.seed;
        let mut due = Instant::now()
            + if task.run_on_start {
                Duration::ZERO
            } else {
                delay(task)
            };
        #[cfg(feature = "web")]
        let managed = matches!(
            cli.command,
            Command::Daemon {
                no_web: false,
                health: false,
                ..
            }
        );
        #[cfg(feature = "web")]
        let revision = managed.then(|| crate::web::revision(&last));
        let mut queued = Vec::new();
        while !STOP.load(Ordering::Relaxed) {
            if queued.is_empty()
                && let Some(h) = &hooks
            {
                queued = h.drain()
            }
            #[cfg(feature = "web")]
            if let Some(rev) = &revision
                && crate::web::schedule(task.enabled.then_some(due), rev, marker.exists())
            {
                due = Instant::now()
            }
            let full = task.enabled && Instant::now() >= due;
            if full || !queued.is_empty() {
                let run = (|| -> Result<bool> {
                    let path = home.join("seed.lock");
                    let _lock = match lock(&path) {
                        Ok(l) => l,
                        Err(e)
                            if e.downcast_ref::<std::fs::TryLockError>().is_some_and(|x| {
                                matches!(x, std::fs::TryLockError::WouldBlock)
                            }) =>
                        {
                            return Ok(false);
                        }
                        Err(e) => return Err(e),
                    };
                    let triggered = std::mem::take(&mut queued);
                    // A targeted refresh bypasses negative cache without refreshing the whole library.
                    let mut batches = Vec::new();
                    if full {
                        batches.push(("daemon", Vec::new()));
                    }
                    for batch in triggered.chunks(100) {
                        batches.push(("event", batch.to_vec()));
                    }
                    for (trigger, hashes) in batches {
                        let args = SeedArgs {
                            filter: Some("all".into()),
                            yes: true,
                            mode: if hashes.is_empty() {
                                "all"
                            } else {
                                "cross-seed"
                            }
                            .into(),
                            refresh: !hashes.is_empty(),
                            info_hash: hashes,
                            ..Default::default()
                        };
                        let report = engine::run(&mut sessions, &cfg, &db, &args, trigger)?;
                        log("info", &format!("调度任务 {}", report["summary"]));
                        if cli.json {
                            print_value(cli, &report)?
                        }
                        if notify(&cfg, &report["summary"]).is_err() {
                            log("warn", "通知发送失败，请检查通知地址和权限")
                        }
                    }
                    Ok(true)
                })();
                let busy = matches!(run, Ok(false));
                if let Err(e) = run {
                    diagnose(&e);
                    if notify(
                        &cfg,
                        &json!({"scanned":0,"added":0,"taken_over":0,"failed":1}),
                    )
                    .is_err()
                    {
                        log("warn", "失败通知发送失败")
                    }
                }
                if full && !busy {
                    due = Instant::now() + delay(task);
                }
            }
            wait();
            if let Some(new) = watch.read(path, &last, force_reload(&reload)) {
                last = new;
                match validate(&last, home, listener.as_ref()) {
                    Ok(candidate) => {
                        pending = Some(candidate);
                        continue 'outer;
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&marker);
                        #[cfg(feature = "web")]
                        crate::web::reload_failed(&crate::web::revision(&last));
                        diagnose(&e);
                        log("warn", "本次修改未生效，继续使用上次有效配置")
                    }
                }
            }
        }
    }
    let _ = fs::remove_file(marker);
    drop(guard);
    log("info", "已停止调度");
    Ok(())
}
