use super::*;
use std::sync::Weak;

#[derive(Default)]
pub(super) struct Queue {
    job: Value,
    thread: Option<thread::JoinHandle<()>>,
}
thread_local! { static CURRENT:std::cell::RefCell<Weak<App>>=const{std::cell::RefCell::new(Weak::new())}; }
pub fn progress(stage: &str, done: usize, total: usize) {
    CURRENT.with(|slot| {
        if let Some(app) = slot.borrow().upgrade()
            && let Ok(mut q) = app.jobs.lock()
        {
            changed();
            q.job["progress"] = json!({"stage":stage,"done":done,"total":total});
        }
    })
}
fn queue(app: &App) -> Result<std::sync::MutexGuard<'_, Queue>> {
    app.jobs.lock().map_err(|_| anyhow::anyhow!("任务队列异常"))
}
pub(super) fn finish(app: &App) -> Result<()> {
    let worker = queue(app)?.thread.take();
    if let Some(t) = worker {
        t.join().map_err(|_| anyhow::anyhow!("任务线程异常"))?
    }
    Ok(())
}
pub(super) fn current(app: &App) -> Result<Value> {
    Ok(json!({"job":queue(app)?.job}))
}
struct Work {
    args: SeedArgs,
    approved: Option<Vec<Value>>,
    kind: String,
    source: String,
}
fn plan(request: &Value, previous: &Value, source: String) -> Result<Work> {
    let kind = request["kind"].as_str().context("缺少任务类型")?;
    ensure!(
        matches!(
            kind,
            "preview" | "repair" | "check" | "execute" | "links" | "inspect"
        ),
        "未知任务类型"
    );
    let mut args = SeedArgs {
        filter: Some("all".into()),
        mode: "all".into(),
        dry_run: true,
        client: request["client"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from)
            .into_iter()
            .collect(),
        tracker: request["tracker"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(String::from),
        refresh: request["refresh"] == true,
        action: match kind {
            "check" => Some(SeedCmd::Check),
            "repair" => Some(SeedCmd::Repair),
            _ => None,
        },
        ..Default::default()
    };
    let mut approved = None;
    if kind == "execute" {
        ensure!(
            request["confirm"] == true
                && previous["id"] == request["preview"]
                && previous["state"] == "done"
                && matches!(previous["kind"].as_str(), Some("preview" | "repair")),
            "请重新预演并确认操作"
        );
        ensure!(
            previous["revision"] == settings::revision(&source),
            "配置已改变，请重新预演"
        );
        let indices = request["indices"].as_array().context("请选择任务")?;
        ensure!(
            !indices.is_empty() && indices.len() <= 500,
            "一次请选择 1 至 500 项"
        );
        let mut rows = Vec::new();
        for idx in indices {
            let index = usize::try_from(idx.as_u64().context("选择无效")?)?;
            let row = &previous["result"]["items"][index];
            ensure!(row["actionable"] == true, "任务不可操作");
            let id = row["client"].as_str().context("下载器无效")?;
            let hash = row["info_hash"].as_str().context("任务无效")?;
            let mode = row["status"].as_str().context("操作无效")?;
            ensure!(
                matches!(mode, "cross-seed" | "takeover" | "repair")
                    && request["operation"] == mode,
                "请分开确认不同操作"
            );
            if rows.is_empty() {
                args.client = vec![id.into()];
                args.mode = if mode == "repair" { "all" } else { mode }.into();
                args.action = (mode == "repair").then_some(SeedCmd::Repair);
            }
            ensure!(
                args.client[0] == id && !args.info_hash.iter().any(|v| v == hash),
                "请在同一下载器选择不同任务"
            );
            args.info_hash.push(hash.into());
            rows.push(row.clone())
        }
        args.tracker = previous["tracker"].as_str().map(String::from);
        args.dry_run = false;
        args.refresh = true;
        args.yes = true;
        approved = Some(rows);
    }
    Ok(Work {
        args,
        approved,
        kind: kind.into(),
        source,
    })
}

pub(super) fn start(app: &Arc<App>, body: Value) -> Result<Value> {
    let mut queue = queue(app)?;
    ensure!(queue.job["state"] != "running", "另一个任务正在执行");
    let work = plan(&body, &queue.job, settings::read(&app.path)?)?;
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|_| anyhow::anyhow!("创建任务失败"))?;
    let info = json!({"id":hex::encode(id),"state":"running","kind":work.kind,"operation":body["operation"].as_str(),"tracker":work.args.tracker,"revision":settings::revision(&work.source),"started":db::now()});
    let app = Arc::clone(app);
    let worker = thread::Builder::new()
        .name("ympt-job".into())
        .spawn(move || {
            CURRENT.with(|slot| slot.replace(Arc::downgrade(&app)));
            let result = execute(&app, work);
            if let Ok(mut q) = app.jobs.lock() {
                changed();
                q.job["finished"] = json!(db::now());
                match result {
                    Ok(report) => {
                        q.job["state"] = json!("done");
                        q.job["result"] = report;
                    }
                    Err(e) => {
                        q.job["state"] = json!("failed");
                        q.job["error"] = json!(settings::safe_error(&e));
                    }
                }
            }
        })?;
    queue.job = info.clone();
    queue.thread = Some(worker);
    Ok(info)
}
fn execute(app: &App, work: Work) -> Result<Value> {
    let args = &work.args;
    let _guard = if args.preview() {
        None
    } else {
        Some(lock(&app.home.join("seed.lock"))?)
    };
    ensure!(
        settings::read(&app.path)? == work.source,
        "文件已改变，请重新加载"
    );
    let mut cfg = Config::parse(&work.source)?;
    cfg.require(&args.client)?;
    // An approved target must not be silently replaced by a newly indexed id.
    if work.approved.is_some() {
        cfg.cache.pt_pieces.auto_refresh_on_stale_id = false;
    }
    if work.kind == "links" {
        return links::audit(&cfg);
    }
    progress("连接下载器", 0, 1);
    let mut sessions = Sessions::open(&cfg, &args.client, work.approved.is_some())
        .context("无法连接下载器，请先测试连接")?;
    if work.kind == "inspect" {
        return sessions.check();
    }
    let db = Db::open(&app.home, &cfg.cache)?;
    let report = engine::run_checked(
        &mut sessions,
        &cfg,
        &db,
        args,
        if args.repairing() && !args.preview() {
            "web-repair"
        } else if args.preview() {
            "web-preview"
        } else {
            "web"
        },
        work.approved.as_deref(),
    )
    .map_err(|e| {
        if e.is::<http::WrongAccount>() || e.to_string() == "任务状态已改变，请重新预演"
        {
            e
        } else {
            diagnose(&e);
            anyhow::anyhow!("扫描失败，请检查账号、下载器、种子来源和主机日志")
        }
    })?;
    log("info", &format!("Web 任务 {}", report["summary"]));
    Ok(report)
}
