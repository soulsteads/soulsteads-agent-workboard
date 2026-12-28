# Multiuser workspace pilot (internal source experiment)

The ordinary Workboard installer, SQLite board database, CLI, MCP server, and
web dashboard are unchanged. They continue to use the current trusted local
operator and opt-in private-project models. This draft is a small, isolated
SQLite repository boundary for the future multiuser implementation. It is not
a new sign-in flow, migration command, server mode, or claim of full tenant
isolation for existing Workboard issues.

## Run the disposable source tests

On a supported Unix host with the repository and Rust installed:

```sh
cargo test --locked --features workspace-preview --lib workspace_preview::tests
cargo clippy --locked --all-targets --features workspace-preview -- -D warnings
```

The non-default `workspace-preview` feature exposes a host-local Rust library
experiment. It is also compiled under the library's test configuration. No
existing CLI command, HTTP route, MCP tool, background worker, or dashboard
calls it. The ordinary non-test library build does not export this module
without explicitly enabling the feature. This preview is not a production
authentication or authorization integration. Do not enable it to configure an installed board; it is not connected
to the ordinary service or package installer.

## What the repository proves

| Object | Identity and authority |
| --- | --- |
| Principal | A server-produced random UUIDv4, distinct from its display name. Principals are explicitly human or agent. A trusted local caller provisions each principal; IDs themselves are not authentication credentials. |
| Workspace | A separate random UUIDv4. A provisioned human creates it and becomes its owner in the same transaction. Names may repeat, including across workspaces. |
| Membership | Explicit pair of workspace and principal IDs; owner, member, or viewer. Only the current owner can add or change a non-owner membership or revoke it. An agent cannot create a workspace; owner transfer is not implemented. |
| Pilot item | A scoped opaque item ID, workspace ID, and short title. Owner and member can create, viewer can only read. Direct reads match both workspace and item IDs. List queries use the authenticated principal's memberships and exact workspace restriction. |

The trusted caller must bind a freshly authenticated human/agent subject to
the stored principal ID. An ID absorbed from a request body is not proof of
the caller's identity. This pilot does not issue session tokens or attach to
existing Workboard actor keys or account sessions. It has no administrative
remote bootstrap and no automatic membership.

All scoped mutations check membership and perform writes in a single
SQLite `IMMEDIATE` transaction. Reads check membership and read their scoped
rows within a single consistent transaction. The fixed authorization rules
deny unknown or missing membership, and direct reads report the same
unavailable result for a nonexistent or inaccessible item. Revocation
committed before a later read or write is effective immediately, including
from an already open repository handle. In-flight reads follow SQLite's
transaction ordering; remote subscription/session invalidation remains future
work. No global list, raw SQL, tenant-independent issue lookup, external call,
or shared credential is exposed through the repository.

## Dedicated private SQLite file, no migration

The host provides a new or existing private mode-0700 directory under
trusted physical ancestry. The experiment only accepts the distinct filename
`workspace-pilot.sqlite3` in that directory, not Workboard's existing default
`workboard.sqlite3`. Creation refuses an existing file or recovery sidecar.
Reopen checks the existing owner-private regular file, link count, SQLite
header, explicit application ID and schema version, and journal mode.
A foreign or older format is refused; no automatic conversion or adoption.
The owner and root must keep the path stable; this is not a descriptor-bound
SQLite engine open or isolation from a hostile process running under the
same UID. Do not point it at real state or run it over untrusted directories.

Each test uses a fresh mode-0700 temporary directory. The fixtures use real
SQLite transactions and a persistent file: two humans, two agents and two
same-named workspaces with separate items; explicit same-workspace read/write
sharing; viewer restrictions, unauthorized direct-ID and list refusals,
membership revocation checked from another open handle, same-workspace item
readback and persistence after reopen. Independent concurrent writer threads
exercise workspace-isolated committed state. Unknown database and unsafe path
fixtures verify refusal and untouched sentinel state.

## Work still required before a user-facing mode

- Map real authenticated humans and enrolled agents to stable principals,
  with revocable sessions/keys, explicit service actors, and a reviewed
  administrative invitation and ownership lifecycle.
- Integrate workspace ownership and membership with the actual Workboard
  domain repository; scope all issue/project/claim/review/search/history,
  activity counts/cursors, saved queries, API/MCP/CLI/UI, webhook and background
  delivery paths. Keep legacy unkeyed local access outside the multiuser
  service boundary. Add tests for same names, cross-workspace identifiers,
  revocation, independent reviewers, and no leakage from counts or events.
- Define a reviewed schema migration and backup/restore contract. Do not
  silently adopt an existing single-owner board or rewrite old data.
- Only after the SQLite domain slice is qualified, introduce a PostgreSQL
  implementation of the same repository/transaction tests. A shared
  PostgreSQL server does not imply a common product schema or shared runtime
  credential. Keep Workboard, Skillstore, Forge, Gateway and other products
  separated by distinct databases or explicitly isolated namespaces/roles;
  no direct cross-product SQL. The pilot has no PostgreSQL implementation
  and proves neither distributed execution nor production multiuser support.
