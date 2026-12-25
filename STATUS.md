# Ronin Pocket: status

Status: **alpha**, 2026-12-25. Built for RONIN Labs as S12 by one build agent.

Every required feature works in the **Windows build** at phone-sized windows (390x844 and 412x915)
against a test lab on 127.0.0.1. The app has **never been built for or run on a phone**: the Android
SDK and NDK are on the build machine, but the Rust Android targets are not, and adding them would
have changed the user's Rust toolchain outside this folder. `pocket-agent` has only been built and run
on Windows.

## What was run

| Check | Result | Where |
| --- | --- | --- |
| `node scripts/test-all.mjs --profile release` | 147 passed, 0 failed: Rust 108 (incl. SSH and agent end-to-end), frontend unit 15, UI end-to-end 24 steps; TypeScript check clean | [tests/last-run.txt](tests/last-run.txt) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean on the final code | [docs/VERIFICATION.md](docs/VERIFICATION.md) |
| `node scripts/measure.mjs --profile release` | startup, vault, memory, refresh, log latency, agent throughput | [docs/PERFORMANCE.md](docs/PERFORMANCE.md) |
| `node scripts/screenshots.mjs --profile release` | 11 captures of the release build, each opened and checked | [docs/screenshots/](docs/screenshots/README.md) |
| Newcomer path from a fresh clone: `npm ci`, `npm run build:app`, `npm run build:tools`, `npm test` | GREEN, 147 passed, 0 failed | [docs/VERIFICATION.md](docs/VERIFICATION.md) |
| `examples/deploy-hook.sh` against a local agent, and `npm run try-lab` through a pipe | both behave as documented | [docs/VERIFICATION.md](docs/VERIFICATION.md) |
| `node scripts/release.mjs --out ../../builds/ronin-pocket` | release folder from committed source, started once from there | `builds/ronin-pocket/BUILD.txt`, `SHA256SUMS.txt`, `SMOKE-TEST.txt` |
| Accessibility | axe-core, touch targets, overflow, keyboard at both sizes | [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md) |
| `.github/workflows/ci.yml` | **not run** (written only; no remote) | |

## Required features

| Feature | State |
| --- | --- |
| Authorized SSH connections | Working: app-made ed25519 keys, host-key confirmation, pinning, changed key blocks, guarded re-verify |
| Server health | Working: through pocket-agent or agentless over SSH |
| Deployment notifications | Working while the app is open (`pocket-agent notify deploy`, feed, badge, toast). Mobile push: out of scope |
| Application logs | Working: agent cursor and `tail -F` over SSH, filters, hostile text kept as text |
| Project status | Working: version, environment and state per project |
| Service monitoring | Working: tcp, http, process checks in the agent; systemd over SSH against the test server. The agent's systemd check is untested on Linux |
| Secure credential storage | Working: Argon2id + XChaCha20-Poly1305 vault, throttle, auto-lock, no OS keychain |
| Responsive mobile-native design | Working at phone sizes on Windows; **not run on a phone** |

Untested parts, limitations and blockers are listed in [ronin.project.json](ronin.project.json), the
README's Limitations and [SECURITY.md](SECURITY.md).

## Blockers

* Android: needs `rustup target add` for the Android targets (outside ronin-apps), then
  `npx tauri android init` and `npx tauri android build`.
* iOS: needs macOS and Xcode.

## Next

See [ROADMAP.md](ROADMAP.md): run on a phone, a Linux build of pocket-agent, an end-to-end test against
OpenSSH, fuzzing.
