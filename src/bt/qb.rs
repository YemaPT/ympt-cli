use super::*;
use reqwest::blocking::multipart::{Form, Part};
use std::{thread::sleep, time::Duration};
impl Bt<'_> {
    fn qb_url(&self, path: &str) -> String {
        format!("{}/api/v2/{path}", self.c.url.trim_end_matches('/'))
    }
    pub(super) fn qb_login(&mut self) -> Result<()> {
        let r = send(
            self.http
                .post(self.qb_url("auth/login"))
                .header("Referer", &self.c.url)
                .form(&[
                    ("username", &self.c.username),
                    ("password", &self.c.password),
                ]),
        )?;
        ensure!(
            r.text() == "Ok." || r.body.is_empty(),
            "qBittorrent 登录失败，请核对 username / password 和反向代理 SID\n{}",
            r.detail
        );
        let v = send(self.http.get(self.qb_url("app/webapiVersion")))?.text();
        let mut parts = v.trim_start_matches('v').split('.');
        let major = parts.next().context("WebAPI 版本")?.parse::<u64>()?;
        let minor = parts.next().unwrap_or("0").parse::<u64>()?;
        self.version = major * 100 + minor;
        Ok(())
    }
    pub fn preferences(&self) -> Result<()> {
        if self.c.kind == Kind::Qbittorrent {
            let v = send(self.http.get(self.qb_url("app/preferences")))?.json()?;
            if v["auto_tmm_enabled"] == true || self.c.seed.policy.auto_tmm {
                log(
                    "warn",
                    "qBittorrent Auto TMM 已开启，分类可能改变保存路径，请检查 auto_tmm",
                )
            }
        }
        Ok(())
    }
    fn qb_get(&self, op: &str, key: &str, value: &str) -> Result<Value> {
        let mut req = self.http.get(self.qb_url(&format!("torrents/{op}")));
        if !value.is_empty() {
            req = req.query(&[(key, value)])
        }
        send(req)?.json()
    }
    pub(super) fn qb_post(&self, op: &str, params: &[(&str, &str)]) -> Result<()> {
        let r = send(
            self.http
                .post(self.qb_url(&format!("torrents/{op}")))
                .form(params),
        )?;
        ensure!(r.text() != "Fails.", "qBittorrent {op} 失败\n{}", r.detail);
        Ok(())
    }
    pub(super) fn qb_list(&self, ids: &[String]) -> Result<Vec<Task>> {
        array(&self.qb_get("info", "hashes", &ids.join("|"))?)?
            .iter()
            .map(|v| {
                let size = v["total_size"].as_u64().unwrap_or_else(|| num(v, "size"));
                let state = strval(v, "state");
                Ok(Task {
                    hash: if v["infohash_v1"]
                        .as_str()
                        .is_some_and(|s| s.is_empty() || s.bytes().all(|b| b == b'0'))
                        && v["infohash_v2"]
                            .as_str()
                            .is_some_and(|s| v2_hash(s) && s.bytes().any(|b| b != b'0'))
                    {
                        strval(v, "infohash_v2").to_lowercase()
                    } else {
                        strval(v, "hash").to_lowercase()
                    },
                    name: strval(v, "name"),
                    dir: strval(v, "save_path"),
                    source: String::new(),
                    progress_percent: v["progress"].as_f64().map(|x| x * 100.0),
                    missing: matches!(
                        state.as_str(),
                        "pausedDL"
                            | "stoppedDL"
                            | "downloading"
                            | "stalledDL"
                            | "queuedDL"
                            | "forcedDL"
                    ) && v["progress"]
                        .as_f64()
                        .is_some_and(|n| (0.0..1.0).contains(&n))
                        && num(v, "amount_left") > 0,
                    complete: v["progress"].as_f64() == Some(1.)
                        && v["amount_left"].as_u64() == Some(0)
                        && !state.is_empty()
                        && v["completed"].as_u64().is_none_or(|n| n >= size),
                    state,
                    size,
                    seconds: num(v, "seeding_time"),
                    category: strval(v, "category"),
                    tags: split(&strval(v, "tags")),
                    ..Task::default()
                })
            })
            .collect()
    }
    pub(super) fn qb_trackers(&self, h: &str) -> Result<Vec<String>> {
        Ok(array(&self.qb_get("trackers", "hash", h)?)?
            .iter()
            .map(|v| strval(v, "url"))
            .filter(|s| s.contains("://"))
            .collect())
    }
    pub(super) fn qb_pieces(&self, h: &str) -> Result<String> {
        let result = (|| {
            let mut bytes = Vec::new();
            for v in array(&self.qb_get("pieceHashes", "hash", h)?)? {
                let s = v.as_str().context("分片格式错误")?;
                ensure!(valid_hash(s), "分片长度错误");
                bytes.extend(hex::decode(s)?)
            }
            pieces(&bytes)
        })();
        if result.is_ok() {
            return result;
        }
        let torrent = Torrent::read(
            send(
                self.http
                    .get(self.qb_url("torrents/export"))
                    .query(&[("hash", h)]),
            )?
            .body,
        )?;
        ensure!(torrent.hash == h, "导出种子 info_hash 不一致");
        Ok(torrent.pieces)
    }
    pub(super) fn qb_layout(&self, h: &str) -> Result<Files> {
        files(&self.qb_get("files", "hash", h)?, "name", "size")
    }
    pub(super) fn qb_files(&self, h: &str) -> Result<Files> {
        let v = self.qb_get("files", "hash", h)?;
        ensure!(
            array(&v)?
                .iter()
                .all(|f| f["progress"].as_f64().is_none_or(|n| n == 1.)),
            "部分文件未下载完成"
        );
        files(&v, "name", "size")
    }
    fn wait_qb(&self, h: &str, present: bool) -> Result<()> {
        for _ in 0..30 {
            if self.qb_list(&[h.into()])?.iter().any(|t| t.hash == h) == present {
                return Ok(());
            }
            sleep(Duration::from_millis(100))
        }
        bail!("等待 qBittorrent 更新任务超时 {h}")
    }
    pub(super) fn qb_apply(&self, a: &Plan) -> Result<()> {
        let p = &self.c.seed.policy;
        let h = &a.torrent.hash;
        let tags = a.tags.join(",");
        let category = &a.category;
        if !category.is_empty()
            && p.auto_create_category
            && self.qb_get("categories", "", "")?.get(category).is_none()
        {
            self.qb_post(
                "createCategory",
                &[("category", category), ("savePath", "")],
            )?;
        }
        let up = p.upload_limit.0.to_string();
        let dl = a.dl.to_string();
        let ratio = p.ratio_limit.to_string();
        let seeding = p.seeding_time_limit.0.to_string();
        let idle = p.inactive_seeding_time_limit.0.to_string();
        if a.update {
            self.qb_post(
                "editTracker",
                &[
                    ("hash", h),
                    ("origUrl", &a.task.trackers[0]),
                    ("url", &a.task.trackers[0]),
                    ("newUrl", &a.torrent.announce),
                ],
            )?;
            self.qb_post("reannounce", &[("hashes", h)])?;
            self.qb_post(
                "setAutoManagement",
                &[("hashes", h), ("enable", &p.auto_tmm.to_string())],
            )?;
            if !category.is_empty() {
                self.qb_post("setCategory", &[("hashes", h), ("category", category)])?
            }
            if !tags.is_empty() {
                self.qb_post("addTags", &[("hashes", h), ("tags", &tags)])?
            }
            self.qb_post("setUploadLimit", &[("hashes", h), ("limit", &up)])?;
            self.qb_post("setDownloadLimit", &[("hashes", h), ("limit", &dl)])?;
            return self.qb_post(
                "setShareLimits",
                &[
                    ("hashes", h),
                    ("ratioLimit", &ratio),
                    ("seedingTimeLimit", &seeding),
                    ("inactiveSeedingTimeLimit", &idle),
                    ("shareLimitAction", "Stop"),
                    ("shareLimitsMode", "Default"),
                ],
            );
        }
        let layout = match p.content_layout {
            Layout::Original => "Original",
            Layout::Subfolder => "Subfolder",
            Layout::NoSubfolder => "NoSubfolder",
        };
        let v5 = self.version >= 211;
        let form = Form::new()
            .part(
                "torrents",
                Part::bytes(a.torrent.bytes.clone()).file_name("ympt.torrent"),
            )
            .text("savepath", a.task.dir.clone())
            .text("category", category.clone())
            .text("tags", tags)
            .text("autoTMM", p.auto_tmm.to_string())
            .text("upLimit", up)
            .text("dlLimit", dl)
            .text("ratioLimit", ratio)
            .text("seedingTimeLimit", seeding)
            .text("inactiveSeedingTimeLimit", idle)
            .text("shareLimitAction", "Stop")
            .text("shareLimitsMode", "Default")
            .text("contentLayout", layout)
            .text("skip_checking", a.skip.to_string())
            .text(if v5 { "stopped" } else { "paused" }, a.paused.to_string())
            .text("sequentialDownload", p.sequential_download.to_string())
            .text("firstLastPiecePrio", p.first_last_piece_prio.to_string());
        let r = send(self.http.post(self.qb_url("torrents/add")).multipart(form))?;
        // WebAPI 2.15 returns a JSON result instead of the legacy Ok. response.
        if r.text() != "Ok." && !r.body.is_empty() {
            let v = r.json().context("qBittorrent 拒绝添加，请检查分类及目录")?;
            ensure!(
                v["failure_count"] == 0
                    && (num(&v, "pending_count") > 0
                        || array(&v["added_torrent_ids"])?
                            .iter()
                            .any(|id| id.as_str().is_some_and(|id| id.eq_ignore_ascii_case(h)))),
                "qBittorrent 未确认目标哈希，检查重复任务、分类及目录\n{}",
                r.detail
            );
        }
        self.wait_qb(h, true)?;
        if a.recheck {
            let rename = a.mismatch && p.layout_mismatch_policy == Mismatch::AutoRename;
            if rename {
                self.align(h, &a.task.files)?
            }
            self.recheck(h)?;
            if rename && !p.add_paused {
                for _ in 0..20 {
                    sleep(Duration::from_millis(250));
                    if self
                        .qb_list(std::slice::from_ref(h))?
                        .iter()
                        .any(|t| t.hash == *h && t.complete)
                    {
                        self.qb_post(
                            "setDownloadLimit",
                            &[("hashes", h), ("limit", &p.download_limit.0.to_string())],
                        )?;
                        return self.qb_post(if v5 { "start" } else { "resume" }, &[("hashes", h)]);
                    }
                }
                log("warn", "重校验尚未完成，保留暂停状态，请核验后恢复")
            }
        }
        Ok(())
    }
    fn align(&self, h: &str, target: &Files) -> Result<()> {
        let mut current = files(&self.qb_get("files", "hash", h)?, "name", "size")?;
        ensure!(
            target.len() == current.len() && target.iter().zip(&current).all(|(a, b)| a.1 == b.1),
            "文件边界不同，保持暂停"
        );
        if let (Some((from, _)), Some((to, _))) = (
            current.first().and_then(|x| x.0.split_once('/')),
            target.first().and_then(|x| x.0.split_once('/')),
        ) && from != to
            && current.iter().all(|x| x.0.starts_with(&format!("{from}/")))
            && target.iter().all(|x| x.0.starts_with(&format!("{to}/")))
        {
            self.qb_post(
                "renameFolder",
                &[("hash", h), ("oldPath", from), ("newPath", to)],
            )?;
            let prefix = format!("{from}/");
            for x in &mut current {
                x.0 = x.0.replacen(&prefix, &format!("{to}/"), 1)
            }
            self.wait_layout(h, &current)?;
        }
        for ((old, _), (new, _)) in current.iter().zip(target) {
            if old != new {
                ensure!(
                    !current.iter().any(|x| x.0 == *new),
                    "重命名路径冲突，保持暂停"
                );
                self.qb_post(
                    "renameFile",
                    &[("hash", h), ("oldPath", old), ("newPath", new)],
                )?
            }
        }
        self.wait_layout(h, target)
    }
    fn wait_layout(&self, h: &str, target: &Files) -> Result<()> {
        // Renames are queued by WebAPI. Rechecking the old name too early
        // leaves the torrent at 0% even when all the data is present.
        for _ in 0..50 {
            sleep(Duration::from_millis(100));
            let actual = files(&self.qb_get("files", "hash", h)?, "name", "size")?;
            if actual == *target
                && self.qb_list(&[h.into()])?.iter().any(|t| {
                    t.hash == h
                        && matches!(
                            t.state.as_str(),
                            "stoppedDL" | "stoppedUP" | "pausedDL" | "pausedUP"
                        )
                })
            {
                return Ok(());
            }
        }
        bail!("未确认重命名后的布局及暂停状态，保持暂停")
    }
}
