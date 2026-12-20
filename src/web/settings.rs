use super::*;
use sha2::{Digest, Sha256};

pub(super) const EMPTY: &str = "daemon:\n  tasks:\n    seed: {enabled: false, run_on_start: false}\n    repair: {enabled: false, run_on_start: false}\nclients: []\n";
const MAX: u64 = 1024 * 1024;
pub(super) fn read(path: &Path) -> Result<String> {
    match path.symlink_metadata() {
        Ok(m) => ensure!(
            m.is_file() && m.len() <= MAX,
            "配置需要是小于 1 MiB 的普通文件"
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(EMPTY.into()),
        Err(e) => return Err(e.into()),
    }
    let mut src = String::new();
    File::open(path)?.take(MAX + 1).read_to_string(&mut src)?;
    ensure!(src.len() <= MAX as usize, "配置超过 1 MiB");
    Ok(src)
}
pub(crate) fn revision(src: &str) -> String {
    hex::encode(Sha256::digest(src.as_bytes()))
}

pub(super) fn safe_error(e: &anyhow::Error) -> String {
    if let Some(c) = e.downcast_ref::<ConfigError>() {
        return format!("{} {} 请检查类型、取值和必填项", c.path, c.position);
    }
    if e.is::<http::WrongAccount>() {
        return "YemaPT 用户 ID 与配置不符".into();
    }
    if e.is::<std::io::Error>() {
        return "文件访问失败，请检查权限和路径".into();
    }
    if e.is::<std::fs::TryLockError>() {
        return "另一个任务正在执行，请稍后重试".into();
    }
    if e.is::<rusqlite::Error>() {
        return "缓存数据库不可用，请检查权限和占用情况".into();
    }
    let msg = e.to_string();
    if msg.contains("://")
        || msg.contains(['?', '&', '\r'])
        || msg.contains('\n')
        || msg.len() > 350
        || !msg.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
    {
        return "操作失败，请检查配置及服务端诊断".into();
    }
    msg
}
fn parse(src: &str) -> Result<Value> {
    let v = if src.trim().is_empty() {
        json!({})
    } else {
        serde_saphyr::from_str(src)
            .map_err(|_| anyhow::anyhow!("YAML 无法解析，请先在本机修复文件"))?
    };
    ensure!(v.is_object(), "配置顶层需要对象");
    Ok(v)
}
fn sensitive(k: &str) -> bool {
    matches!(
        k,
        "auth_key"
            | "password"
            | "headers"
            | "proxy"
            | "mirror"
            | "token"
            | "chat_id"
            | "webhook"
            | "notify_proxy"
            | "private_key_path"
            | "auth_key_file"
    )
}
fn mask_prefix(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= 4 {
        return "*".repeat(chars.len().max(4));
    }
    let shown: String = chars[..4].iter().collect();
    let hidden = "*".repeat((chars.len() - 4).clamp(4, 16));
    format!("{shown}{hidden}")
}
fn redact(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if sensitive(k) {
                    if !x.is_null() && x != "" && x != &json!({}) {
                        if k == "auth_key"
                            && let Some(s) = x.as_str()
                            && !s.contains("${")
                        {
                            *x = json!({"$keep": true, "$mask": mask_prefix(s)});
                        } else if matches!(k.as_str(), "proxy" | "notify_proxy")
                            && let Some(s) = x.as_str()
                            && config::is_proxy_keyword(s)
                        {
                            *x = json!({"$keep": true, "$mask": s.trim().to_ascii_lowercase()});
                        } else {
                            *x = json!({"$keep": true});
                        }
                    }
                } else {
                    redact(x)
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(redact),
        _ => (),
    }
}
// Never match retained credentials by array index after a deletion or reorder.
fn restore(v: &mut Value, old: &Value) -> Result<()> {
    if *v == *old {
        return Ok(());
    }
    match v {
        Value::Object(m) => {
            for (key, x) in m {
                ensure!(!key.contains("${"), "请在本机编辑环境变量引用");
                if sensitive(key) && x.get("$keep") == Some(&json!(true)) {
                    *x = old.get(key).context("凭据无法匹配，请重新输入")?.clone()
                } else if key == "clients" && x.is_array() {
                    for client in x.as_array_mut().context("需要下载器列表")? {
                        let prior = old[key]
                            .as_array()
                            .and_then(|a| a.iter().find(|c| c["id"] == client["id"]))
                            .unwrap_or(&Value::Null);
                        restore(client, prior)?
                    }
                } else {
                    if matches!(
                        key.as_str(),
                        "pid_file"
                            | "file_dir"
                            | "path"
                            | "auth_key_file"
                            | "public_key"
                            | "repo"
                            | "known_hosts"
                            | "ca_file"
                            | "private_key_path"
                    ) {
                        ensure!(*x == old[key], "主机文件和信任设置请在本机编辑")
                    }
                    restore(x, &old[key])?
                }
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter_mut().enumerate() {
                restore(x, &old[i])?
            }
        }
        Value::String(s) => ensure!(!s.contains("${"), "新增环境变量引用请在本机编辑"),
        _ => (),
    }
    Ok(())
}
// Reusing a saved secret against a new peer can disclose it without ever
// showing it in the editor. This applies equally to online diagnostics.
fn check_destinations(old: &Config, new: &Config) -> Result<()> {
    let retained = |before: &str, after: &str| !before.is_empty() && before == after;
    ensure!(
        old.yemapt.host == new.yemapt.host || !retained(&old.yemapt.auth_key, &new.yemapt.auth_key),
        "变更站点地址时需要更换 API 密钥"
    );
    for c in &new.clients {
        if let Some(prev) = old.clients.iter().find(|x| x.id == c.id) {
            ensure!(
                c.url == prev.url
                    || (!retained(&prev.password, &c.password)
                        && (c.headers.is_empty() || c.headers != prev.headers)),
                "变更下载器地址时请清除或更换原密码和请求头"
            );
            let a = &prev.torrent_source;
            let b = &c.torrent_source;
            ensure!(
                (a.host == b.host && a.url == b.url && a.port == b.port && a.mode == b.mode)
                    || !retained(&a.password, &b.password),
                "变更种子来源时请清除或更换原密码"
            );
        }
    }
    Ok(())
}
fn backup(app: &App) -> PathBuf {
    let mut name = app.path.as_os_str().to_owned();
    name.push(".web.bak");
    name.into()
}
pub(super) fn atomic(path: &Path, data: &str) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    temp.write_all(data.as_bytes())?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

// Preserve unchanged top-level YAML blocks verbatim. Verify the result by parsing
// again, falling back to canonical YAML for flow documents and anchors.
fn render(src: &str, old: &Value, new: &Value) -> Result<String> {
    let mut output = String::new();
    let mut written = std::collections::HashSet::new();
    let mut copy = true;
    for line in src.split_inclusive('\n') {
        if let Some((key, _)) = line.split_once(':')
            && old.get(key).is_some()
        {
            written.insert(key);
            copy = new.get(key) == old.get(key);
            if !copy && let Some(value) = new.get(key) {
                output += &serde_saphyr::to_string(&json!({key:value}))?;
                output.push('\n')
            }
        }
        if copy {
            output += line
        }
    }
    for (key, value) in new.as_object().context("需要配置对象")? {
        if !written.contains(key.as_str()) && old.get(key).is_none() {
            output.push('\n');
            output += &serde_saphyr::to_string(&json!({key:value}))?;
        }
    }
    if parse(&output).ok().as_ref() != Some(new) {
        output = serde_saphyr::to_string(new)?
    }
    ensure!(
        parse(&output)? == *new,
        "配置序列化后发生变化，请在本机编辑"
    );
    ensure!(output.len() <= MAX as usize, "配置超过 1 MiB");
    Ok(output)
}
pub(super) fn view(app: &App) -> Result<Value> {
    let src = read(&app.path)?;
    let parsed = parse(&src);
    let broken = parsed.is_err();
    let mut raw = parsed.unwrap_or_else(|_| json!({}));
    redact(&mut raw);
    let defaults: Value = serde_saphyr::from_str(include_str!("../defaults.yaml"))?;
    let overrides = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| k.starts_with("YMPT__"))
        .collect::<Vec<_>>();
    let warning = Config::parse(&src).err().map(|e| safe_error(&e));
    Ok(
        json!({"revision":revision(&src),"raw":raw,"defaults":defaults,"backup":backup(app).is_file(),"overrides":overrides,"broken":broken,"warning":warning,"new":!app.path.exists()||src==EMPTY||src==init::TEMPLATE}),
    )
}
pub(super) fn change(app: &App, route: &str, mut body: Value) -> Result<Value> {
    let current = read(&app.path)?;
    ensure!(
        body["revision"] == revision(&current),
        "文件已改变，请重新加载"
    );
    let restoring = route == "POST config/restore";
    let candidate = if restoring {
        let path = backup(app);
        ensure!(path.is_file(), "没有可用备份");
        read(&path)?
    } else {
        let old = parse(&current)?;
        let mut raw = body["raw"].take();
        restore(&mut raw, &old)?;
        render(&current, &old, &raw)?
    };
    let cfg = Config::parse(&candidate)?;
    if !restoring && let Ok(old) = Config::parse(&current) {
        check_destinations(&old, &cfg)?
    }
    match route {
        "POST config/validate" => {
            return Ok(json!({
                "ok": true,
                "scheduled": cfg.daemon.tasks.seed.enabled || cfg.daemon.tasks.repair.enabled,
                "scheduledSeed": cfg.daemon.tasks.seed.enabled,
                "scheduledRepair": cfg.daemon.tasks.repair.enabled,
                "takeover": cfg.clients.iter().any(|c| c.seed.policy.enable_takeover)
            }));
        }
        "POST account" => {
            ensure!(!cfg.yemapt.auth_key.is_empty(), "请填写 API Auth Key");
            let (user_id, username) = http::Api::new(&cfg.yemapt, cfg.network.proxy_mode)?
                .profile()
                .context("账号验证失败，请核对密钥与站点")?;
            return Ok(json!({"user_id": user_id, "username": username}));
        }
        "POST config/check" => {
            let ids: Vec<String> = body["client"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(String::from)
                .into_iter()
                .collect();
            if body["clientsOnly"] == true {
                cfg.require_clients(&ids)?;
                let report = Sessions::open(&cfg, &ids, true)?
                    .check_clients()
                    .context("下载器检查失败，请核对地址、凭据和种子路径映射")?;
                return Ok(report);
            }
            cfg.require(&ids)?;
            let report = Sessions::open(&cfg, &ids, true)?
                .check()
                .context("检查失败，请核对账号、下载器和种子路径映射")?;
            check_storage(&app.home, &cfg)?;
            return Ok(report);
        }
        "POST notify" => {
            ensure!(cfg.daemon.webhook.is_some(), "请配置通知地址");
            daemon::send(
                &cfg,
                &json!({"test":true,"scanned":0,"added":0,"taken_over":0,"failed":0}),
                true,
            )
            .context("测试发送失败，请核对通知设置")?;
            return Ok(json!({"ok":true}));
        }
        _ => (),
    }
    ensure!(body["confirm"] == true, "请确认保存");
    let _guard = lock(&app.home.join("web-config.lock"))?;
    if restoring {
        ensure!(read(&backup(app))? == candidate, "备份已改变，请重新加载")
    }
    let _write = lock(&app.home.join("seed.lock"))?;
    ensure!(read(&app.path)? == current, "文件已改变，请重新加载");
    if candidate != current || !app.path.exists() {
        if app.path.exists() {
            atomic(&backup(app), &current)?
        }
        atomic(&app.path, &candidate)?;
    }
    if app.daemon {
        monitor::trigger_reload();
    } else {
        set_logger(app.log_options, &app.home, &app.path, Some(&cfg))
            .context("已保存配置，但日志设置未生效，请检查主机权限")?;
    }
    view(app)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retains_references_by_id() -> Result<()> {
        let src = "# header\nyemapt:\n  auth_key: '${DEMO}' # private\nclients:\n  - {id: one, password: a}\n  - {id: two, password: b}\n";
        let old = parse(src)?;
        let mut new = old.clone();
        redact(&mut new);
        assert!(!new.to_string().contains("DEMO"));
        new["clients"].as_array_mut().context("clients")?.remove(0);
        restore(&mut new, &old)?;
        assert_eq!(new["clients"][0]["password"], "b");
        let text = render(src, &old, &new)?;
        assert!(text.contains("'${DEMO}' # private"));
        Ok(())
    }
}
