"""Optional loopback tests. Needs pyftpdlib, pyOpenSSL and asyncssh."""

import asyncio
import json
import subprocess
import time
import os
import datetime
import http.server
import ipaddress
import shlex
import threading
import unittest
from pathlib import Path
from urllib.parse import unquote

import asyncssh
import integration as it
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from pyftpdlib.authorizers import DummyAuthorizer
from pyftpdlib.handlers import FTPHandler, TLS_FTPHandler
from pyftpdlib.servers import FTPServer


def certs(folder):
    def issue(ca=None):
        key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        subject = x509.Name(
            [x509.NameAttribute(x509.NameOID.COMMON_NAME, "test" if ca else "CA")]
        )
        now = datetime.datetime.now(datetime.UTC)
        builder = (
            x509.CertificateBuilder()
            .subject_name(subject)
            .issuer_name(ca[0].subject if ca else subject)
            .public_key(key.public_key())
            .serial_number(x509.random_serial_number())
            .not_valid_before(now - datetime.timedelta(hours=1))
            .not_valid_after(now + datetime.timedelta(days=1))
            .add_extension(
                x509.BasicConstraints(ca=ca is None, path_length=None), critical=True
            )
        )
        if ca:
            builder = builder.add_extension(
                x509.SubjectAlternativeName(
                    [x509.IPAddress(ipaddress.ip_address("127.0.0.1"))]
                ),
                critical=False,
            )
        return builder.sign(ca[1] if ca else key, hashes.SHA256()), key

    ca = issue()
    cert, key = issue(ca)
    (folder / "ca.pem").write_bytes(ca[0].public_bytes(serialization.Encoding.PEM))
    (folder / "cert.pem").write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    (folder / "key.pem").write_bytes(
        key.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption(),
        )
    )


REMOTE_ROOT = "备份 #01/qa's files + 100%"


class TestRemote(unittest.TestCase):
    setUp = it.TestCLI.setUp
    cli = it.TestCLI.cli
    write = it.TestCLI.write

    def configure(self, mode, port, **extra):
        other, other_data = it.torrent("second")
        self.s.tasks = [it.task(), it.task(other)]
        directory = self.home / REMOTE_ROOT
        directory.mkdir(parents=True)
        (directory / (it.H + ".torrent")).write_bytes(it.SOURCE)
        (directory / (other + ".torrent")).write_bytes(other_data)
        self.cfg["clients"][0]["torrent_source"] = dict(
            mode=mode,
            root=REMOTE_ROOT,
            host="127.0.0.1",
            port=port,
            username="demo",
            pool_size=1,
            **extra,
        )
        self.write()

    def stale_daemon(self):
        self.cfg["cache"] = {"enabled": False}
        self.cfg["seed"]["policy"].update(
            enable_takeover=False, enable_cross_seed=False
        )
        self.cfg["daemon"] = {"tasks": {"seed": {"interval": "2s", "jitter": 0}}}
        self.write()
        with subprocess.Popen(
            [it.BIN, "daemon", "--no-web", "--json"],
            env=self.env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        ) as process:
            try:
                time.sleep(5.5)
            finally:
                process.terminate()
                out, err = process.communicate(timeout=10)
        reports = [json.loads(line)["summary"] for line in out.splitlines()]
        self.assertGreaterEqual(len(reports), 2, err)
        self.assertTrue(
            all(row["failed"] == 0 and row["scanned"] == 2 for row in reports),
            (reports, err),
        )

    def ftp(self, tls, stale=False):
        auth = DummyAuthorizer()
        auth.add_user("demo", "demo", str(self.home), perm="elr")
        logins = []

        class Handler(TLS_FTPHandler if tls else FTPHandler):
            authorizer = auth
            timeout = 1 if stale else 30

            def on_login(self, user):
                logins.append(user)

        options = {}
        if tls:
            certs(self.home)
            Handler.certfile = str(self.home / "cert.pem")
            Handler.keyfile = str(self.home / "key.pem")
            Handler.tls_control_required = True
            Handler.tls_data_required = True
            options["ca_file"] = str(self.home / "ca.pem")
        server = FTPServer(("127.0.0.1", 0), Handler)
        self.configure(
            "ftps" if tls else "ftp",
            server.socket.getsockname()[1],
            password="demo",
            **options,
        )
        done = threading.Event()

        def serve():
            while not done.is_set():
                server.ioloop.loop(timeout=0.05, blocking=False)

        worker = threading.Thread(target=serve, daemon=True)
        worker.start()
        try:
            if stale:
                self.stale_daemon()
                self.assertGreaterEqual(len(logins), 3)
                return
            for _ in range(2):
                self.assertEqual(self.cli("seed", "-n")["summary"]["scanned"], 2)
            self.assertEqual(logins, ["demo"])
            self.assertEqual(
                self.cli("seed", "-y", "--no-cache")["summary"]["added"], 1
            )
        finally:
            done.set()
            worker.join(2)
            server.close_all()

    def test_ftp(self):
        self.ftp(False)

    def test_ftps(self):
        self.ftp(True)

    @unittest.skipUnless(os.name == "posix", "daemon termination")
    def test_idle_disconnects(self):
        for mode in ("ftp", "ftps", "ssh", "sftp"):
            with self.subTest(mode=mode):
                fixture = TestRemote()
                fixture.setUp()
                try:
                    if mode.startswith("ftp"):
                        fixture.ftp(mode == "ftps", True)
                    else:
                        asyncio.run(fixture.ssh(mode, True))
                finally:
                    fixture.doCleanups()

    async def ssh(self, mode, stale=False):
        logins = []
        user = asyncssh.generate_private_key("ssh-ed25519")
        key = asyncssh.generate_private_key("ssh-ed25519")

        class Server(asyncssh.SSHServer):
            def connection_made(self, conn):
                if stale:
                    asyncio.get_running_loop().call_later(1.2, conn.close)

            def begin_auth(self, username):
                logins.append(username)
                return True

            def password_auth_supported(self):
                return True

            def validate_password(self, username, password):
                return password == "demo"

            def public_key_auth_supported(self):
                return True

            def validate_public_key(self, username, k):
                return k == user.convert_to_public()

        async def serve(process):
            op, sep, name = shlex.split(process.command)
            if op == "cat" and sep == "--" and Path(name).parent == Path(REMOTE_ROOT):
                process.stdout.write((self.home / name).read_bytes())
                process.exit(0)
            else:
                process.exit(1)

        async with asyncssh.listen(
            "127.0.0.1",
            0,
            server_factory=Server,
            server_host_keys=[key],
            process_factory=serve,
            encoding=None,
            sftp_factory=lambda c: asyncssh.SFTPServer(c, chroot=str(self.home)),
        ) as server:
            port = server.get_port()
            (self.home / "known_hosts").write_bytes(
                f"[127.0.0.1]:{port} ".encode() + key.export_public_key()
            )
            user.write_private_key(self.home / "identity")
            self.configure(
                mode,
                port,
                known_hosts=str(self.home / "known_hosts"),
                **(
                    {"password": "demo"}
                    if mode == "ssh"
                    else {"private_key_path": str(self.home / "identity")}
                ),
            )
            if stale:
                await asyncio.to_thread(self.stale_daemon)
                self.assertGreaterEqual(len(logins), 3)
                return
            for _ in range(2):
                await asyncio.to_thread(self.cli, "seed", "-n")
            self.assertEqual(logins, ["demo"])
            known = self.home / "known_hosts"
            valid = known.read_bytes()
            known.write_bytes(
                f"[127.0.0.1]:{port} ".encode() + user.export_public_key()
            )
            result = await asyncio.to_thread(
                self.cli, "seed", "-y", "--no-cache", code=3
            )
            self.assertEqual(result["summary"]["failed"], 2)
            self.assertIn("known_hosts", self.stderr)
            self.assertFalse(
                self.s.calls["generateDownloadKey.json"] or self.s.calls["add"]
            )
            known.write_bytes(valid)
            result = await asyncio.to_thread(self.cli, "seed", "-y", "--no-cache")
            self.assertEqual(result["summary"]["added"], 1)

    def test_webdav(self):
        home = self.home
        paths = []

        class Handler(http.server.BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_GET(self):
                name = Path(unquote(self.path))
                paths.append(name)
                if (
                    self.headers.get("Authorization") != "Basic ZGVtbzpkZW1v"
                    or name.parent != Path("/dav") / REMOTE_ROOT
                ):
                    self.send_error(403)
                    return
                content = (home / REMOTE_ROOT / name.name).read_bytes()
                self.send_response(200)
                self.send_header("Content-Length", str(len(content)))
                self.end_headers()
                self.wfile.write(content)

        server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        threading.Thread(target=server.serve_forever, args=(0.02,), daemon=True).start()
        self.configure(
            "webdav",
            server.server_port,
            url=f"http://127.0.0.1:{server.server_port}/dav/",
            password="demo",
        )
        self.assertEqual(self.cli("seed", "-y")["summary"]["added"], 1)
        self.assertEqual(len(set(paths)), 2)

    def test_ssh(self):
        asyncio.run(self.ssh("ssh"))

    def test_sftp(self):
        asyncio.run(self.ssh("sftp"))


if __name__ == "__main__":
    unittest.main()
