"""Linux Docker smoke test with a disposable host Transmission and local OpenAPI."""

import base64
import json
import os
import subprocess
import unittest
from pathlib import Path

import integration as it


class DockerPaths(unittest.TestCase):
    setUp = it.TestCLI.setUp
    write = it.TestCLI.write
    until = it.TestCLI.until
    transmission = it.TestCLI.transmission

    def container(self, *args, code=0):
        self.write()
        result = subprocess.run(
            [
                "docker",
                "run",
                "--rm",
                "--network",
                "host",
                "--read-only",
                "--user",
                f"{os.getuid()}:{os.getgid()}",
                "-v",
                f"{self.work}:/work",
                "-v",
                f"{self.metadata}:/mnt/种子 files:ro",
                os.environ["YMPT_IMAGE"],
                "--home",
                "/work",
                "--json",
                *args,
            ],
            capture_output=True,
            timeout=50,
            check=False,
        )
        self.assertEqual(result.returncode, code, result.stderr)
        self.assertNotIn(it.SECRET.encode(), result.stdout + result.stderr)
        if code:
            self.assertIn(b"path_mappings", result.stderr)
        if code in (1, 2):
            self.assertEqual(result.stdout, b"")
            return
        return json.loads(result.stdout)

    def test_mount(self):
        self.work = self.home / "config"
        self.work.mkdir()
        self.path = self.work / "config.yaml"
        with self.transmission() as (root, url, rpc, torrents):
            data = root / "data 中文 and spaces"
            data.mkdir()
            (data / "sample.dat").write_bytes(it.PAYLOAD)
            rpc(
                "torrent-add",
                metainfo=base64.b64encode(it.SOURCE).decode(),
                paused=True,
                **{"download-dir": str(data)},
            )
            rpc("torrent-verify", ids=[it.H])
            self.until(
                lambda: (
                    torrents()[0]["percentDone"] == 1 and torrents()[0]["status"] == 0
                )
            )
            row = rpc("torrent-get", fields=["torrentFile"])["torrents"][0]
            self.metadata = Path(row["torrentFile"]).parent
            wrong_case = self.metadata.with_name(self.metadata.name.swapcase())
            mappings = [
                {"from": str(self.metadata.parent), "to": "/wrong"},
                {"from": str(wrong_case), "to": "/mnt/种子 files"},
            ]
            self.cfg["clients"] = [
                {
                    "id": "tr",
                    "type": "transmission",
                    "url": url,
                    "torrent_source": {"mode": "local", "path_mappings": mappings},
                }
            ]
            self.container("config", "check", code=1)
            failed = self.container("seed", "-y", "--no-cache", code=3)
            self.assertEqual(failed["summary"]["failed"], 1)
            self.assertEqual(len(torrents()), 1)
            self.assertEqual(self.s.calls["generateDownloadKey.json"], 0)
            mappings.append({"from": str(self.metadata), "to": "/mnt/种子 files"})
            self.assertTrue(self.container("config", "check")["ok"])
            self.assertEqual(
                self.container("seed", "-n")["summary"]["counts"], {"cross-seed": 1}
            )
            self.assertEqual(len(torrents()), 1)
            self.assertEqual(self.container("seed", "-y")["summary"]["added"], 1)
            self.until(
                lambda: (
                    len(torrents()) == 2
                    and all(
                        t["percentDone"] == 1 and t["status"] == 0 for t in torrents()
                    )
                )
            )
            rows = rpc(
                "torrent-get", fields=["hashString", "downloadDir", "downloadedEver"]
            )["torrents"]
            self.assertEqual({t["hashString"] for t in rows}, {it.H, it.TARGET})
            self.assertTrue(
                all(
                    Path(t["downloadDir"]).samefile(data) and t["downloadedEver"] == 0
                    for t in rows
                )
            )
            self.assertEqual(
                self.container("seed", "check", "--no-cache")["summary"]["counts"],
                {"seeding": 1},
            )
            self.assertEqual((data / "sample.dat").read_bytes(), it.PAYLOAD)


if __name__ == "__main__":
    unittest.main()
