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

## Wave 3 improvements

**By:** the wave-3 improvement agent (roles: Rust engineer, mobile application engineer, release
engineer). **Dates:** 2026-12-25 and 2026-12-26. **Started from:** `dda0b79` (the review's last commit).
**Version:** 0.1.0 to **0.1.1** (studio decision D-026). Sections 1 to 10 above are the review's record
and are left as they were; this section is the record of the pass. Decisions are W1 to W9 in
[docs/DECISIONS.md](docs/DECISIONS.md). Every command ran on the build machine (Windows 11, Ryzen 9
7900X) with TMP, TEMP and TMPDIR pointed at a git-ignored folder inside this repository, and every
windowed run went through the studio's `tools/gpu-slot.sh`.

### W.1 Changes and why

| Commit | Change | Why | Test (fails before, passes after) |
| --- | --- | --- | --- |
| `ec6b13f` | Test folders live under `.scratch/test-tmp` (Rust, `pocket_proto::testdir::TestDir`, removed on drop, also while a failing test unwinds) and `tests/.tmp` (UI lab, which now also removes its WebView2 profile). `scripts/test-all.mjs` runs every suite with TMP, TEMP and TMPDIR in `.scratch/tmp-test-all` and fails if a suite leaves a test folder. | The Rust tests used `std::env::temp_dir()` and never removed what they made: 301 folders of this project were in the user's temp folder (task 1, D-031). | `testdir::a_test_folder_is_in_the_repository_and_removed_even_when_the_test_panics`; `vault::test_folders_are_in_the_repository_and_removed_even_when_a_test_fails` (failed before: the folder was made in TMP); `testdir::no_test_or_script_uses_the_system_temp_folder` (failed before, naming 6 files). |
| `34bc5e9` | pocket-agent waits 50 ms, doubling to 1 s, after an accept error that is not about one connection, and logs one line per run of failures. | Review open issue (low): the accept loop retried at once and could spin, for example when out of file handles. | `server::tests::a_failing_accept_is_retried_after_a_pause_not_in_a_tight_loop` (a listener whose accept always fails: 26,955 calls in 300 ms before, 3 after), `pauses_grow_to_a_second_and_connection_errors_retry_at_once`. |
| `96759ed` | The `Bearer` scheme name is matched in any case, with one or more spaces before the token; the token is still compared exactly and in constant time. | Review open issue (low); RFC 9110 and RFC 6750. | `token::authorization_header_rules` (failed before on `bearer`); it also refuses `Bearer<token>`, `Bearerx <token>` and a trailing space. |
| `9d40fe5`, `be4d9dd` | KDF ceiling 256 MiB, 8 passes, 4 lanes (was 1 GiB, 16, 8). | Review open issue (low): a crafted vault inside the old ceiling cost 9.5 s and 1 GiB per unlock try (measured below). The app only writes 64 MiB, 3 passes, 1 lane, so no vault it made is affected. | `vault::settings_that_would_cost_a_phone_too_much_are_refused_before_any_work` (failed before: "1048576 KiB, 16 passes, 8 lanes was accepted"). |
| `be4d9dd` | Version 0.1.1 in Cargo.toml, package.json, package-lock.json and tauri.conf.json. `scripts/release.mjs` writes `ronin-pocket-<version>-windows-x64.zip` with BUILD.txt and SHA256SUMS.txt; new `scripts/smoke-release.mjs`. | Task 2 (D-026). The 0.1.0 folder held loose files with no version in their names. | The smoke test below. |
| `12463d5`, `b000906`, `d163a71` | Fault injection for the atomic write: `fsutil::a_writer_killed_at_any_moment_leaves_the_old_or_the_new_file`. | Review open issue (low): the atomic write had no fault injection. | No code was wrong, so nothing could fail before. Instead a mutation check (below) shows the test catches a writer that is not atomic. `12463d5` failed clippy in the new test (an unbounded `for` loop); `b000906` fixed it. |
| `8201f44` | UI end-to-end steps for the COPY button (with a stubbed clipboard, so the user's clipboard is never written) and the AUTO theme (system setting emulated in the page). | Both were listed as untested in the manifest. | 26 of 26 UI steps pass (24 before). |
| `ef8199f` | Docs: CHANGELOG `[0.1.1]`, SECURITY, ARCHITECTURE, README, CONTRIBUTING, ROADMAP, decisions W6 to W9, `docs/cargo-audit.txt`, one capture. | | |

### W.2 Commands and their real results

| Command | Result |
| --- | --- |
| `cargo test --workspace` at `dda0b79`, TMP in `.scratch/measure-before/tmp` | exit 0, 112 passed, 27 s. **25 folders (786 KB) left in TMP**: 17 `ronin-pocket-vault-test-*`, 7 `pocket-agent-deploys-*`, 1 `pocket-agent-logs-*`. Also left in `.scratch/`: `agent-e2e` (13 KB) and `app-tests` with 5 folders (16 KB). |
| The same at `ec6b13f`, TMP in `.scratch/measure-after/tmp` | exit 0, 116 passed, 24 s. **0 folders left in TMP, 0 in `.scratch/test-tmp`.** |
| `node tests/e2e/ui-e2e.mjs --profile release` at `dda0b79` (old lab) | 24 passed, 44.3 s. 0 entries in TMP; `tests/.tmp` kept `ui-e2e` (15 KB), `ui-e2e-result.json` (4 KB) and `webview2-profile` (8,001 KB). |
| The same with the new lab (`ec6b13f`) | 24 passed, 43.4 s. 0 entries in TMP; only `ui-e2e-result.json` was left, which `test-all.mjs` reads and deletes. |
| `cargo fmt --all --check`; `cargo clippy --workspace --all-targets -- -D warnings` | clean at `d163a71`, the last commit that changed Rust code (re-run after every code change; the two findings in my own new tests were fixed). |
| `cargo test -p pocket-proto a_writer_killed -- --nocapture`, 3 runs at `d163a71` | 3 of 3 pass, about 4 s each; each run: "16 of 16 kills landed while the temporary file was being written", 37 to 41 reads in between, every read and every file after a kill whole. |
| Mutation check (working copy only, restored with the committed file): `write_atomic` replaced by `File::create`, `write_all` and `sync_all` on the file itself | The first version of the test (kills only) passed 16 of 16 rounds: on Windows a kill cannot split one `WriteFile` call and most of each cycle is the flush. With the reads (`d163a71`): 3 of 3 runs **fail**, "a reader found the file cut or mixed (0 bytes)" in rounds 0, 3 and 0. |
| A defect in my own first version of the crash test, found during the mutation check | When a round failed, the writer process kept running (one process, PID 13928, writing into `.scratch/test-tmp`) and held the shell's output pipe, so the shell waited. I stopped the background shell and that process by its PID. `d163a71` kills the writer when its handle is dropped, also while a failing round unwinds, and the writer gives up by itself after a minute; the 3 mutant runs after the fix left 0 writer processes. |
| `node tests/review/vault-cases.mjs .scratch/old-0.1.0/ronin-pocket.exe` (the 0.1.0 app of `builds/ronin-pocket`, SHA-256 `a9a95621d0acf08c...`) | exit 0, 8 cases refused, files untouched. `old-ceiling-kdf` (1 GiB, 16 passes, 8 lanes): header accepted, the unlock try ends in `wrong_pin` after **9,506 ms**, peak working set **1,050.8 MiB**, peak private 1,032.2 MiB. |
| `node tests/review/vault-cases.mjs <unpacked zip>/ronin-pocket.exe` (the final shipped 0.1.1 app, built from `e114358`) | exit 0, **9 cases refused, files untouched**, 0 page errors. `old-ceiling-kdf`: VAULT UNREADABLE before any key derivation, peak 27.1 MiB (6.5 MiB private). `new-ceiling-kdf` (256 MiB, 8 passes, 4 lanes: the most a file may ask for now): `wrong_pin` after **1,110 ms**, peak **282.8 MiB** (262.7 MiB private). Two earlier builds of the same Rust source gave 1,233 ms and 1,122 ms with the same peak. The other 7 cases are as in 0.1.0 (random ciphertext: `wrong_pin` after 90 ms, 90.8 MiB). |
| `node tests/review/vault-cases.mjs "" old-ceiling-kdf docs/screenshots/wave3-vault-old-ceiling-refused.png` | exit 0, 9 of 9 refused; the capture was opened and checked (VAULT UNREADABLE with the numbers, not blank). |
| `node tests/review/agent-probe.mjs <agent>`, 0.1.0 agent and the shipped 0.1.1 agent | Lower-case `bearer`: **401 before, 200 after**. Every other answer is unchanged: no or wrong token 401; traversal, encoded dots, absolute path and chunked body 400; 9 KiB header and 20 KB body 413; a client that never finishes 400 after about 5 s; the 33rd connection reset; 200 again once slots are free. |
| `cargo install cargo-audit --version 0.23.0 --locked --root .scratch/tools --target-dir .scratch/tools-target` | exit 0, 328 s. Licence Apache-2.0 OR MIT (`cargo info`). Both folders deleted afterwards (W7). |
| `.scratch/tools/bin/cargo-audit.exe audit --db .scratch/advisory-db --file Cargo.lock` | exit 0, 102 s. RustSec database at `bc59f0e` (2026-12-24), 1,691 advisories, 464 crates: **0 vulnerabilities, 0 warnings** (the `--json` report: `found: false`, no warnings of any kind). Record: [docs/cargo-audit.txt](docs/cargo-audit.txt). |
| `npm audit` | found 0 vulnerabilities |
| `cargo test --workspace --no-run` | exit 0, 70 s |
| `node scripts/test-all.mjs` (release build) on a clean tree at `ef8199f`, through `gpu-slot.sh` | **GREEN, 161 passed, 0 failed**, 78 s: Rust 120 (pocket_agent 29, agent_e2e 1, pocket_core 59, pocket_proto 19, pocket_testserver 3, ssh_e2e 1, ronin_pocket_lib 8), frontend unit 15, TypeScript clean, UI end-to-end 26 steps, and the new temporary-files check: 0 test folders left in `.scratch/test-tmp` or `tests/.tmp`, 0 entries left in TMP. Cargo also lists 1 ignored test: the crash test's helper, which the crash test runs as a child process 16 times; it is not a test of its own. Committed as [tests/last-run.txt](tests/last-run.txt) in `d5c4613`. |
| `node scripts/release.mjs --out ../../builds/ronin-pocket` on a clean tree at `d5c4613` | exit 0, 125 s. Replaced the 0.1.0 folder with `ronin-pocket-0.1.1-windows-x64.zip`, BUILD.txt and SHA256SUMS.txt. Its smoke test passed 16 of 16 (lock screen in 704 ms). **Superseded by the next row:** the README, which the zip carries, changed afterwards. |
| The same on a clean tree at `e114358` (the README's new limitation; no code change since `d163a71`) | exit 0, 86 s. **The release in `builds/ronin-pocket/`**: `ronin-pocket-0.1.1-windows-x64.zip` (4,743,200 bytes: both programs, LICENSE, THIRD_PARTY_NOTICES.md, README.md, the B612 licence, BUILD.txt and the examples), BUILD.txt (names `e1143583a7fdda77a8b5bae2100bfced7ba96b43`) and SHA256SUMS.txt. The README inside the zip equals the final one. |
| `node scripts/smoke-release.mjs ../../builds/ronin-pocket`, through `gpu-slot.sh` | exit 0, 4.4 s, **16 of 16 checks PASS**: sums match; the zip unpacks into one folder with the 9 expected files; `pocket-agent.exe version` prints "pocket-agent 0.1.1 (API 1)"; `ronin-pocket.exe` carries product version 0.1.1; the unpacked app opens on the lock screen in 717 ms at 390x844, creates a vault, makes an ed25519 key, locks and unlocks, writes an `RPVAULT` file, logs no console error and exits with code 0 when its window closes. Written to `builds/ronin-pocket/SMOKE-TEST.txt` and added to the sums. |
| `sha256sum -c SHA256SUMS.txt` in `builds/ronin-pocket` | 3 of 3 OK (the zip, BUILD.txt, SMOKE-TEST.txt) |
| SHA-256 of the programs in the two zips | `pocket-agent.exe` is the same in both (`4aee14c6...`), so the agent probe above applies to the shipped agent. `ronin-pocket.exe` differs between the two builds of the same source (`7c65fd9f...`, then `3aaa1b79...`; same size), so the vault cases were run again on the final one (the row above). |

### W.3 Measurements, before and after

| What | Before | After | Method |
| --- | --- | --- | --- |
| Folders a Rust test run leaves outside the repository | 25 (786 KB) per run | 0 | `cargo test --workspace` with TMP pointed at an empty folder; count what is left in it |
| Test folders a Rust test run leaves inside the repository | 2 (`agent-e2e`, `app-tests` with 5 folders; 29 KB) | 0 | the same runs; count what is left under `.scratch/` |
| What a UI end-to-end run leaves in `tests/.tmp` | 3 entries, 8,020 KB (WebView2 profile 8,001 KB) | 1 entry, 4 KB (the result file, deleted by `test-all.mjs`) | `node tests/e2e/ui-e2e.mjs --profile release`, then list `tests/.tmp` |
| Accept attempts in 300 ms when every accept fails | 26,955 | 3 (3 runs) | the unit test's failing listener, counted by the test |
| Most expensive unlock try a crafted vault can cause | 9,506 ms, peak 1,050.8 MiB working set (1 GiB, 16 passes, 8 lanes) | 1,110 ms, peak 282.8 MiB (256 MiB, 8 passes, 4 lanes); the old worst case is refused with a 27.1 MiB peak | `tests/review/vault-cases.mjs`: time of the `vault_unlock` call in the page; PeakWorkingSetSize and PeakPageFileUsage of the app process from Win32_Process |
| Lower-case `bearer` scheme | 401 | 200 | `tests/review/agent-probe.mjs` |
| Rust test time | 27 s (112 tests) | 29.5 s (120 tests; the crash test takes about 4 s) | `cargo test --workspace`, then the Rust step of `test-all.mjs` |
| Release size | loose files: `ronin-pocket.exe` 12,024,320 bytes, `pocket-agent.exe` 1,823,744 bytes | zip 4,743,200 bytes holding `ronin-pocket.exe` 12,021,760 bytes and `pocket-agent.exe` 1,827,328 bytes | file sizes |

The other figures in [docs/PERFORMANCE.md](docs/PERFORMANCE.md) (startup, memory, refresh and log
latency, agent throughput) were not measured again for 0.1.1. The pass changed none of the code they
time, except the accept loop. It only acts when accept fails.

### W.4 The folders in the user's temp folder

At the start of this pass (2026-12-25), the user's temp folder held 301 folders made by this project's
earlier test runs, all dated 2026-12-25: 221 `ronin-pocket-vault-test-*`, 70 `pocket-agent-deploys-*`
and 10 `pocket-agent-logs-*`. I listed their names and dates only and did not open or delete them (D-031).
The studio's D-031 counts "about 239 `ronin-*` temp folders". The 80 `pocket-agent-*` folders do not
match that pattern, so a cleanup by that pattern would have missed them. When I checked again on
2026-12-26, none of the 301 were there any more. This pass did not remove them: no command of the pass
addressed that folder, and every run had TMP, TEMP and TMPDIR inside the repository. No new folder of
this project's names appeared there. One empty `playwright-artifacts-*` folder appeared at 00:36. That
was after my last Playwright run had ended (00:34), so it belongs to another process.

### W.5 Still open

| Severity | Issue |
| --- | --- |
| high | Never built for or run on a phone. Android needs the Android SDK, the NDK and the Rust Android targets, which must not be installed in this studio run (the builder reported an SDK and NDK on the machine; that is outside ronin-apps and was not checked). iOS needs macOS. Back button, safe areas, the soft keyboard, Argon2id time on a phone CPU (now at most 8 passes over 256 MiB for a crafted file) and Android WebView differences are unknown. |
| medium | pocket-agent never built or run on Linux. Agentless mode, `systemctl` and `tail -F` were tested only against the scripted test server, never against OpenSSH or a real shell. Needs a Linux machine. |
| low | The CI workflow has never run (no remote, by the studio's rules). Neither audit runs in CI yet. |
| low | Other local users on a server can keep the agent's 32 connection slots busy. Left on purpose (W9): the fix changes the transport and can only be tested on Linux. Documented in SECURITY.md. |
| low | No screen-reader run (NVDA, TalkBack); nothing may be installed for it here. |
| low | New, found by the crash test: a crash during a vault write leaves its temporary file (`.pocket.vault.<numbers>.tmp`, encrypted like the vault) beside the vault, and nothing removes it. Every one of the 16 kills in each run left one. It is not a secret in the clear, but it is disk space that is never reclaimed. Reported, not fixed (W9). |
| low | The atomic write under a power cut is not tested (it needs a machine whose power can be cut). A process kill is now tested. |

Untested, as before: refusing SSH host certificates (no test server presents one), the token file's
permissions on Unix, ENROL AGENT against a real shell and the systemd unit. The system clipboard itself
is still untested: the COPY step uses a stub.

Fixed or done in this pass, from the review's list in section 9: the accept loop, the KDF ceiling, the
`Bearer` scheme, fault injection for the atomic write (process kills) and the Rust dependency audit.

### W.6 Release check, scratch and processes

`node tools/studio/scripts/check-releases.mjs` (the studio's read-only check), run after `a7d5524`,
reports for this project: one zip with LICENSE and THIRD_PARTY_NOTICES.md inside; BUILD.txt names
`e114358`, an ancestor of HEAD, and the only paths changed since then are records (STATUS.md,
VERIFICATION.md, ronin.project.json); SHA256SUMS.txt lists 3 files, all OK, none unlisted.

At the end I deleted `.scratch/` (34 MB: logs, the before and after measurement folders, the copies of
the 0.1.0 programs used for the before measurements, the unpacked zip and a one-off script that rewrote
the manifest) and `tests/.tmp/` (an empty folder left by `tests/review/vault-cases.mjs`). The cargo-audit
build (770 MB) and the advisory database (61 MB) had already been deleted after the audit. No process
started from this project was left running (checked by executable path and command line), and no port
in 47260-47269 was left listening.

## Wave 3 verification

**By:** the wave-3 verify agent (roles: software QA engineer, mobile application reviewer), who made
none of the changes. **Date:** 2026-12-26. **Checked:** the "Wave 3 improvements" section above and
the 15 commits after the review's `dda0b79` (`ec6b13f` to `3481a16`). **Verdict: verified with
issues.** Every claimed change was reproduced; the suite passes, but not reliably on a loaded machine
(V.5).

**How.** Everything ran in a fresh `git clone` of this repository at `3481a16`, in the git-ignored
`.scratch/verify-w3/` (deleted at the end), with TMP, TEMP and TMPDIR in a folder inside it, windowed
runs through `tools/gpu-slot.sh` and `tools/mem-guard.sh 3` before heavy steps. "Before" means the
code before a change: either the parent commit `dda0b79` (built in the clone) or, where the new test
needs code that the change added, the clone's working copy with only that change's old code put back
(a one-off script; restored with `git checkout` and checked clean after each case). This verification
was cut off twice when the wave-3 workflows were stopped (00:57 to about 01:24 and 01:50 to 01:58);
the third run continued from the same scratch folder and its logs. Rows marked "earlier attempt" come
from those logs; everything else was run again on 2026-12-26 between 02:00 and 02:25. About twenty
agents shared the machine (the CPU lamps in the captures read 87 to 99 %), so times are slower than
the builder's; memory figures and counts are not affected.

### V.1 Fresh clone and full suite

| Command | Result |
| --- | --- |
| `npm ci` (earlier attempt) | 27 packages, 2 s |
| `npm run build:app`, `npm run build:tools` at `3481a16` (earlier attempt) | exit 0, 281 s and 60 s |
| `node scripts/test-all.mjs` at `3481a16` (earlier attempt) | **GREEN, 161 passed, 0 failed**, 234 s: Rust 120 (pocket_agent 29, agent_e2e 1, pocket_core 59, pocket_proto 19 + 1 ignored helper, pocket_testserver 3, ssh_e2e 1, ronin_pocket_lib 8), frontend unit 15, `tsc` clean, UI end-to-end 26 steps, 0 test folders left |
| The same, this run, first try (02:16) | **NOT GREEN, 70 passed, 1 failed**, 82 s: `agent_e2e` "agent exited during start" after 3.4 s, because a pocket-agent left running by an earlier failure of the same test still held 127.0.0.1:47264 (V.5, finding 1). Cargo stops at the first failing test binary, so five Rust test binaries did not run. |
| The same, after I stopped that process (02:19) | **GREEN, 161 passed, 0 failed**, 128 s: the same split as above; temporary-files check: 0 test folders left in `.scratch/test-tmp` and `tests/.tmp`; tools left 1 zero-byte GUID-named `.tmp` file in the run's own TMP (listed for information, removed) |

### V.2 Each change

| Commit(s) | Test before the change | Test after | The original problem, re-measured | Verdict |
| --- | --- | --- | --- | --- |
| `ec6b13f` temporary folders | (earlier attempt) Both tests put unchanged onto `dda0b79` fail: the vault test with ".../ronin-pocket-vault-test-67396-probe is outside the repository's .scratch/test-tmp", the scan test naming the same 6 files as the claim. | pass (full suite) | `cargo test --workspace` with TMP at an empty folder (earlier attempt, twice): at `dda0b79` 112 passed and **25 folders, 790 KB** left in TMP (17 vault, 7 deploy journal, 1 log reader); at `ec6b13f` 116 passed and **0** left. UI lab (this run): the `dda0b79` lab with programs built from `dda0b79` passed 24 steps and left **3 entries in `tests/.tmp`** (`ui-e2e` 15 KB, `ui-e2e-result.json` 4 KB, `webview2-profile` 8,005 KB) and 0 in TMP; HEAD's lab with HEAD's programs passed 26 and left only `ui-e2e-result.json` (4 KB), which test-all deletes (a `review` folder beside it belonged to `vault-cases.mjs`, running at the same time). The user's temp folder now holds no folder with this project's test names (`ronin-pocket-vault-test-*`, `pocket-agent-deploys-*`, `-logs-*`, `-token-*`; names counted, nothing opened). | confirmed |
| `34bc5e9` accept loop | The pause forced to zero (the old `continue`): **fails**, "the accept loop tried 19783 times in 300 ms". | 3 attempts in 300 ms, pass | claim 26,955 before and 3 after; the count before depends on the machine's load | confirmed |
| `96759ed` Bearer | The old `strip_prefix("Bearer ")` put back: **fails** at the lower-case `bearer` assertion. | pass | `tests/review/agent-probe.mjs`: the agent built from `dda0b79` answers lower-case `bearer` with **401**, the shipped 0.1.1 agent with **200**; the other 12 answers are the same for both (non-loopback config refused with exit 2; no or wrong token 401; traversal, encoded dots, absolute path and chunked body 400; 9 KiB header and 20 KB body 413; slow client 400 after 5.1 and 5.4 s; 33rd connection reset; 200 once slots are free). | confirmed |
| `9d40fe5`, `be4d9dd` KDF ceiling | The 0.1.0 constant put back: **fails**, "1048576 KiB, 16 passes, 8 lanes was accepted". | pass | `tests/review/vault-cases.mjs`: the app built from `dda0b79` accepts the old-ceiling file and one unlock try takes **11,487 ms with a peak of 1,050.8 MiB** working set (1,032.0 MiB private); claim 9,506 ms and 1,050.8 MiB. The shipped 0.1.1 app refuses it as VAULT UNREADABLE with the numbers, **peak 27.0 MiB** (claim 27.1); at the new ceiling an unlock try takes 1,865 ms and **282.9 MiB** (claim 1,110 ms, 282.8 MiB; the 0.1.0 app took 1,162 ms on the same case a few minutes later, so the time difference is load). All 9 cases refused, files untouched, 0 page errors. | confirmed |
| `12463d5`, `b000906`, `d163a71` crash test | A writer that rewrites the file in place: **3 of 3 runs fail** (round 10: the file was 0 bytes after the kill; rounds 9 and 4: a reader found 0 bytes). Nothing was wrong in the real code, so this mutation is the "before". | 3 of 3 pass: 16 of 16 kills inside a write each time, 30, 35 and 37 reads | No writer process was left and nothing in `.scratch/test-tmp`. Every kill left a `.tmp` beside the file (16 of 16, removed by the test), which confirms the new low issue. | confirmed |
| `8201f44` COPY and AUTO steps | New steps for behaviour that already worked, so nothing to fail before. | 26 of 26 steps, four times (the earlier attempt's suite, my direct run and both of my suite runs) | the `dda0b79` lab has 24 steps | confirmed |
| `be4d9dd` version 0.1.1, versioned zip, smoke test | | | V.3 | confirmed |
| `ef8199f` docs and audits | | | `cargo audit` 0.23.0, built into the scratch folder (earlier attempt): RustSec database at `bc59f0e` (2026-12-24), 1,691 advisories, 464 crates, `found: false`, no warnings. `npm audit` (this run): 0 vulnerabilities. | confirmed |

### V.3 Release folder `builds/ronin-pocket/`

* `sha256sum -c SHA256SUMS.txt`: 3 of 3 OK (the zip, BUILD.txt, SMOKE-TEST.txt).
* BUILD.txt names `e1143583a7fd`. The studio's `tools/studio/scripts/check-releases.mjs`: ok, no
  problems; 3 commits after the build commit, none outside the records.
* The zip holds the 9 files of the claim. README.md, THIRD_PARTY_NOTICES.md and both examples are
  byte-identical to `e114358`. LICENSE has the same text, but partly CRLF line endings (11,545 bytes
  against git's 11,357): `scripts/release.mjs` copies the working-tree file, which has mixed line
  endings. `licenses/OFL-B612.txt` equals `node_modules/@fontsource/b612/LICENSE`.
* Version 0.1.1, new under D-026: `pocket-agent.exe version` prints "pocket-agent 0.1.1 (API 1)";
  `ronin-pocket.exe` has ProductVersion and FileVersion 0.1.1.
* The programs in the zip are byte-identical to the builder's `target/release` outputs in this
  repository. A build of the same source in the clone, a different folder, is not byte-identical.
  The app's printable strings are identical; the agent has the same messages in a different
  order, which fits crate hashes that depend on the folder. Byte-for-byte reproducibility was
  not shown. The behaviour checks in V.2 (ceiling, lower-case `bearer`, versions) all match the
  source of `e114358`.
* `node scripts/smoke-release.mjs <copy of the folder>`, run on a copy so that the shipped
  SMOKE-TEST.txt and SHA256SUMS.txt stay as they were. It unpacked the zip into the clone's
  `.scratch` and started the app from there: **PASS, 16 of 16**, 8.4 s. The lock screen appeared
  1,474 ms after spawn (builder: 717 ms).

### V.4 Regressions and screenshots

* `scripts/screenshots.mjs` was driven against the **shipped** programs: `RONIN_POCKET_EXE` and
  `RONIN_POCKET_POCKET_AGENT` pointed at the unpacked zip, and the test server came from the
  verifier's build of `3481a16`. It ran the main journeys: new vault, key, first-contact host key, trust, agent
  enrolment, health, services and projects, deploys, logs, vault settings, a changed host key, lock
  and unlock, and the day theme at 412x915. Result: exit 0, 76 s, 11 captures. The script refuses any
  capture whose layout does not fit the window. I opened captures 01, 05, 09 and 10. 05 has the same
  layout as the committed `05-deploy-notifications.png`.
* The UI end-to-end test passed 26 of 26 three times in this run on HEAD's programs.
* New captures, both opened and checked: `docs/screenshots/review-w3-shipped-server-list.png` and
  `docs/screenshots/review-w3-shipped-native-window.png` (listed in
  [docs/screenshots/README.md](docs/screenshots/README.md)).
* No regression was found in the app. The only failures were in the agent's end-to-end test (V.5).

### V.5 Findings of this verification

1. **Medium, new, not fixed: `agent_e2e` can leave its pocket-agent running.**
   `start_agent` in `crates/pocket-agent/tests/agent_e2e.rs` keeps the child as a plain
   `std::process::Child` until the agent has said "listening on". Its 20 s assertion fires between
   lines. If it fires after the agent has already written both lines, nothing kills the agent. This
   is the restart, where the first line is "recorded 1 spooled deploy events".
   * It happened in this run: my third `cargo test -p pocket-agent --test agent_e2e` failed with
     "agent did not start" after 60 s.
   * Its agent (PID 29112, `target\debug\pocket-agent.exe`, config in a test folder that had already
     been removed) kept listening on 127.0.0.1:47264.
   * The next full suite then failed (V.1). I stopped that process by its PID.
   * The same code was in `dda0b79`, so this predates wave 3.
   * Suggested fix: wrap the child in the killing `Agent` guard right after `spawn`. `startProcess`
     in `tests/e2e/lab.mjs` has the same gap on its 20 s timeout: it should kill the child.
   * Not fixed here: a change to either file is a path outside the records for the studio's release
     check. It would mark the 0.1.1 package as stale and need a 0.1.2 rebuild.
2. **Low, new: `agent_e2e` is flaky on a loaded machine.**
   * Of 8 completed runs at `3481a16` on 2026-12-26, 3 failed. Two failed with "agent did not
     start": the earlier attempt at 01:55, and my run 3. Both times the restarted agent's first line
     came after more than 20 s. The third failure was finding 1's orphan.
   * The 3 runs at `dda0b79` and `ec6b13f` passed.
   * Once, the `dda0b79` UI lab's agent also missed its 20 s start (it passed on the retry).
   * Timed separately, the agent's start took 1.0 to 8.1 s in 17 starts (release and debug builds,
     with and without the lab's service checks). The cause of the starts over 20 s was not isolated.
   * Nothing in wave 3 changed the agent's start-up path. `34bc5e9` only touches the accept loop
     after the listener is up.
3. **Low, new: a killed test process leaves its test folder.**
   * A test that is killed, rather than one that fails, still leaves its folder in
     `.scratch/test-tmp`. Drop does not run.
   * `test-all.mjs` counts only folders that appeared during its own run, so such a folder stays
     until it is removed by hand. It is inside the repository and git-ignored.
   * Seen: `agent-e2e-84456-0`, left when the second run of this verification was stopped.
4. **Note:** the LICENSE line endings in the zip (V.3).
5. **My own slip, no effect on the results.** My first `vault-cases.mjs` run on the 0.1.0 app broke
   off at its second case with ENOENT. A second script of mine had deleted the clone's `tests/.tmp`
   while that run was using it. The rerun above is clean, and no other run used that folder at the
   time.

### V.6 Open issues after this verification

| Severity | Issue |
| --- | --- |
| high | Never built for or run on a phone (Android needs the SDK, the NDK and the Rust Android targets, which must not be installed here; iOS needs macOS). Unchanged. |
| medium | pocket-agent never built or run on Linux; agentless mode, `systemctl` and `tail -F` tested only against the scripted test server. Unchanged. |
| medium | New: `agent_e2e` leaves its pocket-agent running on 127.0.0.1:47264 when its start deadline fires after the agent printed its lines, and every later run then fails until the process is stopped (V.5, 1). |
| low | New: `agent_e2e` is flaky under heavy load: 3 of 8 runs at HEAD failed on 2026-12-26 (V.5, 2). |
| low | New: a killed test process leaves its folder in `.scratch/test-tmp`, and nothing removes it later (V.5, 3). |
| low | The CI workflow has never run (no remote); neither audit runs in CI. |
| low | Other local users on a server can keep the agent's 32 connection slots busy (left on purpose, W9). |
| low | No screen-reader run (NVDA, TalkBack). |
| low | A crash during a vault write leaves its encrypted `.tmp` file beside the vault; nothing removes it (confirmed: 16 of 16 kills in each crash-test run left one). |
| low | The atomic write under a power cut is not tested; a process kill is. |

### V.7 Records corrected

* `ronin.project.json`:
  * The review block now holds this verdict.
  * `status_note` says the suite is not reliably green under load.
  * The "clean test runs" entry says that a killed test process is not covered.
  * Both new captures are listed.
  * The builder's other figures stand: every one of them was reproduced, or is load-dependent as
    noted in V.2.
* `STATUS.md`: this verification, and the fresh-clone row, which said "not repeated for 0.1.1".
* `docs/screenshots/README.md`: the two captures.

### V.8 Scratch and processes

* Processes: I stopped one process I had started, PID 29112, the agent left by `agent_e2e` run 3.
  No other process started from this repository was left running. I checked by executable path,
  and no port in 47260-47269 was left listening.
* Scratch: I deleted `.scratch/verify-w3/`, about 16 GB: the clone with its `target`, the 0.1.0 and
  HEAD programs, the unpacked zip, the advisory database, the cargo-audit build, the logs and my
  one-off scripts. I also deleted a temporary copy of `tools/winshot.ps1` in `.scratch/tools/`,
  which `scripts/screenshots.mjs` looks for two folders above the repository.
* Nothing was written outside this repository and `builds/ronin-pocket/`, which I did not change.
