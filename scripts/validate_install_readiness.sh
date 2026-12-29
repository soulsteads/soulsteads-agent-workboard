#!/usr/bin/env bash
# Exercise install.sh with real loopback servers and a fake systemd user bus.
set -euo pipefail
umask 077
binary=$(realpath -- "${1:?Pass the Workboard binary to test}")
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
installer=${WORKBOARD_TEST_INSTALLER:-$root/install.sh}
tmp=$(mktemp -d)
server=
pending=
cleanup() {
    for pid in "$server" "$pending"; do
        if [[ -n $pid ]]; then
            kill "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        fi
    done
    rm -rf -- "$tmp"
}
trap cleanup EXIT

mkdir "$tmp/bin"
cat >"$tmp/bin/systemctl" <<'STUB'
#!/usr/bin/env bash
set -eu
[[ $1 == --user ]]
shift
case "$*" in
    'show-environment'|'daemon-reload'|'is-active --quiet soulsteads-workboard.service') ;;
    'start soulsteads-workboard.service') printf '%s\n' start >>"$XDG_CONFIG_HOME/manager.log" ;;
    'enable soulsteads-workboard.service'|'enable --now soulsteads-workboard.service')
        printf '%s\n' enable >>"$XDG_CONFIG_HOME/manager.log"
        touch "$XDG_CONFIG_HOME/enabled" ;;
    'stop soulsteads-workboard.service') printf '%s\n' stop >>"$XDG_CONFIG_HOME/manager.log" ;;
    'show --property=MainPID --value soulsteads-workboard.service')
        printf '%s\n' probe >>"$XDG_CONFIG_HOME/manager.log"
        printf '%s\n' "$WORKBOARD_TEST_MAINPID" ;;
    *) exit 2 ;;
esac
STUB
chmod 700 "$tmp/bin/systemctl"
export PATH="$tmp/bin:$PATH"
export HOME="$tmp" XDG_CONFIG_HOME="$tmp/config" WORKBOARD_BIN="$binary"
unset WORKBOARD_API_KEY WORKBOARD_DB

# Planning remains write-free, and the shell's implicit database matches the
# newly installed CLI. Explicit environment/argument selections still win.
plan=$(bash "$installer" --plan)
grep -Fxq "Database: $HOME/.soulsteads/workboard/workboard.sqlite3" <<<"$plan"
grep -Fxq "Local URL: http://127.0.0.1:7878" <<<"$plan"
plan=$(bash "$installer" --plan --port 8188)
grep -Fxq 'Local URL: http://127.0.0.1:8188' <<<"$plan"
for bad in 0 1023 65536 00008080 8080oops '8080+1'; do
    if bash "$installer" --port "$bad" >/dev/null 2>&1; then
        echo "Accepted invalid port $bad" >&2; exit 1
    fi
done
if bash "$installer" --port 8188 --web-settings "$tmp/config.json" >/dev/null 2>&1; then
    echo 'Expected conflicting options to be rejected' >&2; exit 1
fi
[[ ! -e $HOME/.soulsteads ]]
plan=$(WORKBOARD_DB="$tmp/from-env.sqlite3" bash "$installer" --plan)
grep -Fxq "Database: $tmp/from-env.sqlite3" <<<"$plan"
plan=$(WORKBOARD_DB="$tmp/from-env.sqlite3" bash "$installer" --db "$tmp/from-flag.sqlite3")
grep -Fxq "Database: $tmp/from-flag.sqlite3" <<<"$plan"
[[ ! -e $HOME/.soulsteads && ! -e $tmp/from-env.sqlite3 && ! -e $tmp/from-flag.sqlite3 ]]

# Existing implicit DB must be private before invoking any CLI or service.
mkdir -m 700 "$HOME/.soulsteads" "$HOME/.soulsteads/workboard"
default="$HOME/.soulsteads/workboard/workboard.sqlite3"
"$binary" --db "$tmp/alternate.sqlite3" setup >/dev/null
cp "$tmp/alternate.sqlite3" "$tmp/alternate.before"
ln -s "$tmp/alternate.sqlite3" "$default"
if bash "$installer" --start >"$tmp/refused.log" 2>&1; then
    echo 'Default database symlink accepted' >&2; exit 1
fi
grep -Fq 'not a symlink' "$tmp/refused.log"
rm "$default"
cp "$tmp/alternate.sqlite3" "$default"
chmod 644 "$default"
if bash "$installer" --start >"$tmp/refused.log" 2>&1; then
    echo 'Non-private default database accepted' >&2; exit 1
fi
grep -Fq 'private regular file owned by the user' "$tmp/refused.log"
cmp "$tmp/alternate.before" "$tmp/alternate.sqlite3"
cmp "$tmp/alternate.before" "$default"
[[ ! -e $XDG_CONFIG_HOME ]]
rm "$default"
rmdir "$HOME/.soulsteads/workboard" "$HOME/.soulsteads"

for db in board other; do
    "$binary" --db "$tmp/$db.sqlite3" setup >/dev/null
done

# Let the kernel choose the port so a real user's board can keep running.
port=0
start_listener() {
    : >"$tmp/server.log"
    "$binary" --db "$1" web --listen "127.0.0.1:$port" >"$tmp/server.log" 2>&1 &
    server=$!
    for (( attempt=0; attempt<25; attempt++ )); do
        if ! kill -0 "$server" 2>/dev/null; then
            cat "$tmp/server.log" >&2
            return 1
        fi
        if [[ $port == 0 && $(<"$tmp/server.log") =~ http://127\.0\.0\.1:([0-9]+) ]]; then
            port=${BASH_REMATCH[1]}
        fi
        if [[ $port != 0 ]] && curl --noproxy '*' -fsS --max-time 1 "http://127.0.0.1:$port/" >/dev/null 2>&1; then
            return 0
        fi
        sleep .2
    done
    cat "$tmp/server.log" >&2
    return 1
}
install_service() {
    WORKBOARD_TEST_MAINPID=$1 bash "$installer" --db "$tmp/board.sqlite3" --install-service --port "$port"
}

start_listener "$tmp/board.sqlite3"
install_service "$server" >"$tmp/install.log" 2>&1 || { cat "$tmp/install.log" >&2; exit 1; }
grep -Fq "Workboard is ready: http://127.0.0.1:$port" "$tmp/install.log"
help=$("$binary" --help)
if grep -Fxq 'Desktop mode: integrated' <<< "$help"; then
    grep -Fxq "Native desktop command: $(printf '%q app --port %s' "$binary" "$port")" "$tmp/install.log"
elif grep -Fxq 'Desktop mode: headless' <<< "$help"; then
    grep -Fxq 'Native desktop is not included in this headless build; use the browser.' "$tmp/install.log"
    if grep -Fq "$(printf '%q app --port %s' "$binary" "$port")" "$tmp/install.log"; then exit 1; fi
elif grep -Eq '^[[:space:]]+app[[:space:]]+Open[[:space:]]' <<< "$help"; then
    grep -Fxq "Desktop command (older separate Linux desktop app required): $(printf '%q app --port %s' "$binary" "$port")" "$tmp/install.log"
else
    grep -Fxq 'Desktop command is not available in this installed build; use the browser.' "$tmp/install.log"
    if grep -Fq "$(printf '%q app --port %s' "$binary" "$port")" "$tmp/install.log"; then exit 1; fi
fi
grep -Fq "Browser URL (verified listening): http://127.0.0.1:$port/" "$tmp/install.log"
grep -Fq -- "\"--listen\" \"127.0.0.1:$port\"" "$XDG_CONFIG_HOME/systemd/user/soulsteads-workboard.service"
kill "$server"
wait "$server" 2>/dev/null || true
server=

# A different Workboard can return the same HTML with status 200. The unit
# being installed cannot bind, while the fake manager still reports active.
start_listener "$tmp/other.sqlite3"
if "$binary" --db "$tmp/board.sqlite3" web --listen "127.0.0.1:$port" >"$tmp/bind.log" 2>&1; then
    echo 'Expected Workboard to reject the occupied port' >&2
    exit 1
fi
grep -qi 'address already in use' "$tmp/bind.log"
grep -Fq "127.0.0.1:$port" "$tmp/bind.log"
sleep 90 &
pending=$!
original_config=$XDG_CONFIG_HOME
export XDG_CONFIG_HOME="$tmp/new-config"
if install_service "$pending" >"$tmp/install.log" 2>&1; then
    cat "$tmp/install.log" >&2
    echo 'Installer accepted an unrelated HTTP listener' >&2
    exit 1
fi
grep -Fq 'Could not confirm the Workboard service is listening' "$tmp/install.log"
if grep -Eq 'Workboard is ready:|Desktop command|Native desktop|Browser URL' "$tmp/install.log"; then
    cat "$tmp/install.log" >&2
    exit 1
fi
if [[ -e $XDG_CONFIG_HOME/enabled ]]; then
    echo 'Installer enabled a new Workboard service that could not bind' >&2
    exit 1
fi
[[ $(head -1 "$XDG_CONFIG_HOME/manager.log") == start ]]
[[ $(tail -1 "$XDG_CONFIG_HOME/manager.log") == stop ]]
[[ -f $tmp/board.sqlite3 && -f $XDG_CONFIG_HOME/systemd/user/soulsteads-workboard.service ]]

export XDG_CONFIG_HOME="$original_config"
[[ -f $XDG_CONFIG_HOME/enabled ]]
[[ $(head -1 "$XDG_CONFIG_HOME/manager.log") == start ]]
[[ $(tail -1 "$XDG_CONFIG_HOME/manager.log") == enable ]]
: >"$XDG_CONFIG_HOME/manager.log"
if install_service "$pending" >"$tmp/install.log" 2>&1; then
    echo 'Installer accepted an unrelated listener for an existing service' >&2
    exit 1
fi
[[ -f $XDG_CONFIG_HOME/enabled ]]
! grep -E '^(stop|enable)$' "$XDG_CONFIG_HOME/manager.log" || exit 1
kill "$server"
wait "$server" 2>/dev/null || true
server=

# A healthy generated default unit retains the private default marker.
export XDG_CONFIG_HOME="$tmp/default-config"
"$binary" setup >/dev/null
settings="$tmp/listener settings.json"
printf '{"schema_version":1,"product":"workboard","listen_port":%s}\n' "$port" >"$settings"
"$binary" --db "$default" --private-default-db --actor local-owner web --web-settings "$settings" >"$tmp/server.log" 2>&1 &
server=$!
for (( attempt=0; attempt<25; attempt++ )); do
    if curl --noproxy '*' -fsS --max-time 1 "http://127.0.0.1:$port/" >/dev/null 2>&1; then
        break
    fi
    sleep .2
done
WORKBOARD_TEST_MAINPID=$server bash "$installer" --install-service --web-settings "$settings" >"$tmp/default-install.log" 2>&1 ||
    { cat "$tmp/default-install.log" >&2; exit 1; }
grep -Fq "Workboard is ready: http://127.0.0.1:$port" "$tmp/default-install.log"
grep -Fq -- "\"--web-settings\" \"$settings\"" "$XDG_CONFIG_HOME/systemd/user/soulsteads-workboard.service"
grep -Fq -- '"--private-default-db"' "$XDG_CONFIG_HOME/systemd/user/soulsteads-workboard.service"
# Exercise automatic selection with the real binary and a simulated keg
# path. Keep the real readlink for listener ownership checks under /proc.
cat >"$tmp/bin/readlink" <<'STUB'
#!/usr/bin/env bash
if [[ $1 == -f && $2 == -- && $3 == "$WORKBOARD_BIN" ]]; then
    echo /home/linuxbrew/.linuxbrew/Cellar/soulsteads-agent-workboard/1.0.0/bin/soulsteads-workboard
else
    exec /usr/bin/readlink "$@"
fi
STUB
chmod 700 "$tmp/bin/readlink"
# The real controller calls /usr/bin/systemctl directly. Only substitute the
# lifecycle boundary in this script's fake user session.
cat >"$tmp/bin/brew-workboard" <<'STUB'
#!/usr/bin/env bash
case "$*" in
    'service start'|'service stop'|'service enable')
        if [[ -e $XDG_CONFIG_HOME/blocked ]]; then exit 1; fi
        printf '%s\n' "$2" >>"$XDG_CONFIG_HOME/controller.log"
        exec systemctl --user "$2" soulsteads-workboard.service ;;
    *) exec "$WORKBOARD_REAL_BINARY" "$@" ;;
esac
STUB
chmod 700 "$tmp/bin/brew-workboard"
# Linuxbrew installs an executable without group write access, even when
# the Cargo build was created under a permissive umask.
install -m 700 -- "$binary" "$tmp/bin/installed-workboard"
export WORKBOARD_REAL_BINARY="$tmp/bin/installed-workboard" WORKBOARD_BIN="$tmp/bin/brew-workboard"
export XDG_CONFIG_HOME="$tmp/brew-config"
unit=$XDG_CONFIG_HOME/systemd/user/soulsteads-workboard.service
for attempt in 1 2; do
    WORKBOARD_TEST_MAINPID=$server bash "$installer" --install-service --web-settings "$settings" >"$tmp/brew-install.log" 2>&1 ||
        { cat "$tmp/brew-install.log" >&2; exit 1; }
    grep -Fq "ExecStart=\"$HOME/.soulsteads/services/soulsteads-workboard/" "$unit"
    if [[ $attempt == 1 ]]; then cp "$unit" "$tmp/original"; else cmp "$tmp/original" "$unit"; fi
done
cmp <(printf '%s\n' start enable start enable) "$XDG_CONFIG_HOME/controller.log"
touch "$XDG_CONFIG_HOME/blocked"
if WORKBOARD_TEST_MAINPID=$server bash "$installer" --install-service --web-settings "$settings" >"$tmp/blocked.log" 2>&1; then
    echo 'Private bootstrap bypassed the service controller' >&2
    exit 1
fi
cmp "$tmp/original" "$unit"
echo 'Readiness and enablement verified for healthy explicit/default, failed-new, and existing services'
