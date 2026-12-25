# Independent verification: Ronin Pocket (S12)

**Reviewer:** verify agent, wave 2 (defensive security, mobile QA and accessibility review). I did not
build this project. **Date:** 2026-12-25. **Reviewed commit:** `bfb89cf` (the builder's last commit).
**Verdict: verified with issues.**

The builder's claims hold: a fresh clone builds and passes 147 of 147 tests, the re-measured numbers
match the reported ones, and every screenshot is a real capture of the app. I found one medium security
gap that contradicted SECURITY.md and ARCHITECTURE.md. A modified agent could put bidirectional and
control characters into anything but log lines. The bidirectional characters reordered neighbouring
text, so version 1.4.2 showed as "2.4.1". I also found four low issues and two small text defects. All
of them are fixed in this folder and covered by new tests (151 of 151 pass now), and the release folder
was rebuilt. The open issues are the ones the project already admits: the app has never run on a phone,
the agent has never run on Linux, the CI workflow has never run, and no Rust dependency audit was done.

The builder's own record of their checks is [docs/VERIFICATION.md](docs/VERIFICATION.md). This file is
the reviewer's.

## Environment

| | |
| --- | --- |
| Machine | AMD Ryzen 9 7900X (24 logical CPUs), 63 GiB RAM, Windows 11 Pro 10.0.26300 x64 |
| Toolchain | rustc 1.100.1, cargo 1.100.1 (target `x86_64-pc-windows-msvc` only), Node 24.21.0, npm 11.6.2, git 2.46.2 |
| WebView2 Runtime | 159.0.4402.78 |
| Network | Everything ran on 127.0.0.1 in the project's ports 47260-47269. No real server, no phone, no Linux machine, no OS keychain, no `~/.ssh`. The vault and WebView2 folders of every app run were pointed into the repository's git-ignored folders. |

## 1. What I read

README.md, ronin.project.json, STATUS.md, ARCHITECTURE.md, SECURITY.md, docs/ (DECISIONS, PERFORMANCE,
ACCESSIBILITY, VERIFICATION, screenshots/README.md) and the git log (12 commits). I also read all the
Rust source: pocket-proto, pocket-core (vault, store, ssh, hostkey, keys, throttle, agent_client,
agentless, monitor), pocket-agent, pocket-testserver and src-tauri. The TypeScript interface, the e2e
driver and lab, and the scripts (test-all, release, measure, screenshots, third-party, try-lab) were
read too.

## 2. A newcomer's path, from a fresh clone

I cloned `bfb89cf` into `.scratch/review-clone` (git-ignored, with its own `node_modules` and `target`)
and ran the README's commands in it, with `tools/mem-guard.sh 3` before each heavy step:

| Step | Command | Real result |
| --- | --- | --- |
| Clone | `git clone <repo> .scratch/review-clone` | exit 0, 0 s |
| Install | `npm ci` | exit 0, 2 s |
| Build the app | `npm run build:app` | exit 0, 169 s (the builder reported 173 s) |
| Build agent and test server | `npm run build:tools` | exit 0, 50 s |
| Test | `npm test` | exit 0, 173 s, **GREEN: 147 passed, 0 failed**. Rust 108 (pocket_agent 27, agent_e2e 1, pocket_core 54, pocket_proto 15, pocket_testserver 3, ssh_e2e 1, ronin_pocket_lib 7), frontend unit 15, TypeScript clean, UI end-to-end 24 steps |
| Launch | `target/release/ronin-pocket.exe` | Started 7 times by `tests/review/vault-cases.mjs` (section 5.1), with `RONIN_POCKET_DATA_DIR` and `WEBVIEW2_USER_DATA_FOLDER` pointed into the repository. The window opened at 390x844 every time with no console errors. |

The claimed counts are reproduced exactly.

## 3. Measurements, re-run

`node scripts/measure.mjs --profile release` in the fresh clone (`bfb89cf`) exited 0 after 44 s. It
was one run on the same machine, compared with the builder's run (made at `73fac9d`, with the same
code paths):

| What | Reported | Re-measured |
| --- | --- | --- |
| Cold start to the lock screen | median 478 ms (636, 462, 478) | median 514 ms (624, 514, 457) |
| First screen drawn | 31 ms (DOMContentLoaded 26 ms) | 30 ms (DOMContentLoaded 24 ms) |
| Vault creation / unlock | 87 ms / median 83 ms | 83 ms / median 76 ms (79, 76, 76) |
| App memory, idle, 2 servers | 398.3 MiB working set over 7 processes, 214.7 MiB private | 406.4 MiB over 7 processes, 218.1 MiB private |
| Refresh through the agent / agentless | median 3 ms (p95 4) / 2 ms (p95 3) | median 2 ms (p95 4) / 2 ms (p95 2) |
| Log line to screen | median 660 ms, max 1210 ms | median 983 ms, max 1426 ms |
| pocket-agent memory | 14.9 MiB (6.4 private), 15.1 after load | 14.9 MiB (6.2 private), 15.1 after load |
| Snapshot throughput | 1500 req/s sequential, 2057 with 8 in parallel | 1796 req/s sequential, 2332 with 8 in parallel |
| Binary sizes | 11.4 MiB / 1.7 MiB | 11.4 MiB / 1.7 MiB (`bfb89cf`). After the review's fixes, the release `ronin-pocket.exe` is 12,024,320 bytes (11.5 MiB) and `pocket-agent.exe` 1,823,744 bytes |

All of these agree within the run-to-run variation. Log latency depends on a random pause against the
app's 1.5 s poll, so its spread is expected. These are one machine and one run each, not a benchmark.

## 4. Screenshots

I opened every listed PNG with an image viewer.

| File | Real | Note |
| --- | --- | --- |
| 01-server-list.png | yes | Matches its caption. TEST SERVER plate, NO LINK banner and deploy badge are visible. |
| 02-live-metrics.png | yes | The readings for pocket-demo are real readings of the build machine through the local test agent (C:, E:, K: disks, Windows 11 Pro), as the README says |
| 02b-services-and-projects.png | yes | Matches |
| 03-host-key-confirmation.png | yes | Fingerprint in groups of four, the ssh-keygen line, TRUST and CANCEL |
| 04-log-tail.png | yes | The lines end in "(test data)" |
| 05-deploy-notifications.png | yes | The messages say "(screenshot run)" |
| 06-vault-unlock.png | yes | Matches |
| 07-vault-settings.png | yes | Matches |
| 08-host-key-changed.png | yes | CONNECTION BLOCKED, and the groups that differ are marked |
| 09-server-list-day-412.png | yes | Day theme at 412x915 |
| 10-native-window.png | yes | The native window with its title bar |

Captures 01-09 show the WebView2 content taken over CDP at scale 2. The manifest calls them
`native-window`, but their captions and docs/screenshots/README.md say how they were made.

Fresh captures made in this review (native window, `tools/winshot.ps1`; each one opened and checked):

| File | Shows |
| --- | --- |
| `docs/screenshots/review-hostile-agent-text.png` | The fixed build: a fake agent's U+202E, ESC and BEL characters appear as `\u{202E}`, `\u{001B}` and `\u{0007}`. The version reads 1.4.2 and the `<img onerror>` text stays text. |
| `docs/screenshots/review-hostile-agent-before-fix.png` | The same fake agent against the `bfb89cf` build: version 1.4.2 shows as "2.4.1", the NEW badge reads "WEN", and the ESC characters are invisible |
| `docs/screenshots/review-vault-unreadable.png` | The fixed build on a crafted vault that asks for 4 GiB of Argon2id memory: VAULT UNREADABLE, the reason in plain numbers, the file left untouched |

The commands that made them are in [docs/screenshots/README.md](docs/screenshots/README.md).

## 5. Features and error paths exercised

### 5.1 Damaged and crafted vault files through the real app

`node tests/review/vault-cases.mjs` runs on 127.0.0.1:47267 and invokes the real `app_status` and
`vault_unlock` commands from the page. I ran it on the `bfb89cf` build and on the fixed build, and the
results were the same:

| Case | App shows | Unlock attempt | File |
| --- | --- | --- | --- |
| 200 random bytes | UNREADABLE: "this file is not a Ronin Pocket vault" | n/a | untouched |
| format version 2 | UNREADABLE: "written by a newer version ... (format 2); update the app" | n/a | untouched |
| header cut at 30 bytes | UNREADABLE: "the header is cut short" | n/a | untouched |
| KDF asking for 4 GiB | UNREADABLE: settings outside the allowed range | n/a | untouched |
| 8 extra bytes | UNREADABLE: "expected 100 bytes, found 108" | n/a | untouched |
| weak KDF (8 KiB, 1 pass) | LOCKED (the header check allows weak settings) | refused in 3-5 ms, `vault_damaged` | untouched |
| random ciphertext | LOCKED | `wrong_pin` after 71-87 ms (one Argon2id run), throttle file written, 4 attempts left | untouched |

On `bfb89cf` the 4 GiB reason was shown as a Rust struct
(`KdfParams { m_cost_kib: 4194304, ... }`). That is fixed: see section 6, item 5.

### 5.2 A modified agent (the threat model's "compromised server")

`node tests/review/hostile-agent.mjs` runs a fake pocket-agent on 127.0.0.1:47261 behind the real
scripted SSH test server (47262). The app trusts the host key, enrols the token over SSH and refreshes,
as it would with a real agent.

| Build | Raw control or bidirectional characters in the page | `<img>` elements | Log sources offered | Script result |
| --- | --- | --- | --- | --- |
| `bfb89cf` (before) | 10 on the server screen, 5 in the deploy feed | 0 | `app`, `../../etc/passwd` | FAIL, exit 1 |
| fixed | 0 (10 and 5 made visible as `\u{...}`) | 0 | `app` | PASS, exit 0 |

The interface never interpreted HTML, because everything goes through `textContent`. The traversal
name could not reach a file either, since the agent only serves the names in its config. The real
defect was display spoofing.

### 5.3 The agent, probed from outside

`node tests/review/agent-probe.mjs` starts a real `pocket-agent serve` on 127.0.0.1:47264 and records
what each probe gets back:

| Probe | Answer |
| --- | --- |
| config with `listen = "0.0.0.0:47264"` | exit 2: "pocket-agent listens on a loopback address only" |
| no token / 64 zeros / `bearer` in lower case | 401 / 401 / 401 |
| right token, `/v1/info` | 200 |
| `/v1/logs/..%2F..%2Fagent.toml`, `/v1/logs/%2e%2e`, `/v1/logs/C:%5Cwindows%5Cwin.ini` | 400, 400, 400 |
| 9 KiB header / 20 KB body / chunked body | 413 / 413 / 400 |
| a request that never finishes | 400 after 5004 ms |
| 33rd connection while 32 sit idle | reset at once (1 ms); after they close, 200 again |

### 5.4 Other checks

| Command | Real result |
| --- | --- |
| `npm run try-lab` (run for 20 s, then stopped by PID) | Printed the test server's fingerprint, the `notify deploy` line and the log path. While it ran, it listened only on 127.0.0.1:47261 and 127.0.0.1:47262, and both ports were free afterwards. |
| `npm audit` | found 0 vulnerabilities |
| `cargo audit` | **not run**: cargo-audit is not installed, and installing tools was out of bounds |
| `cargo fmt --all --check` | clean on the final code (my new test needed `cargo fmt` first) |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `sha256sum -c SHA256SUMS.txt` in builds/ronin-pocket before the rebuild | 9 of 9 OK (`bfb89cf`) |

## 6. Findings and fixes

| # | Finding | Severity | Fix (commit) | Test |
| --- | --- | --- | --- | --- |
| 1 | Snapshot fields and deploy events from the agent were not made visible or clipped. Only log lines and error bodies were. A modified agent could reorder neighbouring text with U+202E (section 5.2), and serde errors quoting the agent's text were also unchecked. This contradicted SECURITY.md section 4 and ARCHITECTURE.md. | medium | `read_snapshot`, `read_deploys` and `read_log_sources` now clean every field. Log names that are not plain names are dropped. (`1e862c0`) | `agent_client::hostile_agent_text_is_made_visible_and_clipped`; `tests/review/hostile-agent.mjs` |
| 2 | CHANGE PIN re-opened the vault with the old PIN without consulting the unlock throttle, so wrong PINs there were not counted. | low | It now shares the lock screen's throttle. (`d1021de`) | `app::change_pin_counts_wrong_old_pins` |
| 3 | `parse_stat`, `parse_meminfo` and `parse_df` used unchecked u64 arithmetic: numbers near 2^64 panicked the debug build and wrapped in release. `df` mount and device names were not made visible. Both tests failed before the fix. | low | Saturating arithmetic, and `make_visible` on the `df` names. (`c67015e`) | `agentless::huge_numbers_saturate_instead_of_overflowing`, `hostile_mount_names_are_made_visible` |
| 4 | Agent tokens were plain `String`s with a derived `Debug`, so "Rust secrets are zeroized" was not true for them. | low | `Zeroizing<String>` with a redacted `Debug`. The vault format is unchanged. (`15bc0e5`) | `store::changing_the_agent_port_drops_the_token` |
| 5 | The UNREADABLE screen printed a Rust struct for refused KDF settings. | low (wording) | Plain numbers. (`845d7e1`) | `vault::hostile_kdf_settings_are_refused_before_any_work` |
| 6 | THIRD_PARTY_NOTICES.md listed the bundled B612 font packages as "dev tool" and said "1 are bundled". | low (notices) | Generator fixed and file regenerated; only those lines changed. (`12514fa`) | `node scripts/third-party.mjs` |

Supporting commits: `7e08409` (SECURITY.md), `805641a` (`tests/review/` and the review captures),
`5da2e03` (CHANGELOG, DECISIONS R1-R6, SECURITY notes), `d715c2b` (test record).

**Reviewed with no change needed:**

* **Command execution.** The app runs a fixed set of commands. Hosts, users, paths and unit names are
  checked against strict patterns, and every path is single-quoted.
* **Host keys.** The full key is compared. A mismatch blocks, and there is no override.
* **Webview.** It can call 25 named commands and has no Tauri plugins. The CSP allows the app's own
  files only, and there is no `innerHTML` in the code.
* **The agent.** It listens on loopback only, compares the token in constant time, and reads logs by
  name only.
* **Secrets in logs.** The app logs nothing, and debug output of keys and (now) tokens is redacted.
* **Rust code.** There is no `unsafe`. The only `unwrap`/`expect` outside tests are mutex locks and
  literals.
* **Licences.** No GPL or AGPL anywhere. Four MPL-2.0 crates are compiled into the app (cssparser,
  dtoa-short, option-ext and selectors: file-level copyleft, unmodified, listed with a note), and a
  fifth, cssparser-macros, runs only at build time. The OFL fonts ship with their licence.
* **Open-source files.** The full list in CONVENTIONS section 7 is present.

## 7. Release folder

| Command | Real result |
| --- | --- |
| `node scripts/release.mjs --out ../../builds/ronin-pocket` on a clean tree at `d715c2b` | exit 0, 70 s. BUILD.txt names `d715c2bb963189c8d6b635b7c4f4585a4f2f0afb`. |
| `sha256sum -c SHA256SUMS.txt` | 9 of 9 OK, before and after the smoke test |
| Smoke test of `builds/ronin-pocket/ronin-pocket.exe` (scratch script, using the e2e driver on 127.0.0.1:47267) | PASS. Lock screen in 708 ms at 390x844; vault created; ed25519 key made; LOCK NOW, then unlock; RPVAULT magic present; 0 console errors; the process ends when the window closes. `pocket-agent.exe version` prints "pocket-agent 0.1.0 (API 1)". Details are in `builds/ronin-pocket/SMOKE-TEST.txt`. |

The folder holds LICENSE, THIRD_PARTY_NOTICES.md, SHA256SUMS.txt and BUILD.txt, plus README.md,
`licenses/OFL-B612.txt`, `examples/` and SMOKE-TEST.txt (not in the sums). The release was built from
`d715c2b`. The commit that adds this file changes only VERIFICATION.md, STATUS.md and
ronin.project.json. None of those are copied into the release, so the release content is the same as a
build of the final commit.

## 8. Tests after the fixes

`node scripts/test-all.mjs` on a clean tree at `5da2e03`: **151 passed, 0 failed**. That is Rust 112
(pocket_agent 27, agent_e2e 1, pocket_core 57, pocket_proto 15, pocket_testserver 3, ssh_e2e 1,
ronin_pocket_lib 8), frontend unit 15, a clean TypeScript check, and UI end-to-end 24 steps on the
release build. The output is in [tests/last-run.txt](tests/last-run.txt).

An earlier run at `805641a` also passed 151 of 151. It is not the recorded run, because I edited
documentation while it ran and the script marked the tree as changed.

## 9. Open issues

| Severity | Issue |
| --- | --- |
| high | The app has never been built for or run on a phone. Android back button, safe areas, the soft keyboard, Argon2id time on a phone CPU and Android WebView differences are all unknown. The project says so plainly. The README says the Android SDK and NDK are on the machine; I did not check, because `ANDROID_HOME` points outside ronin-apps. Only the Windows Rust target is installed. |
| medium | pocket-agent, the server half of the product, has never been built or run on Linux. Agentless mode, `systemctl` and `tail -F` were tested only against the test server's scripted answers, never against OpenSSH or a real shell. |
| low | No Rust dependency audit (`cargo audit`) has been run. `npm audit` reports 0. |
| low | The CI workflow (`.github/workflows/ci.yml`) has never run. |
| low | Local users on a server can keep the agent's 32 connection slots busy (each is cut after 5 s) and so keep the app from reaching it. They cannot read anything without the token. This is now documented in SECURITY.md. |
| low | The agent's accept loop retries at once on an accept error. If the process runs out of file handles, it could spin. Found by reading the code; not observed. |
| low | A crafted vault inside the KDF ceiling (1 GiB, 16 passes, 8 lanes) is accepted, so one unlock try could use up to 1 GiB, which is a problem on a phone. Only someone who can write the app's data folder can do this. |
| low | No screen-reader run (NVDA or TalkBack). Accessibility rests on axe-core, labels, touch-target, overflow and keyboard checks, which pass. |
| low | `vault::interrupted_write_keeps_the_old_vault` only places a stray temporary file. Atomicity rests on write-temp, sync and rename, which I checked by reading the code, not by fault injection. |
| low | The agent compares the `Bearer` scheme case-sensitively (lower-case `bearer` gets 401). This is harmless, since the app always sends `Bearer`. |

## 10. Scratch and processes

At the end I deleted `.scratch/` (7.0 GB: the fresh clone with its `target`, logs and one-off scripts,
plus the scratch folders the Rust tests write) and `tests/.tmp/` (27 MB of test-lab and review
folders). Both are git-ignored, and the tests recreate them. Every process I started (the app, pocket-agent, the test server
and the Node scripts) was stopped by its own PID, and no port in 47260-47269 was left listening.
