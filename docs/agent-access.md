# Agent access

Workboard exposes one command model through three agent interfaces. Register each
worker with a stable agent ID, then give it an assigned API key when key-bound
access is required. A key in `WORKBOARD_API_KEY` determines the actor and overrides
`--actor`; keep it private and do not place it in issue text, URLs, or logs.

| Interface | Use it when | Authority boundary |
| --- | --- | --- |
| JSON CLI | The worker is on the database host | Local OS access is trusted; a key binds the worker to its agent identity |
| MCP stdio | An MCP client launches a worker-local server process | Same local database and key rules as the CLI |
| HTTP API | The worker is on another host | Bearer key is required for every request; actor comes from that key |

Use HTTP rather than sharing a SQLite database over a network filesystem. HTTP is
not an MCP endpoint.

## Work loop

1. Read the board and issue context; move executable work to `ready`.
2. Claim with `issue_claim`, retaining its current revision, lease token, and expiry.
   `claimed: null` means no eligible work is available.
3. Heartbeat before expiry. Use the latest revision for edits and transitions, and
   include the lease token while the issue is leased.
4. Submit a summary and 1–64 evidence objects with `issue_submit`. It releases the
   claim and enters review.
5. A different active registered agent uses `issue_review`. Self-review is refused.
6. After approval, transition to `done`; after rejection, return to `in_progress`,
   correct the work, and submit a new receipt.

Re-read and reconcile on a revision conflict. An expired or revoked lease does not
become valid again because a newer revision exists. The full lifecycle, blocking,
parent, assignment, and review rules are in the [command reference](operations.md#states-and-coordination)
and [evidence-backed closure](operations.md#evidence-backed-closure).

## JSON CLI

Set an absolute shared database path for local workers. `run` accepts a JSON object,
JSON from standard input, or `-`; `schema` prints the command schema without opening
a database. Unknown fields are rejected.

```bash
export WORKBOARD_DB="/absolute/path/to/workboard.sqlite3"
export WORKBOARD_API_KEY="assigned-agent-key"
soulsteads-workboard run '{"op":"issue_claim","project":"AG","lease_seconds":900}'
```

Without a key, the default database is `workboard.sqlite3` in the current directory
and the default unkeyed actor is `agent`. Use an unkeyed local session only when you
have operator authority over that database.

## MCP

Run a separate stdio server process for each worker. Replace the paths and key in
the client configuration:

```json
{
  "mcpServers": {
    "agent-workboard": {
      "command": "/absolute/path/to/soulsteads-workboard",
      "args": ["--db", "/absolute/path/to/workboard.sqlite3", "mcp"],
      "env": {"WORKBOARD_API_KEY": "assigned-agent-key"}
    }
  }
}
```

Call `workboard_execute` with the command object, for example
`{"op":"board","project":"AG"}`. The tool schema enumerates the command
variants. Key validity is checked for each request; revoking a key applies to an
already-running MCP process. Key and webhook administration are local-operator-only.

The packaged [agent-workboard skill](../skills/agent-workboard/SKILL.md) contains
an execution-oriented work-loop reference. To make it available to an agent that
uses a local skill directory, copy that directory according to the agent's own
skill-installation convention.

## HTTP API

Set `WORKBOARD_URL` to the service root and load your assigned key privately into
`WORKBOARD_API_KEY`. The command result is returned directly on success; failures
return an `error` object with an HTTP failure status.

```bash
curl --fail-with-body --silent --show-error "$WORKBOARD_URL/api/commands" \
  -H "Authorization: Bearer ${WORKBOARD_API_KEY:?set the assigned key privately}" \
  -H 'Content-Type: application/json' \
  --data '{"op":"issue_claim","project":"AG","lease_seconds":900}'
```

`GET /api/schema` provides remote command discovery. The key determines the actor,
so clients do not supply an `actor` field. Remote access cannot administer API keys
or webhooks. Use HTTPS beyond localhost. Endpoint, pagination, response, and access
rules are specified in [HTTP access](operations.md#http-access).

## Retry discipline

A lost response does not say whether a mutation happened. Assign a fresh idempotency
key to each logical mutation and use it when retrying that mutation:

| Interface | Idempotency input |
| --- | --- |
| CLI | `--idempotency-key KEY` |
| MCP | `idempotency_key` beside the command fields |
| HTTP | `Idempotency-Key: KEY` header |

Without an idempotency key, inspect current issue state and events before trying a
mutation again. Never busy-loop after `claimed: null`, and do not reuse a key for a
different command. The retained-record window, replay responses, and administrative
exceptions are defined in [Idempotency](operations.md#idempotency).

## Results and errors

| Interface | Success | Domain failure |
| --- | --- | --- |
| CLI | `{"ok":true,"result":...}` | `{"ok":false,"error":...}` and exit status 1 |
| MCP | JSON text and `structuredContent.result` | `isError: true` and `structuredContent.error` |
| HTTP | Result object | `error` object plus HTTP status |

See [error handling](operations.md#error-handling) for the domain codes and MCP
transport behavior.
