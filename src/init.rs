use crate::{cli::Init, config::*, db::Db, domain::valid_hash, engine::Sessions, http::Api};
use anyhow::{Context, Result, ensure};
use dialoguer::{Input, Password, Select};
use serde_json::{Value, json};
use std::{
    fs,
    io::{IsTerminal, Write},
    path::Path,
};

pub const TEMPLATE: &str = include_str!("../examples/config.yaml");
pub fn save(path: &Path, text: &str, allow_template: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        tmp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    if allow_template && fs::read_to_string(path).is_ok_and(|s| s == TEMPLATE) {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)
            .context("配置文件已存在或不可写，使用 -o 指定新文件")?;
    }
    Ok(())
}
fn migrate(dir: &Path) -> Result<String> {
    let old: Value = serde_json::from_slice(&fs::read(dir.join("setting.json"))?)?;
    let site = &old["yemapt"];
    let mut clients = vec![];
    for (id, kind, choices) in [
        ("qb", "qbittorrent", vec![&old["qb"], &old["clients"]["qb"]]),
        (
            "tr",
            "transmission",
            vec![
                &old["clients"]["transmission"],
                &old["clients"]["tr"],
                &old["transmission"],
                &old["tr"],
            ],
        ),
    ] {
        let Some(v) = choices.into_iter().find(|v| v["host"].is_string()) else {
            continue;
        };
        let mut c = json!({"id":id,"type":kind,"url":v["host"],"username":v["username"].as_str().unwrap_or_default(),"password":v["password"].as_str().unwrap_or_default()});
        if id == "tr" {
            let mut source = json!({"mode":"local","path_mappings":v["path_mappings"].as_array().cloned().unwrap_or_default()});
            let fs_id = v["filesystem"].as_str().unwrap_or("local");
            if fs_id != "local" {
                let f = old["filesystems"]
                    .as_array()
                    .and_then(|a| a.iter().find(|x| x["id"] == fs_id || x["name"] == fs_id))
                    .context("旧版 Transmission 引用的文件系统不存在")?;
                source["mode"] = f["type"].clone();
                for k in [
                    "host",
                    "port",
                    "username",
                    "password",
                    "root",
                    "private_key_path",
                ] {
                    if !f[k].is_null() {
                        source[k] = f[k].clone()
                    }
                }
                if f["type"] == "webdav" {
                    source["url"] = f["host"].clone()
                }
            }
            c["torrent_source"] = source;
        }
        clients.push(c)
    }
    let key = site["auth"]
        .as_str()
        .or_else(|| old["yemapt_auth"].as_str())
        .context("旧配置缺少 yemapt.auth")?;
    let host = site["host"].as_str().unwrap_or("https://www.yemapt.org");
    Ok(serde_saphyr::to_string(
        &json!({"yemapt":{"host":host,"auth_key":key},"clients":clients}),
    )?)
}
fn import(dir: &Path, db: &Db) -> Result<usize> {
    let tx = db.conn.unchecked_transaction()?;
    let mut hashes = std::collections::HashSet::new();
    for filename in ["infoPieces.cache", "qb_torrent.cache"] {
        let file = dir.join(filename);
        if !file.exists() {
            continue;
        }
        for line in fs::read_to_string(file)?.lines() {
            let Some((h, p)) = line.trim().split_once(':') else {
                continue;
            };
            let entry = serde_json::from_str::<Value>(p).unwrap_or_default();
            let p = entry["piecesHash"].as_str().unwrap_or(p);
            if valid_hash(h) && valid_hash(p) {
                db.put_local(&h.to_lowercase(), &p.to_lowercase(), 0, 0)?;
                hashes.insert(h.to_lowercase());
            }
        }
    }
    tx.commit()?;
    Ok(hashes.len())
}
fn ask(prompt: &str, default: &str) -> Result<String> {
    Ok(Input::new()
        .with_prompt(prompt)
        .default(default.to_owned())
        .allow_empty(true)
        .interact_text()?)
}
fn wizard(path: &Path) -> Result<String> {
    ensure!(
        std::io::stdin().is_terminal(),
        "非交互环境请使用 config init --template"
    );
    let key = Password::new()
        .with_prompt("1/2 YemaPT API Auth Key")
        .interact()?;
    let mut raw = json!({"yemapt":{"auth_key":key},"seed":{"policy":{"enable_takeover":false}}});
    let c = Config::parse(&serde_saphyr::to_string(&raw)?)?;
    let uid = Api::new(&c.yemapt, c.network.proxy_mode)?.user()?;
    raw["yemapt"]["expected_user_id"] = json!(uid);
    loop {
        let types = ["qbittorrent", "transmission", "deluge", "rtorrent"];
        let i = Select::new()
            .with_prompt("2/2 下载器")
            .items(types)
            .default(0)
            .interact()?;
        let url = ask(
            "下载器 URL",
            [
                "http://127.0.0.1:8080",
                "http://127.0.0.1:9091",
                "http://127.0.0.1:8112",
                "http://127.0.0.1/RPC2",
            ][i],
        )?;
        let username = if i == 2 {
            String::new()
        } else {
            ask("用户名", if i == 0 { "admin" } else { "" })?
        };
        let password = Password::new()
            .with_prompt("密码")
            .allow_empty_password(true)
            .interact()?;
        let mut client = json!({"id":types[i],"type":types[i],"url":url,"username":username,"password":password});
        if i != 0 {
            let root = ask("本机可见的 .torrent 目录（留空自动试读原路径）", "")?;
            client["torrent_source"] = json!({"mode":"local","root":root});
        }
        raw["clients"] = json!([client]);
        let yaml = serde_saphyr::to_string(&raw)?;
        loop {
            let check =
                Config::parse(&yaml).and_then(|cfg| Sessions::open(&cfg, &[], true)?.check());
            match check {
                Ok(_) => return Ok(yaml),
                Err(e) => eprintln!("配置检查失败，{e}"),
            }
            match Select::new()
                .with_prompt("下一步")
                .items([
                    "重新配置下载器",
                    "重试连接",
                    "保存含凭据的未验证草稿并退出",
                    "退出",
                ])
                .default(0)
                .interact()?
            {
                0 => break,
                1 => continue,
                2 => {
                    let mut draft = path.as_os_str().to_owned();
                    draft.push(".draft");
                    let draft = Path::new(&draft);
                    save(draft, &yaml, false)?;
                    anyhow::bail!("配置未启用，草稿已保存至 {}", draft.display());
                }
                _ => anyhow::bail!("已取消初始化"),
            }
        }
    }
}
pub fn init(home: &Path, path: &Path, i: &Init) -> Result<Value> {
    let path = i.output.as_deref().unwrap_or(path);
    let legacy = i.from_legacy.as_deref().map(expand);
    let text = if let Some(dir) = &legacy {
        migrate(dir)?
    } else if i.template {
        if i.full {
            include_str!("../examples/full.yaml")
        } else {
            TEMPLATE
        }
        .to_owned()
    } else {
        wizard(path)?
    };
    let cfg = Config::parse(&text)?;
    save(path, &text, !i.template)?;
    let imported = if let Some(dir) = legacy {
        import(&dir, &Db::open(home, &cfg.cache)?)?
    } else {
        0
    };
    Ok(json!({"config":path,"imported":imported,"ok":true}))
}
