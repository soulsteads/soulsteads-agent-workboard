"""Exercise opt-in first-owner enrollment against the actual disposable Workboard CLI."""
import errno
import os
from pathlib import Path
import pty
import queue
import re
import select
import time
import subprocess
import tempfile
import threading

from playwright.sync_api import expect, sync_playwright


def issue_code(args, env):
    master, slave = pty.openpty()
    try:
        proc = subprocess.Popen(args + ["accounts", "issue-enrollment"], stdin=subprocess.DEVNULL,
                                stdout=slave, stderr=subprocess.DEVNULL, env=env)
    finally:
        os.close(slave)
    try:
        data = bytearray()
        deadline = time.monotonic() + 15
        while True:
            assert select.select([master], [], [], max(0, deadline-time.monotonic()))[0], "Host issuance timed out"
            try:
                chunk = os.read(master, 4096)
            except OSError as exc:
                if exc.errno == errno.EIO:
                    break
                raise
            if not chunk:
                break
            data.extend(chunk)
        assert proc.wait(timeout=15) == 0, "Host issuance failed"
        match = re.search(rb"One-time enrollment code \(valid for 30 minutes\): ([A-Za-z0-9_-]{43})", data)
        assert match, "Host issuance did not return a code on the terminal"
        return match.group(1).decode()
    finally:
        os.close(master)
        if proc.poll() is None:
            proc.kill()
            proc.wait()


def run_server(args, env):
    process = subprocess.Popen(args + ["web", "--listen", "127.0.0.1:0", "--human-dev-allow-http-loopback"],
                               stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, env=env)
    lines = queue.Queue()
    threading.Thread(target=lambda: lines.put(process.stderr.readline()), daemon=True).start()
    try:
        line = lines.get(timeout=15)
        assert "http://127.0.0.1:" in line, "Workboard listener did not start"
        return process, "http://" + line.split("http://", 1)[1].split()[0]
    except BaseException:
        process.terminate()
        process.wait(timeout=15)
        raise


def validate_foreground_recovery(binary, browser):
    """Do not leave a pending local owner locked out after closing a one-use form."""
    with tempfile.TemporaryDirectory(prefix="workboard-first-owner-") as temp:
        root = Path(temp).resolve()
        # No pre-existing credentials, remote context or graphical opener.
        env = {"HOME": str(root), "PATH": os.defpath}
        humans = root / ".soulsteads/workboard/humans"
        launcher = humans / "open-setup.html"
        process = subprocess.Popen(
            [str(binary), "setup", "--foreground", "--port", "0"], env=env,
            stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True,
        )
        try:
            lines = queue.Queue()
            threading.Thread(target=lambda: lines.put(process.stderr.readline() + process.stderr.readline()),
                             daemon=True).start()
            match = re.search(r"http://127\.0\.0\.1:\d+", lines.get(timeout=15))
            assert match and launcher.is_file(), "Foreground owner setup did not start"
            origin = match.group()
            with browser.new_context(viewport={"width": 375, "height": 812}) as context:
                page = context.new_page()
                page.goto(origin + "/human")
                expect(page.locator("#owner-next-step")).to_contain_text("private Workboard setup launcher")
                page.goto(launcher.as_uri(), wait_until="commit")
                form = page.locator("#human-enrollment")
                expect(form).to_be_visible()
                expect(page).to_have_url(origin + "/human")
                assert not launcher.exists()
                expect(page.locator("#owner-code")).to_be_hidden()
                username = form.get_by_label("Username", exact=True)
                password = form.get_by_label("Password", exact=True)
                submit = form.get_by_role("button", name="Create account")
                error = form.get_by_role("alert")
                expect(username).to_be_focused()
                expect(page.locator("#owner-name-help")).to_be_visible()
                expect(page.locator("#owner-password-help")).to_be_visible()
                posts = []
                page.on("request", lambda req: posts.append(req.url) if req.method == "POST" else None)
                username.fill("Upper Case")
                password.fill("Synthetic private owner phrase")
                submit.click()
                expect(error).to_contain_text("username")
                expect(username).to_be_focused()
                assert password.input_value() == "Synthetic private owner phrase"
                username.fill("owner-7")
                for value, message in [("short", "longer"), ("é" * 129, "Shorten"), ("passphrase\tcontrol", "control")]:
                    password.fill(value)
                    submit.click()
                    expect(error).to_contain_text(message)
                    expect(password).to_be_focused()
                    expect(username).to_have_value("owner-7")
                assert not posts, "Invalid input should preserve the form without submitting it"

                page.reload()
                expect(page.locator("#owner-next-step")).to_contain_text("window that opened")
                expect(page.locator("#owner-code")).to_be_hidden()
                page.get_by_text("Get a new enrollment code", exact=True).click()
                expect(page.locator("#owner-code-help > code")).to_contain_text("accounts issue-enrollment")
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
                args = [str(binary), "--human-auth-dir", str(humans)]
                code = issue_code(args, env)
                page.get_by_role("button", name="Check setup again").click()
                page.get_by_label("One-time enrollment code").fill(code)
                username.fill("owner-7")
                password.fill("Synthetic private owner phrase")
                submit.click()
                expect(page.locator("#human-login")).to_be_visible()
                expect(page.locator("#owner-code-help")).to_be_hidden()
                assert posts == [origin + "/api/human/enroll"]
                assert not launcher.exists()
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=15)
    print("Chromium: first-owner field validation, consumed launcher and private terminal recovery passed.")


def validate_owner_enrollment(binary, chromium):
    env = {key: value for key, value in os.environ.items()
           if key not in {"WORKBOARD_API_KEY", "WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256",
                          "WORKBOARD_DASHBOARD_VIEWER_KEY_SHA256"}}
    password = "Synthetic private owner phrase"
    with tempfile.TemporaryDirectory(prefix="owner-enrollment-") as temp:
        root = Path(temp).resolve()
        humans = root / "humans"
        humans.mkdir(mode=0o700)
        args = [str(binary), "--db", str(root / "board.sqlite3"), "--human-auth-dir", str(humans)]
        refused = subprocess.run(args + ["accounts", "issue-enrollment"], capture_output=True, env=env, timeout=15)
        assert refused.returncode != 0 and not (humans / "accounts.sqlite3").exists()
        previous = issue_code(args, env)
        code = issue_code(args, env)
        assert previous != code
        process, origin = run_server(args, env)
        try:
            with sync_playwright() as p:
                with p.chromium.launch(executable_path=chromium, chromium_sandbox=True) as browser:
                    validate_foreground_recovery(binary, browser)
                    with browser.new_context(viewport={"width": 411, "height": 814}) as context:
                        page = context.new_page()
                        # A stale tab label from an older installation is not
                        # authority and must not hide a fresh pending setup.
                        page.add_init_script("sessionStorage.setItem('workboard-human-binding','synthetic-stale-browser-label')")
                        page.goto(origin + "/?project=QA&issue=QA-1")
                        page.get_by_role("link", name="Sign in with a local account").click()
                        expect(page.get_by_role("heading", name="Create the first owner account")).to_be_visible()
                        bookmark = origin + "/human#project=QA&issue=QA-1"
                        expect(page).to_have_url(bookmark)
                        for proof in (previous, code):
                            page.get_by_label("One-time enrollment code").fill(proof)
                            page.locator("#human-enrollment").get_by_label("Username", exact=True).fill("operator")
                            page.locator("#human-enrollment").get_by_label("Password", exact=True).fill(password)
                            page.get_by_role("button", name="Create account").click()
                            if proof == previous:
                                expect(page.get_by_text("Could not confirm owner enrollment", exact=False)).to_be_visible()
                                expect(page.get_by_role("heading", name="Create the first owner account")).to_be_visible()
                        expect(page.get_by_role("heading", name="Sign in")).to_be_visible()
                        expect(page.get_by_label("One-time enrollment code")).to_be_hidden()
                        expect(page).to_have_url(bookmark)
                        page.locator("#human-login").get_by_label("Password", exact=True).fill(password)
                        page.get_by_role("button", name="Sign in").click()
                        expect(page.get_by_text("operator · account admin · enabled", exact=True)).to_be_visible()
                        expect(page).to_have_url(bookmark)
                        page.get_by_role("button", name="Sign out").click()
                        expect(page.get_by_role("heading", name="Sign in")).to_be_visible()
                        page.locator("#human-login").get_by_label("Username", exact=True).fill("operator")
                        page.locator("#human-login").get_by_label("Password", exact=True).fill(password)
                        page.get_by_role("button", name="Sign in").click()
                        expect(page.get_by_text("operator · account admin · enabled", exact=True)).to_be_visible()
                    process.terminate()
                    process.wait(timeout=15)
                    process, origin = run_server(args, env)
                    with browser.new_context() as context:
                        page = context.new_page()
                        page.goto(origin + "/human")
                        expect(page.get_by_role("heading", name="Sign in")).to_be_visible()
                        expect(page.get_by_label("One-time enrollment code")).to_be_hidden()
                        page.locator("#human-login").get_by_label("Username", exact=True).fill("operator")
                        page.locator("#human-login").get_by_label("Password", exact=True).fill(password)
                        page.get_by_role("button", name="Sign in").click()
                        expect(page.get_by_text("operator · account admin · enabled", exact=True)).to_be_visible()
                        page.get_by_role("button", name="Sign out").click()
                        expect(page.get_by_role("heading", name="Sign in")).to_be_visible()
        finally:
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=15)
    print("Actual Workboard CLI + Chromium: opted-in owner enrollment, reissue, sign-in, sign-out, restart, re-login passed.")


if __name__ == "__main__":
    import sys
    validate_owner_enrollment(Path(sys.argv[1]).resolve(strict=True), sys.argv[2] if len(sys.argv) > 2 else None)
