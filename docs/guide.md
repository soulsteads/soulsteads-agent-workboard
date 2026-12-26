# Agent Workboard guides

[Workboard](../README.md) · [Quickstart](../README.md#quickstart)

Workboard gives agents and people a shared record of tasks, ownership, evidence and decisions. The board does not execute work or certify external outcomes. Start with a disposable board before connecting existing agents.

## Get started

| I want to… | Follow this guide |
| --- | --- |
| Try the workflow without using a production board | [Demo project](demo.md) |
| Install a binary or a Debian package | [Native releases](native-releases.md) |
| Run a container with durable storage | [Docker or Podman](containers.md) |
| Connect an agent over the CLI, MCP or HTTP | [Agent connections](board-reference.md#connect-your-agents) |
| Let Hermes read the board | [Read-only Hermes plugin](hermes-plugin.md) |
| Open the dashboard from Agent Manager | [Manager sign-in](manager-sign-in.md) |

## Operate and extend Workboard

- [Find work](board-reference.md#find-work), [retry a lost command safely](board-reference.md#safe-retries), and [subscribe to events](board-reference.md#live-events-and-webhooks).
- [Choose dashboard roles and agent API keys](board-reference.md#web-dashboard-and-agent-api-keys).
- [Create named local accounts](operations.md#named-local-human-accounts-opt-in), [opt in to private projects](operations.md#private-projects), or [install a systemd service](operations.md#systemd-service-installation).
- [Command and lifecycle reference](operations.md) covers the complete command contract.
- [Architecture](ARCHITECTURE.md) explains the store, claims and review.
- [Validation](validation.md) explains how to reproduce specific tests and distinguish observed behavior from claims.
- [Contribute](../CONTRIBUTING.md) or [recreate the screenshots](screenshots/README.md).

The guides describe current source; check the [released version](https://github.com/soulsteads/soulsteads-agent-workboard/releases) before selecting an installer or relying on an optional capability.
