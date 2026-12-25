# Changelog

All notable changes to this project are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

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
