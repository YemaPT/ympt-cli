"""Run the warmed-cache path against a local fake qBittorrent and OpenAPI."""

import json
import sqlite3
import time
import unittest
from contextlib import closing

import integration


class WarmCache(integration.TestCLI):
    def test_warm(self):
        domains = ["tracker.example.org"]
        self.cfg["yemapt"]["tracker_domains"] = domains
        self.write()
        count = 10_000
        ids = [f"{i:040x}" for i in range(1, count + 1)]
        self.s.tasks = [integration.task(h) for h in ids]
        self.cli("cache")
        now = int(time.time() * 1000)
        expiry = now + 3600_000
        trackers = json.dumps({"domains": domains, "urls": ["https://example.org/"]})
        with closing(sqlite3.connect(self.home / "data.db")) as db, db:
            db.executemany(
                "INSERT INTO local_pieces_cache VALUES(?,?,1024,1,?,?)",
                ((h, h, now, expiry) for h in ids),
            )
            db.executemany(
                "INSERT INTO pt_pieces_cache VALUES(?,NULL,?,?,NULL)",
                ((h, now, expiry) for h in ids),
            )
            db.executemany(
                "INSERT INTO client_tracker_cache VALUES('local',?,?,?,?)",
                ((h, trackers, now, expiry) for h in ids),
            )
        start = time.perf_counter()
        report = self.cli("seed", "check", "--filter", "actionable")
        elapsed = time.perf_counter() - start
        self.assertEqual(report["summary"]["counts"], {"unindexed": count})
        self.assertEqual(report["items"], [])
        self.assertEqual(self.s.calls["info"], 1)
        self.assertFalse(self.s.queries)
        for operation in ("pieceHashes", "trackers", "files", "download1", "add"):
            self.assertEqual(self.s.calls[operation], 0)
        print(
            json.dumps({"seconds": elapsed, "calls": self.s.calls, **report["summary"]})
        )


if __name__ == "__main__":
    unittest.main(defaultTest="WarmCache.test_warm")
