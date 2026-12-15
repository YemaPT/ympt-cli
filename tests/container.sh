#!/bin/sh
# Smoke-test the release image without pulling a base image or contacting a site.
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
sed -n '/^FROM scratch/,$p' Dockerfile | sed 's|COPY --from=build /ympt|COPY ympt|' >"$work/Dockerfile"
cp "$binary" "$work/ympt"
chmod +x "$work/ympt"
docker build -t "$tag" "$work"
size=$(docker image inspect --format '{{.Size}}' "$tag")
printf 'Image size %s bytes\n' "$size"
test "$size" -lt 10000000
docker run --rm --network none "$tag" --version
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
