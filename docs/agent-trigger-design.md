# Agent triggers: notify the next agent when work changes

**Design preview only.** Workboard does not currently configure or deliver agent
triggers over ACP. This proposal and its internal synthetic tests do not add a
public command, API route, service, dependency or ACP session.

## What the operator would see

A team finishes a task, an independent reviewer approves the current submission,
and a person marks the task Done. The operator wants a particular registered
agent to learn that work finished without asking it to poll the board.

A future trigger could let an authorized operator select:

| Field | Example |
| --- | --- |
| Project | Engineering |
| Task (optional) | ENG-24, or all tasks in this project |
| State | Done |
| Recipient | Release coordinator, a previously admitted agent |
| Delivery mode | Notify only (default proposed) |

The rule begins with the current event cursor rather than sending old work.
The operator can see Pending, Delivered or Held (outcome unknown or permission
no longer available), disable the rule and inspect a minimal receipt. A second,
genuine completion after reopening the issue is a new event; polling the
same completion again is not.

The notification is not permission to access the task or run anything. The
recipient uses its own existing, authorized Workboard read access if it chooses
to look up the task. This does not bypass evidence, independent review,
membership, claim or revision checks.

## What Workboard already provides

- `IssueTransition` in `src/store.rs` checks issue revision, permitted state
  change, blockers and assignee. A transition to Done requires evidence and
  independent approval of the exact current submission.
- `save` increments the issue revision and records the event within the same
  transaction. The `issue_transitioned` event contains the resulting state;
  it does not separately record the prior state. A trigger can match the
  new status without guessing the old status.
- `Store::events_after_as` and `stream_cursor_as` use an existing live
  Workboard agent key and project membership. A private project has its own
  event stream and event IDs, not globally unique event IDs. It reads only
  one private frame per scope check.
- Existing `src/webhooks.rs` is durable ordered **at-least-once** push with a
  persisted cursor. That is not permission to send its full event snapshot
  to an agent or replay an uncertain agent operation.

## Proposed boundary

The passive inbox is a future host contract, not an ACP command. A host would
have to explicitly admit a named recipient and provide a durable notification
inbox or equivalent passive delivery interface. ACP session/prompt is for
starting an agent turn; do not reinterpret it as a passive delivery mechanism.

The proposed notification carries only:

- Stable delivery ID, derived from an immutable rule identity and the
  project-scoped event ID.
- Task identifier, event ID, current issue revision and resulting state.

It does not carry issue title, body, evidence, instructions, lease, API key,
shell command, arbitrary endpoint or a provider credential. Destination
selection is a host-owned identity binding, not an address supplied by an
issue. The rule and recipient binding are retained in private host metadata;
the key remains in existing host credential custody.

A future durable outbox needs an immutable board origin, project/rule identity,
authorized creation and disablement, a non-reused membership/recipient grant
epoch, cursor and unique delivery ID. Enqueue and cursor advance together.
A known offline recipient before any delivery attempt can remain queued.
Persist an attempt before contacting the host; an interrupted or unknown
outcome stays Held until the host can reconcile the same receipt. No automatic
retry of an uncertain turn or operation. Receiver deduplication is distinct
from external execution guarantees.

### Scope checks and limitations

The current Store supports checking an authenticated source and recipient's
current private membership and reading the precise scoped event under each
key. The internal fixture uses those existing checks at admission, scan and
delivery. It does not copy private events into the shared stream.

This is **not** a full production authorization guarantee. Existing agent
project membership rows do not have a durable grant generation; agent
membership grant/revoke does not always produce a corresponding private
event. A revoke observed by the fixture permanently holds that rule's
pending deliveries, even if the agent is later granted access again. It
cannot prove that a revoke and regrant that occurred entirely between
observations is fenced. The production design needs non-reused grant
generations, exact rule authority and durable origin/restoration semantics
before private triggers can ship. The fixture's Store reads and separate
outbox/inbox commits are not cross-store atomic; a production handoff needs
an explicit last-authorized delivery boundary and reconciliation protocol.
No concurrent dispatcher, network, live identity or cross-host authorization
is qualified by this test.

If a user later expressly chooses “wake and respond,” that is a separate
integration and consent boundary: the host must distinguish passive
notifications from an explicitly permitted turn, establish scope and
allowlisted destination, cap work, prevent trigger cycles and verify current
authority again before any effect. No automatic tool execution or prompt
dispatch is proposed here.

## Acceptance for this internal design fixture

Qualification: `cargo test --locked --lib agent_trigger_fixture`.

| Scenario | Expected result |
| --- | --- |
| Actual issue is created, readied, started, submitted and independently reviewed | No notification before the matching Done transition; premature closure and self review are refused by Store. |
| Matching completion | Exactly one narrow notice and stable ID on repeat scans; no issue content or credentials. |
| Prior completion, nonmatching task/project or other state/event | No notification; nonmatching events do not stall scanning. |
| Known offline before dispatch, then restart | Pending without attempt; independent database reopen delivers once. |
| Interrupted before receipt or after receipt but before acknowledgement | Held after reopen, no automatic second delivery; receipt readback distinguishes the observed cases. |
| Different private project or outsider | No matching notification; actual scoped reads refuse disclosure. |
| Source or destination loses observed private membership | Held without sending; later grant does not replay the old rule. |
| Fixture receives notice | Does not write to Workboard, start any agent session or produce further board events. |

The disposable on-disk SQLite outbox/inbox and actual Workboard Store database
are owned by the test. A receiver is an in-process synthetic passive inbox, not
ACP, not a real agent, and not a product UI. No live accounts, credentials,
network, provider, workflow execution or daemon is used.

## Next implementation decision

First define the explicit host inbox and reconciliation contract, the durable
scope-generation/origin model, and rule ownership. Then qualify a real passive
host receiver in an isolated fixture. Only afterward should a user-facing
trigger editor or CLI configuration be considered. A separate opt-in wake
mode, if desired, should have its own design and qualification, not silently
change the semantics of a notification.
