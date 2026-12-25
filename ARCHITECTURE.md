# Architecture

Ronin Pocket has three programs and one shared core:

* **the app** (`src-tauri/` + `src/`): a Tauri 2 application. The interface is TypeScript without a
  framework in the platform webview (WebView2 on Windows; Android System WebView once the Android
  build exists). Everything that touches a secret, the network or the disk is Rust.
* **pocket-agent** (`crates/pocket-agent`): a small daemon for the server. It samples the machine,
  runs service checks, keeps a deploy journal and serves a token-protected HTTP API on a loopback
  address only.
* **pocket-testserver** (`crates/pocket-testserver`): a scripted russh SSH server for tests and
  demos. It is not a real shell: it answers a fixed list of commands with canned or generated output,
  forwards `direct-tcpip` only to allowed loopback ports, and labels everything it reports as test data.

```mermaid
flowchart LR
  subgraph phone["Ronin Pocket (one window)"]
    UI["Interface<br/>src/ (TypeScript, no innerHTML)"]
    CMD["Tauri commands<br/>src-tauri/src/commands.rs"]
    APP["App state<br/>src-tauri/src/app.rs"]
    CORE["pocket-core<br/>vault, pins, ssh, parsers, agent client"]
    UI -- "invoke + Channel" --> CMD --> APP --> CORE
  end
  subgraph server["Your server"]
    SSHD["sshd"]
    SH["sh: /proc, df,<br/>systemctl, tail -F"]
    AG["pocket-agent<br/>127.0.0.1:47261"]
    J[("deploy journal<br/>+ spool")]
    SSHD --> SH
    SSHD -- "direct-tcpip" --> AG
    AG --- J
    CI["deploy script / CI"] -- "pocket-agent notify deploy" --> AG
  end
  CORE == "SSH, host key pinned,<br/>ed25519 key from the vault" ==> SSHD
```

## Crates

| Crate | Kind | Holds |
| --- | --- | --- |
| `pocket-proto` | library | The agent API types (`api.rs`), input rules shared by app and agent (`validate.rs`, including `make_visible` for control and bidirectional characters), a strict HTTP/1.1 subset with size limits (`http.rs`), log-level classification (`logtext.rs`), atomic file replacement (`fsutil.rs`). |
| `pocket-core` | library | The vault (`vault.rs`) and its contents (`store.rs`), host-key pinning (`hostkey.rs`), ed25519 key generation (`keys.rs`), the russh client (`ssh.rs`), commands and parsers for servers without the agent (`agentless.rs`), the agent client over a `direct-tcpip` channel (`agent_client.rs`), refresh and log following (`monitor.rs`), the unlock throttle (`throttle.rs`). |
| `pocket-agent` | binary | `init`, `serve`, `notify deploy`, `token`, `check`. Config (`config.rs`), token (`token.rs`), machine readings through sysinfo (`collect.rs`), service checks (`checks.rs`), deploy journal and spool (`deploys.rs`), log cursors (`logs.rs`), the HTTP server (`server.rs`). |
| `pocket-testserver` | library + binary | The scripted SSH server used by the Rust end-to-end tests, the UI end-to-end test, the screenshots and `npm run try-lab`. |
| `ronin-pocket` (`src-tauri`) | library + binary | `App` (state, sessions, locking, the deploy feed), 25 commands, the window. |

The app and the agent share `pocket-proto`, so the JSON both sides speak is one set of Rust types; the
frontend mirrors them in `src/lib/types.ts`.

## The app

### State and locking

`App` (in `src-tauri/src/app.rs`) owns the unlocked vault, the open SSH sessions (one per server, behind
a per-server async mutex so two refreshes never race on one connection), pending host keys waiting for
the user's decision, the deploy feed and the running log tails.

* **Locked** means no vault in memory: locking drops the decrypted data and the key (zeroized), closes
  every SSH session, stops every log tail and clears the feed. A generation counter makes any command
  that was already running when the lock happened discard its result.
* **Auto-lock**: the interface reports user input with `touch` (at most every 10 s); a background task
  checks every 2 s and locks after the configured idle time. Background refreshes do not count as
  input. Closing the window also locks.
* **Unlock throttle**: five wrong PINs, then a wait that doubles from 30 s up to 15 min, stored in
  `unlock-throttle.json` next to the vault so restarting the app does not reset it, and checked against
  a clock that moved backwards.
* **Writes** go through `App::write`, which applies a change to a copy of the vault data, seals and
  writes it atomically, and keeps the old data in memory if anything fails.

### Commands

The webview can call 25 commands and nothing else: `build.rs` declares them in the app manifest and
`capabilities/main.json` grants each one by name to the main window. No Tauri plugins are enabled (no
shell, file system, HTTP, clipboard or opener plugins). Commands take plain values, return plain JSON,
and fail with `{ code, message }` (`error.rs`); `locked` sends the interface back to the lock screen.
Log lines stream through a `tauri::ipc::Channel`, one per tail.

### Connecting

1. `server_connect` opens TCP and starts SSH. russh calls `check_server_key`; `ssh.rs` compares the
   presented key with the pins in the vault:
   * no pin for this host and port: the handshake stops, the key goes to `pending`, and the interface
     shows the fingerprint (`Link::UnknownHost`);
   * the pinned key: continue;
   * anything else (another key, another algorithm, a certificate): the handshake stops with
     `Link::Mismatch` or `Link::Certificate`. Nothing is sent to the server.
2. `hostkey_trust(id, fingerprint)` pins the pending key only if the fingerprint the user saw equals
   the pending one, then connects again.
3. Authentication: public key only, with the server's ed25519 key from the vault. Password and
   keyboard-interactive are never tried.
4. `hostkey_forget` needs the exact pinned fingerprint and drops the sessions of every server at that
   address; the next connection is a first contact again.

### Refreshing

`monitor::refresh` takes one session:

* with an enrolled agent: `GET /v1/snapshot` (health, history, services, projects, latest deploy
  number) and, if there are newer deploys, `GET /v1/deploys?after=N`, both through a `direct-tcpip`
  channel to the agent's loopback port;
* without one (or if the agent fails): one `exec` of a fixed shell script that prints the host name,
  `uname -sr`, `/proc/uptime`, `/proc/loadavg`, the CPU count, `/proc/meminfo`, the first line of
  `/proc/stat` twice a second apart and `df -P -k`, parsed by `agentless.rs`, and
  `systemctl is-active` for the configured units.

Text from a server is never trusted: parsers bound every length and count, and any text shown is passed
through `make_visible`, which turns control and bidirectional characters into `\u{...}`.

The interface refreshes every server at the configured interval while unlocked and on pull-to-refresh.
The deploy feed remembers the last event number per server; a lower number than before means the
journal was reset and the feed starts over for that server.

### Logs

`log_follow` starts a task that sends `TailEvent`s (lines, notices, the end) to a channel:

* through the agent: `GET /v1/logs/<name>?lines=N`, then every 1.5 s `GET /v1/logs/<name>?cursor=C`
  for what was appended (the agent detects truncation and replacement of the file);
* over SSH: `tail -n N -F -- '<path>'` with the path from the server's settings, shell-quoted and
  checked against a strict pattern when it was saved.

The interface keeps at most 2000 lines, builds each line with `textContent`, and stops the tail when
you leave the LOGS tab, lock, or the window goes away.

### Interface

`src/main.ts` holds the shell (top bar with master caution and master warning, banner, screen, tab
bar, toast) and the store; each tab is a module in `src/screens/`. `src/lib/dom.ts` builds elements with
`textContent` and attributes only; there is no `innerHTML` anywhere, and the content security policy
allows scripts, styles and fonts from the app itself only. Annunciator logic (which lamp is lit and in
which colour) is a pure module (`src/lib/annunciator.ts`) with unit tests, as are pull-to-refresh
(`pull.ts`) and formatting (`format.ts`).

Art direction: an aircraft annunciator panel. Black ground, white text, B612 and B612 Mono (fonts
designed for cockpit displays), green only for a confirmed good state, amber for caution, red for
warning, lamps dark when there is nothing to say. No gradients, glows or rounded cards. Night is the
default theme; a day theme keeps the same rules on a light ground.

## The vault

One file, `pocket.vault`, holds the private keys, the agent tokens, the host-key pins, the servers and
the settings:

```text
offset size  field
     0    8  magic "RPVAULT\0"
     8    2  format version (1)
    10    1  KDF id (1 = Argon2id v1.3)
    11    1  reserved (0)
    12    4  Argon2 memory cost, KiB      (65536)
    16    4  Argon2 time cost             (3)
    20    4  Argon2 parallelism           (1)
    24   16  salt
    40   24  XChaCha20-Poly1305 nonce (new for every write)
    64    4  ciphertext length
    68    n  ciphertext + 16-byte tag
```

The 68 header bytes are the associated data of the AEAD, so changing them (for example to weaker KDF
settings) makes decryption fail. KDF settings below a floor (19 MiB, 2 passes) or above a ceiling
(256 MiB, 8 passes, 4 lanes) are refused before any work is done. The plaintext is JSON with its own schema version; a newer format or schema is refused
with a message instead of being misread. Writes go to a temporary file in the same folder, are flushed
and renamed over the old file.

## The agent

* Listens on a loopback address only; the config is refused otherwise.
* Every route needs `Authorization: Bearer <token>` (the scheme name in any case); the token is 32
  random bytes as hex, compared in constant time, in a file the agent warns about if others can read it.
* Routes: `GET /v1/snapshot`, `/v1/health`, `/v1/history`, `/v1/services`, `/v1/projects`,
  `GET` and `POST /v1/deploys`, `GET /v1/logs` and `GET /v1/logs/<name>`. Logs are addressed by the
  names in the config, never by path.
* At most 32 connections at once, 5 s to send a request, 8 KiB of headers, 16 KiB of body, one request
  per connection. If accepting fails for a reason other than one connection's (no file handles left,
  for example), it waits 50 ms, doubling to 1 s, before it tries again.
* Deploy events are appended to `deploys.jsonl` in its data folder; a cut-off last line is dropped on
  start. `notify deploy` posts to the agent, or writes the event to `spool/` if the agent is down; the
  agent records spooled events in order when it starts and every few seconds.

## Tests and the lab

Every test talks to programs it starts on 127.0.0.1, in this project's port block (47260-47269), with
keys and data generated into git-ignored folders (`.scratch/`, `tests/.tmp/`):

| Port | Used by |
| --- | --- |
| 47260 | Vite dev server (`npm run tauri dev`) |
| 47261 | pocket-agent in the lab (UI test, screenshots, try-lab) |
| 47262 | test server in the lab |
| 47263 | test server in the SSH end-to-end test |
| 47264, 47265 | agent and test server in the agent end-to-end test |
| 47266, 47267 | WebView2 debugging port for the UI test, and for screenshots and measurements |
| 47268 | a TCP listener the agent end-to-end test checks |
| 47269 | never listened on: the unreachable server |

The UI end-to-end test starts the real executable with `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` set to
open a debugging port, attaches playwright-core over the Chrome DevTools Protocol, and drives the
interface like a user. The app itself has no debugging switch.

Decisions and the reasons for them are in [docs/DECISIONS.md](docs/DECISIONS.md).
