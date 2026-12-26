# Ronin Pocket: status

Status: **alpha**, version **0.1.1**, 2026-12-26. Built for RONIN Labs as S12 by one build agent.

**Independent review, 2026-12-25: verified with issues** ([VERIFICATION.md](VERIFICATION.md)). A fresh
clone reproduced the build and all 147 tests; the review found and fixed one medium security gap (text
from a modified agent was not made visible: U+202E could make version 1.4.2 read "2.4.1") and four low
issues, added tests for each, and rebuilt the release folder.

**Wave-3 improvement pass, 2026-12-25 and 26** ([VERIFICATION.md, Wave 3 improvements](VERIFICATION.md#wave-3-improvements)):
version 0.1.1. The tests no longer write to the user's temp folder and remove their own folders, also
when they fail. Three of the review's low issues are fixed, each with a test that failed before:

* A crafted vault could make one unlock try cost 9.5 s and 1 GiB. Now the worst case is 1.1 s and
  283 MiB.
* The agent's accept loop could spin.
* The `Bearer` scheme was case-sensitive.

The atomic write now has a crash test, and `cargo audit` and `npm audit` found nothing. The release is
a versioned zip, started once from an unpacked copy. 161 tests pass.

**Wave-3 verification, 2026-12-26: verified with issues** ([VERIFICATION.md, Wave 3
verification](VERIFICATION.md#wave-3-verification)). An independent verifier worked from a fresh clone
and checked each change:

* Each new test fails on the code before its change and passes after it.
* The measurements were repeated: 25 temporary folders per Rust run before the fix, 0 after. An unlock try
  of the costliest crafted vault took 1,050.8 MiB before and 282.9 MiB after. Lower-case `bearer` got 401 before
  and 200 after.
* The released zip passes its checks and its smoke test from a copy.
* The screenshot script ran against the shipped programs.

The suite reached 161 passed, 0 failed, but it is not reliably green on a loaded machine. The agent
end-to-end test failed 3 of 8 runs. Once, a failure left that test's pocket-agent running, and the
next run failed because of it. This is a test defect that predates wave 3; it is reported, not fixed.

Every required feature works in the **Windows build** at phone-sized windows (390x844 and 412x915)
against a test lab on 127.0.0.1. The app has **never been built for or run on a phone**: Android needs
the Android SDK, the NDK and the Rust Android targets, which must not be installed in this studio run
(the builder reported an SDK and NDK on the machine; that folder is outside ronin-apps and was not
checked). `pocket-agent` has only been built and run on Windows.

## What was run

| Check | Result | Where |
| --- | --- | --- |
| `node scripts/test-all.mjs` (release build), wave 3 | 161 passed, 0 failed: Rust 120 (incl. SSH and agent end-to-end and the atomic-write crash test), frontend unit 15, UI end-to-end 26 steps; TypeScript check clean; no test folder or temporary file left behind | [tests/last-run.txt](tests/last-run.txt) |
| `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` | clean on the final code | [VERIFICATION.md](VERIFICATION.md#wave-3-improvements) |
| `cargo audit` 0.23.0 / `npm audit` | 0 vulnerabilities and 0 warnings in 464 crates / 0 vulnerabilities (2026-12-26) | [docs/cargo-audit.txt](docs/cargo-audit.txt) |
| `node scripts/release.mjs --out ../../builds/ronin-pocket`, then `node scripts/smoke-release.mjs ../../builds/ronin-pocket` | `ronin-pocket-0.1.1-windows-x64.zip` from commit `e114358`; checksums OK; the unpacked app passed 16 of 16 smoke checks | `builds/ronin-pocket/BUILD.txt`, `SHA256SUMS.txt`, `SMOKE-TEST.txt` |
| Review checks: `tests/review/hostile-agent.mjs`, `vault-cases.mjs`, `agent-probe.mjs` | a fake hostile agent shown as text; 9 damaged or crafted vaults refused with files untouched (0.1.1: the old KDF ceiling is refused); agent probes answered as documented (lower-case `bearer` accepted since 0.1.1) | [VERIFICATION.md](VERIFICATION.md) |
| `node scripts/measure.mjs --profile release` | startup, vault, memory, refresh, log latency, agent throughput; re-run by the review at `bfb89cf` with matching numbers; not re-run for 0.1.1 | [docs/PERFORMANCE.md](docs/PERFORMANCE.md) |
| `node scripts/screenshots.mjs --profile release` | 11 captures of the release build, each opened and checked, plus 3 review captures and 1 wave-3 capture | [docs/screenshots/](docs/screenshots/README.md) |
| Newcomer path from a fresh clone: `npm ci`, `npm run build:app`, `npm run build:tools`, `npm test` | GREEN, 147 passed, 0 failed (builder at `012b609`; reviewer again at `bfb89cf`). For 0.1.1 the wave-3 verifier ran it at `3481a16`: GREEN, 161 passed, 0 failed, then once NOT GREEN (70 passed, 1 failed: a pocket-agent left by an earlier failed run of the agent end-to-end test held its port), then GREEN, 161 passed, 0 failed | [docs/VERIFICATION.md](docs/VERIFICATION.md), [VERIFICATION.md](VERIFICATION.md) |
| `examples/deploy-hook.sh` against a local agent, and `npm run try-lab` through a pipe | both behave as documented | [docs/VERIFICATION.md](docs/VERIFICATION.md) |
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
| Secure credential storage | Working: Argon2id + XChaCha20-Poly1305 vault, KDF floor and ceiling, crash-tested atomic writes, throttle, auto-lock, no OS keychain |
| Responsive mobile-native design | Working at phone sizes on Windows; **not run on a phone** |

Untested parts, limitations and blockers are listed in [ronin.project.json](ronin.project.json), the
README's Limitations and [SECURITY.md](SECURITY.md).

## Open issues

Never run on a phone (high); pocket-agent never built or run on Linux (medium); CI never run, local
users can tie up the agent's 32 connection slots, no screen-reader run, a crash during a vault write
leaves an encrypted temporary file that nothing removes, and the atomic write under a power cut is
untested (low). The list with severities is in
[VERIFICATION.md](VERIFICATION.md#w5-still-open).

## Blockers

* Android: needs the Android SDK and NDK and `rustup target add` for the Android targets (all outside
  ronin-apps), then `npx tauri android init` and `npx tauri android build`.
* iOS: needs macOS and Xcode.

## Next

See [ROADMAP.md](ROADMAP.md): run on a phone, a Linux build of pocket-agent, an end-to-end test against
OpenSSH, fuzzing, both audits in CI.
