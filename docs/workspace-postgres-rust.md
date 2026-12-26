# Workboard PostgreSQL storage preview

**Internal fixture-only experiment, not a supported installation mode.** The
normal Workboard binary still uses its existing SQLite database. This stack
builds on [the v3 SQLite workspace pilot](workspace-pilot.md) and the
[disposable PostgreSQL parity fixture](workspace-postgres-parity.md).

## What this slice implements

The nondefault `postgres-preview` Cargo feature builds a separate Rust
repository using the real synchronous `postgres` driver. Its constructor is
compiled only for tests; no CLI, HTTP, MCP endpoint, release package, DSN,
connection discovery, migration or production provisioning can activate it.
The fixture runs the actual typed SQLite and PostgreSQL repositories against
separate disposable databases, not a model of their methods.

The current operation set includes digest authentication, explicit workspace
selection, work item creation/read/list, agent-only initial claim or reclaim,
revision compare-and-set and ordered history. It now also supports renewal,
immutable bounded evidence submission and an independent review of the exact
submission and issue revision. The private lease handle is bound to the
logical database marker, workspace, worker, membership generation, lease
generation, exact issue revision and expiry. It is not an identity or a
substitute for revalidating the current scope in every transaction.

The v3 SQLite pilot has the same transitions and evidence limits; unlike its
private lease type, the PostgreSQL prototype explicitly includes the store
marker and worker membership generation in the in-process handle. A new
connection to the same admitted store may use a current handle, but a
separate store with an identical copied row set cannot. This is not the
newer v4 project schema. Actual Rust backup/recovery and product integration
remain separate; their Python reference coverage is not product proof.

Each operation verifies the expected database marker and current principal
and membership revision. Read operations use repeatable-read snapshots. A
write explicitly uses Read Committed, takes the transaction-scoped workspace
lock, rechecks authority, then changes the issue and history atomically.
This must not inherit a Repeatable Read session default: the marker read
precedes acquisition of the workspace lock, and its earlier snapshot could
otherwise hide a membership revoke committed by the lock holder. The trusted fixture's membership
changes use the same lock. The runtime role cannot edit membership, create
schema objects, or access the unrelated sibling schema. This is application
workspace scoping, not PostgreSQL row-level security or a hostile database
administrator boundary.

## Run the real method fixture

Use matching trusted PostgreSQL binaries as an ordinary user. Build the test
binary with `cargo test --locked --features postgres-preview --lib --no-run`
and use the executable path printed by Cargo:

```bash
python3 -B scripts/qualify_workspace_postgres_rust.py \
  --bin-dir /path/to/trusted/postgresql/bin \
  --share-dir /path/to/matching/postgresql/share \
  --rust-test-binary /path/to/printed/agent_workboard-test-executable \
  --confirm-disposable-fixture
```

The harness creates a private cluster, uses literal loopback and SCRAM, and
passes only synthetic credentials through a child stdin pipe. It confirms
that the connected data directory is the fresh fixture and shuts down the
cluster before deleting its directory. No live connection, caller DSN,
installed board, provider, host service or real credential is needed.
`NoTls` is permitted only for this disposable loopback test; any production
remote connection requires a separately reviewed verified TLS design.

The test executes identical operation assertions against both databases:
same-name items, revision CAS, expiry and replacement, renewal, invalid or
oversized evidence, exact submission readback, independent approval, foreign
scope and wrong-submission denial, and ordered history. It independently
checks stale worker and reviewer membership generations against both engines.
PostgreSQL-specific assertions exercise marker mismatch, a real held-lock
membership revoke even with a Repeatable Read session default, simultaneous
claims from independent driver connections, immutable evidence/approval database
privileges, retained readback after reconnect, and a separate disposable
logical database cloned within the same private cluster with identical rows
but a fresh marker (foreign lease and scope must be denied). No original
or production database is cloned. Ordinary test runs ignore this explicit
cluster test.

## Dependency and release boundary

`postgres = 0.19.15` is exact-pinned and optional. Its published archive SHA-256
is `e1a55372887678206509240ec3c7dccea84d15752ed5a08a5c39ab7c73726def`,
with MIT/Apache-2.0 texts in the archive, from
[rust-postgres](https://github.com/rust-postgres/rust-postgres). Default Cargo
normal dependency trees were identical before and after resolving the
optional feature for Linux and macOS, both x86-64 and ARM64 (excluding only
the local checkout path on the first line). The normal product package is unchanged.

Linux optional dependency packages have their license texts in the registry
archives. The Apple-only `objc2-core-foundation` and
`objc2-system-configuration` 0.3.2 archives do not contain license files. Their recorded upstream revision
[`7b1abfd7` license declaration](https://github.com/madsmtm/objc2/blob/7b1abfd750a2cacaea71d6a56ecfb83cb7de560b/LICENSE.md)
(SHA-256 `7f976f7e9cb2d87df7230606feb932c3f21ac0e664045a775b600046ff850c54`)
was retrieved; the complete upstream tree contains that declaration but no
separate license texts, and it discusses Apple SDK derivation. This is not
a complete distribution notice. The WASI-only `wasite` 1.0.2 archive is
unselected on all four Unix targets; its missing license files were found
at recorded upstream revision [`3f7d6ad9`](https://github.com/ardaku/wasite/tree/3f7d6ad926848cd52c8d2142fdb2f43ab01ae8ec):

| Exact upstream file | SHA-256 |
|---|---|
| `LICENSE_APACHE_2_0.txt` | `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a` |
| `LICENSE_BOOST_1_0.txt` | `c9bff75738922193e67fa726fa225535870d2aa1059f91452c411736284ad566` |
| `LICENSE_MIT.txt` | `508a77d2e7b51d98adeed32648ad124b7b30241a8e70b2e72c99f92d8e5874d1` |

No optional feature package is shipped. Resolve exact Apple notices and
license requirements, native platform tests and packaging before distributing
this feature; do not waive that gate.
