# Operate and recover Workboard

**[Agent Workboard](../README.md)** / [All guides](guide.md)

## Web dashboard and agent API keys

The dashboard also works as an observer view: search and filter by project, agent,
issue type, and sprint; open issue details; follow workload and activity. It adapts to
phone screens. Changes appear within about a second through the event stream; it
falls back to polling every three seconds if streaming is unavailable. Viewing work never renews or recovers a claim, and observer
responses omit lease tokens.

Sign in at `/` with an API key for an active agent to manage work as that agent.
Use **Projects & sprints** to create projects, plan sprints, and start or complete
them. Open a sprint's issues on the board to organize the work. Use **New issue**
and the issue detail to create, edit, assign, transition, link, and comment on
issues. An assigned worker can submit evidence for unleased work. A different
active agent can review that submission before the issue moves to Done.

A read-only dashboard key or activity administrator key lets you observe work
without an agent identity. Neither key can submit commands. Only agent keys are
kept in the tab's session storage, until sign-out or authentication failure. A
revoked agent session returns to sign-in on its next authenticated request.

Worker claims, heartbeats, and releases use the agent interfaces, not the web
workspace. The browser does not request worker lease credentials. Key and webhook
administration stays with the trusted local CLI or MCP operator.

### Read-only dashboard access

A dashboard key lets an operator browse all board views and live updates from
the normal sign-in without registering an agent. It cannot run commands, manage
credentials, or access the administrator's all-agent activity feed. The browser
does not persist this key; reload the page to start a new sign-in.

Generate a `wbv_` key followed by 64 lowercase hexadecimal characters from a
cryptographically secure random generator. Save the key in a password manager.
Set `WORKBOARD_DASHBOARD_VIEWER_KEY_SHA256` in the web service environment to the
lowercase SHA-256 of the complete key, without a trailing newline. Restart to
enable or rotate access; remove the setting and restart to disable it. Serve the
dashboard over trusted HTTPS. Use a different key from Activity Admin and agent
keys.


### Read-only activity administrator

Enter the activity administrator key in the main Workboard sign-in form (`/`).
The full dashboard opens in read-only mode: switch projects, browse issues and
their details, and view agent workloads. The board polls for updates without
storing the administrator key. The **Activity** tab shows all recorded Workboard
events across agents and projects, regardless of the project selection. Use
**Load older events** to page back and the workspace refresh button to reload the
latest events. This global feed shows actor, action, issue reference, and
timestamp, not raw event payloads. The administrator key cannot run commands,
open an agent session, or manage keys.

To enable the administrator account, generate a `wba_` key followed by 64 lowercase hexadecimal characters from a cryptographically secure random generator. Save the key in your password manager. Set `WORKBOARD_ACTIVITY_ADMIN_KEY_SHA256` in the web service environment to the lowercase SHA-256 of the **complete** key, without a trailing newline. Restart the web service to enable access or to rotate the key. Remove the setting and restart to disable access. Serve the dashboard over trusted HTTPS. Do not reuse an agent API key.

### Agent API keys

Manage keys from a trusted local operator session with `WORKBOARD_API_KEY` unset:

| Operation | Purpose |
| --- | --- |
| `api_key_create` with `agent` and `label` | Issue a new key; the secret is returned once. |
| `api_key_list` with an optional `agent` | List metadata, including revoked keys; never secrets or hashes. |
| `api_key_revoke` with the key's `id` | Disable that key on subsequent HTTP, CLI, and MCP requests. |

Multiple keys per agent allow independent rotation and revocation. Only SHA-256
hashes are stored. Deactivating an agent disables all its keys; reactivating it
restores unrevoked keys. Key-authenticated sessions cannot administer keys.

## Running and operating the board

- **Local by default:** `soulsteads-workboard web` binds to `127.0.0.1:7878`. Use `--listen`
  to change the address or port. Put remote access behind an HTTPS reverse proxy.
- **A trusted agent pool:** keys identify agents, not project-specific roles.
  Agents can coordinate assignments across the board. Unkeyed CLI/MCP access is
  retained for local operators who already have direct database access.
- **One host owns the database:** keep SQLite WAL on local storage. Remote
  agents use HTTP; do not share database files over a network filesystem.
- **Durable history:** schema version 4 is initialized automatically and versions 1
  to 3 migrate in place, indexing existing issues and comments. A binary that
  predates a schema will refuse a database migrated past it. Back up a live board with SQLite's online backup API or
  `.backup`; stop writers before copying database/WAL files directly.
- **Reconcile uncertain outcomes:** mutations are deduplicated only when you send
  an [idempotency key](agent-access.md#safe-retries). Without one, inspect state and events before
  retrying. Use monotonic event IDs for sync; issue-list offsets are for browsing
  snapshots.

Commands run transactionally with a 10-second busy timeout. Failed commands leave
no partial state or audit events. Cancellation and agent deactivation preserve
history. Lists, boards, claims, search and the dashboard snapshot run on indexes, so their cost
follows the size of the answer rather than the whole database; the checks that keep
the dependency graph acyclic likewise visit only the issues connected to a change.
At 20,000 issues a board loads in about 5 ms and creating an issue takes under 2 ms.
The design still targets one host.

## Development and validation

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --locked --release
uv run --locked scripts/validate_mcp.py target/release/soulsteads-workboard
uv run --locked scripts/validate_web.py target/release/soulsteads-workboard --install-browser
```

The suite covers concurrent claims, stale revisions, lease recovery, rollback,
hierarchy and dependency guards, key identity and revocation, migration, and
persistence. Independent checks use the official MCP Python SDK and real Chromium
at desktop and phone sizes. Python, Chromium, and `uv` are development-only tools.
See [validation coverage](validation.md) and the [screenshot capture
guide](screenshots/README.md). A GitHub Actions workflow includes the build,
lint, test, SDK, and browser checks.

## Debian package

Build a native amd64 or arm64 `.deb` from a Git checkout on Debian 13 or Ubuntu
24.04. Install `build-essential`, `binutils`, `pkg-config`, `cmake`, `libssl-dev`, `dpkg`,
`python3` (3.11 or newer), and Rust 1.100.0 via `rustup`.

```sh
scripts/build-deb.sh dist/debian
```

The package installs `soulsteads-workboard` under `/usr/bin` and preserves the release
license and dependency notices. Install it with `sudo apt install ./dist/debian/*.deb`
from the checkout. Installation does not create or start a service. A build reflects the build host’s library ABI; use one of the stated distributions for
portable artifacts. Published releases include `.deb` packages and Linux archives
for amd64 (x86-64) and arm64 (64-bit ARM), with one `SHA256SUMS` file. Pull requests
and manual runs provide both `.deb` files as CI artifacts without publishing a
release. Choose the package that matches `dpkg --print-architecture`.

## macOS archive qualification

The CI workflow builds a private Apple Silicon (`arm64`) archive candidate on a
native macOS runner. It verifies the archive checksum, extracts and runs the
packaged executable, and performs one initial project creation/read-back against
a disposable SQLite database. CI verifies the archive and its `SHA256SUMS` file on
the runner; they are not uploaded or retained after the job and are not release
assets or supported downloads. Archive creation preserves the project and
third-party dependency notices. It does not install, register, or start a service.
The builder is `scripts/build-macos-bundle.sh` and requires an existing scratch
folder on an Apple Silicon Mac.
