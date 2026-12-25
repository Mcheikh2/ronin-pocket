# Security

Ronin Pocket holds SSH keys that can log in to your servers. This page says what it protects, what it
does not, and which test checks each claim. Version 0.1.1 is alpha software and has not had an outside
security review.

## Reporting a problem

Please do not put details of a vulnerability in a public issue. Use the repository's private
vulnerability reporting (Security tab, "Report a vulnerability") if it is enabled; otherwise open an
issue titled "security contact" with no details, and a maintainer will arrange a private channel.
Only the latest 0.1.x version gets fixes.

## What is being protected

* The SSH private keys (ed25519, made by the app) and the agent tokens: whoever has them can log in to
  your servers or read their status.
* The host-key pins: if they could be changed or bypassed, someone in the network path could stand in
  for your server.
* Your servers: the app must not become a way to run arbitrary commands there, and the agent must not
  open anything to the network.

## Threat model

| Who | Can do | Ronin Pocket's answer |
| --- | --- | --- |
| Someone in the network path (coffee-shop Wi-Fi, a hostile router) | Read and change traffic, impersonate a server | SSH with the host key pinned on first contact after you confirm the fingerprint; any other key blocks the connection before login. |
| A malicious or compromised server | Send any bytes in answers, logs, agent responses and deploy events; refuse or stall | Bounded parsers, hostile text made visible and never interpreted, timeouts; the server cannot make the app run anything. It can still report false numbers about itself. |
| Another user on the server | Reach the agent's loopback port | Every agent route needs the 256-bit token; no route runs anything on request. |
| Someone with a copy of the vault file | Guess the PIN offline | Argon2id makes each guess cost about 0.1 s and 64 MiB on a desktop CPU. A 6-digit PIN does **not** hold out long against this; see below. |
| Someone holding the unlocked phone | Use the app | Auto-lock (default 5 minutes), lock on close, unlock throttle in the app. |
| Malware running as you on the device | Read memory, record the PIN, read files | Not defended against. |

## Boundaries and the tests that check them

Test names are Rust tests (`cargo test --workspace`) unless marked UI e2e (`tests/e2e/ui-e2e.mjs`).

### 1. Host-key pinning (network to app)

* First contact stops before authentication and shows the SHA-256 fingerprint; the key is pinned only
  if the fingerprint you confirmed equals the one the server presented.
  `hostkey::first_contact_is_unknown_then_trusted_after_pinning`, `cannot_pin_a_key_the_user_did_not_see`;
  SSH e2e steps 1 and 2; UI e2e "first contact stops at the host key".
* A different key, a different algorithm or the same fingerprint text over another key body is a
  mismatch, and the connection stops before login. There is no "connect anyway".
  `a_changed_key_is_a_mismatch`, `same_fingerprint_text_with_another_key_body_is_still_a_mismatch`,
  `cannot_pin_over_an_existing_pin_without_forgetting`; SSH e2e step 9; UI e2e "a changed host key
  blocks the connection; guarded forget; re-verify".
* Pins are per host and port. `pins_are_per_port`.
* Host certificates are refused, not trusted through a CA. (Handled in `ssh.rs`; no test server
  presents a certificate, so this path is **not exercised by a test**.)

### 2. Logging in (app to server)

* Public-key authentication only, with ed25519 keys made by the app; password and
  keyboard-interactive methods are never attempted. A key the server does not know fails cleanly.
  `keys::generates_an_ed25519_key_that_loads_back`, `two_keys_differ`, `refuses_bad_labels_and_garbage_keys`;
  SSH e2e step 8.
* Only the public half of a key is ever shown or copied; private keys never leave the vault and are
  kept out of debug output. `store::debug_output_never_shows_private_keys`; UI e2e "make an ed25519
  key; only the public half is shown".

### 3. Commands the app runs on a server

* The app runs a fixed set of commands: the health script, `systemctl is-active -- <unit>`,
  `tail -n N -F -- '<path>'`, `pocket-agent token [--config '<path>']`. Host names, user names, log
  paths and unit names are checked against strict patterns when a server is saved, and paths are
  single-quoted for the shell.
  `store::refuses_hosts_users_and_paths_that_could_inject`, `agentless::quoting_survives_hostile_paths`,
  `systemctl_command_and_answers`, `testserver::tail_commands_round_trip_through_the_quoting`.
* A command outside the test server's script fails visibly. SSH e2e step 4.
* `direct-tcpip` channels go only to the agent port configured for that server, on the server's own
  127.0.0.1. Agent e2e: a channel to another port is refused (by the test server's allow-list).

### 4. Text from servers (server to app)

* Parsers bound every length and count and degrade instead of failing on partial output; non-Linux
  output is an error, not garbage numbers; numbers near 2^64 saturate instead of overflowing.
  `agentless::partial_output_degrades_instead_of_failing`, `non_linux_output_is_an_error`,
  `small_parsers_reject_garbage`, `meminfo_without_memavailable_uses_the_old_estimate`,
  `huge_numbers_saturate_instead_of_overflowing`.
* Control and bidirectional characters (ANSI escapes, U+202E and the like) are shown as `\u{...}`,
  never passed through. `validate::make_visible_shows_hidden_characters`,
  `agentless::hostile_text_is_made_visible_and_clipped`, `hostile_mount_names_are_made_visible`,
  `agent_client::request_shows_server_errors_safely`;
  UI e2e "logs over the agent: ... hostile text stays text" (an ANSI colour code, U+202E and
  `<img src=x onerror=...>` in a log line arrive as visible text, and no element is created).
* The same holds for everything else an agent sends, because a modified agent on a compromised server
  is not bound by the agent's own input rules: every text of a snapshot (host name, OS, disks,
  services, projects, the agent's label) and of deploy events is made visible and clipped, log names
  that are not plain names are dropped, and decoding errors (which quote the bad value) are made
  visible. `agent_client::hostile_agent_text_is_made_visible_and_clipped`. (Added in the review of
  2026-12-25: before it, only log lines and error bodies from the agent were cleaned.)
* Agent responses are limited to 4 MiB and strict HTTP framing (no chunked encoding, one
  Content-Length); a silent agent times out. `http::refuses_chunked_and_duplicate_lengths`,
  `refuses_oversized_messages`, `reports_truncated_messages`, `response_needs_a_length_and_a_valid_status`,
  `agent_client::a_silent_agent_times_out`.
* The interface builds every element with `textContent`; there is no `innerHTML` in the code, and the
  content security policy only allows the app's own scripts, styles and fonts.

### 5. The agent

* It listens on a loopback address only; any other address is refused before it starts.
  `config::refuses_non_loopback_listen`; agent e2e (a config with `0.0.0.0` exits with an error).
* Every route needs the token, compared in constant time; a missing, wrong or truncated token gets
  401, over TCP and through SSH. The scheme name `Bearer` is matched in any case and may be followed
  by more than one space (RFC 9110, RFC 6750; since 0.1.1); the token itself must match exactly.
  `token::authorization_header_rules`; agent e2e "every route needs the token" and the wrong token
  through the tunnel.
* Requests are limited: 8 KiB of headers, 16 KiB of body (413 beyond), 5 s to send a request, 32
  connections at once. Malformed requests, a TLS hello, path traversal (`..%2F`), unknown routes such as
  `/v1/shell`, wrong methods, unknown JSON fields and bad cursors are refused.
  `http::refuses_bad_request_lines_and_paths`; agent e2e "refusals".
* When accepting a connection fails for a reason other than that one connection (for example, no file
  handles left), the agent waits 50 ms, doubling to 1 s, before it tries again, and logs one line per
  run of failures; it used to retry at once and keep a core busy (since 0.1.1).
  `server::tests::a_failing_accept_is_retried_after_a_pause_not_in_a_tight_loop`,
  `pauses_grow_to_a_second_and_connection_errors_retry_at_once`.
* Logs are read by the names in the agent's config only, never by a path from the request; reading is
  bounded per request and copes with truncated or replaced files. `logs::*` tests.
* The deploy journal, spool and config survive damaged input: cut-off or out-of-order lines are dropped,
  bad spool files removed, unknown config fields refused, `init` never overwrites.
  `deploys::a_cut_off_last_line_is_dropped_and_the_next_write_is_clean`,
  `damaged_and_out_of_order_lines_are_dropped`, `spool_is_ingested_in_order_and_bad_files_removed`,
  `config::refuses_bad_entries`; agent e2e "init ... never overwrites".
* The token file is created with mode 600 on Unix, and the agent warns if others can read it.
  (The mode is set and checked only on Unix; the Unix build has **not been run** here.)

### 6. The vault at rest

* Argon2id (64 MiB, 3 passes, 1 lane) derives a key from the PIN or passphrase; XChaCha20-Poly1305
  seals the data with a new random nonce for every write; the header is authenticated.
  `vault::create_then_open_round_trips`, `standard_kdf_round_trips`, `each_save_uses_a_new_nonce`.
* Any changed byte, a truncated or extended file, a foreign file, a newer format or schema, KDF
  settings outside the floor (19 MiB, 2 passes) and the ceiling (256 MiB, 8 passes, 4 lanes), and
  decrypted data of the wrong shape are refused with a message, never a crash or a silent fallback.
  Up to 0.1.0 the ceiling was 1 GiB, 16 passes, 8 lanes: a crafted vault inside it made one unlock try
  take 9.5 s and 1 GiB of memory (`tests/review/vault-cases.mjs`), enough to get an app killed on a
  phone. `settings_that_would_cost_a_phone_too_much_are_refused_before_any_work`, `every_flipped_byte_is_detected`,
  `truncated_and_extended_files_are_damaged`, `foreign_and_newer_files_are_named`,
  `hostile_kdf_settings_are_refused_before_any_work`, `weak_kdf_is_refused_by_the_app_path`,
  `decrypted_contents_of_the_wrong_type_are_damaged_not_a_crash`, `newer_schema_inside_is_refused`.
* Writes are atomic: an interrupted write leaves the old vault. `interrupted_write_keeps_the_old_vault`,
  `atomic_write_leaves_no_temporary_files`, `create_refuses_to_overwrite`; app
  `a_failed_edit_leaves_the_vault_unchanged`. A process killed while it writes leaves one whole
  version: `fsutil::a_writer_killed_at_any_moment_leaves_the_old_or_the_new_file` kills a writer 16
  times (each kill landed while the temporary file was being written) and reads the file while it
  runs. A power cut is **not tested**: that needs a machine whose power can be cut. A kill can leave
  the temporary file (`.pocket.vault.<numbers>.tmp`, encrypted like the vault) beside the vault;
  nothing removes it yet.
* PINs and passphrases are 6 to 64 characters, without spaces at either end or control characters.
  `pins_that_are_too_short_or_padded_are_refused`, `change_pin_needs_the_old_pin_and_takes_effect`;
  UI e2e "a short PIN is refused".

### 7. The unlocked app

* Unlock throttle: five tries, then waits of 30 s doubling to 15 min, kept on disk and resistant to a
  clock moved backwards. `throttle::five_free_attempts_then_doubling_delays_capped`,
  `wait_counts_down_and_resists_clock_rewind`; app `create_lock_unlock_and_throttle`; UI e2e "a wrong
  PIN is counted". A wrong old PIN in CHANGE PIN counts against the same throttle, so that form is no
  faster way to try PINs. app `change_pin_counts_wrong_old_pins`.
* Locking drops the decrypted vault and the key, closes every SSH session and stops every log tail;
  auto-lock follows user input only (background refreshes do not keep the app open).
  app `auto_lock_drops_the_vault`, `auto_lock_decision`; UI e2e "lock: secrets dropped" and
  "auto-lock after inactivity".
* The webview can call 25 named commands and nothing else: no Tauri plugins (no shell, file system,
  HTTP, clipboard or opener) are enabled. (Configuration in `src-tauri/capabilities/main.json`; checked
  by `tauri-build` when the app is built.)
* `RONIN_POCKET_AUTO_LOCK_SECONDS` can only shorten the auto-lock. app `auto_lock_decision`.

## What is not protected

* **A stolen vault file and a short PIN.** The throttle lives in the app; someone with a copy of
  `pocket.vault` can guess offline. One unlock took 82-84 ms on the 24-thread desktop used for this
  build (docs/PERFORMANCE.md), so trying all one million 6-digit PINs takes roughly 23 CPU-hours:
  about an hour if all 24 threads guess at once (an estimate from that figure, not measured). Use a passphrase (USE PASSPHRASE on the first screen) if the device could be
  taken or backed up somewhere you do not control. Deleting `unlock-throttle.json` also resets the
  in-app throttle; that is no worse than the offline attack.
* **The first fingerprint.** Trust on first use protects later connections only. Compare the
  fingerprint with the server's own (`ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub` through a
  console you trust) before pressing TRUST.
* **A compromised server or agent.** It can report false health, logs and deploys. It cannot reach your
  other servers through the app or make the app run anything.
* **Anyone who can read the agent's token on the server** can read the status API and record deploy
  events. Keep the token file mode 600 and run the agent as the login user only.
* **Other local users on the server** can open the agent's 32 connection slots again and again (each
  is cut after 5 s) and so keep the app from reaching it. They cannot read anything without the token.
  (Seen in the review's `tests/review/agent-probe.mjs`: the 33rd connection is reset at once, and the
  agent answers again as soon as slots are free.)
* **Malware or a debugger on the device.** It can read process memory while the vault is unlocked, the
  webview's copy of what is on screen, or the PIN as you type it. In particular, anyone who can set
  environment variables for your account can open the webview to debugging
  (`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, which is how the tests drive the app); treat that as a
  compromised account.
* **Memory after locking.** The vault key, the decrypted vault bytes, private keys and agent tokens are
  zeroized when dropped. Short-lived copies are not guaranteed to be wiped (a token as it arrives over
  SSH or is pasted), non-secret data such as server names is not wiped, and strings the interface
  displayed or the PIN typed into the webview stay in the webview's memory until garbage collection.
* **Supply chain.** Dependencies come from crates.io and npm, pinned by `Cargo.lock` and
  `package-lock.json`. For 0.1.1 (2026-12-26), `cargo audit` 0.23.0 with the RustSec database of
  2026-12-24 found 0 vulnerabilities and 0 warnings in the 464 crates of `Cargo.lock`, and `npm audit`
  found 0 vulnerabilities ([docs/cargo-audit.txt](docs/cargo-audit.txt)). Neither runs in CI yet, so a
  later advisory is only found by running them again.
* **Unsigned binaries.** The Windows executables are not code-signed; check them against
  `SHA256SUMS.txt` from the release folder.

## The test server

`pocket-testserver` is a scripted SSH server for tests and demos. It checks keys against its own
`authorized_keys` file but is not hardened for exposure: every script in this repository binds it to
127.0.0.1. Do not run it on a public address.
