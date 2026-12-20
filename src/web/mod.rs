//! The HTTP runtime only handles transport. All synchronous ympt work runs off it.
use super::*;
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    thread,
    time::Duration,
};

mod auth;
mod jobs;
mod monitor;
mod settings;
pub use jobs::progress;
pub use monitor::{
    changed, drain_callbacks, reload_failed, schedule, set_callback, take_reload, wait,
};
pub(crate) use settings::revision;

type Assets = HashMap<String, Bytes>;
struct App {
    home: PathBuf,
    path: PathBuf,
    listen: SocketAddr,
    origin: Option<String>,
    auth: auth::Auth,
    assets: Assets,
    workers: Arc<tokio::sync::Semaphore>,
    jobs: Mutex<jobs::Queue>,
    daemon: bool,
    log_options: LogOptions,
}

fn load_assets() -> Result<Assets> {
    let mut files = Assets::new();
    let gz = flate2::read::GzDecoder::new(&include_bytes!("../../ui/web.tar.gz")[..]);
    for item in tar::Archive::new(gz).entries()? {
        let mut item = item?;
        let mut data = vec![];
        item.read_to_end(&mut data)?;
        files.insert(format!("/{}", item.path()?.display()), Bytes::from(data));
    }
    ensure!(files.contains_key("/index.html"), "缺少 Web UI");
    Ok(files)
}

fn asset(files: &Assets, path: &str) -> Response {
    let path = if path == "/" { "/index.html" } else { path };
    let Some(data) = files.get(path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("wasm") => "application/wasm",
        Some("webmanifest") => "application/manifest+json",
        Some("txt") => "text/plain",
        Some("png") => "image/png",
        _ => "application/octet-stream",
    };
    ([("content-type", mime)], data.clone()).into_response()
}
fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error":message}))).into_response()
}
fn parse_query_param(query: &str, name: &str) -> Option<String> {
    reqwest::Url::parse(&format!("http://localhost/?{query}"))
        .ok()?
        .query_pairs()
        .find_map(|(k, v)| (k == name).then(|| v.into_owned()))
}
async fn handle_webhook(app: Arc<App>, req: Request) -> Response {
    use subtle::ConstantTimeEq;
    if !matches!(req.method().as_str(), "POST" | "GET") {
        return error(StatusCode::METHOD_NOT_ALLOWED, "仅支持 POST 或 GET");
    }
    if !app.daemon {
        return error(StatusCode::NOT_FOUND, "请使用 ympt daemon 启动事件回调");
    }
    let Some(required_token) = monitor::callback_config() else {
        return error(StatusCode::NOT_FOUND, "下载器事件回调未开启");
    };
    let query = req.uri().query().unwrap_or("").to_owned();
    if let Some(expected) = required_token {
        let header_ok = req
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| bool::from(t.as_bytes().ct_eq(expected.as_bytes())));
        let query_ok = parse_query_param(&query, "token")
            .is_some_and(|t| bool::from(t.as_bytes().ct_eq(expected.as_bytes())));
        if !header_ok && !query_ok {
            return error(StatusCode::UNAUTHORIZED, "回调令牌无效");
        }
    }
    let mut hash = parse_query_param(&query, "info_hash");
    if hash.is_none() && req.method() == "POST" {
        let Ok(Ok(bytes)) =
            tokio::time::timeout(Duration::from_secs(2), to_bytes(req.into_body(), 512)).await
        else {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "请求超时或超过 512 字节");
        };
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            hash = v["info_hash"].as_str().map(String::from);
        } else if let Ok(text) = std::str::from_utf8(&bytes) {
            let trimmed = text.trim();
            if domain::valid_hash(trimmed) {
                hash = Some(trimmed.to_owned());
            } else {
                hash = parse_query_param(trimmed, "info_hash");
            }
        }
    }
    let Some(hash) = hash
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| domain::valid_hash(h))
    else {
        return error(
            StatusCode::BAD_REQUEST,
            "无效 info_hash，需要 40 位十六进制哈希",
        );
    };
    let status = monitor::push_callback(hash.clone());
    match status {
        StatusCode::ACCEPTED => {
            (status, Json(json!({"accepted": true, "info_hash": hash}))).into_response()
        }
        StatusCode::TOO_MANY_REQUESTS => error(status, "请求过于频繁"),
        _ => error(status, "回调队列已满"),
    }
}

async fn dispatch(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let policy = app.auth.policy();
    let mut response = handle(app, peer.ip(), &policy, req).await;
    let csp = if policy.clickjacking_protection {
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'"
    } else {
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; base-uri 'none'; object-src 'none'"
    };
    let headers = response.headers_mut();
    headers.insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    headers.insert(
        "x-content-type-options",
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "referrer-policy",
        axum::http::HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        "content-security-policy",
        axum::http::HeaderValue::from_static(csp),
    );
    if policy.clickjacking_protection {
        headers.insert(
            "x-frame-options",
            axum::http::HeaderValue::from_static("DENY"),
        );
    }
    response
}

async fn handle(
    app: Arc<App>,
    peer_ip: IpAddr,
    policy: &auth::SecurityPolicy,
    req: Request,
) -> Response {
    let headers = req.headers();
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let valid_host = if !policy.host_header_validation {
        !host.is_empty() && host.bytes().all(|b| b.is_ascii_graphic())
    } else if let Some(pinned) = &app.origin {
        pinned.split_once("://").is_some_and(|(_, h)| h == host)
            || auth::host_matches_domains(host, &policy.server_domains)
    } else {
        host.parse::<SocketAddr>().is_ok()
            || host.parse::<IpAddr>().is_ok()
            || host
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .is_some_and(|s| s.parse::<Ipv6Addr>().is_ok())
            || host == "localhost"
            || host
                .strip_prefix("localhost:")
                .is_some_and(|p| p.parse::<u16>().is_ok())
            || auth::host_matches_domains(host, &policy.server_domains)
    };
    let origin_ok = if !policy.csrf_protection {
        true
    } else {
        let origin_match = headers.get("origin").is_none_or(|v| {
            let Ok(s) = v.to_str() else { return false };
            if let Some(pinned) = &app.origin {
                s == pinned
                    || s.strip_prefix("http://")
                        .or_else(|| s.strip_prefix("https://"))
                        .is_some_and(|h| {
                            h == host && auth::host_matches_domains(host, &policy.server_domains)
                        })
            } else {
                s.strip_prefix("http://")
                    .or_else(|| s.strip_prefix("https://"))
                    == Some(host)
            }
        });
        let site_ok = headers
            .get("sec-fetch-site")
            .is_none_or(|v| v != "cross-site");
        origin_match && site_ok
    };
    if !valid_host || !origin_ok {
        return error(
            StatusCode::FORBIDDEN,
            "请核对管理地址、Host 域名或 CSRF 设置",
        );
    }
    let path = req.uri().path();
    if path == "/api/webhook" {
        return handle_webhook(app, req).await;
    }
    let Some(endpoint) = path.strip_prefix("/api/v1/") else {
        return if req.method() == "GET" {
            asset(&app.assets, path)
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    };
    let route = format!("{} {}", req.method(), endpoint);
    let request_origin = if let Some(pinned) = &app.origin {
        pinned.clone()
    } else {
        let scheme = headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.split(',').next().unwrap_or("").trim())
            .filter(|s| matches!(*s, "http" | "https"))
            .unwrap_or("http");
        format!("{scheme}://{host}")
    };
    let key = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    let cookie = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned();
    if route == "GET session" {
        return app.auth.session_status(&key, &cookie);
    }
    let is_auth = app.auth.authorized(&key, &cookie, route == "POST logout");
    if route != "POST login" && !is_auth {
        if let Some(secs) = app.auth.is_banned(peer_ip) {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!("连续登录失败过多，该 IP 已被禁止访问，请 {secs} 秒后重试"),
            );
        }
        return error(StatusCode::UNAUTHORIZED, "请重新登录");
    }
    if route == "POST logout" {
        return app.auth.logout_response(app.secure_cookie());
    }
    if route == "GET events" {
        return monitor::events();
    }
    if route == "GET system" {
        return Json(app.auth.policy().to_json()).into_response();
    }
    let Ok(permit) = app.workers.clone().try_acquire_owned() else {
        return error(StatusCode::TOO_MANY_REQUESTS, "服务繁忙");
    };
    let body = if req.method() == "GET" {
        Value::Null
    } else {
        if !headers
            .get("content-type")
            .is_some_and(|v| v == "application/json")
        {
            return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "需要 JSON");
        }
        let Ok(Ok(bytes)) = tokio::time::timeout(
            Duration::from_secs(8),
            to_bytes(req.into_body(), 1024 * 1024),
        )
        .await
        else {
            return error(StatusCode::PAYLOAD_TOO_LARGE, "请求超时或超过 1 MiB");
        };
        let Ok(v) = serde_json::from_slice(&bytes) else {
            return error(StatusCode::BAD_REQUEST, "无效 JSON");
        };
        v
    };
    let response = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        match route.as_str() {
            "POST login" | "POST credentials" => app.auth.submit(
                &app.home,
                body,
                route == "POST credentials",
                auth::AuthRequest {
                    key: &key,
                    cookie: &cookie,
                    peer_ip,
                    secure: app.secure_cookie(),
                },
            ),
            _ if !app.auth.authorized(&key, &cookie, false) => {
                Ok(error(StatusCode::UNAUTHORIZED, "请重新登录"))
            }
            "PATCH system" => app
                .auth
                .update_system(&app.home, body)
                .map(|v| Json(v).into_response()),
            _ => app
                .run(&route, body, &request_origin)
                .map(|v| Json(v).into_response()),
        }
    })
    .await;
    match response {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            let message = settings::safe_error(&e);
            let code = if message.contains("重新加载") || message.contains("正在执行") {
                StatusCode::CONFLICT
            } else {
                StatusCode::BAD_REQUEST
            };
            error(code, &message)
        }
        Err(_) => error(StatusCode::INTERNAL_SERVER_ERROR, "服务任务中断"),
    }
}
impl App {
    fn secure_cookie(&self) -> bool {
        self.origin
            .as_deref()
            .is_some_and(|o| o.starts_with("https://"))
    }
    fn run(self: &Arc<Self>, route: &str, body: Value, request_origin: &str) -> Result<Value> {
        match route {
            "GET config" => settings::view(self),
            "POST config/validate"
            | "PATCH config"
            | "POST config/restore"
            | "POST config/check"
            | "POST account"
            | "POST notify" => settings::change(self, route, body),
            "GET jobs" => jobs::current(self),
            "POST jobs" => jobs::start(self, body),
            "POST daemon/run" | "GET status" | "GET logs" | "GET history" | "GET cache"
            | "POST cache/clear" => monitor::read(self, route, &body, request_origin),
            _ => anyhow::bail!("未知接口或请求方法"),
        }
    }
}

struct InterfaceEndpoint {
    name: String,
    ip: IpAddr,
    up: bool,
    p2p: bool,
}

fn format_http_url(ip: IpAddr, port: u16) -> String {
    match (ip, port) {
        (IpAddr::V4(v4), 80) => format!("http://{v4}"),
        (IpAddr::V4(v4), _) => format!("http://{v4}:{port}"),
        (IpAddr::V6(v6), 80) => format!("http://[{v6}]"),
        (IpAddr::V6(v6), _) => format!("http://[{v6}]:{port}"),
    }
}

fn is_cgnat(v4: Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    a == 100 && (b & 0xc0) == 64
}

fn is_ula(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

fn usable_ip(listen: IpAddr, ip: IpAddr) -> bool {
    match (listen, ip) {
        (IpAddr::V4(_), IpAddr::V4(v4)) => {
            let [a, b, ..] = v4.octets();
            !v4.is_loopback()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_broadcast()
                && !v4.is_multicast()
                && !v4.is_documentation()
                && a != 0
                && a < 240
                && !(a == 198 && (b & 0xfe) == 18)
        }
        (IpAddr::V6(_), IpAddr::V6(v6)) => {
            let [s0, s1, s2, s3, ..] = v6.segments();
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && (s0 & 0xffc0) != 0xfe80
                && !(s0 == 0x2001 && s1 == 0x0db8)
                && v6.to_ipv4_mapped().is_none()
                && !(s0 == 0x0100 && s1 == 0 && s2 == 0 && s3 == 0)
        }
        _ => false,
    }
}

fn is_virtual_bridge(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with("docker")
        || lower.starts_with("virbr")
        || lower.starts_with("podman")
        || lower.starts_with("cni")
        || lower.starts_with("flannel")
        || lower.starts_with("veth")
        || lower.starts_with("vmnet")
        || lower.starts_with("vboxnet")
        || lower.starts_with("bridge")
        || lower.starts_with("vethernet (wsl")
        || lower.starts_with("vethernet (default switch")
        || lower
            .strip_prefix("br-")
            .is_some_and(|rest| rest.len() >= 6 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn ip_rank(ep: &InterfaceEndpoint) -> (u8, u8, &str, IpAddr) {
    let (tier, sub) = if is_virtual_bridge(&ep.name) {
        (3, 0)
    } else if ep.p2p {
        (2, 0)
    } else {
        match ep.ip {
            IpAddr::V4(v4) if v4.is_private() => {
                let sub = match v4.octets()[0] {
                    192 => 0,
                    10 => 1,
                    _ => 2,
                };
                (0, sub)
            }
            IpAddr::V4(v4) if is_cgnat(v4) => (2, 1),
            IpAddr::V4(_) => (1, 0),
            IpAddr::V6(v6) if is_ula(v6) => (2, 1),
            IpAddr::V6(_) => (1, 0),
        }
    };
    (tier, sub, ep.name.as_str(), ep.ip)
}

fn collect_accessible_urls(
    listen: SocketAddr,
    interfaces: Vec<InterfaceEndpoint>,
) -> Vec<(String, String)> {
    let mut usable: Vec<InterfaceEndpoint> = interfaces
        .into_iter()
        .filter(|ep| ep.up && usable_ip(listen.ip(), ep.ip))
        .collect();
    usable.sort_by(|a, b| ip_rank(a).cmp(&ip_rank(b)));
    let mut seen = HashSet::new();
    let mut urls = Vec::new();
    for ep in usable {
        if seen.insert(ep.ip) {
            urls.push((format_http_url(ep.ip, listen.port()), ep.name));
        }
    }
    urls
}

fn local_urls(listen: SocketAddr) -> Vec<(String, String)> {
    let Ok(ifaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let endpoints = ifaces
        .into_iter()
        .map(|iface| InterfaceEndpoint {
            up: iface.is_oper_up(),
            p2p: iface.is_p2p(),
            ip: iface.ip(),
            name: iface.name,
        })
        .collect();
    collect_accessible_urls(listen, endpoints)
}

fn available_origins(app: &App, request_origin: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |url: String, label: String| {
        if !url.is_empty() && seen.insert(url.clone()) {
            out.push(json!({"url": url, "label": label}));
        }
    };
    push(request_origin.to_owned(), "当前访问".into());
    if app.listen.ip().is_unspecified() {
        for (url, iface) in local_urls(app.listen) {
            push(url, iface);
        }
        let local: IpAddr = if app.listen.is_ipv6() {
            Ipv6Addr::LOCALHOST.into()
        } else {
            Ipv4Addr::LOCALHOST.into()
        };
        push(format_http_url(local, app.listen.port()), "本机回环".into());
    } else {
        push(
            format_http_url(app.listen.ip(), app.listen.port()),
            "监听地址".into(),
        );
    }
    out
}

fn browse(origin: &str) {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("explorer.exe");
    #[cfg(not(any(target_os = "macos", windows)))]
    let mut cmd = std::process::Command::new("xdg-open");
    if cmd
        .arg(origin)
        .env_remove("YMPT_WEB_TOKEN")
        .spawn()
        .is_err()
    {
        eprintln!("请手动打开 {origin}")
    }
}
pub fn serve(
    cli: &Cli,
    home: &Path,
    path: &Path,
    listen: Option<SocketAddr>,
    port: Option<u16>,
    open: bool,
    daemon: bool,
) -> Result<()> {
    let auth = auth::Auth::load(home)?;
    let addr = web_listen(listen.or(auth.listen()), port)?;
    let socket = std::net::TcpListener::bind(addr).context("管理端口监听失败")?;
    let addr = socket.local_addr()?;
    socket.set_nonblocking(true)?;
    let pinned = std::env::var("YMPT_WEB_ORIGIN").ok();
    let origin = if let Some(ref pinned) = pinned {
        let url = reqwest::Url::parse(pinned)?;
        ensure!(
            matches!(url.scheme(), "http" | "https")
                && url.origin().ascii_serialization() == *pinned,
            "YMPT_WEB_ORIGIN 需要完整来源，例如 https://ympt.example.org，末尾不加斜杠"
        );
        pinned.clone()
    } else if addr.ip().is_unspecified() {
        let local: IpAddr = if addr.is_ipv6() {
            Ipv6Addr::LOCALHOST.into()
        } else {
            Ipv4Addr::LOCALHOST.into()
        };
        format_http_url(local, addr.port())
    } else {
        format_http_url(addr.ip(), addr.port())
    };
    if daemon && !path.exists() {
        init::save(path, settings::EMPTY, false)?;
    }
    if !daemon
        && let Ok(src) = settings::read(path)
        && let Ok(c) = Config::parse(&src)
    {
        configure(cli, home, path, Some(&c))?
    }
    let state = Arc::new(App {
        home: home.into(),
        path: path.into(),
        listen: addr,
        assets: load_assets()?,
        auth,
        origin: pinned,
        workers: Arc::new(tokio::sync::Semaphore::new(8)),
        jobs: Mutex::new(jobs::Queue::default()),
        daemon,
        log_options: cli.into(),
    });
    let app = Router::new().fallback(dispatch).with_state(state.clone());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(10)
        .build()?;
    let server = thread::Builder::new()
        .name("ympt-web".into())
        .spawn(move || {
            let result = runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(socket)?;
                axum::serve(
                    listener,
                    app.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(async {
                    while !STOP.load(Ordering::Relaxed) {
                        tokio::time::sleep(Duration::from_millis(150)).await
                    }
                })
                .await
            });
            STOP.store(true, Ordering::Relaxed);
            result
        })?;
    eprintln!("YMPT Web {origin}");
    if addr.ip().is_unspecified() {
        if state.origin.is_some() {
            eprintln!("正在监听 {addr}");
        } else {
            let extras = local_urls(addr);
            if extras.is_empty() {
                eprintln!("正在监听 {addr}，未检测到其他可用网络地址");
            } else {
                eprintln!("其他访问地址：");
                for (url, iface) in extras {
                    eprintln!("  {url} ({iface})");
                }
            }
        }
    }
    if open {
        browse(&origin)
    }
    let result = if daemon {
        let res = daemon::serve(cli, home, path, false);
        STOP.store(true, Ordering::Relaxed);
        res
    } else {
        Ok(())
    };
    server
        .join()
        .map_err(|_| anyhow::anyhow!("Web 服务中断"))??;
    jobs::finish(&state)?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(name: &str, ip: &str, up: bool, p2p: bool) -> Result<InterfaceEndpoint> {
        Ok(InterfaceEndpoint {
            name: name.into(),
            ip: ip.parse()?,
            up,
            p2p,
        })
    }

    #[test]
    fn filters_and_ranks_ipv4_endpoints() -> Result<()> {
        let listen: SocketAddr = "0.0.0.0:28732".parse()?;
        let urls = collect_accessible_urls(
            listen,
            vec![
                ep("lo0", "127.0.0.1", true, false)?,
                ep("en1", "169.254.1.5", true, false)?,
                ep("utun4", "198.18.0.1", true, true)?,
                ep("en2", "192.168.1.50", false, false)?,
                ep("doc0", "192.0.2.10", true, false)?,
                ep("docker0", "172.17.0.1", true, false)?,
                ep("br-a1b2c3d4e5f6", "172.18.0.1", true, false)?,
                ep("tailscale0", "100.88.1.2", true, true)?,
                ep("eth1", "203.0.114.5", true, false)?,
                ep("br0", "10.0.0.8", true, false)?,
                ep("en0", "192.168.10.209", true, false)?,
                ep("en0-dup", "192.168.10.209", true, false)?,
                ep("en0", "2408:8207::1", true, false)?,
            ],
        );
        assert_eq!(
            urls,
            vec![
                ("http://192.168.10.209:28732".into(), "en0".into()),
                ("http://10.0.0.8:28732".into(), "br0".into()),
                ("http://203.0.114.5:28732".into(), "eth1".into()),
                ("http://100.88.1.2:28732".into(), "tailscale0".into()),
                ("http://172.18.0.1:28732".into(), "br-a1b2c3d4e5f6".into()),
                ("http://172.17.0.1:28732".into(), "docker0".into()),
            ]
        );
        Ok(())
    }

    #[test]
    fn filters_and_formats_ipv6_endpoints() -> Result<()> {
        let listen: SocketAddr = "[::]:28732".parse()?;
        let urls = collect_accessible_urls(
            listen,
            vec![
                ep("lo0", "::1", true, false)?,
                ep("en0", "fe80::1234", true, false)?,
                ep("en0", "2001:db8::1", true, false)?,
                ep("en0", "::ffff:192.168.1.1", true, false)?,
                ep("en0", "192.168.10.209", true, false)?,
                ep("tailscale0", "fd7a:115c:a1e0::1", true, true)?,
                ep("en0", "2408:8207::10", true, false)?,
            ],
        );
        assert_eq!(
            urls,
            vec![
                ("http://[2408:8207::10]:28732".into(), "en0".into()),
                (
                    "http://[fd7a:115c:a1e0::1]:28732".into(),
                    "tailscale0".into()
                ),
            ]
        );
        Ok(())
    }

    #[test]
    fn omits_default_http_port() -> Result<()> {
        assert_eq!(
            format_http_url("192.168.10.209".parse()?, 80),
            "http://192.168.10.209"
        );
        assert_eq!(
            format_http_url("2408:8207::10".parse()?, 80),
            "http://[2408:8207::10]"
        );
        Ok(())
    }

    #[test]
    fn resolves_listen_and_port_override() -> Result<()> {
        assert_eq!(web_listen(None, None)?, "0.0.0.0:28732".parse()?);
        assert_eq!(web_listen(None, Some(28733))?, "0.0.0.0:28733".parse()?);
        assert_eq!(
            web_listen(Some("127.0.0.1:28732".parse()?), Some(28734))?,
            "127.0.0.1:28734".parse()?
        );
        Ok(())
    }
}
