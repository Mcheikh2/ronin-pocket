# Ronin Pocket: status

Status: **alpha**, 2026-12-25. Built for RONIN Labs as S12 by one build agent.

**Independent review, 2026-12-25: verified with issues** ([VERIFICATION.md](VERIFICATION.md)). A fresh
clone reproduced the build and all 147 tests; the review found and fixed one medium security gap (text
from a modified agent was not made visible: U+202E could make version 1.4.2 read "2.4.1") and four low
issues, added tests for each, and rebuilt the release folder. 151 tests pass now.

Every required feature works in the **Windows build** at phone-sized windows (390x844 and 412x915)
against a test lab on 127.0.0.1. The app has **never been built for or run on a phone**: the Android
SDK and NDK are on the build machine, but the Rust Android targets are not, and adding them would
have changed the user's Rust toolchain outside this folder. `pocket-agent` has only been built and run
on Windows.

## What was run

| Check | Result | Where |
| --- | --- | --- |
| `node scripts/test-all.mjs` (release build), after the review | 151 passed, 0 failed: Rust 112 (incl. SSH and agent end-to-end), frontend unit 15, UI end-to-end 24 steps; TypeScript check clean | [tests/last-run.txt](tests/last-run.txt) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean on the final code (re-run after the review's fixes) | [docs/VERIFICATION.md](docs/VERIFICATION.md), [VERIFICATION.md](VERIFICATION.md) |
| `node scripts/measure.mjs --profile release` | startup, vault, memory, refresh, log latency, agent throughput; re-run by the review at `bfb89cf` with matching numbers | [docs/PERFORMANCE.md](docs/PERFORMANCE.md), [VERIFICATION.md](VERIFICATION.md#3-measurements-re-run) |
| `node scripts/screenshots.mjs --profile release` | 11 captures of the release build, each opened and checked | [docs/screenshots/](docs/screenshots/README.md) |
| Newcomer path from a fresh clone: `npm ci`, `npm run build:app`, `npm run build:tools`, `npm test` | GREEN, 147 passed, 0 failed (builder at `012b609`; reviewer again at `bfb89cf`) | [docs/VERIFICATION.md](docs/VERIFICATION.md), [VERIFICATION.md](VERIFICATION.md) |
| Review checks: `tests/review/hostile-agent.mjs`, `vault-cases.mjs`, `agent-probe.mjs` | a fake hostile agent shown as text (fixed build), 7 damaged or crafted vaults refused with files untouched, agent probes answered as documented | [VERIFICATION.md](VERIFICATION.md) |
| `npm audit` / `cargo audit` | 0 vulnerabilities / **not run** (cargo-audit not installed) | [VERIFICATION.md](VERIFICATION.md) |
| `examples/deploy-hook.sh` against a local agent, and `npm run try-lab` through a pipe | both behave as documented | [docs/VERIFICATION.md](docs/VERIFICATION.md) |
| `node scripts/release.mjs --out ../../builds/ronin-pocket` | rebuilt by the review from `d715c2b` (with the fixes), checksums OK, started once from there | `builds/ronin-pocket/BUILD.txt`, `SHA256SUMS.txt`, `SMOKE-TEST.txt` |
| Accessibility | axe-core, touch targets, overflow, keyboard at both sizes | [docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md) |
| `.github/workflows/ci.yml` | **not run** (written only; no remote) | |

## Required features

| Feature | State |
| --- | --- |
| Authorized SSH connections | Working: app-made ed25519 keys, host-key confirmation, pinning, changed key blocks, guarded re-verify |
| Server health | Working: through pocket-agent or agentless over SSH |
| Deployment notifications | Working while the app is open (`pocket-agent notify deploy`, feed, badge, toast). Mobile push: out of scope |
| Application logs | Working: agent cursor and `tail -F` over SSH, filters, hostile text kept as text (and, since the review, every other text an agent sends) |
| Project status | Working: version, environment and state per project |
| Service monitoring | Working: tcp, http, process checks in the agent; systemd over SSH against the test server. The agent's systemd check is untested on Linux |
| Secure credential storage | Working: Argon2id + XChaCha20-Poly1305 vault, throttle, auto-lock, no OS keychain |
| Responsive mobile-native design | Working at phone sizes on Windows; **not run on a phone** |

Untested parts, limitations and blockers are listed in [ronin.project.json](ronin.project.json), the
README's Limitations and [SECURITY.md](SECURITY.md).

## Open issues from the review

Never run on a phone (high); pocket-agent never built or run on Linux (medium); no `cargo audit`, CI
never run, local users can tie up the agent's 32 connection slots, no screen-reader run (low). The
full list with severities is in [VERIFICATION.md](VERIFICATION.md#9-open-issues).

## Blockers

* Android: needs `rustup target add` for the Android targets (outside ronin-apps), then
  `npx tauri android init` and `npx tauri android build`.
* iOS: needs macOS and Xcode.

## Next

See [ROADMAP.md](ROADMAP.md): run on a phone, a Linux build of pocket-agent, an end-to-end test against
OpenSSH, fuzzing.
