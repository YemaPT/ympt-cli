"""Opt-in YemaPT test. Requires an authorized key and completed local data."""

import argparse
import base64
import hashlib
import json
import os
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

import libtorrent as lt
import qb_fixture
from integration import BIN, TestCLI

SITE = "https://www.yemapt.org"


def wait_for(check):
    end = time.monotonic() + 30
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.2)
    raise TimeoutError("Downloader did not confirm the requested state")


def fingerprint(folder):
    return {
        file.relative_to(folder): hashlib.sha256(file.read_bytes()).digest()
        for file in folder.rglob("*")
        if file.is_file()
    }


def prepare(args, home, n):
    raw = (args.input / f"{n}.torrent").read_bytes()
    decoded = lt.bdecode(raw)
    info = decoded[b"info"]
    if lt.bencode(decoded) != raw or info.get(b"private") != 1:
        raise ValueError("Expected a canonical private v1 torrent")
    original = hashlib.sha1(lt.bencode(info)).hexdigest()
    info[b"source"] = b"ympt-qa"
    source = hashlib.sha1(lt.bencode(info)).hexdigest()
    if source == original:
        raise ValueError("Source and target must differ")
    folder = home / "payload" / str(n)
    shutil.copytree(args.input / "payload" / str(n), folder)
    clone = lt.bencode(
        {
            b"info": info,
            b"announce": b"http://127.0.0.1:1/announce",
            b"comment": b"local test only",
        }
    )
    return source, original, folder, clone


def configure(args, home, client):
    cfg = {
        "yemapt": {
            "host": SITE,
            "auth_key_file": str(args.key.resolve()),
            "expected_user_id": args.uid,
        },
        "clients": [client],
        "seed": {
            "policy": {
                "enable_takeover": False,
                "add_paused": True,
                "layout_mismatch_policy": "skip",
            }
        },
    }
    (home / "config.yaml").write_text(json.dumps(cfg))
    env = {k: v for k, v in os.environ.items() if not k.startswith("YMPT")}

    def cli(*cmd):
        p = subprocess.run(
            [BIN, "--home", home, "--json", *cmd],
            check=False,
            env=env,
            capture_output=True,
            timeout=180,
        )
        if p.returncode:
            raise RuntimeError(f"{cmd[0]} failed with exit code {p.returncode}")
        return json.loads(p.stdout)

    return cli


def run(args, home, url, password, rpc):
    cli = configure(
        args,
        home,
        {
            "id": "qa",
            "type": "qbittorrent",
            "username": "localtest",
            "password": password,
            "url": url,
        },
    )

    def tasks():
        return {item["hash"]: item for item in json.loads(rpc("torrents/info"))}

    if tasks():
        raise RuntimeError("Expected an empty test profile")
    cli("config", "check")
    paused = "paused" if rpc("app/version").startswith(b"v4.") else "stopped"
    hashes = {}
    for n in args.ids:
        source, original, folder, clone = prepare(args, home, n)
        hashes[n] = (source, original)
        body = (
            b'--qa\r\nContent-Disposition: form-data; name="savepath"\r\n\r\n'
            + str(folder).encode()
            + f'\r\n--qa\r\nContent-Disposition: form-data; name="{paused}"\r\n\r\ntrue\r\n'.encode()
            + b'--qa\r\nContent-Disposition: form-data; name="torrents"; filename="source.torrent"\r\n\r\n'
            + clone
            + b"\r\n--qa--\r\n"
        )
        rpc("torrents/add", body, "multipart/form-data; boundary=qa")
        wait_for(
            lambda h=source: tasks().get(h, {}).get("state", "").startswith(paused)
        )
        rpc("torrents/recheck", {"hashes": source})
        wait_for(lambda h=source: tasks()[h]["state"] == paused + "UP")

    before = fingerprint(home / "payload")
    hook = ["--info-hash", ",".join(source for source, _ in hashes.values())]
    preview = cli("seed", "--dry-run", *hook)
    assert {
        item["torrent_id"] for item in preview["items"] if item["actionable"]
    } == set(hashes)
    assert len(tasks()) == len(hashes)
    added = cli("seed", "--mode", "cross-seed", "-y", *hook)
    assert added["summary"]["added"] == len(hashes)
    for n, (source, target) in hashes.items():
        wait_for(lambda h=target: tasks()[h]["state"] == paused + "UP")
        rpc("torrents/recheck", {"hashes": target})
        # The WebAPI queues rechecks. Require sustained completion instead
        # of sampling the pre-check state immediately after the POST.
        stable_since = time.monotonic()

        def verified(h=target):
            nonlocal stable_since
            if tasks()[h]["state"] != paused + "UP":
                stable_since = time.monotonic()
            return time.monotonic() - stable_since > 2

        wait_for(verified)
        current = tasks()
        assert source in current and current[target]["downloaded"] == 0
        assert (
            current[target]["progress"] == 1 and "cross-seed" in current[target]["tags"]
        )
        print("qBittorrent verified")
    assert before == fingerprint(home / "payload")
    for cmd in (["check"], ["--mode", "cross-seed", "-y"]):
        result = cli("seed", *cmd, *hook)
        assert result["summary"]["counts"] == {"seeding": len(hashes)}
        assert result["summary"]["added"] == 0
    print("Content unchanged and repeated hooks skipped")


def verify(args, home, client, folder, source, target, complete):
    if args.source:
        client["torrent_source"] = json.loads(args.source.read_text())
    cli = configure(args, home, client)
    before = fingerprint(folder)
    assert cli("config", "check")["clients"][0]["sampled"] == 1
    report = cli("seed", "--dry-run")
    assert (
        report["items"][0]["torrent_id"] == args.ids[0]
        and report["items"][0]["actionable"]
    )
    result = cli("seed", "--mode", "cross-seed", "-y")
    assert result["summary"]["added"] == 1
    wait_for(lambda: complete(target))
    assert complete(source)
    assert fingerprint(folder) == before
    for cmd in (
        ["check", "--no-cache"],
        ["--mode", "cross-seed", "--info-hash", source, "-y"],
    ):
        result = cli("seed", *cmd)
        assert (
            result["summary"]["counts"] == {"seeding": 1}
            and result["summary"]["added"] == 0
        )
    print(
        client["type"],
        "verified, both tasks complete, data unchanged, repeated hook skipped",
    )


def other_client(args, home):
    fixture = TestCLI()
    fixture.home = home
    source, target, folder, clone = prepare(args, home, args.ids[0])
    client = {"id": "qa", "type": args.client}
    if args.client == "transmission":
        with fixture.transmission() as (root, url, rpc, torrents):
            client.update(url=url)
            rpc(
                "torrent-add",
                metainfo=base64.b64encode(clone).decode(),
                paused=True,
                **{"download-dir": str(folder)},
            )
            rpc("torrent-verify", ids=[source])

            def tr_complete(h):
                return any(
                    t["hashString"] == h
                    and t["percentDone"] == 1
                    and t["status"] == 0
                    and t["error"] == 0
                    for t in torrents()
                )

            wait_for(lambda: tr_complete(source))
            verify(args, home, client, folder, source, target, tr_complete)
    elif args.client == "deluge":
        with fixture.deluge() as (root, url, rpc):
            client.update(
                url=url,
                password="deluge",
                torrent_source={"mode": "local", "root": str(root / "state")},
            )
            h = rpc(
                "core.add_torrent_file",
                "source.torrent",
                base64.b64encode(clone).decode(),
                {"download_location": str(folder), "add_paused": False},
            )
            assert h == source

            def dl_complete(h):
                item = rpc(
                    "core.get_torrent_status",
                    h,
                    ["progress", "is_finished", "total_done", "total_size"],
                )
                return (
                    item["progress"] == 100
                    and item["is_finished"]
                    and item["total_done"] == item["total_size"]
                )

            wait_for(lambda: dl_complete(source))
            rpc("core.pause_torrent", [source])
            verify(args, home, client, folder, source, target, dl_complete)
    else:
        with fixture.rtorrent() as (tmp, sock, rpc):
            client.update(
                url="unix://" + sock, torrent_source={"mode": "local", "root": tmp}
            )
            path = Path(tmp, "source.torrent")
            path.write_bytes(clone)
            rpc("load.normal", "", str(path), f'd.directory.set="{folder}"')
            wait_for(lambda: bool(rpc("d.multicall2", "", "main", "d.hash=")))
            rpc("d.check_hash", source.upper())

            def rt_complete(h):
                return (
                    rpc("d.complete", h.upper()) == 1
                    and rpc("d.left_bytes", h.upper()) == 0
                )

            wait_for(lambda: rt_complete(source))
            verify(args, home, client, folder, source, target, rt_complete)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--key", type=Path, required=True, help="AuthKey file")
    parser.add_argument("--uid", type=int, required=True)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("ids", nargs="+", type=int)
    parser.add_argument(
        "--client",
        choices=["qbittorrent", "transmission", "deluge", "rtorrent"],
        default="qbittorrent",
    )
    parser.add_argument(
        "--source",
        type=Path,
        help="Optional JSON torrent_source for non-qBittorrent tests",
    )
    args = parser.parse_args()
    if args.client != "qbittorrent" and len(args.ids) != 1:
        parser.error("Specify one ID per client")
    if args.client == "qbittorrent" and args.source:
        parser.error("qBittorrent uses the WebAPI in this test")
    with tempfile.TemporaryDirectory(prefix="ympt qa 中文 ") as tmp:
        home = Path(tmp)
        if args.client == "qbittorrent":
            with qb_fixture.start(home) as (url, pw, rpc):
                run(args, home, url, pw, rpc)
        else:
            other_client(args, home)
