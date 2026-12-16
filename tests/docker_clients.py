"""Linux tests for native and containerized qBittorrent, Deluge and rTorrent."""

import base64
import json
import os
import socket
import subprocess
import unittest
import urllib.error
import xmlrpc.client

import integration as it
import qb_fixture
from docker_paths import DockerHarness, docker


def port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Clients(DockerHarness):
    def start(self, name, topology):
        self.native = topology == "host_cli"
        self.prepare(bridge=topology != "host_bt")
        self.host_bt = topology == "host_bt"
        self.root = self.home / "profile"
        self.root.mkdir()
        self.profile = str(self.root) if self.host_bt else "/config"
        self.saved = str(self.data) if self.host_bt else "/downloads/中文 files"
        (self.data / "sample.dat").write_bytes(it.PAYLOAD)
        self.bind = "127.0.0.1" if self.host_bt else "0.0.0.0"
        self.port = port()
        self.client = {"type": name, "id": name}
        self.cfg["clients"] = [self.client]
        self.configure_links(self.saved)

    def launch(self, *args):
        if self.host_bt:
            proc = subprocess.Popen(
                args,
                cwd=self.root,
                env=dict(os.environ, HOME=self.profile),
                stdout=subprocess.DEVNULL,
            )
            self.addCleanup(proc.wait, 10)
            self.addCleanup(proc.terminate)
            addr = "127.0.0.1"
        else:
            network = (
                ["--network", self.network, "-p", f"127.0.0.1:{self.port}:{self.port}"]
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
                f"{self.root}:/config",
                "-v",
                f"{self.data}:{self.saved}",
                "-w",
                "/config",
                "-e",
                "HOME=/config",
                "-e",
                "LANG=C.UTF-8",
                os.environ["YMPT_BT_IMAGE"],
                *args,
            )
            self.addCleanup(docker, "rm", "-f", cid)
            addr = "127.0.0.1"
            if not self.native:
                self.assertEqual(docker("port", cid), "")
                addr = docker(
                    "inspect",
                    "-f",
                    "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}",
                    cid,
                )
        scheme = "scgi" if self.client["type"] == "rtorrent" else "http"
        host = "127.0.0.1" if self.native or self.host_bt else "downloader"
        self.client["url"] = f"{scheme}://{host}:{self.port}"
        self.addr = addr
        return f"http://{addr}:{self.port}"

    def mount(self, folder):
        self.metadata = self.root / folder
        self.client["torrent_source"] = {
            "mode": "local",
            "root": str(self.metadata) if self.native else "/mnt/种子 files",
        }

    def add(self):
        self.assertEqual(self.run_cli("config", "check")["clients"][0]["sampled"], 1)
        self.assertEqual(
            self.run_cli("seed", "-n")["summary"]["counts"], {"cross-seed": 1}
        )
        self.assertEqual(self.run_cli("seed", "-y")["summary"]["added"], 1)

    def verify(self):
        for args in [("check", "--no-cache"), ("-y", "--no-cache")]:
            result = self.run_cli("seed", *args)["summary"]
            self.assertEqual(result["counts"], {"seeding": 1})
            self.assertEqual(result["added"], 0)
        self.assertEqual((self.data / "sample.dat").read_bytes(), it.PAYLOAD)

    def qb(self, topology):
        self.start("qbittorrent", topology)
        pw = qb_fixture.configure(self.root, self.port, self.bind)
        self.client.update(username="localtest", password=pw)
        url = self.launch(
            "qbittorrent-nox",
            "--profile=" + self.profile,
            "--webui-port=" + str(self.port),
        )
        rpc = qb_fixture.api(url)

        def ready():
            try:
                return (
                    rpc("auth/login", {"username": "localtest", "password": pw})
                    == b"Ok."
                )
            except (urllib.error.URLError, ConnectionError):
                return False

        self.until(ready)
        data = (
            b'--data\r\nContent-Disposition: form-data; name="savepath"\r\n\r\n'
            + self.saved.encode()
            + b'\r\n--data\r\nContent-Disposition: form-data; name="paused"\r\n\r\ntrue\r\n--data\r\nContent-Disposition: form-data; name="torrents"; filename="a.torrent"\r\nContent-Type: application/x-bittorrent\r\n\r\n'
            + it.SOURCE
            + b"\r\n--data--\r\n"
        )
        rpc("torrents/add", data, "multipart/form-data; boundary=data")

        def tasks():
            return {t["hash"]: t for t in json.loads(rpc("torrents/info"))}

        self.until(lambda: it.H in tasks())
        rpc("torrents/recheck", {"hashes": it.H})
        self.until(lambda: tasks()[it.H]["progress"] == 1)
        self.add()
        self.until(lambda: it.TARGET in tasks())
        self.until(lambda: tasks()[it.TARGET]["state"] in ["pausedUP", "stoppedUP"])
        self.assertEqual(set(tasks()), {it.H, it.TARGET})
        for h, t in tasks().items():
            self.assertEqual(
                t["save_path"].rstrip("/"), self.expected_dir(self.saved, h)
            )
            self.assertEqual(t["progress"], 1)
            self.assertEqual(t["downloaded"], 0)
        self.verify()

    def deluge(self, topology):
        self.start("deluge", topology)
        self.client["password"] = "deluge"
        # The OS can recycle the web port immediately after the probe closes.
        core = port()
        while core == self.port:
            core = port()
        (self.root / "core.conf").write_text(
            json.dumps({"file": 1, "format": 1})
            + "\n"
            + json.dumps(
                {
                    "dht": False,
                    "upnp": False,
                    "natpmp": False,
                    "lsd": False,
                    "enabled_plugins": ["Label"],
                    "new_release_check": False,
                }
            )
        )
        url = self.launch(
            "sh",
            "-ec",
            """deluged -d -c "$HOME" -i 127.0.0.1 -u 127.0.0.1 -p "$1" &
            daemon=$!
            trap 'kill "$daemon"; wait; exit' TERM
            while [ ! -s "$HOME/auth" ]; do kill -0 "$daemon"; sleep 0.1; done
            deluge-web -d -c "$HOME" -i "$2" -p "$3" &
            web=$!
            trap 'kill "$daemon" "$web"; wait' TERM
            wait""",
            "launch",
            str(core),
            self.bind,
            str(self.port),
        )
        ready, rpc = it.TestCLI.deluge_rpc(self, url)
        # Both processes must start before the first RPC. A cold container on a
        # busy runner may need more than the default polling budget.
        self.until(ready, timeout=40)
        ok, host = rpc("web.add_host", "127.0.0.1", core)
        self.assertTrue(ok, host)
        rpc("web.connect", host)
        self.until(lambda: rpc("web.connected"))
        rpc("core.enable_plugin", "Label")
        self.until(lambda: "Label" in rpc("core.get_enabled_plugins"))
        self.assertEqual(
            rpc(
                "core.add_torrent_file",
                "source.torrent",
                base64.b64encode(it.SOURCE).decode(),
                {"download_location": self.saved, "add_paused": False},
            ),
            it.H,
        )

        def tasks():
            return rpc(
                "core.get_torrents_status",
                {},
                ["progress", "save_path", "total_done", "is_finished"],
            )

        self.until(lambda: tasks()[it.H]["progress"] == 100)
        rpc("core.pause_torrent", [it.H])
        self.mount("state")
        self.add()
        self.until(lambda: it.TARGET in tasks())
        self.until(
            lambda: (
                tasks()[it.TARGET]["is_finished"]
                and tasks()[it.TARGET]["progress"] == 100
            )
        )
        self.assertEqual(set(tasks()), {it.H, it.TARGET})
        for h, t in tasks().items():
            self.assertEqual(
                t["save_path"].rstrip("/"), self.expected_dir(self.saved, h)
            )
            self.assertEqual(t["progress"], 100)
            self.assertEqual(t["total_done"], len(it.PAYLOAD))
        self.verify()

    def rt(self, topology):
        self.start("rtorrent", topology)
        self.mount("session")
        self.metadata.mkdir()
        (self.metadata / "source.torrent").write_bytes(it.SOURCE)
        self.launch(
            "rtorrent",
            "-n",
            "-b",
            "127.0.0.1",
            "-d",
            self.saved,
            "-s",
            self.profile + "/session",
            "-o",
            "system.daemon.set=true",
            "-o",
            f"network.scgi.open_port={self.bind}:{self.port}",
        )

        def rpc(method, *args):
            data = xmlrpc.client.dumps(args, method).encode()
            head = (
                b"CONTENT_LENGTH\0%d\0SCGI\x001\0REQUEST_METHOD\0POST\0REQUEST_URI\0/RPC2\0"
                % len(data)
            )
            with socket.create_connection((self.addr, self.port), 4) as s:
                s.sendall(b"%d:" % len(head) + head + b"," + data)
                with s.makefile("rb") as f:
                    res = f.read()
                return xmlrpc.client.loads(res.split(b"\r\n\r\n")[1])[0][0]

        def ready():
            try:
                return rpc("system.client_version")
            except (OSError, IndexError):
                return False

        self.until(ready)
        rpc("load.normal", "", self.profile + "/session/source.torrent")

        def hashes():
            return {h[0].lower() for h in rpc("d.multicall2", "", "main", "d.hash=")}

        self.until(lambda: it.H in hashes())
        rpc("d.check_hash", it.H.upper())
        self.until(lambda: rpc("d.complete", it.H.upper()) == 1)
        self.add()
        self.until(
            lambda: it.TARGET in hashes() and rpc("d.complete", it.TARGET.upper()) == 1
        )
        self.assertEqual(hashes(), {it.H, it.TARGET})
        for h in hashes():
            self.assertEqual(
                rpc("d.directory", h.upper()).rstrip("/"),
                self.expected_dir(self.saved, h),
            )
            self.assertEqual(rpc("d.left_bytes", h.upper()), 0)
            rpc("d.save_full_session", h.upper())
        self.verify()

    def test_qb_host_cli(self):
        self.qb("host_cli")

    def test_qb_host_bt(self):
        self.qb("host_bt")

    def test_qb_bridge(self):
        self.qb("bridge")

    def test_deluge_host_cli(self):
        self.deluge("host_cli")

    def test_deluge_host_bt(self):
        self.deluge("host_bt")

    def test_deluge_bridge(self):
        self.deluge("bridge")

    def test_rt_host_cli(self):
        self.rt("host_cli")

    def test_rt_host_bt(self):
        self.rt("host_bt")

    def test_rt_bridge(self):
        self.rt("bridge")


if __name__ == "__main__":
    unittest.main()
