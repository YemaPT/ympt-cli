use crate::{config::Site, domain::Torrent, log};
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
    pub fn new(s: &'a Site) -> Result<Self> {
        let mut b = builder(s.timeout.duration());
        if let Some(proxy) = &s.proxy {
            b = b.proxy(
                reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("检查 yemapt.proxy"))?,
            )
        }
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
