#!/usr/bin/env bash
# Start a standalone, local Workboard. Does not install software or a service.
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: bash scripts/quickstart.sh [--start] [--db ABSOLUTE_PATH]

Without --start, print the local setup plan without creating files or
starting a service. With --start, prepare a missing board and run it in the
foreground at http://127.0.0.1:7878. Stop it with Ctrl-C.

Requires soulsteads-workboard with the setup command on PATH. To use an
existing candidate binary, set WORKBOARD_BIN to its absolute path.
Starts an existing regular database without creating a second agent or key.
Fresh setup requires a private interactive terminal to show the one-time key.
HELP
}

binary=${WORKBOARD_BIN:-soulsteads-workboard}
default_db=${XDG_DATA_HOME:-${HOME:?Set HOME or XDG_DATA_HOME}/.local/share}/soulsteads-workboard/workboard.sqlite3
database=$default_db
start=false
while (( $# )); do
    case $1 in
        --start) start=true; shift ;;
        --db)
            [[ $# -ge 2 && -n $2 ]] || { printf '%s\n' '--db requires a path.' >&2; exit 2; }
            database=$2; shift 2 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done
[[ $database == /* && $database != */ ]] || { printf '%s\n' '--db requires an absolute file path.' >&2; exit 2; }

if ! $start; then
    printf 'Workboard binary: %s\nDatabase: %s\nLocal URL: http://127.0.0.1:7878\nNo files changed. Rerun with --start to continue.\n' "$binary" "$database"
    exit 0
fi
if ! command -v "$binary" >/dev/null 2>&1 || ! "$binary" setup --help >/dev/null 2>&1; then
    printf '%s\n' 'Install a Workboard build with the setup command (v0.4.0 does not have it).' >&2
    exit 1
fi
if [[ -L $database || ( -e $database && ! -f $database ) ]]; then
    printf '%s\n' 'Use a regular database path, not a symlink or directory.' >&2
    exit 1
fi

if [[ ! -f $database ]]; then
    if [[ -n ${CI:-} || ! -t 1 ]]; then
        printf '%s\n' 'Fresh setup needs a private interactive terminal; no database or key created.' >&2
        exit 1
    fi
    # Never log a key to redirected output or print it when shell tracing is on.
    set +x
    if ! { exec 3>/dev/tty; } 2>/dev/null; then
        printf '%s\n' 'No controlling terminal; no database or key created.' >&2
        exit 1
    fi
    if [[ -n ${WORKBOARD_API_KEY+x} ]]; then
        printf '%s\n' 'Unset WORKBOARD_API_KEY before running fresh local setup.' >&2
        exit 1
    fi
    umask 077
    if [[ $database == "$default_db" ]]; then
        mkdir -p -- "${database%/*}"
    fi
    if ! setup_output=$("$binary" --db "$database" setup); then
        printf '%s\n' "Setup failed. Check that you own the database's parent directory and it exists." >&2
        exit 1
    fi
    if [[ $setup_output == *'"created":true'* ]]; then
        printf '\nSave this one-time browser key privately (api_key):\n%s\n\n' "$setup_output" >&3
    fi
    unset setup_output
    exec 3>&-
fi

printf '%s\n' 'Open http://127.0.0.1:7878 and enter your Workboard key. Stop with Ctrl-C.' >&2
exec "$binary" --db "$database" web --listen 127.0.0.1:7878
