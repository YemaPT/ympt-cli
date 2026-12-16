use crate::{config::*, domain::Files};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
pub struct Db<'a> {
    pub conn: Connection,
    c: &'a Cache,
    path: PathBuf,
}
pub fn now() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}
fn expires(ttl: Time) -> i64 {
    if ttl.0 == 0 {
        i64::MAX
    } else {
        now() + ttl.0 as i64
    }
}
impl<'a> Db<'a> {
    pub fn open(home: &Path, c: &'a Cache) -> Result<Self> {
        let path = resolve(home, &c.path);
        let conn = if c.backend == Backend::Memory {
            Connection::open_in_memory()?
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?
            }
            Connection::open(&path)
                .with_context(|| format!("检查 cache.path {} 写权限", path.display()))?
        };
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        conn.execute_batch(include_str!("schema.sql"))?;
        Ok(Self { conn, c, path })
    }
    pub fn local(&self, h: &str) -> Result<Option<String>> {
        if !(self.c.enabled && self.c.local_pieces.enabled) {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare_cached(
            "UPDATE local_pieces_cache SET last_seen_at=?2
             WHERE info_hash=?1 AND expires_at>?2 RETURNING pieces_hash",
        )?;
        Ok(stmt.query_row(params![h, now()], |r| r.get(0)).optional()?)
    }
    pub fn related_hashes(&self, pieces: &str) -> Result<Vec<String>> {
        if !(self.c.enabled && self.c.local_pieces.enabled) {
            return Ok(vec![]);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT info_hash FROM local_pieces_cache WHERE pieces_hash=? AND expires_at>?",
        )?;
        Ok(stmt
            .query_map(params![pieces, now()], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?)
    }
    pub fn put_local(&self, h: &str, p: &str, size: u64, count: usize) -> Result<()> {
        if self.c.enabled && self.c.local_pieces.enabled {
            self.conn
                .prepare_cached("INSERT OR REPLACE INTO local_pieces_cache VALUES(?,?,?,?,?,?)")?
                .execute(params![
                    h,
                    p,
                    size,
                    count,
                    now(),
                    expires(self.c.local_pieces.ttl)
                ])?;
        }
        Ok(())
    }
    pub fn pt(&self, p: &str) -> Result<Option<Option<u64>>> {
        let c = &self.c.pt_pieces;
        if !(self.c.enabled && c.enabled) {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT torrent_id FROM pt_pieces_cache
             WHERE pieces_hash=? AND expires_at>? AND (torrent_id IS NOT NULL OR ?)",
        )?;
        Ok(stmt
            .query_row(
                params![p, now(), c.negative_cache && c.miss_ttl.0 > 0],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn put_pt(&self, p: &str, id: Option<u64>) -> Result<()> {
        let c = &self.c.pt_pieces;
        if self.c.enabled && c.enabled {
            if id.is_none() && (!c.negative_cache || c.miss_ttl.0 == 0) {
                return self.forget(p);
            }
            let mut stmt = self.conn.prepare_cached(
                "INSERT INTO pt_pieces_cache VALUES(?,?,?,?,NULL)
                 ON CONFLICT(pieces_hash) DO UPDATE SET
                    layout=CASE WHEN torrent_id=excluded.torrent_id THEN layout END,
                    torrent_id=excluded.torrent_id,
                    queried_at=excluded.queried_at,
                    expires_at=excluded.expires_at",
            )?;
            let ttl = if id.is_some() { c.hit_ttl } else { c.miss_ttl };
            stmt.execute(params![p, id, now(), expires(ttl)])?;
        }
        Ok(())
    }
    pub fn forget(&self, p: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM pt_pieces_cache WHERE pieces_hash=?", [p])?;
        Ok(())
    }
    pub fn layout(&self, p: &str, id: u64) -> Result<Option<(Files, bool)>> {
        if !self.c.enabled || !self.c.pt_pieces.enabled {
            return Ok(None);
        }
        let s: Option<String> = self
            .conn
            .query_row(
                "SELECT layout FROM pt_pieces_cache
             WHERE pieces_hash=? AND torrent_id=? AND layout IS NOT NULL",
                params![p, id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(s.map(|s| serde_json::from_str(&s)).transpose()?)
    }
    pub fn remember(&self, p: &str, id: u64, files: &Files, multi: bool) -> Result<()> {
        if self.c.enabled && self.c.pt_pieces.enabled {
            self.conn.execute(
                "UPDATE pt_pieces_cache SET layout=? WHERE pieces_hash=? AND torrent_id=?",
                params![serde_json::to_string(&(files, multi))?, p, id],
            )?;
        }
        Ok(())
    }
    pub fn trackers(&self, id: &str, h: &str, domains: &[String]) -> Result<Option<Vec<String>>> {
        if !(self.c.enabled && self.c.client_trackers.enabled) {
            return Ok(None);
        }
        let data: Option<String> = self
            .conn
            .prepare_cached(
                "SELECT trackers_json FROM client_tracker_cache
             WHERE client_id=? AND info_hash=? AND expires_at>?",
            )?
            .query_row(params![id, h, now()], |r| r.get(0))
            .optional()?;
        let Some(data) = data else { return Ok(None) };
        // Legacy entries were written only under the default domain policy.
        if data.starts_with('[') {
            return if domains.is_empty() {
                Ok(Some(serde_json::from_str(&data)?))
            } else {
                Ok(None)
            };
        }
        #[derive(serde::Deserialize)]
        struct Entry {
            domains: Vec<String>,
            urls: Vec<String>,
        }
        let entry: Entry = serde_json::from_str(&data)?;
        Ok((entry.domains == domains).then_some(entry.urls))
    }
    pub fn put_trackers(&self, id: &str, h: &str, t: &[String], domains: &[String]) -> Result<()> {
        if self.c.enabled && self.c.client_trackers.enabled {
            let sanitized: Vec<_> = t
                .iter()
                .filter_map(|s| {
                    let u = reqwest::Url::parse(s).ok()?;
                    let host = u.host_str()?;
                    let uid = crate::domain::owner(s, domains)
                        .map(|(uid, tid)| {
                            use base64::Engine;
                            format!(
                                "?uid={}",
                                base64::engine::general_purpose::STANDARD
                                    .encode(format!("redacted\t0\t{uid}\t{tid}"))
                            )
                        })
                        .unwrap_or_default();
                    Some(format!("{}://{host}/{uid}", u.scheme()))
                })
                .collect();
            self.conn
                .prepare_cached("INSERT OR REPLACE INTO client_tracker_cache VALUES(?,?,?,?,?)")?
                .execute(params![
                    id,
                    h,
                    if domains.is_empty() {
                        serde_json::to_string(&sanitized)?
                    } else {
                        json!({"domains":domains,"urls":sanitized}).to_string()
                    },
                    now(),
                    expires(self.c.client_trackers.ttl)
                ])?;
        }
        Ok(())
    }
    pub fn invalidate(&self, id: &str, h: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM client_tracker_cache WHERE client_id=? AND info_hash=?",
            [id, h],
        )?;
        Ok(())
    }
    pub fn recent(&self, limit: u16, failed: bool) -> Result<Value> {
        let mut stmt=self.conn.prepare("SELECT run_id,started_at,trigger,scanned,added,taken_over,failed FROM seed_run_history WHERE (?1=0 OR failed>0) ORDER BY run_id DESC LIMIT ?2")?;
        let rows=stmt.query_map(params![failed,limit],|r| Ok(json!({
            "run_id":r.get::<_,i64>(0)?,"started_at":r.get::<_,i64>(1)?,
            "trigger":r.get::<_,String>(2)?,"scanned":r.get::<_,i64>(3)?,
            "added":r.get::<_,i64>(4)?,"taken_over":r.get::<_,i64>(5)?,"failed":r.get::<_,i64>(6)?
        })))?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(json!({"history":rows}))
    }
    pub fn history(&self, start: i64, trigger: &str, s: &Value) -> Result<()> {
        self.conn.execute(
            "INSERT INTO seed_run_history(started_at,trigger,scanned,added,taken_over,failed)
             VALUES(?,?,?,?,?,?)",
            params![
                start,
                trigger,
                s["scanned"].as_u64(),
                s["added"].as_u64(),
                s["taken_over"].as_u64(),
                s["failed"].as_u64()
            ],
        )?;
        self.conn.execute("DELETE FROM seed_run_history WHERE run_id <= (SELECT max(run_id)-500 FROM seed_run_history)",[])?;
        if self.c.auto_prune {
            self.clear("expired")?
        }
        Ok(())
    }
    fn num(&self, q: &str) -> Result<u64> {
        Ok(self.conn.query_row(q, [], |r| r.get(0))?)
    }
    pub fn stats(&self) -> Result<Value> {
        let bytes = if self.c.backend == Backend::Memory {
            0
        } else {
            fs::metadata(&self.path)?.len()
        };
        let mut v = json!({
            "bytes": bytes,
            "hits": self.num("SELECT count(*) FROM pt_pieces_cache WHERE torrent_id IS NOT NULL")?,
            "misses": self.num("SELECT count(*) FROM pt_pieces_cache WHERE torrent_id IS NULL")?,
            "runs": self.num("SELECT count(*) FROM seed_run_history")?
        });
        for t in TABLES {
            v[t] = json!({
                "entries": self.num(&format!("SELECT count(*) FROM {t}"))?,
                "expired": self.num(&format!("SELECT count(*) FROM {t} WHERE expires_at<={}",now()))?
            });
        }
        Ok(v)
    }
    pub fn clear(&self, mode: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        match mode {
            "miss" => {
                tx.execute("DELETE FROM pt_pieces_cache WHERE torrent_id IS NULL", [])?;
            }
            "pt" => {
                tx.execute("DELETE FROM pt_pieces_cache", [])?;
            }
            "all" => {
                for t in TABLES {
                    tx.execute(&format!("DELETE FROM {t}"), [])?;
                }
            }
            _ => {
                for t in TABLES {
                    tx.execute(&format!("DELETE FROM {t} WHERE expires_at<=?"), [now()])?;
                }
                let age = self.c.local_pieces.prune_orphans_after.0;
                if age > 0 {
                    tx.execute(
                        "DELETE FROM local_pieces_cache WHERE last_seen_at<?",
                        [now() - age as i64],
                    )?;
                }
                let count = self.num(
                    "SELECT (SELECT count(*) FROM local_pieces_cache)
                          + (SELECT count(*) FROM pt_pieces_cache)
                          + (SELECT count(*) FROM client_tracker_cache)",
                )?;
                let bytes = (self.num("PRAGMA page_count")? - self.num("PRAGMA freelist_count")?)
                    * self.num("PRAGMA page_size")?;
                let mut keep = count;
                if self.c.max_entries > 0 {
                    keep = keep.min(self.c.max_entries)
                }
                let cap = self.c.max_size_mb.saturating_mul(1 << 20);
                if cap > 0 && bytes > cap {
                    keep = keep.min(count.saturating_mul(cap) / bytes)
                }
                if keep < count {
                    tx.execute(
                        "CREATE TEMP TABLE evicted AS SELECT * FROM (
                           SELECT 1 AS t,rowid AS r,last_seen_at AS seen FROM local_pieces_cache
                           UNION ALL SELECT 2,rowid,queried_at FROM pt_pieces_cache
                           UNION ALL SELECT 3,rowid,updated_at FROM client_tracker_cache
                         ) ORDER BY seen LIMIT ?",
                        [count - keep],
                    )?;
                    for (i, t) in TABLES.iter().enumerate() {
                        tx.execute(
                            &format!(
                                "DELETE FROM {t} WHERE rowid IN (SELECT r FROM evicted WHERE t=?)"
                            ),
                            [i + 1],
                        )?;
                    }
                    tx.execute_batch("DROP TABLE evicted")?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}
const TABLES: [&str; 3] = [
    "local_pieces_cache",
    "pt_pieces_cache",
    "client_tracker_cache",
];
