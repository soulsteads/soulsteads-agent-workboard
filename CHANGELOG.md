# Changelog

## 0.7.0-pre

Apply Manager product roles to Workboard accounts, improve managed session recovery messages and update issue selection and browser checks.

## 0.6.1

Changes since [v0.6.0](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.6.0).

### Fixed

- Restore macOS Intel and Apple Silicon archive packaging using the exact upstream license notice and provenance for the pinned Apple framework dependencies. Strict package verification remains in place.
- When the optional Linux desktop client cannot launch, show the local browser address only after the listener identifies itself as Workboard.

### Changed

- Rerun the same Bash install command to update the verified CLI without recreating a board or account. Identical releases are a no-op. For a matching running Linux user service, ask before restarting; stopped services stay stopped. Fresh interactive Linux installs can choose a user service or foreground setup.
- Select the latest stable release, an exact published version, or a locked build of official main. Explicit prereleases can install an available verified platform archive while other builds are pending; stable installs still require a complete release manifest.
- Refresh quickstart instructions and translated READMEs, including a demo of an agent claiming a task. Use lightweight Linux pull-request checks and manually trigger full native release qualification.

## 0.6.0

Changes since [v0.5.0](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.5.0).

### Added

- Set up and sign in with named local human accounts, including explicit first-owner enrollment and recovery of a pending enrollment after closing a browser tab. Board Operators have bounded planning, private project membership and agent roster management without becoming an agent or receiving an agent key.
- Create opt-in private projects with explicit membership and retain the existing shared project workflow. Activating private projects changes the local schema; follow the documented backup and access prerequisites.
- Open the Workboard interface with the native `app` command, retain local sign-in across Linux app relaunches and use the service CLI to inspect, start, stop or restart the Linux user service.
- Configure a loopback listener through the supported local settings file or explicit port, and inspect a worker's claims without displaying lease tokens.
- Build the ordinary release incrementally using root `build.sh`, with explicit optional artifact installation and no silent replacement of an existing executable.

### Changed

- Guide first-project creation and first-owner setup on empty boards; improve phone search results, keyboard focus, activity pagination and sign-in display.
- Refresh the dashboard with the verified shared Platform theme, improve setup/docs and provide eight translated READMEs. Preserve product-specific layout and current release packaging.
- Install the published CLI through the single root `install.sh`. Direct curl-to-Bash examples work across the documented Linux and macOS archive platforms; explicit plan, foreground setup and Linux user-service start remain separate.
- Standardize new user data and binary paths under `~/.soulsteads/`; keep explicit database overrides and separate system-service configuration. Improve Linuxbrew user service continuity with reviewed private executable copies.
- Decode admitted MCP tool calls with official MCP models while retaining the existing exposed transport contract.

### Fixed

- Clear private draft and stale dashboard state on sign-out or access denial, preserve focus during live updates and warn before reloading an unfinished issue.
- Honor selected listener settings during setup; make private systemd unit files and service directories restrictive, use the default config path for an empty XDG setting, and improve missing-service-file guidance.
- Repair operator membership reconciliation and lock ordering, maintain independent review closure and qualify SQLite stopped-backup recovery and restored lease behavior.

### Experimental and qualification only

- Add non-default isolated SQLite workspace reference modules and passive task-state notification fixtures. They are not live team authentication, production PostgreSQL, automatic task notifications, or a new default data path.
- Expand native two-human and sandboxed browser, service, installer and package qualification. Linux service management remains separate from macOS launchd; no new Mac service support is claimed.

## 0.5.0

- Provide native Linux x86-64 and ARM64 and macOS Intel and Apple Silicon release archives, with Debian packages on both Linux architectures.
- Stage and verify the complete six-file release collection and checksum manifest before publishing.
- Validate installed first-run behavior, durable SQLite state, and the dashboard after restart.
- Keep existing Linux service bootstrap and Apple Silicon local archive workflows available.

## 0.4.0

Changes since [v0.3.0](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.3.0).

### Added

- Manage projects, sprints, and issues from the web workspace with an active
  agent key. Submit evidence and record an independent review for unleased work.
- Sign in with a read-only dashboard key. Activity administrators can also browse
  the workspace and see activity across projects without using an agent identity.
- Support MCP `2026-07-28` over stdio with per-request metadata and client
  discovery, while retaining the legacy initialization handshake.
- Build an amd64 Debian package for local installation. The release workflow
  provides the `.deb` as a test artifact on pull requests and manual runs;
  published releases get the Linux x86-64 archive and checksums.

### Changed

- Refresh the web dashboard with the original dark teal sidebar and a matching
  header. The new README screenshots use a disposable workspace and exercise
  the real submission and review workflow.
- Clarify that project search keys are case-sensitive.

### Security

- Omit lease tokens from shared views, events, and stored retry responses.
  Upgrades remove tokens from existing event and retry records without rotating
  active leases or changing existing backups.

## 0.3.0

Changes since [`v0.1.0`](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.1.0), whose peeled commit is [`f11ca5b`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/f11ca5bce1f9). The prior 0.2.0 entry was a draft, not a published release.

### Highlights

- **Executable:** install and invoke the CLI as `soulsteads-workboard`; crate, SQLite database, `WORKBOARD_*` settings, MCP names, and HTTP API identities are unchanged.
- **systemd:** add `service install --user|--system [--run-as USER] [--dry-run]`. It renders or creates one non-overwriting unit for the foreground loopback server and never opens a database, invokes a service manager, enables, or starts a service.
- **Containers and releases:** add non-root Docker/Podman deployment guidance and release asset builds for published GitHub releases.
- **Review closure:** require submitted evidence and an independent review before new work can complete.
- **SQLite startup:** retry temporary lock contention when enabling WAL so concurrent openers can finish upgrading an older board.

### Included commits

All commits already on the public default branch in this release range, before this version update. Unmerged branches are not included.

- [`9833be9`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/9833be988577) Require evidence and independent review for Workboard completion
- [`143704c`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/143704cf4333) chore(release): prepare v0.2.0
- [`cd16201`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/cd162017a983) feat: add Docker and Podman deployment
- [`8c2d093`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/8c2d0937f952) docs: require Docker 28 for loopback publishing
- [`8d60296`](https://github.com/soulsteads/soulsteads-agent-workboard/commit/8d60296e4d5c) ci: build assets when a GitHub release is published
