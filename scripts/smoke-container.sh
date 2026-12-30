#!/bin/sh
# Exercise the installed CLI and its state in disposable, network-disabled containers.
set -eu
engine=${1:-docker}
image=${2:-localhost/soulsteads-agent-workboard:smoke}
# Use an explicit name: Podman removes anonymous volumes with --rm.
suffix=$(od -An -N 8 -tx1 /dev/urandom | tr -d " \n")
volume=$("$engine" volume create "soulsteads-smoke-$suffix")
trap '"$engine" volume rm "$volume" >/dev/null' EXIT
run() {
  "$engine" run --rm --network none --mount "type=volume,source=$volume,target=/data" "$@"
}
run --entrypoint sh "$image" -ec 'test "$(id -u)" -eq 10001 && test -w /data'
run "$image" schema | python3 -c 'import json, sys; assert json.load(sys.stdin)'
run "$image" run '{"op":"agent_register","id":"agent","name":"Container fixture"}'
run "$image" run '{"op":"project_create","key":"QA","name":"Test"}'
run "$image" run '{"op":"project_list"}' | python3 -c '
import json, sys
response = json.load(sys.stdin)
assert response["ok"] and any(row["key"] == "QA" for row in response["result"])
'

# The listener is checked on a loopback-only, engine-assigned host port. The
# same private volume is reused for API-only and default UI starts.
container="soulsteads-smoke-$suffix"
cleanup() {
  "$engine" rm -f "$container" >/dev/null 2>&1 || :
  "$engine" volume rm "$volume" >/dev/null
}
trap cleanup EXIT
SMOKE_WORKBOARD_KEY=$(run "$image" run '{"op":"api_key_create","agent":"agent","label":"container-smoke"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["api_key"])')
export SMOKE_WORKBOARD_KEY
start_web() {
  "$engine" run -d --name "$container" --mount "type=volume,source=$volume,target=/data" \
    -p 127.0.0.1::7878 "$@" "$image" web --listen 0.0.0.0:7878 >/dev/null
  SMOKE_PORT=$("$engine" port "$container" 7878/tcp | head -n 1 | awk -F: '{print $NF}')
  export SMOKE_PORT
}
check_web() {
  SMOKE_UI="$1" python3 - <<'PY'
import json, os, time, urllib.error, urllib.request
base = 'http://127.0.0.1:' + os.environ['SMOKE_PORT']
client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
def get(path, token=None):
    headers = {'Authorization': 'Bearer ' + token} if token else {}
    try:
        with client.open(urllib.request.Request(base + path, headers=headers), timeout=2) as response:
            return response.status, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.read()
for attempt in range(60):
    try:
        status, _ = get('/')
        break
    except (OSError, urllib.error.URLError):
        time.sleep(.5)
else:
    raise SystemExit('Workboard listener did not become ready')
ui = os.environ['SMOKE_UI'] == 'true'
assert status == (200 if ui else 404), ('index', status)
assert get('/app.js')[0] == (200 if ui else 404)
assert get('/api/schema')[0] == 401
assert get('/api/schema', os.environ['SMOKE_WORKBOARD_KEY'])[0] == 200
status, body = get('/api/overview?project=QA', os.environ['SMOKE_WORKBOARD_KEY'])
assert status == 200 and json.loads(body)['project'] == 'QA'
PY
}
start_web -e SOULSTEADS_WEB_UI=false
check_web false
"$engine" stop -t 30 "$container" >/dev/null
"$engine" rm "$container" >/dev/null
start_web
check_web true
