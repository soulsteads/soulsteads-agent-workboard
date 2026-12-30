#!/usr/bin/env bash
# Build-time staging only; no installation, service activation or runtime fetch.
set -euo pipefail
root=$1
stage=$2
pin=bf6b3bf2d03a20d4baf46639e096d5c1d1830c38
digest=3d1c67aee435ac458e8404fcc244fb41de0ea42264dc6ee0b660d94428331693
[[ -d $stage && ! -L $stage && -O $stage && $(stat -c '%a' "$stage") == 700     && $(cd -P -- "$stage" && pwd -P) == "$stage" ]] ||
    { echo 'Expected a private physical staging directory.' >&2; exit 1; }
git -C "$root" diff --quiet HEAD -- || { echo 'Native desktop build requires a clean tracked Git checkout.' >&2; exit 1; }
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_TERMINAL_PROMPT=0 GIT_ALLOW_PROTOCOL=https
umask 077
mkdir "$stage/platform-git"
git -C "$stage/platform-git" init --quiet
git -C "$stage/platform-git" -c credential.helper= fetch --quiet --depth=1 --no-tags \
    https://github.com/soulsteads/soulsteads-platform.git "$pin"
[[ $(git -C "$stage/platform-git" rev-parse FETCH_HEAD) == "$pin" ]]
git -C "$stage/platform-git" -c tar.umask=0002 archive --format=tar "$pin" > "$stage/platform-source.tar"
printf '%s  %s\n' "$digest" "$stage/platform-source.tar" | sha256sum -c -
# Only the independently verified archive supplies the reviewed common stage.
[[ ! -e $stage/stage_consumer.sh && ! -L $stage/stage_consumer.sh ]]
tar -xOf "$stage/platform-source.tar" desktop/stage_consumer.sh > "$stage/stage_consumer.sh"
bash "$stage/stage_consumer.sh" "$root" "$stage" workboard "$pin" "$digest"
