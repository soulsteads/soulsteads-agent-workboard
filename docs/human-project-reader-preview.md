# Isolated human project-read grant preview

**Internal library foundation only; not a product role or tenant support.**
The optional `human-project-reader-preview` feature is deliberately dormant.
It has no CLI, web, MCP, browser or product authentication entrypoint.
Do not point a running Workboard service at its database.

## Why this is a separate increment

Today's named human Board Operator sees all private projects. Board Viewer
reads the existing shared dashboard; agent private-project membership is a
separate principal and credential. The real two-human product test in #183
demonstrates that policy. Neither a global operator nor a same-named agent
should be considered a scoped human project reader.

This preview uses the real Accounts schema, admin password verification,
Argon2id credentials and native account session checks. It creates a fresh,
empty private disposable directory's account database with its own version
4 marker. The existing v1, pending enrollment v2 and operator v3 account stores
are not migrated or accepted by the preview. Ordinary Accounts open refuses
preview v4 even in a feature-enabled build; the service, account CLI, enrollment
and default binary cannot open or select its grants. It adds no dependency.

An explicitly authenticated account administrator may grant a named enabled
Board Viewer account a read-only **metadata** scope for an existing private
project ID, verified against the host-owned Store. A project grant does not
grant board access or a new public role. This eligible existing account role
is only a fixture foundation; a future dedicated role must default-deny
ungranted shared and private projects.

A selected proof is opaque, nonserializable and binds a live session digest,
account generation, grant generation, account-store origin and project ID.
An account writer reservation rechecks all of these and the current private
project existence for each invocation. Role/enable changes retire the grants
in the same account transaction; password changes and session revocation
invalidate old selections through the existing account/session generation.
Revocation denies a previous selection even after regrant; a new grant gets
a monotonically increasing generation in the same live store. Other users and
projects are not changed. The callback sees username/project metadata only;
it is not permission to read a board document or execute any operation.

## Required gates before a production role

The current project key is not an immutable board origin; restored/cloned
stores or board replacements are not qualified. A production scope must bind
a verified immutable board/workspace/project identity and explicitly rotate
a restored origin before old proof or grant reuse is possible. The account
reservation and separate board checks are not cross-store atomic; actual
board data reads need an account-to-board lock/order and revalidation boundary
that covers their complete scope.

Before exposing any new public role, qualify every path with default-deny
scope, current identity/role/revision, grant generation, project filtering,
cross-reference and redaction checks:

- Human enrollment/login/logout/session discovery and cookie/tab binding,
  account administration and grant management via explicit local host
  authorization; never turn enrollment into board access.
- Dashboard overview/project chooser, global roster and activity metadata;
  each result and nested projection must only reveal admitted scope.
- Issue detail, comments, issue events, paginated activity, links/related
  issue metadata, project/sprint and blocker queries, searches, saved
  filters and any response cache or stale tab state.
- All human and legacy command dispatch, idempotency receipts, HTTP/MCP/CLI
  read and write paths, agent bearer/observer/admin-key separation; the scoped
  reader must never inherit any agent, global Board Operator or command
  authority, including claim, delegation, webhook or tool actions.
- Event streams/SSE and polling: revalidate before each disclosure;
  do not expose global or private agent streams to a human scope by fallback.
- Existing single-user/legacy behavior and global host administrator
  recovery must remain separately explicit. Validate real two-human,
  two-project isolation, revoke/regrant without old access, restart/backup,
  cross-project denial and browser state reset on the actual product.

## Qualification

`cargo test --locked --features human-project-reader-preview --lib project_reader_preview`
uses private disposable directories, actual Account and private project Store
records, real current credential/session checks and actual independent SQLite
writer contention. It does not use live accounts, providers, network,
browser, real deployment or any productive board data.
