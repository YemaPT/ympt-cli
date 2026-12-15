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
    thread::sleep(Duration::from_millis(500))
}
fn notify(c: &Config, summary: &Value) -> Result<()> {
    if let Some(url) = &c.daemon.webhook {
        let http = http::builder(c.yemapt.timeout.duration()).build()?;
        http::send(http.post(url).json(summary))?;
    }
    Ok(())
}
fn validate(src: &str, home: &Path) -> Result<Config> {
    let cfg = Config::parse(src)?;
    cfg.require(&[])?;
    check_storage(home, &cfg)?;
    Sessions::open(&cfg, &[], true)?.check()?;
    Ok(cfg)
}
pub fn serve(cli: &Cli, home: &Path, path: &Path, once: bool, health: bool) -> Result<()> {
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
    let mut last = fs::read_to_string(path)?;
    let initial = Config::parse(&last).or_else(|_| Config::parse(""))?;
    configure(cli, home, path, Some(&initial))?;
    let mut pid = resolve(home, &initial.daemon.pid_file);
    let mut guard = lock(&pid)?;
    let _ = fs::remove_file(&marker);
    let reload = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    signal_hook::flag::register(signal_hook::consts::SIGHUP, reload.clone())?;
    let mut first = true;
    let mut pending = None;
    'outer: while !STOP.load(Ordering::Relaxed) {
        let cfg = if let Some(cfg) = pending.take() {
            cfg
        } else {
            match validate(&last, home) {
                Ok(cfg) => cfg,
                Err(e) => {
                    diagnose(&e);
                    log("warn", "进入待机，保存 config.yaml 后自动重试");
                    let start = Instant::now();
                    while !STOP.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(60)
                    {
                        wait();
                        let force = reload.swap(false, Ordering::Relaxed);
                        if let Ok(new) = fs::read_to_string(path)
                            && (new != last || force)
                        {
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
        fs::write(&marker, pid.to_string_lossy().as_bytes())?;
        log("info", "配置验证通过，开始调度");
        let task = &cfg.daemon.tasks.seed;
        let mut due = Instant::now()
            + if task.run_on_start || (first && once) {
                Duration::ZERO
            } else {
                delay(task)
            };
        first = false;
        while !STOP.load(Ordering::Relaxed) {
            if task.enabled && Instant::now() >= due {
                let run = (|| -> Result<()> {
                    let _lock = lock(&home.join("seed.lock"))?;
                    let args = SeedArgs {
                        yes: true,
                        mode: "all".into(),
                        ..Default::default()
                    };
                    let report = engine::run(&mut sessions, &cfg, &db, &args, "daemon")?;
                    log("info", &format!("定时任务 {}", report["summary"]));
                    if cli.json {
                        print_value(cli, &report)?
                    }
                    notify(&cfg, &report["summary"])
                })();
                if let Err(e) = run {
                    diagnose(&e)
                }
                due = Instant::now() + delay(task);
            }
            wait();
            let new = fs::read_to_string(path).unwrap_or_default();
            if reload.swap(false, Ordering::Relaxed) || new != last {
                last = new;
                match validate(&last, home) {
                    Ok(candidate) => {
                        pending = Some(candidate);
                        continue 'outer;
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&marker);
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
