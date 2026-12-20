use crate::{config::*, http};
use anyhow::{Context, Result, bail, ensure};
use russh::{ChannelMsg, client, keys, keys::PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use std::{
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use suppaftp::{RustlsConnector, RustlsFtpStream, rustls};
use tokio::{io::AsyncReadExt, runtime::Runtime};
struct Host {
    host: String,
    port: u16,
    file: PathBuf,
}
impl client::Handler for Host {
    type Error = russh::Error;
    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        Ok(
            keys::check_known_hosts_path(&self.host, self.port, &key.public_key(), &self.file)
                .unwrap_or(false),
        )
    }
}
struct Ssh {
    last_read: std::time::Instant,
    session: client::Handle<Host>,
    sftp: Option<SftpSession>,
}
impl Ssh {
    async fn connect(s: &Source) -> Result<Self> {
        let host = s.host.as_deref().context("SSH host")?;
        let port = s.port.unwrap_or(22);
        let handler = Host {
            host: host.into(),
            port,
            file: expand(s.known_hosts.as_deref().unwrap_or("~/.ssh/known_hosts")),
        };
        let mut session =
            client::connect(Arc::new(client::Config::default()), (host, port), handler)
                .await
                .context("检查 SSH 主机地址和 known_hosts 主机公钥")?;
        let auth = if let Some(path) = &s.private_key_path {
            let key = keys::load_secret_key(
                expand(path),
                (!s.password.is_empty()).then_some(s.password.as_str()),
            )?;
            let alg = session.best_supported_rsa_hash().await?.flatten();
            session
                .authenticate_publickey(
                    &s.username,
                    keys::PrivateKeyWithHashAlg::new(Arc::new(key), alg),
                )
                .await?
        } else {
            session
                .authenticate_password(&s.username, &s.password)
                .await?
        };
        ensure!(auth.success(), "SSH 认证失败");
        let sftp = if s.mode == Mode::Sftp {
            let ch = session.channel_open_session().await?;
            ch.request_subsystem(true, "sftp").await?;
            Some(SftpSession::new(ch.into_stream()).await?)
        } else {
            None
        };
        Ok(Self {
            session,
            sftp,
            last_read: std::time::Instant::now(),
        })
    }
    async fn read(&self, path: &str) -> Result<Vec<u8>> {
        let mut buf = vec![];
        if let Some(sftp) = &self.sftp {
            sftp.open(path)
                .await?
                .take(http::MAX + 1)
                .read_to_end(&mut buf)
                .await?;
        } else {
            let mut ch = self.session.channel_open_session().await?;
            ch.exec(true, format!("cat -- '{}'", path.replace('\'', "'\\''")))
                .await?;
            let mut ok = false;
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        buf.extend_from_slice(&data);
                        ensure!(buf.len() as u64 <= http::MAX, "文件过大")
                    }
                    ChannelMsg::ExitStatus { exit_status } => ok = exit_status == 0,
                    _ => (),
                }
            }
            ensure!(ok, "SSH 读取失败")
        }
        ensure!(buf.len() as u64 <= http::MAX, "文件过大");
        Ok(buf)
    }
}
fn socket(addr: std::net::SocketAddr, timeout: Duration) -> std::io::Result<TcpStream> {
    let tcp = TcpStream::connect_timeout(&addr, timeout)?;
    tcp.set_read_timeout(Some(timeout))?;
    tcp.set_write_timeout(Some(timeout))?;
    Ok(tcp)
}
fn ftp(s: &Source, timeout: Duration) -> Result<RustlsFtpStream> {
    let host = s.host.as_deref().context("FTP host")?;
    let addr = (host, s.port.unwrap_or(21))
        .to_socket_addrs()?
        .next()
        .context("FTP DNS")?;
    let mut ftp = RustlsFtpStream::connect_with_stream(socket(addr, timeout)?)?;
    if s.mode == Mode::Ftps {
        let mut roots =
            rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = &s.ca_file {
            use rustls::pki_types::{CertificateDer, pem::PemObject};
            roots.add(CertificateDer::from_pem_file(expand(path))?)?;
        }
        // Reuse the ring provider linked by reqwest.
        #[allow(deprecated)]
        let provider = rustls::crypto::ring::default_provider();
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        ftp = ftp.into_secure(RustlsConnector::from(Arc::new(tls)), host)?;
    }
    ftp.set_passive_nat_workaround(true);
    ftp.login(&s.username, &s.password)?;
    ftp.transfer_type(suppaftp::types::FileType::Binary)?;
    Ok(ftp.passive_stream_builder(move |addr| {
        socket(addr, timeout).map_err(suppaftp::FtpError::ConnectionError)
    }))
}
enum Connection {
    Ssh(Runtime, Box<Ssh>),
    Ftp(Box<RustlsFtpStream>),
}
pub struct Pool {
    slots: Vec<Mutex<Option<Connection>>>,
    next: AtomicUsize,
    web: reqwest::blocking::Client,
}
pub(crate) fn remote_path(original: &str, root: &str, maps: &[Mapping]) -> Result<String> {
    let normalized = original.replace('\\', "/");
    let safe = |p: &str| !p.contains(['\r', '\n', '\0', '\\']) && !p.split('/').any(|s| s == "..");
    ensure!(
        safe(&normalized) && safe(root) && !root.starts_with("~/"),
        "非法远程种子路径"
    );
    let mut path = normalized.clone();
    let mut longest = None;
    for m in maps {
        let from = m.from.replace('\\', "/");
        let prefix = from.trim_end_matches('/');
        if let Some(tail) = normalized.strip_prefix(prefix)
            && (tail.is_empty() || tail.starts_with('/'))
            && longest.is_none_or(|n| prefix.len() >= n)
        {
            ensure!(safe(&m.to) && !m.to.starts_with("~/"), "非法远程路径映射");
            path = format!(
                "{}/{}",
                m.to.trim_end_matches('/'),
                tail.trim_start_matches('/')
            );
            longest = Some(prefix.len());
        }
    }
    if !root.is_empty() {
        let rel = if maps.is_empty() && client_absolute(original) {
            path.rsplit('/').next().context("缺少种子文件名")?
        } else {
            path.trim_start_matches('/')
        };
        path = format!("{}/{}", root.trim_end_matches('/'), rel);
    }
    Ok(path)
}
impl Pool {
    pub fn new(c: &Client, proxy_mode: ProxyMode) -> Result<Self> {
        let mut builder = http::apply_proxy(
            http::builder(c.timeout.duration()),
            proxy_mode,
            c.proxy.as_deref(),
            &format!("clients[{}].proxy", c.id),
        )?
        .danger_accept_invalid_certs(c.tls_skip_verify);
        if let Some(path) = &c.torrent_source.ca_file {
            builder = builder
                .add_root_certificate(reqwest::Certificate::from_pem(&fs::read(expand(path))?)?);
        }
        Ok(Self {
            slots: (0..c.torrent_source.pool_size)
                .map(|_| Mutex::new(None))
                .collect(),
            next: AtomicUsize::new(0),
            web: builder.build()?,
        })
    }
    pub fn read(&self, c: &Client, original: &str) -> Result<Vec<u8>> {
        let s = &c.torrent_source;
        let path = if matches!(s.mode, Mode::Local | Mode::Api) {
            let mut path = mapped(original, &s.path_mappings);
            if !s.root.is_empty() {
                let root = expand(&s.root);
                path = if client_absolute(original) && s.path_mappings.is_empty() {
                    root.join(
                        original
                            .rsplit(['/', '\\'])
                            .next()
                            .context("缺少种子文件名")?,
                    )
                } else {
                    root.join(path.strip_prefix("/").unwrap_or(&path))
                };
            }
            path.into_os_string()
                .into_string()
                .map_err(|_| anyhow::anyhow!("路径不是 UTF-8"))?
        } else {
            remote_path(original, &s.root, &s.path_mappings)?
        };
        let path = path.as_str();
        ensure!(
            path.to_lowercase().ends_with(".torrent")
                && !path.contains(['\r', '\n', '\0'])
                && !path.split(['/', '\\']).any(|s| s == ".."),
            "非法 torrent 路径"
        );
        self.read_path(c, path).with_context(|| {
            ConfigError::field(
                format!("clients[{}].torrent_source.path_mappings", c.id),
                format!("检查挂载和读取权限 {original} → {path}"),
            )
        })
    }
    fn read_path(&self, c: &Client, path: &str) -> Result<Vec<u8>> {
        let s = &c.torrent_source;
        let timeout = c.timeout.duration();
        match s.mode {
            Mode::Local | Mode::Api => {
                let f = fs::File::open(path)?;
                http::bounded(f)
            }
            Mode::Webdav => {
                let mut url = reqwest::Url::parse(s.url.as_deref().context("WebDAV URL")?)?;
                url.path_segments_mut()
                    .map_err(|_| anyhow::anyhow!("WebDAV URL"))?
                    .pop_if_empty()
                    .extend(path.split('/').filter(|x| !x.is_empty()));
                Ok(http::send(self.web.get(url).basic_auth(&s.username, Some(&s.password)))?.body)
            }
            _ => {
                let mut guard = self.slots
                    [self.next.fetch_add(1, Ordering::Relaxed) % self.slots.len()]
                .lock()
                .map_err(|_| anyhow::anyhow!("连接池异常"))?;
                let started = std::time::Instant::now();
                loop {
                    let reused = guard.is_some();
                    let remaining = || {
                        timeout
                            .checked_sub(started.elapsed())
                            .context("远程读取超时")
                    };
                    let timeout = remaining()?;
                    if guard.is_none() {
                        *guard = Some(match s.mode {
                            Mode::Sftp | Mode::Ssh => {
                                let rt = tokio::runtime::Builder::new_current_thread()
                                    .enable_all()
                                    .build()?;
                                let client = rt.block_on(async {
                                    tokio::time::timeout(timeout, Ssh::connect(s)).await
                                })??;
                                Connection::Ssh(rt, Box::new(client))
                            }
                            Mode::Ftp | Mode::Ftps => Connection::Ftp(Box::new(ftp(s, timeout)?)),
                            _ => bail!("未知来源"),
                        })
                    }
                    let mut conn = guard.take().context("远程连接初始化失败")?;
                    let timeout = remaining()?;
                    // Drive the single-thread SSH runtime after idle time. A closed channel
                    // may otherwise leave an SFTP request waiting for its full timeout.
                    if let Connection::Ssh(rt, ssh) = &mut conn
                        && reused
                        && ssh.last_read.elapsed() >= Duration::from_secs(1)
                    {
                        let ping = rt.block_on(async {
                            tokio::time::timeout(
                                (timeout / 3).min(Duration::from_secs(3)),
                                ssh.session.send_ping(),
                            )
                            .await
                        });
                        if !matches!(ping, Ok(Ok(()))) || ssh.session.is_closed() {
                            continue;
                        }
                    }
                    let timeout = remaining()?;
                    let read = (|| -> Result<Vec<u8>> {
                        Ok(match &mut conn {
                            Connection::Ssh(rt, ssh) => rt.block_on(async {
                                tokio::time::timeout(timeout, ssh.read(path)).await
                            })??,
                            Connection::Ftp(ftp) => {
                                let mut stream = ftp.retr_as_stream(path)?;
                                let buf = http::bounded(&mut stream)?;
                                stream.finish()?;
                                buf
                            }
                        })
                    })();
                    match read {
                        Ok(bytes) => {
                            if let Connection::Ssh(_, ssh) = &mut conn {
                                ssh.last_read = std::time::Instant::now();
                            }
                            *guard = Some(conn);
                            return Ok(bytes);
                        }
                        Err(e) if reused && disconnected(&conn, &e) => continue,
                        Err(e) => return Err(e),
                    }
                }
            }
        }
    }
}

fn disconnected(conn: &Connection, error: &anyhow::Error) -> bool {
    use std::io::ErrorKind::*;
    use suppaftp::{FtpError, Status};
    if let Connection::Ssh(_, ssh) = conn {
        return ssh.session.is_closed()
            || matches!(
                error.downcast_ref::<russh::Error>(),
                Some(russh::Error::Disconnect)
            );
    }
    match error.downcast_ref::<FtpError>() {
        Some(FtpError::UnexpectedResponse(r)) => {
            matches!(r.status, Status::NotAvailable | Status::Closing)
        }
        Some(FtpError::ConnectionError(e)) => matches!(
            e.kind(),
            BrokenPipe | ConnectionReset | ConnectionAborted | UnexpectedEof | NotConnected
        ),
        Some(FtpError::BadResponse) => true,
        _ => false,
    }
}
