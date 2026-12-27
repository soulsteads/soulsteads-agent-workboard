# Workboard PostgreSQL storage preview

**Internal fixture-only experiment, not a supported installation mode.** The
normal Workboard binary still uses its existing SQLite database. This stack
combines [the v4 SQLite workspace pilot](workspace-pilot.md) from #175 with the separately qualified optional PostgreSQL/TLS stack through #177 and the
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

The v4 storage integration shares project/issue types, validation and row
decoding between the two repositories. A selected project contains a private
backend-specific verified workspace scope plus the exact project identity;
selecting a project does not establish independent project ACLs. Owners may
create projects, members may create items, and viewers may only inspect.
Workspace-qualified project catalog keys, composite project/item foreign keys
and atomic per-project issued counts preserve exact supplied issue fields and
generate keys without counter loss on refused operations. Generic fixture
rows cannot adopt or bypass catalogued project prefixes. Project issues begin
in Backlog; a scoped exact-revision transition makes them Ready, then the prior
claim/submission/independent approval lifecycle applies. Epic work is not
claimable, Subtask is unsupported; references absent from the typed pilot are
not inferred. Storage approval remains a recorded approval, not a production
Done transition. The common command projection now uses a sealed narrow
backend trait. Its concrete SQLite `CompatibilityAdapter` alias preserves
the existing call sites and command semantics; a separate
`PgCompatibilityAdapter` alias uses the actual PostgreSQL repository. Neither
exposes a product route or provides a database connection constructor.

The PostgreSQL preview explicitly includes the store marker and worker
membership generation in the private in-process lease. A new connection to
the same admitted store may use a current handle, but a distinct store with
identical copied rows cannot. The fixture format marker is v4 and refuses old
markers; no migration is provided. Product recovery orchestration and
integration remain separate, and the fixture backup below is not a
production backup utility or live migration.

Each operation verifies the expected database marker and current principal
and membership revision. Read operations use repeatable-read snapshots. A
write explicitly uses Read Committed, takes the transaction-scoped workspace
lock, rechecks authority, then changes the issue and history atomically.
This must not inherit a Repeatable Read session default: the marker read
precedes acquisition of the workspace lock, and its earlier snapshot could
otherwise hide a membership revoke committed by the lock holder. The trusted fixture's membership
changes use the same lock. The runtime role cannot edit membership, create schema objects, or access
the unrelated sibling schema. It may insert catalog and issue rows and update
only the project issued counter and issue state/revision columns (not catalog
keys, names or issue content). The approval and evidence tables remain
append-only for that role. This is application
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
The same typed v4 scenario additionally covers cross-workspace/project IDs,
owner/member/viewer role distinctions, exact preserved fields, refused invalid
fields without skipped generated keys, legacy prefix collision, Backlog to
Ready, Epic refusal and review. PostgreSQL-specific assertions exercise marker mismatch, a real held-lock
membership revoke even with a Repeatable Read session default, simultaneous
claims from independent driver connections, immutable evidence/approval database
privileges, retained readback after reconnect, and a separate disposable
logical database cloned within the same private cluster with identical rows
but a fresh marker (foreign lease and scope must be denied). No preexisting
or production database is cloned. Ordinary test runs ignore this explicit
cluster test.

## Same actual Command contract on both repositories

The adapter accepts the existing typed `Command` values, not a second command
format. Its supported operations and projection fields remain identical to
the earlier SQLite adapter, including project create/list, issue create/get/list,
Backlog→Ready, explicit claim, evidence submit, independent approval and
issue-local events/readback. The private scope and claim types are distinct
for each database; claim handles remain in the trusted adapter instance and
are not serialized. New selection does not inherit old claims. The backend
trait is sealed to these reviewed internal repositories. It does not accept
caller-created implementations or authority inferred from an issue ID.

In the real dual-engine fixture a common command scenario runs once against
each typed repository and compares both with separate actual legacy
`Store::execute` controls. It checks supported input fields, default priority,
exact generated key, state/revision, evidence/review readbacks and event action
labels; no invented timestamps, relationships, raw lease tokens or external
outcome verification. Same-name project and issue in a different workspace
remain separate; viewer writes, unsupported assignee/parent/sprint/Subtask,
legacy lease tokens, automatic selection, unsupported filters, wrong review,
self-review and stale scope/claim replays refuse. Explicit fresh regrant can
acquire a new lease, not reuse the old object's authority.

The fixture also uses a trusted, disposable control connection to insert a
synthetic conflicting key **after** catalog creation, forcing the actual typed
create transaction to encounter a collision after its counter update. Both
engines must roll back the counter and history; removal of that fixture-only
sentinel then allows the expected next key. No product or adapter bypass is
introduced. A separate actual PostgreSQL lock-wait revoke test exercises the
typed project create path with a deliberately Repeatable Read session
default; explicit Read Committed must refuse after the lock holder commits
revocation and leave counter/items/history unchanged.

## Actual controlled loopback Command transport

The earlier `workspace_preview_http` integration tests exercise the isolated
SQLite test router in process. This separate fixture sends **real HTTP** over
a newly chosen literal loopback port to a test-only Axum handler using the
existing `Command` wire type and the same sealed common Command adapter on
both repositories. A bounded queue passes commands to a dedicated synchronous
worker that owns its repository and private per-session adapters. No blocking
PostgreSQL operation executes on an async HTTP runtime. Shutdown joins the
fixture listener and worker; cluster shutdown is confirmed before cleanup.

```bash
cargo test --locked --features postgres-preview --lib --no-run
python3 -B scripts/qualify_workspace_postgres_http.py \
  --bin-dir /path/to/trusted/postgresql/bin \
  --share-dir /path/to/matching/postgresql/share \
  --rust-test-binary /path/to/printed/agent_workboard-test-executable \
  --confirm-disposable-fixture
```

Before the listener exists, the trusted test host provisions synthetic humans,
agents and a viewer in two separate workspaces, verifies their real pilot
credentials and selects current scopes. The HTTP handler receives only
fixture tokens mapped to these private preadmitted scopes. It has **no login,
public enrollment, workspace-selection, actor assertion or raw lease token
constructor**. Distinct cookie/bearer modes and exact fixture Origin checks
model admission at the local transport, not the existing product auth or a
new public authentication contract. The client uses a fixed literal loopback
address, no proxy or redirects; user keys and production state are excluded.

Each engine runs the same actual request sequence: create and list explicit
projects; create same-key issues in two workspaces with exact fields; deny
unsupported references and nonpermitted roles; readiness, explicit agent
claim, evidence submission and distinct human approval; list/history and
exact submission/approval readback. Other workspace IDs, same-key foreign
receipts, old claim requests, wrong token/origin and raw legacy lease tokens
must not grant authority. No public response includes a private lease proof.
The trusted test host revokes and regrants membership on a separate database
connection while an HTTP session still holds its old claim. Stale requests
remain denied. The fixture then shuts down the listener and worker, opens a
new database connection, creates fresh verified scopes and independent
fixture tokens, and starts a new private listener. Retained approvals/history
remain readable; pre-restart tokens and formerly held claims cannot act.
Explicit current claim creates a replacement rather than auto-resuming work.

This is controlled transport and restart/independent-connect qualification,
not an actual production browser, CLI/MCP, external TLS, product login or
cross-cluster restore. The separate actual backup/restore and verified TLS
fixtures remain their own evidence. A real product handler still requires
reviewed account/session/agent admission, explicit workspace selection,
credential and scope revocation, lifecycle/recovery, bounded dispatch,
audit/error/redaction policies, and native deployment qualification. No
production route, public listener, service, default database or auth policy
is changed.

## Disposable backup and restore acceptance

The same actual Rust method test quiesces its synthetic worker connections,
uses the matching `pg_dump --format=custom` and `pg_restore --exit-on-error`
executables, and restores into a newly created logical database in the
private cluster. It never accepts or contacts a live database. The dump is
private in the fixture directory; synthetic database credentials are passed
only in private process environment, not command arguments or logs.

Before opening a restored repository, the trusted fixture compares exact
normalized table contents and effective database/schema/table/column ACLs against
the original. It retains approved evidence, current and held issue states,
lease rows, membership revisions, project rows and issued counters, exact
issue fields, ordered history and sibling data. The
same PostgreSQL cluster already owns the fixture roles; `pg_dump` does not
provision global roles. The restore creates the database and its restricted
connection grant explicitly. A separate deployment would have to provision
and review equivalent roles before restoring.

While the restored logical database is exclusively fixture-owned and has
no typed runtime connections, the fixture rotates its copied store marker.
A new repository with the old marker, old authenticated principal, old scope
or old lease proof must refuse; a public submission ID is not authority to
approve an old decision. Fresh authentication and selection allow scoped
readback and explicit new work, but the previously approved decision cannot
be replayed, the stale-worker submission stays held, and a still-current
restored lease is retained rather than automatically resumed or guessed.
Read/refusal paths leave the exact restored snapshot unchanged; positive new
work affects only the restored database. The original marker and full row/ACL
snapshot remain unchanged throughout the restore test. The preexisting
held-lock revocation regression then runs separately.

The SQLite reference closes its private repository, checks absence of
recovery sidecars, copies the file to a fresh private directory, verifies
identical bytes, reopens via the actual Rust repository, and obtains fresh
scopes to read exact approved evidence/history and confirm held work stays
held. New restored project work continues the expected project counter and
does not change the original bytes. The v4 SQLite schema does not implement a logical-store marker; the PostgreSQL anti-replay
origin guarantee is not claimed for SQLite copies.

This is a controlled same-cluster logical restore proof, not a crash-consistent
live backup, cross-cluster credential migration, process recovery engine,
scheduler or supported product restoration command. A real restore procedure
needs independent host admission, exclusive/quiesced ownership, global role
provisioning, backup authenticity and retention, verified TLS and a separate
operator decision on unresolved work.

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


## Verified TLS transport fixture

A separate nondefault `postgres-tls-preview` feature enables a **test-only**
transport qualification. No production connection constructor, DSN, service,
route or installation is activated. The regular workspace preview fixture
still uses `NoTls` only for its own private loopback database. No production
connection may use that test path.

Build the TLS fixture's library test executable, then use the executable
path printed by Cargo and trusted matching PostgreSQL/OpenSSL binaries:

```bash
cargo test --locked --features postgres-tls-preview --lib --no-run
python3 -B scripts/qualify_workspace_postgres_tls.py \
  --bin-dir /path/to/trusted/postgresql/bin \
  --share-dir /path/to/matching/postgresql/share \
  --rust-test-binary /path/to/printed/agent_workboard-test-executable \
  --openssl-bin /path/to/trusted/openssl \
  --confirm-disposable-fixture
```

The fixture generates its own private lab CA, an unrelated CA, a valid leaf
with a fixed synthetic DNS SAN and loopback IP SAN, and an expired leaf
signed by the first CA. The database starts only on its private loopback
port and supports `hostssl` SCRAM, with `hostnossl` explicitly rejected.
Administrative fixture bootstrap uses libpq `verify-full` with the generated
CA and required channel binding; it never downgrades to plaintext or ignores
an invalid certificate. The Rust connection uses `SslMode::Require`,
`ChannelBinding::Require`, TLS 1.2+ and the native adapter with built-in roots
disabled, only the fixture CA added, and certificate and hostname verification
left enabled. The synthetic DNS name is used for certificate identity, but a
fixed loopback host address controls the actual network connection.

The allowed path opens the real typed repository, checks the actual PostgreSQL
TLS session, authenticates the synthetic owner and worker and executes an
explicit project catalog/select, Backlog→Ready, claim, submission and
independent approval lifecycle with exact project fields. The negative controls
try a wrong CA, wrong hostname and a deliberate test-only plaintext attempt;
none may construct a repository. A positive control reconnects and verifies
unchanged history. The fixture then stops its own cluster, presents the
expired leaf, confirms actual certificate expiry via strict OpenSSL
verification, and checks that Rust also refuses it. It restores the valid leaf
and verifies the same repository history through a fresh TLS connection.

All keys and secrets are synthetic, stored in the private fixture, never
passed in process arguments or printed, and removed after confirmed cluster
shutdown. No external DNS, trust store modification, existing database,
provider, host service, certificate exception or live TLS connection is used.

The exact optional `postgres-native-tls 0.5.3` and `native-tls 0.2.18` archives
matched the official registry index SHA-256 values respectively
`fef4de47bb81477e0c3deaf153a1b10ae176484713ff1640969f4cb96b653ebc`
and `465500e14ea162429d264d44189adc38b199b62b1c21eea9f69e4b73cb03bbf2`;
both contain MIT/Apache-2.0 license texts. The adapter forwards TLS
server-end-point channel binding; the OpenSSL trust backend excludes the
built-in root store, and the macOS Security Framework backend selects anchor
certificates only. The native platform behavior still requires actual Mac
qualification. Added registry archive checksums and license texts, and default
native dependency graphs, are qualification gates rather than a claim of
completed optional package licensing. Linux system OpenSSL and macOS framework
distribution and provenance requirements remain part of optional packaging
qualification, including the prior Apple `objc2` notices blocker. No optional
binary is published.

A real remote adapter still needs explicit host admission, private configured
CA ownership/rotation, timeout and outage policy, authenticated role
provisioning, native platform and package qualification, and a separately
reviewed production repository constructor. The fixture is not a deployment
configuration or permission to connect to live infrastructure.
