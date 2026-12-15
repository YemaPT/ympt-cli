use crate::{config::*, http};
use anyhow::{Context, Result, bail, ensure};
use russh::{ChannelMsg, client, keys, keys::PublicKeyOrCertificate};
use russh_sftp::client::SftpSession;
use std::{
    fs,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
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
        Ok(Self { session, sftp })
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
impl Pool {
    pub fn new(c: &Client) -> Result<Self> {
        let mut builder =
            http::builder(c.timeout.duration()).danger_accept_invalid_certs(c.tls_skip_verify);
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
        let mut path = mapped(original, &s.path_mappings);
        if !s.root.is_empty() {
            let root = expand(&s.root);
            path = if path.is_absolute() && s.path_mappings.is_empty() {
                root.join(path.file_name().context("缺少种子文件名")?)
            } else {
                root.join(path.strip_prefix("/").unwrap_or(&path))
            };
        }
        let path = path.to_str().context("路径不是 UTF-8")?;
        ensure!(
            path.to_lowercase().ends_with(".torrent")
                && !path.contains(['\r', '\n', '\0'])
                && !path.split(['/', '\\']).any(|s| s == ".."),
            "非法 torrent 路径"
        );
        self.read_path(c, path).with_context(|| {
            format!(
                "clients[{}].torrent_source.path_mappings 检查挂载和读取权限 {original} → {path}",
                c.id
            )
        })
    }
    fn read_path(&self, c: &Client, path: &str) -> Result<Vec<u8>> {
        let s = &c.torrent_source;
        let timeout = c.timeout.duration();
        match s.mode {
            Mode::Local | Mode::Api => {
                let f = fs::File::open(path).with_context(|| {
                    let list = fs::read_dir(Path::new(path).parent().unwrap_or(Path::new(".")))
                        .into_iter()
                        .flatten()
                        .flatten()
                        .take(20)
                        .map(|e| e.file_name())
                        .collect::<Vec<_>>();
                    format!("目录前 20 项 {list:?}")
                })?;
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
                let bytes = match &mut conn {
                    Connection::Ssh(rt, ssh) => {
                        rt.block_on(async { tokio::time::timeout(timeout, ssh.read(path)).await })??
                    }
                    Connection::Ftp(ftp) => {
                        let mut stream = ftp.retr_as_stream(path)?;
                        let buf = http::bounded(&mut stream)?;
                        ftp.finalize_retr_stream(stream)?;
                        buf
                    }
                };
                *guard = Some(conn);
                Ok(bytes)
            }
        }
    }
}
