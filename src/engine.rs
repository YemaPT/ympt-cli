use crate::{
    STOP,
    bt::Bt,
    cli::SeedArgs,
    config::*,
    db::{self, Db},
    diagnose,
    domain::*,
    http::Api,
    log,
};
use anyhow::{Context, Result, bail, ensure};
use dialoguer::{Confirm, Input};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::atomic::Ordering,
    thread,
    time::Instant,
};

pub struct Sessions<'a> {
    api: Api<'a>,
    clients: Vec<Bt<'a>>,
    missing: usize,
}
impl<'a> Sessions<'a> {
    pub fn open(c: &'a Config, ids: &[String], strict: bool) -> Result<Self> {
        let api = Api::new(&c.yemapt, c.network.proxy_mode)?;
        let mut clients = vec![];
        let mut missing = 0;
        for client in c
            .clients
            .iter()
            .filter(|c| c.enabled && (ids.is_empty() || ids.contains(&c.id)))
        {
            match Bt::connect(client, &c.yemapt.tracker_domains, c.network.proxy_mode).with_context(
                || {
                    ConfigError::field(
                        format!("clients[{}].password", client.id),
                        "登录失败，请检查 url、username、password",
                    )
                },
            ) {
                Ok(b) => clients.push(b),
                Err(e) if strict => return Err(e),
                Err(e) => {
                    diagnose(&e);
                    missing += 1
                }
            }
        }
        ensure!(!clients.is_empty(), "所有目标下载器均无法连接");
        Ok(Self {
            api,
            clients,
            missing,
        })
    }
    fn check_client_sessions(&self) -> Result<(Vec<Value>, BTreeSet<String>)> {
        let mut clients = vec![];
        let mut hashes = BTreeSet::new();
        for b in &self.clients {
            b.preferences()?;
            let tasks = b.list(&[])?;
            let probe =
                b.c.seed
                    .policy
                    .link_dir
                    .as_deref()
                    .map(|dir| crate::links::probe_dir(b.c, dir))
                    .transpose()
                    .with_context(|| format!("{} 检查 link_dir 路径、映射与写权限", b.c.id))?;
            let mut sampled = 0;
            for t in tasks.iter().filter(|x| x.complete) {
                if sampled == 3 {
                    break;
                }
                if v2_hash(&t.hash) {
                    continue;
                }
                match b.pieces(t) {
                    Err(e) if e.is::<UnsupportedV2>() => continue,
                    p => {
                        hashes.insert(p?);
                    }
                }
                b.trackers(t)?;
                let files = b.layout(t)?;
                if let Some(probe) = &probe {
                    crate::links::probe_source(b.c, probe.path(), t, &files)?;
                }
                sampled += 1;
            }
            if let Some(probe) = probe {
                probe.close().context("link_dir 测试目录清理失败")?;
            }
            clients.push(json!({"client":b.c.id,"sampled":sampled,"tasks":tasks.len()}));
        }
        Ok((clients, hashes))
    }
    #[cfg(feature = "web")]
    pub fn check_clients(&self) -> Result<Value> {
        let (clients, _) = self.check_client_sessions()?;
        Ok(json!({"ok":true,"clients":clients}))
    }
    pub fn check(&self) -> Result<Value> {
        let uid = self.api.user()?;
        let (clients, mut hashes) = self.check_client_sessions()?;
        if hashes.is_empty() {
            hashes.insert("0".repeat(40));
        }
        self.api.query(&hashes.into_iter().collect::<Vec<_>>())?;
        Ok(json!({"ok":true,"user_id":uid,"clients":clients}))
    }
}
struct Group {
    idx: usize,
    pieces: String,
    tasks: Vec<Task>,
}
struct Job {
    idx: usize,
    pieces: String,
    id: u64,
    task: Task,
    takeover: bool,
    repair: Option<Task>,
    row: usize,
}
#[derive(Default)]
struct Report {
    web_account: Option<u64>,
    rows: Vec<Value>,
    scanned: usize,
    added: usize,
    taken: usize,
    failed: usize,
    counts: BTreeMap<String, usize>,
}
impl Report {
    fn error(&mut self, e: anyhow::Error) {
        self.failed += 1;
        diagnose(&e)
    }
    fn row(&mut self, client: &str, t: &Task, status: &str) -> usize {
        let n = self.rows.len();
        self.rows
            .push(json!({"client":client,"info_hash":t.hash,"name":t.name,"status":status}));
        if let Some(uid) = self.web_account {
            self.rows[n]["account_id"] = json!(uid);
            self.rows[n]["size"] = json!(t.size);
        }
        if status == "repair" {
            self.rows[n]["progress_percent"] = json!(t.progress_percent);
        }
        n
    }
    fn summary(&self) -> Value {
        json!({"scanned":self.scanned,"added":self.added,"taken_over":self.taken,"failed":self.failed,"counts":self.counts})
    }
}
// Bound synchronous requests by the configured pool size. Only the caller touches SQLite.
fn parallel<T: Sync, R: Send>(
    items: &[T],
    limit: usize,
    f: impl Fn(&T) -> Result<R> + Sync,
) -> Vec<Result<R>> {
    if items.len() <= 1 || limit <= 1 {
        return items.iter().map(f).collect();
    }
    thread::scope(|s| {
        let f = &f;
        let workers = items
            .chunks(items.len().div_ceil(limit))
            .map(|chunk| {
                (
                    chunk.len(),
                    s.spawn(move || chunk.iter().map(f).collect::<Vec<_>>()),
                )
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .flat_map(|(len, h)| {
                h.join().unwrap_or_else(|_| {
                    (0..len)
                        .map(|_| Err(anyhow::anyhow!("读取线程失败")))
                        .collect()
                })
            })
            .collect()
    })
}
fn scan(
    bt: &Bt,
    idx: usize,
    tasks: Vec<Task>,
    db: &Db,
    r: &mut Report,
    args: &SeedArgs,
) -> Result<Vec<Group>> {
    let mut pending = vec![];
    let mut checking = vec![];
    let mut groups: BTreeMap<String, Vec<Task>> = BTreeMap::new();
    let c = bt.c;
    let f = &c.seed.filter;
    r.scanned += tasks.len();
    let read_batch = db.conn.unchecked_transaction()?;
    for mut t in tasks {
        if v2_hash(&t.hash) {
            r.row(&c.id, &t, "unsupported_v2");
            continue;
        }
        if !t.complete && f.only_completed {
            r.row(&c.id, &t, "incomplete");
            if let Some(p) = db.local(&t.hash)? {
                checking.push((p, t));
            }
            continue;
        }
        let ph = db.local(&t.hash)?;
        let trackers = if c.kind != Kind::Qbittorrent {
            Some(t.trackers.clone())
        } else if args.tracker.is_none()
            && f.include_trackers.is_empty()
            && f.exclude_trackers.is_empty()
        {
            db.trackers(&c.id, &t.hash, bt.domains)?
        } else {
            None
        };
        if let (Some(p), Some(list)) = (&ph, &trackers) {
            t.trackers = list.clone();
            groups.entry(p.clone()).or_default().push(t)
        } else {
            pending.push((t, ph, trackers))
        }
    }
    read_batch.commit()?;
    let count = std::sync::atomic::AtomicUsize::new(0);
    if !pending.is_empty() {
        crate::progress("读取分片", 0, pending.len());
    }
    let results = parallel(&pending, c.torrent_source.pool_size, |(t, ph, trackers)| {
        ensure!(!STOP.load(Ordering::Relaxed), "收到停止信号");
        let result = (|| {
            let p = match ph {
                Some(x) => x.clone(),
                None => bt.pieces(t)?,
            };
            let urls = match trackers {
                Some(x) => x.clone(),
                None => bt.trackers(t)?,
            };
            Ok((p, urls))
        })();
        crate::progress(
            "读取分片",
            count.fetch_add(1, Ordering::Relaxed) + 1,
            pending.len(),
        );
        result
    });
    ensure!(!STOP.load(Ordering::Relaxed), "收到停止信号");
    let tx = db.conn.unchecked_transaction()?;
    for ((mut t, ph, trackers), result) in pending.into_iter().zip(results) {
        match result {
            Ok((p, urls)) => {
                if ph.is_none() {
                    db.put_local(&t.hash, &p, t.size, t.files.len())?
                }
                if trackers.is_none() {
                    db.put_trackers(&c.id, &t.hash, &urls, bt.domains)?
                }
                t.trackers = urls;
                groups.entry(p).or_default().push(t)
            }
            Err(e) if e.is::<UnsupportedV2>() => {
                r.row(&c.id, &t, "unsupported_v2");
            }
            Err(e) => {
                r.row(&c.id, &t, "failed");
                r.error(e.context(format!("{} {} 分片或 Tracker 读取失败", c.id, t.hash)))
            }
        }
    }
    tx.commit()?;
    // A target may be temporarily incomplete during a forced recheck.
    // Keep its ownership in the group without using it as a source.
    for (pieces, mut task) in checking {
        if let Some(tasks) = groups.get_mut(&pieces) {
            task.trackers = bt.trackers(&task)?;
            tasks.push(task);
        }
    }
    // A repeated completion hook only names the source. Use the local index
    // to locate siblings, then confirm their presence and ownership live.
    if !args.info_hash.is_empty() {
        let mut related = BTreeMap::new();
        for pieces in groups.keys() {
            for hash in db.related_hashes(pieces)? {
                if valid_hash(&hash) && !args.info_hash.contains(&hash) {
                    related.insert(hash, pieces.clone());
                }
            }
        }
        let hashes: Vec<_> = related.keys().cloned().collect();
        for batch in hashes.chunks(100) {
            for mut task in bt.list(batch)? {
                task.trackers = bt.trackers(&task)?;
                if task.trackers.iter().any(|u| is_site(u, bt.domains))
                    && let Some(tasks) = related.get(&task.hash).and_then(|p| groups.get_mut(p))
                {
                    tasks.push(task);
                }
            }
        }
    }
    Ok(groups
        .into_iter()
        .map(|(pieces, tasks)| Group { idx, pieces, tasks })
        .collect())
}
fn ownership(
    tasks: &[Task],
    uid: u64,
    p: &Policy,
    domains: &[String],
) -> (&'static str, Option<usize>, Option<u64>) {
    let mut foreign = None;
    let mut blocked = None;
    for (idx, t) in tasks.iter().enumerate() {
        for url in t.trackers.iter().filter(|u| is_site(u, domains)) {
            let Some((user, _)) = owner(url, domains) else {
                blocked = Some((idx, None));
                continue;
            };
            if user == uid {
                return ("seeding", Some(idx), Some(uid));
            }
            let key = user.to_string();
            if t.trackers.len() != 1
                || p.ignore_foreign_users.contains(&key)
                || (!p.only_takeover_users.is_empty() && !p.only_takeover_users.contains(&key))
            {
                blocked = Some((idx, Some(user)));
            } else if foreign.is_some() {
                blocked = Some((idx, Some(user)))
            } else {
                foreign = Some((idx, user))
            }
        }
    }
    if let Some((idx, u)) = blocked {
        return ("protected", Some(idx), u);
    }
    if let Some((idx, u)) = foreign {
        return ("takeover", Some(idx), Some(u));
    }
    ("cross-seed", None, None)
}
fn lookup(groups: &[Group], db: &Db, api: &Api, refresh: bool) -> Result<HashMap<String, u64>> {
    let mut hits = HashMap::new();
    let mut pending = BTreeSet::new();
    for g in groups {
        if hits.contains_key(&g.pieces) || pending.contains(&g.pieces) {
            continue;
        }
        match if refresh { None } else { db.pt(&g.pieces)? } {
            Some(Some(id)) => {
                hits.insert(g.pieces.clone(), id);
            }
            Some(None) => (),
            None => {
                pending.insert(g.pieces.clone());
            }
        }
    }
    let hashes = pending.into_iter().collect::<Vec<_>>();
    let result = api.query(&hashes)?;
    let tx = db.conn.unchecked_transaction()?;
    for p in &hashes {
        db.put_pt(p, result.get(p).copied())?
    }
    tx.commit()?;
    hits.extend(result);
    Ok(hits)
}
fn plan(
    groups: Vec<Group>,
    sessions: &Sessions,
    db: &Db,
    uid: u64,
    args: &SeedArgs,
    r: &mut Report,
) -> Result<Vec<Job>> {
    let groups = groups
        .into_iter()
        .filter(|group| {
            let filter = &sessions.clients[group.idx].c.seed.filter;
            group
                .tasks
                .iter()
                .any(|t| t.selected(filter, args.tracker.as_deref()))
        })
        .collect::<Vec<_>>();
    let hits = lookup(&groups, db, &sessions.api, args.refresh)?;
    let mut jobs = vec![];
    let mut limits = HashMap::new();
    for group in groups {
        let bt = &sessions.clients[group.idx];
        let c = bt.c;
        let p = &c.seed.policy;
        // Related tasks are read-only unless explicitly selected by this hook.
        let selected = |t: &Task| {
            (args.info_hash.is_empty() || args.info_hash.contains(&t.hash))
                && t.selected(&c.seed.filter, args.tracker.as_deref())
        };
        let id = hits.get(&group.pieces).copied();
        for task in group
            .tasks
            .iter()
            .filter(|x| !c.seed.filter.only_completed && !x.complete && selected(x))
        {
            let n = r.row(&c.id, task, "incomplete");
            r.rows[n]["torrent_id"] = json!(id);
            r.rows[n]["pieces_hash"] = json!(group.pieces);
        }
        let Some(first) = group.tasks.iter().find(|x| x.complete && selected(x)) else {
            continue;
        };
        let (mut status, index, user) = ownership(&group.tasks, uid, p, bt.domains);
        let t = index.map(|i| &group.tasks[i]).unwrap_or(first);
        if !t.complete {
            if !args.info_hash.is_empty() && !args.info_hash.contains(&t.hash) {
                let n = r.row(&c.id, first, "incomplete");
                r.rows[n]["torrent_id"] = json!(id);
                r.rows[n]["result"] = json!("target_incomplete");
                r.rows[n]["actionable"] = json!(false);
            }
            continue;
        }
        if id.is_none() {
            status = "unindexed"
        }
        let takeover = status == "takeover";
        let enabled = selected(t)
            && match status {
                "takeover" => p.enable_takeover && args.mode != "cross-seed",
                "cross-seed" => p.enable_cross_seed && args.mode != "takeover",
                _ => false,
            };
        let n = r.row(&c.id, t, status);
        let row = &mut r.rows[n];
        row["pieces_hash"] = json!(group.pieces);
        row["torrent_id"] = json!(id);
        row["uid"] = json!(user);
        row["sources"] = json!(group.tasks.len());
        row["actionable"] = json!(enabled);
        let Some(id) = id else { continue };
        if !enabled {
            continue;
        }
        if args.preview() || !args.yes {
            let source = match bt.layout(t) {
                Ok(v) => v,
                Err(e) => {
                    row["status"] = json!("failed");
                    row["actionable"] = json!(false);
                    r.error(e);
                    continue;
                }
            };
            row["layout"] = json!("pending");
            if let Some((target, multi)) = db.layout(&group.pieces, id)? {
                let files = if c.kind == Kind::Qbittorrent {
                    crate::domain::layout(&target, multi, p.content_layout)
                } else {
                    target
                };
                if source != files {
                    row["layout"] = json!("mismatch");
                    row["policy"] = json!(p.layout_mismatch_policy);
                    if !takeover && let Some(dir) = &p.link_dir {
                        row["policy"] = json!("hardlink");
                        row["link_dir"] = json!(dir);
                        if !crate::links::compatible(&source, &files) {
                            row["actionable"] = json!(false);
                            continue;
                        }
                    } else if p.layout_mismatch_policy == Mismatch::Skip {
                        row["actionable"] = json!(false);
                        continue;
                    }
                } else {
                    row["layout"] = json!("matched")
                }
            } else if !takeover && let Some(dir) = &p.link_dir {
                row["link_dir"] = json!(dir);
                row["link_validation"] = json!("pending");
            }
        }
        let count = limits.entry(group.idx).or_insert(0usize);
        if (p.max_add_per_run > 0 && *count >= p.max_add_per_run)
            || args.limit.is_some_and(|n| jobs.len() >= n)
        {
            row["actionable"] = json!(false);
            row["result"] = json!("limited");
            continue;
        }
        *count += 1;
        jobs.push(Job {
            idx: group.idx,
            pieces: group.pieces,
            id,
            task: t.clone(),
            takeover,
            repair: None,
            row: n,
        });
    }
    Ok(jobs)
}
fn plan_repairs(s: &Sessions, uid: u64, args: &SeedArgs, r: &mut Report) -> Result<Vec<Job>> {
    let mut jobs = Vec::new();
    for (idx, bt) in s.clients.iter().enumerate() {
        let c = bt.c;
        let p = &c.seed.policy;
        let tasks = match bt.list(&[]) {
            Ok(tasks) => tasks,
            Err(e) => {
                r.error(e.context(format!("{} 扫描失败", c.id)));
                continue;
            }
        };
        r.scanned += tasks.len();
        let mut sources = HashMap::new();
        for t in &tasks {
            if t.complete && valid_hash(&t.hash) {
                sources
                    .entry((&t.dir, t.size))
                    .or_insert_with(Vec::new)
                    .push(t);
            }
        }
        let mut count = 0;
        for mut target in tasks
            .iter()
            .filter(|t| {
                t.missing
                    && valid_hash(&t.hash)
                    && (args.info_hash.is_empty() || args.info_hash.contains(&t.hash))
            })
            .cloned()
        {
            ensure!(!STOP.load(Ordering::Relaxed), "收到停止信号");
            let before = r.rows.len();
            let result = (|| -> Result<()> {
                target.trackers = bt.trackers(&target)?;
                let [url] = target.trackers.as_slice() else {
                    return Ok(());
                };
                let Some((user, id)) = owner(url, bt.domains) else {
                    return Ok(());
                };
                if user != uid {
                    return Ok(());
                }
                let row = r.row(&c.id, &target, "repair");
                r.rows[row]["torrent_id"] = json!(id);
                r.rows[row]["uid"] = json!(uid);
                r.rows[row]["actionable"] = json!(false);
                if !p.enable_cross_seed {
                    r.rows[row]["result"] = json!("protected");
                    return Ok(());
                }
                let mut found = None;
                for &candidate in sources
                    .get(&(&target.dir, target.size))
                    .into_iter()
                    .flatten()
                {
                    let mut source = candidate.clone();
                    source.trackers = bt.trackers(&source)?;
                    if !bt.external(&source)
                        || !source.selected(&c.seed.filter, args.tracker.as_deref())
                    {
                        continue;
                    }
                    source.files = bt.layout(&source)?;
                    if source.files != bt.partial_layout(&target)? {
                        continue;
                    }
                    let pieces = bt.pieces(&source)?;
                    if pieces != bt.pieces(&target)? {
                        continue;
                    }
                    if found.is_some() {
                        r.rows[row]["result"] = json!("multiple_sources");
                        return Ok(());
                    }
                    found = Some((source, pieces));
                }
                let Some((task, pieces)) = found else {
                    r.rows[row]["result"] = json!("no_source");
                    return Ok(());
                };
                r.rows[row]["source_hash"] = json!(task.hash);
                let hosts = task
                    .trackers
                    .iter()
                    .filter_map(|url| reqwest::Url::parse(url).ok())
                    .filter_map(|url| url.host_str().map(str::to_owned))
                    .collect::<BTreeSet<_>>();
                r.rows[row]["source_trackers"] = json!(hosts);
                if (p.max_add_per_run > 0 && count >= p.max_add_per_run)
                    || args.limit.is_some_and(|n| jobs.len() >= n)
                {
                    r.rows[row]["result"] = json!("limited");
                    return Ok(());
                }
                r.rows[row]["actionable"] = json!(true);
                count += 1;
                jobs.push(Job {
                    idx,
                    pieces,
                    id,
                    task,
                    takeover: false,
                    repair: Some(target.clone()),
                    row,
                });
                Ok(())
            })();
            if let Err(e) = result {
                if r.rows.len() == before {
                    r.row(&c.id, &target, "repair");
                }
                r.rows[before]["result"] = json!("failed");
                r.rows[before]["actionable"] = json!(false);
                r.error(e.context(format!("{} {} 修复匹配失败", c.id, target.hash)));
            }
        }
    }
    Ok(jobs)
}
fn confirm(jobs: &mut Vec<Job>) -> Result<()> {
    if jobs.is_empty() {
        return Ok(());
    }
    for j in jobs.iter() {
        log(
            "info",
            &format!(
                "{} {} {}",
                if let Some(target) = &j.repair {
                    format!("移除辅种任务 {}（保留文件），请求校验外站原种", target.hash)
                } else if j.takeover {
                    "接管".into()
                } else {
                    "新增".into()
                },
                j.task.hash,
                j.task.name.escape_debug()
            ),
        )
    }
    let choice = Input::<String>::new()
        .with_prompt(format!(
            "{} 个候选任务 [a] 全部执行 / [s] 逐个确认 / [q] 退出",
            jobs.len()
        ))
        .default("q".to_owned())
        .validate_with(|s: &String| {
            if matches!(s.as_str(), "a" | "s" | "q") {
                Ok(())
            } else {
                Err("请输入 a、s 或 q")
            }
        })
        .interact_text()?;
    match choice.as_str() {
        "a" => (),
        "s" => {
            let mut chosen = vec![];
            for j in jobs.drain(..) {
                if Confirm::new()
                    .with_prompt(j.task.name.escape_debug().to_string())
                    .default(false)
                    .interact()?
                {
                    chosen.push(j)
                }
            }
            *jobs = chosen
        }
        _ => jobs.clear(),
    }
    Ok(())
}
fn execute_repairs(s: &Sessions, db: &Db, uid: u64, jobs: &[Job], r: &mut Report) -> Result<()> {
    for job in jobs {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        let bt = &s.clients[job.idx];
        let client = &bt.c.id;
        let target = job.repair.as_ref().context("缺少待修复的本站任务")?;
        db.invalidate(client, &job.task.hash)?;
        db.invalidate(client, &target.hash)?;
        let result = match bt.repair_source(&job.task, target, &job.pieces, uid) {
            Ok(()) => "recheck_requested",
            Err(e) => {
                if r.web_account.is_some() {
                    r.rows[job.row]["reason"] =
                        json!("修复未完成，请核对原种和本站任务的实时进度及校验状态");
                }
                r.error(e.context(format!(
                    "{} {} 修复失败，请检查下载器任务状态",
                    client, target.hash
                )));
                "failed"
            }
        };
        r.rows[job.row]["result"] = json!(result);
        log("info", &format!("{client} {} {result}", target.hash));
    }
    Ok(())
}
fn execute(
    s: &Sessions,
    c: &Config,
    db: &Db,
    uid: u64,
    jobs: &[Job],
    r: &mut Report,
) -> Result<()> {
    let mut last = None::<Instant>;
    let mut done = 0;
    for chunk in jobs.chunks(c.yemapt.download_concurrency) {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        crate::progress("下载目标种子", done, jobs.len());
        let downloads = parallel(chunk, chunk.len(), |j| s.api.download(j.id, uid, &j.pieces));
        done += chunk.len();
        crate::progress("下载目标种子", done, jobs.len());
        for (j, result) in chunk.iter().zip(downloads) {
            if STOP.load(Ordering::Relaxed) {
                return Ok(());
            }
            let bt = &s.clients[j.idx];
            let client = &bt.c.id;
            let mut stage = "获取目标种子失败，请核对账号权限和站点收录状态";
            let action = (|| -> Result<_> {
                let mut id = j.id;
                let torrent = match result {
                    Err(e)
                        if c.cache.pt_pieces.auto_refresh_on_stale_id
                            && e.is::<crate::http::StaleId>() =>
                    {
                        db.forget(&j.pieces)?;
                        let fresh = s
                            .api
                            .query(std::slice::from_ref(&j.pieces))?
                            .get(&j.pieces)
                            .copied();
                        db.put_pt(&j.pieces, fresh)?;
                        id = fresh.context("旧种失效，站点已无同源种子")?;
                        r.rows[j.row]["torrent_id"] = json!(id);
                        s.api.download(id, uid, &j.pieces)?
                    }
                    x => x?,
                };
                stage = "记录元数据失败，请检查缓存库写入权限";
                db.remember(&j.pieces, id, &torrent.files, torrent.multi)?;
                db.put_local(
                    &torrent.hash,
                    &torrent.pieces,
                    torrent.files.iter().map(|f| f.1).sum(),
                    torrent.files.len(),
                )?;
                if let Some(last) = last {
                    crate::wait_before_next(
                        bt.c.seed
                            .policy
                            .add_interval
                            .duration()
                            .saturating_sub(last.elapsed()),
                    )?
                }
                if STOP.load(Ordering::Relaxed) {
                    return Ok("interrupted");
                }
                db.invalidate(client, &j.task.hash)?;
                db.invalidate(client, &torrent.hash)?;
                stage = "下载器写入失败，请核对任务状态、目录映射和下载器权限";
                let result = bt.inject(&j.task, &torrent, j.takeover);
                last = Some(Instant::now());
                result
            })();
            let outcome = match action {
                Ok(out) => {
                    match out {
                        "added" => r.added += 1,
                        "taken_over" => r.taken += 1,
                        _ => (),
                    }
                    out
                }
                Err(e) => {
                    if r.web_account.is_some() {
                        r.rows[j.row]["reason"] = json!(stage);
                    }
                    r.error(e.context(format!(
                        "{} {} 执行失败，请核对下载器任务状态",
                        client, j.task.hash
                    )));
                    "failed"
                }
            };
            r.rows[j.row]["result"] = json!(outcome);
            log("info", &format!("{client} {} {outcome}", j.task.hash));
        }
    }
    Ok(())
}
pub fn run(s: &mut Sessions, c: &Config, db: &Db, args: &SeedArgs, trigger: &str) -> Result<Value> {
    run_checked(s, c, db, args, trigger, None)
}

/// UI approvals are bound to the server's preview, including repair source,
/// target id and ownership. Reject a changed plan before performing any write.
pub(crate) fn run_checked(
    s: &mut Sessions,
    c: &Config,
    db: &Db,
    args: &SeedArgs,
    trigger: &str,
    approved: Option<&[Value]>,
) -> Result<Value> {
    let start = db::now();
    let uid = s.api.user()?;
    let mut r = Report {
        failed: s.missing,
        web_account: trigger.starts_with("web").then_some(uid),
        ..Report::default()
    };
    let mut jobs = if args.repairing() {
        plan_repairs(s, uid, args, &mut r)?
    } else {
        let mut groups = vec![];
        let mut active = 0;
        for (i, bt) in s.clients.iter_mut().enumerate() {
            let result = bt.list(&args.info_hash).or_else(|e| {
                if matches!(trigger, "daemon" | "event") {
                    bt.login()?;
                    bt.list(&args.info_hash)
                } else {
                    Err(e)
                }
            });
            match result {
                Ok(tasks) => {
                    active += 1;
                    groups.extend(scan(bt, i, tasks, db, &mut r, args)?)
                }
                Err(e) => r.error(e.context(format!("下载器 {} 扫描失败", bt.c.id))),
            }
        }
        if active == 0 {
            bail!("所有下载器均无法扫描")
        }
        plan(groups, s, db, uid, args, &mut r)?
    };
    if let Some(rows) = approved {
        ensure!(
            r.failed == 0
                && jobs.len() == rows.len()
                && jobs.iter().all(|job| {
                    let actual = &r.rows[job.row];
                    rows.iter().any(|row| {
                        [
                            "client",
                            "info_hash",
                            "torrent_id",
                            "pieces_hash",
                            "uid",
                            "status",
                            "source_hash",
                            "account_id",
                        ]
                        .iter()
                        .all(|key| row[*key] == actual[*key])
                    })
                }),
            "任务状态已改变，请重新预演"
        );
    }
    if !args.preview() {
        if !args.yes {
            confirm(&mut jobs)?
        }
        if args.repairing() {
            execute_repairs(s, db, uid, &jobs, &mut r)?;
        } else {
            execute(s, c, db, uid, &jobs, &mut r)?;
        }
    }
    for row in &r.rows {
        *r.counts
            .entry(row["status"].as_str().unwrap_or("unknown").into())
            .or_default() += 1;
    }
    let mut summary = r.summary();
    if args.repairing() {
        summary["actionable"] = json!(
            r.rows
                .iter()
                .filter(|row| row["actionable"] == true)
                .count()
        );
        summary["recheck_requested"] = json!(
            r.rows
                .iter()
                .filter(|row| row["result"] == "recheck_requested")
                .count()
        );
    }
    if args.action.is_none() || args.repairing() {
        db.history(start, trigger, &summary)?
    }
    r.rows.retain(|row| match args.filter() {
        "all" => true,
        "actionable" => row["actionable"] == true,
        "performed" => {
            row["status"] == "failed"
                || matches!(
                    row["result"].as_str(),
                    Some("added" | "taken_over" | "recheck_requested" | "failed")
                )
        }
        "mismatch" => row["layout"] == "mismatch",
        "takeover" => row["status"] == "takeover" || row["status"] == "protected",
        x => row["status"] == x,
    });
    Ok(json!({"summary":summary,"items":r.rows}))
}
