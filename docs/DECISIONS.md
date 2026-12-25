# Decisions

Decisions taken while building Ronin Pocket 0.1.0 (2026-12-25), with the reason for each. The
studio-level decision D-019 (Tauri 2, russh, a pocket agent, tests on loopback only) set the frame.

## Platform and stack

**P1. Tauri 2 with a Rust core, not Flutter or React Native.** Flutter is not installed on the build
machine and may not be installed (D-019). React Native would need an SSH implementation in JavaScript or a
native module per platform. With Tauri the SSH client, the vault and the parsers are one Rust crate
that runs the same on Windows (where it can be tested now) and on Android and iOS later; the agent and
the test server reuse the same code.

**P2. No frontend framework.** The interface is a few screens of plain TypeScript with a tiny element
builder. Less code to audit, no virtual DOM to reason about when text from servers is displayed, a
53 KB script bundle (19 KB of CSS).

**P3. No Tauri plugins.** Everything the interface needs is one of 25 application commands, each granted
by name. Plugins such as shell, fs or http would widen what a compromised page could do.

**P4. Android not built in this round.** The Android SDK and NDK 27 are present on the build machine, but
the Rust Android targets are not, and installing them (`rustup target add`) changes the toolchain outside
the project folder, which this build was not allowed to do. The code is written for it
(`tauri::mobile_entry_point`, one window, no desktop-only APIs, touch-first interface); the first phone
build is the top of the roadmap. The app has therefore never run on a phone, and the documentation says so.

**P5. Phone sizes on the desktop.** The window is created in code so tests can set its size
(`RONIN_POCKET_WINDOW`, default 412x915); every test and screenshot runs at 390x844 and 412x915.

## SSH and trust

**S1. russh 0.67.1 with the ring backend.** Pure Rust, actively maintained (several releases in December
2026), with `direct-tcpip` support and host-key policy left to the application. ring instead of the default
aws-lc-rs because aws-lc-rs needs CMake (and NASM on some Windows setups), which this machine does not have,
and ring cross-compiles for Android with only the NDK's C compiler.

**S2. Trust on first use, confirmed, never bypassed.** The first connection stops at the host key and shows
its SHA-256 fingerprint in groups of four with the `ssh-keygen -lf` command to compare it with. After
that, any other key blocks; there is no "connect anyway". Forgetting a pin is behind a guard (LIFT GUARD: FORGET THE PIN,
then FORGET PINNED KEY), and the next connection is a first contact again. Pins are per host and port.

**S3. Host certificates refused.** Supporting a CA would mean managing CA keys in the app; plain pinned
keys cover the use case. A certificate is reported as such rather than silently trusted.

**S4. ed25519 keys made by the app; no imports, no passwords.** Imported keys would mean handling key
files and their formats on a phone; passwords would mean storing them. A key made in the app never leaves
its vault, and the user adds its public half to `authorized_keys` once.

## Credentials

**C1. Our own vault, not Stronghold or the OS keychain.** The Tauri Stronghold plugin has a deprecation
notice (no Tauri 3 support) and its crypto dependency has not been released since 2024. OS keychains
differ per platform and could not be written to on this machine. The vault is small and auditable:
Argon2id and XChaCha20-Poly1305 from RustCrypto, a 68-byte authenticated header, atomic writes.

**C2. One vault for everything that decides trust.** Keys, agent tokens, host-key pins, servers and
settings are sealed together, so a pin cannot be edited or swapped without the PIN.

**C3. Argon2id 64 MiB, 3 passes, 1 lane.** Above the commonly cited minimum (19 MiB, 2 passes) with room
for phones: about 85 ms per unlock on the build machine (docs/PERFORMANCE.md). Files asking for less than 19 MiB/2 passes or
more than 256 MiB/8 passes/4 lanes are refused before any work, so a crafted file cannot weaken or stall
the derivation. (The ceiling was 1 GiB/16 passes/8 lanes until 0.1.0; wave 3 lowered it, see W3 below.)

**C4. PIN or passphrase, 6 to 64 characters, with a throttle.** A keypad PIN is what people will use on
a phone; the throttle (five tries, then 30 s doubling to 15 min, kept on disk) protects the app's own
unlock screen. Offline guessing against a copied vault is not stopped by it, and SECURITY.md says so and
recommends a passphrase.

**C5. Test-only auto-lock override.** `RONIN_POCKET_AUTO_LOCK_SECONDS` lets the UI test see an auto-lock
in 20 s. It can only shorten the configured time, so setting it cannot weaken the app.

## Server side

**A1. An agent reached only through SSH.** `pocket-agent` listens on loopback; the app opens a
`direct-tcpip` channel inside the SSH connection it already authenticated. No public port, no TLS
certificates to manage, no hub. The config refuses any non-loopback address.

**A2. Enrolment over SSH.** ENROL AGENT runs `pocket-agent token` over SSH as the login user and keeps the
printed token in the vault, so the token is never typed, pasted or shown.

**A3. A small HTTP/1.1 subset of our own instead of an HTTP library.** One request per connection,
Content-Length framing only, hard limits on head and body, a 5 s read deadline, 32 connections. The agent's
whole network surface is a few hundred lines that the tests attack directly.

**A4. Deploy events in a journal with a spool.** `notify deploy` posts to the agent; if the agent is down
it writes the event into `spool/` and the agent records it later, so a deploy script never fails because
of the agent. Events are numbered; the app asks for "after N".

**A5. No push notifications.** Push needs a hosted relay and accounts with Google and Apple, which this
project avoids. The app polls while open and says so on the DEPLOYS screen.

**A6. Agentless mode.** A server without the agent still gives health, systemd units and log tails over
plain SSH (`/proc`, `df`, `systemctl is-active`, `tail -F`), with every input quoted and validated.

**A7. `hostname` override in the agent config.** Lets a test agent on a developer machine present itself
as `pocket-demo` in screenshots instead of the machine's real name.

## Interface

**U1. Annunciator panel.** Lamps that are dark when normal and lit amber or red only for a real
condition; master caution and master warning that light when any server needs a look and stay lit until
acknowledged; an alert that clears and comes back lights them again. Green means a confirmed good state (link up, service up,
deploy succeeded), never decoration.

**U2. B612 and B612 Mono.** Typefaces designed for aircraft cockpit displays, under the OFL, bundled
locally through Fontsource.

**U3. Night by default.** The art direction is a dark cockpit; the lock screen is always night. Day is a
setting.

**U4. No innerHTML, strict CSP.** All text from servers becomes `textContent`; the policy allows the app's
own scripts, styles and fonts only.

## Tests and tooling

**T1. Everything on loopback, in the project's port block.** 47260-47269, fixed per test so runs do not
collide (see ARCHITECTURE.md). No test touches a real host, `~/.ssh` or an OS keychain.

**T2. A scripted SSH server for tests.** A real sshd is not available on Windows without installing
OpenSSH Server (a system change). The russh-based test server answers a fixed script, so tests are
deterministic, and it labels its readings as test data so they cannot be mistaken for a real machine.

**T3. UI tests through WebView2's debugging port.** `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` opens it for
the test run only; the app has no debugging switch of its own, and no browser is downloaded.

**T4. Screenshots at device scale 2 through the same channel**, plus one native window capture, from the
release build; the screenshot script refuses to save a layout that does not fill the window.

**T5. The release contains the app and the agent, not the test server.** The Windows agent is included for
trying it locally; servers need a Linux build, which has not been made here yet.

## Independent review (2026-12-25)

Decisions taken while verifying and repairing the build; the full record is in
[VERIFICATION.md](../VERIFICATION.md).

**R1. Agent text is cleaned in the client, once.** `agent_client::read_snapshot`, `read_deploys` and
`read_log_sources` decode, check sizes and make every text field visible and clipped before anything
else sees it, so the monitor, the app state and the interface cannot forget to. The agent's own input
rules stay, but the app no longer relies on them: a modified agent is exactly the case the threat model
names. Lengths follow the agent's rules (names and versions 64, messages 500, host names 120).

**R2. Log names that are not plain names are dropped, not shown.** They travel back to the agent in a
request path, so making them visible would still send odd names back; a real agent never offers one.

**R3. CHANGE PIN shares the unlock throttle.** One counter for every place a PIN is tried, kept on disk
as before. A wrong old PIN is recorded as a failure; the right one clears the count.

**R4. Agent tokens become `Zeroizing<String>`.** The vault format does not change (it serializes as the
plain string). Debug output of a server entry shows "(hidden)" instead of the token.

**R5. The review's UI checks stay outside `npm test`.** `tests/review/` needs two builds or the studio's
window-capture tool for its pictures; the logic is covered in `cargo test`
(`hostile_agent_text_is_made_visible_and_clipped`), and the scripts can be run by hand.

**R6. No `cargo audit`.** It is not installed on the build machine and installing tools was out of
bounds for the review; `npm audit` was run (0 vulnerabilities). The Rust dependency audit stays open.

## Wave 3 improvement pass (2026-12-25 and 26)

Decisions taken while fixing the open issues of the review for version 0.1.1; the record is the
"Wave 3 improvements" section of [VERIFICATION.md](../VERIFICATION.md).

**W1. Test files live in the repository and are removed, also when a test fails.** The Rust tests used
`std::env::temp_dir()` and never removed what they made: at the start of this pass, 301 folders from the runs of
2026-12-25 were in the user's temp directory (221 vault, 70 deploy-journal and 10 log-reader folders). This pass
left them for the user to decide (studio decision D-031); by 2026-12-26 they had been removed, not by this pass
(VERIFICATION.md, W.4). They now use `pocket_proto::testdir::TestDir`, a folder under
`.scratch/test-tmp` that is removed when it is dropped, which also happens while a failing test unwinds. It is
compiled only for tests (`cfg(test)`, and the `test-support` feature that the other crates enable in their
dev-dependencies), so the app never contains it. A test scans the sources so that no test or script asks for
the system temp folder again. `scripts/test-all.mjs` also points TMP, TEMP and TMPDIR of every suite at
`.scratch/tmp-test-all` and reports and removes whatever a run left behind. `RONIN_POCKET_KEEP_TEST_DIRS=1`
keeps the folders for debugging.

**W2. Version 0.1.1, and a release zip that carries the version in its name.** Studio decision D-026:
every rebuilt package gets a new number. The wave-2 release folder held `ronin-pocket.exe` and
`pocket-agent.exe` with no version in any file name, so two builds could not be told apart by name.
`scripts/release.mjs` now writes `ronin-pocket-<version>-windows-x64.zip` (the two programs, LICENSE,
THIRD_PARTY_NOTICES.md, README.md, the font licence and the examples) next to BUILD.txt and
SHA256SUMS.txt, the layout of the studio's other Rust projects.

**W3. KDF ceiling 256 MiB, 8 passes, 4 lanes (was 1 GiB, 16, 8).** A crafted vault inside the old ceiling
made one unlock try take 9.5 s and a peak of 1,051 MiB in the app on the build machine; on a phone that
much memory can get the app killed. The app only ever writes the standard settings (64 MiB, 3 passes,
1 lane: `create` uses them and `change_pin` keeps them), so no vault the app made is affected. The new
ceiling keeps four times the standard memory and more than twice its passes as room for a costlier
standard later.

**W4. pocket-agent pauses after a failed accept.** Errors about one connection (reset, aborted,
refused, interrupted) are retried at once, as hyper and axum do; anything else waits 50 ms, doubling to
1 s, so running out of file handles cannot keep a core busy. One line is logged per run of failures.

**W5. The `Bearer` scheme name is matched case-insensitively.** RFC 9110 makes scheme names
case-insensitive and RFC 6750 allows one or more spaces before the token. The token itself is still
compared exactly and in constant time.

**W6. Fault injection for the atomic write: kill a real writer, and read while it writes.** The review
asked for fault injection. The test starts a child process (the test binary itself, running an ignored
helper test) that replaces a 2 MiB file in a loop, kills it at 16 different moments and checks the file;
the parent also reads the file while the child writes. The reads were added after a mutation check: a
writer that rewrites the file in place passed the kill-only version 16 of 16 rounds on Windows, because
a kill cannot split one `WriteFile` call and most of each cycle is the flush. With the reads, that writer
fails in 3 of 3 runs. No hooks were added to the production code. A power cut is not covered.

**W7. `cargo audit` built into the project's scratch folder.** The review left the Rust dependency audit
open because the tool was not installed. `cargo-audit` 0.23.0 (Apache-2.0 OR MIT, crates.io) was built
with `cargo install --locked --root .scratch/tools --target-dir .scratch/tools-target` and run with
`--db .scratch/advisory-db`, so nothing was installed for the user or written outside this folder except
cargo's own download cache; both folders were deleted afterwards. The RustSec advisory database
(CC0-1.0; its content imported from GitHub's advisories is CC-BY-4.0) was fetched from github.com/rustsec/advisory-db. The result is in VERIFICATION.md and
`docs/cargo-audit.txt`. CI does not run it yet (ROADMAP).

**W8. Where the version is recorded in ronin.project.json.** The studio's manifest schema has no
version field, so the version is given in `status_note` and in `build.artifact` (the zip's name)
instead of adding a key that the studio's site generator does not know.

**W9. Left open on purpose.** Other local users on a server can still keep the agent's 32 connection
slots busy: the fix (a Unix socket that only the agent's user can open, forwarded over SSH) changes the
transport and could only be tested on Linux. A temporary file that a crash leaves beside the vault is
reported, not removed: deciding which `.tmp` files are stale needs care when two copies of the app
share a data folder.
