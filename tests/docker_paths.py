"""Linux Docker tests with a disposable Transmission and a local OpenAPI fixture."""

import base64
import contextlib
import json
import os
import subprocess
import unittest
import uuid
from pathlib import Path

import integration as it


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True, timeout=45).strip()


class DockerHarness(unittest.TestCase):
    metadata = None
    linked = os.environ.get("YMPT_TEST_LINKS") == "1"

    def configure_links(self, saved):
        if not self.linked:
            return
        from unittest.mock import patch

        target, self.s.data = it.torrent("ympt", name="linked.dat")
        changed = patch.object(it, "TARGET", target)
        changed.start()
        self.addCleanup(changed.stop)
        (self.data / "links").mkdir()
        self.cfg["seed"]["policy"]["link_dir"] = saved + "/links"
        self.cfg["clients"][0]["data_path_mappings"] = [
            {"from": saved, "to": str(self.data) if self.native else "/mapped"}
        ]

    def expected_dir(self, saved, h):
        if self.linked and h == it.TARGET:
            self.assertTrue(
                (self.data / "sample.dat").samefile(
                    self.data / "links" / h / "linked.dat"
                )
            )
            return saved + "/links/" + h
        return saved

    transmission_rpc = it.TestCLI.transmission_rpc
    network = "host"
    native = False

    def prepare(self, *, bridge=False):
        if bridge:
            self.network = "ympt-" + uuid.uuid4().hex
            docker("network", "create", self.network)
            self.addCleanup(docker, "network", "rm", self.network)
            self.api_bind = docker(
                "network",
                "inspect",
                "-f",
                "{{(index .IPAM.Config 0).Gateway}}",
                self.network,
            )
        it.TestCLI.setUp(self)
        self.data.mkdir()
        self.work = self.home / "config"
        self.work.mkdir()
        self.path = self.work / "config.yaml"

    write = it.TestCLI.write
    until = it.TestCLI.until
    transmission = it.TestCLI.transmission

    def run_cli(self, *args, code=0):
        self.write()
        if self.native:
            cmd = [it.BIN]
        else:
            cmd = [
                "docker",
                "run",
                "--rm",
                "--network",
                self.network,
                "--read-only",
                "--user",
                f"{os.getuid()}:{os.getgid()}",
                "-v",
                f"{self.work}:/work",
                *(
                    ["-v", f"{self.metadata}:/mnt/种子 files:ro"]
                    if self.metadata
                    else []
                ),
                *(["-v", f"{self.data}:/mapped"] if self.linked else []),
                os.environ["YMPT_IMAGE"],
            ]
        result = subprocess.run(
            [
                *cmd,
                "--home",
                str(self.work) if self.native else "/work",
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

    @property
    def data(self):
        return self.home / "data 中文 and spaces"


class DockerPaths(DockerHarness):
    @contextlib.contextmanager
    def docker_transmission(self):
        root = self.home / "tr"
        root.mkdir()
        (root / "settings.json").write_text(
            json.dumps(
                {
                    "rpc-host-whitelist": "downloader",
                    "rpc-whitelist-enabled": False,
                    "dht-enabled": False,
                    "lpd-enabled": False,
                    "pex-enabled": False,
                }
            )
        )
        network = (
            ["-p", "127.0.0.1::9091"]
            if self.native
            else ["--network", self.network, "--network-alias", "downloader"]
        )
        cid = docker(
            "run",
            "-d",
            "--user",
            f"{os.getuid()}:{os.getgid()}",
            *network,
            "-v",
            f"{root}:/config",
            "-v",
            f"{self.data}:/downloads/中文 files",
            "--entrypoint",
            "transmission-daemon",
            os.environ["YMPT_TR_IMAGE"],
            "-f",
            "-g",
            "/config",
            "-p",
            "9091",
            "-w",
            "/downloads/中文 files",
            "-T",
            "-O",
            "-M",
            "--paused",
        )
        try:
            if self.native:
                url = "http://" + docker("port", cid, "9091/tcp")
            else:
                self.assertEqual(docker("port", cid), "")
                ip = docker(
                    "inspect",
                    "-f",
                    "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",
                    cid,
                )
                url = f"http://{ip}:9091"
            ready, rpc, torrents = self.transmission_rpc(url)
            self.until(ready)
            yield root, url if self.native else "http://downloader:9091", rpc, torrents
        finally:
            docker("rm", "-f", cid)

    @unittest.skipUnless(os.getenv("YMPT_TRANSMISSION"), "set YMPT_TRANSMISSION")
    def test_mount(self):
        self.prepare()
        with self.transmission() as (root, url, rpc, torrents):
            self.exercise(root, url, rpc, torrents, False)

    @unittest.skipUnless(os.getenv("YMPT_TR_IMAGE"), "set YMPT_TR_IMAGE")
    def test_host_cli(self):
        self.prepare()
        self.native = True
        with self.docker_transmission() as fixture:
            self.exercise(*fixture, True)

    @unittest.skipUnless(os.getenv("YMPT_TR_IMAGE"), "set YMPT_TR_IMAGE")
    def test_separate_containers(self):
        self.prepare(bridge=True)
        with self.docker_transmission() as fixture:
            self.exercise(*fixture, True)

    def exercise(self, root, url, rpc, torrents, container_bt):
        data = self.data
        (data / "sample.dat").write_bytes(it.PAYLOAD)
        saved = "/downloads/中文 files" if container_bt else str(data)
        rpc(
            "torrent-add",
            metainfo=base64.b64encode(it.SOURCE).decode(),
            paused=True,
            **{"download-dir": saved},
        )
        rpc("torrent-verify", ids=[it.H])
        self.until(
            lambda: torrents()[0]["percentDone"] == 1 and torrents()[0]["status"] == 0
        )
        row = rpc("torrent-get", fields=["torrentFile"])["torrents"][0]
        reported = Path(row["torrentFile"]).parent
        self.metadata = (
            root / reported.relative_to("/config") if container_bt else reported
        )
        mapped = str(self.metadata) if self.native else "/mnt/种子 files"
        wrong_case = reported.with_name(reported.name.swapcase())
        mappings = [
            {"from": str(reported.parent), "to": "/wrong"},
            {"from": str(wrong_case), "to": mapped},
        ]
        self.cfg["clients"] = [
            {
                "id": "tr",
                "type": "transmission",
                "url": url,
                "torrent_source": {"mode": "local", "path_mappings": mappings},
            }
        ]
        self.configure_links(saved)
        self.run_cli("config", "check", code=1)
        failed = self.run_cli("seed", "-y", "--no-cache", code=3)
        self.assertEqual(failed["summary"]["failed"], 1)
        self.assertEqual(len(torrents()), 1)
        self.assertEqual(self.s.calls["generateDownloadKey.json"], 0)
        mappings.append({"from": str(reported), "to": mapped})
        self.assertTrue(self.run_cli("config", "check")["ok"])
        self.assertEqual(
            self.run_cli("seed", "-n")["summary"]["counts"], {"cross-seed": 1}
        )
        self.assertEqual(len(torrents()), 1)
        self.assertEqual(self.run_cli("seed", "-y")["summary"]["added"], 1)
        self.until(
            lambda: (
                len(torrents()) == 2
                and all(t["percentDone"] == 1 and t["status"] == 0 for t in torrents())
            )
        )
        rows = rpc(
            "torrent-get", fields=["hashString", "downloadDir", "downloadedEver"]
        )["torrents"]
        self.assertEqual({t["hashString"] for t in rows}, {it.H, it.TARGET})
        self.assertTrue(
            all(
                t["downloadDir"].rstrip("/")
                == self.expected_dir(saved, t["hashString"])
                and t["downloadedEver"] == 0
                for t in rows
            )
        )
        self.assertEqual(
            self.run_cli("seed", "check", "--no-cache")["summary"]["counts"],
            {"seeding": 1},
        )
        self.assertEqual((data / "sample.dat").read_bytes(), it.PAYLOAD)


if __name__ == "__main__":
    unittest.main()
