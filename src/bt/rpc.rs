use super::*;
fn capped(n: u64, unit: u64) -> i64 {
    if n == 0 { -1 } else { n.div_ceil(unit) as i64 }
}
impl Bt<'_> {
    fn endpoint(&self, suffix: &str) -> String {
        let base = self.c.url.trim_end_matches('/');
        if base.ends_with(suffix) {
            base.to_owned()
        } else {
            format!("{base}{suffix}")
        }
    }
    pub(super) fn tr(&self, method: &str, args: Value) -> Result<Value> {
        let mut session = self
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Transmission 会话错误"))?;
        for _ in 0..2 {
            let mut r = self
                .http
                .post(self.endpoint("/transmission/rpc"))
                .json(&json!({"method":method,"arguments":args}));
            if !self.c.username.is_empty() || !self.c.password.is_empty() {
                r = r.basic_auth(&self.c.username, Some(&self.c.password))
            }
            if !session.is_empty() {
                r = r.header("X-Transmission-Session-Id", session.as_str())
            }
            let resp = http::request(r)?;
            if resp.status == 409 {
                *session = resp
                    .headers
                    .get("x-transmission-session-id")
                    .context("反代丢失 X-Transmission-Session-Id")?
                    .to_str()?
                    .into();
                continue;
            }
            let resp = resp.check()?;
            let v = resp.json()?;
            ensure!(
                v["result"] == "success",
                "Transmission {method} 失败，检查 RPC 权限和版本\n{}",
                resp.detail
            );
            return Ok(v["arguments"].clone());
        }
        bail!("Transmission Session 协商失败，请检查反向代理")
    }
    pub(super) fn tr_list(&self, ids: &[String]) -> Result<Vec<Task>> {
        let mut args = json!({"fields":["name","hashString","downloadDir","torrentFile","percentDone","leftUntilDone","status","error","secondsSeeding","totalSize","files","trackers","labels"]});
        if !ids.is_empty() {
            args["ids"] = json!(ids)
        }
        let result = self.tr("torrent-get", args)?;
        array(&result["torrents"])?
            .iter()
            .map(|v| {
                let tags: Vec<String> = serde_json::from_value(v["labels"].clone())?;
                let trackers = array(&v["trackers"])?;
                let status = v["status"].as_i64().context("缺少 status")?;
                let complete = v["percentDone"].as_f64() == Some(1.)
                    && v["leftUntilDone"] == 0
                    && v["error"] == 0
                    && matches!(status, 0 | 5 | 6)
                    && array(&v["files"])?
                        .iter()
                        .all(|f| f["bytesCompleted"] == f["length"]);
                Ok(Task {
                    hash: strval(v, "hashString").to_lowercase(),
                    name: strval(v, "name"),
                    dir: strval(v, "downloadDir"),
                    source: strval(v, "torrentFile"),
                    progress_percent: v["percentDone"].as_f64().map(|x| x * 100.0),
                    missing: matches!(status, 0 | 3 | 4)
                        && v["error"] == 0
                        && num(v, "leftUntilDone") > 0
                        && v["percentDone"]
                            .as_f64()
                            .is_some_and(|n| (0.0..1.0).contains(&n)),
                    complete,
                    state: status.to_string(),
                    size: num(v, "totalSize"),
                    seconds: num(v, "secondsSeeding"),
                    category: tags.first().cloned().unwrap_or_default(),
                    tags,
                    trackers: trackers.iter().map(|x| strval(x, "announce")).collect(),
                    tracker_id: trackers.first().and_then(|x| x["id"].as_i64()),
                    files: files(&v["files"], "name", "length")?,
                })
            })
            .collect()
    }
    pub(super) fn tr_apply(&self, a: &Plan) -> Result<()> {
        let p = &self.c.seed.policy;
        let h = &a.torrent.hash;
        let mut labels = a.tags.clone();
        if !a.category.is_empty() {
            labels.retain(|x| x != &a.category);
            labels.insert(0, a.category.clone())
        }
        let mut set = json!({"ids":[h],"labels":labels,"bandwidthPriority":p.bandwidth_priority,"honorsSessionLimits":p.honors_session_limits,
 "uploadLimited":p.upload_limit.0>0,"downloadLimited":a.dl>0,
 "seedRatioMode":if p.ratio_limit == -2.{0}else if p.ratio_limit<0.{2}else{1},
 "seedIdleMode":match p.inactive_seeding_time_limit.0{-2=>0,-1|0=>2,_=>1}});
        if p.upload_limit.0 > 0 {
            set["uploadLimit"] = json!(capped(p.upload_limit.0, 1000))
        }
        if a.dl > 0 {
            set["downloadLimit"] = json!(capped(a.dl, 1000))
        }
        if p.ratio_limit >= 0. {
            set["seedRatioLimit"] = json!(p.ratio_limit)
        }
        if p.inactive_seeding_time_limit.0 > 0 {
            set["seedIdleLimit"] = json!(p.inactive_seeding_time_limit.0)
        }
        if self.version >= 17
            && let Some(group) = &p.group
        {
            set["group"] = json!(group)
        }
        if a.update {
            if self.version >= 17 {
                set["trackerList"] = json!(a.torrent.announce)
            } else {
                set["trackerReplace"] = json!([
                    a.task.tracker_id.context("缺少 tracker ID")?,
                    a.torrent.announce
                ])
            }
        } else {
            let mut args = json!({"metainfo":STANDARD.encode(&a.torrent.bytes),"download-dir":a.task.dir,"paused":true,"bandwidthPriority":p.bandwidth_priority});
            if self.version >= 17 {
                args["labels"] = json!(labels)
            }
            let r = self.tr("torrent-add", args)?;
            ensure!(
                strval(&r["torrent-added"], "hashString").eq_ignore_ascii_case(h),
                "Transmission 未确认添加，可能已存在"
            )
        }
        self.tr("torrent-set", set)?;
        if a.update {
            self.tr("torrent-reannounce", json!({"ids":[h]}))?;
        } else if a.recheck {
            self.recheck(h)?;
        } else if !a.paused {
            self.tr("torrent-start", json!({"ids":[h]}))?;
        }
        Ok(())
    }
    pub(super) fn deluge(&self, method: &str, params: Value) -> Result<Value> {
        let r = send(
            self.http
                .post(self.endpoint("/json"))
                .json(&json!({"method":method,"params":params,"id":1})),
        )?;
        let v = r.json()?;
        ensure!(
            v["error"].is_null() && v.get("result").is_some(),
            "Deluge {method} 失败，请检查 WebUI、daemon 与插件\n{}",
            r.detail
        );
        Ok(v["result"].clone())
    }
    pub(super) fn deluge_login(&mut self) -> Result<()> {
        ensure!(
            self.deluge("auth.login", json!([self.c.password]))? == true,
            "Deluge WebUI password 错误"
        );
        if self.deluge("web.connected", json!([]))? != true {
            let hosts = self.deluge("web.get_hosts", json!([]))?;
            let id = hosts[0][0].as_str().context("没有已配置的 deluged")?;
            self.deluge("web.connect", json!([id]))?;
            ensure!(
                self.deluge("web.connected", json!([]))? == true,
                "deluged 连接失败"
            )
        }
        let version = self.deluge("daemon.get_version", json!([]))?;
        ensure!(
            version.as_str().is_some_and(|v| v.starts_with("2.")),
            "需要 Deluge 2"
        );
        let plugins = self.deluge("core.get_enabled_plugins", json!([]))?;
        self.label = array(&plugins)?.iter().any(|x| x == "Label");
        if !self.label {
            log("warn", "Deluge 未启用 Label，分类和标签将不可用")
        }
        Ok(())
    }
    pub(super) fn deluge_list(&self, ids: &[String]) -> Result<Vec<Task>> {
        let mut keys = vec![
            "name",
            "save_path",
            "progress",
            "state",
            "total_size",
            "total_done",
            "seeding_time",
            "trackers",
            "files",
            "is_finished",
        ];
        if self.label {
            keys.push("label")
        }
        let filter = if ids.is_empty() {
            json!({})
        } else {
            json!({"id":ids})
        };
        let data = self.deluge("core.get_torrents_status", json!([filter, keys]))?;
        data.as_object()
            .context("Deluge 任务列表格式错误")?
            .iter()
            .map(|(h, v)| {
                let label = strval(v, "label");
                let state = strval(v, "state");
                Ok(Task {
                    hash: h.to_lowercase(),
                    name: strval(v, "name"),
                    dir: strval(v, "save_path"),
                    source: String::new(),
                    progress_percent: v["progress"].as_f64(),
                    missing: matches!(state.as_str(), "Paused" | "Downloading" | "Queued")
                        && v["is_finished"] == false
                        && v["progress"]
                            .as_f64()
                            .is_some_and(|n| (0.0..100.0).contains(&n))
                        && v["total_done"]
                            .as_u64()
                            .is_some_and(|n| n < num(v, "total_size")),
                    complete: v["progress"].as_f64() == Some(100.)
                        && v["is_finished"] == true
                        && num(v, "total_done") >= num(v, "total_size")
                        && matches!(state.as_str(), "Seeding" | "Paused" | "Queued"),
                    state,
                    size: num(v, "total_size"),
                    seconds: num(v, "seeding_time"),
                    tags: split(&label),
                    category: label,
                    trackers: array(&v["trackers"])?
                        .iter()
                        .map(|x| strval(x, "url"))
                        .collect(),
                    files: files(&v["files"], "path", "size")?,
                    tracker_id: None,
                })
            })
            .collect()
    }
    pub(super) fn deluge_apply(&self, a: &Plan) -> Result<()> {
        let p = &self.c.seed.policy;
        let h = &a.torrent.hash;
        let mut opts = json!({"max_upload_speed":capped(p.upload_limit.0,1024),"max_download_speed":capped(a.dl,1024),"prioritize_first_last":p.first_last_piece_prio,"sequential_download":p.sequential_download});
        if p.ratio_limit >= 0. {
            opts["stop_at_ratio"] = json!(true);
            opts["stop_ratio"] = json!(p.ratio_limit);
            opts["remove_at_ratio"] = json!(p.remove_at_ratio)
        } else if p.ratio_limit == -1. {
            opts["stop_at_ratio"] = json!(false)
        }
        let label = if a.category.is_empty() {
            a.tags.join("-")
        } else {
            a.category.clone()
        }
        .to_lowercase();
        if self.label && !label.is_empty() {
            let labels = self.deluge("label.get_labels", json!([]))?;
            if !array(&labels)?.iter().any(|x| *x == label) {
                ensure!(p.auto_create_category, "Deluge Label 不存在");
                self.deluge("label.add", json!([label]))?;
            }
        }
        if a.update {
            self.deluge(
                "core.set_torrent_trackers",
                json!([h,[{"url":a.torrent.announce,"tier":0}]]),
            )?;
            self.deluge("core.force_reannounce", json!([[h]]))?;
            self.deluge("core.set_torrent_options", json!([[h], opts]))?;
        } else {
            opts["download_location"] = json!(a.task.dir);
            opts["add_paused"] = json!(a.paused);
            opts["seed_mode"] = json!(a.skip);
            let result = self.deluge(
                "core.add_torrent_file",
                json!(["ympt.torrent", STANDARD.encode(&a.torrent.bytes), opts]),
            )?;
            ensure!(
                result.as_str().is_some_and(|s| s.eq_ignore_ascii_case(h)),
                "Deluge 未确认添加"
            );
            if a.recheck {
                self.recheck(h)?;
            }
        }
        if self.label && !label.is_empty() {
            self.deluge("label.set_torrent", json!([h, label]))?;
        }
        Ok(())
    }
}
