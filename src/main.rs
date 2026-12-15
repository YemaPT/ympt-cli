mod bt;
mod cli;
mod config;
mod daemon;
mod db;
mod domain;
mod engine;
mod http;
mod init;
mod source;
mod upgrade;
use anyhow::{Context, Result, ensure};
use clap::Parser;
use cli::*;
use config::*;
use db::Db;
use engine::Sessions;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{IsTerminal, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

static STOP: LazyLock<Arc<AtomicBool>> = LazyLock::new(|| Arc::new(AtomicBool::new(false)));

// Waits between operations are cancellable. Never interrupt the individual
// RPCs of an in-progress replacement.
fn wait_before_next(duration: std::time::Duration) -> Result<()> {
    let start = std::time::Instant::now();
    loop {
        ensure!(!STOP.load(Ordering::Relaxed), "收到停止信号");
        let remaining = duration.saturating_sub(start.elapsed());
        if remaining.is_zero() {
            return Ok(());
        }
        std::thread::sleep(remaining.min(std::time::Duration::from_millis(200)));
    }
}
fn install_signals() -> Result<()> {
    // Keep SIGHUP separate. Only daemon uses it and it must never request a stop.
    #[cfg(unix)]
    for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
        signal_hook::flag::register(signal, STOP.clone())?;
    }
    #[cfg(windows)]
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    Ok(())
}
struct Logger {
    dir: Option<PathBuf>,
    level: u8,
    json: bool,
    quiet: bool,
    color: bool,
    max: usize,
    date: String,
    config: PathBuf,
}
static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);
fn level(s: &str) -> u8 {
    match s {
        "error" => 0,
        "warn" => 1,
        "info" => 2,
        "debug" => 3,
        _ => 4,
    }
}
fn configure(cli: &Cli, home: &Path, path: &Path, c: Option<&Config>) -> Result<()> {
    let l = c.map(|c| &c.logging);
    let dir = l
        .filter(|x| x.file_enabled)
        .map(|x| resolve(home, &x.file_dir));
    if let Some(dir) = &dir {
        fs::create_dir_all(dir).context("检查 logging.file_dir 权限")?;
    }
    let mut logger = LOGGER
        .lock()
        .map_err(|_| anyhow::anyhow!("日志初始化失败"))?;
    *logger = Some(Logger {
        dir,
        level: if cli.verbose > 0 {
            2 + cli.verbose.min(2)
        } else {
            level(l.map_or("info", |x| &x.level))
        },
        json: cli.json || l.is_some_and(|x| x.format == "json"),
        quiet: cli.quiet,
        color: cli.color == "always" || cli.color == "auto" && std::io::stderr().is_terminal(),
        max: l.map_or(14, |x| x.max_files),
        date: String::new(),
        config: path.into(),
    });
    Ok(())
}
fn log(kind: &str, msg: &str) {
    let Ok(mut guard) = LOGGER.lock() else { return };
    let Some(l) = guard.as_mut() else {
        eprintln!("{msg}");
        return;
    };
    if level(kind) > l.level {
        return;
    }
    let now = chrono::Local::now();
    let msg = msg.replace('\x1b', "");
    let line = if l.json {
        json!({"time":now.to_rfc3339(),"level":kind,"message":msg}).to_string()
    } else {
        format!("[{kind}] {msg}")
    };
    if !l.quiet || kind == "error" {
        if l.color && !l.json && kind == "error" {
            eprintln!("\x1b[31m{line}\x1b[0m")
        } else {
            eprintln!("{line}")
        }
    }
    if let Some(dir) = &l.dir {
        let date = now.format("%Y-%m-%d").to_string();
        let file = dir.join(format!("ympt.{date}.log"));
        if let Ok(mut out) = OpenOptions::new().create(true).append(true).open(&file) {
            let _ = writeln!(out, "{line}");
        } else {
            eprintln!("日志写入失败 {}", file.display())
        }
        if l.date != date {
            l.date = date;
            let mut files = fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|f| {
                    let name = f.file_name();
                    let n = name.to_string_lossy();
                    n.strip_prefix("ympt.")
                        .and_then(|s| s.strip_suffix(".log"))
                        .is_some_and(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok())
                })
                .map(|f| f.path())
                .collect::<Vec<_>>();
            files.sort();
            for f in files.iter().take(files.len().saturating_sub(l.max)) {
                let _ = fs::remove_file(f);
            }
        }
    }
}
fn diagnose(e: &anyhow::Error) {
    let path = LOGGER
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|l| l.config.clone()))
        .unwrap_or_default();
    let full = format!("{e:#}");
    let source = fs::read_to_string(&path).unwrap_or_default();
    let loc = [
        "auth_key",
        "password",
        "path_mappings",
        "expected_user_id",
        "timeout",
    ]
    .into_iter()
    .filter(|k| full.contains(k))
    .map(|k| location(&source, k, &full))
    .collect::<Vec<_>>()
    .join(" ");
    log(
        "error",
        &format!(
            "[1/2] 问题原因与修改建议\n{}，请核对 {} {loc}\n[2/2] 错误技术细节\n{full}",
            e.to_string().lines().next().unwrap_or("运行失败"),
            path.display()
        ),
    );
}
fn lock(path: &Path) -> Result<File> {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?
    }
    let mut f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    f.try_lock().context("已有任务运行，无法取得独占锁")?;
    f.set_len(0)?;
    writeln!(f, "{}", std::process::id())?;
    Ok(f)
}
fn print_value(cli: &Cli, v: &Value) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    if cli.json || matches!(&cli.command,Command::Seed(a) if a.output=="json") {
        writeln!(out, "{v}")?;
        return Ok(());
    }
    if cli.quiet {
        return Ok(());
    }
    if let (Some(items), Some(s)) = (v["items"].as_array(), v.get("summary")) {
        writeln!(out, "客户端\t状态\tTorrent ID\tUID\t布局\t结果\t名称")?;
        for item in items {
            let field = |k: &str| match &item[k] {
                Value::Null => "-".into(),
                Value::String(s) => s.replace(['\n', '\r', '\t', '\x1b'], " "),
                x => x.to_string(),
            };
            writeln!(
                out,
                "{}",
                [
                    "client",
                    "status",
                    "torrent_id",
                    "uid",
                    "layout",
                    "result",
                    "name"
                ]
                .map(field)
                .join("\t")
            )?;
        }
        writeln!(
            out,
            "扫描 {}  新增 {}  接管 {}  失败 {}  {}",
            s["scanned"], s["added"], s["taken_over"], s["failed"], s["counts"]
        )
    } else {
        writeln!(
            out,
            "{}",
            serde_saphyr::to_string(v).unwrap_or_else(|_| v.to_string())
        )
    }
}
fn check_storage(home: &Path, c: &Config) -> Result<()> {
    let _db = Db::open(home, &c.cache)?;
    if c.logging.file_enabled {
        let logs = resolve(home, &c.logging.file_dir);
        fs::create_dir_all(&logs).context("创建日志目录失败")?;
        tempfile::tempfile_in(logs).context("日志目录不可写")?;
    }
    tempfile::tempfile_in(home).context("YMPT_HOME 不可写")?;
    Ok(())
}
fn execute(cli: &Cli, code: &mut u8) -> Result<()> {
    let home = cli.home.clone().unwrap_or_else(|| home().join(".ympt"));
    let path = cli
        .config
        .clone()
        .unwrap_or_else(|| home.join("config.yaml"));
    configure(cli, &home, &path, None)?;
    fs::create_dir_all(&home)?;
    if let Command::Daemon { once_now, health } = cli.command {
        return daemon::serve(cli, &home, &path, once_now, health);
    }
    if let Command::Config {
        action: Some(ConfigCmd::Init(i)),
        ..
    } = &cli.command
    {
        print_value(cli, &init::init(&home, &path, i)?)?;
        return Ok(());
    }
    *code = 2;
    if !path.exists()
        && matches!(cli.command, Command::Seed(_))
        && std::io::stdin().is_terminal()
        && dialoguer::Confirm::new()
            .with_prompt("尚无配置，进入初始化向导？")
            .default(true)
            .interact()?
    {
        init::init(&home, &path, &Init::default())?;
    }
    let src =
        if !path.exists() && matches!(cli.command, Command::Upgrade(_) | Command::Cache { .. }) {
            String::new()
        } else {
            fs::read_to_string(&path).context("无法读取配置，请先运行 ympt config init")?
        };
    let mut c = Config::parse(&src)?;
    *code = 1;
    configure(cli, &home, &path, Some(&c))?;
    log("debug", &format!("配置加载完成 {}", path.display()));
    let value = match &cli.command {
        Command::Config {
            action: None,
            reveal,
        } => {
            if !reveal {
                mask(&mut c.raw)
            }
            json!({"home":home,"config":path,"database":resolve(&home,&c.cache.path),"logs":resolve(&home,&c.logging.file_dir),"effective":c.raw})
        }
        Command::Config {
            action: Some(ConfigCmd::Check { offline, client }),
            ..
        } => {
            *code = 2;
            if !*offline {
                c.require(client)?;
            }
            *code = 1;
            if *offline {
                json!({"ok":true,"offline":true})
            } else {
                let result = Sessions::open(&c, client, true)?.check()?;
                check_storage(&home, &c)?;
                result
            }
        }
        Command::Seed(args) => {
            *code = 2;
            c.require(&args.client)?;
            ensure!(
                args.preview() || args.yes || std::io::stdin().is_terminal(),
                "非 TTY 执行请加 -y，或先使用 --dry-run"
            );
            if args.no_cache {
                c.cache.enabled = false;
            }
            for client in &mut c.clients {
                if let Some(cat) = &args.category {
                    client.seed.policy.category = cat.clone()
                }
                if let Some(limit) = &args.up_limit {
                    client.seed.policy.upload_limit = serde_json::from_value(json!(limit))?
                }
            }
            *code = 1;
            let _guard = if args.preview() {
                None
            } else {
                Some(lock(&home.join("seed.lock"))?)
            };
            let db = Db::open(&home, &c.cache)?;
            let mut s = Sessions::open(&c, &args.client, false)?;
            let result = engine::run(
                &mut s,
                &c,
                &db,
                args,
                if args.info_hash.is_empty() {
                    "cli"
                } else {
                    "hook"
                },
            )?;
            log("info", &format!("本轮汇总 {}", result["summary"]));
            if result["summary"]["failed"] != 0 {
                *code = 3
            }
            result
        }
        Command::Cache { action } => {
            let db = Db::open(&home, &c.cache)?;
            if let Some(CacheCmd::Clear { all, pt, pt_miss }) = action {
                db.clear(if *all {
                    "all"
                } else if *pt {
                    "pt"
                } else if *pt_miss {
                    "miss"
                } else {
                    "expired"
                })?;
                db.conn.execute_batch("VACUUM")?;
            }
            db.stats()?
        }
        Command::Upgrade(args) => {
            upgrade::run(&c.upgrade, args, &resolve(&home, &c.daemon.pid_file))?
        }
        _ => return Ok(()),
    };
    print_value(cli, &value)?;
    Ok(())
}
fn main() -> std::process::ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) if err.use_stderr() && std::env::args_os().any(|s| s == "--json") => {
            eprintln!(
                "{}",
                json!({"level":"error","message":err.to_string(),"code":2})
            );
            return 2.into();
        }
        Err(err) => err.exit(),
    };
    let mut code = 1;
    if let Err(e) = install_signals() {
        eprintln!("{e}");
        return 1.into();
    }
    match execute(&cli, &mut code) {
        Ok(()) => {
            if code == 3 {
                3.into()
            } else {
                0.into()
            }
        }
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            0.into()
        }
        Err(e) => {
            if e.is::<http::WrongAccount>() {
                code = 2
            }
            diagnose(&e);
            code.into()
        }
    }
}

#[cfg(test)]
mod tests;
