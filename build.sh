#!/usr/bin/env bash
# Build the ordinary native binary from this trusted source checkout.
set -euo pipefail
repo_root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
source "$repo_root/vendor/soulsteads-build/build-common.sh"
platform_build_parse "$@"
if [ "$PLATFORM_BUILD_HELP" = 1 ]; then
  printf '%s\n' 'Usage: ./build.sh [--install-dir PATH] [--help]' \
    'Build the normal soulsteads-workboard release using the existing Cargo cache.' \
    'Install only when --install-dir is supplied; refuse a different existing file.'
  exit 0
fi
cd -- "$repo_root"
platform_build_cargo_binary 'soulsteads-workboard'
