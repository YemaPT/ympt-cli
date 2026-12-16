"""Run the entire opt-in harness against synthetic data and a loopback API."""

import os
import unittest
import urllib.request
from unittest.mock import patch

import integration as it
import libtorrent as lt
import live
import prepare_live as runner


class Offline(unittest.TestCase):
    write = it.TestCLI.write

    def test_credentials(self):
        self.assertIsNone(runner.settings({}))
        with self.assertRaises(ValueError):
            runner.settings({"YEMAPT_AUTH_KEY": it.SECRET})
        with self.assertRaises(ValueError):
            runner.fetch("https://example.invalid/api")
        env = {
            "YEMAPT_AUTH_KEY": it.SECRET,
            "YEMAPT_TEST_TORRENT_IDS": "123,123,456",
            "YEMAPT_EXPECTED_UID": "42",
        }
        self.assertEqual(runner.settings(env), (it.SECRET, [123, 456], 42))
        self.assertFalse(env)

    def test_pipeline(self):
        it.TestCLI.setUp(self)

        def request(url, key=None):
            self.assertTrue(url.startswith(runner.SITE + "/"))
            local = self.url + url[len(runner.SITE) :]
            req = urllib.request.Request(
                local, b"" if key else None, {"Authorization": key} if key else {}
            )
            with urllib.request.urlopen(req, timeout=5) as f:
                return f.read()

        download = runner.download

        def preload(root, items):
            folder = root / "payload" / "123"
            folder.mkdir(parents=True)
            (folder / "sample.dat").write_bytes(it.PAYLOAD)
            local = lt.bdecode(items[123])
            local[b"announce"] = b"http://127.0.0.1:1/announce"
            download(root, {123: lt.bencode(local)})
            (root / "123.torrent").write_bytes(items[123])

        with (
            patch.object(runner, "fetch", request),
            patch.object(live, "SITE", self.url),
            patch.object(runner, "download", preload),
            patch.dict(
                os.environ,
                YEMAPT_AUTH_KEY=it.SECRET,
                YEMAPT_EXPECTED_UID="42",
                YEMAPT_TEST_TORRENT_IDS="123",
            ),
        ):
            with self.assertRaises(ValueError):
                runner.metadata(it.SECRET, [123], 43)
            with patch.object(runner, "MAX_SIZE", 1), self.assertRaises(ValueError):
                runner.metadata(it.SECRET, [123], 42)
            runner.main()


if __name__ == "__main__":
    unittest.main()
