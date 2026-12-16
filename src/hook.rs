use crate::{config::Daemon, domain::valid_hash};
use anyhow::{Context, Result, ensure};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

pub struct Hooks {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    queue: Receiver<String>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    info_hash: String,
}

fn receive(stream: &mut TcpStream, token: &str) -> Result<Option<String>> {
    let mut buf = [0; 8192];
    let mut used = 0;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        stream.set_read_timeout(Some(
            deadline
                .checked_duration_since(Instant::now())
                .context("超时")?,
        ))?;
        let n = stream.read(&mut buf[used..])?;
        ensure!(n > 0, "无效请求");
        used += n;
        let mut headers = [httparse::EMPTY_HEADER; 32];
        let mut request = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(start) = request.parse(&buf[..used])? else {
            continue;
        };
        ensure!(
            request.method == Some("POST") && request.path == Some("/api/webhook"),
            "仅接受 POST /api/webhook"
        );
        let mut length = None;
        let mut authenticated = false;
        for h in request.headers.iter() {
            if h.name.eq_ignore_ascii_case("authorization") {
                if authenticated || !bool::from(h.value.ct_eq(token.as_bytes())) {
                    return Ok(None);
                }
                authenticated = true;
            }
            if h.name.eq_ignore_ascii_case("content-length") {
                ensure!(length.is_none(), "重复长度");
                length = Some(std::str::from_utf8(h.value)?.parse::<usize>()?);
            }
            ensure!(
                !h.name.eq_ignore_ascii_case("transfer-encoding"),
                "不支持分块"
            );
        }
        if !authenticated {
            return Ok(None);
        }
        let len = length.context("缺少长度")?;
        ensure!(len <= 512 && start + len <= buf.len(), "请求过大");
        if used < start + len {
            continue;
        }
        ensure!(used == start + len, "多余内容");
        let event: Event = serde_json::from_slice(&buf[start..used])?;
        ensure!(valid_hash(&event.info_hash), "无效哈希");
        return Ok(Some(event.info_hash.to_ascii_lowercase()));
    }
}

impl Hooks {
    pub fn open(d: &Daemon, socket: Option<&TcpListener>) -> Result<Option<Self>> {
        let Some(socket) = socket else {
            return Ok(None);
        };
        let token = format!("Bearer {}", d.token.as_deref().context("缺少 token")?);
        let listener = socket.try_clone()?;
        listener.set_nonblocking(true)?;
        let (tx, queue) = sync_channel(128);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let handle = thread::Builder::new()
            .name("webhook".into())
            .spawn(move || {
                let mut window = Instant::now();
                let mut requests = 0;
                while !flag.load(Ordering::Relaxed) {
                    let Ok((mut socket, _)) = listener.accept() else {
                        thread::sleep(Duration::from_millis(40));
                        continue;
                    };
                    if socket
                        .set_write_timeout(Some(Duration::from_secs(1)))
                        .is_err()
                    {
                        continue;
                    }
                    if window.elapsed() >= Duration::from_secs(1) {
                        requests = 0;
                        window = Instant::now()
                    }
                    requests += 1;
                    let status = if requests > 16 {
                        "429 Too Many Requests"
                    } else {
                        match receive(&mut socket, &token) {
                            Ok(Some(hash)) => {
                                if tx.try_send(hash).is_ok() {
                                    "202 Accepted"
                                } else {
                                    "503 Service Unavailable"
                                }
                            }
                            Ok(None) => "401 Unauthorized",
                            Err(_) => "400 Bad Request",
                        }
                    };
                    let _ = write!(
                        socket,
                        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                    );
                }
            })?;
        Ok(Some(Self {
            thread: Some(handle),
            stop,
            queue,
        }))
    }
    pub fn drain(&self) -> Vec<String> {
        self.queue.try_iter().take(128).collect()
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
