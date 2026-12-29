"""Actual installed Workboard GUI and headless CLI in an isolated Linux session."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import urllib.request
from contextlib import contextmanager

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def wait(check, label, timeout=25):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        try:
            if result := check():
                return result
        except (RuntimeError, GLib.Error, OSError):
            pass
        time.sleep(0.15)
    raise AssertionError(label)


def nodes(node):
    yield node
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child is not None:
            yield from nodes(child)


def visible(text):
    desktop = Atspi.get_desktop(0)
    return any(
        node.get_name() == text and node.get_state_set().contains(Atspi.StateType.SHOWING)
        for node in nodes(desktop)
    )


@contextmanager
def child(binary, argv, env, log):
    with log.open("wb") as output:
        proc = subprocess.Popen([str(binary), *argv], env=env, stdout=output, stderr=output)
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=10)


def qualify(headless, native):
    Atspi.init()
    assert headless.name == native.name == "soulsteads-workboard"
    with tempfile.TemporaryDirectory(prefix="workboard-native-qa-") as temporary:
        root = Path(temporary)
        session_keys = ("PATH", "LANG", "LC_ALL", "DISPLAY", "XAUTHORITY",
                        "DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR")
        env = {key: os.environ[key] for key in session_keys if key in os.environ}
        env["GDK_BACKEND"] = "x11"
        for key in ("HOME", "XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"):
            path = root / key.lower()
            path.mkdir(mode=0o700)
            env[key] = str(path)
        home = Path(env["HOME"])
        legacy = home / ".soulsteads/bin/soulsteads-workboard-desktop"
        legacy.parent.mkdir(mode=0o700, parents=True)
        sentinel = home / "legacy-app-executed"
        legacy.write_text('#!/bin/sh\n/usr/bin/touch "$HOME/legacy-app-executed"\nexit 99\n')
        legacy.chmod(0o700)
        # Headless app needs neither a display nor a separately installed helper.
        headless_env = {k: v for k, v in env.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
        output = subprocess.check_output([headless, "app", "--port", "9876"], env=headless_env, text=True)
        assert "http://127.0.0.1:9876/" in output and not sentinel.exists()
        assert not (home / ".soulsteads/workboard").exists()
        assert subprocess.check_output([headless, "--version"], env=env) == subprocess.check_output([native, "--version"], env=env)
        # Use the supported ordinary first-run entrypoint, not a synthetic service.
        with child(native, ["setup", "--foreground", "--port", "0"], env, root / "setup.log") as server:
            directory = home / ".soulsteads/workboard/humans"
            hint = directory / "foreground.port"
            launcher = directory / "open-setup.html"
            wait(lambda: hint.is_file() and launcher.is_file(), "private foreground listener and launcher")
            port = wait(lambda: int(hint.read_text()) if hint.read_text().isdigit() else None, "actual foreground listener")
            assert server.poll() is None
            url = f"http://127.0.0.1:{port}/"
            def responding():
                opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                with opener.open(url, timeout=2) as response:
                    return response.status == 200 and response.headers.get("X-Soulsteads-Product") == "workboard"
            wait(responding, "actual Workboard HTTP product witness")
            # No helper process, no application service auto-start: this is the
            # same native executable opening the already running private setup.
            with child(native, ["app", "--port", str(port)], env, root / "app.log") as window:
                wait(lambda: visible("Create account"), "native WebKit rendered the actual first-owner form")
                assert window.poll() is None and server.poll() is None
                assert Path(f"/proc/{window.pid}/exe").resolve() == native.resolve()
                assert Path(f"/proc/{server.pid}/exe").resolve() == native.resolve()
                assert not sentinel.exists()
                # Resident memory of this actual GUI process only. Renderer
                # subprocesses are intentionally not included in this metric.
                status = Path(f"/proc/{window.pid}/status").read_text().splitlines()
                rss = next(line for line in status if line.startswith("VmRSS:"))
                print("Measured native GUI process", rss, flush=True)
            assert server.poll() is None and responding()
            print("Native Workboard rendered first-owner setup with the same executable; closing the GUI process did not stop the existing service.", flush=True)


if __name__ == "__main__":
    qualify(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
