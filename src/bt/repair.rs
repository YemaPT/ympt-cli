use super::*;
use std::time::Duration;

impl Bt<'_> {
    pub fn external(&self, t: &Task) -> bool {
        !t.trackers.is_empty()
            && t.trackers.iter().all(|u| {
                !is_site(u, self.domains)
                    && reqwest::Url::parse(u).is_ok_and(|url| {
                        url.host_str().is_some() && matches!(url.scheme(), "http" | "https" | "udp")
                    })
            })
    }
    pub fn partial_layout(&self, t: &Task) -> Result<Files> {
        if self.c.kind == Kind::Qbittorrent {
            self.qb_layout(&t.hash)
        } else {
            self.layout(t)
        }
    }
    pub(super) fn recheck(&self, h: &str) -> Result<()> {
        match self.c.kind {
            Kind::Qbittorrent => self.qb_post("recheck", &[("hashes", h)])?,
            Kind::Transmission => {
                self.tr("torrent-verify", json!({"ids":[h]}))?;
            }
            Kind::Deluge => {
                self.deluge("core.force_recheck", json!([[h]]))?;
            }
            Kind::Rtorrent => {
                self.xml("d.check_hash", &[json!(h.to_uppercase())])?;
            }
        }
        Ok(())
    }
    pub fn repair_source(&self, old: &Task, target: &Task, pieces: &str, uid: u64) -> Result<()> {
        ensure!(
            old.hash != target.hash
                && self.external(old)
                && target.trackers.len() == 1
                && owner(&target.trackers[0], self.domains).is_some_and(|(user, _)| user == uid),
            "无法确认外站原种或本站归属，保留任务"
        );
        let ids = [old.hash.clone(), target.hash.clone()];
        let live = self.list(&ids)?;
        let source = live
            .iter()
            .find(|t| t.hash == old.hash)
            .context("找不到原种")?;
        let new = live
            .iter()
            .find(|t| t.hash == target.hash)
            .context("找不到本站任务")?;
        ensure!(
            source.complete
                && new.missing
                && source.dir == old.dir
                && new.dir == old.dir
                && self.layout(source)? == old.files
                && self.partial_layout(new)? == old.files
                && self.pieces(source)? == pieces
                && self.pieces(new)? == pieces,
            "原种或本站任务状态、布局或分片变化，保留任务"
        );
        // Metadata reads can be slow on remote mounts. Recheck ownership and progress last.
        let fresh = self.list(&ids)?;
        let source = fresh
            .iter()
            .find(|t| t.hash == old.hash)
            .context("原种已移除")?;
        let new = fresh
            .iter()
            .find(|t| t.hash == target.hash)
            .context("本站任务已移除")?;
        ensure!(
            source.complete
                && source.dir == old.dir
                && new.missing
                && new.dir == old.dir
                && self.trackers(source)? == old.trackers
                && self.trackers(new)? == target.trackers,
            "移除前任务进度、目录或归属变化，保留任务"
        );
        crate::wait_before_next(Duration::ZERO)?;
        self.remove_task(&target.hash)?;
        // Wait only for asynchronous removal, never for hash verification.
        for _ in 0..30 {
            let tasks = self.list(&ids)?;
            let source = tasks
                .iter()
                .find(|t| t.hash == old.hash)
                .context("移除本站任务后找不到原种")?;
            if tasks.len() == 1 {
                ensure!(
                    source.complete
                        && source.dir == old.dir
                        && self.trackers(source)? == old.trackers
                        && self.layout(source)? == old.files,
                    "本站任务已移除，原种已变化，未请求校验"
                );
                return self
                    .recheck(&old.hash)
                    .context("本站任务已移除，原种校验请求失败");
            }
            crate::wait_before_next(Duration::from_millis(100))?;
        }
        bail!("未确认本站任务已移除，未请求原种校验")
    }
}
