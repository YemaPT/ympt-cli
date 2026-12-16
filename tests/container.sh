#!/bin/sh
# Build the runtime layers and run the release image offline.
set -eu
binary=${1:?pass the native Linux musl binary}
work=$(mktemp -d)
tag="ympt-smoke:$$"
container=
cleanup() {
    if [ -n "$container" ]; then docker rm -fv "$container" >/dev/null; fi
    docker image rm "$tag" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
sed -n '/^FROM alpine:.* AS runtime/,$p' Dockerfile | sed 's|COPY --from=build /ympt|COPY ympt|' >"$work/Dockerfile"
cp "$binary" "$work/ympt"
chmod +x "$work/ympt"
docker build -t "$tag" "$work"
size=$(docker image inspect --format '{{.Size}}' "$tag")
printf 'Image size %s bytes\n' "$size"
test "$size" -lt 16000000
docker run --rm --network none "$tag" --version
mkdir "$work/state"
printf 'cache: {max_entries: 10000}\n' > "$work/state/config.yaml"
cache_clear() {
    docker run --rm --network none --user "$(id -u):$(id -g)" \
        -e TZ=Asia/Shanghai -v "$work/state:/root/.ympt" "$tag" --json -v cache clear
}
if ! cache_clear >/dev/null 2>"$work/time" || ! grep -q '+08:00' "$work/time"; then
    cat "$work/time" >&2
    exit 1
fi
python3 - "$work/state/data.db" <<'PYTHON'
import sqlite3, sys
with sqlite3.connect(sys.argv[1]) as db:
    db.execute("""WITH RECURSIVE cnt(n) AS (
        SELECT 1 UNION ALL SELECT n+1 FROM cnt WHERE n<500000
    ) INSERT INTO pt_pieces_cache(pieces_hash,torrent_id,queried_at,expires_at)
      SELECT printf('%040x',n),n,n,9999999999999 FROM cnt""")
PYTHON
cache_clear >"$work/cache.json"
python3 -c 'import json,sys; assert json.load(sys.stdin)["pt_pieces_cache"]["entries"] == 10000' <"$work/cache.json"
container=$(docker run -d --network none "$tag")
for _ in 1 2 3 4 5 6 7 8 9 10; do
    if docker exec "$container" ympt config check --offline --json 2>/dev/null; then break; fi
    sleep 1
done
docker cp "$container:/root/.ympt/config.yaml" "$work/config.yaml"
cmp examples/config.yaml "$work/config.yaml"
docker exec "$container" ympt config check --offline --json
if docker exec "$container" ympt daemon --health --quiet 2>/dev/null; then
    echo 'Empty template should remain in standby' >&2
    exit 1
fi
docker stats --no-stream --format '{{.MemUsage}}' "$container"
docker stop --time 10 "$container" >/dev/null
test "$(docker inspect -f '{{.State.ExitCode}}' "$container")" = 0
if [ -n "${YMPT_IMAGE_ARCHIVE:-}" ]; then
    docker save "$tag" >"$YMPT_IMAGE_ARCHIVE"
fi
