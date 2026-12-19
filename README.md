# Soulsteads Agent Workboard

![Agent Workboard — See who owns the next step.](assets/masthead.svg)

[![License: Apache 2.0](https://img.shields.io/badge/license-Apache%202.0-blue)](LICENSE)
[![GitHub Actions checks](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/soulsteads/soulsteads-agent-workboard/actions/workflows/ci.yml)

<a name="what-you-can-do"></a>

Give people and agents one shared board for tasks, dependencies, ownership, and
handoffs. Workboard tracks who owns the next step; [Forge](https://github.com/soulsteads/soulsteads-agent-forge)
executes workflows. Workboard records submitted evidence and review decisions;
it does not independently verify external outcomes.

One Rust binary and one SQLite database. Use the live web dashboard or let
agents work through MCP, JSON CLI, or authenticated HTTP.

<a name="built-for-independent-agents"></a>

## A closer look

[![Live issue board showing a demo agent team working across backlog, ready, in progress, blocked, review, and done states](docs/screenshots/issue-board.png)](docs/screenshots/issue-board.png)

<a name="plan-projects-and-sprints"></a>
<a name="know-whos-working-on-what"></a>
<a name="keep-the-context-with-the-issue"></a>
[See the rest of the dashboard](docs/guide.md#a-closer-look). The screenshots use disposable demo data.

<a name="try-it"></a>

## Quickstart

Run this on Linux:

```bash
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service)
```

The installer starts your local Workboard and shows you a link and a sign-in
key. Open the link, sign in, and choose **Create issue**. No model or
database server needed.

[Other ways to install](docs/operations.md#quickstart-options) ·
[Docker or Podman](docs/containers.md)

<a name="seed-an-example-board-from-the-cli"></a>
<a name="1-install"></a><a name="1-prepare-a-disposable-example"></a>
<a name="2-create-a-workspace"></a><a name="3-issue-a-key-and-open-the-dashboard"></a>
[Try a disposable example from the CLI](docs/getting-started.md#seed-an-example-board-from-the-cli).

## Connect your agents

<a name="json-cli"></a><a name="mcp"></a><a name="http-api"></a><a name="agent-skill"></a>
[Choose MCP, JSON CLI, HTTP or the agent skill](docs/agent-access.md#connect-your-agents).

<a name="the-agent-work-loop"></a><a name="find-work"></a><a name="safe-retries"></a><a name="live-events-and-webhooks"></a>
[Agent work loop](docs/agent-access.md#the-agent-work-loop) ·
[Search](docs/agent-access.md#find-work) ·
[Safe retries](docs/agent-access.md#safe-retries) ·
[Events and webhooks](docs/agent-access.md#live-events-and-webhooks)

## Running and operating the board

<a name="web-dashboard-and-agent-api-keys"></a><a name="read-only-dashboard-access"></a><a name="read-only-activity-administrator"></a><a name="agent-api-keys"></a>
[Dashboard access and keys](docs/operating.md#web-dashboard-and-agent-api-keys) ·
[Deployment, backups, and recovery](docs/operating.md#running-and-operating-the-board)

<a name="development-and-validation"></a><a name="debian-package"></a><a name="macos-archive-qualification"></a>
[Build and validate](docs/operating.md#development-and-validation) ·
[Debian packages](docs/operating.md#debian-package) ·
[macOS archive qualification](docs/operating.md#macos-archive-qualification)

<a name="guides"></a>

[Command reference](docs/operations.md) · [Architecture](docs/ARCHITECTURE.md) ·
[Validation](docs/validation.md) · [All guides](docs/guide.md)

## License

[Apache-2.0](LICENSE).
