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
| Principal | A server-produced random UUIDv4, distinct from its display name. Principals are explicitly human or agent. A trusted local caller provisions each principal with a random 256-bit bearer credential returned once; only its SHA-256 digest is stored. IDs themselves are not authentication credentials. |
| Workspace | A separate random UUIDv4. A provisioned human creates it and becomes its owner in the same transaction. Names may repeat, including across workspaces. |
| Membership | Explicit pair of workspace and principal IDs; owner, member, or viewer. Only the current owner can add or change a non-owner membership or revoke it. Each change increments a strictly monotonic membership revision; inactive rows are retained as tombstones. An agent cannot create a workspace; owner transfer is not implemented. |
| Pilot item | A scoped opaque item ID, workspace ID, and short title. Owner and member can create, viewer can only read. Direct reads match both workspace and item IDs. List queries use the authenticated principal's memberships and exact workspace restriction. |

The trusted host provisions the pilot principal and protects delivery of its
one returned bearer credential. The credential is an explicitly limited test
mechanism, not a production human password, existing Workboard agent key, or
browser session. It is reusable until the experimental store is discarded;
this pilot does not implement expiry or credential rotation. The stored
digest does not expose the original credential through the repository.
A caller must authenticate using the credential to obtain an opaque verified
principal, then explicitly select a workspace to obtain its current scoped
membership revision. Public IDs do not construct verified principals or
scopes. Credentials and verified contexts are not Debug or serializable
values; never log them. No external authentication, remote bootstrap,
automatic membership or sign-in endpoint is added.

All scoped mutations check membership and perform writes in a single
SQLite `IMMEDIATE` transaction. Reads check membership and read their scoped
rows within a single consistent transaction. The fixed authorization rules
deny unknown or missing membership, and direct reads report the same
unavailable result for a nonexistent or inaccessible item.

Every scoped operation rechecks the principal credential binding and exact
active membership revision. A role change (even re-granting the same role)
or logical revocation invalidates the old scope; re-enrollment increments
the retained revision instead of recreating revision 1. Revocation committed
before a later read or write is effective immediately, including from an
already open repository handle. An explicit fresh selection can use the new
membership; queued work must never automatically select it on behalf of an
old decision. Owner self-revocation, owner reassignment and additional owners
are denied; ownership transfer is a future reviewed lifecycle. In-flight
reads follow SQLite's transaction ordering; remote subscription/session invalidation remains future
work. No global list, raw SQL, tenant-independent issue lookup, external call,
or shared credential is exposed through the repository.

## Dedicated private SQLite file, no migration

The host provides a new or existing private mode-0700 directory under
trusted physical ancestry. The experiment only accepts the distinct filename
`workspace-pilot.sqlite3` in that directory, not Workboard's existing default
`workboard.sqlite3`. Creation refuses an existing file or recovery sidecar.
Reopen checks the existing owner-private regular file, link count, SQLite
header, explicit application ID and schema version 2, and journal mode.
A foreign or older format (including the preceding disposable pilot version
1) is refused; no automatic conversion or adoption.
The owner and root must keep the path stable; this is not a descriptor-bound
SQLite engine open or isolation from a hostile process running under the
same UID. Do not point it at real state or run it over untrusted directories.

Each test uses a fresh mode-0700 temporary directory. The fixtures use real
SQLite transactions and a persistent file: two humans, two agents and two
same-named workspaces with separate items; explicit same-workspace read/write
sharing; viewer restrictions, unauthorized direct-ID and list refusals,
membership revocation checked from another open handle, old scopes denied
after role changes and re-enrollment (including reopen), same-workspace item
readback and persistence after reopen. Independent concurrent writer threads
exercise workspace-isolated committed state. A separate concurrent membership
test confirms both committed grants advance the revision and never revive
stale scopes; credentials and contexts from another store are refused.
Unknown database and unsafe path fixtures verify refusal and untouched
sentinel state.

## Work still required before a user-facing mode

- Replace pilot credential admission with actual server-side bindings of
  Workboard human account sessions and enrolled agent keys, including
  expiry, credential rotation and subject revocation. Keep trusted local
  provisioning separate from any public enrollment.
- Integrate the first real domain slice in a **separate opt-in repository**:
  workspace-local issue creation/list/direct lookup, an atomic claim keyed
  by workspace and issue plus current agent membership, and reviewed
  completion by another authorized actor. Persist actor and scoped
  membership revision with the claim/review decision; never automatically
  replay a stale claim after re-enrollment. Use composite foreign keys and
  scoped uniqueness to prevent joining an issue or actor from another
  workspace. In SQLite a transaction should recheck membership and issue
  state, atomically update claims/reviews and record the corresponding scoped
  history row. Existing board default and its local operator remain isolated.
- Before exposing any API/MCP/CLI/UI route, scope search, counts, cursors,
  history, saved queries, webhooks and background deliveries as well as
  issue/project mutation paths. A revoked agent must not acquire or complete
  a claim via direct ID, stale context, queued work or an alternate interface.
  Add actual tests for same names, cross-workspace IDs, contention (one
  active claim), explicit sharing, another independent reviewer, revocation,
  and visibility of only scoped history. Follow with auth/session expiry,
  backup/restore and PostgreSQL transaction parity.
- Define a reviewed schema migration and backup/restore contract. Do not
  silently adopt an existing single-owner board or rewrite old data. Recovered
  backup state must invalidate pre-restore sessions/scopes; monotonic revisions
  within one database timeline do not prove validity across rollback/restore.
- Only after the SQLite domain slice is qualified, introduce a PostgreSQL
  implementation of the same repository/transaction tests. A shared
  PostgreSQL server does not imply a common product schema or shared runtime
  credential. Keep Workboard, Skillstore, Forge, Gateway and other products
  separated by distinct databases or explicitly isolated namespaces/roles;
  no direct cross-product SQL. The pilot has no PostgreSQL implementation
  and proves neither distributed execution nor production multiuser support.
