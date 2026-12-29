#!/usr/bin/env bash
# Trusted fresh Git checkout only; packaged sources use the ordinary web tests.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
PLATFORM_COMMIT=cf856c40882b6c1ef34a207733b09c1fd5e8143b
MANIFEST_SHA256=c753b13015fee0c5fa8bb3dd07cc732a1aac79881c85cec0aaf05638df548748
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

# Source-only generator: soulsteads-platform 147755eab640fb8271acab05cb8f6dd97f81062c.
# Reproduce with tooling/installer/generate_dynamic.py workboard at that revision.
installer_digest=$(awk '
    /^# BEGIN PLATFORM GENERATED RELEASE INSTALLER$/{if(++starts!=1) exit 1; active=1;next}
    /^# END PLATFORM GENERATED RELEASE INSTALLER$/{if(!active||++ends!=1) exit 1; active=0;next}
    active{print}
    END{if(starts!=1||ends!=1||active) exit 1}
' install.sh | shasum -a 256)
[[ ${installer_digest%% *} == a3daacab854edcb0c103924928ab70bf8d7d22166aeab0a73abb2af9bc89ce7b ]]
