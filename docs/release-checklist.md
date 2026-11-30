# Network Release Gate

This checklist records the remote and production work required before the AT Tool Network retirement commits may enter `main`. It does not authorize or perform any remote operation.

## Hard Gate

- [ ] Keep AT Tool branch `refactor/remove-all-builtins` isolated from `main` until every item below passes.
- [ ] Use `v0.1.0-alpha.0` as the baseline and `v0.1.0-alpha.1` as the candidate for upgrade and rollback testing.
- [ ] Preserve the offline Publisher private key outside both repositories and CI logs.

## Local Evidence

- [x] `pnpm test`: 6 files, 19 tests passed.
- [x] `pnpm build`: TypeScript and standalone Vite build passed.
- [x] `pnpm package:plugin:test`: plugin build, test signing, package verification, and local macOS aarch64 package generation passed.
- [x] `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk cargo fmt --check --all`: passed.
- [x] `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk cargo test`: 24 integration tests passed.
- [x] `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX26.5.sdk cargo test --manifest-path src-tauri/Cargo.toml`: desktop crate and doc tests passed.
- [x] AT Tool `pnpm test`: 35 files, 252 tests passed.
- [x] AT Tool `pnpm test:catalog`: 63 tests passed.
- [x] AT Tool `pnpm build`: TypeScript and Vite build passed with no built-in Network chunk.
- [x] AT Tool Rust tests: 229 passed, 3 external-package tests ignored, 0 failed.

These results are local evidence from 2026-11-30. They do not satisfy the production gate by themselves.

## Repository And Publisher Setup

- [ ] Create the public repository `attsontools/atnetwork` with `main` as its protected release branch.
- [ ] Push the reviewed local commit history only after explicit remote authorization.
- [ ] Confirm GitHub Actions has native runners for all five targets:
  - `aarch64-apple-darwin` on `macos-15`
  - `x86_64-apple-darwin` on `macos-15-intel`
  - `aarch64-unknown-linux-gnu` on `ubuntu-24.04-arm`
  - `x86_64-unknown-linux-gnu` on `ubuntu-24.04`
  - `x86_64-pc-windows-msvc` on `windows-latest`
- [ ] Create the `prod` environment and provision `ATNETWORK_PUBLISHER_KEY_ID`, `ATNETWORK_PUBLISHER_PRIVATE_KEY`, and `ATNETWORK_PUBLISHER_PUBLIC_KEY`.
- [ ] Set `ATNETWORK_PUBLISHER_KEY_ID` to `attson-network-2026-01` and verify the configured public key is derived from the private key.
- [ ] Authorize `attson-network-2026-01` through the AT Tool offline Root Publisher ceremony without rotating or exposing the Root private key.
- [ ] Confirm the AT Tool Catalog registry maps `com.attson.network` to `attsontools/atnetwork`, asset prefix `AT.Network`, and permissions `host.theme.read` plus `host.network.diagnostics`.

## Two-Version Release Assets

- [ ] Push `v0.1.0-alpha.0` only after explicit tag authorization and confirm its release workflow passes the test job and all five native build jobs.
- [ ] Prepare, review, and push `v0.1.0-alpha.1` only after explicit tag authorization; do not mutate the baseline tag or release.
- [ ] For each version, verify the GitHub Release contains exactly these ten non-empty assets and no extras:
  - `AT.Network_<version>_linux_aarch64.atpkg`
  - `AT.Network_<version>_linux_aarch64.deb`
  - `AT.Network_<version>_linux_x86_64.atpkg`
  - `AT.Network_<version>_linux_x86_64.deb`
  - `AT.Network_<version>_macos_aarch64.atpkg`
  - `AT.Network_<version>_macos_aarch64.dmg`
  - `AT.Network_<version>_macos_x86_64.atpkg`
  - `AT.Network_<version>_macos_x86_64.dmg`
  - `AT.Network_<version>_windows_x86_64.atpkg`
  - `AT.Network_<version>_windows_x86_64.exe`
- [ ] Run `node scripts/verify-release.mjs assets <download-directory> <version>` against the downloaded assets for both versions.
- [ ] Verify every `.atpkg` contains only its signed UI, target `atnetwork-service`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, and `manifest.sig` payload.
- [ ] Verify every `manifest.sig` with the authorized Publisher public key and verify every payload SHA-256 declared by `manifest.files`.
- [ ] Confirm each manifest uses `com.attson.network`, the release version and target, Host API `2.0.0` through `2.x`, on-demand service protocol 1, and exactly `host.theme.read` plus `host.network.diagnostics`.

The workflow publishes five standalone installers and five signed plugin packages. It does not publish top-level checksum assets; do not claim additional assets unless the workflow is deliberately changed and tested.

## Catalog Publication

- [ ] Publish `0.1.0-alpha.0` through the AT Tool Catalog workflow using immutable GitHub Release asset URLs.
- [ ] Confirm Catalog inspection accepts all five `.atpkg` files, `attson-network-2026-01`, exact file layout, hashes, permissions, service identity, and licenses.
- [ ] Confirm the signed production Catalog is discoverable by a clean AT Tool installation.
- [ ] Publish `0.1.0-alpha.1` through the same workflow and confirm the Catalog exposes it as an upgrade without mutating the baseline release.

## AT Tool Lifecycle

- [ ] Install `0.1.0-alpha.0` from the production Catalog on clean AT Tool profiles for every available supported platform.
- [ ] Launch Network without restarting AT Tool and verify the dynamic tool ID is `plugin:com.attson.network`.
- [ ] Upgrade from `0.1.0-alpha.0` to `0.1.0-alpha.1` and verify the UI and Native Service reconnect to the candidate version.
- [ ] Roll back to the previous installed generation and verify the baseline package and service are restored.
- [ ] Disable and re-enable Network; confirm the dynamic entry and on-demand service follow state without restoring a built-in Network tool.
- [ ] Uninstall and reinstall Network; confirm the entry disappears and returns only through the Catalog application.

## Real Diagnostics Matrix

- [ ] On macOS arm64, run a successful and a failing Ping, check an open and a closed TCP port, and resolve a hostname with DNS.
- [ ] On macOS x86_64, run the same Ping, port, and DNS checks where an Intel release machine is available.
- [ ] On Windows x86_64, run the same Ping, port, and DNS checks.
- [ ] On Linux x86_64, run the same Ping, port, and DNS checks.
- [ ] On Linux arm64, run the same Ping, port, and DNS checks where an arm64 release machine is available.
- [ ] Confirm invalid hosts, out-of-range ports, oversized port specs, timeouts, and resolver/process failures return stable bounded errors without exposing local paths or arbitrary command execution.

## Host Retirement Approval

- [ ] Re-run the independent application and AT Tool verification matrices against the exact release commits.
- [ ] Confirm the AT Tool package contains no built-in Network Vue files, `network/` Rust module, `ping_host`, `check_ports`, or `resolve_dns` command.
- [ ] Confirm AT Tool retains only `host.network.diagnostics`, the exact three-method transport, Native Service supervisor, dynamic navigation, and package/Catalog validation.
- [ ] With Network disabled, uninstalled, or its service unavailable, confirm AT Tool exposes no hidden diagnostic route, command, or fallback implementation.
- [ ] Archive release URLs, Catalog sequence and version, Publisher key ID, lifecycle evidence, real diagnostic results, and the tested platform matrix.
- [ ] Obtain explicit approval before merging `refactor/remove-all-builtins` into `main`.

Only after every unchecked item above is complete may Network be described as production-complete or its Host retirement commits enter `main`.
