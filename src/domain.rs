use crate::config::*;
use anyhow::{Context, Result, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD},
};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, HashSet},
    str::from_utf8,
};

pub type Files = Vec<(String, u64)>;
pub fn pieces(raw: &[u8]) -> Result<String> {
    ensure!(
        !raw.is_empty() && raw.len().is_multiple_of(20),
        "pieces 长度应为 20 的正整数倍"
    );
    Ok(hex::encode(
        Sha1::new()
            .chain_update(format!("{}:", raw.len()))
            .chain_update(raw)
            .finalize(),
    ))
}
pub fn valid_hash(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|x| x.is_ascii_hexdigit())
}

struct Node<'a> {
    raw: &'a [u8],
    data: Data<'a>,
}
enum Data<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Node<'a>>),
    Dict(BTreeMap<&'a [u8], Node<'a>>),
}
impl<'a> Node<'a> {
    fn dict(&self) -> Result<&BTreeMap<&'a [u8], Node<'a>>> {
        if let Data::Dict(d) = &self.data {
            Ok(d)
        } else {
            bail!("预期字典")
        }
    }
    fn field(&self, key: &str) -> Result<&Node<'a>> {
        self.dict()?
            .get(key.as_bytes())
            .with_context(|| format!("缺少 {key}"))
    }
    fn list(&self) -> Result<&[Node<'a>]> {
        if let Data::List(l) = &self.data {
            Ok(l)
        } else {
            bail!("预期列表")
        }
    }
    fn bytes(&self) -> Result<&'a [u8]> {
        if let Data::Bytes(b) = self.data {
            Ok(b)
        } else {
            bail!("预期字节串")
        }
    }
    fn number(&self) -> Result<u64> {
        if let Data::Int(n) = self.data {
            Ok(n.try_into()?)
        } else {
            bail!("预期整数")
        }
    }
    fn part(&self) -> Result<&'a str> {
        let s = from_utf8(self.bytes()?)?;
        ensure!(safe_part(s), "不安全的种子路径");
        Ok(s)
    }
}
fn safe_part(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}
pub fn safe_path(s: &str) -> bool {
    s.split('/').all(safe_part)
}
fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (first, rest) = input.split_at_checked(n).context("种子截断")?;
    *input = rest;
    Ok(first)
}
fn parse<'a>(input: &mut &'a [u8], depth: u8, budget: &mut usize) -> Result<Node<'a>> {
    ensure!(depth <= 64 && *budget > 0, "种子结构过大");
    *budget -= 1;
    let start = *input;
    let data = match start.first().context("种子为空")? {
        b'i' => {
            take(input, 1)?;
            let end = input
                .iter()
                .position(|&b| b == b'e')
                .context("整数未结束")?;
            let text = from_utf8(take(input, end)?)?;
            let n = text.parse::<i64>()?;
            ensure!(n.to_string() == text, "非法整数");
            take(input, 1)?;
            Data::Int(n)
        }
        b'l' | b'd' => {
            let dict = take(input, 1)? == b"d";
            let mut map = BTreeMap::new();
            let mut list = Vec::new();
            while input.first() != Some(&b'e') {
                let item = parse(input, depth + 1, budget)?;
                if dict {
                    ensure!(
                        map.insert(item.bytes()?, parse(input, depth + 1, budget)?)
                            .is_none(),
                        "重复的字典键"
                    )
                } else {
                    list.push(item)
                }
            }
            take(input, 1)?;
            if dict {
                Data::Dict(map)
            } else {
                Data::List(list)
            }
        }
        b'0'..=b'9' => {
            let n = input.iter().position(|&b| b == b':').context("缺少长度")?;
            let text = from_utf8(take(input, n)?)?;
            let size = text.parse::<usize>()?;
            ensure!(size.to_string() == text, "非法长度");
            take(input, 1)?;
            Data::Bytes(take(input, size)?)
        }
        _ => bail!("无效 Bencode，可能是站点错误页"),
    };
    Ok(Node {
        raw: &start[..start.len() - input.len()],
        data,
    })
}
pub struct Torrent {
    pub bytes: Vec<u8>,
    pub hash: String,
    pub pieces: String,
    pub files: Files,
    pub announce: String,
    pub count: usize,
    pub multi: bool,
}
impl Torrent {
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        Self::parse(bytes, None)
    }
    pub fn downloaded(bytes: Vec<u8>, uid: u64, id: u64) -> Result<Self> {
        Self::parse(bytes, Some((uid, id)))
    }
    fn parse(bytes: Vec<u8>, expected: Option<(u64, u64)>) -> Result<Self> {
        let mut input = &bytes[..];
        let root = parse(&mut input, 0, &mut 1_000_000usize)?;
        ensure!(input.is_empty(), "种子尾部有多余字节");
        let info = root.field("info")?;
        let hash = hex::encode(Sha1::digest(info.raw));
        let raw = info.field("pieces")?.bytes()?;
        let pieces = pieces(raw)?;
        let count = raw.len() / 20;
        let name = info.field("name")?.part()?;
        if expected.is_some()
            && let Ok(alt) = info.field("name.utf-8")
        {
            ensure!(alt.part()? == name, "种子包含不同的 UTF-8 文件名");
        }
        let multi = info.field("files").is_ok();
        let mut files = Vec::new();
        if multi {
            ensure!(info.field("length").is_err(), "文件结构冲突");
            for file in info.field("files")?.list()? {
                let path = file.field("path")?;
                if expected.is_some()
                    && let Ok(alt) = file.field("path.utf-8")
                {
                    ensure!(alt.raw == path.raw, "种子包含不同的 UTF-8 路径");
                }
                let parts = path.list()?;
                ensure!(!parts.is_empty(), "空路径");
                let mut path = name.to_string();
                for p in parts {
                    path.push('/');
                    path.push_str(p.part()?)
                }
                files.push((path, file.field("length")?.number()?));
            }
        } else {
            files.push((name.to_string(), info.field("length")?.number()?))
        }
        let mut seen = HashSet::new();
        let mut total = 0u64;
        for (path, size) in &files {
            ensure!(seen.insert(path), "重复路径");
            total = total.checked_add(*size).context("长度溢出")?
        }
        let len = info.field("piece length")?.number()?;
        ensure!(
            len > 0 && total.div_ceil(len) == count as u64,
            "分片数量与文件大小不符"
        );
        let announce = root
            .field("announce")
            .and_then(Node::bytes)
            .ok()
            .map(from_utf8)
            .transpose()?
            .unwrap_or_default()
            .to_owned();
        if expected.is_some() {
            ensure!(
                owner(&announce) == expected,
                "下载种子 Tracker 的账号或种子 ID 不匹配"
            );
            if let Ok(tiers) = root.field("announce-list") {
                for tier in tiers.list()? {
                    for url in tier.list()? {
                        ensure!(
                            owner(from_utf8(url.bytes()?)?) == expected,
                            "备用 Tracker 归属不匹配"
                        );
                    }
                }
            }
        }
        Ok(Self {
            hash,
            pieces,
            files,
            announce,
            bytes,
            count,
            multi,
        })
    }
    pub fn resume(&self, dir: &std::path::Path) -> Result<Vec<u8>> {
        let mut input = &self.bytes[..];
        let root = parse(&mut input, 0, &mut 1_000_000usize)?;
        let piece_length = root.field("info")?.field("piece length")?.number()?;
        let mut resume = format!("d8:bitfieldi{}e5:filesl", self.count);
        for (name, size) in &self.files {
            let meta = dir.join(name).metadata()?;
            ensure!(
                meta.is_file() && meta.len() == *size,
                "rTorrent 文件大小不符"
            );
            let mtime = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            resume += &format!(
                "d9:completedi{}e5:mtimei{mtime}e8:priorityi1ee",
                size.div_ceil(piece_length)
            );
        }
        resume += "ee";
        let mut fields: BTreeMap<&[u8], &[u8]> =
            root.dict()?.iter().map(|(&k, v)| (k, v.raw)).collect();
        fields.insert(b"libtorrent_resume", resume.as_bytes());
        let mut out = vec![b'd'];
        for (k, val) in fields {
            out.extend(format!("{}:", k.len()).as_bytes());
            out.extend(k);
            out.extend(val)
        }
        out.push(b'e');
        Ok(out)
    }
}
pub fn is_site(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h == "yemapt.org" || h.ends_with(".yemapt.org"))
        })
        .unwrap_or(false)
}
pub fn owner(url: &str) -> Option<(u64, u64)> {
    if !is_site(url) {
        return None;
    }
    let u = reqwest::Url::parse(url).ok()?;
    let mut values = u.query_pairs().filter(|(k, _)| k == "uid");
    let v = values.next()?.1.replace(' ', "+");
    if values.next().is_some() {
        return None;
    }
    let v = v.trim_end_matches('=');
    let bytes = STANDARD_NO_PAD
        .decode(v)
        .or_else(|_| URL_SAFE_NO_PAD.decode(v))
        .ok()?;
    let parts = from_utf8(&bytes).ok()?.split('\t').collect::<Vec<_>>();
    if parts.len() != 4 || parts[0].is_empty() || parts[1].parse::<u64>().is_err() {
        return None;
    }
    Some((parts[2].parse().ok()?, parts[3].parse().ok()?))
}
#[derive(Default, Clone)]
pub struct Task {
    pub hash: String,
    pub name: String,
    pub dir: String,
    pub source: String,
    pub state: String,
    pub complete: bool,
    pub size: u64,
    pub seconds: u64,
    pub category: String,
    pub tags: Vec<String>,
    pub trackers: Vec<String>,
    pub files: Files,
    pub tracker_id: Option<i64>,
}
fn matches_tracker(url: &str, pattern: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let url = url.to_lowercase();
    url.contains(&pattern) || (pattern == "mteam" && url.contains("m-team."))
}
impl Task {
    pub fn selected(&self, f: &Filter, tracker: Option<&str>) -> bool {
        let check = |a: &[String], b: &[String], test: &dyn Fn(&String) -> bool| {
            (a.is_empty() || a.iter().any(test)) && !b.iter().any(test)
        };
        let track = |p: &str| self.trackers.iter().any(|u| matches_tracker(u, p));
        self.size >= f.min_size.0
            && (f.max_size.0 == 0 || self.size <= f.max_size.0)
            && self.seconds >= f.min_seeding_time.secs()
            && !f.exclude_states.contains(&self.state)
            && tracker.is_none_or(track)
            && check(&f.include_trackers, &f.exclude_trackers, &|p| track(p))
            && check(&f.include_categories, &f.exclude_categories, &|s| {
                self.category == *s
            })
            && check(&f.include_tags, &f.exclude_tags, &|s| self.tags.contains(s))
            && check(&f.include_paths, &f.exclude_paths, &|s| {
                std::path::Path::new(&self.dir).starts_with(s)
            })
    }
    pub fn labels(&self, p: &Policy, takeover: bool) -> (String, Vec<String>) {
        let mut tags = p.tags.clone();
        if p.inherit_source_tags {
            tags.extend_from_slice(&self.tags)
        }
        tags.extend_from_slice(if takeover {
            &p.takeover_extra_tags
        } else {
            &p.cross_seed_extra_tags
        });
        let mut seen = HashSet::new();
        tags.retain(|s| !s.is_empty() && seen.insert(s.clone()));
        (
            p.category.replace("{source_category}", &self.category),
            tags,
        )
    }
}

pub fn layout(source: &Files, multi: bool, layout: Layout) -> Files {
    let mut files = source.clone();
    for (path, _) in &mut files {
        match layout {
            Layout::Subfolder if !multi => *path = format!("{path}/{path}"),
            Layout::NoSubfolder if multi => {
                if let Some((_, p)) = path.split_once('/') {
                    *path = p.into()
                }
            }
            _ => (),
        }
    }
    files
}
