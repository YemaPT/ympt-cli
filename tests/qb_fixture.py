import base64
import hashlib
import os
import socket
import subprocess
import time
import urllib.request
from contextlib import contextmanager
from http.cookiejar import CookieJar
from pathlib import Path
from urllib.parse import urlencode


def configure(root, ui, address="127.0.0.1"):
    pw = os.urandom(16).hex()
    salt = os.urandom(16)
    enc = (
        base64.b64encode(salt).decode()
        + ":"
        + base64.b64encode(
            hashlib.pbkdf2_hmac("sha512", pw.encode(), salt, 100000)
        ).decode()
    )
    cfg = Path(root, "qBittorrent", "config")
    cfg.mkdir(parents=True)
    for ext in ["ini", "conf"]:
        (cfg / ("qBittorrent." + ext)).write_text(
            r"""[Preferences]
WebUI\Enabled=true
WebUI\Address="""
            + address
            + r"""
WebUI\Username=localtest
WebUI\Password_PBKDF2="@ByteArray("""
            + enc
            + r""")"
WebUI\Port="""
            + str(ui)
            + r"""
General\StartMinimized=true
General\CheckForUpdates=false
Connection\UPnP=false

[BitTorrent]
Session\DHTEnabled=false
Session\PeXEnabled=false
Session\LSDEnabled=false
Session\Interface=lo0
Session\InterfaceAddress=127.0.0.1
Session\DefaultSavePath="""
            + str(root)
            + """
"""
        )
    return pw


def api(url):
    client = urllib.request.build_opener(
        urllib.request.HTTPCookieProcessor(CookieJar())
    )

    def rpc(path, body=None, ctype="application/x-www-form-urlencoded"):
        if isinstance(body, dict):
            body = urlencode(body).encode()
        with client.open(
            urllib.request.Request(
                url + "/api/v2/" + path,
                body,
                {"Referer": url + "/", "Content-Type": ctype},
            ),
            timeout=3,
        ) as f:
            return f.read()

    return rpc


@contextmanager
def start(root):
    def port():
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            return sock.getsockname()[1]

    ui = port()
    url = f"http://127.0.0.1:{ui}"
    pw = configure(root, ui)
    cmd = [
        os.environ["YMPT_QB"],
        "--profile=" + str(root),
        "--webui-port=" + str(ui),
        "--torrenting-port=" + str(port()),
        "--no-splash",
        "--confirm-legal-notice",
    ]
    if Path(cmd[0]).name == "qbittorrent-nox":
        cmd.remove("--no-splash")
        if b"v4." in subprocess.check_output([cmd[0], "--version"], timeout=5):
            cmd.remove("--confirm-legal-notice")
    env = dict(os.environ, HOME=str(root), CFFIXED_USER_HOME=str(root))
    rpc = api(url)
    proc = subprocess.Popen(
        cmd, env=env, cwd=root, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE
    )
    try:
        for _ in range(80):
            if proc.poll() is not None:
                raise ValueError("qB exited early")
            try:
                reply = rpc("auth/login", {"username": "localtest", "password": pw})
                assert reply in (b"", b"Ok.")
                break
            except urllib.error.URLError:
                time.sleep(0.1)
        else:
            raise ValueError("web UI not ready")
        yield url, pw, rpc
    finally:
        proc.terminate()
        try:
            proc.communicate(timeout=8)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.communicate()
