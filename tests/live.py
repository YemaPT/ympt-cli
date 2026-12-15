"""Opt-in YemaPT test. Requires an authorized key and completed local data."""

import argparse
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
from integration import BIN


def wait_for(check):
    end = time.monotonic() + 30
    while time.monotonic() < end:
        if check():
            return
        time.sleep(0.2)
    raise TimeoutError("qBittorrent did not confirm the requested state")


def fingerprint(folder):
    return {
        file.relative_to(folder): hashlib.sha256(file.read_bytes()).digest()
        for file in folder.rglob("*")
        if file.is_file()
    }


def run(args, home, url, password, rpc):
    cfg = {
        "yemapt": {
            "auth_key_file": str(args.key.resolve()),
            "expected_user_id": args.uid,
        },
        "clients": [
            {
                "id": "qa",
                "type": "qbittorrent",
                "username": "localtest",
                "password": password,
                "url": url,
            }
        ],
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

    def tasks():
        return {item["hash"]: item for item in json.loads(rpc("torrents/info"))}

    if tasks():
        raise RuntimeError("Expected an empty test profile")
    cli("config", "check")
    hashes = {}
    for n in args.ids:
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
        hashes[n] = (source, original)
        folder = home / "payload" / str(n)
        shutil.copytree(args.input / "payload" / str(n), folder)
        clone = lt.bencode(
            {
                b"info": info,
                b"announce": b"http://127.0.0.1:1/announce",
                b"comment": b"local test only",
            }
        )
        body = (
            b'--qa\r\nContent-Disposition: form-data; name="savepath"\r\n\r\n'
            + str(folder).encode()
            + b'\r\n--qa\r\nContent-Disposition: form-data; name="stopped"\r\n\r\ntrue\r\n'
            b'--qa\r\nContent-Disposition: form-data; name="torrents"; filename="source.torrent"\r\n\r\n'
            + clone
            + b"\r\n--qa--\r\n"
        )
        rpc("torrents/add", body, "multipart/form-data; boundary=qa")
        wait_for(
            lambda h=source: tasks().get(h, {}).get("state", "").startswith("stopped")
        )
        rpc("torrents/recheck", {"hashes": source})
        wait_for(lambda h=source: tasks()[h]["state"] == "stoppedUP")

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
        wait_for(lambda h=target: tasks()[h]["state"] == "stoppedUP")
        rpc("torrents/recheck", {"hashes": target})
        # The WebAPI queues rechecks. Require sustained completion instead
        # of sampling the pre-check state immediately after the POST.
        stable_since = time.monotonic()

        def verified(h=target):
            nonlocal stable_since
            if tasks()[h]["state"] != "stoppedUP":
                stable_since = time.monotonic()
            return time.monotonic() - stable_since > 2

        wait_for(verified)
        current = tasks()
        assert source in current and current[target]["downloaded"] == 0
        assert (
            current[target]["progress"] == 1 and "cross-seed" in current[target]["tags"]
        )
        print(f"{n} verified")
    assert before == fingerprint(home / "payload")
    for cmd in (["check"], ["--mode", "cross-seed", "-y"]):
        result = cli("seed", *cmd, *hook)
        assert result["summary"]["counts"] == {"seeding": len(hashes)}
        assert result["summary"]["added"] == 0
    print("Content unchanged and repeated hooks skipped")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--key", type=Path, required=True, help="AuthKey file")
    parser.add_argument("--uid", type=int, required=True)
    parser.add_argument("--input", type=Path, required=True)
    parser.add_argument("ids", nargs="+", type=int)
    args = parser.parse_args()
    with (
        tempfile.TemporaryDirectory() as tmp,
        qb_fixture.start(Path(tmp)) as (url, pw, rpc),
    ):
        run(args, Path(tmp), url, pw, rpc)
