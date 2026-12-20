use super::*;
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use std::{num::NonZeroU32, time::Instant};
use subtle::ConstantTimeEq;

const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
const DEFAULT_PASSWORD: &str = "adminadmin";

#[derive(serde::Serialize, serde::Deserialize)]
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

struct Login {
    account: Account,
    failures: Vec<Instant>,
    default_password: bool,
}

pub(super) struct Auth {
    login: Mutex<Login>,
    sessions: Mutex<Vec<(String, Instant)>>,
}

impl Auth {
    pub fn load(home: &Path) -> Result<Self> {
        let path = home.join("web-auth.json");
        let account = match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                ensure!(meta.is_file() && meta.len() <= 4096, "管理账号文件无效");
                serde_json::from_reader(File::open(path)?.take(4097)).context("管理账号文件损坏")?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let password = initial_password(home)?;
                Account::new("admin", &password)?
            }
            Err(e) => return Err(e.into()),
        };
        let default_password = account.verify(DEFAULT_PASSWORD);
        if default_password {
            eprintln!("警告：正在使用默认管理密码，请在可信网络中登录后立即前往系统设置修改");
        }
        Ok(Self {
            login: Mutex::new(Login {
                account,
                failures: vec![],
                default_password,
            }),
            sessions: Mutex::default(),
        })
    }

    pub fn authorized(&self, key: &str, logout: bool) -> bool {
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

    // Run password verification on a blocking worker. Session reads do not wait for PBKDF2.
    pub fn submit(&self, home: &Path, body: Value, change: bool, key: &str) -> Result<Response> {
        let mut login = self
            .login
            .lock()
            .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?;
        if change && !self.authorized(key, false) {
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
            settings::atomic(
                &home.join("web-auth.json"),
                &serde_json::to_string(&account)?,
            )?;
            login.account = account;
            login.default_password = password == DEFAULT_PASSWORD;
            self.sessions
                .lock()
                .map_err(|_| anyhow::anyhow!("管理账号状态异常"))?
                .clear();
            return Ok(Json(json!({"ok":true})).into_response());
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
        Ok(Json(json!({"username":login.account.username,"token":token,"defaultPassword":login.default_password})).into_response())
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
