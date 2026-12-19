//! The HTTP runtime only handles transport. All synchronous ympt work runs off it.
use super::*;
use axum::{
    Json, Router,
    body::{Bytes, to_bytes},
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::{collections::HashMap, io::Read, net::SocketAddr, thread, time::Duration};
use subtle::ConstantTimeEq;

mod jobs;
mod monitor;
mod settings;
pub use jobs::progress;
pub use monitor::{changed, schedule};
pub(crate) use settings::revision;

type Assets = HashMap<String, Bytes>;
struct App {
    home: PathBuf,
    path: PathBuf,
    origin: String,
    authorization: String,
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

async fn dispatch(State(app): State<Arc<App>>, req: Request) -> Response {
    let mut response = handle(app, req).await;
    for (key, value) in [
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; frame-ancestors 'none'; base-uri 'none'; object-src 'none'",
        ),
    ] {
        response
            .headers_mut()
            .insert(key, axum::http::HeaderValue::from_static(value));
    }
    response
}

async fn handle(app: Arc<App>, req: Request) -> Response {
    let headers = req.headers();
    let host = app.origin.split_once("://").map(|(_, h)| h).unwrap_or("");
    if !headers.get("host").is_some_and(|v| v == host)
        || headers
            .get("origin")
            .is_some_and(|v| v != app.origin.as_str())
        || headers
            .get("sec-fetch-site")
            .is_some_and(|v| v == "cross-site")
    {
        return error(StatusCode::FORBIDDEN, "请核对管理地址 YMPT_WEB_ORIGIN");
    }
    let path = req.uri().path();
    let Some(endpoint) = path.strip_prefix("/api/v1/") else {
        return if req.method() == "GET" {
            asset(&app.assets, path)
        } else {
            StatusCode::NOT_FOUND.into_response()
        };
    };
    if !headers
        .get("authorization")
        .is_some_and(|v| bool::from(v.as_bytes().ct_eq(app.authorization.as_bytes())))
    {
        return error(StatusCode::UNAUTHORIZED, "请输入正确的管理令牌");
    }
    if req.method() == "GET" && endpoint == "events" {
        return monitor::events();
    }
    let route = format!("{} {}", req.method(), endpoint);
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
        app.run(&route, body)
    })
    .await;
    match response {
        Ok(Ok(v)) => Json(v).into_response(),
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
    fn run(self: &Arc<Self>, route: &str, body: Value) -> Result<Value> {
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
            | "POST cache/clear" => monitor::read(self, route, &body),
            _ => anyhow::bail!("未知接口或请求方法"),
        }
    }
}

fn credentials(home: &Path, addr: SocketAddr) -> Result<String> {
    let token = if let Ok(token) = std::env::var("YMPT_WEB_TOKEN") {
        token
    } else {
        ensure!(
            addr.ip().is_loopback(),
            "外部监听必须显式设置 YMPT_WEB_TOKEN"
        );
        let path = home.join("web.token");
        if !path.exists() {
            let mut random = [0u8; 32];
            getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("生成管理令牌失败"))?;
            init::save(&path, &hex::encode(random), false)?;
        }
        ensure!(path.symlink_metadata()?.is_file(), "管理令牌文件无效");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                path.metadata()?.permissions().mode() & 0o077 == 0,
                "请将 web.token 权限设为 600"
            );
        }
        eprintln!("管理令牌文件 {}", path.display());
        let mut value = String::new();
        File::open(&path)?.take(259).read_to_string(&mut value)?;
        ensure!(value.len() <= 258, "管理令牌文件过大");
        value.trim().to_owned()
    };
    ensure!(
        (32..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
        "管理令牌需要 32 至 256 字节随机可见 ASCII 字符"
    );
    Ok(format!("Bearer {token}"))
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
    addr: SocketAddr,
    open: bool,
    daemon: Option<bool>,
) -> Result<()> {
    let authorization = credentials(home, addr)?;
    let socket = std::net::TcpListener::bind(addr).context("管理端口监听失败")?;
    let addr = socket.local_addr()?;
    socket.set_nonblocking(true)?;
    let origin = std::env::var("YMPT_WEB_ORIGIN").unwrap_or_else(|_| {
        if addr.ip().is_unspecified() {
            format!("http://127.0.0.1:{}", addr.port())
        } else {
            format!("http://{addr}")
        }
    });
    let url = reqwest::Url::parse(&origin)?;
    ensure!(
        matches!(url.scheme(), "http" | "https") && url.origin().ascii_serialization() == origin,
        "YMPT_WEB_ORIGIN 需要完整来源，例如 https://ympt.example.org，末尾不加斜杠"
    );
    if daemon.is_some() && !path.exists() {
        init::save(path, settings::EMPTY, false)?;
    }
    if daemon.is_none()
        && let Ok(src) = settings::read(path)
        && let Ok(c) = Config::parse(&src)
    {
        configure(cli, home, path, Some(&c))?
    }
    let state = Arc::new(App {
        home: home.into(),
        path: path.into(),
        assets: load_assets()?,
        authorization,
        origin: origin.clone(),
        workers: Arc::new(tokio::sync::Semaphore::new(8)),
        jobs: Mutex::new(jobs::Queue::default()),
        daemon: daemon.is_some(),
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
                axum::serve(listener, app)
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
    if open {
        browse(&origin)
    }
    let result = if let Some(once) = daemon {
        let res = daemon::serve(cli, home, path, once, false);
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
