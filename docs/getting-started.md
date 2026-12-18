# Get started with Agent Workboard

[Workboard](../README.md) · [All guides](guide.md)

Run this on Linux:

```bash
(set -o pipefail; curl -fsSL https://raw.githubusercontent.com/soulsteads/soulsteads-agent-workboard/main/install.sh | bash -s -- --install-service)
```

The installer starts your local Workboard and shows you a link and a sign-in
key. Open the link, sign in, and choose **Create issue**. No model or
database server needed.

Prefer a prebuilt binary? The [v0.4.0 release](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.4.0)
has a Linux x86-64 archive, an amd64 Debian package, and SHA-256 checksums.
Check the [latest release](https://github.com/soulsteads/soulsteads-agent-workboard/releases/latest)
for current downloads and verify the selected file against that release's checksums.

[Other ways to install](operations.md#quickstart-options) ·
[Docker or Podman](containers.md)

### Seed an example board from the CLI

Use a separate disposable database for this multi-agent example.

You need Rust's stable toolchain and a C compiler. SQLite is bundled; Node.js and
Python are not runtime dependencies.

#### 1. Install

From this repository:

```bash
cargo install --locked --path .
export WORKBOARD_DB="$PWD/workboard.sqlite3"
export WORKBOARD_ACTOR="coordinator"
```

Use an absolute database path so every local process opens the same board. Its
parent directory must already exist.

#### 2. Create a workspace

Run these commands in a fresh database, with `WORKBOARD_API_KEY` unset:

```bash
soulsteads-workboard run '{"op":"agent_register","id":"coordinator","name":"Coordinator"}'
soulsteads-workboard run '{"op":"agent_register","id":"forge","name":"Forge","capabilities":["rust","tests"]}'
soulsteads-workboard run '{"op":"project_create","key":"AG","name":"Agent platform"}'
soulsteads-workboard run '{"op":"issue_create","project":"AG","kind":"epic","title":"Ship agent coordination"}'
soulsteads-workboard run '{"op":"issue_create","project":"AG","kind":"story","title":"Implement the work loop","parent":"AG-1","acceptance_criteria":["Integration tests pass"]}'
soulsteads-workboard run '{"op":"issue_transition","key":"AG-2","expected_revision":1,"state":"ready"}'
```

Identities and project keys are stable: duplicate registrations and creations
return a conflict. For an existing board, start with `agent_list`, `project_list`,
and `board` instead.

#### 3. Issue a key and open the dashboard

```bash
soulsteads-workboard run '{"op":"api_key_create","agent":"forge","label":"Forge workstation"}'
soulsteads-workboard web
```

Save the returned `api_key` privately; the secret is shown only once. Open
**http://127.0.0.1:7878** and enter that key. The ready story will appear on the
board, waiting for an agent to claim it.

Leave the server running and connect the worker from another terminal or client.

See [agent access](agent-access.md) to connect a worker or [operating guidance](operating.md) for backup and recovery.
