use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Qbittorrent,
    Transmission,
    Deluge,
    Rtorrent,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Api,
    Local,
    Sftp,
    Ssh,
    Webdav,
    Ftp,
    Ftps,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Mismatch {
    AutoRename,
    RecheckPaused,
    Skip,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Takeover {
    Replace,
    UpdateTracker,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Skip {
    Always,
    Never,
    Auto,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Original,
    Subfolder,
    NoSubfolder,
}
#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Sqlite,
    Memory,
}

#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
pub struct Time(pub u64);
impl Time {
    pub fn duration(self) -> Duration {
        Duration::from_millis(self.0)
    }
    pub fn secs(self) -> u64 {
        self.0.div_ceil(1000)
    }
}
#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
pub struct Size(pub u64);
#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
pub struct Rate(pub u64);
#[derive(Clone, Copy, Serialize)]
#[serde(transparent)]
pub struct Minutes(pub i64);
fn quantity(v: Value, time: bool, rate: bool) -> Result<u64> {
    let s = match &v {
        Value::String(s) => s.as_str(),
        Value::Number(n) if n.as_u64() == Some(0) => return Ok(0),
        _ => bail!("请用带单位的字符串或 0"),
    };
    if s == "0" {
        return Ok(0);
    }
    let s = if rate {
        s.strip_suffix("/s").context("速率示例 10MiB/s")?
    } else {
        s
    };
    let i = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .context("缺少单位")?;
    let (num, unit) = s.split_at(i);
    let n = num.parse::<f64>()?;
    let mult: u64 = if time {
        match unit {
            "ms" => 1,
            "s" => 1000,
            "m" => 60000,
            "h" => 3600000,
            "d" => 86400000,
            _ => bail!("时长单位 ms/s/m/h/d"),
        }
    } else {
        match unit {
            "B" => 1,
            "KB" => 1000,
            "MB" => 1000000,
            "GB" => 1000000000,
            "TB" => 1000000000000,
            "KiB" => 1024,
            "MiB" => 1 << 20,
            "GiB" => 1 << 30,
            "TiB" => 1 << 40,
            _ => bail!("容量或速率单位错误，例如 50MiB 或 10MiB/s"),
        }
    };
    let x = n * mult as f64;
    ensure!(
        x.is_finite() && x <= i64::MAX as f64 && (!time || x <= 3153600000000.),
        "数值过大"
    );
    Ok(x.ceil() as u64)
}
macro_rules! unit {
    ($name:ident,$time:expr,$rate:expr) => {
        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                quantity(Value::deserialize(d)?, $time, $rate)
                    .map(Self)
                    .map_err(serde::de::Error::custom)
            }
        }
    };
}
unit!(Time, true, false);
unit!(Size, false, false);
unit!(Rate, false, true);
impl<'de> Deserialize<'de> for Minutes {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        for n in [-1, -2] {
            if v == n || v.as_str().and_then(|s| s.parse::<i64>().ok()) == Some(n) {
                return Ok(Self(n));
            }
        }
        quantity(v, true, false)
            .map(|x| Self(x.div_ceil(60000) as i64))
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMode {
    #[default]
    System,
    Direct,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    #[serde(default)]
    pub proxy_mode: ProxyMode,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub network: Network,
    pub yemapt: Site,
    pub clients: Vec<Client>,
    pub seed: Seed,
    pub cache: Cache,
    pub daemon: Daemon,
    pub logging: Logging,
    pub upgrade: Upgrade,
    #[serde(skip)]
    pub raw: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    #[serde(default)]
    pub tracker_domains: Vec<String>,
    pub host: String,
    pub auth_key: String,
    pub auth_key_file: Option<String>,
    pub expected_user_id: Option<u64>,
    pub batch_size: usize,
    pub rate_limit_rps: u32,
    pub download_concurrency: usize,
    pub timeout: Time,
    pub max_retries: u32,
    pub retry_backoff: Time,
    pub proxy: Option<String>,
    pub user_agent: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cache {
    pub enabled: bool,
    pub backend: Backend,
    pub path: String,
    pub max_size_mb: u64,
    pub max_entries: u64,
    pub auto_prune: bool,
    pub local_pieces: LocalCache,
    pub pt_pieces: PtCache,
    pub client_trackers: Trackers,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCache {
    pub enabled: bool,
    pub ttl: Time,
    pub prune_orphans_after: Time,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PtCache {
    pub enabled: bool,
    pub hit_ttl: Time,
    pub miss_ttl: Time,
    pub negative_cache: bool,
    pub auto_refresh_on_stale_id: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trackers {
    pub enabled: bool,
    pub ttl: Time,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mapping {
    pub from: String,
    pub to: String,
}
// Downloaders may report POSIX paths even when ympt runs on Windows.
pub fn client_absolute(path: &str) -> bool {
    let b = path.as_bytes();
    path.starts_with('/')
        || path.starts_with(r"\\")
        || (b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && matches!(b[2], b'/' | b'\\'))
}
pub fn client_join(dir: &str, name: &str) -> String {
    let sep = if dir.contains('\\') && !dir.contains('/') {
        '\\'
    } else {
        '/'
    };
    format!(
        "{}{sep}{}",
        dir.trim_end_matches(['/', '\\']),
        name.replace('/', &sep.to_string())
    )
}
pub fn map_to_local(path: &str, maps: &[Mapping]) -> Option<PathBuf> {
    // Translate foreign Windows paths before native component matching.
    let normalize = |p: &str| {
        if client_absolute(p) && !p.starts_with('/') {
            p.replace('\\', "/")
        } else {
            p.to_owned()
        }
    };
    let path = normalize(path);
    maps.iter()
        .filter_map(|m| {
            Path::new(&path)
                .strip_prefix(normalize(&m.from))
                .ok()
                .map(|s| (m.from.len(), Path::new(&m.to).join(s)))
        })
        .max_by_key(|x| x.0)
        .map(|x| x.1)
}
pub fn mapped(path: &str, maps: &[Mapping]) -> PathBuf {
    map_to_local(path, maps).unwrap_or_else(|| path.into())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub mode: Mode,
    pub root: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub username: String,
    pub password: String,
    pub url: Option<String>,
    pub private_key_path: Option<String>,
    pub pool_size: usize,
    pub path_mappings: Vec<Mapping>,
    pub known_hosts: Option<String>,
    pub ca_file: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Client {
    pub id: String,
    #[serde(rename = "name")]
    pub _name: Option<String>,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub password: String,
    pub tls_skip_verify: bool,
    pub timeout: Time,
    #[serde(default)]
    pub proxy: Option<String>,
    pub headers: BTreeMap<String, String>,
    pub data_path_mappings: Vec<Mapping>,
    pub torrent_source: Source,
    pub seed: Seed,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    pub filter: Filter,
    pub policy: Policy,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub only_completed: bool,
    pub exclude_states: Vec<String>,
    pub include_trackers: Vec<String>,
    pub exclude_trackers: Vec<String>,
    pub include_categories: Vec<String>,
    pub exclude_categories: Vec<String>,
    pub include_tags: Vec<String>,
    pub exclude_tags: Vec<String>,
    pub include_paths: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub min_size: Size,
    pub max_size: Size,
    pub min_seeding_time: Time,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub link_dir: Option<String>,
    pub enable_cross_seed: bool,
    pub enable_takeover: bool,
    pub takeover_mode: Takeover,
    pub replace_verify_timeout: Time,
    pub ignore_foreign_users: Vec<String>,
    pub only_takeover_users: Vec<String>,
    pub category: String,
    pub auto_create_category: bool,
    pub auto_tmm: bool,
    pub tags: Vec<String>,
    pub inherit_source_tags: bool,
    pub cross_seed_extra_tags: Vec<String>,
    pub takeover_extra_tags: Vec<String>,
    pub upload_limit: Rate,
    pub download_limit: Rate,
    pub ratio_limit: f64,
    pub seeding_time_limit: Minutes,
    pub inactive_seeding_time_limit: Minutes,
    pub bandwidth_priority: i8,
    pub honors_session_limits: bool,
    pub skip_checking: Skip,
    pub layout_mismatch_policy: Mismatch,
    pub content_layout: Layout,
    pub add_paused: bool,
    pub sequential_download: bool,
    pub first_last_piece_prio: bool,
    pub max_add_per_run: usize,
    pub add_interval: Time,
    pub throttle: Option<String>,
    pub ratio_group: Option<String>,
    pub group: Option<String>,
    #[serde(default)]
    pub remove_at_ratio: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Daemon {
    #[serde(default)]
    #[cfg_attr(not(feature = "web"), allow(dead_code))]
    pub callback_enabled: bool,
    pub listen: Option<std::net::SocketAddr>,
    pub token: Option<String>,
    #[serde(default)]
    pub notify_on: NotifyOn,
    #[serde(default)]
    pub notify_format: NotifyFormat,
    pub chat_id: Option<String>,
    pub pid_file: String,
    pub tasks: Tasks,
    pub webhook: Option<String>,
    pub notify_proxy: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tasks {
    pub seed: Schedule,
    #[serde(default = "default_repair_schedule")]
    pub repair: Schedule,
}
fn default_repair_schedule() -> Schedule {
    Schedule {
        enabled: false,
        interval: Time(6 * 3_600_000),
        jitter: Time(45_000),
        run_on_start: false,
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    pub enabled: bool,
    pub interval: Time,
    pub jitter: Time,
    pub run_on_start: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upgrade {
    pub proxy: Option<String>,
    pub public_key: Option<String>,
    pub repo: String,
    pub mirror: Option<String>,
    pub allow_prerelease: bool,
    pub channel: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Logging {
    pub level: String,
    pub format: String,
    pub file_enabled: bool,
    pub file_dir: String,
    pub max_files: usize,
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
}
pub fn expand(s: &str) -> PathBuf {
    s.strip_prefix("~/")
        .map(|p| home().join(p))
        .unwrap_or_else(|| s.into())
}
pub fn resolve(dir: &Path, s: &str) -> PathBuf {
    s.strip_prefix("~/.ympt/")
        .map(|p| dir.join(p))
        .unwrap_or_else(|| expand(s))
}
fn merge(dst: &mut Value, src: Value) {
    if let (Some(d), Value::Object(s)) = (dst.as_object_mut(), &src) {
        for (k, v) in s {
            merge(d.entry(k).or_insert(Value::Null), v.clone())
        }
    } else {
        *dst = src
    }
}
// Only scalar fields that are typed as numbers or booleans may be coerced.
// Never parse a password, header or interpolated string as a YAML fragment.
fn env_value(key: &str, value: String) -> Value {
    if matches!(
        key,
        "batch_size"
            | "rate_limit_rps"
            | "download_concurrency"
            | "max_retries"
            | "expected_user_id"
            | "max_size_mb"
            | "max_entries"
            | "port"
            | "pool_size"
            | "ratio_limit"
            | "bandwidth_priority"
            | "max_add_per_run"
            | "max_files"
            | "enabled"
            | "auto_prune"
            | "negative_cache"
            | "auto_refresh_on_stale_id"
            | "tls_skip_verify"
            | "only_completed"
            | "enable_cross_seed"
            | "enable_takeover"
            | "auto_create_category"
            | "auto_tmm"
            | "inherit_source_tags"
            | "honors_session_limits"
            | "add_paused"
            | "sequential_download"
            | "first_last_piece_prio"
            | "remove_at_ratio"
            | "run_on_start"
            | "callback_enabled"
            | "allow_prerelease"
            | "file_enabled"
    ) && let Ok(v @ (Value::Bool(_) | Value::Number(_))) = serde_json::from_str(&value)
    {
        return v;
    }
    Value::String(value)
}
fn interpolate(v: &mut Value, field: &str) -> Result<()> {
    match v {
        Value::String(s) if s.contains("${") => {
            let mut rest = s.as_str();
            let mut out = String::new();
            while let Some((a, b)) = rest.split_once("${") {
                let (var, tail) = b.split_once('}').context("环境变量缺少 }")?;
                let (key, fallback) = var.split_once(":-").unwrap_or((var, ""));
                ensure!(
                    !key.is_empty() && key.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()),
                    "环境变量名称无效"
                );
                out += a;
                out += &env::var(key)
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| fallback.to_owned());
                rest = tail;
            }
            out += rest;
            *v = env_value(field, out);
        }
        Value::Array(a) => {
            for x in a {
                interpolate(x, "")?
            }
        }
        Value::Object(m) => {
            for (key, x) in m {
                interpolate(x, if field == "headers" { "" } else { key })?
            }
        }
        _ => (),
    }
    Ok(())
}
fn overrides(v: &mut Value) -> Result<()> {
    for (key, value) in env::vars_os() {
        let Some(key) = key.to_str().filter(|k| k.starts_with("YMPT__")) else {
            continue;
        };
        let value = value
            .into_string()
            .map_err(|_| anyhow::anyhow!("{key} 必须为 UTF-8"))?;
        let path = key[6..].to_lowercase();
        let path = if path == "storage__db_path" {
            "cache__path"
        } else {
            &path
        };
        let mut dst = &mut *v;
        for k in path.split("__") {
            if dst.is_array() {
                dst = dst
                    .get_mut(k.parse::<usize>()?)
                    .context("YMPT__ 数组下标越界")?
            } else {
                ensure!(dst.is_object() || dst.is_null(), "环境变量路径无效 {key}");
                dst = &mut dst[k]
            }
        }
        *dst = if path.contains("headers__") {
            Value::String(value)
        } else if dst.is_array() || dst.is_object() || value.starts_with('[') && !dst.is_string() {
            serde_json::from_str(&value).unwrap_or(Value::String(value))
        } else {
            env_value(path.rsplit("__").next().unwrap_or(""), value)
        };
    }
    Ok(())
}
pub fn is_proxy_keyword(proxy: &str) -> bool {
    let p = proxy.trim();
    p.eq_ignore_ascii_case("direct")
        || p.eq_ignore_ascii_case("none")
        || p.eq_ignore_ascii_case("system")
}
pub fn validate_proxy(proxy: &str, label: &str) -> Result<()> {
    let p = proxy.trim();
    if is_proxy_keyword(p) {
        return Ok(());
    }
    reqwest::Proxy::all(p).map_err(|_| anyhow::anyhow!("检查 {label}"))?;
    Ok(())
}
pub fn mask(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if matches!(k.as_str(), "proxy" | "notify_proxy")
                    && x.as_str().is_some_and(is_proxy_keyword)
                {
                    continue;
                }
                if matches!(
                    k.as_str(),
                    "auth_key"
                        | "password"
                        | "headers"
                        | "proxy"
                        | "mirror"
                        | "token"
                        | "chat_id"
                        | "webhook"
                        | "notify_proxy"
                        | "private_key_path"
                        | "auth_key_file"
                ) {
                    *x = json!("***")
                } else {
                    mask(x)
                }
            }
        }
        Value::Array(a) => {
            for x in a {
                mask(x)
            }
        }
        _ => (),
    }
}
// Resolve repeated fields against the failing downloader. Do this only on
// errors, keeping location tracking out of the normal configuration path.
pub fn location(src: &str, key: &str, context: &str, by_index: bool) -> String {
    if let Some((_, tail)) = context.split_once("clients[")
        && let Some((client, _)) = tail.split_once(']')
    {
        #[derive(Deserialize)]
        struct Locations {
            clients: Vec<BTreeMap<String, serde_saphyr::Spanned<Value>>>,
        }
        if let Ok(doc) = serde_saphyr::from_str::<Locations>(src) {
            let entry = if by_index {
                client
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| doc.clients.get(i))
            } else {
                doc.clients
                    .iter()
                    .find(|c| c.get("id").is_some_and(|s| s.value == client))
            };
            if let Some(fields) = entry {
                if let Some(value) = fields.get(key) {
                    let loc = value.referenced;
                    return format!("第 {} 行第 {} 列  {key}: ***", loc.line(), loc.column());
                }
                if matches!(key, "password" | "username" | "url" | "timeout") {
                    return String::new();
                }
            }
        }
    }
    src.lines()
        .enumerate()
        .find_map(|(n, line)| {
            let (k, _) = line.split_once(':')?;
            let k = k.trim_end().trim_end_matches('"');
            (k.trim().trim_start_matches("- ").trim_start_matches('"') == key).then(|| {
                format!(
                    "第 {} 行第 {} 列  {}: ***",
                    n + 1,
                    k.len() - key.len() + 1,
                    key
                )
            })
        })
        .unwrap_or_default()
}
fn valid_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    })
}
impl Config {
    pub fn parse(src: &str) -> Result<Self> {
        let mut raw: Value = serde_saphyr::from_str(include_str!("defaults.yaml"))?;
        if !src.trim().is_empty() {
            let mut user: Value = serde_saphyr::from_str(src).map_err(|e| {
                let loc = e
                    .location()
                    .map(|p| format!("第 {} 行第 {} 列", p.line(), p.column()))
                    .unwrap_or_default();
                anyhow::anyhow!("YAML 语法错误 {loc}，检查缩进、冒号及引号")
            })?;
            ensure!(user.is_object(), "YAML 顶层必须为配置对象");
            interpolate(&mut user, "")?;
            merge(&mut raw, user);
        }
        overrides(&mut raw)?;
        let global = raw["seed"].clone();
        for c in raw["clients"].as_array_mut().context("clients 应为数组")? {
            ensure!(c.is_object(), "clients 条目必须为配置对象");
            let mode = if c["type"] == "qbittorrent" {
                "api"
            } else {
                "local"
            };
            let mut defaults = json!({
                "seed": global, "enabled": true,
                "username": "", "password": "", "timeout": "15s",
                "tls_skip_verify": false, "headers": {}, "data_path_mappings": [],
                "torrent_source": {
                    "mode": mode, "root": "", "pool_size": 4,
                    "username": "", "password": "", "path_mappings": []
                }
            });
            merge(&mut defaults, c.take());
            *c = defaults;
        }
        let mut cfg: Self = serde_path_to_error::deserialize(raw.clone()).map_err(|e| {
            let path = e.path().to_string();
            let key = path.rsplit('.').next().unwrap_or("");
            let detail = if [
                "password", "headers", "auth_key", "proxy", "webhook", "token", "chat_id",
            ]
            .iter()
            .any(|k| path.contains(k))
            {
                "字段类型错误".into()
            } else {
                e.inner().to_string()
            };
            let name = detail
                .strip_prefix("unknown field ")
                .and_then(|s| s.split(char::from(96)).nth(1))
                .unwrap_or(key);
            let position = location(src, name, &path, true);
            anyhow::Error::new(ConfigError {
                path,
                position,
                detail,
            })
        })?;
        if let Some(proxy) = &cfg.upgrade.proxy {
            validate_proxy(proxy, "upgrade.proxy")?;
        }
        if let Some(key) = &cfg.upgrade.public_key {
            minisign_verify::PublicKey::from_base64(key).context("检查 upgrade.public_key")?;
        }
        if let Some(name) = &cfg.upgrade.channel {
            crate::upgrade::validate_channel(name)?;
        }
        cfg.raw = raw;
        let s = &mut cfg.yemapt;
        if let Some(path) = &s.auth_key_file {
            ensure!(s.auth_key.is_empty(), "auth_key_file 与 auth_key 二选一");
            s.auth_key = fs::read_to_string(expand(path))
                .context(ConfigError::field(
                    "yemapt.auth_key_file",
                    "读取密钥文件失败",
                ))?
                .trim_end()
                .into();
        }
        ensure!(
            s.auth_key.trim() == s.auth_key
                && !s.auth_key.to_lowercase().starts_with("bearer ")
                && !s.auth_key.contains(['\n', '\r', ';']),
            "yemapt.auth_key 仅填 API Auth Key 原值，去掉 Bearer、空白或 Cookie"
        );
        if let Some(token) = &cfg.daemon.token {
            ensure!(
                (24..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
                "daemon.token 需要 24..256 字节的随机令牌"
            );
        }
        if let Some(addr) = cfg.daemon.listen {
            ensure!(addr.port() != 0, "daemon.listen 必须指定非零端口");
            ensure!(
                cfg.daemon.token.is_some(),
                "daemon.listen 需要同时配置 daemon.token"
            );
        }
        if matches!(cfg.daemon.notify_format, NotifyFormat::Telegram) {
            ensure!(
                cfg.daemon.chat_id.as_ref().is_some_and(|x| !x.is_empty()),
                "Telegram 需要 daemon.chat_id"
            );
        }
        if let Some(proxy) = &cfg.daemon.notify_proxy {
            validate_proxy(proxy, "daemon.notify_proxy")?;
        }
        if let Some(webhook) = &cfg.daemon.webhook {
            ensure!(
                reqwest::Url::parse(webhook).is_ok_and(|u| matches!(u.scheme(), "http" | "https")),
                "daemon.webhook 需要 HTTP(S) 地址"
            );
        }
        for domain in &mut s.tracker_domains {
            domain.make_ascii_lowercase();
            ensure!(
                !domain.is_empty()
                    && reqwest::Url::parse(&format!("https://{domain}"))
                        .is_ok_and(|u| u.host_str() == Some(domain.as_str())),
                "yemapt.tracker_domains 需要精确主机名"
            );
        }
        s.tracker_domains.sort_unstable();
        s.tracker_domains.dedup();
        ensure!(valid_url(&s.host), "yemapt.host 需要 HTTP(S) 地址");
        ensure!(
            (1..=100).contains(&s.batch_size),
            "yemapt.batch_size 应为 1..100"
        );
        ensure!(
            s.timeout.0 > 0
                && s.rate_limit_rps > 0
                && (1..=64).contains(&s.download_concurrency)
                && s.max_retries <= 16,
            "检查 yemapt.timeout、rate_limit_rps、download_concurrency (1..64)、max_retries (0..16)"
        );
        if let Some(proxy) = &s.proxy {
            validate_proxy(proxy, "yemapt.proxy")?;
        }
        let mut ids = HashSet::new();
        for c in &cfg.clients {
            ensure!(
                !c.id.is_empty() && ids.insert(&c.id),
                "clients.id 不能为空或重复"
            );
            ensure!(
                valid_url(&c.url)
                    || (c.kind == Kind::Rtorrent
                        && (c.url.starts_with("scgi://") || c.url.starts_with("unix://"))),
                "clients[{}].url 无效",
                c.id
            );
            if let Some(proxy) = &c.proxy {
                validate_proxy(proxy, &format!("clients[{}].proxy", c.id))?;
            }
            for (key, value) in &c.headers {
                reqwest::header::HeaderName::from_bytes(key.as_bytes())
                    .context("自定义 headers 名称无效")?;
                reqwest::header::HeaderValue::from_str(value).context("自定义 headers 值无效")?;
            }
            ensure!(
                (1..=86_400_000).contains(&c.seed.policy.replace_verify_timeout.0),
                "replace_verify_timeout 需要大于 0 且不超过 24h"
            );
            if let Some(dir) = &c.seed.policy.link_dir {
                ensure!(
                    client_absolute(dir)
                        && !dir.split(['/', '\\']).any(|s| s == "..")
                        && !c.seed.policy.auto_tmm,
                    "link_dir 需要下载器绝对路径并关闭 auto_tmm"
                );
            }
            let t = &c.torrent_source;
            ensure!(
                c.timeout.0 > 0 && (1..=64).contains(&t.pool_size),
                "clients[{}] 检查 timeout、pool_size",
                c.id
            );
            match t.mode {
                Mode::Webdav => ensure!(
                    t.url.as_deref().is_some_and(valid_url),
                    "torrent_source.url 需要 WebDAV 地址"
                ),
                Mode::Ssh | Mode::Sftp | Mode::Ftp | Mode::Ftps => ensure!(
                    t.host.as_ref().is_some_and(|s| !s.is_empty()),
                    "torrent_source.host 不能为空"
                ),
                Mode::Api => ensure!(
                    c.kind == Kind::Qbittorrent,
                    "只有 qBittorrent 支持 api 分片源"
                ),
                _ => (),
            }
        }
        for seed in std::iter::once(&cfg.seed).chain(cfg.clients.iter().map(|c| &c.seed)) {
            let p = &seed.policy;
            ensure!(
                (-1..=1).contains(&p.bandwidth_priority)
                    && (p.ratio_limit >= 0. || [-1., -2.].contains(&p.ratio_limit)),
                "检查 bandwidth_priority 和 ratio_limit"
            );
            ensure!(
                seed.filter.max_size.0 == 0 || seed.filter.min_size.0 <= seed.filter.max_size.0,
                "min_size 大于 max_size"
            );
            ensure!(
                p.ignore_foreign_users
                    .iter()
                    .chain(&p.only_takeover_users)
                    .all(|x| x.parse::<u64>().is_ok_and(|id| id.to_string() == *x)),
                "异号名单须为不带前导零的数字 ID 字符串"
            );
        }
        ensure!(
            cfg.daemon.tasks.seed.interval.0 > 0,
            "daemon.tasks.seed.interval 必须大于 0"
        );
        ensure!(
            cfg.daemon.tasks.repair.interval.0 > 0,
            "daemon.tasks.repair.interval 必须大于 0"
        );
        ensure!(
            matches!(
                cfg.logging.level.as_str(),
                "error" | "warn" | "info" | "debug" | "trace"
            ) && matches!(cfg.logging.format.as_str(), "json" | "pretty")
                && cfg.logging.max_files > 0,
            "检查 logging.level / format / max_files"
        );
        Ok(cfg)
    }
    pub fn require_clients(&self, ids: &[String]) -> Result<()> {
        ensure!(
            self.clients.iter().any(|c| c.enabled),
            "请至少启用一个 clients 实例"
        );
        for id in ids {
            ensure!(
                self.clients.iter().any(|c| c.enabled && c.id == *id),
                "下载器未启用或不存在 {id}"
            )
        }
        Ok(())
    }
    pub fn require(&self, ids: &[String]) -> Result<()> {
        if self.yemapt.auth_key.is_empty() {
            return Err(ConfigError::field(
                "yemapt.auth_key",
                "请填写 yemapt.auth_key 或 auth_key_file",
            )
            .into());
        }
        self.require_clients(ids)
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NotifyOn {
    Always,
    #[default]
    Changes,
    Failure,
    Success,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NotifyFormat {
    #[default]
    Json,
    Telegram,
    Bark,
    Wechat,
    Feishu,
    Dingtalk,
    Discord,
}

#[derive(Debug)]
pub struct ConfigError {
    pub path: String,
    pub position: String,
    detail: String,
}
impl ConfigError {
    pub fn field(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            position: String::new(),
            detail: detail.into(),
        }
    }
}
impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {} {}", self.path, self.position, self.detail)
    }
}
impl std::error::Error for ConfigError {}
