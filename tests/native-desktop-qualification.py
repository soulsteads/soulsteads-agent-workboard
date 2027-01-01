"""Actual installed Workboard GUI and headless CLI in an isolated Linux session."""
import os
import secrets
import signal
import stat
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


def process_tree(pid):
    owned = {pid}
    pending = [pid]
    while pending:
        current = pending.pop()
        for listing in Path("/proc", str(current), "task").glob("*/children"):
            try:
                children = [int(item) for item in listing.read_text().split()]
            except FileNotFoundError:
                continue
            for descendant in children:
                if descendant not in owned:
                    owned.add(descendant)
                    pending.append(descendant)
    return owned


def editable_name_matches(node, text, owned):
    if node.get_name() == text:
        return True
    for relation in node.get_relation_set():
        if relation.get_relation_type() != Atspi.RelationType.LABELLED_BY:
            continue
        for index in range(relation.get_n_targets()):
            label = relation.get_target(index)
            if (label is not None and label.get_process_id() in owned
                    and label.get_name() == text
                    and label.get_state_set().contains(Atspi.StateType.SHOWING)):
                return True
    return False


def find(pid, text, roles=None, *, editable=False):
    owned = process_tree(pid)
    desktop = Atspi.get_desktop(0)
    matches = []
    for index in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(index)
        if app is None or app.get_process_id() not in owned:
            continue
        for node in nodes(app):
            if roles is not None and node.get_role() not in roles:
                continue
            states = node.get_state_set()
            if not states.contains(Atspi.StateType.SHOWING):
                continue
            if editable:
                # WebKitGTK exposes editable text controls as Text and
                # Component, not EditableText. A visible label alone is
                # never eligible for focused keyboard input.
                if (node.get_process_id() in owned
                        and states.contains(Atspi.StateType.EDITABLE)
                        and states.contains(Atspi.StateType.FOCUSABLE)
                        and {"Component", "Text"}.issubset(node.get_interfaces())
                        and editable_name_matches(node, text, owned)):
                    matches.append(node)
            elif node.get_name() == text:
                return node
    return matches[0] if len(matches) == 1 else None


def active_window_owned(pid, env):
    # Read only the active X window's PID in the dedicated Xvfb session.
    result = subprocess.run(["xdotool", "getactivewindow", "getwindowpid"],
                            env=env, capture_output=True, text=True, timeout=2)
    return result.returncode == 0 and result.stdout.strip() == str(pid)


def fill(pid, name, value, env):
    roles = ((Atspi.Role.PASSWORD_TEXT,) if name == "Password" else
             (Atspi.Role.ENTRY,))
    deadline = time.monotonic() + 25

    def remaining():
        return max(0, deadline - time.monotonic())

    def focused():
        node = find(pid, name, roles, editable=True)
        if node is None or not Atspi.Component.grab_focus(node):
            return None
        node.clear_cache()
        current = find(pid, name, roles, editable=True)
        if (current is None or current != node or not active_window_owned(pid, env)
                or current.get_process_id() not in process_tree(pid)):
            return None
        current.clear_cache()
        return current if current.get_state_set().contains(Atspi.StateType.FOCUSED) else None

    node = wait(focused, f"unique focused editable {name} field", timeout=remaining())
    # Refuse a populated field, a changed accessibility target or a lost
    # native window. Keyboard synthesis is global to this isolated X session.
    assert Atspi.Text.get_character_count(node) == 0, "Expected an empty fixture field"
    assert remaining() > 0 and active_window_owned(pid, env), "Native focus lost before keyboard input"
    node.clear_cache()
    assert (node.get_process_id() in process_tree(pid)
            and node.get_state_set().contains(Atspi.StateType.FOCUSED)), "Fixture field focus lost"
    try:
        assert Atspi.generate_keyboard_event(0, value, Atspi.KeySynthType.STRING)
    except GLib.Error:
        raise AssertionError("Native keyboard input failed") from None

    def entered():
        current = find(pid, name, roles, editable=True)
        if current is None or current != node:
            return False
        current.clear_cache()
        if Atspi.Text.get_character_count(current) != len(value):
            return False
        # Password contents are never read; the real login below tests them.
        return name == "Password" or Atspi.Text.get_text(current, 0, -1) == value

    wait(entered, f"native input accepted for {name}", timeout=remaining())


def expect_prefilled_username(pid, expected):
    def prefilled():
        node = find(pid, "Username", (Atspi.Role.ENTRY,), editable=True)
        if node is None:
            return False
        node.clear_cache()
        return (Atspi.Text.get_character_count(node) == len(expected)
                and Atspi.Text.get_text(node, 0, -1) == expected)

    wait(prefilled, "native sign-in username was prefilled after enrollment")


def click(pid, name, roles):
    node = wait(lambda: find(pid, name, roles), name)
    assert Atspi.Action.do_action(node, 0)


def close_window(proc, env, title):
    def window_id():
        result = subprocess.run(["xdotool", "search", "--onlyvisible", "--pid", str(proc.pid)], env=env, capture_output=True, text=True)
        ids = []
        for item in result.stdout.splitlines():
            name = subprocess.run(["xdotool", "getwindowname", item], env=env, capture_output=True, text=True)
            if name.returncode == 0 and name.stdout.strip() == title:
                ids.append(item)
        return ids[0] if len(ids) == 1 else None
    window = wait(window_id, "owned native window")
    subprocess.run(["xdotool", "windowactivate", "--sync", window], env=env, check=True, timeout=6)
    subprocess.run(["xdotool", "key", "alt+F4"], env=env, check=True, timeout=6)
    status = proc.wait(timeout=15)
    assert status == 0, f"native close did not exit normally (status {status})"


def window_manager_ready(env):
    result = subprocess.run(["xprop", "-root", "_NET_SUPPORTING_WM_CHECK"], env=env, capture_output=True, text=True)
    return result.returncode == 0 and "window id #" in result.stdout


def stop_owned_group(proc):
    # Every child below starts a new private session; signal only that
    # fixture's process group, including WebKit children left after its exit.
    def group_exists():
        proc.poll()
        try:
            os.killpg(proc.pid, 0)
            return True
        except ProcessLookupError:
            return False

    for sig in (signal.SIGTERM, signal.SIGKILL):
        if not group_exists():
            return
        try:
            os.killpg(proc.pid, sig)
        except ProcessLookupError:
            return
        deadline = time.monotonic() + 10
        while time.monotonic() < deadline:
            if not group_exists():
                return
            time.sleep(0.1)
    raise AssertionError("Owned fixture process group did not exit before cleanup")


@contextmanager
def child(binary, argv, env, log, cwd):
    with log.open("wb") as output:
        proc = subprocess.Popen([str(binary), *argv], env=env, cwd=cwd,
                                stdout=output, stderr=output, start_new_session=True)
        failure = None
        try:
            yield proc
        except BaseException as error:
            failure = error
            raise
        finally:
            try:
                stop_owned_group(proc)
            except (AssertionError, OSError) as error:
                if failure is None:
                    raise
                failure.add_note(f"Owned fixture cleanup also failed: {type(error).__name__}")


def private_temp_parent():
    # Match the account store's owner/protected-ancestor contract. A private
    # leaf under a shared writable temporary directory is not sufficient.
    uid = os.geteuid()
    for name in ("RUNNER_TEMP", "HOME"):
        value = os.environ.get(name)
        if not value:
            continue
        try:
            parent = Path(value).resolve(strict=True)
            if all(stat.S_ISDIR(info.st_mode) and info.st_uid in (0, uid)
                   and not info.st_mode & 0o022
                   for info in (path.lstat() for path in (parent, *parent.parents))):
                return parent
        except OSError:
            continue
    raise AssertionError("No protected fixture parent in RUNNER_TEMP or HOME")


def foreground_ready(server, hint, launcher):
    code = server.poll()
    if code is not None:
        # Do not print setup logs: they may contain a one-use enrollment secret.
        raise AssertionError(f"Workboard foreground setup exited before launcher readiness (status {code})")
    return hint.is_file() and launcher.is_file()


def qualify(headless, native):
    Atspi.init()
    assert headless.name == native.name == "soulsteads-workboard"
    with tempfile.TemporaryDirectory(prefix="workboard-native-qa-", dir=private_temp_parent()) as temporary:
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
        suite = home / ".soulsteads"
        suite.mkdir(mode=0o700)
        legacy = suite / "bin/soulsteads-workboard-desktop"
        legacy.parent.mkdir(mode=0o700)
        assert stat.S_IMODE(suite.stat().st_mode) == 0o700
        assert stat.S_IMODE(legacy.parent.stat().st_mode) == 0o700
        sentinel = home / "legacy-app-executed"
        legacy.write_text('#!/bin/sh\n/usr/bin/touch "$HOME/legacy-app-executed"\nexit 99\n')
        legacy.chmod(0o700)
        # Headless app needs neither a display nor a separately installed helper.
        headless_env = {k: v for k, v in env.items() if k not in ("DISPLAY", "WAYLAND_DISPLAY")}
        output = subprocess.check_output([headless, "app", "--port", "9876"], env=headless_env, text=True)
        assert "http://127.0.0.1:9876/" in output and not sentinel.exists()
        assert not (home / ".soulsteads/workboard").exists()
        assert subprocess.check_output([headless, "--version"], env=env) == subprocess.check_output([native, "--version"], env=env)
        assert "Desktop mode: headless" in subprocess.check_output([headless, "--help"], env=headless_env, text=True).splitlines()
        assert "Desktop mode: integrated" in subprocess.check_output([native, "--help"], env=headless_env, text=True).splitlines()
        # Server has no graphical environment: its normal optional xdg-open
        # must not consume the single-use owner invitation in a second browser.
        with child(Path("/usr/bin/openbox"), ["--sm-disable"], env, root / "window-manager.log", home):
            wait(lambda: window_manager_ready(env), "isolated native window manager")
            with child(native, ["setup", "--foreground", "--port", "0"], headless_env, root / "setup.log", home) as server:
                directory = home / ".soulsteads/workboard/humans"
                hint = directory / "foreground.port"
                launcher = directory / "open-setup.html"
                wait(lambda: foreground_ready(server, hint, launcher), "private foreground listener and launcher")
                port = wait(lambda: int(hint.read_text()) if hint.read_text().isdigit() else None, "actual foreground listener")
                assert server.poll() is None
                url = f"http://127.0.0.1:{port}/"
                def responding():
                    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
                    with opener.open(url, timeout=2) as response:
                        return response.status == 200 and response.headers.get("X-Soulsteads-Product") == "workboard"
                wait(responding, "actual Workboard HTTP product witness")
                wrong = port + 1 if port < 65535 else port - 1
                refusal = subprocess.run([native, "app", "--port", str(wrong), "--open-setup", launcher],
                                         env=env, cwd=home, capture_output=True, timeout=10)
                assert refusal.returncode != 0 and launcher.is_file()
                password = "Disposable fixture " + secrets.token_hex(12)
                # Native app opens the exact one-use private setup. Scope all
                # accessibility interactions to this app's owned process tree.
                with child(native, ["app", "--port", str(port)], env, root / "app.log", home) as window:
                    wait(lambda: find(window.pid, "Create account", (Atspi.Role.PUSH_BUTTON,)), "native WebKit rendered actual first-owner form")
                    assert window.poll() is None and server.poll() is None
                    assert Path(f"/proc/{window.pid}/exe").resolve() == native.resolve()
                    assert Path(f"/proc/{server.pid}/exe").resolve() == native.resolve()
                    assert not sentinel.exists()
                    fill(window.pid, "Username", "fixture-owner", env)
                    fill(window.pid, "Password", password, env)
                    click(window.pid, "Create account", (Atspi.Role.PUSH_BUTTON,))
                    wait(lambda: find(window.pid, "Sign in", (Atspi.Role.PUSH_BUTTON,)), "native owner account created")
                    assert (directory / "accounts.sqlite3").is_file() and (directory / "accounts.sqlite3").stat().st_mode & 0o077 == 0
                    expect_prefilled_username(window.pid, "fixture-owner")
                    fill(window.pid, "Password", password, env)
                    click(window.pid, "Sign in", (Atspi.Role.PUSH_BUTTON,))
                    wait(lambda: find(window.pid, "Board settings"), "native owner administration dashboard")
                    wait(lambda: find(window.pid, "Sign out", (Atspi.Role.PUSH_BUTTON,)), "signed-in owner")
                    close_window(window, env, "Soulsteads Workboard")
                assert server.poll() is None and responding()
                # Workboard's explicit Linux desktop session binding persists
                # for this exact product/port profile, not a different window.
                with child(native, ["app"], env, root / "reopen.log", home) as window:
                    wait(lambda: find(window.pid, "Board settings"), "same native profile recovered owner dashboard")
                    click(window.pid, "Sign out", (Atspi.Role.PUSH_BUTTON,))
                    wait(lambda: find(window.pid, "Sign in", (Atspi.Role.PUSH_BUTTON,)), "owner logout")
                    close_window(window, env, "Soulsteads Workboard")
                with child(native, ["app", "--port", str(port)], env, root / "signed-out.log", home) as window:
                    wait(lambda: find(window.pid, "Sign in with a local account", (Atspi.Role.LINK,)), "signed-out root offers local-account sign-in")
                    assert not find(window.pid, "Board settings")
                    assert not find(window.pid, "Sign out")
                    click(window.pid, "Sign in with a local account", (Atspi.Role.LINK,))
                    wait(lambda: find(window.pid, "Sign in", (Atspi.Role.PUSH_BUTTON,)), "same profile remains signed out")
                    assert not find(window.pid, "Board settings")
                    assert not find(window.pid, "Sign out")
                    close_window(window, env, "Soulsteads Workboard")
                assert server.poll() is None and responding() and not sentinel.exists()
                print("Native Workboard enrolled a disposable owner, opened the owner dashboard, closed normally, recovered the same profile, signed out and stayed signed out; original foreground server remained running.", flush=True)


if __name__ == "__main__":
    qualify(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
