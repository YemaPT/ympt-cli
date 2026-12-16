"""Opt-in, ephemeral main-branch acceptance using a bounded set of private torrents."""

import argparse
import base64
import json
import os
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

SITE = "https://www.yemapt.org"
MAX_SIZE = 64 * 1024 * 1024


def settings(env):
    key, raw, uid = [
        env.pop(k, "").strip()
        for k in ("YEMAPT_AUTH_KEY", "YEMAPT_TEST_TORRENT_IDS", "YEMAPT_EXPECTED_UID")
    ]
    if not (key or raw or uid):
        return None
    ids = list(dict.fromkeys(int(v.strip()) for v in raw.split(",")))
    if not key or int(uid) <= 0 or min(ids) <= 0 or len(ids) > 16:
        raise ValueError("Invalid live test settings")
    return key, ids, int(uid)


class Direct(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args):
        return None


def fetch(url, key=None):
    parsed = urllib.parse.urlsplit(url)
    if (parsed.scheme, parsed.netloc) != ("https", "www.yemapt.org"):
        raise ValueError("Unexpected download host")
    headers = {"User-Agent": "ympt/ci"}
    if key:
        headers["Authorization"] = key
    request = urllib.request.Request(url, b"" if key else None, headers)
    for attempt in range(3):
        try:
            with urllib.request.build_opener(Direct()).open(request, timeout=25) as f:
                data = f.read(4 * 1024 * 1024 + 1)
                if len(data) > 4 * 1024 * 1024:
                    raise ValueError("Oversized metadata")
                return data
        except (urllib.error.URLError, TimeoutError, ConnectionError) as exc:
            if attempt == 2 or (
                isinstance(exc, urllib.error.HTTPError)
                and exc.code < 500
                and exc.code != 429
            ):
                raise
            time.sleep(2**attempt)


def metadata(key, ids, uid):
    import libtorrent as lt

    def post(path):
        reply = json.loads(fetch(SITE + "/openApi/" + path, key))
        if reply.get("success") is not True:
            raise ValueError("Site rejected request")
        return reply["data"]

    if int(post("user/fetchBasicInfo.json")["id"]) != uid:
        raise ValueError("Unexpected UID")
    total = 0
    result = {}
    for n in ids:
        time.sleep(0.4)
        token = post(f"torrent/generateDownloadKey.json?id={n}")
        if isinstance(token, dict):
            token = next(
                token[k]
                for k in ["downloadKey", "key", "url", "downloadUrl", "download_url"]
                if token.get(k)
            )
        url = (
            token
            if token.startswith("http")
            else SITE
            + "/api/torrent/download1?"
            + urllib.parse.urlencode({"token": token})
        )
        raw = fetch(url)
        decoded = lt.bdecode(raw)
        info = decoded[b"info"]
        if (
            info.get(b"private") != 1
            or b"pieces" not in info
            or lt.bencode(decoded) != raw
        ):
            raise ValueError("Private canonical v1 torrents required")
        total += lt.torrent_info(decoded).total_size()
        if total > MAX_SIZE:
            raise ValueError("Download size limit")
        result[n] = raw
    return result


def download(root, items):
    from integration import TestCLI

    fixture = TestCLI()
    fixture.home = root
    with fixture.transmission() as (_, _, rpc, torrents):
        for n, raw in items.items():
            (root / f"{n}.torrent").write_bytes(raw)
            folder = root / "payload" / str(n)
            folder.mkdir(parents=True, exist_ok=True)
            task = rpc(
                "torrent-add",
                metainfo=base64.b64encode(raw).decode(),
                paused=False,
                **{"download-dir": str(folder)},
            )["torrent-added"]
            h = task["hashString"]
            fixture.until(
                lambda h=h: any(
                    t["hashString"] == h and t["percentDone"] == 1 for t in torrents()
                ),
                timeout=300,
            )
            rpc("torrent-stop", ids=[h])


def main():
    config = settings(os.environ)
    if not config:
        print("SKIPPED: live-test has no credentials")
        return
    if not __debug__:
        raise RuntimeError("Assertions required")
    import live

    key, ids, uid = config
    os.umask(0o077)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        keyfile = root / "secret"
        keyfile.write_text(key)
        print("Checking identity, private metadata and size limit", flush=True)
        items = metadata(key, ids, uid)
        print("Downloading disposable fixtures", flush=True)
        download(root, items)
        for i in range(max(4, len(ids))):
            client = ("qbittorrent", "transmission", "deluge", "rtorrent")[i % 4]
            print("Verifying", client, flush=True)
            args = argparse.Namespace(
                key=keyfile,
                input=root,
                uid=uid,
                client=client,
                source=None,
                ids=[ids[i % len(ids)]],
            )
            with tempfile.TemporaryDirectory(dir=root, prefix="qa 中文 ") as folder:
                home = Path(folder)
                if client == "qbittorrent":
                    with live.qb_fixture.start(home) as fixture:
                        live.run(args, home, *fixture)
                else:
                    live.other_client(args, home)


if __name__ == "__main__":
    try:
        main()
    except Exception as exc:  # noqa: BLE001 - never log credential-bearing errors
        sys.exit(
            f"Live acceptance failed ({type(exc).__name__}). Check secrets, network and test data."
        )
