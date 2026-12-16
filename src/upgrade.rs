use crate::{cli::UpgradeArgs, config::Upgrade, http, log};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::IsTerminal, path::Path, process::Command, time::Duration};
fn version(s: &str) -> Result<Version> {
    Ok(Version::parse(s.trim_start_matches('v'))?)
}
pub fn validate_channel(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 48
            && !name.starts_with('-')
            && !name.ends_with('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "upgrade.channel 应为 stable 或小写字母、数字和连字符组成的分支渠道"
    );
    Ok(())
}

fn release_notes(client: &reqwest::blocking::Client, base: &str, tag: &str) -> Option<Value> {
    let request = client
        .get(format!("{base}/tags/{tag}"))
        .timeout(Duration::from_secs(4));
    let metadata = http::send(request).ok()?.json().ok()?;
    if metadata["tag_name"] != tag {
        return None;
    }
    Some(json!(metadata["body"].as_str()?))
}

fn candidate(release: &Value, channel: Option<&str>) -> Option<Version> {
    if release["draft"] == true {
        return None;
    }
    let v = version(release["tag_name"].as_str()?).ok()?;
    if let Some(name) = channel
        && (release["prerelease"] != true || v.pre.as_str().split('.').next() != Some(name))
    {
        return None;
    }
    Some(v)
}

fn verify_manifest(key: &str, bytes: &[u8], signature: &str) -> Result<(String, String)> {
    let key = minisign_verify::PublicKey::from_base64(key)?;
    let sig = minisign_verify::Signature::decode(signature)?;
    key.verify(bytes, &sig, false)
        .context("发布清单签名校验失败")?;
    let sums = std::str::from_utf8(bytes)?;
    let tag = sums
        .lines()
        .next()
        .and_then(|s| s.strip_prefix("# ympt "))
        .context("发布清单没有版本")?;
    let v = version(tag)?;
    ensure!(
        tag == format!("v{v}") && v.pre.is_empty() && v.build.is_empty(),
        "签名仅接受正式版本"
    );
    Ok((tag.to_owned(), sums.to_owned()))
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
    let mut builder = http::builder(Duration::from_secs(90));
    if let Some(proxy) = &cfg.proxy {
        builder = builder
            .proxy(reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("检查 upgrade.proxy"))?)
    }
    let client = builder
        .https_only(true)
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()?;
    let base = format!("https://api.github.com/repos/{repo}/releases");
    let channel = a.channel.as_deref().or(cfg.channel.as_deref());
    if let Some(name) = channel {
        validate_channel(name)?;
    }
    let key = option_env!("YMPT_MINISIGN_PUBLIC_KEY")
        .filter(|k| !k.is_empty())
        .or(cfg.public_key.as_deref());
    let mut verified = None;
    let requested = a.version.as_deref().map(version).transpose()?;
    let preview = match &requested {
        Some(v) => !v.pre.is_empty(),
        None => channel.map_or(cfg.allow_prerelease, |c| c != "stable"),
    };
    let signed_manifest = |key: &str, path: &str| {
        let endpoint = format!("{prefix}https://github.com/{repo}/releases/{path}/SHA256SUMS");
        let bytes = http::send(client.get(&endpoint))?.body;
        let sig = http::send(client.get(format!("{endpoint}.minisig")))?.text();
        verify_manifest(key, &bytes, &sig)
    };
    let rel = if let Some(key) = key
        && !preview
    {
        let path = requested.as_ref().map_or_else(
            || "latest/download".to_owned(),
            |v| format!("download/v{v}"),
        );
        let (tag, sums) = signed_manifest(key, &path)?;
        verified = Some(sums);
        json!({"tag_name":tag})
    } else if let Some(v) = &requested {
        http::send(client.get(format!("{base}/tags/v{v}")))?.json()?
    } else if preview {
        let mut best: Option<(Version, Value)> = None;
        for page in 1..=10 {
            let releases =
                http::send(client.get(format!("{base}?per_page=100&page={page}")))?.json()?;
            let rows = releases.as_array().context("发布列表格式错误")?;
            for row in rows {
                if let Some(v) = candidate(row, channel)
                    && best.as_ref().is_none_or(|(prev, _)| v > *prev)
                {
                    best = Some((v, row.clone()));
                }
            }
            if rows.len() < 100 {
                break;
            }
        }
        best.context("最近 1000 个发布中没有对应渠道的版本")?.1
    } else {
        http::send(client.get(format!("{base}/latest")))?.json()?
    };
    let tag = rel["tag_name"].as_str().context("缺少 tag_name")?;
    let latest = version(tag)?;
    ensure!(tag == format!("v{latest}"), "非法版本标签");
    ensure!(
        requested.as_ref().is_none_or(|v| v == &latest),
        "发布标签与请求不符"
    );
    if let Some(key) = key
        && latest.pre.is_empty()
        && verified.is_none()
    {
        // Legacy allow_prerelease can resolve to a stable release.
        let (signed, sums) = signed_manifest(key, &format!("download/{tag}"))?;
        ensure!(signed == tag, "签名版本与请求不符");
        verified = Some(sums);
    }
    let current = version(env!("CARGO_PKG_VERSION"))?;
    let switching = a.channel.is_some()
        && !current.pre.is_empty()
        && a.channel.as_deref() != current.pre.as_str().split('.').next();
    let available = latest > current || switching;
    let mut result = json!({"current":current.to_string(),"target":tag,"notes":rel["body"],"updated":false,"available":available});
    // Only display optional metadata. Versions and checksums come from the signed manifest.
    if a.check && verified.is_some() {
        result["notes"] = release_notes(&client, &base, tag).unwrap_or(Value::Null);
    }
    if a.check || (!a.force && !available && a.version.is_none()) {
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
    ensure!(
        a.force || latest >= current || switching,
        "明确指定 --force 才可回退"
    );
    let origin = format!("https://github.com/{repo}/releases/download/{tag}");
    let name = match env!("TARGET") {
        "x86_64-unknown-linux-musl" | "x86_64-unknown-linux-gnu" => "ympt-linux-x64.tar.gz",
        "aarch64-unknown-linux-musl" | "aarch64-unknown-linux-gnu" => "ympt-linux-arm64.tar.gz",
        "x86_64-apple-darwin" => "ympt-macos-x64.tar.gz",
        "aarch64-apple-darwin" => "ympt-macos-arm64.tar.gz",
        "aarch64-pc-windows-msvc" => "ympt-windows-arm64-msvc.zip",
        "x86_64-pc-windows-msvc" => "ympt-windows-x64-msvc.zip",
        "x86_64-pc-windows-gnu" => "ympt-windows-x64-gnu.zip",
        _ => anyhow::bail!("当前平台没有对应的发布包"),
    };
    // Keep the checksum independent of the download mirror.
    let sums = match verified {
        Some(s) => s,
        None => http::send(client.get(format!("{origin}/SHA256SUMS")))?.text(),
    };
    let bytes = http::send(client.get(format!("{prefix}{origin}/{name}")))?.body;
    install_verified(name, &sums, &bytes, &latest)?;
    result["updated"] = json!(true);
    if fs::File::open(pid).is_ok_and(|f| f.try_lock().is_err()) {
        log("warn", "升级完成，请重启 ympt daemon")
    }
    Ok(result)
}

#[cfg(unix)]
fn executable(bytes: &[u8]) -> Result<Vec<u8>> {
    // Bound the entire tar stream, including metadata and skipped members.
    let tar = http::bounded(flate2::read::GzDecoder::new(bytes))?;
    let mut archive = tar::Archive::new(tar.as_slice());
    let mut binary = None;
    for entry in archive.entries()? {
        let entry = entry?;
        if entry.path_bytes().as_ref() == b"ympt" {
            ensure!(
                binary.is_none() && entry.header().entry_type().is_file(),
                "无效或重复的 ympt"
            );
            binary = Some(http::bounded(entry)?);
        }
    }
    binary.context("压缩包缺少 ympt")
}

#[cfg(windows)]
fn executable(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))?;
    let entry = archive.by_name("ympt.exe")?;
    ensure!(
        entry.is_file() && entry.size() <= http::MAX,
        "无效的 ympt.exe"
    );
    http::bounded(entry)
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
    let path = dir
        .path()
        .join(format!("ympt{}", std::env::consts::EXE_SUFFIX));
    fs::write(&path, executable(bytes)?)?;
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

#[cfg(all(test, windows))]
#[test]
fn read_windows_zip() -> Result<()> {
    use std::io::{Cursor, Write};
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for name in ["nested/ympt.exe", "ympt.exe"] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())?;
        zip.write_all(name.as_bytes())?;
    }
    assert_eq!(executable(&zip.finish()?.into_inner())?, b"ympt.exe");
    assert!(executable(b"broken").is_err());
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    const CANDIDATE: &[u8] = b"#!/bin/sh\nprintf 'ympt 1.0.0\\n'\n";

    fn package(names: &[&str]) -> Result<Vec<u8>> {
        let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        for name in names {
            let mut header = tar::Header::new_gnu();
            header.set_size(CANDIDATE.len() as u64);
            header.set_cksum();
            tar.append_data(&mut header, name, CANDIDATE)?;
        }
        Ok(tar.into_inner()?.finish()?)
    }

    #[test]
    fn only_extract_root_executable() -> Result<()> {
        assert!(executable(&package(&["sub/ympt"])?).is_err());
        assert!(executable(&package(&["ympt", "ympt"])?).is_err());
        assert!(executable(b"broken").is_err());
        assert_eq!(executable(&package(&["README.md", "ympt"])?)?, CANDIDATE);
        Ok(())
    }

    #[test]
    fn replace_disposable_copy() -> Result<()> {
        let exe = std::env::current_exe()?;
        if exe.file_name() == Some(std::ffi::OsStr::new("ympt-update-fixture"))
            && std::env::var_os("YMPT_TEST_COPY").as_deref() == Some(exe.as_os_str())
        {
            let archive = package(&["ympt"])?;
            let hash = hex::encode(Sha256::digest(&archive));
            let sums = format!("{hash}  ympt-test");
            let version = version("v1.0.0")?;
            let before = fs::metadata(&exe)?.len();
            assert!(install_verified("wrong", &sums, &archive, &version).is_err());
            assert!(install_verified("ympt-test", &sums, b"invalid", &version).is_err());
            assert!(
                install_verified("ympt-test", &sums, &archive, &Version::new(2, 0, 0)).is_err()
            );
            assert_eq!(fs::metadata(exe)?.len(), before);
            return install_verified("ympt-test", &sums, &archive, &version);
        }
        let tmp = tempfile::tempdir()?;
        let copy = tmp.path().join("ympt-update-fixture");
        fs::copy(exe, &copy)?;
        let copy = copy.canonicalize()?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&copy, fs::Permissions::from_mode(0o750))?;
        let child = Command::new(&copy)
            .env("YMPT_TEST_COPY", &copy)
            .args(["--exact", "upgrade::tests::replace_disposable_copy"])
            .output()?;
        ensure!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
        assert_eq!(fs::metadata(&copy)?.permissions().mode() & 0o777, 0o750);
        assert_eq!(fs::read(copy)?, CANDIDATE);
        Ok(())
    }
}

#[test]
fn release_channels() -> Result<()> {
    let row = json!({"tag_name":"v0.1.4-dev.10.gabcdef1","prerelease":true});
    assert!(candidate(&row, Some("feature")).is_none());
    assert!(
        candidate(
            &json!({"tag_name":"v0.1.4","prerelease":false}),
            Some("dev")
        )
        .is_none()
    );
    assert!(
        candidate(
            &json!({"tag_name":"v0.1.4-dev.12.gabc","draft":true,"prerelease":true}),
            Some("dev")
        )
        .is_none()
    );
    let v = candidate(&row, Some("dev")).context("dev")?;
    assert!(v > version("0.1.4-dev.9.gdeadbee")? && v < version("0.1.4")?);
    assert!(validate_channel("feature-rss").is_ok() && validate_channel("../dev").is_err());
    Ok(())
}

#[test]
fn signed_manifest() -> Result<()> {
    let key = include_str!("../tests/minisign.pub")
        .lines()
        .nth(1)
        .context("test public key")?;
    let sig = r#"untrusted comment: signature from minisign secret key
RUTC1FIyjHoXPcDoOWXUsb51slqxIdYoAWHUymd/4M9yI7qaqyO+y0uvnA6UfQHIOuaqwRkHwFNVzGwjZCeAlrPgc32JfXq21Qw=
trusted comment: ympt v1.0.0
UcU7ExFfg48dWzk2OJumcLYkf9EnVcop8Qly9sP9QXSXS4mPtcWuJfjnOPedxHjw2s9ovQJECOcPjJxNR0NRAw=="#;
    assert_eq!(verify_manifest(key, b"# ympt v1.0.0\n", sig)?.0, "v1.0.0");
    assert!(verify_manifest(key, b"# ympt v2.0.0\n", sig).is_err());
    Ok(())
}

#[test]
fn optional_notes_match_verified_tag() -> Result<()> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    let server = std::thread::spawn(move || -> Result<()> {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept()?;
            stream.set_read_timeout(Some(Duration::from_secs(3)))?;
            let mut buf = [0; 4096];
            let _ = stream.read(&mut buf)?;
            let body = r#"{"tag_name":"v1.0.0","body":"changes"}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            )?;
        }
        Ok(())
    });
    let client = http::builder(Duration::from_secs(3)).no_proxy().build()?;
    assert_eq!(
        release_notes(&client, &url, "v1.0.0"),
        Some(json!("changes"))
    );
    assert_eq!(release_notes(&client, &url, "v2.0.0"), None);
    server
        .join()
        .map_err(|_| anyhow::anyhow!("test server failed"))??;
    assert_eq!(release_notes(&client, &url, "v1.0.0"), None);
    Ok(())
}
