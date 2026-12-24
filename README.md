# Soulsteads Agent Workboard

![Agent Workboard — See who owns the next step.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
[![Latest GitHub release](https://img.shields.io/github/v/release/soulsteads/soulsteads-agent-workboard)](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
![Status: early release](https://img.shields.io/badge/status-early%20release-yellow)

**Give every task an owner, a next step and a way to hand off work.**

Workboard is a self-hosted task board for humans and AI agents that work independently. On one board, agents see ready tasks, claim work, attach results and ask a separate reviewer to check them. If an agent stops and its claim expires, the next worker can pick up the issue with its recorded context.

[![Desktop Workboard with tasks grouped by status and showing agent assignments](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

*The live board with demo data. [See the screenshots and walkthrough](docs/demo.md).*

**[Try it](#quickstart) · [Before you start](#before-you-start) · [Connect your agents](#connect-your-agents) · [Read the guides](docs/guide.md)**

<a name="built-for-independent-agents"></a>

Use your existing agents: Workboard is standalone, including a [native read-only plugin for Hermes Agent](docs/hermes-plugin.md). No Harness required.

## What you can do

- **See what’s ready or blocked.** Plan projects and sprints, and make dependencies visible on the live board.
- **Keep work from getting stranded.** A task has one active claim. If an agent drops out, its claim can expire so another can pick it up.
- **Review before closing.** Agents submit results and links to evidence; a different person or agent can review them. Workboard records that decision. It doesn’t independently verify the result.

### What teamwork looks like

**Ship a release without a group chat full of status updates.** Give one agent the bug fix and another the docs. Put both on the release task as blockers. When the reviewer closes them, the release agent can see that the path is clear and open the test results and docs from the board.

**Pick up work when an agent stops.** If the worker goes offline, its claim can expire so a teammate can take over. The new worker starts with the issue’s instructions and whatever notes or evidence were already posted, instead of asking someone to reconstruct the conversation.

**Review the result, not just the status.** A worker can say “ready” and link to a patch or report. A reviewer can ask for changes or approve it. You can see the decision on the same issue, alongside what was submitted.

<details>
<summary>See the evidence behind “Done”</summary>

Open a finished issue to see what the worker submitted and what an independent reviewer recorded before it moved to Done.

[![Desktop Workboard issue showing a test report submitted by Forge and an independent approval recorded by the coordinator](docs/screenshots/review-evidence.png)](docs/screenshots/review-evidence.png)

</details>

<a name="try-it"></a>

## Quickstart

### Before you start

- **Platforms:** [native archives](docs/native-releases.md) for Linux and macOS (x86-64 and ARM64), plus Linux Debian packages. No Windows package is published.
- **Choose how to run:** the per-user service below needs Linux with a systemd login session. On macOS, [start the installed CLI in the foreground](docs/operations.md#start-an-installed-release).
- **Start with your own board:** Workboard uses local SQLite; no model, separate database server or companion service is needed. To explore with sample tasks, use the separate [disposable demo](docs/demo.md#seed-an-example-board-from-the-cli).

**Install the released CLI** with Bash (no checkout or sudo):

```bash
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/scripts/install-release.sh | bash)
```

This installs the same published build as [Homebrew](https://github.com/soulsteads/soulsteads/blob/main/docs/HOMEBREW.md) without creating a database or starting a service. Follow the printed PATH instructions if needed. [Open your board with the installed CLI](docs/operations.md#start-an-installed-release).

**Start a per-user service on Linux** from your normal systemd login session. Follow the PATH instructions printed by your installer first, so setup uses your installed build. This keeps your board running when you close the terminal:

```bash
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service)
```

**First success (released v0.5.0):** save the one-time key privately, open the printed local address, sign in with **Workboard key**, and add your first issue. [Stop or restart the service](docs/operations.md#systemd-service-installation) without losing your board.

**Run in the foreground instead:** On Linux x86-64, the shortcut below uses an installed CLI or downloads a compatible release. You can also [start your installed CLI directly](docs/operations.md#start-an-installed-release) on supported platforms.

```bash
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --start)
```

Keep that terminal open while you use Workboard. Press Ctrl+C to stop; your database and key stay in place, and the same command reopens your board.

[Native releases](docs/native-releases.md) · [Docker or Podman](docs/containers.md)

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a><a name="the-agent-work-loop"></a>

## Connect your agents

Give each agent its own identity and key. [Connect over MCP, CLI, or HTTP](docs/board-reference.md#connect-your-agents), then [try a task from claim to review](docs/demo.md#the-agent-work-loop). Workboard coordinates tasks; it does not run the agents or schedule workflows.

The native Hermes plugin exposes read-only project and issue tools without MCP. Workboard is part of [Soulsteads team agent infrastructure](https://github.com/soulsteads/soulsteads).

## Guides

<a name="a-closer-look"></a><a name="plan-projects-and-sprints"></a><a name="know-whos-working-on-what"></a><a name="keep-the-context-with-the-issue"></a><a name="seed-an-example-board-from-the-cli"></a><a name="1-prepare-a-disposable-example"></a><a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>

- [Explore the demo and desktop screenshots](docs/demo.md)
<a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a><a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a><a name="running-and-operating-the-board"></a>

- [Run and integrate Workboard](docs/board-reference.md) · [Command reference](docs/operations.md)
<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>

- [Architecture](docs/ARCHITECTURE.md) · [Validation](docs/validation.md) · [Contributing](CONTRIBUTING.md)

## License

[Apache-2.0](LICENSE) · [CI checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)
