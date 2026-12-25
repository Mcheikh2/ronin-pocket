# Roadmap

Ordered by what matters most. Nothing here is promised; it is the plan as of 0.1.1 (2026-12-26).

## Next: run on a phone

1. **Android build.** Add the Rust Android targets, `npx tauri android init`, build an APK, run it on
   an emulator and a device. Then fix what only a phone shows: the back button, safe areas, the
   on-screen keyboard over forms, touch latency, Argon2id time on a phone CPU, app suspension while a
   log is followed.
2. **Linux build of pocket-agent**, tested on a real distribution (systemd, `/proc`, journald paths) and
   packaged as a static binary.
3. **End-to-end test against OpenSSH**, in CI on Linux, next to the scripted test server.

## Then

* Enrolment with a custom agent config path (the command already takes one; the screen does not).
* Background checks on Android with local notifications (no hosted push service).
* iOS build (needs macOS).
* Encrypted export and import of the vault, for moving to a new phone.
* Optional unlock with the platform keystore and biometrics, keeping the PIN or passphrase as the root.
* Agent: journald as a log source, Docker containers as services, configurable thresholds, HTTPS
  health checks.
* Windows: code signing and an installer.

## Hardening

* Fuzzing of the HTTP subset, the agentless parsers and the vault reader (cargo-fuzz).
* `cargo audit` and `npm audit` in CI (both were run by hand for 0.1.1; see VERIFICATION.md).
* Remove the temporary file that a crash during a vault write can leave beside the vault.
* Let only the agent's own user reach it (a Unix socket forwarded over SSH instead of a loopback
  port), so other local users on a server cannot keep its 32 connection slots busy.
* An outside security review before a 1.0.

## Not planned

* An interactive terminal, SFTP or port forwarding for the user: other apps do these well, and leaving
  them out keeps the SSH connection to the app's own commands.
* Password logins, imported private keys, accounts or cloud sync.
