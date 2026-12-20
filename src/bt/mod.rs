mod qb;
mod repair;
mod rpc;
mod rt;
use crate::{
    config::*,
    domain::*,
    http::{self, send},
    log,
    source::Pool,
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::blocking::Client as Http;
use serde_json::{Value, json};
use std::sync::Mutex;

pub struct Bt<'a> {
    pub c: &'a Client,
    pub domains: &'a [String],
    http: Http,
    pool: Pool,
    session: Mutex<String>,
    version: u64,
    label: bool,
}
fn strval(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn num(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}
fn array(v: &Value) -> Result<&Vec<Value>> {
    v.as_array().context("下载器应返回数组")
}
fn split(s: &str) -> Vec<String> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}
fn files(v: &Value, path: &str, length: &str) -> Result<Files> {
    array(v)?
        .iter()
        .map(|f| {
            let name = strval(f, path);
            ensure!(safe_path(&name), "不安全的源文件路径");
            Ok((name, f[length].as_u64().context("缺少文件大小")?))
        })
        .collect()
}
pub struct Plan<'a> {
    pub task: &'a Task,
    pub torrent: &'a Torrent,
    pub category: String,
    pub tags: Vec<String>,
    pub paused: bool,
    pub skip: bool,
    pub mismatch: bool,
    pub recheck: bool,
    pub dl: u64,
    pub update: bool,
}
impl<'a> Bt<'a> {
    pub fn connect(c: &'a Client, domains: &'a [String], proxy_mode: ProxyMode) -> Result<Self> {
        let mut h = reqwest::header::HeaderMap::new();
        for (k, v) in &c.headers {
            h.insert(
                reqwest::header::HeaderName::from_bytes(k.as_bytes())?,
                v.parse()?,
            );
        }
        let http = http::apply_proxy(
            http::builder(c.timeout.duration()),
            proxy_mode,
            c.proxy.as_deref(),
            &format!("clients[{}].proxy", c.id),
        )?
        .cookie_store(true)
        .default_headers(h)
        .danger_accept_invalid_certs(c.tls_skip_verify)
        .build()?;
        let mut bt = Self {
            c,
            domains,
            http,
            pool: Pool::new(c, proxy_mode)?,
            session: Mutex::new(String::new()),
            version: 0,
            label: false,
        };
        bt.login()?;
        Ok(bt)
    }
    pub fn login(&mut self) -> Result<()> {
        match self.c.kind {
            Kind::Qbittorrent => self.qb_login()?,
            Kind::Transmission => {
                let v = self.tr("session-get", json!({}))?;
                self.version = num(&v, "rpc-version");
                ensure!(self.version >= 16, "需要 Transmission 3 或更高版本")
            }
            Kind::Deluge => self.deluge_login()?,
            Kind::Rtorrent => {
                self.xml("system.client_version", &[])?;
            }
        }
        Ok(())
    }
    pub fn list(&self, ids: &[String]) -> Result<Vec<Task>> {
        let mut tasks = match self.c.kind {
            Kind::Qbittorrent => self.qb_list(ids)?,
            Kind::Transmission => self.tr_list(ids)?,
            Kind::Deluge => self.deluge_list(ids)?,
            Kind::Rtorrent => self.rt_list(ids)?,
        };
        tasks.retain(|t| ids.is_empty() || ids.contains(&t.hash));
        for t in &mut tasks {
            ensure!(
                valid_hash(&t.hash) || v2_hash(&t.hash),
                "下载器返回无效 info_hash"
            );
            t.complete &= !t.dir.is_empty()
                && !t.state.to_ascii_lowercase().starts_with("checking")
                && !matches!(
                    t.state.to_lowercase().as_str(),
                    "error"
                        | "missingfiles"
                        | "moving"
                        | "allocating"
                        | "unknown"
                        | "checkingresumedata"
                        | "checking resume data"
                        | "queued for checking"
                );
        }
        Ok(tasks)
    }
    pub fn trackers(&self, t: &Task) -> Result<Vec<String>> {
        if self.c.kind == Kind::Qbittorrent {
            self.qb_trackers(&t.hash)
        } else {
            Ok(t.trackers.clone())
        }
    }
    pub fn pieces(&self, t: &Task) -> Result<String> {
        let s = &self.c.torrent_source;
        if s.mode == Mode::Api {
            match self.qb_pieces(&t.hash) {
                Ok(p) => return Ok(p),
                Err(e) => {
                    if e.is::<UnsupportedV2>() || s.root.is_empty() && s.path_mappings.is_empty() {
                        return Err(e);
                    }
                }
            }
        }
        let path = if t.source.is_empty() {
            format!(
                "{}.torrent",
                if self.c.kind == Kind::Rtorrent {
                    t.hash.to_uppercase()
                } else {
                    t.hash.clone()
                }
            )
        } else {
            t.source.clone()
        };
        let torrent = Torrent::read(self.pool.read(self.c, &path)?)?;
        ensure!(
            torrent.hash == t.hash,
            ".torrent 的 info_hash 与下载器不一致，检查 torrent_source.path_mappings"
        );
        Ok(torrent.pieces)
    }
    pub fn layout(&self, t: &Task) -> Result<Files> {
        let files = if self.c.kind == Kind::Qbittorrent {
            self.qb_files(&t.hash)?
        } else {
            t.files.clone()
        };
        ensure!(
            !files.is_empty() && files.iter().all(|(name, _)| safe_path(name)),
            "无法确定实际文件布局"
        );
        Ok(files)
    }
    fn confirm_replacement(&self, old: &Task, torrent: &Torrent, ids: &[String]) -> Result<()> {
        use std::time::{Duration, Instant};
        let p = &self.c.seed.policy;
        let started = Instant::now();
        let mut requested = false;
        let mut interval = Duration::from_millis(250);
        let h = &torrent.hash;
        loop {
            let remaining = p
                .replace_verify_timeout
                .duration()
                .saturating_sub(started.elapsed());
            ensure!(
                !remaining.is_zero(),
                "新任务校验或启动超时，保留原任务，请核对下载器"
            );
            crate::wait_before_next(remaining.min(interval))?;
            interval = (interval * 2).min(Duration::from_secs(3));
            let fresh = self.list(ids)?;
            let source = fresh
                .iter()
                .find(|x| x.hash == old.hash)
                .context("原任务已变化")?;
            let target = fresh
                .iter()
                .find(|x| x.hash == *h)
                .context("添加未确认，保留原任务")?;
            ensure!(
                source.complete && source.dir == old.dir && target.dir == old.dir,
                "源任务状态或目录变化，保留原任务"
            );
            if !target.complete {
                continue;
            }
            ensure!(
                self.trackers(source)? == old.trackers
                    && self.layout(source)? == old.files
                    && self.layout(target)? == old.files
                    && self.trackers(target)? == std::slice::from_ref(&torrent.announce),
                "未能确认新旧任务布局或归属，保留原任务"
            );
            ensure!(
                started.elapsed() < p.replace_verify_timeout.duration(),
                "新任务确认超时，保留原任务"
            );
            if p.add_paused {
                return Ok(());
            }
            if requested {
                let active = match self.c.kind {
                    Kind::Qbittorrent => matches!(
                        target.state.as_str(),
                        "uploading" | "stalledUP" | "queuedUP" | "forcedUP"
                    ),
                    Kind::Transmission => matches!(target.state.as_str(), "5" | "6"),
                    Kind::Deluge => matches!(target.state.as_str(), "Seeding" | "Queued"),
                    Kind::Rtorrent => self.xml("d.state", &[json!(h.to_uppercase())])? == 1,
                };
                if active {
                    return Ok(());
                }
                continue;
            }
            match self.c.kind {
                Kind::Qbittorrent => self.qb_post(
                    if self.version >= 211 {
                        "start"
                    } else {
                        "resume"
                    },
                    &[("hashes", h)],
                )?,
                Kind::Transmission => {
                    self.tr("torrent-start", json!({"ids":[h]}))?;
                }
                Kind::Deluge => {
                    self.deluge("core.resume_torrent", json!([[h]]))?;
                }
                Kind::Rtorrent => {
                    self.xml("d.start", &[json!(h.to_uppercase())])?;
                }
            }
            requested = true;
            interval = Duration::from_millis(250);
        }
    }
    fn remove_task(&self, h: &str) -> Result<()> {
        match self.c.kind {
            Kind::Qbittorrent => {
                self.qb_post("delete", &[("hashes", h), ("deleteFiles", "false")])?
            }
            Kind::Transmission => {
                self.tr(
                    "torrent-remove",
                    json!({"ids":[h],"delete-local-data":false}),
                )?;
            }
            Kind::Deluge => ensure!(
                self.deluge("core.remove_torrent", json!([h, false]))? == true,
                "Deluge 移除失败"
            ),
            Kind::Rtorrent => {
                self.xml("d.erase", &[json!(h.to_uppercase())])?;
            }
        }
        Ok(())
    }
    pub fn inject(&self, old: &Task, torrent: &Torrent, takeover: bool) -> Result<&'static str> {
        let p = &self.c.seed.policy;
        // Always re-read mutable client state immediately before any write.
        let mut ids = vec![old.hash.clone()];
        if torrent.hash != old.hash {
            ids.push(torrent.hash.clone())
        }
        let live = self.list(&ids)?;
        if torrent.hash != old.hash && live.iter().any(|x| x.hash == torrent.hash) {
            return Ok("already_present");
        }
        let mut t = live
            .into_iter()
            .find(|x| x.hash == old.hash)
            .context("源任务已移除")?;
        ensure!(t.complete && t.dir == old.dir, "源任务状态或目录已改变");
        t.trackers = self.trackers(&t)?;
        if takeover {
            let identity = |x: &Task| {
                x.trackers
                    .iter()
                    .filter(|u| is_site(u, self.domains))
                    .map(|u| owner(u, self.domains))
                    .collect::<Vec<_>>()
            };
            ensure!(
                identity(&t) == identity(old) && identity(&t).len() == 1 && t.trackers.len() == 1,
                "接管前归属变化或多 Tracker 混合任务，保留旧任务"
            );
        } else {
            ensure!(
                torrent.hash != t.hash && !t.trackers.iter().any(|u| is_site(u, self.domains)),
                "源任务与目标冲突，保留原任务"
            )
        }
        t.files = self.layout(&t)?;
        let layout = if self.c.kind == Kind::Qbittorrent {
            p.content_layout
        } else {
            Layout::Original
        };
        let target = crate::domain::layout(&torrent.files, torrent.multi, layout);
        let mut mismatch = t.files != target;
        let linked = mismatch && !takeover && p.link_dir.is_some();
        if linked && let Some(dir) = &p.link_dir {
            t.dir = crate::links::create(self.c, &t, torrent, &target, dir)?;
            t.files = target;
            mismatch = false;
        }
        if mismatch && p.layout_mismatch_policy == Mismatch::Skip {
            return Ok("mismatch");
        }
        let update = takeover && torrent.hash == t.hash;
        let replace = takeover && !update;
        if replace && (p.takeover_mode != Takeover::Replace || mismatch) {
            return Ok("protected");
        }
        let (category, tags) = t.labels(p, takeover);
        let recheck = replace || linked || mismatch;
        let plan = Plan {
            task: &t,
            torrent,
            category,
            tags,
            paused: p.add_paused || recheck,
            skip: !recheck && p.skip_checking != Skip::Never,
            recheck,
            mismatch,
            dl: if mismatch { 1024 } else { p.download_limit.0 },
            update,
        };
        match self.c.kind {
            Kind::Qbittorrent => self.qb_apply(&plan)?,
            Kind::Transmission => self.tr_apply(&plan)?,
            Kind::Deluge => self.deluge_apply(&plan)?,
            Kind::Rtorrent => self.rt_apply(&plan)?,
        }
        if replace {
            self.confirm_replacement(&t, torrent, &ids)?;
            self.remove_task(&t.hash)?;
        }
        Ok(if takeover { "taken_over" } else { "added" })
    }
}
