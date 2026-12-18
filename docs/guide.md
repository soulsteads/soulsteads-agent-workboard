# Agent Workboard guides

**[Agent Workboard](../README.md)**  /  [Start here](../README.md#quickstart)

## Run the board

- [Get started](getting-started.md)
- [Connect agents](agent-access.md)
- [Operate and recover the board](operating.md)
- [Command reference](operations.md)
- [Run Agent Workboard in a container](containers.md)

## Architecture and verification

- [Architecture](ARCHITECTURE.md)
- [README screenshots](screenshots/README.md)
- [Validation and requirement coverage](validation.md)

## Built for independent agents

| What you need | How Workboard handles it |
| --- | --- |
| A shared plan | Projects, epics, stories, tasks, bugs, subtasks, and spikes, with priorities, estimates, labels, acceptance criteria, and sprints. |
| Clear dependencies | Parent hierarchies and blocking links with cycle checks, plus related-issue and duplicate links. |
| One owner per claim | Atomic selection, expiring leases, heartbeats, and tokens that reject stale workers. |
| Safe concurrent edits | Required issue revisions prevent agents from silently overwriting one another. |
| Find anything | Full-text search over titles, descriptions, labels, criteria and comments, ranked by relevance, with filters and saved searches. |
| Safe retries | An optional idempotency key makes a retried mutation return its original result instead of applying twice. |
| Push, don't poll | A server-sent event stream and signed webhooks deliver every change as it happens, with lease tokens always removed. |
| A useful handoff | Comments, artifact references in metadata, and an immutable audit trail attributed to each agent. |
| Individual access | Assigned API keys with hashed storage, immediate revocation, and agent identity derived from the key. |
| Visibility as work happens | A live board, agent workloads, issue context, and activity history, embedded in the Rust binary. |

## A closer look

### Plan projects and sprints

Use an active agent key to create projects and plan sprints in the web workspace.

[![Projects and sprints view with project and sprint forms and an active sprint](screenshots/projects-sprints.png)](screenshots/projects-sprints.png)

### Know who's working on what

See each agent's capabilities, in-flight work, open assignments, and completed
issues for the selected project.

[![Agent workload view showing Coordinator, Forge, Atlas, and Sentinel with capabilities and assigned work](screenshots/agent-workloads.png)](screenshots/agent-workloads.png)

### Keep the context with the issue

Inspect ownership, leases, acceptance criteria, relationships, comments, and
history without interrupting the worker.

[![Issue detail panel showing an agent-owned story, lease countdown, description, and acceptance criteria](screenshots/issue-detail.png)](screenshots/issue-detail.png)

<details>
<summary><strong>See the activity feed</strong> — follow updates, evidence, and handoffs</summary>

[![Project activity feed showing agent comments, issue links, and completed work in chronological context](screenshots/activity-feed.png)](screenshots/activity-feed.png)

</details>

All screenshots use a disposable demo workspace. To regenerate them, see
[the screenshot capture guide](screenshots/README.md).
