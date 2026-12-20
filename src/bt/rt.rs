use super::*;
use roxmltree::Node;
use std::{
    io::{Read, Write},
    net::{TcpStream, ToSocketAddrs},
    path::Path,
    time::Duration,
};
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn encode(v: &Value) -> String {
    let value = match v {
        Value::Array(a) => format!(
            "<array><data>{}</data></array>",
            a.iter().map(encode).collect::<String>()
        ),
        Value::Number(n) => format!("<int>{n}</int>"),
        Value::Object(m) if m.contains_key("base64") => {
            format!("<base64>{}</base64>", strval(v, "base64"))
        }
        Value::Object(m) => format!(
            "<struct>{}</struct>",
            m.iter()
                .map(|(k, v)| format!("<member><name>{k}</name>{}</member>", encode(v)))
                .collect::<String>()
        ),
        _ => format!("<string>{}</string>", escape(v.as_str().unwrap_or(""))),
    };
    format!("<value>{value}</value>")
}
fn decode(n: Node, depth: u8) -> Result<Value> {
    ensure!(depth < 32, "XML-RPC 嵌套过深");
    let Some(x) = n.first_element_child() else {
        return Ok(json!(n.text().unwrap_or_default()));
    };
    let text = x.text().unwrap_or_default();
    match x.tag_name().name() {
        "array" => Ok(Value::Array(
            x.first_element_child()
                .context("缺少 data")?
                .children()
                .filter(|c| c.is_element())
                .map(|c| decode(c, depth + 1))
                .collect::<Result<_>>()?,
        )),
        "i4" | "i8" | "int" | "boolean" => Ok(json!(text.trim().parse::<i64>()?)),
        // In system.multicall each absent download is a fault struct. Preserve
        // every other error so a failed lookup can never authorize an add.
        "struct"
            if x.descendants().any(|n| {
                n.is_text()
                    && n.text().is_some_and(|t| {
                        let t = t.to_lowercase();
                        t.contains("info-hash not found") || t.contains("could not find info-hash")
                    })
            }) =>
        {
            Ok(Value::Null)
        }
        "struct" => bail!("rTorrent 子调用失败，请检查 RPC 方法支持情况"),
        _ => Ok(json!(text)),
    }
}
fn scgi(mut s: impl Read + Write, xml: &str) -> Result<Vec<u8>> {
    let head = format!(
        "CONTENT_LENGTH\0{}\0SCGI\01\0REQUEST_METHOD\0POST\0REQUEST_URI\0/RPC2\0",
        xml.len()
    );
    write!(s, "{}:{head},{xml}", head.len())?;
    s.flush()?;
    let buf = http::bounded(s)?;
    let pos = buf
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("SCGI 响应无 Header")?;
    Ok(buf[pos + 4..].to_vec())
}
fn transport(url: &str, xml: &str, timeout: Duration) -> Result<Vec<u8>> {
    #[cfg(unix)]
    if let Some(path) = url.strip_prefix("unix://") {
        let socket = std::os::unix::net::UnixStream::connect(path)?;
        socket.set_read_timeout(Some(timeout))?;
        socket.set_write_timeout(Some(timeout))?;
        return scgi(socket, xml);
    }
    let addr = url
        .strip_prefix("scgi://")
        .context("平台不支持该 SCGI 地址")?
        .to_socket_addrs()?
        .next()
        .context("SCGI DNS")?;
    let s = TcpStream::connect_timeout(&addr, timeout)?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    scgi(s, xml)
}
fn cmd(s: &str) -> Result<String> {
    ensure!(
        !s.contains(['"', '\\', '\n', '\r', '$', ';', '\0']),
        "rTorrent 参数含不安全字符"
    );
    Ok(format!("\"{s}\""))
}
impl Bt<'_> {
    pub(super) fn xml(&self, method: &str, args: &[Value]) -> Result<Value> {
        let params = args
            .iter()
            .map(|v| format!("<param>{}</param>", encode(v)))
            .collect::<String>();
        let xml = format!(
            "<?xml version=\"1.0\"?><methodCall><methodName>{method}</methodName><params>{params}</params></methodCall>"
        );
        let bytes = if self.c.url.starts_with("http") {
            let mut req = self
                .http
                .post(&self.c.url)
                .header("Content-Type", "text/xml")
                .body(xml);
            if !self.c.username.is_empty() {
                req = req.basic_auth(&self.c.username, Some(&self.c.password))
            }
            send(req)?.body
        } else {
            transport(&self.c.url, &xml, self.c.timeout.duration())?
        };
        let doc = roxmltree::Document::parse(std::str::from_utf8(&bytes)?)?;
        ensure!(
            !doc.descendants().any(|x| x.has_tag_name("fault")),
            "rTorrent {method} 调用失败，检查 RPC 权限和方法版本"
        );
        decode(
            doc.descendants()
                .find(|x| x.has_tag_name("value"))
                .context("XML-RPC 缺少 value")?,
            0,
        )
    }
    pub(super) fn rt_list(&self, ids: &[String]) -> Result<Vec<Task>> {
        let fields = [
            "d.hash",
            "d.name",
            "d.directory",
            "d.is_multi_file",
            "d.size_bytes",
            "d.complete",
            "d.left_bytes",
            "d.hashing",
            "d.custom1",
            "d.tied_to_file",
            "d.timestamp.finished",
            "d.message",
            "d.loaded_file",
        ];
        let rows = if ids.is_empty() {
            let mut args = vec![json!(""), json!("main")];
            args.extend(fields.map(|x| json!(format!("{x}="))));
            array(&self.xml("d.multicall2", &args)?)?.clone()
        } else {
            let mut rows = vec![];
            for id in ids {
                let calls =
                    fields.map(|method| json!({"methodName":method,"params":[id.to_uppercase()]}));
                let v = self.xml("system.multicall", &[json!(calls)])?;
                let responses = array(&v)?;
                ensure!(responses.len() == fields.len(), "rTorrent 返回字段数量错误");
                if responses.iter().all(Value::is_null) {
                    continue;
                }
                ensure!(
                    responses.iter().all(Value::is_array),
                    "rTorrent 任务状态已变化"
                );
                rows.push(Value::Array(
                    responses.iter().map(|x| x[0].clone()).collect(),
                ))
            }
            rows
        };
        let mut tasks = vec![];
        for chunk in rows.chunks(100) {
            let mut calls = vec![];
            for row in chunk {
                let h = &row[0];
                calls.push(
                    json!({"methodName":"f.multicall","params":[h,"","f.path=","f.size_bytes="]}),
                );
                calls.push(
                    json!({"methodName":"t.multicall","params":[h,"","t.url=","t.is_enabled="]}),
                );
            }
            let response = self.xml("system.multicall", &[json!(calls)])?;
            for (i, row) in chunk.iter().enumerate() {
                let h = row[0].as_str().context("缺少 hash")?;
                let dir = Path::new(row[2].as_str().context("缺少 rTorrent 目录")?);
                let multi = row[3] == 1;
                let root = dir.file_name().and_then(|x| x.to_str()).unwrap_or_default();
                let base = if multi {
                    dir.parent().context("rTorrent 目录无上级")?
                } else {
                    dir
                };
                let files = array(&response[2 * i][0])?
                    .iter()
                    .map(|f| {
                        let path = f[0].as_str().context("缺少文件路径")?;
                        Ok((
                            if multi {
                                format!("{root}/{path}")
                            } else {
                                path.to_owned()
                            },
                            f[1].as_u64().context("缺少大小")?,
                        ))
                    })
                    .collect::<Result<_>>()?;
                let finished = row[10].as_u64().unwrap_or_default();
                tasks.push(Task {
                    hash: h.to_lowercase(),
                    name: row[1].as_str().unwrap_or_default().into(),
                    dir: base.to_string_lossy().into_owned(),
                    source: row[12]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .or_else(|| row[9].as_str())
                        .unwrap_or_default()
                        .into(),
                    size: row[4].as_u64().unwrap_or_default(),
                    progress_percent: row[4]
                        .as_u64()
                        .zip(row[6].as_u64())
                        .filter(|(size, left)| *size > 0 && left <= size)
                        .map(|(size, left)| (size - left) as f64 * 100.0 / size as f64),
                    missing: row[5] == 0
                        && row[6].as_u64().is_some_and(|n| n > 0)
                        && row[7] == 0
                        && row[11] == "",
                    complete: row[5] == 1 && row[6] == 0 && row[7] == 0 && row[11] == "",
                    state: row[11].as_str().unwrap_or_default().into(),
                    category: row[8].as_str().unwrap_or_default().into(),
                    tags: vec![],
                    files,
                    seconds: if finished > 0 {
                        (jiff::Timestamp::now().as_second() as u64).saturating_sub(finished)
                    } else {
                        0
                    },
                    trackers: array(&response[2 * i + 1][0])?
                        .iter()
                        .filter(|x| x[1] != 0)
                        .filter_map(|x| x[0].as_str().map(String::from))
                        .collect(),
                    tracker_id: None,
                })
            }
        }
        Ok(tasks)
    }
    pub(super) fn rt_apply(&self, a: &Plan) -> Result<()> {
        let p = &self.c.seed.policy;
        let h = json!(a.torrent.hash.to_uppercase());
        let mut attrs = vec![
            ("d.custom1.set", vec![a.category.clone()]),
            ("d.custom.set", vec!["tags".into(), a.tags.join(",")]),
        ];
        if let Some(x) = &p.throttle {
            attrs.push(("d.throttle_name.set", vec![x.clone()]))
        }
        if let Some(x) = &p.ratio_group {
            attrs.push(("d.custom.set", vec!["ratio_group".into(), x.clone()]))
        }
        if a.update {
            // rTorrent exposes insert + disable, but no URL setter.
            let before = self.xml(
                "t.multicall",
                &[
                    h.clone(),
                    json!(""),
                    json!("t.url="),
                    json!("t.is_enabled="),
                ],
            )?;
            let old = &a.task.trackers[0];
            ensure!(
                array(&before)?.iter().any(|x| x[0] == *old && x[1] == 1),
                "原 Tracker 已变化"
            );
            self.xml(
                "d.tracker.insert",
                &[h.clone(), json!(0), json!(a.torrent.announce)],
            )?;
            let after = self.xml(
                "t.multicall",
                &[
                    h.clone(),
                    json!(""),
                    json!("t.url="),
                    json!("t.is_enabled="),
                ],
            )?;
            ensure!(
                array(&after)?
                    .iter()
                    .any(|x| x[0] == a.torrent.announce && x[1] == 1),
                "新增 Tracker 未生效，原地址保持启用"
            );
            let idx = array(&after)?
                .iter()
                .position(|x| x[0] == *old)
                .context("原 Tracker 已变化")?;
            self.xml(
                "t.disable",
                &[json!(format!("{}:t{idx}", a.torrent.hash.to_uppercase()))],
            )?;
            self.xml("d.save_full_session", std::slice::from_ref(&h))?;
            self.xml("d.tracker_announce", std::slice::from_ref(&h))?;
            for (method, values) in attrs {
                let mut args = vec![h.clone()];
                args.extend(values.into_iter().map(Value::String));
                self.xml(method, &args)?;
            }
            return Ok(());
        }
        let base = Path::new(&a.task.dir);
        let bytes = if a.skip {
            a.torrent
                .resume(&mapped(&a.task.dir, &self.c.data_path_mappings))
                .unwrap_or_else(|_| {
                    log("warn", "无法核对 rTorrent 磁盘 mtime，回退到客户端校验");
                    a.torrent.bytes.clone()
                })
        } else {
            a.torrent.bytes.clone()
        };
        let mut dir = base.to_path_buf();
        if a.torrent.multi {
            dir.push(
                a.torrent
                    .files
                    .first()
                    .and_then(|x| x.0.split('/').next())
                    .context("目录名缺失")?,
            )
        }
        let mut args = vec![
            json!(""),
            json!({"base64":STANDARD.encode(bytes)}),
            json!(format!(
                "d.directory_base.set={}",
                cmd(&dir.to_string_lossy())?
            )),
        ];
        for (method, values) in attrs {
            let params = values
                .iter()
                .map(|v| cmd(v))
                .collect::<Result<Vec<_>>>()?
                .join(",");
            args.push(json!(format!("{method}={params}")))
        }
        self.xml(
            if a.paused {
                "load.raw"
            } else {
                "load.raw_start"
            },
            &args,
        )?;
        // load.raw is queued. Avoid reporting success before the client sees it.
        let mut loaded = None;
        for _ in 0..30 {
            if let Ok(value) = self.xml("d.complete", std::slice::from_ref(&h)) {
                loaded = Some(value);
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let complete = loaded.context("rTorrent 未确认添加")?;
        if a.recheck || (a.paused && complete != 1) {
            self.recheck(&a.torrent.hash)?;
        }
        Ok(())
    }
}
