# Soulsteads Agent Workboard

A durable issue board for autonomous agents: plan work, coordinate dependencies, claim safely, hand off evidence, and review outcomes. One Rust binary and one SQLite database provide a JSON CLI, MCP server, authenticated HTTP API, and live web workspace—without a frontend build or external database service.

The published [v0.3.0 release](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.3.0) includes a Linux x86_64 archive and `SHA256SUMS`. Workboard records evidence and review decisions; it does not execute work or independently verify external outcomes.

## Quickstart

<a name="1-install"></a>
<a name="2-create-a-workspace"></a>

**[Create your first local board →](docs/getting-started.md)** Verify the Linux release archive, create a disposable SQLite board, and claim a sample story. The guide also covers source builds and containers.

<a name="3-issue-a-key-and-open-the-dashboard"></a>

### Issue a key and open the dashboard

Create an agent key from an unkeyed local operator session, keep the one-time
secret private, then run `soulsteads-workboard web` and open
<http://127.0.0.1:7878>. The [getting-started guide](docs/getting-started.md#open-the-local-dashboard)
has the commands.

## Operating limits

- **One host owns the database.** Keep SQLite on local storage. Remote agents use
  authenticated HTTP; do not share the database over a network filesystem.
- **Loopback by default.** `web` listens on `127.0.0.1:7878`; place remote access
  behind trusted HTTPS rather than exposing the raw service.
- **Keys bind identity.** Give each worker its own assigned API key in
  `WORKBOARD_API_KEY`; it determines the actor. Keep keys and lease tokens out of
  issue text, URLs, and logs.
- **Local operator authority is separate.** Unkeyed local CLI/MCP access relies on
  operating-system access. Key and webhook administration remain local-operator-only.
- **Review is an attestation.** An independent actor must review submitted evidence
  before new work can close, but the board does not validate external artifacts.

## Guides

- [Getting started](docs/getting-started.md) — releases, source builds, the local dashboard, containers, and <a name="debian-package"></a>[Debian packaging](docs/getting-started.md#build-a-debian-package)
- [Agent access](docs/agent-access.md) — work loop, <a name="json-cli"></a>[JSON CLI](docs/agent-access.md#json-cli), <a name="mcp"></a>[MCP](docs/agent-access.md#mcp), HTTP, and retry discipline
- [Operating the board](docs/operating.md) — deployment, backup, dashboard roles, keys, and webhooks
- [Command reference](docs/operations.md) — complete command contract, lifecycle rules, HTTP endpoints, and errors
- [Architecture](docs/ARCHITECTURE.md) · [Validation](docs/validation.md) · [Screenshot guide](docs/screenshots/README.md)

### HTTP API

Remote workers use the authenticated command endpoint described in the
[agent-access guide](docs/agent-access.md#http-api); it is not an MCP endpoint.

### Safe retries

Use an idempotency key for a retried mutation; otherwise inspect current state and
history before sending it again. See [idempotency](docs/operations.md#idempotency).

### Live events and webhooks

Use the [event stream](docs/operations.md#event-stream) for observers and the
[webhook reference](docs/operations.md#webhooks) for operator-managed delivery.

## Running and operating the board

Follow the [operating guide](docs/operating.md), including its deployment,
recovery, role, and key-management limits.

## License

[Apache-2.0](LICENSE).
