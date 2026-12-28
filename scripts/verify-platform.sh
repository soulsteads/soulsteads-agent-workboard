#!/usr/bin/env bash
# Trusted fresh Git checkout only; packaged sources use the ordinary web tests.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
PLATFORM_COMMIT=97401055e9d67fb5f1f304e7b2b3f0b4ff388663
MANIFEST_SHA256=4de6ce56105d43bef052f11d77c22e3e2d4e5c07bbcf99d3877f54cd2de7a8dc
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

# The developer build bundle retains its own independently reviewed source pin.
(cd vendor && printf '%s  %s\n' 63f909549c59d375affb37ab40a3cf3dc72198af565256afda91589af4079866 soulsteads-build.sha256 | shasum -a 256 -c)
(cd vendor && shasum -a 256 -c soulsteads-build.sha256)

# Source-only generator: soulsteads-platform 6edede4fd00142fd32e5d8b4e873924d2ae2b02e.
# Reproduce with tooling/installer/generate_dynamic.py workboard at that revision.
installer_digest=$(awk '
    /^# BEGIN PLATFORM GENERATED RELEASE INSTALLER$/{if(++starts!=1) exit 1; active=1;next}
    /^# END PLATFORM GENERATED RELEASE INSTALLER$/{if(!active||++ends!=1) exit 1; active=0;next}
    active{print}
    END{if(starts!=1||ends!=1||active) exit 1}
' install.sh | shasum -a 256)
[[ ${installer_digest%% *} == 8825466768b2a358a1c9b9e65689e2245f6137ec042d3c8d3a2fcce7a93b8c6f ]]
