#!/usr/bin/env bash
# Trusted fresh Git checkout only; packaged sources use the ordinary web tests.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
PLATFORM_COMMIT=d5090c7cf9cbea907939553af2f1ae9a353a8327
MANIFEST_SHA256=97dbcee510a90fb89f311dcb8e1a2e4272cf6adbb4dd7bedcade3f645ae403ce
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null
export GIT_TERMINAL_PROMPT=0 GIT_ALLOW_PROTOCOL=https
[[ "$PLATFORM_COMMIT" =~ ^[0-9a-f]{40}$ ]]
[[ -f .gitmodules && ! -L .gitmodules && ! -L platform ]]
modules=$(git rev-parse HEAD:.gitmodules)
[[ "$(git ls-tree HEAD -- .gitmodules)" == "100644 blob $modules"$'\t.gitmodules' ]]
[[ "$(git ls-files --stage -- .gitmodules)" == "100644 $modules 0"$'\t.gitmodules' ]]
[[ "$(git hash-object --no-filters .gitmodules)" == "$modules" ]]
git config --no-includes --blob HEAD:.gitmodules -z --list |
  cmp -s - <(printf '%s\0' $'submodule.platform.path\nplatform' \
    $'submodule.platform.url\nhttps://github.com/soulsteads/soulsteads-platform')
[[ "$(git ls-tree HEAD -- platform)" == "160000 commit $PLATFORM_COMMIT"$'\tplatform' ]]
[[ "$(git ls-files --stage -- platform)" == "160000 $PLATFORM_COMMIT 0"$'\tplatform' ]]
# Never fetch from an inherited local submodule URL or a reused checkout.
if git config --local --get-all submodule.platform.url >/dev/null || [[ -e platform/.git ]]; then
  exit 1
fi
git -c submodule.recurse=false -c credential.helper= submodule update --init --checkout -- platform
python3 -B platform/tooling/component_bundle.py verify-consumer \
  --consumer . \
  --bundle web/platform-ui \
  --commit "$PLATFORM_COMMIT" \
  --component ui-theme \
  --component rust-database --component rust-strict-json --component rust-product-settings \
  --component rust-config-store --component rust-config-sqlite --component rust-config-postgres \
  --component rust-config-cli --component rust-config-reviews \
  --component ui-config-storage --component ui-config-storage-css \
  --component rust-local-registration \
  --component rust-product-app \
  --component rust-user-layout \
  --component rust-loopback-cookie \
  --component rust-user-service --component rust-private-service \
  --component rust-service-control \
  --component rust-systemd-literal \
  --component rust-service-systemd \
  --component rust-service-launchd \
  --manifest-sha256 "$MANIFEST_SHA256"
