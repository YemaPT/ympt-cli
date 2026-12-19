mod bencode;
mod bt;
mod cli;
mod config;
mod daemon;
mod db;
mod domain;
mod engine;
mod hook;
mod http;
mod init;
mod links;
mod source;
mod upgrade;
#[cfg(feature = "web")]
mod web;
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

static PROGRESS: AtomicBool = AtomicBool::new(false);
fn progress(stage: &str, done: usize, total: usize) {
    #[cfg(feature = "web")]
    web::progress(stage, done, total);
    if PROGRESS.load(Ordering::Relaxed)
        && (done == total || done == 0 || done.is_multiple_of((total / 100).max(1)))
    {
        eprint!("\r\x1b[2K{stage} {done}/{total}");
        if done == total {
            eprintln!()
        }
    }
}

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
    file: Option<File>,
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
    set_logger(LogOptions::from(cli), home, path, c)
}
#[derive(Clone, Copy)]
struct LogOptions {
    verbose: u8,
    json: bool,
    quiet: bool,
    color: bool,
}
impl From<&Cli> for LogOptions {
    fn from(cli: &Cli) -> Self {
        Self {
            verbose: cli.verbose,
            json: cli.json,
            quiet: cli.quiet,
            color: cli.color == "always" || cli.color == "auto" && std::io::stderr().is_terminal(),
        }
    }
}
fn set_logger(cli: LogOptions, home: &Path, path: &Path, c: Option<&Config>) -> Result<()> {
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
        color: cli.color,
        max: l.map_or(14, |x| x.max_files),
        date: String::new(),
        file: None,
        config: path.into(),
    });
    Ok(())
}
fn log(kind: &str, msg: &str) {
    log_record(kind, msg, None, true)
}
fn log_record(kind: &str, msg: &str, field: Option<(&str, &str)>, console: bool) {
    let Ok(mut guard) = LOGGER.lock() else { return };
    let Some(l) = guard.as_mut() else {
        eprintln!("{msg}");
        return;
    };
    if level(kind) > l.level {
        return;
    }
    #[cfg(feature = "web")]
    web::changed();
    let now = jiff::ZonedDateTime::now();
    let msg = msg.replace('\x1b', "");
    let line = if l.json {
        let mut record = json!({"time":now.strftime("%Y-%m-%dT%H:%M:%S%.f%:z").to_string(),"level":kind,"message":msg});
        if let Some((name, loc)) = field {
            record["config_path"] = json!(name);
            record["location"] = json!(loc);
        }
        record.to_string()
    } else {
        format!("[{kind}] {msg}")
    };
    if (console && !l.quiet) || kind == "error" {
        if l.color && !l.json && kind == "error" {
            eprintln!("\x1b[31m{line}\x1b[0m")
        } else {
            eprintln!("{line}")
        }
    }
    if let Some(dir) = &l.dir {
        let date = now.date().to_string();
        if l.date != date || l.file.is_none() {
            l.file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("ympt.{date}.log")))
                .ok();
        }
        if l.date != date && l.file.is_some() {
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
                        .is_some_and(|s| s.len() == 10 && s.parse::<jiff::civil::Date>().is_ok())
                })
                .map(|f| f.path())
                .collect::<Vec<_>>();
            files.sort();
            for f in files.iter().take(files.len().saturating_sub(l.max)) {
                let _ = fs::remove_file(f);
            }
        }
        if !l
            .file
            .as_mut()
            .is_some_and(|out| writeln!(out, "{line}").is_ok())
        {
            l.file = None;
            eprintln!("日志写入失败 {}", dir.display());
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
    let err = e.downcast_ref::<ConfigError>();
    let field = err.map(|x| x.path.as_str()).or_else(|| {
        e.is::<http::WrongAccount>()
            .then_some("yemapt.expected_user_id")
    });
    let loc = if let Some(err) = err
        && !err.position.is_empty()
    {
        err.position.clone()
    } else if let Some(field) = field {
        let src = fs::read_to_string(&path).unwrap_or_default();
        location(
            &src,
            field.rsplit('.').next().unwrap_or(field),
            field,
            false,
        )
    } else {
        String::new()
    };
    log_record(
        "error",
        &format!(
            "[1/2] 问题原因与修改建议\n{}，请核对 {} {loc}\n[2/2] 错误技术细节\n{full}",
            e.to_string().lines().next().unwrap_or("运行失败"),
            path.display()
        ),
        field.map(|x| (x, loc.as_str())),
        true,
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
    if let Some(rows) = v["history"].as_array() {
        writeln!(
            out,
            "时间                 触发方式       扫描   新增   接管   失败"
        )?;
        for r in rows {
            let date = r["started_at"]
                .as_i64()
                .and_then(|ms| jiff::Timestamp::from_millisecond(ms).ok())
                .map(|t| {
                    t.to_zoned_datetime(jiff::tz::TimeZone::system())
                        .strftime("%F %T")
                        .to_string()
                })
                .unwrap_or_default();
            writeln!(
                out,
                "{date}  {:<12} {:>6} {:>6} {:>6} {:>6}",
                r["trigger"].as_str().unwrap_or("-"),
                r["scanned"].to_string(),
                r["added"].to_string(),
                r["taken_over"].to_string(),
                r["failed"].to_string()
            )?;
        }
        return Ok(());
    }
    if let (Some(items), Some(s)) = (v["items"].as_array(), v.get("summary")) {
        use unicode_width::UnicodeWidthStr;
        let repair = matches!(&cli.command, Command::Seed(a) if a.repairing());
        let mut fields = vec![
            ("client", "客户端"),
            ("status", "状态"),
            ("torrent_id", "Torrent ID"),
        ];
        if repair {
            fields.extend([
                ("progress_percent", "进度"),
                ("source_trackers", "原种站点"),
            ]);
        } else {
            fields.extend([("uid", "UID"), ("layout", "布局")]);
        }
        if !repair || items.iter().any(|item| !item["result"].is_null()) {
            fields.push(("result", "结果"));
        }
        let name_column = fields.len();
        fields.push(("name", "名称"));
        let mut rows = Vec::new();
        if !items.is_empty() {
            rows.push(
                fields
                    .iter()
                    .map(|(_, label)| label.to_string())
                    .collect::<Vec<_>>(),
            );
        }
        for item in items {
            rows.push(
                fields
                    .iter()
                    .map(|&(key, _)| match (key, &item[key]) {
                        ("progress_percent", Value::Number(n)) => match n.as_f64() {
                            Some(p) if p >= 99.995 => ">99.99%".into(),
                            Some(p) => format!("{p:.2}%"),
                            None => "-".into(),
                        },
                        ("source_trackers", Value::Array(hosts)) => hosts
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "),
                        (_, Value::Null) => "-".into(),
                        (_, Value::String(s)) => s.replace(char::is_control, " "),
                        (_, x) => x.to_string(),
                    })
                    .collect(),
            );
        }
        let widths: Vec<usize> = (0..name_column)
            .map(|i| rows.iter().map(|r| r[i].width()).max().unwrap_or(0).min(24))
            .collect();
        let tty = std::io::stdout().is_terminal();
        let columns = dialoguer::console::Term::stdout()
            .size_checked()
            .map(|(_, width)| usize::from(width))
            .filter(|width| *width > 0)
            .or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
            .unwrap_or(120);
        let name_width = columns
            .saturating_sub(widths.iter().sum::<usize>() + 2 * name_column)
            .max(8);
        for row in rows {
            if !tty {
                writeln!(out, "{}", row.join("\t"))?;
                continue;
            }
            for (i, mut field) in row.into_iter().enumerate() {
                let w = if i == name_column {
                    name_width
                } else {
                    widths[i]
                };
                if field.width() > w {
                    let mut short = String::new();
                    for ch in field.chars() {
                        short.push(ch);
                        if short.width() >= w {
                            short.pop();
                            break;
                        }
                    }
                    field = short + "…";
                }
                if i == name_column {
                    writeln!(out, "{field}")?
                } else {
                    write!(
                        out,
                        "{field}{}",
                        " ".repeat(w.saturating_sub(field.width()) + 2)
                    )?
                }
            }
        }
        if repair {
            return writeln!(
                out,
                "扫描 {}  可修复 {}  已请求校验 {}  失败 {}",
                s["scanned"], s["actionable"], s["recheck_requested"], s["failed"]
            );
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
    use clap::CommandFactory;
    if matches!(cli.command, Command::Completions { .. } | Command::Man) {
        let mut bytes = Vec::new();
        let format = if let Command::Completions { shell } = cli.command {
            clap_complete::generate(shell, &mut Cli::command(), "ympt", &mut bytes);
            shell.to_string()
        } else {
            clap_mangen::Man::new(Cli::command()).render(&mut bytes)?;
            "man".to_owned()
        };
        if cli.json {
            print_value(
                cli,
                &json!({"format":format,"content":String::from_utf8(bytes)?}),
            )?;
        } else if !cli.quiet {
            std::io::stdout().write_all(&bytes)?;
        }
        return Ok(());
    }
    PROGRESS.store(
        !cli.json
            && !cli.quiet
            && std::io::stderr().is_terminal()
            && matches!(&cli.command,Command::Seed(a) if a.output!="json"),
        Ordering::Relaxed,
    );
    let home = cli.home.clone().unwrap_or_else(|| home().join(".ympt"));
    let path = cli
        .config
        .clone()
        .unwrap_or_else(|| home.join("config.yaml"));
    configure(cli, &home, &path, None)?;
    fs::create_dir_all(&home)?;
    #[cfg(feature = "web")]
    match cli.command {
        Command::Web { listen, open } => return web::serve(cli, &home, &path, listen, open, None),
        Command::Daemon {
            web: true,
            listen,
            once_now,
            ..
        } => {
            return web::serve(
                cli,
                &home,
                &path,
                listen.unwrap_or("127.0.0.1:8732".parse()?),
                false,
                Some(once_now),
            );
        }
        _ => (),
    }
    if let Command::Daemon {
        once_now, health, ..
    } = cli.command
    {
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
            if c.yemapt.tracker_domains.is_empty() && !domain::is_site(&c.yemapt.host, &[]) {
                log(
                    "warn",
                    "自定义 API 地址不会自动成为可信 Tracker，如有需要请显式配置 yemapt.tracker_domains",
                );
            }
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
            ensure!(
                !args.repairing() || args.mode != "takeover",
                "repair 不支持接管模式"
            );
            ensure!(
                args.preview() || args.filter.as_deref().is_none_or(|v| v == "all"),
                "写操作仅支持 --filter all 查看全部明细，其他筛选请配合 check 或 --dry-run"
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
                if args.repairing() {
                    "repair"
                } else if args.info_hash.is_empty() {
                    "cli"
                } else {
                    "hook"
                },
            )?;
            let show_log_summary =
                !args.repairing() || cli.verbose > 0 || cli.json || args.output == "json";
            log_record(
                "info",
                &format!("本轮汇总 {}", result["summary"]),
                None,
                show_log_summary,
            );
            if result["summary"]["failed"] != 0 {
                *code = 3
            }
            result
        }
        Command::Cache {
            action: Some(CacheCmd::Links),
        } => links::audit(&c)?,
        Command::Cache {
            action: Some(CacheCmd::History { limit, failed }),
        } => Db::open(&home, &c.cache)?.recent(*limit, *failed)?,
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
