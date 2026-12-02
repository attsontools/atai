# AI production verification

The user authorized the production repository, Publisher setup, releases, Catalog publication and Host integration for this work. No additional per-operation approval is pending. Real historical AI data is outside the scope of this verification.

## Published artifacts

- Public repository: https://github.com/attsontools/atai
- Baseline: `v0.1.0-alpha.1`, Actions run `46893785552`.
- Candidate: `v0.1.0-alpha.2`, Actions run `46895360392`.
- Both five-target releases passed their tests and native builds. Each publishes exactly five installers and five signed `.atpkg` files.
- Publisher: `attson-ai-2026-01`, delegated by signed AT Tool Root sequence 15. The private key has an offline backup and was transferred to the `prod` environment without logging it.
- Production Catalog: baseline PR 133, candidate PR 136, current Catalog sequence 38. The Catalog workflow verified all five packages per release, their signatures, payload hashes, exact file layouts, permissions, target and background service contract.
- `v0.1.0-alpha.0` failed CI and is preserved for audit; it is not the tested baseline.

## Executed production tests

AT Tool's `production_extracted_ai_lifecycle` installed the official macOS arm64 baseline in a temporary PluginStore, started the packaged service, persisted a session, disabled/re-enabled, upgraded, rejected a deliberately corrupted installed candidate, rolled back, retried the upgrade, confirmed launch, uninstalled without deleting app data, and reinstalled. All stages passed using controlled fixtures only.

The Host packaged Ollama test passed streaming, split UTF-8, token usage, cancellation, HTTP errors, retry, background completion without a UI subscriber, persisted reopening and stable `AI_STREAM_INTERRUPTED` recovery after a forced service stop. This test found a real Host event-envelope mismatch; the transport regression test failed before the fix and passed afterward.

`scripts/verify-production-service.py` exercised the official Linux arm64 baseline and candidate in an isolated Ubuntu 24.04 container. A temporary CA and local TLS provider server cover **OpenAI-compatible, Anthropic and Ollama**. All three passed model discovery, streaming, split UTF-8, usage, cancellation, HTTP error handling, retry, graceful shutdown cancellation and restart. The test closes the only client connection during generation, waits, reconnects and verifies the persisted complete response. It does not install a system trust certificate or call a real provider.

Verified Linux package SHA-256 (baseline, then candidate):

```text
be74e9c0dcdbc55ff1154803dc30ca1fbaebd5c9f2c1e650c786750f6cb6ba55
13cf23d74716e9e2b2751a48fba7b8c5aab84a116e95c86bccf8599a0c0ebdf0
```

The script requires an expected hash obtained from prior Publisher-signature verification. It also checks every manifest payload hash. Example inside the isolated Linux environment:

```sh
python3 scripts/verify-production-service.py <verified-linux-package.atpkg> \
  --verified-package-sha256 <verified-sha256>
```

## Platform and security boundaries

The service uses fresh `${app_data_dir}/native-services/com.attson.ai` data. Tests create their own legacy sentinels; they do not inspect, migrate, modify or delete real `${app_data_dir}/ai` or `ai-attachments` data. Existing protocol, provider, attachment, storage and chat tests cover strict methods/parameters, bounded errors, opaque attachment DTOs, key-free default exports, content limits, session concurrency and terminal persistence. Host tests cover token consumption, event validation, navigation and service permissions.

The Host retirement branch removes the built-in AI UI, providers, commands, SQLite owner and attachment writer while preserving the 19-method Host API contract and background supervision. Final Host integration and signed five-target Host release remain part of the overall platform-shell closeout.

Interactive macOS/Windows provider UI acceptance, real provider accounts and live Ollama inference are separate from the controlled protocol tests above; these results do not claim those environments were exercised.
