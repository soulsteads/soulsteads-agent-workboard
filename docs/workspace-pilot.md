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
cargo test --locked --features workspace-preview --lib workspace_preview
cargo test --locked --features workspace-preview --test workspace_preview_http
cargo clippy --locked --all-targets --features workspace-preview -- -D warnings
```

The non-default `workspace-preview` feature exposes a host-local Rust library
experiment. It is also compiled under the library's test configuration. No
existing CLI command, HTTP route, MCP tool, background worker, or dashboard
calls it. Do not enable it to configure an installed board; it is not connected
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
header, explicit application ID and schema version 4, and journal mode.
A foreign or older format (including the preceding disposable pilot versions
1 through 3) is refused; no automatic conversion or adoption.
The owner and root must keep the path stable; this is not a descriptor-bound
SQLite engine open or isolation from a hostile process running under the
same UID. Do not point it at real state or run it over untrusted directories.

A legitimate SQLite rollback journal can disappear while a second connection
opens because the writer commits. The sidecar check validates the single
observed filesystem metadata record (type, owner, mode, link count) rather
than looking up the same pathname a second time. An observed unsafe sidecar
still fails even if it disappears afterward. Header validation, private
physical ancestry, fixed filename and no-clobber creation rules are unchanged.
This is not a descriptor-bound defense against an untrusted local writer.
The isolated regression uses actual SQLite journal creation and writer commit
while the opener is between observation and validation; it does not establish
that every earlier intermittent open failure had this cause.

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

## Exercise the first scoped issue lifecycle

The earlier domain pilot introduced a Workboard-shaped repository within
the experimental SQLite file; this version 4 pilot retains that generic
fixture flow and adds an explicit project catalog below. A verified workspace member creates a
work item with a workspace-local project, issue key and title. Two workspaces
can have identical project/key/title values but distinct opaque issue IDs;
a duplicate project/key in one workspace is refused. An authorized viewer
can inspect its own workspace's work, evidence and history but cannot write.

| Step | Transaction-bound decision |
| --- | --- |
| Create | A member or owner creates a ready issue at revision 1 and records its scoped history event. |
| Claim | An enrolled agent member selects the exact issue revision and takes one bounded 1–3600 second lease. An active lease is exclusive; an expired or revoked/re-granted holder can be replaced with a new generation. |
| Renew | The exact same verified membership, issue revision, private lease generation and unexpired lease are required. Renewal advances the issue revision, so old claim objects cannot renew or submit. |
| Submit evidence | The same current claim may submit a concise summary and 1–64 bounded reference/summary pairs. This atomically records the worker membership revision, submission ID and issue revision, removes the lease and moves the issue to in-review. Evidence references are stored as provided; this does not retrieve files or verify external effects. |
| Approve | Another current writing principal explicitly approves the exact submission ID and issue revision. A viewer, worker reviewing itself, stale reviewer scope, mismatched submission or stale worker membership cannot approve. The experimental issue becomes approved, not production Workboard Done. |
| Inspect | Read/list items, read submission or approval and inspect ordered history within the verified workspace only. Every history event stores the issue revision, actor and membership revision. |

All changes run in one SQLite immediate transaction: membership verification,
issue revision compare-and-set, claim/submission/approval mutation, and scoped
history commit together. Composite foreign keys tie claims, submissions,
approvals and their actors to the same workspace and issue. A concurrent
claim fixture confirms exactly one winner. Other fixtures exercise expiry,
renewal, same-name workspace isolation, unauthorized direct reads, precise
submission review, logical revocation/re-enrollment, and reopen/readback.
An old queued reviewer scope cannot apply a decision after re-enrollment.
A worker membership changed after submission also holds that submission from
approval; there is no automatic replay or recovery.

This is an internal contract, not a new user entrypoint. Lease time uses the
trusted host wall clock and the private lease object is in-process only.
A production lease recovery/resume protocol, rejection/reopen workflow,
workspace-specific project authorization, independently linked human/agent
identities, and real scoped transport remain unimplemented. Distinct pilot
principals do not prove independent human operators. A lost lease object
requires expiry or explicit future recovery; it is not silently reconstituted.

## Follow the test-only HTTP user flow

The integration fixture `tests/workspace_preview_http.rs` uses real Axum
routing, HTTP headers, method/path and JSON extraction, and the isolated
version 4 SQLite repository using its earlier generic ready-item fixture.
Requests go through the router in-process;
there is no listening socket, installed UI, production web route, or real
account. It uses the Workboard convention of separate human cookie sessions
and agent bearer access; fixture credential issuance and sign-in are **not**
the production authentication contract.

| Fixture action | Expected result |
| --- | --- |
| Sign in as Alice, Bob, Agent A and Agent B | Independent server-created sessions, no impersonation by supplying an opaque principal ID. Human cookie vs agent bearer transport is enforced. |
| List/select two same-named workspaces | Only the selected principal's memberships are visible; cross-workspace selection fails. |
| Create and list the same project/key in each workspace | Both succeed independently. Cross-workspace direct issue/history/claim access is denied; an asserted actor field is rejected. |
| Claim, renew, submit evidence, inspect it and independently approve | Agent A gets the private server-held claim; renewal advances its revision and an old request cannot submit. The worker cannot approve. Bob may inspect when shared as viewer but can only approve with a fresh member scope and exact submission revision. |
| Revoke and re-grant Bob after selecting a workspace | The old selected session cannot list, reselect or approve, even after re-grant. Fresh sign-in and explicit workspace selection are required. |
| Revoke and re-grant a worker with a held claim | The stale session cannot submit. A fresh session cannot use the old server-held claim; it must explicitly acquire a new generation at the current revision. |
| Sign out | The removed fixture session no longer admits requests. |

The fixture rejects a cookie mutation from a different origin and never
returns a claim generation in issue or claim responses. Workspace scope and
held claim objects are server-local; requests do not supply actor identity
or construct a scope. This is intentionally a narrow contract test, not a
production CSRF/session mechanism, registration/login lifecycle, network,
browser, accessibility or UI-layout test. Real product integration must
qualify those controls, and bind actual human accounts and agent keys before
exposing any team-mode route.

## Map actual Workboard commands without pretending to expose its full API

The non-default `workspace_preview::compat` module accepts selected existing
Workboard `Command` variants and returns explicitly named **projections**, not
the full production `Issue`, `Submission`, `Review` or `Event` wire objects.
It accepts an already verified workspace scope and retains private claim
objects in-process. There is no product route, CLI command, login binding,
production schema change or migration.

| Actual command | Supported projection and intentional limits |
| --- | --- |
| `ProjectCreate` / `ProjectList` | Actual project key, name and description with an opaque workspace-local project ID; only the workspace owner creates projects. Member/viewer lists inherit workspace membership. |
| `IssueCreate` | Explicit existing project, generated local issue key and Backlog revision 1. Persist actual supplied kind, title, description, acceptance criteria, labels, estimate, priority and metadata. Refuse unsupported references (assignee, parent, sprint, subtask). |
| `IssueTransition` | Explicit Backlog → Ready for a catalogued project issue at the exact revision, no legacy token, arbitrary transition or Done. |
| `IssueGet` | Exact scoped key, project, title, state, revision, opaque pilot ID and submission/review markers. Catalogued issues also expose their stored supplied fields; generic fixture rows do not fabricate those fields. Missing and foreign keys are unavailable; ambiguous keys inside one workspace are refused rather than guessed. No invented links, blockers or child lists. |
| `IssueList` | Default small list and exact project/state filters, including Backlog for catalogued issues. All rows and total come from the verified workspace. Legacy priority ordering, text/search, advanced filters, pagination and other states are not mapped. Refuse over 100 matching items rather than claim full-list parity. |
| `IssueClaim` | Explicit project and key only, 1–3600 second pilot lease (900 default). Exact observed issue revision is checked inside the domain write. No automatic selection or legacy lease token; the trusted adapter retains its private claim. |
| `IssueSubmit` | Actual `Evidence` values convert to bounded pilot evidence. Exact expected issue revision and the adapter-held claim are mandatory; a supplied legacy lease token or artifact is refused rather than silently dropped. Stored submission readback returns ID, actor, revision, summary and evidence, not timestamps or a fabricated issue snapshot. |
| `IssueReview` | Exact submission ID and expected revision, positive independent approval only. Real Workboard records approval while the issue remains InReview; the projection preserves that state and records `review_approved`. It does not mark Done or verify an external outcome. The stored review projection omits an unrecorded timestamp. |
| `Events` | One exact scoped issue's ordered history, with actual action labels for the supported transitions. Pilot issue revisions are not legacy event IDs. Global history, cursor/paging and over 100 records are refused. |

Unsupported commands do not fall back to the ordinary board. Project
private membership, assignees, dependencies, artifact identity, legacy lease
tokens, heartbeat/release, rejection/reopen, Done, search and full event
cursors remain explicit integration work. Catalogued issues store actual
kind, title, description, acceptance criteria, labels, estimate, priority
(default Medium as in Workboard) and metadata without dropping supplied
values. Creation validates titles, labels and estimate using the corresponding
legacy constraints; the pilot additionally caps its encoded issue fields and
project description at 256 KiB. Timestamp/snapshot fields and unsupported
references are not invented. Distinct pilot actors have opaque principal IDs,
not the ordinary agent names. All lookups start with the scoped repository;
the domain rechecks membership and exact issue/lease revision in the mutation
or detail read. Successful mutation responses reflect the committed decision,
without a misleading post-commit read that might fail after revocation.

The compatibility tests run a separate actual legacy Workboard `Store` in
a disposable file using real registered fixture agents and the same command
variants, then exercise the pilot. They compare overlapping key/project/title,
real State, relative revision increments, submission summary/evidence,
approved review note/outcome flag and action names. Absolute revision
numbers, generated identifiers, actor mapping, time and full response shapes
are intentionally not equated. Additional tests verify cross-workspace and
ambiguous keys, stale member generations, stale claim/review revisions,
unsupported fields, and exact readback after reopening the pilot. The
existing feature test lane includes these tests.

```sh
cargo test --locked --features workspace-preview --lib workspace_preview::compat::tests
```

## Select explicit projects and create actual issue-shaped work

Version 4 introduces a small catalog with opaque workspace-local project IDs,
unique project keys within each workspace and a persistent per-project issue
counter. The project scope is a private verified workspace membership and
selected project, not a credential constructed from submitted IDs. A project
owner in this fixture means the workspace owner; project-specific/private
ACLs are not implemented. Members can create issues and move an actual
Backlog issue to Ready, viewers can read only. Scope admission, exact project
identity, counter increment, issue insertion, revision and history event
are verified or written within one SQLite immediate transaction. Project and
work item IDs are identifiers rather than authority. Direct project issue
read/ready and list use the exact workspace/project predicates.

Project keys match the real product's 1–16 uppercase ASCII letters.
Two workspaces can contain the same key/name and independently generate
RV-1, RV-2, etc. Invalid or unsupported requests cannot consume an
issue key. Two independent connections racing project issue creation
produce distinct committed keys. A duplicate project inside one workspace,
wrong-project direct item ID, revoked or replaced selected scope, and
unmapped assignee/parent/sprint/subtask reference are refused. An epic may
be created and moved to Ready as in legacy Workboard, but cannot be claimed
as actionable work. The existing claim/submission/approval lifecycle
retains the exact catalogued fields and still uses verified workspace
membership and issue revision.

The older ready-item fixture API is deliberately not a shortcut into a
catalogued project. Project creation refuses existing generic labels or
generated-key namespaces; generic creation in a catalogued project or
reserved issue-key prefix is refused. No automatic adoption or migration
of v1–3 pilot files or production state occurs. Workspace members share
catalogued projects; the separate real private-project authorization
contract must be integrated before promising project-private access.

The direct legacy side-by-side tests compare actual ProjectCreate/List,
IssueCreate, Backlog→Ready, claim, evidence, exact review and issue-history
action labels, real generated key/revision/state plus every supported
supplied creation field, default priority, and reopened readback. They
also exercise owner/member/viewer, same keys in two workspaces, concurrent
counter allocation, rejected field references, explicit scope revocation
and fresh selection. This remains an internal opt-in pilot. The original PostgreSQL v3 preview
is retained on its separate draft stack. This convergence candidate combines
both parent trees and implements the same composite project/issue FKs,
workspace-local keys, scoped counter updates, Backlog/Ready and exact fields
in the optional [PostgreSQL v4 storage fixture](workspace-postgres-rust.md).
The separate shared command adapter candidate runs the same narrow typed
projection on SQLite and PostgreSQL and compares both with actual isolated
legacy commands. The concrete SQLite alias remains unchanged; production
paths, full legacy wire compatibility, real accounts and deployment remain
separate. No migration or public product backend is provided.

## Work still required before a user-facing mode

- Replace pilot credential admission with actual server-side bindings of
  Workboard human account sessions and enrolled agent keys, including
  expiry, credential rotation and subject revocation. Keep trusted local
  provisioning separate from any public enrollment.
- Integrate the demonstrated scoped domain lifecycle with actual Workboard
  domain semantics and approved project/agent settings, including submission
  artifact identity, dependencies, assignee policy, review rejection,
  completion transitions, and explicit recovery of a held/stale submission.
  Do not automatically reuse a prior claim or approval after membership
  changes. Actual product integration must bind independent human/agent
  identities, not merely distinct pilot principal IDs.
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
- Independently qualify the separate optional PostgreSQL storage and
  shared command/transaction integration before exposing it. A shared
  PostgreSQL server does not imply a common product schema or shared runtime
  credential. Keep Workboard, Skillstore, Forge, Gateway and other products
  separated by distinct databases or explicitly isolated namespaces/roles;
  no direct cross-product SQL. The storage fixture does not prove
  distributed execution or production multiuser support.
