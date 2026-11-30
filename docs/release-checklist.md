# AI Release Gate

This checklist records the remote and production work required before the AT Tool AI retirement commits may enter `main`. Every unchecked item is unexecuted. This document does not authorize or perform any remote operation.

## Hard Gate

- [ ] Keep AT Tool branch `refactor/remove-all-builtins` isolated from `main` until every item below passes.
- [ ] Obtain separate explicit authorization before each remote action: repository creation, push, branch-protection change, Publisher authorization, tag push, Release publication, Catalog publication, pull request, or merge.
- [ ] Use `v0.1.0-alpha.0` as the baseline and `v0.1.0-alpha.1` as the candidate for upgrade and rollback testing.
- [ ] Preserve the offline Publisher private key outside both repositories and CI logs.
- [ ] Do not read, migrate, modify, or delete real legacy `${app_data_dir}/ai` or `${app_data_dir}/ai-attachments` content during any release-gate step.

## Local Evidence

- [x] `pnpm test`: 7 files, 45 tests passed.
- [x] `pnpm build`: TypeScript and standalone Vite build passed.
- [x] `pnpm package:plugin:test`: plugin build, test signing, package verification, and local macOS arm64 package generation passed.
- [x] `cargo fmt --check --all`: passed.
- [x] `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX15.4.sdk MACOSX_DEPLOYMENT_TARGET=11.0 cargo test`: 38 integration tests passed.
- [x] `SDKROOT=/Library/Developer/CommandLineTools/SDKs/MacOSX15.4.sdk MACOSX_DEPLOYMENT_TARGET=11.0 cargo test --manifest-path src-tauri/Cargo.toml`: desktop crate and doc tests passed.
- [x] AT Tool `pnpm test`: 33 files, 235 tests passed.
- [x] AT Tool `pnpm test:catalog`: 66 tests passed.
- [x] AT Tool `pnpm build`: TypeScript and Vite build passed with no built-in AI chunk.
- [x] AT Tool `pnpm exec vitest run .github/scripts/retired-ai.test.mjs`: 3 retirement-contract tests passed.
- [x] AT Tool Rust tests: 196 passed, 3 external-package tests ignored, 0 failed.

These results are local evidence from 2026-11-30. They do not satisfy the production gate by themselves.

## Repository And Publisher Setup

- [ ] Create the public repository `attsontools/atai` with `main` as its protected release branch.
- [ ] Push the reviewed local commit history only after explicit push authorization.
- [ ] Confirm GitHub Actions has native runners for all five targets:
  - `aarch64-apple-darwin` on `macos-15`
  - `x86_64-apple-darwin` on `macos-15-intel`
  - `aarch64-unknown-linux-gnu` on `ubuntu-24.04-arm`
  - `x86_64-unknown-linux-gnu` on `ubuntu-24.04`
  - `x86_64-pc-windows-msvc` on `windows-latest`
- [ ] Create the `prod` environment and provision `ATAI_PUBLISHER_KEY_ID`, `ATAI_PUBLISHER_PRIVATE_KEY`, and `ATAI_PUBLISHER_PUBLIC_KEY`.
- [ ] Set `ATAI_PUBLISHER_KEY_ID` to `attson-ai-2026-01` and verify the configured public key is derived from the private key.
- [ ] Authorize `attson-ai-2026-01` through the AT Tool offline Root Publisher ceremony without rotating or exposing the Root private key.
- [ ] Confirm the AT Tool Catalog registry maps `com.attson.ai` to `attsontools/atai`, asset prefix `AT.AI`, and exactly `host.theme.read` plus `host.ai.chat`.

## Two-Version Release Assets

- [ ] Push `v0.1.0-alpha.0` only after explicit tag authorization and confirm its release workflow passes the test job and all five native build jobs.
- [ ] Prepare, review, and push `v0.1.0-alpha.1` only after explicit tag authorization; do not mutate the baseline tag or Release.
- [ ] For each version, verify the GitHub Release contains exactly these ten non-empty assets and no extras:
  - `AT.AI_<version>_linux_aarch64.atpkg`
  - `AT.AI_<version>_linux_aarch64.deb`
  - `AT.AI_<version>_linux_x86_64.atpkg`
  - `AT.AI_<version>_linux_x86_64.deb`
  - `AT.AI_<version>_macos_aarch64.atpkg`
  - `AT.AI_<version>_macos_aarch64.dmg`
  - `AT.AI_<version>_macos_x86_64.atpkg`
  - `AT.AI_<version>_macos_x86_64.dmg`
  - `AT.AI_<version>_windows_x86_64.atpkg`
  - `AT.AI_<version>_windows_x86_64.exe`
- [ ] Run `node scripts/verify-release.mjs assets <download-directory> <version>` against the downloaded assets for both versions.
- [ ] Verify every `.atpkg` contains only its signed UI, target `atai-service`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `manifest.json`, and `manifest.sig` payload.
- [ ] Verify every `manifest.sig` with the authorized Publisher public key and verify every payload SHA-256 declared by `manifest.files`.
- [ ] Confirm each manifest uses `com.attson.ai`, the release version and target, Host API `2.0.0` through `2.x`, background service protocol 1, and exactly `host.theme.read` plus `host.ai.chat`.

The workflow publishes five standalone installers and five signed plugin packages. It does not publish top-level checksum assets; do not claim additional assets unless the workflow is deliberately changed and tested.

## Catalog Publication

- [ ] Publish `0.1.0-alpha.0` through the AT Tool Catalog workflow using immutable GitHub Release asset URLs.
- [ ] Confirm Catalog inspection accepts all five `.atpkg` files, `attson-ai-2026-01`, exact file layout, hashes, permissions, background service identity, and licenses.
- [ ] Confirm the signed production Catalog is discoverable by a clean AT Tool installation without automatically installing AI.
- [ ] Publish `0.1.0-alpha.1` through the same workflow and confirm the Catalog exposes it as an upgrade without mutating the baseline release.

## AT Tool Lifecycle

- [ ] Install `0.1.0-alpha.0` from the production Catalog on clean AT Tool profiles for every available supported platform.
- [ ] Launch AI without restarting AT Tool and verify the dynamic tool ID is `plugin:com.attson.ai`.
- [ ] Upgrade from `0.1.0-alpha.0` to `0.1.0-alpha.1` and verify the UI and background Native Service reconnect to the candidate version.
- [ ] Roll back to the previous installed generation and verify the baseline package, data, and service are restored.
- [ ] Disable and re-enable AI; confirm the dynamic entry and background service follow state without restoring a built-in AI tool.
- [ ] Uninstall and reinstall AI; confirm the entry disappears and returns only through the Catalog application.
- [ ] Confirm disabling, uninstalling, or explicitly stopping the service resolves every active generation to `cancelled` or a stable terminal error.

## Provider And Background Matrix

- [ ] Exercise an OpenAI-compatible Provider through model discovery, streaming response, cancellation, retry, and error handling.
- [ ] Exercise Anthropic Claude through model discovery, streaming response, cancellation, retry, and error handling.
- [ ] Exercise local Ollama through model discovery, streaming response, cancellation, retry, and error handling.
- [ ] Start a generation, navigate away from the AI page, and confirm the background service continues and persists deltas without an iframe consumer.
- [ ] Reopen AI and confirm `ai.sessions.get` recovers the authoritative persisted response and terminal state without duplicate text.
- [ ] Restart after an interrupted generation and confirm stale `streaming` messages recover as `AI_STREAM_INTERRUPTED`.
- [ ] Confirm one active generation per session, no more than four concurrent generations service-wide, monotonic event sequences, and persisted terminal state before the terminal event.

## Security And Legacy Data

- [ ] Confirm attachment picker tokens are opaque, single-use, scoped to the requesting application, and rejected after consumption or expiry.
- [ ] Confirm attachment DTOs, exports, events, errors, and logs expose no source path, private copied path, service data directory, or database path.
- [ ] Confirm PNG, JPEG, and WebP content validation, the 20 MiB limit, randomized private copies, and unreferenced-attachment cleanup.
- [ ] Confirm API keys do not appear in logs, public errors, default config exports, session exports, Catalog metadata, or package payloads.
- [ ] Confirm Provider-controlled response bodies, headers, URLs, and parse errors are bounded and cannot expose API keys or local paths.
- [ ] Use controlled legacy-directory fixtures and filesystem access auditing to prove `${app_data_dir}/ai` and `${app_data_dir}/ai-attachments` remain byte-for-byte unchanged and are never opened by the new service; do not inspect real user legacy content.

## Host Retirement Approval

- [ ] Re-run the independent AI application and AT Tool verification matrices against the exact release commits.
- [ ] Confirm the AT Tool package contains no built-in AI Vue files, `src-tauri/src/ai`, AI Tauri commands, Provider clients, AI SQLite owner, AI attachment writer, or legacy AI event names.
- [ ] Confirm AT Tool retains only `host.ai.chat`, the exact 19-method transport, strict event validation, opaque attachment-token consumption, Native Service supervision, dynamic navigation, and package/Catalog validation.
- [ ] With AI disabled, uninstalled, or its service unavailable, confirm AT Tool exposes no hidden AI route, command, database owner, Provider runtime, or fallback implementation.
- [ ] Confirm historical `attool.lastTool=ai-chat` resolves to `plugin:com.attson.ai` only when installed and enabled, otherwise to the dashboard.
- [ ] Archive release URLs, Catalog sequences and versions, Publisher key ID, lifecycle evidence, Provider results, background-generation evidence, security evidence, and the tested platform matrix.
- [ ] Obtain explicit approval before creating a pull request or merging `refactor/remove-all-builtins` into `main`.

Only after every unchecked item above is complete may AI be described as production-complete or its Host retirement commits enter `main`.
