use crate::{
    config::{Client, mapped},
    domain::{Files, Task, Torrent, safe_path},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

// Never use the fallback identity path when mappings were explicitly configured.
fn resolve(c: &Client, path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && !path.components().any(|p| matches!(p, Component::ParentDir)),
        "硬链接路径必须为绝对路径"
    );
    ensure!(
        c.data_path_mappings.is_empty()
            || c.data_path_mappings
                .iter()
                .any(|m| path.starts_with(&m.from)),
        "硬链接路径没有匹配映射"
    );
    let local = mapped(
        path.to_str().context("非 UTF-8 路径")?,
        &c.data_path_mappings,
    );
    ensure!(
        local.is_absolute()
            && !local
                .components()
                .any(|p| matches!(p, Component::ParentDir)),
        "硬链接本地映射无效"
    );
    for p in local.ancestors() {
        ensure!(
            !fs::symlink_metadata(p)?.is_symlink(),
            "硬链接路径包含符号链接"
        )
    }
    Ok(local)
}
/// A hash-shaped directory alone is never proof that it is safe to delete.
pub fn audit(config: &crate::config::Config) -> Result<serde_json::Value> {
    use std::collections::BTreeSet;
    let mut roots = BTreeSet::new();
    let mut active = BTreeSet::new();
    for c in config.clients.iter().filter(|c| c.enabled) {
        if let Some(dir) = &c.seed.policy.link_dir {
            roots.insert(resolve(c, Path::new(dir))?);
        }
    }
    ensure!(!roots.is_empty(), "没有启用 link_dir 的下载器");
    for c in config.clients.iter().filter(|c| c.enabled) {
        let tasks = crate::bt::Bt::connect(c, &config.yemapt.tracker_domains)
            .and_then(|bt| bt.list(&[]))
            .with_context(|| format!("无法完整读取 {}，终止盘点", c.id))?;
        active.extend(tasks.into_iter().map(|t| t.hash));
    }
    let mut candidates = BTreeSet::new();
    let mut scanned = 0;
    for root in roots {
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let hash = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if crate::domain::valid_hash(&hash) && entry.file_type()?.is_dir() {
                scanned += 1;
                if !active.contains(&hash) {
                    candidates.insert(entry.path());
                }
            }
        }
    }
    Ok(serde_json::json!({"scanned": scanned, "candidates": candidates}))
}

pub fn probe_dir(c: &Client, dir: &str) -> Result<tempfile::TempDir> {
    let root = resolve(c, Path::new(dir))?;
    Ok(tempfile::Builder::new()
        .prefix(".ympt-check-")
        .tempdir_in(root)?)
}
pub fn probe_source(c: &Client, probe: &Path, task: &Task, files: &Files) -> Result<()> {
    let (name, _) = files.first().context("没有可采样的文件")?;
    let source =
        resolve(c, &Path::new(&task.dir).join(name)).context("检查 link_dir 对应的源数据映射")?;
    ensure!(
        source.symlink_metadata()?.is_file(),
        "link_dir 采样源必须为普通文件"
    );
    let dest = probe.join("probe");
    fs::hard_link(&source, &dest)
        .context("link_dir 硬链接预检失败，检查源文件权限，确保两个路径在同一可写挂载点")?;
    fs::remove_file(dest).context("link_dir 清理测试链接失败")?;
    Ok(())
}
pub fn compatible(source: &Files, target: &Files) -> bool {
    source.len() == target.len()
        && source
            .iter()
            .zip(target)
            .all(|(a, b)| a.1 == b.1 && safe_path(&a.0) && safe_path(&b.0))
}
pub fn create(
    c: &Client,
    task: &Task,
    torrent: &Torrent,
    files: &Files,
    dir: &str,
) -> Result<String> {
    ensure!(
        compatible(&task.files, files),
        "仅支持文件边界完全一致的硬链接"
    );
    let root = resolve(c, Path::new(dir))?;
    let sources = task
        .files
        .iter()
        .map(|(name, size)| {
            let path = resolve(c, &Path::new(&task.dir).join(name))?;
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_file() && meta.len() == *size,
                "源文件大小或类型不符"
            );
            Ok(path)
        })
        .collect::<Result<Vec<_>>>()?;
    let dest = Path::new(dir).join(&torrent.hash);
    let local = root.join(&torrent.hash);
    ensure!(
        mapped(dest.to_str().context("无效路径")?, &c.data_path_mappings) == local,
        "链接目录映射冲突"
    );
    let staging = tempfile::Builder::new()
        .prefix(".ympt-")
        .tempdir_in(&root)?;
    let mut paths = Vec::new();
    for (source, (name, _)) in sources.iter().zip(files) {
        let path = staging.path().join(name);
        fs::create_dir_all(path.parent().context("无效目标路径")?)?;
        fs::hard_link(source, &path).context("无法创建硬链接，检查挂载、权限和文件系统")?;
        ensure!(path.symlink_metadata()?.is_file(), "源文件已变化");
        paths.push(path);
    }
    torrent.verify_files(&paths)?;
    // Reserve an exclusive directory. On ambiguous RPC errors keep the verified tree.
    fs::create_dir(&local).context("目标已存在或不可写，拒绝覆盖")?;
    let mut created = Vec::new();
    let result = (|| -> Result<()> {
        for (path, (name, _)) in paths.iter().zip(files) {
            let output = local.join(name);
            let parent = output.parent().context("目标缺少父目录")?;
            fs::create_dir_all(parent)?;
            for p in parent.ancestors().take_while(|p| *p != root) {
                ensure!(!p.symlink_metadata()?.is_symlink(), "目标包含符号链接");
            }
            fs::hard_link(path, &output)?;
            created.push(output);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for path in created {
            let _ = fs::remove_file(path);
        }
        for (name, _) in files {
            for dir in local
                .join(name)
                .ancestors()
                .skip(1)
                .take_while(|p| *p != root)
            {
                let _ = fs::remove_dir(dir);
            }
        }
        return Err(e);
    }
    Ok(dest.to_string_lossy().into_owned())
}
