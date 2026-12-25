# Performance

Measured on 2026-12-25 from commit `73fac9d`, release build, with
`node scripts/measure.mjs`. Machine: AMD Ryzen 9 7900X 12-Core Processor, 24 logical CPUs, 63 GiB RAM, Windows 11 Pro. One machine, one run of the script; treat
the numbers as a rough guide, not a benchmark. The phone builds have not been measured (they have
not been built).

| What | Result | How |
| --- | --- | --- |
| Cold start to the lock screen | median 478 ms (runs: 636, 462, 478 ms) | Process spawn until the PIN keypad is in the page, read over CDP (includes attaching the debugger). Fresh vault folder each run. |
| First screen drawn | median 31 ms after navigation start (DOMContentLoaded at 26 ms) | The app sets a `ronin:first-screen` performance mark once the lock screen is rendered; read from the page. |
| Vault creation | 87 ms | `vault_create` timed in the page: Argon2id (64 MiB, 3 passes, 1 lane) + XChaCha20-Poly1305 + atomic write. |
| Vault unlock | median 83 ms (runs: 83, 82, 84 ms) | `vault_unlock` timed in the page. |
| App memory, idle, 2 servers connected | 398.3 MiB working set over 7 processes (29.6 MiB in ronin-pocket.exe itself); 214.7 MiB private | Sum over the app's process tree (the app and its WebView2 processes) from `Win32_Process`, 10 s after the last action. |
| Refresh, agent through SSH | median 3 ms, p95 4 ms | 20 `server_refresh` calls on an open session: snapshot over a direct-tcpip channel to pocket-agent. |
| Refresh, agentless | median 2 ms, p95 3 ms | 20 `server_refresh` calls: health script + systemctl over SSH exec, answered by the scripted test server (a real server's `sleep 1` between CPU readings is not simulated). |
| Log line to screen | median 660 ms, max 1210 ms over 10 lines | A line appended to the agent's log until it appears in the LOGS pane, after a random pause; the app asks the agent for new lines every 1.5 s. |
| pocket-agent memory | 14.9 MiB working set (6.4 MiB private) before load, 15.1 MiB after | Read from `Win32_Process` after the agent had run 33 s (sampling once a second, 2 service checks every 5 s, 1 log, 1 project; the app had been polling it), and again after the throughput test below. |
| pocket-agent snapshot throughput | 1500 req/s sequential (p50 0.58 ms, p95 1.16 ms); 2057 req/s with 8 in parallel (p95 5.49 ms) | `GET /v1/snapshot` (3292 bytes) from Node over loopback, a new TCP connection per request. |
| Binary sizes | ronin-pocket.exe 11.4 MiB, pocket-agent.exe 1.7 MiB | Release profile, symbols stripped. |

The script also writes the raw numbers to `tests/.tmp/measure.json` (git-ignored and not kept; run the
script again to get them).
