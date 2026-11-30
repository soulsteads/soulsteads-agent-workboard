# /// script
# requires-python = ">=3.11"
# dependencies = ["playwright>=1.58,<2"]
# ///
"""Browser integration test of the installed web dashboard and authenticated API.

uv run --locked scripts/validate_web.py target/debug/soulsteads-workboard
Use --install-browser to install the Chromium version in the locked test environment
(or set WORKBOARD_CHROMIUM to an existing Chromium executable).
All agents, API keys and work are disposable fixtures in a temporary database.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import queue
import secrets
import subprocess
import tempfile
import threading
import sys
import urllib.error
import urllib.request

from playwright.sync_api import sync_playwright, expect


def contrast_ratio(foreground: str, background: str) -> float:
    def rgba(color: str) -> tuple[list[float], float]:
        components = [float(component.strip()) for component in color[color.index("(") + 1 : color.rindex(")")].split(",")]
        assert len(components) in (3, 4), color
        return components[:3], components[3] if len(components) == 4 else 1

    foreground_channels, foreground_alpha = rgba(foreground)
    background_channels, _ = rgba(background)
    channels = [
        (foreground_channel * foreground_alpha + background_channel * (1 - foreground_alpha)) / 255
        for foreground_channel, background_channel in zip(foreground_channels, background_channels)
    ]
    linear = [channel / 12.92 if channel <= 0.04045 else ((channel + 0.055) / 1.055) ** 2.4 for channel in channels]
    foreground_luminance = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2]
    background_luminance = sum(
        weight * (channel / 255 / 12.92 if channel / 255 <= 0.04045 else ((channel / 255 + 0.055) / 1.055) ** 2.4)
        for weight, channel in zip((0.2126, 0.7152, 0.0722), background_channels)
    )
    light, dark = sorted((foreground_luminance, background_luminance), reverse=True)
    return (light + 0.05) / (dark + 0.05)


def validate_activity_sign_in(browser, origin, activity_key, issue_keys):
    context = browser.new_context(viewport={"width": 390, "height": 844})
    try:
        page = context.new_page()
        requests = []
        page.on("request", lambda request: requests.append((request.method, request.url)))
        page.goto(origin)
        # Keep the same form and submit button as ordinary Workboard sign-in.
        field = page.locator("#auth-form input[type=password]")
        expect(field).to_be_visible()
        assert not any("/api/" in url for _, url in requests)
        field.fill("wba_" + secrets.token_hex(32))
        page.get_by_role("button", name="Connect to workboard").click()
        expect(page.get_by_role("alert").filter(has_text="administrator key is invalid")).to_be_visible()
        field.fill(activity_key)
        page.get_by_role("button", name="Connect to workboard").click()
        expect(page.get_by_role("heading", name="Issue board", exact=True)).to_be_visible(timeout=3000)
        expect(page.get_by_role("navigation", name="Workspace views")).to_be_visible()
        expect(page.get_by_label("Project", exact=True)).to_have_value("AG")
        page.get_by_label("Project", exact=True).select_option("LAB")
        expect(page.locator("#breadcrumb")).to_have_text("Research lab")
        expect(page.locator(".issue-card")).to_have_count(1)
        page.locator(".issue-card").click(timeout=3000)
        expect(page.get_by_role("heading", name="Comments & handoffs")).to_be_visible()
        expect(page.locator("#detail-content")).to_contain_text("Activity fixture")
        page.keyboard.press("Escape")
        page.get_by_role("button", name="Agents", exact=False).filter(has=page.locator(".nav-count")).click()
        expect(page.get_by_role("heading", name="Agents", exact=True)).to_be_visible()
        page.get_by_role("button", name="Activity", exact=True).click()
        heading = page.get_by_role("heading", name="All-agent activity")
        expect(heading).to_be_visible(timeout=3000)
        assert page.url.split("?", 1)[0].rstrip("/") == origin
        expect(field).to_have_value("")
        events = page.locator("#admin-events li")
        expect(events).to_have_count(100)
        expect(page.locator("#admin-events")).to_contain_text("forge")
        expect(page.locator("#admin-events")).to_contain_text("atlas")
        for key in issue_keys:
            expect(page.locator("#admin-events")).to_contain_text(key)
        expect(page.locator("#admin-events")).not_to_contain_text("Private fixture comment")
        page.get_by_role("button", name="Load older events").click()
        expect(events.nth(100)).to_be_visible()
        assert page.evaluate("!sessionStorage.getItem('workboard-key') && localStorage.length === 0")
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        api_requests = [(method, url) for method, url in requests if "/api/" in url]
        assert all(method == "GET" and url.startswith(origin + "/api/admin/") for method, url in api_requests)
        for path in ("/api/admin/overview", "/api/admin/issues/", "/api/admin/activity"):
            assert any(url.startswith(origin + path) for _, url in api_requests), path
        page.get_by_role("button", name="Sign out", exact=True).click()
        expect(field).to_be_visible()
        expect(events).to_have_count(0)
        expect(heading).not_to_be_visible()
        assert "Activity fixture" not in page.content()
        page.reload()
        expect(field).to_be_visible()
        expect(field).to_have_value("")
    finally:
        context.close()


def validate(binary, screenshots, chromium):
    with tempfile.TemporaryDirectory(prefix="workboard-web-") as temp:
        database = Path(temp) / "web.sqlite3"

        def cli(command, actor="coordinator"):
            response = subprocess.run([str(binary), "--db", str(database), "--actor", actor, "run"],
                                      input=json.dumps(command), capture_output=True, text=True, check=True)
            return json.loads(response.stdout)["result"]

        def create(kind, title, **extra):
            return cli({"op": "issue_create", "project": "AG", "kind": kind, "title": title, **extra})

        def transition(issue, state):
            if state in ("in_review", "done") and issue["state"] != "in_review":
                issue = cli({"op":"issue_submit", "key":issue["key"], "expected_revision":issue["revision"], "summary":"Browser fixture result", "evidence":[{"reference":"test://browser/receipt", "summary":"Inspect fixture receipt"}]}, issue["assignee"])
            if state == "in_review": return issue
            if state == "done":
                issue = cli({"op":"issue_review", "key":issue["key"], "expected_revision":issue["revision"], "submission_id":issue["submission"]["id"], "approved":True, "note":"Separate reviewer checked browser fixture"})
            return cli({"op": "issue_transition", "key": issue["key"], "expected_revision": issue["revision"], "state": state})

        cli({"op": "agent_register", "id": "coordinator", "name": "Coordinator", "capabilities": ["planning", "triage"]})
        for actor, name, capabilities in [("forge", "Forge", ["rust", "infrastructure"]), ("atlas", "Atlas", ["research", "planning"]), ("sentinel", "Sentinel", ["testing", "validation"])]:
            cli({"op": "agent_register", "id": actor, "name": name, "capabilities": capabilities})
        cli({"op": "project_create", "key": "AG", "name": "Agent platform", "description": "Building the infrastructure for independent agents."})
        cli({"op": "project_create", "key": "LAB", "name": "Research lab"})
        key = cli({"op": "api_key_create", "agent": "coordinator", "label": "Disposable browser validation"})
        forge_key = cli({"op": "api_key_create", "agent": "forge", "label": "Disposable HTTP validation"})
        epic = create("epic", "A shared workspace for autonomous agents", priority="high", labels=["platform"])
        story = create("story", "Coordinate work with atomic issue claims", parent=epic["key"], priority="high", labels=["coordination", "rust"], description="Agents need a reliable way to pick up work without duplicate execution.", acceptance_criteria=["Only one agent can claim an issue", "Expired claims can be recovered"], metadata={"repository": "soulsteads-agent-workboard"})
        story = transition(story, "ready")
        claim = cli({"op": "issue_claim", "project": "AG", "key": story["key"]}, "forge")["claimed"]
        cli({"op": "comment_add", "key": story["key"], "body": "Atomic selection is implemented. Validating the cross-process race test now."}, "forge")
        bug = create("bug", "Recover work after a worker disconnects", parent=epic["key"], priority="critical", assignee="sentinel", labels=["reliability"])
        bug = transition(bug, "ready")
        bug = transition(bug, "blocked")
        ready = create("task", "Document the agent handoff protocol", assignee="atlas", labels=["docs"])
        ready = transition(ready, "ready")
        review = create("story", "Capture validation evidence on issues", assignee="sentinel", labels=["observability"])
        for state in ["ready", "in_progress", "in_review"]:
            review = transition(review, state)
        done = create("task", "Persist board state across restarts", assignee="forge", labels=["storage"])
        for state in ["ready", "in_progress", "done"]:
            done = transition(done, state)
        create("spike", "Explore agent capability-based routing", assignee="atlas", labels=["research"])
        injection = create("bug", "<img src=x onerror=alert('xss')>", description="<script>alert('unsafe')</script>")
        cli({"op": "link_add", "source": ready["key"], "target": bug["key"], "kind": "blocks"})
        activity_key = "wba_" + secrets.token_hex(32)
        env = {**os.environ, "WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256": hashlib.sha256(activity_key.encode()).hexdigest()}
        process = subprocess.Popen([str(binary), "--db", str(database), "web", "--listen", os.environ.get("WORKBOARD_TEST_LISTEN", "127.0.0.1:0")], stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=env)
        lines = queue.Queue()
        def read_lines():
            for line in process.stderr:
                lines.put(line)
        threading.Thread(target=read_lines, daemon=True).start()
        try:
            line = lines.get(timeout=15)
            assert "http://" in line, line
            url = line.split("http://", 1)[1].split()[0]
            origin = "http://" + url
            request = urllib.request.Request(origin + "/api/commands",
                data=json.dumps({"op": "issue_heartbeat", "key": story["key"], "lease_token": claim["lease"]["token"]}).encode(),
                headers={"Authorization": "Bearer " + forge_key["api_key"], "Content-Type": "application/json"})
            with urllib.request.urlopen(request, timeout=10) as response:
                assert json.load(response)["assignee"] == "forge"
            with sync_playwright() as p:
                browser = p.chromium.launch(**({"executable_path": chromium} if chromium else {}))

                context = browser.new_context(viewport={"width": 1440, "height": 1000})
                page = context.new_page()
                errors = []
                page.on("pageerror", lambda error: errors.append(str(error)))
                page.goto(origin)
                expect(page.get_by_role("heading", name="Your agents, in view.")).to_be_visible()
                page.get_by_label("Workboard key", exact=True).fill("invalid")
                page.get_by_role("button", name="Connect to workboard").click()
                expect(page.locator("#auth-error")).to_contain_text("invalid")
                page.get_by_label("Workboard key", exact=True).fill(key["api_key"])
                page.get_by_role("button", name="Connect to workboard").click()
                expect(page.locator("#auth-dialog")).not_to_be_visible()
                expect(page.locator(".issue-card")).to_have_count(8)
                expect(page.locator("#connection")).to_have_text("Live")
                # The shipped surface is a bright operator workspace with a fixed desktop
                # sidebar, an indigo selected state, and enough contrast for status text.
                expect(page.locator("body")).to_have_css("background-color", "rgb(245, 247, 251)")
                expect(page.locator(".topbar")).to_have_css("background-color", "rgb(20, 33, 58)")
                expect(page.locator(".nav-item.selected")).to_have_css("background-color", "rgb(238, 237, 255)")
                expect(page.locator(".nav-item.selected")).to_have_css("color", "rgb(20, 33, 58)")
                assert page.locator(".sidebar").bounding_box()["width"] >= 220
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), "desktop page overflows"
                colors = page.evaluate("""() => {
                    const selected = document.querySelector('.nav-item.selected');
                    const connect = document.querySelector('#connect');
                    return {
                      selectedForeground: getComputedStyle(selected).color,
                      selectedBackground: getComputedStyle(selected).backgroundColor,
                      actionForeground: getComputedStyle(connect).color,
                      actionBackground: getComputedStyle(connect).backgroundColor,
                    };
                }""")
                assert contrast_ratio(colors["selectedForeground"], colors["selectedBackground"]) >= 4.5
                assert contrast_ratio(colors["actionForeground"], colors["actionBackground"]) >= 4.5
                # A keyboard user must see a focus outline against the dark topbar, not
                # merely the indigo outline that works on the light sidebar.
                sign_out = page.locator("#sign-out")
                refresh = page.locator("#refresh")
                sign_out.focus()
                page.keyboard.press("Tab")
                assert page.evaluate("document.activeElement === document.querySelector('#refresh')")
                refresh_focus = page.evaluate("""() => {
                    const control = document.activeElement;
                    const topbar = control.closest('.topbar');
                    const style = getComputedStyle(control);
                    return { color: style.outlineColor, width: style.outlineWidth, background: getComputedStyle(topbar).backgroundColor };
                }""")
                assert refresh_focus["width"] == "3px", refresh_focus
                assert contrast_ratio(refresh_focus["color"], refresh_focus["background"]) >= 3, refresh_focus
                page.keyboard.press("Shift+Tab")
                assert page.evaluate("document.activeElement === document.querySelector('#sign-out')")
                sign_out_focus = page.evaluate("""() => {
                    const control = document.activeElement;
                    const topbar = control.closest('.topbar');
                    const style = getComputedStyle(control);
                    return { color: style.outlineColor, width: style.outlineWidth, background: getComputedStyle(topbar).backgroundColor };
                }""")
                assert sign_out_focus["width"] == "3px", sign_out_focus
                assert contrast_ratio(sign_out_focus["color"], sign_out_focus["background"]) >= 3, sign_out_focus
                # System forced-colors must keep a visible focus indicator rather than
                # preserving the authored light topbar outline.
                page.emulate_media(forced_colors="active")
                refresh.focus()
                forced_focus = page.evaluate("""() => {
                    const control = document.activeElement;
                    const style = getComputedStyle(control);
                    return { color: style.outlineColor, width: style.outlineWidth, background: getComputedStyle(control.closest('.topbar')).backgroundColor };
                }""")
                assert forced_focus["width"] == "3px", forced_focus
                assert contrast_ratio(forced_focus["color"], forced_focus["background"]) >= 3, forced_focus
                page.emulate_media(forced_colors="none")
                # Keyboard activation is the same functional path as pointer navigation,
                # and uses the visible indigo focus treatment rather than color alone.
                board_nav = page.get_by_role("button", name="Issue board", exact=False)
                board_nav.focus()
                page.keyboard.press("Tab")
                assert page.evaluate("document.activeElement === document.querySelector('[data-view=agents]')")
                focus = page.evaluate("""() => {
                    const style = getComputedStyle(document.activeElement);
                    return { color: style.outlineColor, width: style.outlineWidth, offset: style.outlineOffset };
                }""")
                assert focus == {"color": "rgb(67, 56, 202)", "width": "3px", "offset": "3px"}, focus
                page.keyboard.press("Enter")
                expect(page.get_by_role("heading", name="Agents", exact=True)).to_be_visible()
                board_nav.focus()
                page.keyboard.press("Space")
                expect(page.get_by_role("heading", name="Issue board")).to_be_visible()
                expect(page.locator(".issue-card")).to_have_count(8)
                if screenshots:
                    Path(screenshots).mkdir(parents=True, exist_ok=True)
                    page.screenshot(path=str(Path(screenshots) / "board-desktop.png"), full_page=True)
                page.get_by_role("searchbox", name="Search issues").fill("atomic")
                expect(page.locator(".issue-card")).to_have_count(1)
                page.get_by_role("button", name=f"{story['key']}: {story['title']}", exact=True).click()
                expect(page.locator("#detail-title")).to_have_text(story["title"])
                expect(page.locator("#detail-content")).to_contain_text("Atomic selection is implemented")
                expect(page.locator("#detail-content")).to_contain_text("Only one agent can claim an issue")
                assert claim["lease"]["token"] not in page.content()
                if screenshots:
                    page.screenshot(path=str(Path(screenshots) / "issue-detail.png"), full_page=True)
                page.get_by_role("button", name="Close issue details").click()
                page.get_by_role("button", name="Clear filters").click()
                page.get_by_role("button", name=f"{done['key']}: {done['title']}", exact=True).click()
                expect(page.locator("#detail-content")).to_contain_text("Submitted evidence")
                expect(page.locator("#detail-content")).to_contain_text("Independent review")
                expect(page.locator("#detail-content")).to_contain_text("does not verify external outcomes")
                page.get_by_text("Submitted issue snapshot", exact=True).click()
                expect(page.locator("#detail-content")).to_contain_text(done["title"])
                if screenshots:
                    page.screenshot(path=str(Path(screenshots) / "evidence-review.png"), full_page=True)
                page.keyboard.press("Escape")
                page.get_by_label("Filter by agent").select_option("atlas")
                expect(page.locator(".issue-card")).to_have_count(2)
                page.get_by_role("button", name="Clear filters").click()
                page.get_by_label("Filter by issue type").select_option("spike")
                expect(page.locator(".issue-card")).to_have_count(1)
                page.get_by_role("button", name="Clear filters").click()
                page.get_by_role("button", name="Agents", exact=False).filter(has=page.locator(".nav-count")).click()
                expect(page.locator(".agent-card")).to_have_count(4)
                if screenshots:
                    page.screenshot(path=str(Path(screenshots) / "agents-desktop.png"), full_page=True)
                page.get_by_role("button", name="Activity", exact=False).click()
                expect(page.locator(".activity-list")).to_contain_text("claimed work")
                page.get_by_role("button", name="Issue board", exact=False).click()
                # A real CLI mutation must become visible without pressing Refresh.
                live = create("task", "Live refresh integration evidence", labels=["browser-test"])
                expect(page.get_by_role("button", name=f"{live['key']}: {live['title']}", exact=True)).to_be_visible(timeout=10000)
                page.get_by_role("searchbox", name="Search issues").fill("nothing-matches-10487")
                expect(page.get_by_role("heading", name="No matching issues")).to_be_visible()
                page.get_by_role("button", name="Clear filters").click()
                page.get_by_label("Project", exact=True).select_option("LAB")
                expect(page.get_by_role("heading", name="A little quiet. Ready for what’s next.")).to_be_visible()
                page.get_by_label("Project", exact=True).select_option("AG")
                expect(page.locator(".issue-card")).to_have_count(9)
                # Rendering hostile issue text must not interpret markup or script.
                assert page.locator("img[src=x]").count() == 0
                page.get_by_role("searchbox", name="Search issues").fill("<img")
                page.locator(".issue-card").click()
                expect(page.locator("#detail-title")).to_have_text(injection["title"])
                assert page.locator("#detail-content script").count() == 0
                page.keyboard.press("Escape")
                page.get_by_role("button", name="Clear filters").click()
                # On phones the sidebar becomes a compact header while the wide board
                # retains its own horizontal scroll region. Neither 320px nor 390px
                # screens may widen the document.
                page.set_viewport_size({"width": 320, "height": 844})
                expect(page.locator(".sidebar")).to_be_visible()
                expect(page.locator(".sidebar")).to_have_css("position", "static")
                expect(page.locator(".sidebar nav")).to_have_css("display", "flex")
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), "320px page overflows"
                assert page.locator(".board").evaluate("board => board.scrollWidth > board.clientWidth"), "board lost its local horizontal scroll"
                page.set_viewport_size({"width": 390, "height": 844})
                expect(page.locator(".sidebar")).to_be_visible()
                if screenshots:
                    page.screenshot(path=str(Path(screenshots) / "board-mobile.png"), full_page=True)
                assert page.evaluate("document.documentElement.scrollWidth <= innerWidth"), "390px page overflows"
                page.get_by_role("searchbox", name="Search issues").fill("atomic")
                page.locator(".issue-card").click()
                expect(page.locator("#detail-title")).to_have_text(story["title"])
                assert page.locator("#issue-dialog").bounding_box()["width"] <= 390
                page.keyboard.press("Escape")
                page.get_by_role("button", name="Sign out").click()
                expect(page.locator("#auth-dialog")).to_be_visible()
                assert "Atomic selection is implemented" not in page.content()
                page.get_by_label("Workboard key", exact=True).fill(key["api_key"])
                page.get_by_role("button", name="Connect to workboard").click()
                expect(page.locator("#auth-dialog")).not_to_be_visible()
                cli({"op": "api_key_revoke", "id": key["key"]["id"]})
                expect(page.locator("#auth-dialog")).to_be_visible(timeout=10000)
                expect(page.locator("#auth-error")).to_contain_text("revoked")
                assert not errors, errors
                context.close()
                lab_issue = cli({"op": "issue_create", "project": "LAB", "kind": "task", "title": "Activity fixture"})
                issue_keys = [story["key"], lab_issue["key"]]
                for i in range(101):
                    cli({"op": "comment_add", "key": issue_keys[i % 2], "body": f"Private fixture comment {i}"},
                        "forge" if i % 2 == 0 else "atlas")
                validate_activity_sign_in(browser, origin, activity_key, issue_keys)
                browser.close()
            print("PASS: real Chromium login, keyboard navigation and focus treatment, contrast, responsive sidebar/board, key rejection/revocation, project switching, filters, issue detail, agents, all-agent activity sign-in and pagination, live CLI updates, XSS-safe text, mobile layout and sign-out")
        finally:
            process.terminate()
            try:
                process.wait(timeout=10)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", default="target/debug/soulsteads-workboard")
    parser.add_argument("--install-browser", action="store_true", help="Install matching Chromium before validation")
    parser.add_argument("--with-deps", action="store_true", help="Install Chromium system dependencies too (Linux/CI)")
    parser.add_argument("--screenshots", help="Optional directory for desktop/mobile QA screenshots")
    parser.add_argument("--chromium", default=os.environ.get("WORKBOARD_CHROMIUM"), help="Use an already installed Chromium executable")
    args = parser.parse_args()
    if args.install_browser:
        subprocess.run([sys.executable, "-m", "playwright", "install", "chromium"] + (["--with-deps"] if args.with_deps else []), check=True)
    validate(Path(args.binary).resolve(strict=True), args.screenshots, args.chromium)
