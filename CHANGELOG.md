# Changelog

All notable changes to this project are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Security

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

### Added

- `tests/review/`: the independent review's checks (a hostile fake agent, damaged vault files,
  outside probes of the agent) and three review captures in `docs/screenshots/`.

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
