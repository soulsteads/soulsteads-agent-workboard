#!/usr/bin/env bash
# Install the published CLI, or explicitly start a local Workboard.
# Keep the invocation at EOF so a truncated stream cannot act mid-script.
workboard_bootstrap() (
set -euo pipefail

usage() {
    cat <<'HELP'
Usage: bash install.sh [--dry-run]
       bash install.sh [--plan | --start | --install-service] [--db ABSOLUTE_PATH]
                       [--port NUMBER | --web-settings ABSOLUTE_PATH]

Without arguments, install the pinned published CLI without creating a board
or starting a service. Use --dry-run to preview that installation.
Use --plan for the local setup plan without writes. With --start, prepare a missing board and run it in the
foreground at http://127.0.0.1:7878. Stop it with Ctrl-C.
Use --port to choose a different loopback port (1024-65535), or use
--web-settings with a Workboard listener settings file.
With --install-service, install and start a loopback-only systemd user service.
New Linuxbrew service installs use a private executable when supported.
This needs an existing Linux user session with systemd; no sudo or linger.

Uses a Workboard binary with setup when available. Otherwise, supported Linux
x86-64 hosts download the checksum-pinned Workboard v0.4.0 archive.
Set WORKBOARD_BIN to use a specific local binary instead.
Starts an existing regular database without creating a second agent or key.
Fresh setup requires a private interactive terminal to show the one-time key.
HELP
}

binary=${WORKBOARD_BIN:-soulsteads-workboard}
[[ ${HOME:-} == /* ]] || { printf '%s\n' 'HOME must be an absolute path.' >&2; exit 2; }
default_db=$HOME/.soulsteads/workboard/workboard.sqlite3
database=${WORKBOARD_DB:-$default_db}
implicit_default=true
[[ -z ${WORKBOARD_DB:-} ]] || implicit_default=false
mode=plan
mode_selected=false
port=7878
custom_port=false
web_settings=
service_args=()
while (( $# )); do
    case $1 in
        --plan|--start|--install-service)
            [[ $mode_selected == false ]] || { printf '%s\n' 'Choose just one setup mode.' >&2; exit 2; }
            mode_selected=true
            [[ $1 == --plan ]] || mode=$1
            shift ;;
        --db)
            [[ $# -ge 2 && -n $2 ]] || { printf '%s\n' '--db requires a path.' >&2; exit 2; }
            database=$2; implicit_default=false; shift 2 ;;
        --port)
            if [[ -n $web_settings || $custom_port == true || ! ${2:-} =~ ^[1-9][0-9]{3,4}$ ]] || (( $2 < 1024 || $2 > 65535 )); then
                printf '%s\n' 'Choose one --port between 1024 and 65535 or use --web-settings.' >&2
                exit 2
            fi
            port=$2; custom_port=true; shift 2 ;;
        --web-settings)
            if [[ -n $web_settings || $custom_port == true || ${2:-} != /* || ${2:-} == */ ]]; then
                printf '%s\n' 'Choose one absolute --web-settings file or use --port.' >&2
                exit 2
            fi
            web_settings=$2; shift 2 ;;
        --help|-h) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done
[[ $database == /* && $database != */ ]] || { printf '%s\n' '--db requires an absolute file path.' >&2; exit 2; }

if [[ $mode == plan ]]; then
    printf 'Workboard binary: %s\nDatabase: %s\n' "$binary" "$database"
    if [[ -n $web_settings ]]; then
        printf 'Local listener settings: %s\n' "$web_settings"
    else
        printf 'Local URL: http://127.0.0.1:%s\n' "$port"
    fi
    printf 'No files changed. Rerun with --start to continue.\n'
    exit 0
fi
if [[ $mode == --install-service ]]; then
    if [[ $(uname -s) != Linux || $EUID == 0 ]] || ! command -v curl >/dev/null ||
       ! command -v systemctl >/dev/null || ! systemctl --user show-environment >/dev/null 2>&1; then
        printf '%s\n' 'A working non-root systemd user session is required. Nothing was installed. Use --start for foreground mode.' >&2
        exit 1
    fi
    for tool in awk od readlink; do
        command -v "$tool" >/dev/null || { printf 'Missing prerequisite: %s\n' "$tool" >&2; exit 1; }
    done
fi
archive_sha=11ad6b5d20bab68dd1f85ad1dba4a89c2d376a16102b830deaa69f59e1ad02f4
binary_sha=f8f3c75a44dd6f7c22f9b5c1fbaa04adedfe91655ed32fd2ded63a4cd4bc98bf
archive_name=soulsteads-agent-workboard-linux-x86_64
archive_url="https://github.com/soulsteads/soulsteads-agent-workboard/releases/download/v0.4.0/$archive_name.tar.gz"
download_dir=
setup_dir=
bin_stage=
cleanup() {
    [[ -z $download_dir ]] || rm -rf -- "$download_dir"
    [[ -z $setup_dir ]] || rm -rf -- "$setup_dir"
    [[ -z $bin_stage ]] || rm -rf -- "$bin_stage"
}
trap cleanup EXIT

same_digest() {
    local result
    result=$(sha256sum -- "$1") || return
    [[ ${result%% *} == "$2" ]]
}

download_release() {
    local cache archive machine glibc major minor command bin
    machine=$(uname -sm)
    glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null || true)
    if [[ $machine != "Linux x86_64" || ! $glibc =~ ^glibc\ ([0-9]+)\.([0-9]+)$ ]]; then
        printf '%s\n' 'Automatic download requires Linux x86-64 with glibc 2.34+; install a compatible Workboard binary yourself.' >&2
        return 1
    fi
    major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]}
    if (( major < 2 || (major == 2 && minor < 34) )); then
        printf '%s\n' 'The prebuilt Workboard package needs glibc 2.34+.' >&2
        return 1
    fi
    for command in curl sha256sum tar mktemp ln install; do
        command -v "$command" >/dev/null || { printf 'Missing prerequisite: %s\n' "$command" >&2; return 1; }
    done
    umask 077
    cache=${XDG_CACHE_HOME:-$HOME/.cache}/soulsteads-workboard
    [[ $cache == /* ]] || { printf '%s\n' 'Use an absolute XDG_CACHE_HOME.' >&2; return 1; }
    mkdir -p -- "$cache"
    if [[ -L $cache || ! -O $cache || $(stat -c '%a' -- "$cache") != 700 ]]; then
        printf '%s\n' 'Workboard needs a private, user-owned cache directory (mode 0700).' >&2
        return 1
    fi
    bin="$HOME/.soulsteads/bin"
    check_default_home
    prepare_private_dir "$HOME/.soulsteads"
    prepare_private_dir "$bin"
    binary="$bin/soulsteads-workboard-v0.4.0-linux-x86_64"
    archive="$cache/$archive_name-v0.4.0.tar.gz"
    if [[ -f $binary && ! -L $binary && -x $binary ]] && same_digest "$binary" "$binary_sha"; then
        return 0
    fi
    [[ ! -e $binary && ! -L $binary ]] || { printf '%s\n' 'Existing Workboard binary failed verification; move it aside before retrying.' >&2; return 1; }
    download_dir=$(mktemp -d "$cache/.download.XXXXXXXX")
    curl --proto '=https' --proto-redir '=https' -fsSL --connect-timeout 15 --max-time 120 "$archive_url" -o "$download_dir/release.tar.gz"
    same_digest "$download_dir/release.tar.gz" "$archive_sha" || { printf '%s\n' 'Workboard archive checksum mismatch; nothing installed.' >&2; return 1; }
    tar -xOzf "$download_dir/release.tar.gz" "$archive_name/soulsteads-workboard" >"$download_dir/workboard"
    same_digest "$download_dir/workboard" "$binary_sha" || { printf '%s\n' 'Workboard binary checksum mismatch; nothing installed.' >&2; return 1; }
    chmod 700 -- "$download_dir/workboard"
    # Keep the verified archive (including license notices) as a sibling.
    if ! ln -T -- "$download_dir/release.tar.gz" "$archive"; then
        [[ -f $archive && ! -L $archive ]] && same_digest "$archive" "$archive_sha" || return 1
    fi
    # Stage in the bin filesystem, then hard-link without overwriting.
    bin_stage=$(mktemp -d "$bin/.workboard-install.XXXXXXXX")
    install -m 700 -- "$download_dir/workboard" "$bin_stage/workboard"
    if ! ln -T -- "$bin_stage/workboard" "$binary"; then
        [[ -f $binary && ! -L $binary && -x $binary ]] && same_digest "$binary" "$binary_sha" || return 1
    fi
    rm -rf -- "$bin_stage"
    bin_stage=
}

resolve_binary() {
    local resolved
    if [[ -z ${WORKBOARD_BIN+x} && -f $HOME/.soulsteads/bin/soulsteads-workboard && ! -L $HOME/.soulsteads/bin/soulsteads-workboard && -x $HOME/.soulsteads/bin/soulsteads-workboard ]]; then
        check_default_home
        check_private_dir "$HOME/.soulsteads"
        check_private_dir "$HOME/.soulsteads/bin"
        binary="$HOME/.soulsteads/bin/soulsteads-workboard"
    fi
    if resolved=$(command -v "$binary" 2>/dev/null) && "$resolved" setup --help >/dev/null 2>&1; then
        binary=$resolved
        legacy=false
        # New source binaries retain the private default policy both now and
        # on later unit starts. Older pinned releases need an explicit path.
        if $implicit_default && [[ $("$binary" --help) == *--private-default-db* ]]; then
            db_args+=(--private-default-db)
        fi
        return
    fi
    if [[ -n ${WORKBOARD_BIN+x} ]]; then
        printf '%s\n' 'WORKBOARD_BIN must select a local binary with the setup command.' >&2
        return 1
    fi
    download_release
    legacy=true
}

legacy_setup() {
    local staged output
    staged=$setup_dir/board.sqlite3
    "$binary" --db "$staged" --actor local-owner run '{"op":"agent_register","id":"local-owner","name":"Local owner"}' >/dev/null || return
    "$binary" --db "$staged" --actor local-owner run '{"op":"project_create","key":"LOCAL","name":"Local workboard"}' >/dev/null || return
    output=$("$binary" --db "$staged" --actor local-owner run '{"op":"api_key_create","agent":"local-owner","label":"Local browser setup"}') || return
    [[ ! -e $staged-wal && ! -e $staged-shm && ! -e $staged-journal && $output == *'"api_key":'* ]] || return 1
    if ln -T -- "$staged" "$database" 2>/dev/null; then
        printf '%s\n' "$output"
    elif [[ -f $database && ! -L $database ]]; then
        return 0
    else
        return 1
    fi
}

check_private_dir() {
    local directory=$1 mode
    [[ -d $directory && ! -L $directory && -O $directory ]] ||
        { printf '%s\n' 'Workboard needs private, user-owned default directories (mode 0700).' >&2; return 1; }
    if mode=$(stat -c '%a' -- "$directory" 2>/dev/null); then
        :
    else
        mode=$(stat -f '%Lp' "$directory") || return 1
    fi
    [[ $mode == 700 ]] ||
        { printf '%s\n' 'Workboard needs private default directories (mode 0700).' >&2; return 1; }
}

check_default_database() {
    local mode
    [[ -f $database && ! -L $database && -O $database ]] ||
        { printf '%s\n' 'Default Workboard database must be a private regular file owned by the user.' >&2; return 1; }
    if mode=$(stat -c '%a' -- "$database" 2>/dev/null); then :; else mode=$(stat -f '%Lp' "$database") || return 1; fi
    [[ $mode =~ ^[0-7]{1,4}$ ]] && (( (8#$mode & 0077) == 0 )) ||
        { printf '%s\n' 'Default Workboard database must be a private regular file owned by the user.' >&2; return 1; }
}

check_default_home() {
    local mode
    [[ $EUID != 0 && -d $HOME && ! -L $HOME && -O $HOME ]] ||
        { printf '%s\n' 'Use a private user HOME for default paths; system operation needs an explicit --db.' >&2; return 1; }
    if mode=$(stat -c '%a' -- "$HOME" 2>/dev/null); then :; else mode=$(stat -f '%Lp' "$HOME") || return 1; fi
    [[ $mode =~ ^[0-7]{1,4}$ ]] && (( (8#$mode & 0022) == 0 )) ||
        { printf '%s\n' 'HOME must not be group/world-writable.' >&2; return 1; }
}

prepare_private_dir() {
    local directory=$1
    [[ ! -L $directory ]] || { printf '%s\n' 'Unsafe default Workboard directory: symbolic link.' >&2; return 1; }
    if [[ ! -e $directory ]]; then
        mkdir -m 700 -- "$directory"
    fi
    check_private_dir "$directory"
}

if [[ -L $database || ( -e $database && ! -f $database ) ]]; then
    printf '%s\n' 'Use a regular database path, not a symlink or directory.' >&2
    exit 1
fi

db_args=(--db "$database")
resolve_listener() {
    local address
    if [[ -n $web_settings ]]; then
        service_args=(--web-settings "$web_settings")
        if ! address=$("$binary" web "${service_args[@]}" --print-listen) ||
           [[ ! $address =~ ^127\.0\.0\.1:([1-9][0-9]{3,4})$ ]]; then
            printf '%s\n' 'Cannot read the Workboard listener. Check the JSON file and use a local binary with web --print-listen.' >&2
            return 1
        fi
        port=${address##*:}
        (( port >= 1024 && port <= 65535 )) || return 1
        web_args=("${service_args[@]}")
    else
        web_args=(--listen "127.0.0.1:$port")
        if $custom_port && [[ $mode == --install-service && $port != 7878 ]]; then
            if [[ $("$binary" service install --help) != *--port* ]]; then
                printf '%s\n' 'Custom service ports require a local Workboard binary with service install --port. Use --start for foreground mode.' >&2
                return 1
            fi
            service_args=(--port "$port")
        fi
    fi
}
check_service_unit() {
    local expected
    private_service=false
    unit=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user/soulsteads-workboard.service
    [[ $unit == /* ]] || { printf '%s\n' 'Use an absolute XDG_CONFIG_HOME.' >&2; return 1; }
    if [[ -e $unit || -L $unit ]]; then
        expected=$("$binary" "${db_args[@]}" --actor local-owner service install --user "${service_args[@]}" --dry-run) || return
        if [[ ! -f $unit || -L $unit || $(cat -- "$unit") != "$expected" ]]; then
            printf '%s\n' 'Existing Workboard service differs from the requested configuration; refusing to replace it.' >&2
            return 1
        fi
        # A package upgrade can change the CLI digest while leaving the
        # verified service on its original copy. Inspect only the executable
        # token so an unrelated database argument cannot select this mode.
        local private_start='ExecStart="([^"\\]|\\.)*/\.soulsteads/services/soulsteads-workboard/'
        if [[ $expected =~ $private_start ]]; then
            private_service=true
        fi
        create_unit=false
    else
        create_unit=true
        # Existing definitions retain their reviewed executable. Only opt a
        # new service into a private copy when the CLI supports it.
        local keg='^/home/linuxbrew/\.linuxbrew/Cellar/soulsteads-agent-workboard/[0-9][a-zA-Z0-9._+-]*/bin/soulsteads-workboard$'
        if [[ $(readlink -f -- "$binary") =~ $keg &&
              $("$binary" service install --help) == *--private-executable* ]]; then
            private_service=true
            service_args+=(--private-executable)
        fi
    fi
}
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
    if $implicit_default; then
        check_default_home
        prepare_private_dir "$HOME/.soulsteads"
        prepare_private_dir "${database%/*}"
    fi
    resolve_binary
    resolve_listener
    if [[ $mode == --install-service ]]; then check_service_unit; fi
    if $legacy; then
        setup_dir=$(mktemp -d "${database%/*}/.workboard-setup.XXXXXXXX")
        setup=(legacy_setup)
    else
        setup=("$binary" "${db_args[@]}" setup)
    fi
    if ! setup_output=$("${setup[@]}"); then
        printf '%s\n' "Setup failed. Check that you own the database's parent directory and it exists." >&2
        exit 1
    fi
    if [[ $setup_output == *'"api_key":'* ]]; then
        printf '\nSave this one-time browser key privately (api_key):\n%s\n\n' "$setup_output" >&3
    fi
    unset setup_output
    exec 3>&-
else
    if $implicit_default; then
        check_default_home
        check_private_dir "$HOME/.soulsteads"
        check_private_dir "${database%/*}"
        check_default_database
    fi
    resolve_binary
    resolve_listener
    if [[ $mode == --install-service ]]; then check_service_unit; fi
fi

if $implicit_default; then
    check_default_home
    check_private_dir "$HOME/.soulsteads"
    check_private_dir "${database%/*}"
    check_default_database
fi

# Type=simple can be active before bind(). Read the listening socket inode
# from Linux procfs and require that it belongs to this unit's main process.
# procfs prints IPv4 addresses in native byte order.
service_owns_listener() {
    local pid inodes fd target
    pid=$(systemctl --user show --property=MainPID --value soulsteads-workboard.service) || return 1
    [[ $pid =~ ^[1-9][0-9]*$ ]] || return 1
    inodes=$(awk -v address="$listen_address" '
        toupper($2) == address && $4 == "0A" && $10 ~ /^[1-9][0-9]*$/ { print $10 }
    ' "/proc/$pid/net/tcp" 2>/dev/null) || return 1
    [[ -n $inodes ]] || return 1
    for fd in "/proc/$pid/fd/"*; do
        target=$(readlink -- "$fd" 2>/dev/null) || continue
        if [[ $target =~ ^socket:\[([0-9]+)\]$ ]] &&
           [[ $'\n'$inodes$'\n' == *$'\n'"${BASH_REMATCH[1]}"$'\n'* ]]; then
            return 0
        fi
    done
    return 1
}

cleanup
trap - EXIT
if [[ $mode == --install-service ]]; then
    read -r listen_address < <(printf '\177\000\000\001' | od -An -tx4)
    printf -v listen_address '%s:%04X' "${listen_address^^}" "$port"
    umask 077
    if $create_unit; then
        "$binary" "${db_args[@]}" --actor local-owner service install --user "${service_args[@]}" >/dev/null
    fi
    # Private deployments must also pass the controller's locked unit,
    # executable and drop-in checks for every change.
    service_action() {
        if $private_service; then
            "$binary" service "$1"
        else
            systemctl --user "$1" soulsteads-workboard.service
        fi
    }
    systemctl --user daemon-reload
    service_start_failed() {
        # Cancel restart attempts only for a unit this invocation created.
        # Keep the database and unit so setup can be retried without a new key.
        if $create_unit; then
            service_action stop ||
                printf '%s\n' 'Could not stop the new Workboard service.' >&2
        fi
        printf 'Could not confirm the Workboard service is listening on 127.0.0.1:%s. Check that the port is free and run systemctl --user status soulsteads-workboard.service\n' "$port" >&2
        exit 1
    }
    if ! service_action start; then
        service_start_failed
    fi
    for (( attempt=0; attempt<30; attempt++ )); do
        if systemctl --user is-active --quiet soulsteads-workboard.service &&
           service_owns_listener &&
           curl --noproxy '*' -fsS --max-time 1 "http://127.0.0.1:$port/" >/dev/null 2>&1 &&
           service_owns_listener; then
            service_action enable
            printf 'Workboard is ready: http://127.0.0.1:%s\n' "$port"
            printf '%s\n' 'Sign in with the browser key shown on fresh setup (or your existing key).'
            exit 0
        fi
        sleep .2
    done
    service_start_failed
fi
printf 'Starting Workboard on http://127.0.0.1:%s. Wait for the server to start before signing in. Stop with Ctrl-C.\n' "$port" >&2
exec "$binary" "${db_args[@]}" web "${web_args[@]}"
)

# Published release installation remains separate from setup and service actions.
workboard_release() (
set -euo pipefail

die() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

dry_run=0
case $#:${1:-} in
  0:) ;;
  1:--dry-run) dry_run=1 ;;
  1:--help|1:-h)
    printf '%s\n' 'Usage: bash install.sh [--dry-run]' \
      'Install the published CLI only. Does not configure or start the product.'
    exit 0
    ;;
  *) die 'Unknown arguments. See --help.' ;;
esac

os=$(uname -s) || die 'Could not detect the operating system.'
arch=$(uname -m) || die 'Could not detect the CPU architecture.'
case "$os:$arch" in
  Linux:x86_64) host=linux-x86_64;;
  Linux:aarch64|Linux:arm64) host=linux-aarch64;;
  Darwin:arm64) host=macos-arm64;;
  Darwin:x86_64) host=macos-x86_64;;
  *) host=unknown;;
esac
case $host in
  linux-x86_64)
    asset=soulsteads-agent-workboard-linux-x86_64.tar.gz
    digest=24df7ab7f52292b6a3bcff2b7483242bde33898a4f176368b05e63d3fe688a01
    min_glibc=2.39
    member=soulsteads-agent-workboard-linux-x86_64/soulsteads-workboard
    ;;
  linux-aarch64)
    asset=soulsteads-agent-workboard-linux-aarch64.tar.gz
    digest=37040782860d1331c3d303fac9b14ec9f10213a7c7238e887b7f23667b079f29
    min_glibc=2.39
    member=soulsteads-agent-workboard-linux-aarch64/soulsteads-workboard
    ;;
  macos-arm64)
    asset=soulsteads-agent-workboard-macos-arm64.tar.gz
    digest=14fba49a71b105f22e1d463729223a7c6268f66ba9bcb7230524f629b58aa475
    min_glibc=-
    member=soulsteads-agent-workboard-macos-arm64/soulsteads-workboard
    ;;
  macos-x86_64)
    asset=soulsteads-agent-workboard-macos-x86_64.tar.gz
    digest=e219faeae4957116049c04920d265d732bcc21bea8a58e272c4b59dd1a34ee1d
    min_glibc=-
    member=soulsteads-agent-workboard-macos-x86_64/soulsteads-workboard
    ;;
  *) die "No prebuilt archive for $os $arch." ;;
esac
tag=v0.5.0
repo=soulsteads-agent-workboard
name=soulsteads-workboard
base="https://github.com/soulsteads/$repo"
url="$base/releases/download/$tag/$asset"
setup="$base/blob/$tag/docs/native-releases.md"
[[ ${HOME:-} == /* ]] || die 'HOME must be an absolute path.'
bin_dir=${SOULSTEADS_BIN_DIR:-$HOME/.soulsteads/bin}
bin_dir=${bin_dir%/}
[[ $bin_dir == /* && $bin_dir != / ]] || die 'SOULSTEADS_BIN_DIR must be an absolute user-owned directory, not /.'

if [[ $dry_run == 1 ]]; then
  printf '%s %s\nArchive: %s\nSHA-256: %s\nInstall path: %s/%s\n' "$name" "$tag" "$url" "$digest" "$bin_dir" "$name"
  exit 0
fi

require() { command -v "$1" >/dev/null || die "Missing $1. Setup guide: $setup"; }

[[ $EUID != 0 ]] || die 'Run as your normal user, not root or sudo.'
require stat
if stat -c '%u %a %d:%i' / >/dev/null 2>&1; then
  stat_args=(-c '%u %a %d:%i')
else
  stat_args=(-f '%u %Lp %d:%i')
fi

# Trust only this user and root in the install path. No other account may
# replace a path component. This is not isolation from the installing UID.
install_directory() {
  local path=$1 action=${2:-check} rest part next parent=/ owner=0 mode metadata identity
  local error="Unsafe install directory: $path. Use an absolute user-owned path without symlink or group/world-writable components."
  if [[ $action == temp ]]; then
    error="Unsafe temporary directory: $path. Set TMPDIR to a private directory you own or use the system temporary directory."
  fi
  [[ $path == /* && $path != */ && $path != *//* && $path != *$'\n'* && $path != *$'\r'* ]] || die "$error"
  rest=${path#/}
  while [[ -n $rest ]]; do
    part=${rest%%/*}
    if [[ $rest == */* ]]; then rest=${rest#*/}; else rest=; fi
    [[ $part != . && $part != .. ]] || die "$error"
    next=${parent%/}/$part
    [[ ! -L $next ]] || die "$error"
    if [[ ! -e $next ]]; then
      [[ $owner == "$EUID" && $action != existing && $action != temp ]] || die "$error"
      if [[ $action == create ]]; then
        # Concurrent installs may have made the same directory. Check it below.
        mkdir -m 700 -- "$next" 2>/dev/null || [[ -d $next ]] || die "Cannot create install directory: $next"
      else
        parent=$next
        continue
      fi
    fi
    [[ -d $next && ! -L $next ]] || die "$error"
    metadata=$(stat "${stat_args[@]}" "$next") || die "$error"
    read -r owner mode identity <<< "$metadata"
    [[ $mode =~ ^[0-7]{1,4}$ && ( $owner == 0 || $owner == "$EUID" ) ]] || die "$error"
    # Only the download scratch parent may be a root-owned sticky directory.
    if [[ $action == temp && -z $rest && $owner == 0 ]] && (( (8#$mode & 01000) != 0 )); then return; fi
    (( (8#$mode & 0022) == 0 )) || die "$error"
    parent=$next
  done
  [[ $owner == "$EUID" ]] || die "$error"
  if [[ $action == create || $action == existing ]]; then printf '%s\n' "$identity"; fi
}

install_directory "$bin_dir"
require curl
if command -v sha256sum >/dev/null; then
  hash_command=(sha256sum)
else
  require shasum
  hash_command=(shasum -a 256)
fi

if [[ $host == linux-* ]]; then
  requirement="The selected $host binary requires glibc $min_glibc or newer. Setup guide: $setup"
  glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null) || die "$requirement"
  [[ $glibc =~ ^glibc\ ([0-9]{1,2})\.([0-9]{1,3})(\.[0-9]+)?$ ]] || die "$requirement"
  major=${BASH_REMATCH[1]} minor=${BASH_REMATCH[2]}
  required_major=${min_glibc%.*} required_minor=${min_glibc#*.}
  (( 10#$major > 10#$required_major || (10#$major == 10#$required_major && 10#$minor >= 10#$required_minor) )) || die "$requirement"
fi
require tar

umask 077
temp_dir=${TMPDIR:-/tmp}
[[ $temp_dir == /* ]] || die 'TMPDIR must be an absolute path.'
# macOS spells its system temp paths through /var or /tmp symlinks. Resolve
# this one path and then use only the validated physical directory.
temp_dir=$(cd -P -- "$temp_dir" && pwd -P) || die 'Could not resolve TMPDIR.'
install_directory "$temp_dir" temp
work=$(mktemp -d "$temp_dir/soulsteads-install.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

printf 'Downloading %s %s…\n' "$name" "$tag" >&2
curl -q --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
  --connect-timeout 15 --max-time 300 --max-filesize 268435456 --output "$work/$asset" "$url" \
  || die "Download failed: $url"
actual=$("${hash_command[@]}" < "$work/$asset")
[[ ${actual%% *} == "$digest" ]] || die "SHA-256 mismatch for $asset; nothing installed."

# Stage in the destination directory's filesystem, then publish with a hard
# link to the directory, not to a replaceable destination pathname.
publish_file() (
  source=$1 directory=$2 mode=$3
  name=${source##*/}
  destination=$directory/$name
  identity=$(install_directory "$directory" create)
  cd -P -- "$directory"
  [[ $(stat "${stat_args[@]}" .) == *" $identity" ]] || die "Install directory changed: $directory"
  stage=$(mktemp -d ./.soulsteads-install.XXXXXXXX)
  trap 'rm -rf -- "$stage"' EXIT
  install -m "$mode" -- "$source" "$stage/$name"
  [[ $(install_directory "$directory" existing) == "$identity" ]] || die "Install directory changed: $directory"
  if ln -- "$stage/$name" . 2>/dev/null; then
    [[ ! -L $name && $name -ef $stage/$name && $(install_directory "$directory" existing) == "$identity" ]] \
      || die "Could not verify publication: $destination"
    return
  fi
  if [[ -f $name && ! -L $name && ( $mode != 0755 || -x $name ) ]] &&
    cmp -s -- "$source" "./$name" && [[ $(install_directory "$directory" existing) == "$identity" ]]; then
    return
  fi
  if [[ -e $name || -L $name ]]; then
    die "Refusing to overwrite $destination. Move the existing entry aside and retry if you want this release."
  fi
  die "Could not publish $destination. Check the destination permissions and filesystem."
)


# Read only the expected verified archive member; never extract archive paths.
(unset TAR_OPTIONS; tar -xOzf "$work/$asset" -- "$member") > "$work/$name" ||
  die "Could not extract $name from $asset."
[[ -s $work/$name ]] || die "Missing executable $name in $asset."
publish_file "$work/$name" "$bin_dir" 0755

printf 'Installed %s %s: %s/%s\n' "$name" "$tag" "$bin_dir" "$name"
case ":$PATH:" in
  *":$bin_dir:"*) ;;
  *) printf 'Use short command names in this terminal: export PATH=%q:"$PATH"\n' "$bin_dir";;
esac
printf 'Nothing was configured or started.\nNext: %s\n' "$setup"
)

# Keep every executable invocation inside this final complete compound block.
{
    case $#:${1:-} in
        0:|1:--dry-run) workboard_release "$@" ;;
        *) workboard_bootstrap "$@" ;;
    esac
}
