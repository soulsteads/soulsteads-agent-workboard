# Native releases

Use a checksummed native package when you don't want to build from source. For a new disposable board or a background service, follow [quickstart options](operations.md#quickstart-options) after installing.

## Choose the release archive or package

Workboard 0.5.0 distributes the following native artifacts:

| Platform | Artifact |
| --- | --- |
| Linux x86-64 and ARM64 | tar.gz archive or Debian package (amd64/arm64) |
| macOS Intel and Apple Silicon | tar.gz archive |

Download the matching artifact and `SHA256SUMS` from the same [GitHub release](https://github.com/soulsteads/soulsteads-agent-workboard/releases/tag/v0.5.0). Verify its exact digest before extraction or installation.

Use Ubuntu 24.04 (glibc 2.39) or a newer compatible Linux distribution for
the 0.5.0 native archives. Debian package metadata declares the actual loader
and shared-library dependencies. The 0.4.0 service quickstart remains pinned
to its original Linux x86-64 release and prerequisites.

## Install and check the executable

- **Archive:** extract it into a private directory; copy the complete archive's notices with its executable. Run its `soulsteads-workboard --version` and `--help`.
- **Debian package:** use `sudo apt install ./soulsteads-agent-workboard_0.5.0-1_amd64.deb` or the equivalent arm64 filename for your architecture.

No compiled package starts a service. Use a separate SQLite database for evaluation. Stop current processes and back up an existing database before changing versions.

## How releases are verified

The native release workflow tests the four hosted platforms and both Debian
installs with a synthetic database. Dispatch it on main with the exact tested
main commit SHA to produce the six payloads and SHA256SUMS. Stage that
verified artifact set on the intended GitHub draft before publishing. The
published-event job verifies the tagged commit and asset digests, with read-only
permissions. Native publication is separate from container qualification.

## Build a Debian package from source

Build on Debian 13 or Ubuntu 24.04. Install `build-essential`, `binutils`,
`pkg-config`, `cmake`, `libssl-dev`, `dpkg`, Python 3.11 or newer, and Rust
1.100.0 or newer.

```sh
scripts/build-deb.sh dist/debian
```

The package uses the build host’s library ABI. Prefer a native release asset
when installing rather than building the package yourself.

## Shared web theme source pin

The browser theme is an Apache-2.0 source bundle from the public
[Soulsteads Platform exporter](https://github.com/soulsteads/soulsteads-platform/blob/ea2e08ec4a86508fa34d7a32b639c0ee8504b59a/docs/component-distribution.md).
The fixed `platform/` Git submodule pins reviewed revision
`ea2e08ec4a86508fa34d7a32b639c0ee8504b59a`, with component `ui-theme` and
independent manifest SHA-256
`437e13c26a6a4d97e8d50561c93933e665e41c3e5ac8438864a090007af4e97f`.

For a trusted **fresh Git checkout**, run `bash scripts/verify-platform.sh`
before building. It verifies the committed declaration and gitlink, fetches
only that public Platform submodule over HTTPS, then verifies the committed
snapshot without network access. CI uses this same gate. Do not run it on
reused checkouts or use recursive submodule initialization.

For a maintainer refresh, export from the independently reviewed local
Platform commit, verify the resulting independent manifest pin, update the
gitlink, `web/platform-ui/theme.css`, `web/platform-ui/components.json` and
the checked-in verification pins together, then review the committed result.
Ordinary Workboard source packages retain the generated bundle and
attribution without needing the submodule. The package's
`cargo test --locked --test web` checks the embedded bytes and source pin.

Workboard serves the theme together with its product styles on the existing
`/styles.css` route. Users do not need a Platform checkout, a separate
Platform dependency, an additional browser request or runtime network access
to Platform.

## Apple Silicon CI smoke test

The regular [CI workflow](../.github/workflows/ci.yml) also checks a native
archive separately from the release workflow. It verifies the checksum,
extracts the binary, and creates and reads a demo project in an isolated
database. This check does not install a service or publish a release.
