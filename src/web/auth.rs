use super::*;
use ring::{
    hmac::{self, HMAC_SHA256},
    pbkdf2::{self, PBKDF2_HMAC_SHA256},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::IpAddr,
    num::NonZeroU32,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
const DEFAULT_PASSWORD: &str = "adminadmin";
const SYSTEM_CONFIG_FILE: &str = "system.yaml";
const COOKIE_NAME: &str = "ympt_session";
const DEFAULT_SESSION_TTL_DAYS: u16 = 7;
const DEFAULT_MAX_AUTH_FAILURES: u32 = 8;
const DEFAULT_BAN_DURATION_SECS: u64 = 3600;
const MAX_SYSTEM_CONFIG_BYTES: u64 = 64 * 1024;
const MAX_TRACKED_IPS: usize = 4096;

fn default_session_ttl_days() -> u16 {
    DEFAULT_SESSION_TTL_DAYS
}
fn default_max_auth_failures() -> u32 {
    DEFAULT_MAX_AUTH_FAILURES
}
fn default_ban_duration_secs() -> u64 {
    DEFAULT_BAN_DURATION_SECS
}
fn default_true() -> bool {
    true
}
fn default_server_domains() -> Vec<String> {
    vec!["*".into()]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub(super) enum Locale {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "en")]
    En,
}

impl Locale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
        }
    }

    fn parse(s: &str) -> Result<Self> {
        match s {
            "zh-CN" => Ok(Self::ZhCn),
            "zh-TW" => Ok(Self::ZhTw),
            "en" => Ok(Self::En),
            _ => anyhow::bail!("不支持的语言设置"),
        }
    }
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
    #[serde(default)]
    language: Locale,
    #[serde(default = "default_max_auth_failures")]
    max_auth_failures: u32,
    #[serde(default = "default_ban_duration_secs")]
    ban_duration_secs: u64,
    #[serde(default = "default_true")]
    clickjacking_protection: bool,
    #[serde(default = "default_true")]
    csrf_protection: bool,
    #[serde(default = "default_true")]
    host_header_validation: bool,
    #[serde(default = "default_server_domains")]
    server_domains: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<StoredAccount>,
}

impl Default for WebSystemConfig {
    fn default() -> Self {
        Self {
            listen: None,
            session_secret: String::new(),
            session_ttl_days: DEFAULT_SESSION_TTL_DAYS,
            language: Locale::ZhCn,
            max_auth_failures: DEFAULT_MAX_AUTH_FAILURES,
            ban_duration_secs: DEFAULT_BAN_DURATION_SECS,
            clickjacking_protection: true,
            csrf_protection: true,
            host_header_validation: true,
            server_domains: default_server_domains(),
            account: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct SecurityPolicy {
    pub language: Locale,
    pub max_auth_failures: u32,
    pub ban_duration_secs: u64,
    pub clickjacking_protection: bool,
    pub csrf_protection: bool,
    pub host_header_validation: bool,
    pub server_domains: Vec<String>,
}

impl SecurityPolicy {
    fn from_web(web: &WebSystemConfig) -> Self {
        Self {
            language: web.language,
            max_auth_failures: web.max_auth_failures,
            ban_duration_secs: web.ban_duration_secs,
            clickjacking_protection: web.clickjacking_protection,
            csrf_protection: web.csrf_protection,
            host_header_validation: web.host_header_validation,
            server_domains: web.server_domains.clone(),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "language": self.language.as_str(),
            "maxAuthFailures": self.max_auth_failures,
            "banDurationSecs": self.ban_duration_secs,
            "clickjackingProtection": self.clickjacking_protection,
            "csrfProtection": self.csrf_protection,
            "hostHeaderValidation": self.host_header_validation,
            "serverDomains": self.server_domains,
        })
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

fn normalize_domains(raw: &[String]) -> Result<Vec<String>> {
    ensure!(raw.len() <= 64, "服务器域名列表最多 64 项");
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let domain = item.trim().to_ascii_lowercase();
        if domain.is_empty() {
            continue;
        }
        ensure!(
            domain.len() <= 255
                && !domain.contains("://")
                && !domain.contains('/')
                && !domain.contains('?')
                && !domain.contains('#')
                && domain.bytes().all(|b| b.is_ascii_graphic()),
            "服务器域名格式无效，请只填写域名或主机名（不含 http:// 与路径）"
        );
        if !out.contains(&domain) {
            out.push(domain);
        }
    }
    Ok(out)
}

pub(super) fn host_matches_domains(host: &str, domains: &[String]) -> bool {
    if host.is_empty() || domains.is_empty() {
        return false;
    }
    let full = host.to_ascii_lowercase();
    let name = if let Some(rest) = full.strip_prefix('[') {
        rest.split_once(']').map_or(full.as_str(), |(addr, _)| addr)
    } else if let Some((h, p)) = full.rsplit_once(':')
        && p.parse::<u16>().is_ok()
    {
        h
    } else {
        full.as_str()
    };
    domains.iter().any(|pattern| {
        if pattern == "*" {
            return true;
        }
        if pattern.contains(':') {
            return full == *pattern;
        }
        if let Some(suffix) = pattern.strip_prefix("*.") {
            return name.len() > suffix.len() + 1
                && name.ends_with(suffix)
                && name.as_bytes()[name.len() - suffix.len() - 1] == b'.';
        }
        name == *pattern
    })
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

fn set_cookie_header(
    value: &str,
    max_age: u64,
    secure: bool,
    csrf_protection: bool,
) -> Result<axum::http::HeaderValue> {
    let same_site = if csrf_protection { "Strict" } else { "Lax" };
    let mut cookie =
        format!("{COOKIE_NAME}={value}; Path=/; HttpOnly; SameSite={same_site}; Max-Age={max_age}");
    if secure {
        cookie.push_str("; Secure");
    }
    axum::http::HeaderValue::from_str(&cookie).context("Cookie 响应头无效")
}

struct IpBanState {
    failures: u32,
    last_failure: Instant,
    banned_until: Option<Instant>,
}

pub(super) struct AuthRequest<'a> {
    pub key: &'a str,
    pub cookie: &'a str,
    pub peer_ip: IpAddr,
    pub secure: bool,
}

struct Login {
    system: SystemConfig,
    account: Account,
    default_password: bool,
}

pub(super) struct Auth {
    listen: Option<SocketAddr>,
    login: Mutex<Login>,
    policy: Mutex<SecurityPolicy>,
    bans: Mutex<HashMap<IpAddr, IpBanState>>,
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
        ensure!(
            (1..=1000).contains(&system.web.max_auth_failures),
            "system.yaml 中 web.max_auth_failures 应在 1 到 1000 之间"
        );
        ensure!(
            (1..=86_400).contains(&system.web.ban_duration_secs),
            "system.yaml 中 web.ban_duration_secs 应在 1 到 86400 之间"
        );
        system.web.server_domains = normalize_domains(&system.web.server_domains)?;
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
        let policy = SecurityPolicy::from_web(&system.web);
        let listen = system.web.listen;
        Ok(Self {
            listen,
            login: Mutex::new(Login {
                system,
                account,
                default_password,
            }),
            policy: Mutex::new(policy),
            bans: Mutex::default(),
            cookie: Mutex::new(verifier),
            sessions: Mutex::default(),
        })
    }

    pub fn listen(&self) -> Option<SocketAddr> {
        self.listen
    }

    pub fn policy(&self) -> SecurityPolicy {
        self.policy
            .lock()
            .map(|p| p.clone())
            .unwrap_or_else(|_| SecurityPolicy::from_web(&WebSystemConfig::default()))
    }

    pub fn update_system(&self, home: &Path, body: Value) -> Result<Value> {
        let mut login = self
            .login
            .lock()
            .map_err(|_| anyhow::anyhow!("系统配置状态异常"))?;
        let mut next = login.system.clone();
        if let Some(lang) = body.get("language") {
            let s = lang.as_str().context("语言格式无效")?;
            next.web.language = Locale::parse(s)?;
        }
        if let Some(v) = body.get("maxAuthFailures") {
            let n = v.as_u64().context("最大连续失败次数需为正整数")?;
            ensure!(
                (1..=1000).contains(&n),
                "最大连续失败次数应在 1 到 1000 之间"
            );
            next.web.max_auth_failures = n as u32;
        }
        if let Some(v) = body.get("banDurationSecs") {
            let n = v.as_u64().context("禁止访问时长需为正整数")?;
            ensure!(
                (1..=86_400).contains(&n),
                "禁止访问时长应在 1 到 86400 秒之间"
            );
            next.web.ban_duration_secs = n;
        }
        if let Some(v) = body.get("clickjackingProtection") {
            next.web.clickjacking_protection = v.as_bool().context("点击劫持保护需为布尔值")?;
        }
        if let Some(v) = body.get("csrfProtection") {
            next.web.csrf_protection = v.as_bool().context("CSRF 保护需为布尔值")?;
        }
        if let Some(v) = body.get("hostHeaderValidation") {
            next.web.host_header_validation = v.as_bool().context("Host 头验证需为布尔值")?;
        }
        if let Some(v) = body.get("serverDomains") {
            let arr = v.as_array().context("服务器域名列表需为数组")?;
            let list: Vec<String> = arr
                .iter()
                .map(|x| x.as_str().map(String::from).context("服务器域名需为字符串"))
                .collect::<Result<_>>()?;
            next.web.server_domains = normalize_domains(&list)?;
        }
        save_system_config(home, &next)?;
        let updated = SecurityPolicy::from_web(&next.web);
        login.system = next;
        *self
            .policy
            .lock()
            .map_err(|_| anyhow::anyhow!("系统配置状态异常"))? = updated.clone();
        Ok(updated.to_json())
    }

    pub fn is_banned(&self, ip: IpAddr) -> Option<u64> {
        let now = Instant::now();
        let Ok(mut bans) = self.bans.lock() else {
            return None;
        };
        let state = bans.get(&ip)?;
        if let Some(until) = state.banned_until {
            if until > now {
                return Some(until.saturating_duration_since(now).as_secs().max(1));
            }
            bans.remove(&ip);
        }
        None
    }

    fn record_failure(&self, ip: IpAddr, max_failures: u32, ban_secs: u64) {
        let now = Instant::now();
        let ban_window = Duration::from_secs(ban_secs.max(60));
        let Ok(mut bans) = self.bans.lock() else {
            return;
        };
        if bans.len() >= MAX_TRACKED_IPS {
            bans.retain(|_, st| {
                st.banned_until.is_some_and(|u| u > now)
                    || now.saturating_duration_since(st.last_failure) < ban_window
            });
            if bans.len() >= MAX_TRACKED_IPS
                && let Some(oldest) = bans
                    .iter()
                    .min_by_key(|(_, st)| st.last_failure)
                    .map(|(k, _)| *k)
            {
                bans.remove(&oldest);
            }
        }
        let entry = bans.entry(ip).or_insert(IpBanState {
            failures: 0,
            last_failure: now,
            banned_until: None,
        });
        if entry.banned_until.is_some_and(|u| u <= now)
            || now.saturating_duration_since(entry.last_failure) >= ban_window
        {
            entry.failures = 0;
            entry.banned_until = None;
        }
        entry.failures = entry.failures.saturating_add(1);
        entry.last_failure = now;
        if entry.failures >= max_failures {
            entry.banned_until = Some(now + Duration::from_secs(ban_secs));
        }
    }

    fn clear_failures(&self, ip: IpAddr) {
        if let Ok(mut bans) = self.bans.lock() {
            bans.remove(&ip);
        }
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
        let language = self.policy().language.as_str();
        if !self.authorized(key, cookie_header, false) {
            return Json(json!({"authenticated": false, "language": language})).into_response();
        }
        let Ok(verifier) = self.cookie.lock() else {
            return Json(json!({"authenticated": false, "language": language})).into_response();
        };
        Json(json!({
            "authenticated": true,
            "username": verifier.username,
            "defaultPassword": verifier.default_password,
            "language": language,
        }))
        .into_response()
    }

    pub fn logout_response(&self, secure: bool) -> Response {
        let csrf = self.policy().csrf_protection;
        let mut response = Json(json!({"ok": true})).into_response();
        if let Ok(header) = set_cookie_header("", 0, secure, csrf) {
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
        req: AuthRequest<'_>,
    ) -> Result<Response> {
        let policy = self.policy();
        if !change && let Some(secs) = self.is_banned(req.peer_ip) {
            return Ok(error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!("连续登录失败过多，该 IP 已被禁止访问，请 {secs} 秒后重试"),
            ));
        }
        let mut login = self
            .login
            .lock()
            .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
        if change && !self.authorized(req.key, req.cookie, false) {
            return Ok(error(StatusCode::UNAUTHORIZED, "请重新登录"));
        }
        if let Some(secs) = self.is_banned(req.peer_ip) {
            return Ok(error(
                StatusCode::TOO_MANY_REQUESTS,
                &format!("连续登录失败过多，该 IP 已被禁止访问，请 {secs} 秒后重试"),
            ));
        }
        let username = body["username"].as_str().unwrap_or("").trim();
        let password = body["password"].as_str().unwrap_or("");
        if password.len() > 512
            || !login.account.verify(password)
            || (!change && username != login.account.username)
        {
            self.record_failure(
                req.peer_ip,
                policy.max_auth_failures,
                policy.ban_duration_secs,
            );
            return Ok(if change {
                error(StatusCode::BAD_REQUEST, "当前密码错误")
            } else {
                error(StatusCode::UNAUTHORIZED, "用户名或密码错误")
            });
        }
        self.clear_failures(req.peer_ip);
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
                set_cookie_header("", 0, req.secure, policy.csrf_protection)?,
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
            "language": policy.language.as_str(),
        }))
        .into_response();
        response.headers_mut().insert(
            axum::http::header::SET_COOKIE,
            set_cookie_header(&cookie_val, ttl_secs, req.secure, policy.csrf_protection)?,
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

        let second = Auth::load(dir.path())?;
        assert!(second.authorized("", &header, false));

        let expired = second
            .cookie
            .lock()
            .map_err(|_| anyhow::anyhow!("lock"))?
            .sign(1);
        assert!(!second.authorized("", &format!("{COOKIE_NAME}={expired}"), false));
        assert!(!second.authorized("", &format!("{COOKIE_NAME}={cookie_val}00"), false));

        let ip: IpAddr = "127.0.0.1".parse()?;
        let _ = second.submit(
            dir.path(),
            json!({
                "username": "manager",
                "password": DEFAULT_PASSWORD,
                "newPassword": "new-strong-password",
            }),
            true,
            AuthRequest {
                key: "",
                cookie: &header,
                peer_ip: ip,
                secure: false,
            },
        )?;
        assert!(!second.authorized("", &header, false));
        Ok(())
    }

    #[test]
    fn per_ip_ban_isolates_addresses_and_matches_server_domains() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let auth = Auth::load(dir.path())?;
        let ip_a: IpAddr = "192.168.1.10".parse()?;
        let ip_b: IpAddr = "192.168.1.11".parse()?;
        auth.update_system(
            dir.path(),
            json!({
                "maxAuthFailures": 2,
                "banDurationSecs": 120,
                "serverDomains": ["ympt.example.org", "*.nas.local", "custom.lan:8443"],
            }),
        )?;
        for _ in 0..2 {
            let _ = auth.submit(
                dir.path(),
                json!({"username": "admin", "password": "wrong"}),
                false,
                AuthRequest {
                    key: "",
                    cookie: "",
                    peer_ip: ip_a,
                    secure: false,
                },
            )?;
        }
        assert!(auth.is_banned(ip_a).is_some());
        assert!(auth.is_banned(ip_b).is_none());

        let policy = auth.policy();
        assert!(host_matches_domains(
            "ympt.example.org",
            &policy.server_domains
        ));
        assert!(host_matches_domains(
            "ympt.example.org:28732",
            &policy.server_domains
        ));
        assert!(host_matches_domains(
            "home.nas.local:28732",
            &policy.server_domains
        ));
        assert!(!host_matches_domains("nas.local", &policy.server_domains));
        assert!(host_matches_domains(
            "custom.lan:8443",
            &policy.server_domains
        ));
        assert!(!host_matches_domains(
            "custom.lan:9999",
            &policy.server_domains
        ));
        Ok(())
    }
}
