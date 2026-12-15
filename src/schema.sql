PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;

CREATE TABLE IF NOT EXISTS local_pieces_cache (
    info_hash TEXT PRIMARY KEY,
    pieces_hash TEXT NOT NULL,
    total_size INTEGER,
    file_count INTEGER,
    last_seen_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS local_by_pieces ON local_pieces_cache(pieces_hash);

CREATE TABLE IF NOT EXISTS pt_pieces_cache (
    pieces_hash TEXT PRIMARY KEY,
    torrent_id INTEGER,
    queried_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    layout TEXT
);

CREATE TABLE IF NOT EXISTS client_tracker_cache (
    client_id TEXT NOT NULL,
    info_hash TEXT NOT NULL,
    trackers_json TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY(client_id, info_hash)
);

CREATE TABLE IF NOT EXISTS seed_run_history (
    run_id INTEGER PRIMARY KEY,
    started_at INTEGER NOT NULL,
    trigger TEXT NOT NULL,
    scanned INTEGER NOT NULL,
    added INTEGER NOT NULL,
    taken_over INTEGER NOT NULL,
    failed INTEGER NOT NULL
);
