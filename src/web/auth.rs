use super::*;
use ring::{
    hmac::{self, HMAC_SHA256},
    pbkdf2::{self, PBKDF2_HMAC_SHA256},
};
use sha2::{Digest, Sha256};
use std::{
    num::NonZeroU32,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
const DEFAULT_PASSWORD: &str = "adminadmin";
const SYSTEM_CONFIG_FILE: &str = "system.yaml";
const COOKIE_NAME: &str = "ympt_session";
const DEFAULT_SESSION_TTL_DAYS: u16 = 7;
const MAX_SYSTEM_CONFIG_BYTES: u64 = 64 * 1024;

fn default_session_ttl_days() -> u16 {
    DEFAULT_SESSION_TTL_DAYS
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SystemConfig {
    #[serde(default)]
    web: WebSystemConfig,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct WebSystemConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    listen: Option<SocketAddr>,
    #[serde(default)]
    session_secret: String,
    #[serde(default = "default_session_ttl_days")]
    session_ttl_days: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<StoredAccount>,
}

impl Default for WebSystemConfig {
    fn default() -> Self {
        Self {
            listen: None,
            session_secret: String::new(),
            session_ttl_days: DEFAULT_SESSION_TTL_DAYS,
            account: None,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAccount {
    username: String,
    salt: String,
    hash: String,
}

#[derive(Clone)]
struct Account {
    username: String,
    salt: [u8; 16],
    hash: [u8; 32],
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("随机数生成失败"))?;
    Ok(bytes)
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn decode_fixed<const N: usize>(value: &str) -> Result<[u8; N]> {
    let bytes = hex::decode(value).context("系统配置文件 system.yaml 损坏")?;
    bytes
        .try_into()
        .map_err(|_| anyhow::anyhow!("系统配置文件 system.yaml 损坏"))
}

impl Account {
    fn new(username: &str, password: &str) -> Result<Self> {
        let salt = random()?;
        let mut hash = [0; 32];
        pbkdf2::derive(
            PBKDF2_HMAC_SHA256,
            ROUNDS,
            &salt,
            password.as_bytes(),
            &mut hash,
        );
        Ok(Self {
            username: username.into(),
            salt,
            hash,
        })
    }

    fn from_stored(stored: &StoredAccount) -> Result<Self> {
        let username = stored.username.trim();
        ensure!(
            !username.is_empty()
                && username.len() <= 128
                && !username.chars().any(char::is_control),
            "系统配置文件 system.yaml 损坏"
        );
        Ok(Self {
            username: username.into(),
            salt: decode_fixed(&stored.salt)?,
            hash: decode_fixed(&stored.hash)?,
        })
    }

    fn to_stored(&self) -> StoredAccount {
        StoredAccount {
            username: self.username.clone(),
            salt: hex::encode(self.salt),
            hash: hex::encode(self.hash),
        }
    }

    fn verify(&self, password: &str) -> bool {
        pbkdf2::verify(
            PBKDF2_HMAC_SHA256,
            ROUNDS,
            &self.salt,
            password.as_bytes(),
            &self.hash,
        )
        .is_ok()
    }
}

#[derive(Clone)]
struct CookieVerifier {
    secret: String,
    username: String,
    fingerprint: [u8; 32],
    ttl_secs: u64,
    default_password: bool,
}

impl CookieVerifier {
    fn sign(&self, expires: u64) -> String {
        let key = hmac::Key::new(HMAC_SHA256, self.secret.as_bytes());
        let msg = format!(
            "{expires}\0{}\0{}",
            self.username,
            hex::encode(self.fingerprint)
        );
        let tag = hmac::sign(&key, msg.as_bytes());
        format!("{expires}.{}", hex::encode(tag.as_ref()))
    }

    fn issue(&self) -> String {
        let expires = now_unix_secs().saturating_add(self.ttl_secs);
        self.sign(expires)
    }

    fn verify(&self, cookie_header: &str) -> bool {
        let Some(raw) = cookie_value(cookie_header, COOKIE_NAME) else {
            return false;
        };
        let Some((exp_str, sig_hex)) = raw.split_once('.') else {
            return false;
        };
        let Ok(expires) = exp_str.parse::<u64>() else {
            return false;
        };
        if expires <= now_unix_secs() {
            return false;
        }
        let Ok(sig) = hex::decode(sig_hex) else {
            return false;
        };
        if sig.len() != 32 {
            return false;
        }
        let key = hmac::Key::new(HMAC_SHA256, self.secret.as_bytes());
        let msg = format!(
            "{expires}\0{}\0{}",
            self.username,
            hex::encode(self.fingerprint)
        );
        hmac::verify(&key, msg.as_bytes(), &sig).is_ok()
    }
}

fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let (k, v) = part.trim().split_once('=')?;
        (k.trim() == name).then_some(v.trim())
    })
}

fn set_cookie_header(value: &str, max_age: u64, secure: bool) -> Result<axum::http::HeaderValue> {
    let mut cookie =
        format!("{COOKIE_NAME}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}");
    if secure {
        cookie.push_str("; Secure");
    }
    axum::http::HeaderValue::from_str(&cookie).context("Cookie 响应头无效")
}

struct Login {
    system: SystemConfig,
    account: Account,
    failures: Vec<Instant>,
    default_password: bool,
}

pub(super) struct Auth {
    listen: Option<SocketAddr>,
    login: Mutex<Login>,
    cookie: Mutex<CookieVerifier>,
    sessions: Mutex<Vec<(String, Instant)>>,
}

fn save_system_config(home: &Path, system: &SystemConfig) -> Result<()> {
    let yaml = serde_saphyr::to_string(system)?;
    settings::atomic(&home.join(SYSTEM_CONFIG_FILE), &yaml)
}

impl Auth {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join(SYSTEM_CONFIG_FILE);
        let mut dirty = false;
        let mut system = match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                ensure!(
                    meta.is_file() && meta.len() <= MAX_SYSTEM_CONFIG_BYTES,
                    "系统配置文件 system.yaml 无效"
                );
                let mut src = String::new();
                File::open(&path)?
                    .take(MAX_SYSTEM_CONFIG_BYTES + 1)
                    .read_to_string(&mut src)?;
                ensure!(
                    src.len() <= MAX_SYSTEM_CONFIG_BYTES as usize,
                    "系统配置文件 system.yaml 过大"
                );
                serde_saphyr::from_str::<SystemConfig>(&src)
                    .context("系统配置文件 system.yaml 损坏")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                dirty = true;
                SystemConfig::default()
            }
            Err(e) => return Err(e.into()),
        };
        ensure!(
            (1..=365).contains(&system.web.session_ttl_days),
            "system.yaml 中 web.session_ttl_days 应在 1 到 365 之间"
        );
        if system.web.session_secret.trim().is_empty() {
            system.web.session_secret = hex::encode(random::<32>()?);
            dirty = true;
        } else {
            ensure!(
                (32..=256).contains(&system.web.session_secret.len())
                    && system
                        .web
                        .session_secret
                        .bytes()
                        .all(|b| b.is_ascii_graphic()),
                "system.yaml 中 web.session_secret 无效"
            );
        }
        let (account, fingerprint) = match &system.web.account {
            Some(stored) => {
                let account = Account::from_stored(stored)?;
                let fp = account.hash;
                (account, fp)
            }
            None => {
                let password = initial_password(home)?;
                let account = Account::new("admin", &password)?;
                let fp: [u8; 32] = Sha256::digest(password.as_bytes()).into();
                (account, fp)
            }
        };
        if dirty {
            save_system_config(home, &system)?;
        }
        let default_password = account.verify(DEFAULT_PASSWORD);
        if default_password {
            eprintln!("警告：正在使用默认管理密码，请在可信网络中登录后立即前往系统设置修改");
        }
        let verifier = CookieVerifier {
            secret: system.web.session_secret.clone(),
            username: account.username.clone(),
            fingerprint,
            ttl_secs: u64::from(system.web.session_ttl_days) * 86_400,
            default_password,
        };
        let listen = system.web.listen;
        Ok(Self {
            listen,
            login: Mutex::new(Login {
                system,
                account,
                failures: vec![],
                default_password,
            }),
            cookie: Mutex::new(verifier),
            sessions: Mutex::default(),
        })
    }

    pub fn listen(&self) -> Option<SocketAddr> {
        self.listen
    }

    fn bearer_authorized(&self, key: &str, logout: bool) -> bool {
        if key.is_empty() {
            return false;
        }
        let mut found = false;
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        sessions.retain(|(token, start)| {
            if start.elapsed() >= Duration::from_secs(12 * 3600) {
                return false;
            }
            if bool::from(token.as_bytes().ct_eq(key.as_bytes())) {
                found = true;
                return !logout;
            }
            true
        });
        found
    }

    pub fn authorized(&self, key: &str, cookie_header: &str, logout: bool) -> bool {
        let bearer_ok = self.bearer_authorized(key, logout);
        if bearer_ok {
            return true;
        }
        self.cookie
            .lock()
            .is_ok_and(|verifier| verifier.verify(cookie_header))
    }

    pub fn session_status(&self, key: &str, cookie_header: &str) -> Response {
        if !self.authorized(key, cookie_header, false) {
            return Json(json!({"authenticated": false})).into_response();
        }
        let Ok(verifier) = self.cookie.lock() else {
            return Json(json!({"authenticated": false})).into_response();
        };
        Json(json!({
            "authenticated": true,
            "username": verifier.username,
            "defaultPassword": verifier.default_password,
        }))
        .into_response()
    }

    pub fn logout_response(&self, secure: bool) -> Response {
        let mut response = Json(json!({"ok": true})).into_response();
        if let Ok(header) = set_cookie_header("", 0, secure) {
            response
                .headers_mut()
                .insert(axum::http::header::SET_COOKIE, header);
        }
        response
    }

    // Run password verification on a blocking worker. Session reads do not wait for PBKDF2.
    pub fn submit(
        &self,
        home: &Path,
        body: Value,
        change: bool,
        key: &str,
        cookie_header: &str,
        secure: bool,
    ) -> Result<Response> {
        let mut login = self
            .login
            .lock()
            .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
        if change && !self.authorized(key, cookie_header, false) {
            return Ok(error(StatusCode::UNAUTHORIZED, "请重新登录"));
        }
        login
            .failures
            .retain(|t| t.elapsed() < Duration::from_secs(60));
        if login.failures.len() >= 8 {
            return Ok(error(StatusCode::TOO_MANY_REQUESTS, "尝试过多，请稍后重试"));
        }
        let username = body["username"].as_str().unwrap_or("").trim();
        let password = body["password"].as_str().unwrap_or("");
        if password.len() > 512
            || !login.account.verify(password)
            || (!change && username != login.account.username)
        {
            login.failures.push(Instant::now());
            return Ok(if change {
                error(StatusCode::BAD_REQUEST, "当前密码错误")
            } else {
                error(StatusCode::UNAUTHORIZED, "用户名或密码错误")
            });
        }
        login.failures.clear();
        if change {
            let new = body["newPassword"].as_str().unwrap_or("");
            if username.is_empty() || username.len() > 128 || username.chars().any(char::is_control)
            {
                return Ok(error(
                    StatusCode::BAD_REQUEST,
                    "请输入有效的用户名（最多 128 字节）",
                ));
            }
            if !new.is_empty()
                && (new.chars().count() < 8 || new.len() > 512 || new.trim().is_empty())
            {
                return Ok(error(
                    StatusCode::BAD_REQUEST,
                    "新密码至少 8 个字符，最多 512 字节",
                ));
            }
            let password = if new.is_empty() { password } else { new };
            let account = Account::new(username, password)?;
            let mut next_system = login.system.clone();
            next_system.web.account = Some(account.to_stored());
            save_system_config(home, &next_system)?;
            let default_password = password == DEFAULT_PASSWORD;
            login.system = next_system;
            login.account = account.clone();
            login.default_password = default_password;
            {
                let mut verifier = self
                    .cookie
                    .lock()
                    .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
                verifier.username = account.username;
                verifier.fingerprint = account.hash;
                verifier.default_password = default_password;
            }
            self.sessions
                .lock()
                .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?
                .clear();
            let mut response = Json(json!({"ok": true})).into_response();
            response.headers_mut().insert(
                axum::http::header::SET_COOKIE,
                set_cookie_header("", 0, secure)?,
            );
            return Ok(response);
        }
        let token = hex::encode(random::<32>()?);
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
        if sessions.len() >= 32 {
            sessions.remove(0);
        }
        sessions.push((format!("Bearer {token}"), Instant::now()));
        drop(sessions);
        let (cookie_val, ttl_secs) = {
            let verifier = self
                .cookie
                .lock()
                .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
            (verifier.issue(), verifier.ttl_secs)
        };
        let mut response = Json(json!({
            "username": login.account.username,
            "token": token,
            "defaultPassword": login.default_password,
        }))
        .into_response();
        response.headers_mut().insert(
            axum::http::header::SET_COOKIE,
            set_cookie_header(&cookie_val, ttl_secs, secure)?,
        );
        Ok(response)
    }
}

// Upgrades keep the previous secret as the initial password until explicitly changed.
fn initial_password(home: &Path) -> Result<String> {
    let token = if let Some(value) = std::env::var_os("YMPT_WEB_TOKEN") {
        value
            .into_string()
            .map_err(|_| anyhow::anyhow!("管理令牌无效"))?
    } else {
        let path = home.join("web.token");
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(DEFAULT_PASSWORD.into());
            }
            meta => ensure!(meta?.is_file(), "管理令牌文件无效"),
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                path.metadata()?.permissions().mode() & 0o077 == 0,
                "请将 web.token 权限设为 600"
            );
        }
        let mut value = String::new();
        File::open(&path)?.take(259).read_to_string(&mut value)?;
        ensure!(value.len() <= 258, "管理令牌文件过大");
        value.trim().to_owned()
    };
    ensure!(
        (32..=256).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic()),
        "原管理令牌无效"
    );
    Ok(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_hmac_survives_restart_and_invalidates_on_change() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let first = Auth::load(dir.path())?;
        let sys_path = dir.path().join(SYSTEM_CONFIG_FILE);
        assert!(sys_path.is_file());
        let saved = fs::read_to_string(&sys_path)?;
        assert!(saved.contains("session_secret:"));
        assert!(saved.contains("session_ttl_days: 7"));

        let cookie_val = first
            .cookie
            .lock()
            .map_err(|_| anyhow::anyhow!("lock"))?
            .issue();
        let header = format!("{COOKIE_NAME}={cookie_val}");
        assert!(first.authorized("", &header, false));

        // Reload from disk simulating service restart: same session_secret keeps cookie valid.
        let second = Auth::load(dir.path())?;
        assert!(second.authorized("", &header, false));

        // Tampered or expired cookies are rejected.
        let expired = second
            .cookie
            .lock()
            .map_err(|_| anyhow::anyhow!("lock"))?
            .sign(1);
        assert!(!second.authorized("", &format!("{COOKIE_NAME}={expired}"), false));
        assert!(!second.authorized("", &format!("{COOKIE_NAME}={cookie_val}00"), false));

        // Changing password invalidates old cookies immediately.
        let _ = second.submit(
            dir.path(),
            json!({
                "username": "manager",
                "password": DEFAULT_PASSWORD,
                "newPassword": "new-strong-password",
            }),
            true,
            "",
            &header,
            false,
        )?;
        assert!(!second.authorized("", &header, false));
        Ok(())
    }
}
