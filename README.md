# Ronin Pocket

A phone-sized companion for developers who run their own servers: SSH with pinned host keys,
server health, services, logs, project status and deploy notifications on one annunciator panel,
with every secret in an encrypted vault on the device.

**Status: alpha, desktop only.** The app is built and tested on Windows in phone-sized windows
(390x844 and 412x915). It has **not been built for or run on a phone yet**: Android is the next step
(see [Platforms](#platforms)). There is no published release.

<table>
<tr>
<td><img src="docs/screenshots/01-server-list.png" width="260" alt="Server list: one annunciator tile per server with LINK, CPU, MEM, DISK, SVC and DEPLOY lamps; master caution and warning lit"></td>
<td><img src="docs/screenshots/02-live-metrics.png" width="260" alt="Server detail: pinned host key, CPU, memory, load and uptime readouts, a two-minute chart and disk gauges"></td>
<td><img src="docs/screenshots/03-host-key-confirmation.png" width="260" alt="First connection stopped at the host key, with the SHA-256 fingerprint in groups of four and a trust button"></td>
</tr>
<tr>
<td><img src="docs/screenshots/05-deploy-notifications.png" width="260" alt="Deploy feed with failed, started and succeeded events"></td>
<td><img src="docs/screenshots/04-log-tail.png" width="260" alt="Live log tail with warnings in amber and errors in red"></td>
<td><img src="docs/screenshots/06-vault-unlock.png" width="260" alt="Lock screen with a PIN keypad"></td>
</tr>
</table>

The servers in these pictures are the project's scripted **test server** and a **local test agent**
on 127.0.0.1, not production machines; the deploy events were recorded by the screenshot script.
[docs/screenshots/README.md](docs/screenshots/README.md) says what each picture shows and how it was made.

## Why

Checking whether a server is healthy, whether a deploy landed and what the logs say usually means a
laptop and a terminal. Phone SSH apps give you a shell but not the state of the system; monitoring
tools give you charts but usually need an open port, a hosted hub or an account, and they do not show
deploys. (The research behind this is in the studio's `research/ronin-pocket.md`.)

Ronin Pocket answers "is it up, did the deploy land, what do the logs say" from a phone without opening
anything on the server to the internet:

* **One pinned channel, nothing exposed.** Health, services, deploys and logs come from a small agent,
  `pocket-agent`, that listens on the server's loopback address only. The app reaches it through an
  SSH `direct-tcpip` channel of the connection it already authenticated. No public port, no hub, no
  account.
* **Host keys that cannot be clicked away.** The first connection stops at the host key and shows its
  SHA-256 fingerprint. After you trust it, a different key blocks the connection; there is no
  "connect anyway". Forgetting a pin is a separate, guarded action.
* **Keys made by the app, no passwords.** ed25519 keys are generated in the app and kept only in its
  vault. Password and keyboard-interactive login are never attempted.
* **Deploys as a feed.** `pocket-agent notify deploy ...` is one line in a deploy script or CI job.
* **Readable at a glance.** Dark when everything is normal; amber and red only for a real condition;
  master caution and master warning light up when any server needs a look.
* **Works without the agent too.** With only SSH, the app reads health from `/proc` and `df`, checks
  systemd units and follows log files with `tail -F`.

It is for developers and small teams who run their own Linux servers. It is not a terminal, an SFTP
client or a monitoring platform, and it does not do mobile push notifications.

## What works today

Each item is exercised by the tests listed in [tests/last-run.txt](tests/last-run.txt):

* **Authorized SSH connections**: russh client, ed25519 keys made in the app, first-contact host-key
  confirmation, pinning, a blocked connection on a changed key, guarded forget and re-verification
  (SSH end-to-end test against the scripted test server; UI end-to-end test).
* **Server health**: CPU, memory, load, uptime, disks and a chart of recent readings, from the agent or
  over plain SSH.
* **Service monitoring**: tcp, http, process and systemd checks in the agent; systemd units over SSH.
* **Deployment notifications**: `pocket-agent notify deploy`, a journal on the server that survives
  restarts, events queued while the agent is down; in the app a feed with unread marks, a tab badge,
  a toast and a DEPLOY lamp per server.
* **Project status**: each project's version, environment and state from its deploys and services.
* **Application logs**: backlog and live lines through the agent (cursor based) or `tail -F` over SSH;
  level and text filters; control and bidirectional characters made visible, never interpreted.
* **Secure credential storage**: one vault file, Argon2id (64 MiB, 3 passes) and XChaCha20-Poly1305,
  atomic writes, an unlock throttle, auto-lock, no OS keychain.
* **Phone-sized interface**: bottom navigation, touch targets of 44 px or more, pull to refresh,
  offline and lost-link banner, night and day themes, screen-reader labels; checked with axe-core and
  keyboard navigation at 390x844 and 412x915.

## How it works

```
 phone (Ronin Pocket)                               your server
 +-----------------------------+   SSH (pinned)    +---------------------------------+
 | WebView UI (TypeScript)     |                   | sshd                            |
 |   | Tauri commands          |  exec: health,    |  |-- sh: /proc, df, systemctl,  |
 | Rust core (pocket-core)     |=================> |  |   tail -F   (no agent)       |
 |   russh, vault, pins,       |  direct-tcpip ->  |  '-- 127.0.0.1:47261            |
 |   parsers, agent client     |  127.0.0.1:47261  |        pocket-agent (token)     |
 +-----------------------------+                   +---------------------------------+
```

[ARCHITECTURE.md](ARCHITECTURE.md) has the details: crates, data flow, the vault format, the agent API
and the decisions behind them ([docs/DECISIONS.md](docs/DECISIONS.md)).

## Requirements

To run the app (Windows build):

* Windows 10 or 11, x64, with the Microsoft Edge WebView2 Runtime (included in Windows 11).

To build and test it:

* Rust stable with the MSVC toolchain (built here with rustc 1.100.1) and the Visual Studio C++ build
  tools that Rust on Windows needs.
* Node.js 24 (tested with 24.21.0; the unit tests use Node's built-in TypeScript type stripping).
* No browser download: the UI tests attach to the app's own WebView2.

The agent (`pocket-agent`) is written for Linux servers and builds with the same Rust toolchain. Only its
Windows build has been run so far (see [Platforms](#platforms)).

## Install and launch

There is no published release yet. From a clone of this repository:

```sh
npm ci
npm run build:app       # the app: target/release/ronin-pocket.exe
npm run build:tools     # pocket-agent and the test server: target/release/
target/release/ronin-pocket.exe
```

`npm run tauri dev` starts a development build instead (Vite on 127.0.0.1:47260 with hot reload).
`npm run release` builds from committed source and writes `ronin-pocket-<version>-windows-x64.zip` (the
two programs, LICENSE, THIRD_PARTY_NOTICES.md, the font licence, README.md and the examples) with
BUILD.txt and SHA256SUMS.txt into `release/` (or `--out DIR`). `node scripts/smoke-release.mjs DIR`
then unpacks the zip into `.scratch/`, starts the packaged app once (new vault, key, lock and unlock)
and adds SMOKE-TEST.txt. Unpack the zip anywhere and start `ronin-pocket.exe`; nothing is installed.

### Try it without a server

```sh
npm run try-lab
```

starts the **test lab** on 127.0.0.1: the scripted test server (port 47262, user `demo`) and a
pocket-agent that reads this computer (port 47261, reached through the test server). It prints the
test server's host-key fingerprint. Then in the app:

1. Choose a PIN (6 digits or more) or a passphrase.
2. VAULT: type a label under NEW KEY LABEL and press MAKE A KEY; press the copy button next to
   PUBLIC KEY and paste the key into the try-lab window (or show it with PUBLIC KEY and copy the text).
3. SERVERS, `+`: host `127.0.0.1`, port `47262`, user `demo`, agent port `47261`. SAVE, then CONNECT.
4. Compare the fingerprint with the one try-lab printed, press KEYS MATCH - TRUST AND CONNECT,
   then ENROL AGENT.
5. Record a deploy with the `notify deploy` command try-lab printed, and pull the server list down.

Ctrl+C stops the lab.

### Set up a real server

On the server (Linux): build `pocket-agent`, put it on PATH, run `pocket-agent init`, describe your
services, logs and projects in `/etc/ronin-pocket/agent.toml`, start it (a systemd unit is in
[examples/](examples/README.md)), and add the app's public key to the login user's
`~/.ssh/authorized_keys`. In the app, add the server with agent port 47261, verify the host key
against `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` on the server, trust it, and press
ENROL AGENT. Those steps follow from how the agent works but have **not** been run on a Linux server
from this repository yet.

Without the agent, leave the agent port empty and list log files (`name=/path`, one per line) and
systemd units in the server's EDIT form; the app then reads everything over SSH.

### Record deploys

```sh
pocket-agent notify deploy --project shop-api --version 1.4.3 --status started --commit "$GIT_SHA"
pocket-agent notify deploy --project shop-api --version 1.4.3 --status succeeded
```

Statuses: `started`, `succeeded`, `failed`, `rolled_back`. [examples/deploy-hook.sh](examples/deploy-hook.sh)
wraps this for deploy scripts. The app checks for new events at every refresh (30 s by default) while
it is open.

## Configuration

In the app (VAULT tab): auto-lock after 1 to 60 minutes without input (default 5), refresh every
10 s to 10 min (default 30 s), theme auto, night (default) or day.

Environment variables:

| Variable | Used by | Meaning |
| --- | --- | --- |
| `RONIN_POCKET_DATA_DIR` | app | Folder for `pocket.vault` and `unlock-throttle.json`. Default: the app data folder (`%APPDATA%\dev.roninlabs.pocket` on Windows). |
| `RONIN_POCKET_WINDOW` | app, desktop | Window size as `WIDTHxHEIGHT` CSS pixels, for example `390x844`. Default 412x915. |
| `RONIN_POCKET_AUTO_LOCK_SECONDS` | app, tests | Shortens the auto-lock to this many seconds (minimum 1); it can never lengthen it. |
| `POCKET_AGENT_CONFIG` | agent | Config file when `--config` is not given. Default `/etc/ronin-pocket/agent.toml` (`pocket-agent.toml` on Windows). |

The agent's config file is described in [examples/pocket-agent.example.toml](examples/pocket-agent.example.toml).

## Platforms

| Platform | State |
| --- | --- |
| Windows 11 x64 (app) | Built and tested: every test suite, phone-sized windows, screenshots. |
| Android (app) | **Not built.** It needs the Android SDK, the NDK and the Rust Android targets, which were not installed for this build (the first build agent reported an SDK and NDK on the machine; the Rust Android targets are certainly missing). The code is ready for it (`tauri::mobile_entry_point`, one window, no desktop-only plugins); `npx tauri android init` and `npx tauri android build` are the next step. |
| iOS (app) | Not built (needs macOS and Xcode). |
| Linux and macOS desktop (app) | Not built or tested. |
| Linux (pocket-agent) | Written for it (`/proc` through sysinfo, `systemctl`), **not built or tested** from this repository yet. |
| Windows (pocket-agent) | Built and tested; the test lab runs it. Load average is not reported on Windows. |

## Security

The short version: a pinned SSH channel is the only way in; the agent listens on loopback and needs a
256-bit token; the vault is sealed with a key derived from your PIN or passphrase; text from servers is
treated as hostile. [SECURITY.md](SECURITY.md) has the threat model, each boundary and the test that
checks it, what is **not** protected (for example, a stolen vault file can be attacked offline; a
6-digit PIN is the weak point there, so use a passphrase), and how to report a problem.

## Tests

```sh
npm run build:app && npm run build:tools
npm test                 # node scripts/test-all.mjs: Rust, frontend unit, types, UI end-to-end
```

| Suite | Command | What it covers |
| --- | --- | --- |
| Rust unit and end-to-end | `cargo test --workspace` | vault (tampering, truncation, wrong types, newer versions, atomic writes), host-key pinning, parsers, HTTP subset, agent config, logs, deploy journal; SSH end-to-end against the test server; agent end-to-end through an SSH tunnel |
| Frontend unit | `npm run test:unit` | formatting, annunciator logic, pull-to-refresh |
| Types | `npm run typecheck` | the TypeScript of the interface |
| UI end-to-end | `npm run test:e2e -- --profile release` | the built app at 390x844 and 412x915 against the test lab: vault, keys, host-key confirmation and change, health, services, deploys, logs with hostile text, lock and auto-lock, touch targets, overflow, axe-core, keyboard |

The last full run is in [tests/last-run.txt](tests/last-run.txt). Every test talks only to servers it
starts on 127.0.0.1 with throwaway keys in a git-ignored folder; none connects to a real host. Test
files go to `.scratch/test-tmp` (Rust) and `tests/.tmp` (UI), never to the system temp folder, and are
removed after each test, also when it fails (`RONIN_POCKET_KEEP_TEST_DIRS=1` keeps them). `npm test`
also points TMP, TEMP and TMPDIR of every suite into `.scratch/` and fails if anything is left behind.
Measured resource use (startup, memory, refresh and log latency, agent throughput) is in
[docs/PERFORMANCE.md](docs/PERFORMANCE.md), and the accessibility checks in
[docs/ACCESSIBILITY.md](docs/ACCESSIBILITY.md). What was checked beyond the test suites (the README's
commands from a fresh clone, the deploy hook, `try-lab`, the release folder) is in
[docs/VERIFICATION.md](docs/VERIFICATION.md).

## Limitations

* Never run on a phone; no Android or iOS build yet.
* No push notifications: deploys and problems show up only while the app is open (push would need a
  hosted relay, which this project avoids).
* No terminal, file transfer or port forwarding for your own use: the SSH connection carries the
  app's own commands only.
* Host certificates are refused (plain host keys only). Existing private keys cannot be imported; the
  app makes its own ed25519 keys.
* ENROL AGENT expects `pocket-agent` on the login user's PATH and its config at the default path.
* The agentless mode needs a Linux server with `/proc`, `df`, `tail` and `systemctl`; it has been
  tested against the scripted test server only.
* The agent's http checks speak plain HTTP (meant for local health endpoints), not HTTPS.
* The Windows build is not code-signed and has no installer.
* A crash while the vault is being written can leave its temporary file (encrypted like the vault)
  beside it; nothing removes it yet.

The plan for these is in [ROADMAP.md](ROADMAP.md).

## Contributing

Bug reports, ideas and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md) and the
[Code of Conduct](CODE_OF_CONDUCT.md). Security problems: please follow [SECURITY.md](SECURITY.md)
instead of opening a public issue.

## Licence

Apache-2.0 (see [LICENSE](LICENSE)). The interface uses the B612 and B612 Mono fonts (SIL Open Font
License 1.1); every dependency and its licence is listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
