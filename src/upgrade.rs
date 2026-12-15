use crate::{cli::UpgradeArgs, config::Upgrade, http, log};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::IsTerminal, path::Path, process::Command, time::Duration};
fn version(s: &str) -> Result<Version> {
    Ok(Version::parse(s.trim_start_matches('v'))?)
}
pub fn run(cfg: &Upgrade, a: &UpgradeArgs, pid: &Path) -> Result<Value> {
    let repo = &cfg.repo;
    ensure!(
        repo.split('/').count() == 2
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_/.".contains(c)),
        "upgrade.repo 应为 owner/repo"
    );
    let client = http::builder(Duration::from_secs(90))
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?;
    let base = format!("https://api.github.com/repos/{repo}/releases");
    let rel = if let Some(tag) = &a.version {
        version(tag)?;
        http::send(client.get(format!("{base}/tags/{tag}")))?.json()?
    } else if cfg.allow_prerelease {
        let releases = http::send(client.get(&base))?.json()?;
        releases
            .as_array()
            .and_then(|a| {
                a.iter()
                    .filter(|r| r["draft"] != true)
                    .filter_map(|r| Some((version(r["tag_name"].as_str()?).ok()?, r)))
                    .max_by(|a, b| a.0.cmp(&b.0))
            })
            .context("没有可用版本")?
            .1
            .clone()
    } else {
        http::send(client.get(format!("{base}/latest")))?.json()?
    };
    let tag = rel["tag_name"].as_str().context("缺少 tag_name")?;
    let latest = version(tag)?;
    let current = version(env!("CARGO_PKG_VERSION"))?;
    let mut result = json!({"current":current.to_string(),"target":tag,"notes":rel["body"],"updated":false,"available":latest>current});
    if a.check || (!a.force && latest <= current && a.version.is_none()) {
        return Ok(result);
    }
    if Path::new("/.dockerenv").exists() && !a.force {
        result["message"] = json!("请拉取新容器镜像");
        return Ok(result);
    }
    if !a.yes {
        ensure!(std::io::stdin().is_terminal(), "非交互升级需要 -y");
        if !dialoguer::Confirm::new()
            .with_prompt(format!("安装 {tag}？"))
            .default(false)
            .interact()?
        {
            return Ok(result);
        }
    }
    let prefix = a
        .mirror
        .as_ref()
        .or(cfg.mirror.as_ref())
        .map(|s| format!("{}/", s.trim_end_matches('/')))
        .unwrap_or_default();
    ensure!(
        prefix.is_empty() || prefix.starts_with("https://"),
        "镜像必须使用 HTTPS"
    );
    let origin = format!("https://github.com/{repo}/releases/download/{tag}");
    let name = format!("ympt-{}{}", env!("TARGET"), std::env::consts::EXE_SUFFIX);
    // Keep the checksum independent of the download mirror.
    let sums = http::send(client.get(format!("{origin}/SHA256SUMS")))?.text();
    let bytes = http::send(client.get(format!("{prefix}{origin}/{name}")))?.body;
    install_verified(&name, &sums, &bytes, &latest)?;
    result["updated"] = json!(true);
    if fs::File::open(pid).is_ok_and(|f| f.try_lock().is_err()) {
        log("warn", "升级完成，请重启 ympt daemon")
    }
    Ok(result)
}

fn install_verified(name: &str, sums: &str, bytes: &[u8], latest: &Version) -> Result<()> {
    let expected = sums
        .lines()
        .find_map(|line| {
            let mut words = line.split_whitespace();
            let sum = words.next()?;
            (words.next()?.trim_start_matches('*') == name).then_some(sum)
        })
        .context("SHA256SUMS 缺少当前架构")?;
    ensure!(
        hex::encode(Sha256::digest(bytes)).eq_ignore_ascii_case(expected),
        "SHA-256 校验失败，停止更新"
    );
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(name);
    fs::write(&path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
    }
    let output = Command::new(&path).arg("--version").output()?;
    ensure!(
        output.status.success()
            && String::from_utf8(output.stdout)?.trim() == format!("ympt {latest}"),
        "升级版本冒烟测试失败"
    );
    self_replace::self_replace(&path)?;
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    const CANDIDATE: &[u8] = b"#!/bin/sh\nprintf 'ympt 1.0.0\\n'\n";

    #[test]
    fn replace_disposable_copy() -> Result<()> {
        let exe = std::env::current_exe()?;
        if exe.file_name() == Some(std::ffi::OsStr::new("ympt-update-fixture"))
            && std::env::var_os("YMPT_TEST_COPY").as_deref() == Some(exe.as_os_str())
        {
            let hash = hex::encode(Sha256::digest(CANDIDATE));
            let sums = format!("{hash}  ympt-test");
            let version = version("v1.0.0")?;
            let before = fs::metadata(&exe)?.len();
            assert!(install_verified("wrong", &sums, CANDIDATE, &version).is_err());
            assert!(install_verified("ympt-test", &sums, b"invalid", &version).is_err());
            assert!(
                install_verified("ympt-test", &sums, CANDIDATE, &Version::new(2, 0, 0)).is_err()
            );
            assert_eq!(fs::metadata(exe)?.len(), before);
            return install_verified("ympt-test", &sums, CANDIDATE, &version);
        }
        let tmp = tempfile::tempdir()?;
        let copy = tmp.path().join("ympt-update-fixture");
        fs::copy(exe, &copy)?;
        let copy = copy.canonicalize()?;
        let child = Command::new(&copy)
            .env("YMPT_TEST_COPY", &copy)
            .args(["--exact", "upgrade::tests::replace_disposable_copy"])
            .output()?;
        ensure!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
        assert_eq!(fs::read(copy)?, CANDIDATE);
        Ok(())
    }
}
