# Workboard-shaped PostgreSQL parity fixture

**Status: disposable database conformance test, not a product backend.**
The standalone Workboard SQLite default remains unchanged. Optional shared
PostgreSQL support is not shipped. This source-mapped generic lifecycle
reference originated on [#169](https://github.com/soulsteads/soulsteads-agent-workboard/pull/169)
at `8bd35bf6`; this integration uses the v4 schema from #175. It is not a
migration or test of a live board. Actual typed project operations are tested
separately through [the Rust storage preview](workspace-postgres-rust.md).

## Run the fixture

Use trusted matching PostgreSQL server/client binaries on an ordinary
user account, not root. The script creates and removes a new private
scratch cluster and reference file. It never accepts a DSN, existing
database path, existing board, credential or provider account.

```bash
python3 -B scripts/qualify_workspace_postgres.py \
  --bin-dir /path/to/trusted/postgresql/bin \
  --share-dir /path/to/matching/postgresql/share \
  --confirm-disposable-fixture
```

Omit the optional share-directory flag for a normal matching installation.
The fixture uses Python's standard library, SQLite and the real PostgreSQL
`psql`, `initdb`, `pg_ctl`, `pg_dump` and `pg_restore` executables.
No product dependency or package installation is performed. Cluster
lifecycle follows the isolated approach in
[the general PostgreSQL fixture](https://github.com/nullbog/soulsteads-test-plan/pull/3)
at `b23a03c5`, with a separate Workboard schema and scenario.

The fixture starts only on a newly selected literal loopback port with
SCRAM authentication and no Unix socket. Synthetic passwords are private
to the disposable process setup; the fixture does not emit passwords, process input or raw SQL error
contents on failure. It verifies the connected data directory
before using the cluster. It confirms shutdown before deleting the
scratch directory; an unconfirmed stop retains the private directory.
No host service, firewall, permission or resolver changes are required.

## How the comparison works

The script extracts and executes the exact v4 SQLite schema text from
[`src/workspace_preview.rs`](../src/workspace_preview.rs),
[`src/workspace_preview/project.rs`](../src/workspace_preview/project.rs), and
[`src/workspace_preview/domain.rs`](../src/workspace_preview/domain.rs), in
that order. The concatenated v4 schema SHA-256 is
`d89de82b2d96003cdbdda36ac46cafa6f8712529f234003b8f70a6dba077c02b`.
The PostgreSQL analogue adapts blob/integer types and the SQLite-specific
`typeof` checks; it retains the workspace-qualified keys, unique constraints,
roles, states and relationships. Its schema SHA-256 is
`08c1cc7d0961cbf60c07baaf5f81e4baf5a1f935b5899a784db0c9be90dee894`.

The same small Python transition harness is mapped to the corresponding
generic Rust lifecycle methods and SQL invariants. It executes the scenarios on
both actual engines, not on an in-memory mock. It uses deterministic
synthetic canonical v4-shaped UUID identities (derived from SHA-256 only for
repeatable comparisons, not production identity generation), separately admitted
fixture scope, private lease
generations, a controlled host-fixture clock, and bounded evidence values.
The SQLite reference is **not** the Rust repository or its authentication
entrypoint: it uses its exact schema and a source-mapped transition
implementation. The project catalog is empty in this generic reference. Actual v4 typed project qualification remains separate.

SQLite uses immediate write transactions. For the PostgreSQL proof, each
writing client opens a real transaction, takes a transaction-scoped
advisory lock for the workspace, rechecks current membership and exact
issue revision, then updates the work item, lease or decision and history
atomically. Host fixture membership changes use the same lock. The
compare-and-set update is still required. Read transactions use a consistent
snapshot and current scope. This deliberately conservative policy serializes
writes **within one workspace**, not across all workspaces, and is a
same strategy used by the separate Rust preview.
Raw database principals are trusted infrastructure identities, not team
users; this is not database row-level security or an adversarial arbitrary
SQL sandbox.

The PostgreSQL application role is not a schema owner or superuser. It
cannot edit membership, delete history, or read/write a separately owned
sibling schema. These database privilege negatives verify a separate
product/schema boundary. Application membership predicates, not a shared
database role alone, distinguish workspaces.

## Pass/fail evidence

| Scenario | Expected result in both engines |
| --- | --- |
| Same-name workspace isolation | A and B have the same project/key/title but independent issue IDs and history. Same-workspace duplicate and foreign reads fail. Direct cross-workspace claim, actor and approval foreign-key inserts also fail. |
| Lease exclusivity | Two independently connected clients reach the claim transaction together (distinct PostgreSQL backend PIDs). Exactly one claims the original revision; the losing client cannot obtain a live lease. |
| Exact renewal and submission | Only the current claimant's exact workspace, membership revision, lease generation, lease expiry and issue revision may renew or submit. Invalid evidence leaves history and state unchanged. Renew changes issue revision, not generation. |
| Independent review | A current different writable principal approves only the exact submission and issue revision. Self, viewer, foreign, wrong-submission and stale-revision approvals fail. |
| Revocation and regrant | A replacement lease uses a fresh generation. Old membership/lease objects remain invalid after re-enrollment; an old queued reviewer decision cannot revive. Stale worker evidence stays held, not automatically approved or replayed. |
| Transaction abort | An explicitly aborted item CAS plus history insertion leaves both unchanged. |
| Actual engine reopen/recovery | Complete metadata, revision history, evidence, membership and an original still-active lease are retained. The PostgreSQL server is actually stopped and restarted, then a logical dump is restored into a new database in the private cluster. Full fixture snapshots match exactly; old authority is still refused. |

On Linux with PostgreSQL **17.12**, the final fixture completed 142
individual PASS checks in each of two fresh runs, and both missing-confirmation
and unsupported-DSN controls refused before starting a cluster: equal normalized lifecycle/evidence/approval/race
history compared with the actual SQLite reference, exact PostgreSQL
restart and logical restore readbacks, and confirmed shutdown/cleanup.
The two claim contenders' winner names are normalized only for the
cross-engine history comparison because either can legitimately win.
The actual snapshot comparison within an engine keeps exact identifiers,
generations and values. No live provider, external task, product UI or
installed service was tested. Logical restore in the same disposable
cluster is not full disaster recovery or a lease-resume protocol.

## Next: a separately opt-in Rust repository adapter

1. Preserve the current native SQLite repository and ordinary Workboard
   defaults. Define a narrow internal typed domain/authority contract and
   run the existing SQLite v3 integration cases through it without changing
   semantics.
2. Independently review the feature-gated, locked PostgreSQL driver and
   its separate v4 storage implementation, then qualify an explicitly
   configured trusted host DSN,
   verified connection identity/TLS policy, private credential handling,
   schema-version validation, bounded pool/queries and a limited runtime
   database role. Never accept a DSN or tenant identity from a work item
   or fall back to another store when the configured backend is unavailable.
3. Port the same protected transitions to real driver transactions. Prove
   the workspace advisory-lock or equivalent row-lock strategy on every
   competing membership/lease/review write, including rollback and the
   compare-and-set invariant under concurrent clients. Keep store identity
   and scope generation valid across restore; distinguish retained in-process
   lease proof from new lease recovery. Validate exact schema migration and
   backup formats before allowing real customer data.
4. Qualify both adapters against identical contract cases, then actual
   service/CLI/MCP and browser entrypoints, membership enrollment, revoked
   sessions, scoped search/history and background actions, and independent
   production release qualification. Only an explicitly chosen, fully
   qualified PostgreSQL backend should permit shared database deployments.

This Python reference does not exercise the Rust driver, a schema provisioning command, service setting, migration, backend selection, product API or default implementation.
