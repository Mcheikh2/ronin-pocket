# Verification record

What was checked on 2026-12-25 beyond reading the code, on the build machine (Windows 11 Pro,
AMD Ryzen 9 7900X, 24 logical CPUs, Node 24.21.0, rustc 1.100.1). Every program ran on 127.0.0.1 in this
project's port block (47260-47269), with test data only. Nothing here ran on a phone, on Linux or
against a real server.

## 1. Every test suite

`node scripts/test-all.mjs --profile release` on commit `63a0dbc`: **147 passed, 0 failed** (Rust 108
including the SSH and agent end-to-end tests, frontend unit 15, UI end-to-end 24 steps) and a clean
TypeScript check. The full output is in [tests/last-run.txt](../tests/last-run.txt).

## 2. A newcomer's path from a fresh clone

The repository at commit `012b609` was cloned into a git-ignored scratch folder (its own `node_modules`
and `target`; only the npm and cargo download caches were shared with the working copy) and the
README's commands were run in it as written:

| Step | Command | Result |
| --- | --- | --- |
| Clone | `git clone <this repository> .scratch/fresh-clone` | ok, 1 s |
| Install | `npm ci` | ok, 3 s (packages came from the local npm cache) |
| Build the app | `npm run build:app` | ok, 173 s: `target/release/ronin-pocket.exe` |
| Build the agent and test server | `npm run build:tools` | ok, 50 s |
| Test | `npm test` | **GREEN**, 158 s: 147 passed, 0 failed (Rust 108, unit 15, UI end-to-end 24 steps, which start the clone's own `target/release/ronin-pocket.exe`); types clean |

The scratch clone was deleted afterwards.

## 3. Formatting and lints

`cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean on the
final code (no Rust source changed after commit `a48016b`).

## 4. The deploy hook (`examples/deploy-hook.sh`)

Run with Git Bash's `sh` against the Windows build of pocket-agent, with `target/release` on `PATH`,
`POCKET_AGENT_CONFIG` pointing at a config made by `pocket-agent init` in a scratch folder and
`DEPLOY_COMMIT=abc123def456`. Output below with paths shortened and the Windows user name (the
script's default actor) replaced by `<user>`:

```text
$ pocket-agent init --dir .scratch/hook --port 47264 --label "hook check"
wrote .scratch/hook\agent.toml and .scratch/hook\token
-- agent started: pocket-agent serve --config .scratch/hook/agent.toml
$ sh examples/deploy-hook.sh shop-api 1.0.0 succeeded "hook check (test data)"
recorded deploy #1 shop-api 1.0.0 Succeeded
$ GET /v1/deploys (with the token)
{"events":[{"seq":1,...,"project":"shop-api","environment":"production","version":"1.0.0","status":"succeeded","commit":"abc123def456","message":"hook check (test data)","actor":"<user>"}],"latest_seq":1}
$ GET /v1/deploys without the token
HTTP 401
-- agent stopped
$ sh examples/deploy-hook.sh shop-api 1.0.1 started "queued while the agent was down (test data)"
the agent is not reachable at 127.0.0.1:47264; queued .scratch/hook\data\spool\0001798221959845-a9cce1da.json (recorded when the agent runs)
-- agent started again; its log says:
recorded 1 spooled deploy events
pocket-agent 0.1.0 listening on 127.0.0.1:47264 (loopback only)
$ GET /v1/deploys (with the token)
{"events":[{"seq":1,...},{"seq":2,...,"version":"1.0.1","status":"started","commit":"abc123def456","message":"queued while the agent was down (test data)","actor":"<user>"}],"latest_seq":2}
-- agent stopped
```

## 5. `npm run try-lab` through a pipe

`scripts/try-lab.mjs --fresh --profile release` driven by a scratch script that reads what it prints:

```text
ok   the lab prints the test server's host-key fingerprint
ok   the lab prints a notify deploy command
       notify deploy printed: recorded deploy #1 shop-api 1.0.0 Succeeded
ok   the printed notify deploy command ran with exit code 0
ok   a line that is not a key is refused
ok   an ssh-ed25519 public key line is authorized
ok   closing the input stops the lab (exit 0)
ok   nothing listens on 47261 or 47262 afterwards
```

The key line was a throwaway made of 32 random bytes in the SSH wire format; nothing logged in with it.
Pasting a key copied from the running app (the README's manual path) was not done, because the tests
leave the machine's clipboard alone.

## 6. Measurements, screenshots, accessibility

* [docs/PERFORMANCE.md](PERFORMANCE.md): `node scripts/measure.mjs --profile release`, with the method
  for each number.
* [docs/screenshots/README.md](screenshots/README.md): `node scripts/screenshots.mjs --profile release`;
  each picture was opened and looked at after capture.
* [docs/ACCESSIBILITY.md](ACCESSIBILITY.md): what the UI end-to-end test checks and what it does not.

## 7. The release folder

`node scripts/release.mjs --out ../../builds/ronin-pocket` builds from committed source only (it
refuses a working tree with changes) and writes `BUILD.txt` (commit, date, toolchain, commands) and
`SHA256SUMS.txt`. After the final build, the app was started once from that folder; the record is
`builds/ronin-pocket/SMOKE-TEST.txt`.

## Not checked

* `.github/workflows/ci.yml` has never run (the repository has no remote).
* No Android or iOS build; no run on a phone or an emulator.
* pocket-agent on Linux, the systemd unit in `examples/`, and the agentless mode against a real
  Linux server or OpenSSH.
* `cargo audit` and `npm audit`.
