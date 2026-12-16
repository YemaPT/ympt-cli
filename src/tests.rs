use super::*;
use crate::domain::{Torrent, owner, pieces};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::time::Duration;

#[test]
fn cli_definition_is_consistent() {
    use clap::CommandFactory;
    Cli::command().debug_assert();
}

#[test]
fn piece_string_has_byte_length_prefix() -> Result<()> {
    assert_eq!(
        pieces(&[0; 20])?,
        "630c90879005fe3be74878971fcacaa28da14ff4"
    );
    assert!(pieces(&[]).is_err());
    assert!(pieces(&[0; 19]).is_err());
    Ok(())
}

fn torrent(name: &str) -> Vec<u8> {
    format!(
        "d4:infod6:lengthi1e4:name{}:{}12:piece lengthi1e6:pieces20:abcdefghijklmnopqrstee",
        name.len(),
        name
    )
    .into_bytes()
}
#[test]
fn bencode_rejects_truncation_and_unsafe_names() -> Result<()> {
    let data = torrent("x");
    assert_eq!(Torrent::read(data.clone())?.files, [("x".into(), 1)]);
    for i in 0..data.len() {
        assert!(Torrent::read(data[..i].to_vec()).is_err())
    }
    for s in ["..", "a/b", "x\\y", "C:", "\0", ".", ""] {
        assert!(Torrent::read(torrent(s)).is_err())
    }
    assert!(Torrent::read(vec![b'l'; 200]).is_err());
    assert!(Torrent::read([data, vec![b'e']].concat()).is_err());
    Ok(())
}
#[test]
fn rtorrent_resume_preserves_info() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let t = Torrent::read(torrent("x"))?;
    assert!(t.resume(temp.path()).is_err());
    fs::write(temp.path().join("x"), b"x")?;
    let bytes = t.resume(temp.path())?;
    assert!(bytes.windows(17).any(|b| b == b"libtorrent_resume"));
    assert_eq!(Torrent::read(bytes)?.hash, t.hash);
    Ok(())
}
#[test]
fn tracker_requires_exact_domain_and_valid_payload() {
    let uid = STANDARD.encode("hmac\t123456\t1024\t123");
    let url = format!("https://tr.yemapt.org/announce?uid={uid}");
    assert_eq!(owner(&url, &[]), Some((1024, 123)));
    assert!(owner(&url.replace("yemapt.org", "yemapt.org.invalid"), &[]).is_none());
    assert!(owner(&format!("{url}&uid={uid}"), &[]).is_none());
    assert!(owner("https://yemapt.org/?uid=bad", &[]).is_none());
}
#[test]
fn config_inheritance_and_units() -> Result<()> {
    let c = Config::parse(
        r#"
seed:
  policy: {upload_limit: 1.5MiB/s, seeding_time_limit: 2h}
clients:
  - id: one
    type: transmission
    url: http://localhost:9091
    seed: {policy: {category: test}}
"#,
    )?;
    let p = &c.clients[0].seed.policy;
    assert_eq!(p.upload_limit.0, 1572864);
    assert_eq!(p.seeding_time_limit.0, 120);
    assert_eq!(p.category, "test");
    assert_eq!(c.yemapt.timeout.duration(), Duration::from_secs(20));
    assert_eq!(c.clients[0].torrent_source.mode, Mode::Local);
    Ok(())
}
#[test]
fn invalid_inputs_are_errors() {
    for bad in [
        "[]",
        "true",
        "clients: [null]",
        "yemapt: {timeout: '0'}",
        "cache: {backend: none}",
        "yemapt: {batch_size: 101}",
        "seed: {policy: {upload_limit: 100GB}}",
        "seed: {filter: {max_size: 1GiB/s}}",
        "yemapt: {auth_key: Bearer abc}",
    ] {
        assert!(Config::parse(bad).is_err(), "{bad}")
    }
}
#[test]
fn path_prefix_is_component_aware() {
    let maps = [
        Mapping {
            from: "/config".into(),
            to: "/wrong".into(),
        },
        Mapping {
            from: "/config/torrents".into(),
            to: "/data".into(),
        },
    ];
    assert_eq!(mapped("/config/torrents/a", &maps), Path::new("/data/a"));
    assert_eq!(mapped("/config2/a", &maps), Path::new("/config2/a"));
}
#[test]
fn prune_limits_and_history() -> Result<()> {
    let c = Config::parse("cache: {backend: memory, max_entries: 2}")?;
    let db = Db::open(Path::new("."), &c.cache)?;
    db.put_local("a", "b", 42, 1)?;
    db.put_pt("b", Some(2))?;
    db.put_pt("c", None)?;
    assert_eq!(db.pt("c")?, Some(None));
    db.conn
        .execute("UPDATE local_pieces_cache SET last_seen_at=1", [])?;
    db.clear("expired")?;
    assert_eq!(db.local("a")?, None);
    assert_eq!(db.pt("b")?, Some(Some(2)));
    db.put_trackers(
        "a",
        "h",
        &["https://yemapt.org/announce?uid=secret".into()],
        &[],
    )?;
    let stored = db
        .conn
        .query_row("SELECT trackers_json FROM client_tracker_cache", [], |r| {
            r.get::<_, String>(0)
        })?;
    assert!(!stored.contains("secret"));
    for _ in 0..510 {
        db.history(
            db::now(),
            "cli",
            &json!({"scanned":0,"failed":0,"added":0,"taken_over":0}),
        )?;
    }
    assert_eq!(db.stats()?["runs"], 500);
    assert_eq!(db.recent(1, false)?["history"][0]["run_id"], 510);
    assert_eq!(db.recent(20, true)?["history"], json!([]));
    db.history(
        1,
        "daemon",
        &json!({"scanned":1,"failed":1,"added":0,"taken_over":0}),
    )?;
    assert_eq!(db.recent(1, true)?["history"][0]["trigger"], "daemon");
    db.clear("all")?;
    assert_eq!(db.stats()?["runs"], 500);
    Ok(())
}
#[test]
fn miss_ttl_zero_disables_only_negative_cache() -> Result<()> {
    let c = Config::parse("cache: {backend: memory, pt_pieces: {miss_ttl: 0}}")?;
    let db = Db::open(Path::new("."), &c.cache)?;
    db.put_pt("abc", None)?;
    db.put_pt("def", Some(7))?;
    assert_eq!(db.pt("abc")?, None);
    assert_eq!(db.pt("def")?, Some(Some(7)));
    Ok(())
}

#[test]
fn v2_and_legacy_names() -> Result<()> {
    let v2 = b"d4:infod9:file treed1:xdee12:meta versioni2eee".to_vec();
    assert!(matches!(Torrent::read(v2),Err(e) if e.is::<domain::UnsupportedV2>()));
    let old=b"d4:infod6:lengthi1e4:name1:\xff10:name.utf-81:x12:piece lengthi1e6:pieces20:abcdefghijklmnopqrstee".to_vec();
    assert_eq!(Torrent::read(old)?.files[0].0, "x");
    assert!(Torrent::read(vec![b'l'; 66]).is_err());
    assert!(Torrent::read(b"d1:ai1e1:ai2ee".to_vec()).is_err());
    assert!(!links::compatible(
        &vec![("a".into(), 2)],
        &vec![("x".into(), 1), ("y".into(), 1)]
    ));
    Ok(())
}

#[test]
fn foreign_paths_do_not_depend_on_host() -> Result<()> {
    use crate::source::remote_path;
    let maps = [
        Mapping {
            from: "/data".into(),
            to: "a".into(),
        },
        Mapping {
            from: "/data/q/".into(),
            to: "b".into(),
        },
    ];
    assert_eq!(
        remote_path("/data/q/x.torrent", "/root", &maps)?,
        "/root/b/x.torrent"
    );
    assert_eq!(
        remote_path("/data2/q/x.torrent", "", &maps)?,
        "/data2/q/x.torrent"
    );
    assert_eq!(
        remote_path("/src/文件.torrent", "/box", &[])?,
        "/box/文件.torrent"
    );
    assert_eq!(
        remote_path(r"C:\src\a.torrent", "/box", &[])?,
        "/box/a.torrent"
    );
    assert!(remote_path("/src/../x.torrent", "/box", &[]).is_err());
    let unc = Mapping {
        from: r"\\nas\share".into(),
        to: "local".into(),
    };
    assert_eq!(
        mapped(r"\\nas\share\dir\file", &[unc]),
        Path::new("local/dir/file")
    );
    assert!(client_absolute("/downloads"));
    assert!(client_absolute(r"\\host\share"));
    assert!(!client_absolute("C:relative"));
    assert_eq!(client_join("/downloads/", "a/b"), "/downloads/a/b");
    assert_eq!(client_join(r"C:\downloads", "a/b"), r"C:\downloads\a\b");
    Ok(())
}
