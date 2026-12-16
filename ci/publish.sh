#!/usr/bin/env bash
# Invoked only after every target has passed its smoke tests.
set -euo pipefail
tag="v$VERSION"
image="ghcr.io/${GITHUB_REPOSITORY,,}"
if [[ "$GITHUB_REF_NAME" == main ]]; then
  [[ "$CHANNEL" == stable && "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
  test "${GITHUB_REF_PROTECTED:-}" = true
  test -n "${YMPT_MINISIGN_PUBLIC_KEY:-}"
  test -n "${YMPT_MINISIGN_PRIVATE_KEY:-}"
  flags=()
  latest=true
  aliases=(latest "${VERSION%.*}" "${VERSION%%.*}")
else
  [[ "$CHANNEL" =~ ^[a-z0-9-]+$ && "$CHANNEL" != stable && "$CHANNEL" != latest ]]
  [[ "$VERSION" == *-"$CHANNEL"."$GITHUB_RUN_NUMBER".g"${GITHUB_SHA:0:7}" ]]
  flags=(--prerelease)
  latest=false
  aliases=("$CHANNEL")
fi

if git rev-parse --verify --quiet "refs/tags/$tag" >/dev/null; then
  test "$(git rev-list -1 "$tag")" = "$GITHUB_SHA"
fi
python3 ci/package.py >dist/assets
python3 ci/release_notes.py
cd dist
mapfile -t files <assets
metadata=(--title "$(cat title)" --notes-file notes.md)
extra=()
if [[ "$latest" == true ]]; then
  test "$GITHUB_REF_PROTECTED" = true
  test -n "${YMPT_MINISIGN_PRIVATE_KEY:-}"
  printf '# ympt %s\n' "$tag" >SHA256SUMS
  sha256sum "${files[@]}" >>SHA256SUMS
  (
    umask 077
    key=$(mktemp)
    trap 'rm -f "$key"' EXIT
    printf '%s\n' "$YMPT_MINISIGN_PRIVATE_KEY" >"$key"
    unset YMPT_MINISIGN_PRIVATE_KEY
    minisign -S -s "$key" -m SHA256SUMS -t "ympt $tag" </dev/null
    minisign -Vm SHA256SUMS -P "$YMPT_MINISIGN_PUBLIC_KEY"
  )
  extra=(SHA256SUMS.minisig)
else
  test -z "${YMPT_MINISIGN_PRIVATE_KEY:-}"
  sha256sum "${files[@]}" > SHA256SUMS
fi
unset YMPT_MINISIGN_PRIVATE_KEY
sha256sum -c SHA256SUMS
# Keep a draft tied to this exact commit for retries. Never replace a published asset.
if existing=$(gh release view "$tag" --json isDraft,targetCommitish); then
  jq -e --arg sha "$GITHUB_SHA" '.isDraft and .targetCommitish == $sha' <<<"$existing"
else
  gh release create "$tag" --draft --target "$GITHUB_SHA" "${metadata[@]}" "${flags[@]}"
fi
gh release upload "$tag" --clobber SHA256SUMS "${extra[@]}" "${files[@]}"

mkdir -p image
install -m755 ympt-linux-x64 image/amd64
install -m755 ympt-linux-arm64 image/arm64
# Build timezone data natively. The target stages only copy prebuilt files.
# shellcheck disable=SC2016
sed -n '/^FROM alpine:.* AS runtime/,$p' ../Dockerfile | sed 's|^FROM alpine:|FROM --platform=$BUILDPLATFORM alpine:|; s|COPY --from=build /ympt|ARG TARGETARCH\nCOPY ${TARGETARCH}|' > image/Dockerfile
printf '%s' "$GH_TOKEN" | docker login ghcr.io -u "$GITHUB_ACTOR" --password-stdin
docker buildx create --driver docker-container --use
docker buildx build --platform linux/amd64,linux/arm64 --push -t "$image:$VERSION" \
  --label "org.opencontainers.image.source=$GITHUB_SERVER_URL/$GITHUB_REPOSITORY" \
  --label "org.opencontainers.image.revision=$GITHUB_SHA" image
tags=()
for alias in "${aliases[@]}"; do tags+=(-t "$image:$alias"); done
docker buildx imagetools create "${tags[@]}" "$image:$VERSION"
gh release edit "$tag" --draft=false --latest="$latest" "${metadata[@]}"
