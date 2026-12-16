use crate::{config::Daemon, domain::valid_hash};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

pub struct Hooks {
    stop: Arc<AtomicBool>,
    workers: Vec<thread::JoinHandle<()>>,
    queue: Arc<Mutex<Queue>>,
}

struct Queue {
    pending: BTreeSet<String>,
    window: Instant,
    requests: usize,
}

impl Queue {
    fn push(&mut self, hash: String) -> &'static str {
        if self.window.elapsed() >= Duration::from_secs(1) {
            self.requests = 0;
            self.window = Instant::now();
        }
        if self.requests >= 64 {
            return "429 Too Many Requests";
        }
        self.requests += 1;
        if self.pending.len() >= 2048 && !self.pending.contains(&hash) {
            return "503 Service Unavailable";
        }
        self.pending.insert(hash);
        "202 Accepted"
    }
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
        let mut authorization = None;
        for h in request.headers.iter() {
            if h.name.eq_ignore_ascii_case("authorization") {
                authorization =
                    Some(authorization.is_none() && bool::from(h.value.ct_eq(token.as_bytes())));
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
        // Closing with unread POST data can reset the TCP connection and lose
        // the 401. Finish the bounded frame before responding, even on auth failure.
        let len = length.unwrap_or(0);
        ensure!(len <= 512 && start + len <= buf.len(), "请求过大");
        if used < start + len {
            continue;
        }
        if authorization != Some(true) {
            return Ok(None);
        }
        let end = start + len;
        ensure!(
            buf[end..used].iter().all(u8::is_ascii_whitespace),
            "多余内容"
        );
        let event: Event = serde_json::from_slice(&buf[start..end])?;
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
        socket.set_nonblocking(true)?;
        let mut hooks = Self {
            workers: Vec::new(),
            stop: Arc::new(AtomicBool::new(false)),
            queue: Arc::new(Mutex::new(Queue {
                pending: BTreeSet::new(),
                window: Instant::now(),
                requests: 0,
            })),
        };
        for i in 0..4 {
            let flag = hooks.stop.clone();
            let queue = hooks.queue.clone();
            let listener = socket.try_clone()?;
            let token = token.clone();
            let worker = thread::Builder::new()
                .name(format!("webhook-{i}"))
                .spawn(move || {
                    while !flag.load(Ordering::Relaxed) {
                        let Ok((mut socket, _)) = listener.accept() else {
                            thread::sleep(Duration::from_millis(40));
                            continue;
                        };
                        if socket.set_nonblocking(false).is_err()
                            || socket
                                .set_write_timeout(Some(Duration::from_secs(1)))
                                .is_err()
                        {
                            continue;
                        }
                        let status = match receive(&mut socket, &token) {
                            Ok(Some(hash)) => queue
                                .lock()
                                .map_or("503 Service Unavailable", |mut q| q.push(hash)),
                            Ok(None) => "401 Unauthorized",
                            Err(_) => "400 Bad Request",
                        };
                        let _ = write!(
                            socket,
                            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
                        );
                    }
                })?;
            hooks.workers.push(worker);
        }
        Ok(Some(hooks))
    }
    pub fn drain(&self) -> Vec<String> {
        let Ok(mut queue) = self.queue.lock() else {
            return Vec::new();
        };
        std::mem::take(&mut queue.pending).into_iter().collect()
    }
}
impl Drop for Hooks {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
#[test]
fn duplicate_events_do_not_fill_pending_queue() {
    let mut queue = Queue {
        pending: (0..2048).map(|i| format!("{i:040x}")).collect(),
        window: Instant::now(),
        requests: 0,
    };
    for _ in 0..63 {
        assert_eq!(queue.push("0".repeat(40)), "202 Accepted");
    }
    assert_eq!(queue.pending.len(), 2048);
    assert_eq!(queue.push("a".repeat(40)), "503 Service Unavailable");
    assert_eq!(queue.push("0".repeat(40)), "429 Too Many Requests");
}
