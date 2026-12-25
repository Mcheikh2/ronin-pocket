# Contributing to Ronin Pocket

Thank you for helping. Bug reports, ideas, documentation fixes and code are all welcome. Please read
the [Code of Conduct](CODE_OF_CONDUCT.md) first. Security problems go through [SECURITY.md](SECURITY.md),
not public issues.

## Getting set up

You need Rust stable with the MSVC toolchain on Windows (built here with 1.100.1) and Node.js 24.

```sh
npm ci
npm run build:app        # the app, release build
npm run build:tools      # pocket-agent and the test server
npm test                 # every suite; writes tests/last-run.txt
```

During development, `npm run tauri dev` runs the app against the Vite dev server on 127.0.0.1:47260
with hot reload of the interface, and `npm run try-lab` starts a test server and an agent to connect to
(see the README).

## Where things are

| Path | What |
| --- | --- |
| `crates/pocket-proto` | Types and rules shared by the app and the agent; the HTTP subset |
| `crates/pocket-core` | Vault, host-key pinning, keys, SSH client, parsers, agent client, monitor |
| `crates/pocket-agent` | The server agent |
| `crates/pocket-testserver` | The scripted SSH server for tests |
| `src-tauri/` | The Tauri app: state, commands, window |
| `src/` | The interface (TypeScript, no framework) |
| `tests/unit/` | Frontend unit tests (`node --test`) |
| `tests/e2e/` | The UI end-to-end test and its lab |
| `scripts/` | Test runner, screenshots, measurements, notices, release, try-lab |

[ARCHITECTURE.md](ARCHITECTURE.md) explains how they fit together; [docs/DECISIONS.md](docs/DECISIONS.md)
says why.

## Rules that keep the project safe

* **Tests never touch real hosts.** Every test starts its own servers on 127.0.0.1 in the port block
  47260-47269 (see ARCHITECTURE.md), with keys generated into `.scratch/` or `tests/.tmp/`. Do not read
  `~/.ssh`, OS keychains or anything outside the repository in tests.
* **Tests clean up after themselves.** A Rust test makes its folder with
  `pocket_proto::testdir::TestDir::new("label")` (or `TestDir::file`): it lives in `.scratch/test-tmp/`
  and is removed when dropped, also when the test fails. Never use `std::env::temp_dir()` or `os.tmpdir()`
  in tests or scripts; a test (`no_test_or_script_uses_the_system_temp_folder`) looks for them, and
  `npm test` fails if a suite leaves files behind.
* **No `innerHTML`, no new Tauri plugins.** Build elements with `h()` from `src/lib/dom.ts`. A new
  backend command must be listed in `src-tauri/build.rs` and granted in
  `src-tauri/capabilities/main.json`, validate its input, and return `UiError`.
* **Text from a server is hostile.** Bound its size, pass it through `make_visible` before showing it,
  and add a test with control characters, bidirectional overrides and markup.
* **Anything run on a server goes through a validated, quoted command** in `pocket-core`, with a test of
  the quoting.
* **Host keys are never trusted without the user.** No change may add a way to connect past a mismatch.
* **Honest docs.** "Works" means a test or a capture exercised it. Say what was not tested.

## Before you open a pull request

* `npm test` passes (Rust, frontend unit, types, UI end-to-end on Windows).
* `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` are clean.
* New behaviour has a test: a Rust unit test, a step in an end-to-end test, or a frontend unit test.
* Visible changes: re-run `npm run screenshots -- --profile release`, look at every picture, and
  update `docs/screenshots/README.md` if a picture changed meaning.
* New dependencies: run `npm run notices` and commit the updated THIRD_PARTY_NOTICES.md. Prefer
  Apache-2.0, MIT or BSD licences; explain anything else.
* Add a line to CHANGELOG.md under "Unreleased".

Small, focused pull requests are easier to review than large ones. If you plan something big, open an
issue first so we can agree on the approach.

## Licence

By contributing you agree that your contribution is licensed under Apache-2.0, like the rest of the
project.
