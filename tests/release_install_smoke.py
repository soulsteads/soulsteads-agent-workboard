"""Smoke the published native Workboard installed through the README."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

# Qualify both documented shell entrypoints as authentic stdin payloads.
# An incomplete compound command must not create a database, install files,
# or register a service. A complete dry run and plan remain write-free.
root = Path(__file__).resolve().parents[1]
# Dynamic release mode validates the installation path even for a dry run;
# a root-owned sticky /tmp is a download parent, not an install ancestor.
parent = Path(os.environ.get("RUNNER_TEMP") or str(Path.home())).resolve()
with tempfile.TemporaryDirectory(prefix="workboard-installer-stream-", dir=parent) as scratch:
    home = Path(scratch).resolve()
    env = dict(os.environ, HOME=str(home), TMPDIR=str(home))
    env.pop("SOULSTEADS_BIN_DIR", None)
    env.pop("WORKBOARD_DB", None)
    for script, args, expected in (
        (root / "install.sh", ["--dry-run"], "workboard v"),
        (root / "install.sh", ["--plan"], "No files changed."),
    ):
        source = script.read_bytes()
        assert source.endswith(b"\n}\n")
        for execution_args in ([], args):
            for cut in (len(source) // 2, len(source) - 2):
                truncated = subprocess.run(["bash", "-s", "--", *execution_args], input=source[:cut],
                                           env=env, cwd=home, capture_output=True, timeout=10)
                assert truncated.returncode != 0, truncated.stderr
                assert not list(home.iterdir()), "Incomplete installer wrote files"
        # Dynamic release selection reads the official tag and manifest over
        # HTTPS; the local-only setup plan retains the short timeout.
        complete = subprocess.run(["bash", "-s", "--", *args], input=source,
                                  env=env, cwd=home, capture_output=True,
                                  timeout=90 if args == ["--dry-run"] else 10)
        assert complete.returncode == 0 and expected.encode() in complete.stdout, complete.stderr
        assert b"Desktop command" not in complete.stdout and b"once configured and started" not in complete.stdout
        assert not list(home.iterdir()), "Installer dry run or plan wrote files"
    incompatible = subprocess.run(["bash", "-s", "--", "--plan", "--start"], input=source,
                                  env=env, cwd=home, capture_output=True, timeout=10)
    assert incompatible.returncode != 0 and b"Choose just one setup mode" in incompatible.stderr
    assert not list(home.iterdir()), "Conflicting setup modes wrote files"
    print("Root installer refuses incomplete bodies and conflicting explicit modes without writes.")

binary = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory(prefix="workboard-first-run-") as scratch:
    db = str(Path(scratch) / "board.sqlite3")
    cli = [binary, "--db", db]
    clean = {k: v for k, v in os.environ.items() if k not in ("WORKBOARD_ACTOR", "WORKBOARD_API_KEY")}
    started = subprocess.run([*cli, "setup"], text=True, capture_output=True, check=True, env=clean)
    key = json.loads(started.stdout)["api_key"]
    assert key
    local = dict(clean, WORKBOARD_API_KEY=key)

    def command(payload):
        result = subprocess.run([*cli, "run", json.dumps(payload)], text=True, capture_output=True,
                                check=True, env=local)
        response = json.loads(result.stdout)
        assert response["ok"] is True
        return response["result"]

    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port = reservation.getsockname()[1]

    def request(path, headers):
        req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=2) as response:
                return response.status
        except urllib.error.HTTPError as error:
            return error.code

    for attempt in range(2):
        server = subprocess.Popen([*cli, "web", "--listen", f"127.0.0.1:{port}"],
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=clean)
        try:
            for _ in range(80):
                if server.poll() is not None:
                    raise RuntimeError("Web process ended before it was ready")
                try:
                    if request("/", {}) == 200:
                        break
                except OSError:
                    pass
                time.sleep(0.1)
            else:
                raise RuntimeError("Workboard never served the local dashboard")
            assert request("/api/overview", {}) == 401
            assert request("/api/overview", {"Authorization": f"Bearer {key}"}) == 200
            if attempt == 0:
                task = command({"op": "issue_create", "project": "LOCAL", "kind": "task",
                                "title": "Installer persistence check"})
                issue = task["key"]
            else:
                assert command({"op": "issue_get", "key": issue})["issue"]["title"] == "Installer persistence check"
        finally:
            server.terminate()
            try:
                server.wait(timeout=5)
            except subprocess.TimeoutExpired:
                server.kill()
                server.wait(timeout=5)
    print("Published Workboard installed; the original key and first issue survived a restart.")
