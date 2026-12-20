use crate::{
    config::{ProxyMode, Site},
    domain::Torrent,
    log,
};
use anyhow::{Context, Result, bail, ensure};
use reqwest::{
    StatusCode, Url,
    blocking::{Client, ClientBuilder, RequestBuilder},
    header::HeaderMap,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::Read,
    sync::Mutex,
    time::{Duration, Instant},
};
#[derive(Debug)]
pub struct WrongAccount(u64);
impl std::fmt::Display for WrongAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "yemapt.expected_user_id 不匹配，实际 ID {}，请核对账号",
            self.0
        )
    }
}
#[derive(Debug)]
pub struct StaleId;
impl std::fmt::Display for StaleId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("站点种子 ID 已失效")
    }
}
pub const UA: &str = concat!("ympt/", env!("CARGO_PKG_VERSION"));
pub const MAX: u64 = 64 << 20;
pub fn builder(timeout: Duration) -> ClientBuilder {
    Client::builder()
        .user_agent(UA)
        .connect_timeout(timeout.min(Duration::from_secs(10)))
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
}
pub fn apply_proxy(
    b: ClientBuilder,
    mode: ProxyMode,
    override_proxy: Option<&str>,
    label: &str,
) -> Result<ClientBuilder> {
    let custom = override_proxy.map(str::trim).filter(|s| !s.is_empty());
    if let Some(proxy) = custom {
        if proxy.eq_ignore_ascii_case("direct") || proxy.eq_ignore_ascii_case("none") {
            return Ok(b.no_proxy());
        }
        if proxy.eq_ignore_ascii_case("system") {
            return Ok(apply_system_proxy(b));
        }
        return Ok(
            b.proxy(reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("检查 {label}"))?)
        );
    }
    Ok(match mode {
        ProxyMode::Direct => b.no_proxy(),
        ProxyMode::System => apply_system_proxy(b),
    })
}
#[cfg(not(target_os = "macos"))]
fn apply_system_proxy(b: ClientBuilder) -> ClientBuilder {
    // reqwest with `system-proxy` reads env vars on all OSes and Windows registry settings.
    b
}
#[cfg(target_os = "macos")]
fn apply_system_proxy(b: ClientBuilder) -> ClientBuilder {
    let rules = ProxyRules::from_env_and_macos();
    if rules.is_empty() {
        b.no_proxy()
    } else {
        b.proxy(reqwest::Proxy::custom(move |url| rules.resolve(url)))
    }
}
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, PartialEq, Eq)]
enum BypassRule {
    Any,
    Ip(std::net::IpAddr),
    CidrV4(u32, u32),
    CidrV6(u128, u128),
    Domain(String),
}
#[cfg(any(target_os = "macos", test))]
impl BypassRule {
    fn parse(raw: &str) -> Option<Self> {
        let mut s = raw.trim();
        if s.is_empty() {
            return None;
        }
        if s == "*" {
            return Some(Self::Any);
        }
        if let Some((ip_str, prefix_str)) = s.split_once('/') {
            let ip_clean = ip_str.trim_matches(['[', ']']);
            if let Ok(ip) = ip_clean.parse::<std::net::IpAddr>()
                && let Ok(prefix) = prefix_str.trim().parse::<u32>()
            {
                return match ip {
                    std::net::IpAddr::V4(v4) if prefix <= 32 => {
                        let mask = if prefix == 0 {
                            0
                        } else {
                            !0u32 << (32 - prefix)
                        };
                        Some(Self::CidrV4(u32::from(v4) & mask, mask))
                    }
                    std::net::IpAddr::V6(v6) if prefix <= 128 => {
                        let mask = if prefix == 0 {
                            0
                        } else {
                            !0u128 << (128 - prefix)
                        };
                        Some(Self::CidrV6(u128::from(v6) & mask, mask))
                    }
                    _ => None,
                };
            }
        }
        if let Some(cidr) = parse_ipv4_wildcard(s) {
            return Some(cidr);
        }
        if let Some(inner) = s.strip_prefix('[')
            && let Some((host, _)) = inner.split_once(']')
        {
            s = host;
        } else if s.matches(':').count() == 1
            && let Some((host, port)) = s.rsplit_once(':')
            && port.chars().all(|c| c.is_ascii_digit())
        {
            s = host;
        }
        if let Ok(ip) = s.parse::<std::net::IpAddr>() {
            return Some(Self::Ip(ip));
        }
        let domain = s
            .trim_start_matches("*.")
            .trim_start_matches('.')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if domain.is_empty() {
            None
        } else {
            Some(Self::Domain(domain))
        }
    }
    fn matches(&self, url: &Url) -> bool {
        let Some(raw) = url.host_str() else {
            return false;
        };
        let stripped = raw.trim_matches(['[', ']']);
        if let Ok(ip) = stripped.parse::<std::net::IpAddr>() {
            return match (self, ip) {
                (Self::Any, _) => true,
                (Self::Ip(a), b) => *a == b,
                (Self::CidrV4(net, mask), std::net::IpAddr::V4(b)) => {
                    (u32::from(b) & *mask) == *net
                }
                (Self::CidrV6(net, mask), std::net::IpAddr::V6(b)) => {
                    (u128::from(b) & *mask) == *net
                }
                _ => false,
            };
        }
        match self {
            Self::Any => true,
            Self::Domain(d) => {
                let h = stripped.trim_end_matches('.').to_ascii_lowercase();
                h == *d
                    || (h.len() > d.len()
                        && h.ends_with(d)
                        && h.as_bytes()[h.len() - d.len() - 1] == b'.')
            }
            _ => false,
        }
    }
}
#[cfg(any(target_os = "macos", test))]
fn parse_ipv4_wildcard(value: &str) -> Option<BypassRule> {
    let parts: Vec<&str> = value.split('.').collect();
    let wildcard = parts.iter().position(|p| *p == "*")?;
    if wildcard == 0 || wildcard > 3 || parts[wildcard..].iter().any(|p| *p != "*") {
        return None;
    }
    let mut octets = [0u8; 4];
    for (i, part) in parts[..wildcard].iter().enumerate() {
        octets[i] = part.parse().ok()?;
    }
    let prefix = (wildcard as u32) * 8;
    let mask = !0u32 << (32 - prefix);
    let ip = u32::from(std::net::Ipv4Addr::from(octets));
    Some(BypassRule::CidrV4(ip & mask, mask))
}
#[cfg(any(target_os = "macos", test))]
fn parse_proxy_url(raw: &str, default_scheme: &str) -> Option<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains("://") {
        Url::parse(trimmed).ok()
    } else {
        Url::parse(&format!("{default_scheme}://{trimmed}")).ok()
    }
}
#[cfg(any(target_os = "macos", test))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ProxyRules {
    http: Option<Url>,
    https: Option<Url>,
    all: Option<Url>,
    no_proxy: Vec<BypassRule>,
    exclude_simple_hostnames: bool,
}
#[cfg(any(target_os = "macos", test))]
impl ProxyRules {
    fn is_empty(&self) -> bool {
        self.http.is_none() && self.https.is_none() && self.all.is_none()
    }
    fn add_bypass(&mut self, entry: &str) {
        if let Some(rule) = BypassRule::parse(entry) {
            self.no_proxy.push(rule);
        }
    }
    fn add_bypass_csv(&mut self, csv: &str) {
        for entry in csv.split([',', ';']) {
            self.add_bypass(entry);
        }
    }
    fn add_loopback_bypass(&mut self) {
        for entry in ["localhost", "127.0.0.0/8", "::1"] {
            self.add_bypass(entry);
        }
    }
    fn resolve(&self, url: &Url) -> Option<Url> {
        if self.exclude_simple_hostnames
            && let Some(raw) = url.host_str()
        {
            let stripped = raw.trim_matches(['[', ']']);
            if stripped.parse::<std::net::IpAddr>().is_err()
                && !stripped.trim_end_matches('.').contains('.')
            {
                return None;
            }
        }
        if self.no_proxy.iter().any(|r| r.matches(url)) {
            return None;
        }
        match url.scheme() {
            "http" => self.http.clone().or_else(|| self.all.clone()),
            "https" => self.https.clone().or_else(|| self.all.clone()),
            _ => None,
        }
    }
    #[cfg(target_os = "macos")]
    fn from_env_and_macos() -> Self {
        if std::env::var_os("REQUEST_METHOD").is_some() {
            return Self::default();
        }
        let get_env = |names: &[&str]| -> Option<String> {
            names
                .iter()
                .find_map(|n| std::env::var(n).ok().filter(|v| !v.trim().is_empty()))
        };
        let mut rules = Self {
            http: get_env(&["HTTP_PROXY", "http_proxy"]).and_then(|v| parse_proxy_url(&v, "http")),
            https: get_env(&["HTTPS_PROXY", "https_proxy"])
                .and_then(|v| parse_proxy_url(&v, "http")),
            all: get_env(&["ALL_PROXY", "all_proxy"]).and_then(|v| parse_proxy_url(&v, "http")),
            no_proxy: Vec::new(),
            exclude_simple_hostnames: false,
        };
        if let Some(no) = get_env(&["NO_PROXY", "no_proxy"]) {
            rules.add_bypass_csv(&no);
        }
        macos_proxy::merge(&mut rules);
        rules
    }
}
#[cfg(target_os = "macos")]
mod macos_proxy {
    use super::{ProxyRules, parse_proxy_url};
    use system_configuration::{
        core_foundation::{
            array::CFArray,
            base::{CFType, TCFType},
            dictionary::CFDictionary,
            number::CFNumber,
            string::{CFString, CFStringRef},
        },
        dynamic_store::SCDynamicStoreBuilder,
        sys::schema_definitions::{
            kSCPropNetProxiesExceptionsList, kSCPropNetProxiesExcludeSimpleHostnames,
            kSCPropNetProxiesHTTPEnable, kSCPropNetProxiesHTTPPort, kSCPropNetProxiesHTTPProxy,
            kSCPropNetProxiesHTTPSEnable, kSCPropNetProxiesHTTPSPort, kSCPropNetProxiesHTTPSProxy,
            kSCPropNetProxiesSOCKSEnable, kSCPropNetProxiesSOCKSPort, kSCPropNetProxiesSOCKSProxy,
        },
    };
    fn read_endpoint(
        map: &CFDictionary<CFString, CFType>,
        enable_key: CFStringRef,
        host_key: CFStringRef,
        port_key: CFStringRef,
        scheme: &str,
    ) -> Option<reqwest::Url> {
        let enabled = map
            .find(enable_key)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32())
            .unwrap_or(0)
            == 1;
        if !enabled {
            return None;
        }
        let host = map
            .find(host_key)
            .and_then(|v| v.downcast::<CFString>())
            .map(|s| s.to_string())?;
        let host = host.trim();
        if host.is_empty() {
            return None;
        }
        let port = map
            .find(port_key)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32())
            .filter(|&p| p > 0);
        let formatted_host = if host.contains(':') && !host.starts_with('[') {
            format!("[{host}]")
        } else {
            host.to_owned()
        };
        let endpoint = match port {
            Some(p) => format!("{formatted_host}:{p}"),
            None => formatted_host,
        };
        parse_proxy_url(&endpoint, scheme)
    }
    pub(super) fn merge(rules: &mut ProxyRules) {
        let Some(store) = SCDynamicStoreBuilder::new("ympt").build() else {
            return;
        };
        let Some(map) = store.get_proxies() else {
            return;
        };
        let mut used_macos = false;
        if rules.http.is_none()
            && let Some(u) = read_endpoint(
                &map,
                unsafe { kSCPropNetProxiesHTTPEnable },
                unsafe { kSCPropNetProxiesHTTPProxy },
                unsafe { kSCPropNetProxiesHTTPPort },
                "http",
            )
        {
            rules.http = Some(u);
            used_macos = true;
        }
        if rules.https.is_none()
            && let Some(u) = read_endpoint(
                &map,
                unsafe { kSCPropNetProxiesHTTPSEnable },
                unsafe { kSCPropNetProxiesHTTPSProxy },
                unsafe { kSCPropNetProxiesHTTPSPort },
                "http",
            )
        {
            rules.https = Some(u);
            used_macos = true;
        }
        if rules.all.is_none()
            && let Some(u) = read_endpoint(
                &map,
                unsafe { kSCPropNetProxiesSOCKSEnable },
                unsafe { kSCPropNetProxiesSOCKSProxy },
                unsafe { kSCPropNetProxiesSOCKSPort },
                "socks5h",
            )
        {
            rules.all = Some(u);
            used_macos = true;
        }
        if !used_macos {
            return;
        }
        rules.add_loopback_bypass();
        if map
            .find(unsafe { kSCPropNetProxiesExcludeSimpleHostnames })
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|v| v.to_i32())
            .unwrap_or(0)
            == 1
        {
            rules.exclude_simple_hostnames = true;
        }
        if let Some(arr) = map
            .find(unsafe { kSCPropNetProxiesExceptionsList })
            .and_then(|v| v.downcast::<CFArray>())
        {
            for item in arr.iter() {
                if item.is_null() {
                    continue;
                }
                let val = unsafe { CFType::wrap_under_get_rule(*item) };
                if let Some(s) = val.downcast::<CFString>() {
                    rules.add_bypass(&s.to_string());
                }
            }
        }
    }
}
pub fn bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    reader.take(MAX + 1).read_to_end(&mut b)?;
    ensure!(b.len() as u64 <= MAX, "响应超过 64MiB");
    Ok(b)
}
pub struct Response {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub detail: String,
}
impl Response {
    pub fn check(self) -> Result<Self> {
        if !self.status.is_success() {
            let reason = match self.status.as_u16() {
                403 if self.text().to_lowercase().contains("banned") => {
                    "IP 已被封禁，请先解除 WebUI 封禁"
                }
                401 | 403 => "检查鉴权信息、Host 校验、反向代理与 API 权限",
                404 => "接口或资源不存在，请核对服务地址",
                429 => "请求过快，请降低 rate_limit_rps",
                _ => "检查服务状态和 URL",
            };
            let err = anyhow::anyhow!("{reason}\n{}", self.detail);
            return Err(if self.status == 404 {
                err.context(StaleId)
            } else {
                err
            });
        }
        Ok(self)
    }
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).trim().to_owned()
    }
    pub fn json(&self) -> Result<Value> {
        serde_json::from_slice(&self.body)
            .with_context(|| format!("预期 JSON 响应\n{}", self.detail))
    }
}
fn headers(h: &HeaderMap) -> String {
    h.iter()
        .map(|(k, v)| {
            let value = match k.as_str() {
                "traceid" | "trace-id" | "x-trace-id" | "cf-ray" | "content-type"
                | "content-length" | "retry-after" => v.to_str().unwrap_or("?").to_owned(),
                _ => format!("*** (len={})", v.len()),
            };
            format!("{k}={value}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn summary(b: &[u8]) -> String {
    if b.len() < 32
        && matches!(
            b.trim_ascii(),
            b"Fails." | b"Ok." | b"Forbidden" | b"Unauthorized"
        )
    {
        return String::from_utf8_lossy(b).into_owned();
    }
    if b.starts_with(b"{")
        && b.len() < 65536
        && let Ok(v) = serde_json::from_slice::<Value>(b)
    {
        if let Some(list) = v["piecesHashList"].as_array() {
            return format!("piecesHashList[{}]", list.len());
        }
        if let Some(method) = v["method"].as_str().filter(|s| {
            s.len() < 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphabetic() || b"_-.".contains(&b))
        }) {
            return format!("method={method} params=***");
        }
        let msg = v["errorMessage"].as_str().unwrap_or("");
        let known = [
            "need api auth",
            "种子不存在",
            "种子已删除",
            "torrent not found",
            "AuthKey 无效",
            "权限不足",
            "登录失败",
            "invalid password",
            "IP banned",
        ]
        .into_iter()
        .find(|s| msg.contains(s))
        .unwrap_or("***");
        return format!(
            "errorCode={:?} errorMessage={known} success={:?}",
            v["errorCode"].as_i64(),
            v["success"].as_bool()
        );
    }
    if b.starts_with(b"username=")
        && let Ok(s) = std::str::from_utf8(b)
        && let Some((user, pw)) = s.split_once("&password=")
    {
        return format!(
            "username=*** (len={}) password=*** (encoded len={})",
            user.len() - 9,
            pw.len()
        );
    }
    format!("*** ({} bytes)", b.len())
}
pub fn request(b: RequestBuilder) -> Result<Response> {
    let (http, req) = b.build_split();
    let req = req.map_err(|e| e.without_url())?;
    let url = req.url();
    let path = match url.path() {
        "/openApi/user/fetchBasicInfo.json"
        | "/openApi/torrent/fetchTorrentIdWithPiecesHash.json"
        | "/openApi/torrent/generateDownloadKey.json"
        | "/api/torrent/download1"
        | "/api/v2/auth/login" => url.path(),
        _ => "/…",
    };
    let what = format!(
        "{} {}{} | Request Headers {} | Body {}",
        req.method(),
        url.origin().ascii_serialization(),
        path,
        headers(req.headers()),
        req.body()
            .and_then(|x| x.as_bytes())
            .map(summary)
            .unwrap_or_else(|| "empty/stream".into())
    );
    let start = Instant::now();
    let resp = http
        .execute(req)
        .map_err(|e| e.without_url())
        .with_context(|| format!("连接失败，检查地址、证书与 timeout\n{what}"))?;
    let status = resp.status();
    let h = resp.headers().clone();
    let body = bounded(resp)?;
    let detail = format!(
        "{what}\nHTTP {status} {:?} | Response Headers {} | Body {}",
        start.elapsed(),
        headers(&h),
        summary(&body)
    );
    log("trace", &detail);
    Ok(Response {
        status,
        headers: h,
        body,
        detail,
    })
}
pub fn send(b: RequestBuilder) -> Result<Response> {
    request(b)?.check()
}
pub struct Api<'a> {
    site: &'a Site,
    client: Client,
    next: Mutex<Instant>,
}
impl<'a> Api<'a> {
    pub fn new(s: &'a Site, mode: ProxyMode) -> Result<Self> {
        let mut b = apply_proxy(
            builder(s.timeout.duration()),
            mode,
            s.proxy.as_deref(),
            "yemapt.proxy",
        )?;
        if let Some(ua) = &s.user_agent {
            b = b.user_agent(ua)
        }
        Ok(Self {
            site: s,
            client: b.build()?,
            next: Mutex::new(Instant::now()),
        })
    }
    fn call(&self, req: RequestBuilder) -> Result<Response> {
        for attempt in 0..=self.site.max_retries {
            {
                let mut next = self
                    .next
                    .lock()
                    .map_err(|_| anyhow::anyhow!("请求计时器异常"))?;
                crate::wait_before_next(next.saturating_duration_since(Instant::now()))?;
                *next =
                    Instant::now() + Duration::from_secs_f64(1. / self.site.rate_limit_rps as f64);
            }
            let r = request(req.try_clone().context("无法重试请求")?);
            if attempt == self.site.max_retries
                || matches!(&r,Ok(x) if !x.status.is_server_error()&&x.status!=429)
            {
                return r?.check();
            }
            crate::wait_before_next(
                (self.site.retry_backoff.duration() * (1 << attempt)).min(Duration::from_secs(60)),
            )?;
        }
        bail!("请求失败")
    }
    fn post(&self, path: &str, data: Option<Value>) -> Result<Value> {
        let mut req = self
            .client
            .post(format!(
                "{}/openApi/{path}",
                self.site.host.trim_end_matches('/')
            ))
            .header("Authorization", &self.site.auth_key);
        if let Some(v) = data {
            req = req.json(&v)
        } else {
            req = req.body("")
        }
        let r = self.call(req)?;
        let v = r.json()?;
        if v["success"] != true {
            let reason = match v["errorCode"].as_i64() {
                Some(400 | 403 | 401) => {
                    "检查 yemapt.auth_key，使用个人中心 → 安全设置 → API Auth Key，勿填网页 Cookie 或 Bearer"
                }
                _ => "站点拒绝请求，检查种子状态与 API 权限",
            };
            let err = anyhow::anyhow!("{reason}\n{}", r.detail);
            if matches!(v["errorCode"].as_i64(), Some(400 | 401 | 403)) {
                return Err(err.context(crate::config::ConfigError::field(
                    "yemapt.auth_key",
                    "站点鉴权失败",
                )));
            }
            let message = v["errorMessage"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let stale = ["种子不存在", "种子已删除", "torrent not found"]
                .iter()
                .any(|s| message.contains(s));
            return Err(if stale { err.context(StaleId) } else { err });
        }
        Ok(v["data"].clone())
    }
    pub fn profile(&self) -> Result<(u64, Option<String>)> {
        let data = self.post("user/fetchBasicInfo.json", None)?;
        let uid = number(&data["id"]).context("fetchBasicInfo 缺少用户 ID")?;
        if self.site.expected_user_id.is_some_and(|id| id != uid) {
            return Err(anyhow::anyhow!("已取消全部操作").context(WrongAccount(uid)));
        }
        let name = data["name"]
            .as_str()
            .or_else(|| data["username"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        Ok((uid, name))
    }
    pub fn user(&self) -> Result<u64> {
        Ok(self.profile()?.0)
    }
    pub fn query(&self, hashes: &[String]) -> Result<HashMap<String, u64>> {
        let mut out = HashMap::new();
        for chunk in hashes.chunks(self.site.batch_size) {
            let v = self.post(
                "torrent/fetchTorrentIdWithPiecesHash.json",
                Some(json!({"piecesHashList":chunk})),
            )?;
            for (k, val) in v.as_object().context("站点未返回分片映射")? {
                if !val.is_null() {
                    let id = number(val).context("无效 torrent_id")?;
                    ensure!(id > 0, "种子 ID 为零");
                    out.insert(k.to_lowercase(), id);
                }
            }
        }
        Ok(out)
    }
    pub fn download(&self, id: u64, uid: u64, expected: &str) -> Result<Torrent> {
        let data = self.post(&format!("torrent/generateDownloadKey.json?id={id}"), None)?;
        let key = data
            .as_str()
            .or_else(|| {
                ["downloadKey", "key", "url", "downloadUrl", "download_url"]
                    .iter()
                    .find_map(|k| data[k].as_str())
            })
            .filter(|s| !s.is_empty())
            .context("站点未返回下载凭证")?;
        let mut url = Url::parse(&format!(
            "{}/api/torrent/download1",
            self.site.host.trim_end_matches('/')
        ))?;
        if key.starts_with("http") {
            let target = Url::parse(key)?;
            ensure!(target.origin() == url.origin(), "拒绝跨域下载凭证");
            url = target;
        } else {
            url.query_pairs_mut().append_pair("token", key);
        }
        let r = self.call(self.client.get(url))?;
        let t = Torrent::downloaded(r.body, uid, id, &self.site.tracker_domains)
            .with_context(|| format!("目标种子验证失败\n{}", r.detail))?;
        ensure!(t.pieces == expected, "下载种子的 pieces_hash 不一致");
        Ok(t)
    }
}
pub fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::validate_proxy;

    #[test]
    fn proxy_rules_respect_exceptions_cidrs_and_schemes() -> Result<()> {
        assert!(ProxyRules::default().is_empty());
        let mut rules = ProxyRules {
            http: parse_proxy_url("127.0.0.1:1082", "http"),
            https: parse_proxy_url("127.0.0.1:1082", "http"),
            all: parse_proxy_url("127.0.0.1:1080", "socks5h"),
            no_proxy: Vec::new(),
            exclude_simple_hostnames: true,
        };
        assert!(!rules.is_empty());
        rules.add_loopback_bypass();
        rules.add_bypass_csv(
            "192.168.0.0/16, 10.0.0.0/8, 172.16.0.0/12, *.local, .lan, 192.168.*, fc00::/7, fe80::/10, direct.example.org",
        );

        // External sites go through the configured HTTP/HTTPS proxy.
        assert_eq!(
            rules.resolve(&Url::parse("https://www.yemapt.org/openApi")?),
            parse_proxy_url("http://127.0.0.1:1082", "http")
        );
        assert_eq!(
            rules.resolve(&Url::parse("http://example.org/test")?),
            parse_proxy_url("http://127.0.0.1:1082", "http")
        );

        // Loopback, LAN CIDRs, wildcards, simple hostnames, and matching domains bypass the proxy.
        for direct_url in [
            "http://127.0.0.1:8080/api/v2",
            "http://localhost:8080/api/v2",
            "http://[::1]:8080/api/v2",
            "http://192.168.1.50:8080",
            "http://10.0.0.8:9091",
            "http://172.16.5.2:8112",
            "http://[fe80::1]:8080",
            "http://[fd00::1]:8080",
            "http://nas.local:8080",
            "http://box.lan:8080",
            "http://qb:8080",
            "https://sub.direct.example.org/",
            "https://direct.example.org/",
        ] {
            assert_eq!(
                rules.resolve(&Url::parse(direct_url)?),
                None,
                "expected direct for {direct_url}"
            );
        }

        // Domain suffix matching does not match partial label prefixes.
        assert!(
            rules
                .resolve(&Url::parse("https://notdirect.example.org/")?)
                .is_some()
        );

        // SOCKS5 fallback applies when HTTP/HTTPS are unset.
        let socks_only = ProxyRules {
            all: parse_proxy_url("127.0.0.1:1080", "socks5h"),
            ..ProxyRules::default()
        };
        assert_eq!(
            socks_only.resolve(&Url::parse("https://www.yemapt.org")?),
            parse_proxy_url("socks5h://127.0.0.1:1080", "socks5h")
        );
        Ok(())
    }

    #[test]
    fn proxy_validation_and_keywords() -> Result<()> {
        for kw in ["direct", "DIRECT", "none", "system", "  Direct  "] {
            validate_proxy(kw, "test")?;
        }
        validate_proxy("http://127.0.0.1:7890", "test")?;
        validate_proxy("socks5h://127.0.0.1:1080", "test")?;
        assert!(validate_proxy("http://[invalid", "test").is_err());

        // apply_proxy builds cleanly in direct, system, and custom URL modes.
        let _ = apply_proxy(
            builder(Duration::from_secs(1)),
            ProxyMode::Direct,
            None,
            "test",
        )?
        .build()?;
        let _ = apply_proxy(
            builder(Duration::from_secs(1)),
            ProxyMode::System,
            Some("direct"),
            "test",
        )?
        .build()?;
        let _ = apply_proxy(
            builder(Duration::from_secs(1)),
            ProxyMode::Direct,
            Some("system"),
            "test",
        )?
        .build()?;
        let _ = apply_proxy(
            builder(Duration::from_secs(1)),
            ProxyMode::System,
            Some("http://127.0.0.1:7890"),
            "test",
        )?
        .build()?;
        Ok(())
    }
}
