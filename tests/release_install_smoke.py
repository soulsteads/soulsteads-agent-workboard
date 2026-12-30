"""Smoke the published native Workboard installed through the README."""
import hashlib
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

# The previously shipped v0.4.0 Linux archive is pinned by the original
# bootstrap installer. Seed that exact old executable, then upgrade through
# the current installer to the complete stable v0.5.0 release. This avoids
# depending on unauthenticated GitHub prerelease API quota for the online test.
# No real systemd user session is used by this fixture.
if sys.platform.startswith("linux"):
    import threading
    with tempfile.TemporaryDirectory(prefix="workboard-release-upgrade-", dir=parent) as scratch:
        home = Path(scratch).resolve()
        target = home / ".soulsteads/bin/soulsteads-workboard"
        service = "soulsteads-workboard.service"
        shims = home / "shims"
        shims.mkdir(mode=0o700)
        job = home / "job.json"
        trigger = home / "restart"
        acknowledged = home / "restart-ack"
        shim = shims / "systemctl"
        shim.write_text(f"#!{sys.executable}\n" + f'''
import json,pathlib,sys,time
home=pathlib.Path({str(home)!r}); unit={service!r}; binary={str(target)!r}
args=sys.argv[1:]
assert args[0]=='--user'
if args[1]=='show' and args[-1]==unit and 'InvocationID' in args:
    state=json.loads((home/'job.json').read_text()) if (home/'job.json').exists() else {{'pid':0,'active':False}}
    active=state['active']; pid=state['pid']
    values={{'Id':unit,'LoadState':'loaded','ActiveState':'active' if active else 'inactive',
        'SubState':'running' if active else 'dead','MainPID':pid,'InvocationID':f'{{pid:032x}}',
        'NeedDaemonReload':'no','ExecStart':'{{ path='+binary+' ; argv[]='+binary+' web ; ignore_errors=no }}'}}
    for key,value in values.items(): print(key+'='+str(value))
elif args[1:]==['try-restart',unit]:
    assert json.loads((home/'job.json').read_text())['active']
    (home/'restart').touch(exist_ok=False)
    for _ in range(200):
        if (home/'restart-ack').is_file(): sys.exit(0)
        time.sleep(.05)
    sys.exit(1)
else: sys.exit(90)
''')
        shim.chmod(0o700)
        env = dict(os.environ, HOME=str(home), TMPDIR=str(home), PATH=str(shims)+os.pathsep+os.environ['PATH'])
        for key_name in ("SOULSTEADS_BIN_DIR", "WORKBOARD_DB", "WORKBOARD_API_KEY", "WORKBOARD_ACTOR"):
            env.pop(key_name, None)
        source = (root / "install.sh").read_bytes()

        def install(*args):
            return subprocess.run(["bash", "-s", "--", *args], input=source, env=env, cwd=home,
                                  capture_output=True, timeout=400)

        old_archive = home / "workboard-v0.4.0.tar.gz"
        subprocess.run(["curl", "-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "180",
                        "https://github.com/soulsteads/soulsteads-agent-workboard/releases/download/v0.4.0/soulsteads-agent-workboard-linux-x86_64.tar.gz",
                        "-o", str(old_archive)], check=True, env=env)
        assert hashlib.sha256(old_archive.read_bytes()).hexdigest() == "11ad6b5d20bab68dd1f85ad1dba4a89c2d376a16102b830deaa69f59e1ad02f4"
        target.parent.mkdir(mode=0o700, parents=True)
        with target.open("wb") as output:
            subprocess.run(["tar", "-xOzf", old_archive, "soulsteads-agent-workboard-linux-x86_64/soulsteads-workboard"], stdout=output, check=True, env=env)
        target.chmod(0o700)
        assert subprocess.check_output([target, "--version"], text=True).strip() == "soulsteads-workboard 0.4.0"
        state = home / ".soulsteads/workboard"
        state.mkdir(mode=0o700)
        board = state / "workboard.sqlite3"
        cli = [target, "--db", board]
        # v0.4 predates the setup subcommand; these are its original pinned
        # bootstrap's local commands, not a reconstructed newer database.
        def legacy(payload):
            reply = subprocess.check_output([*cli, "--actor", "local-owner", "run", json.dumps(payload)], env=env, text=True)
            return json.loads(reply)["result"]
        legacy({"op":"agent_register","id":"local-owner","name":"Local owner"})
        legacy({"op":"project_create","key":"LOCAL","name":"Local workboard"})
        key = legacy({"op":"api_key_create","agent":"local-owner","label":"Local browser setup"})["api_key"]
        def issue(payload):
            reply = subprocess.check_output([*cli, "run", json.dumps(payload)], env=dict(env, WORKBOARD_API_KEY=key), text=True)
            return json.loads(reply)["result"]
        issue_key = issue({"op":"issue_create","project":"LOCAL","kind":"task","title":"Release upgrade persistence"})["key"]
        with socket.socket() as reservation:
            reservation.bind(("127.0.0.1", 0))
            port = reservation.getsockname()[1]
        url = f"http://127.0.0.1:{port}"
        client = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        def require_ready():
            for _ in range(100):
                try:
                    with client.open(urllib.request.Request(url+"/api/overview", headers={"Authorization":f"Bearer {key}"}),timeout=1) as response:
                        if response.status == 200:
                            return
                except OSError:
                    pass
                time.sleep(.1)
            raise AssertionError("Workboard release fixture never became ready")
        children = []
        def launch():
            proc = subprocess.Popen([*cli,"web","--listen",f"127.0.0.1:{port}"], cwd=home,env=env,
                                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            children.append(proc)
            job.write_text(json.dumps({"pid":proc.pid,"active":True}))
            return proc
        original = launch()
        original_inode = target.stat().st_ino
        stop = threading.Event()
        errors = []
        def supervisor():
            while not stop.wait(.02):
                if trigger.exists() and not acknowledged.exists():
                    try:
                        assert target.stat().st_ino != original_inode
                        original.terminate()
                        original.wait(timeout=8)
                        launch()
                        require_ready()
                        acknowledged.touch()
                    except Exception as exc:
                        errors.append(type(exc).__name__)
                        return
        monitor = threading.Thread(target=supervisor)
        monitor.start()
        try:
            require_ready()
            upgrade = install("--version", "v0.5.0")
            assert upgrade.returncode == 0, upgrade.stderr
            assert acknowledged.is_file() and len(children) == 2 and not errors
            assert subprocess.check_output([target,"--version"],text=True).strip() == "soulsteads-workboard 0.5.0"
            assert Path(f"/proc/{children[1].pid}/exe").samefile(target)
            assert issue({"op":"issue_get","key":issue_key})["issue"]["title"] == "Release upgrade persistence"
            inode = target.stat().st_ino
            repeat = install("--version", "v0.5.0")
            assert repeat.returncode == 0 and target.stat().st_ino == inode and len(children) == 2
            assert list(target.parent.iterdir()) == [target]
            require_ready()
            print("Actual Workboard release upgrade retained the issue and key, restarted one matching user-service fixture and reused identical bytes.")
        finally:
            stop.set()
            monitor.join(timeout=10)
            for child in children:
                if child.poll() is None:
                    child.terminate()
                    child.wait(timeout=10)

# Explicit partial prerelease policy: freeze the real official v0.6.0 Linux
# response observed on 2026-12-29 while its Mac assets were pending. Exercise
# the actual installer with controlled HTTP responses rather than relying on
# unauthenticated GitHub API quota. The binary is still the exact official
# public archive, independently checked against the observed uploaded digest.
if sys.platform.startswith("linux"):
    release_id = 501407540
    asset_name = "soulsteads-agent-workboard-linux-x86_64.tar.gz"
    asset_digest = "802e76d7a4851a5f19561423d3a8ec3d5b2773b030ce387ecb99d9883563aa27"
    snapshot = {
        "id": release_id, "tag_name": "v0.6.0", "draft": False, "prerelease": True,
        "assets": [{"id": 960619973, "name": asset_name, "state": "uploaded", "digest": "sha256:" + asset_digest}],
    }
    sums = (
        "a96d06ceaf3e4e43fe0c6bb0a85af33c8656632ca2a0bbc260bb1e3e0fd9f063  soulsteads-agent-workboard-linux-aarch64.tar.gz\n"
        "802e76d7a4851a5f19561423d3a8ec3d5b2773b030ce387ecb99d9883563aa27  soulsteads-agent-workboard-linux-x86_64.tar.gz\n"
        "6f4d99eed555911446aa7e911234aeaf7736d80c7f7a6afc93c19445b2b23c8e  soulsteads-agent-workboard_0.6.0-1_amd64.deb\n"
        "4f2064caa27cd4f1f49345cd86a655b4bec454dee80fb76ca9f2c2fb871626b0  soulsteads-agent-workboard_0.6.0-1_arm64.deb\n"
    )
    assert hashlib.sha256(sums.encode()).hexdigest() == "b5ca3f9f8487669062c929d933a1afba04391a289fea71fb3358efb4d2564850"
    with tempfile.TemporaryDirectory(prefix="workboard-partial-release-", dir=parent) as temporary:
        fixture = Path(temporary)
        archive = fixture / asset_name
        base = "https://github.com/soulsteads/soulsteads-agent-workboard"
        endpoint = "https://api.github.com/repos/soulsteads/soulsteads-agent-workboard/releases/tags/v0.6.0"
        subprocess.run(["curl", "-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "180",
                        base + "/releases/download/v0.6.0/" + asset_name, "-o", str(archive)], check=True)
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == asset_digest
        # Separate homes for each case. The local HTTP responder substitutes
        # only the fixed endpoint's bounded metadata, manifest and official
        # archive bytes; it does not weaken the installer's verification.
        for mode in ("403", "wrong-digest", "implicit", "verified"):
            home = fixture / mode
            home.mkdir(mode=0o700)
            shims = home / "shims"
            shims.mkdir(mode=0o700)
            shim = shims / "curl"
            shim.write_text(f"#!{sys.executable}\n" + f'''
import json,pathlib,shutil,sys
args=sys.argv[1:]; base={base!r}; endpoint={endpoint!r}; mode={mode!r}; home=pathlib.Path({str(home)!r})
url=next(x for x in args if x.startswith('https://'))
if url in (base+'/releases/latest',base+'/releases/tag/v0.6.0'):
    assert '--head' in args; print('200\\t'+base+'/releases/tag/v0.6.0'); sys.exit(0)
out=pathlib.Path(args[args.index('--output')+1])
if url==base+'/releases/download/v0.6.0/SHA256SUMS':
    out.write_text({sums!r}); print('200\\thttps://release-assets.githubusercontent.com/fixture')
elif url==endpoint:
    assert '--location' not in args and '--header' in args
    (home/'metadata-requested').touch()
    if mode=='403':
        print('curl: (22) The requested URL returned error: 403',file=sys.stderr);sys.exit(22)
    metadata=json.loads({json.dumps(snapshot)!r})
    if mode=='wrong-digest':metadata['assets'][0]['digest']='sha256:'+'0'*64
    out.write_text(json.dumps(metadata)); print('200\\t'+endpoint)
elif url==base+'/releases/download/v0.6.0/'+{asset_name!r}:
    (home/'archive-requested').touch()
    shutil.copyfile({str(archive)!r},out); print('200\\thttps://release-assets.githubusercontent.com/fixture')
else:sys.exit(91)
''')
            shim.chmod(0o700)
            # A test-only no-service shim prevents touching the actual user
            # manager if the installed product probes it for guidance.
            (shims / "systemctl").write_text("#!/bin/sh\nexit 1\n")
            (shims / "systemctl").chmod(0o700)
            env = dict(os.environ, HOME=str(home), TMPDIR=str(home), PATH=str(shims)+os.pathsep+os.environ["PATH"])
            for key_name in ("SOULSTEADS_BIN_DIR", "WORKBOARD_DB", "WORKBOARD_API_KEY", "WORKBOARD_ACTOR"):
                env.pop(key_name, None)
            args = [] if mode == "implicit" else ["--version", "v0.6.0"]
            result = subprocess.run(["bash", "-s", "--", *args], input=(root / "install.sh").read_bytes(),
                                    env=env, cwd=home, capture_output=True, timeout=60)
            installed = home / ".soulsteads/bin/soulsteads-workboard"
            assert (home / "metadata-requested").exists() == (mode != "implicit")
            if mode == "verified":
                assert result.returncode == 0, result.stderr
                assert (home / "archive-requested").is_file()
                assert subprocess.check_output([installed,"--version"],text=True) == "soulsteads-workboard 0.6.0\n"
                assert b"setup --foreground" in result.stdout
            else:
                assert result.returncode != 0 and not installed.exists()
                assert not (home / "archive-requested").exists()
                expected = {"403": b"Could not verify official prerelease metadata", "wrong-digest": b"Incomplete release is not a verified published prerelease", "implicit": b"SHA256SUMS is missing the required release payloads"}[mode]
                assert expected in result.stderr, result.stderr
            assert not (home / ".soulsteads/workboard").exists()
        print("Controlled official partial v0.6.0 metadata and actual pinned archive passed exact install; HTTP403, wrong digest and implicit partial selection refused before publication.")
