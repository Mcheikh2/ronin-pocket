# Changelog

All notable changes to this project are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.1] - 2026-12-26

The independent review's fixes and the wave-3 improvement pass. Not published; built and tested on
Windows only. The app has still not run on a phone.

### Security

- Vault files asking for more than 256 MiB, 8 passes or 4 lanes of Argon2id are refused before any
  work (the ceiling was 1 GiB, 16 passes, 8 lanes): a crafted vault inside the old ceiling made one
  unlock try take 9.5 s and a peak of 1,051 MiB in the app.
- Every text pocket-agent sends (snapshot fields, deploy events, log names, decoding errors) is now
  made visible and clipped, not only log lines: a modified agent could reorder neighbouring text with
  U+202E (version 1.4.2 displayed as "2.4.1"). Log names that are not plain names are dropped.
- A wrong old PIN in CHANGE PIN counts against the unlock throttle.
- Agent tokens are zeroized when dropped and hidden from debug output.
- The agentless parsers saturate on numbers near 2^64 instead of overflowing, and make `df` mount
  and device names visible.

### Fixed

- The VAULT UNREADABLE screen gives refused key-derivation settings as plain numbers, not a Rust
  struct.
- THIRD_PARTY_NOTICES.md lists the B612 font packages as bundled into the app.
- pocket-agent waits 50 ms, doubling to 1 s, after an accept error that is not about one connection
  (such as running out of file handles), instead of retrying at once: a test that makes every accept
  fail counted 26,955 tries in 300 ms before the fix and 3 after.
- pocket-agent matches the `Bearer` scheme name in any case and allows more than one space before
  the token (RFC 9110, RFC 6750).
- The tests no longer leave folders in the system temp folder: a full Rust test run left 25 there
  (the runs of 2026-12-25 left 301 in the user's temp folder in all). Test folders are now made under
  `.scratch/test-tmp` and `tests/.tmp` and removed after each test, also when it fails; the UI test
  removes its WebView2 profile (8 MB) too.

### Added

- `tests/review/`: the independent review's checks (a hostile fake agent, damaged vault files,
  outside probes of the agent) and three review captures in `docs/screenshots/`. Wave 3 added two
  crafted vaults (the old and the new KDF ceiling) and the app's peak memory to `vault-cases.mjs`.
- A crash test of the atomic write: a writer process is killed at 16 moments while it replaces a file,
  and the file is read while it writes; it must always hold one whole version.
- `scripts/smoke-release.mjs`: unpacks the release zip and starts the packaged app once.
- `npm test` fails if a suite leaves temporary files behind, and runs every suite with TMP, TEMP and
  TMPDIR inside the repository.

### Changed

- The release is `ronin-pocket-<version>-windows-x64.zip` with BUILD.txt and SHA256SUMS.txt beside it,
  instead of loose files without a version in their names.

## [0.1.0] - 2026-12-25

First version. Not published; built and tested on Windows only. The app has not run on a phone yet.

### Added

- Tauri 2 app with a phone-sized interface in the style of a cockpit annunciator panel: server list
  with LINK, CPU, MEM, DISK, SVC and DEPLOY lamps, master caution and master warning, server detail
  with readouts, a chart and disk gauges, services and projects, deploy feed, live logs, vault screen;
  night and day themes; pull to refresh; offline and lost-link banner.
- SSH through russh with ed25519 keys made in the app, host-key confirmation on first contact,
  pinning, a blocked connection on a changed key, guarded forget and re-verification.
- Encrypted vault (Argon2id 64 MiB / 3 passes, XChaCha20-Poly1305, authenticated header, atomic
  writes) with PIN or passphrase, unlock throttle and auto-lock.
- Agentless monitoring over SSH: health from `/proc` and `df`, systemd units, `tail -F` logs.
- `pocket-agent`: loopback-only status API with token, machine readings and history, tcp, http,
  process and systemd checks, named logs with cursors, deploy journal with spool,
  `init`, `serve`, `notify deploy`, `token` and `check` commands.
- `pocket-testserver`: a scripted SSH server for tests and `npm run try-lab`.
- Tests: Rust unit tests, SSH and agent end-to-end tests on loopback, frontend unit tests, and a UI
  end-to-end test of the built app at 390x844 and 412x915 with axe-core.
- Scripts for screenshots, measurements, third-party notices and release folders; examples for the
  agent config, a deploy hook and a systemd unit.
