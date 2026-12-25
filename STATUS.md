# Ronin Pocket: status

Started 2026-12-25 by the RONIN Labs build agent for S12.

## Plan

1. Research competitors and open-source SSH and monitoring clients (research/ronin-pocket.md).
2. Rust core (`crates/pocket-core`): encrypted vault (Argon2id key from a PIN, ChaCha20-Poly1305),
   host-key pinning (trust on first use, a mismatch blocks), russh client, parsers for health output.
3. A russh test server (`crates/pocket-testserver`) on 127.0.0.1 with throwaway keys and a scripted shell.
4. `pocket-agent`: a token-authenticated status API (CPU, memory, disk, services, logs, deploys),
   reached through an SSH direct-tcpip channel; `pocket-agent notify deploy ...` records deploy events.
5. Tauri 2 app with a phone-sized UI in the art direction of a cockpit annunciator panel.
6. Tests: unit, SSH end to end, agent end to end, UI end to end at 390x844 and 412x915.
7. Screenshots, open-source package, release build into builds/ronin-pocket/.

## Done

- Folder, git repository, manifest; research/ronin-pocket.md.
- crates/pocket-proto: API types, input rules, strict HTTP/1.1 subset, atomic writes (14 unit tests).
- crates/pocket-core: vault, store, host-key pinning, ed25519 keys, russh client, agentless parsers,
  agent client, monitor, unlock throttle (54 unit tests).
- crates/pocket-testserver: scripted russh test server + SSH end-to-end test (passes).
- crates/pocket-agent: status API, deploy journal + spool, log cursors, service checks (25 unit tests)
  + agent end-to-end test through the SSH tunnel (passes).

## Next

- Tauri 2 app (src-tauri) and the phone-sized frontend (src/).
- UI end-to-end test over CDP at 390x844 and 412x915; screenshots; docs; release build.
