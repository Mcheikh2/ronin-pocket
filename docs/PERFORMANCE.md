# Performance

Measured on 2026-12-25 from commit `00ce192`, release build, with
`node scripts/measure.mjs`. Machine: AMD Ryzen 9 7900X 12-Core Processor, 24 logical CPUs, 63 GiB RAM, Windows 11 Pro. One machine, one run of the script; treat
the numbers as a rough guide, not a benchmark. The phone builds have not been measured (they have
not been built).

| What | Result | How |
| --- | --- | --- |
| Cold start to the lock screen | median 570 ms (runs: 599, 570, 477 ms) | Process spawn until the PIN keypad is in the page, read over CDP (includes attaching the debugger). Fresh vault folder each run. |
| First contentful paint | median 0 ms | `performance.getEntriesByType("paint")` inside the page, from navigation start. |
| Vault creation | 99 ms | `vault_create` timed in the page: Argon2id (64 MiB, 3 passes, 1 lane) + XChaCha20-Poly1305 + atomic write. |
| Vault unlock | median 90 ms (runs: 92, 90, 88 ms) | `vault_unlock` timed in the page. |
| App memory, idle, 2 servers connected | 399.4 MiB working set over 7 processes (29.5 MiB in ronin-pocket.exe itself); 218 MiB private | Sum over the app's process tree (the app and its WebView2 processes) from `Win32_Process`, 10 s after the last action. |
| Refresh, agent through SSH | median 2 ms, p95 4 ms | 20 `server_refresh` calls on an open session: snapshot over a direct-tcpip channel to pocket-agent. |
| Refresh, agentless | median 2 ms, p95 2 ms | 20 `server_refresh` calls: health script + systemctl over SSH exec, answered by the scripted test server (a real server's `sleep 1` between CPU readings is not simulated). |
| Log line to screen | median 1204 ms (runs: 1521, 1201, 1194, 1212, 1204 ms) | A line appended to the agent's log until it appears in the LOGS pane; the app polls the agent every 1.5 s. |
| pocket-agent memory | 14.9 MiB working set (6.2 MiB private) before load, 15.1 MiB after | Sampling every second for over a minute with 2 checks, 1 log, 1 project. |
| pocket-agent snapshot throughput | 1245 req/s sequential (p50 0.73 ms, p95 1.25 ms); 1918 req/s with 8 in parallel (p95 6.26 ms) | `GET /v1/snapshot` (2877 bytes) from Node over loopback, a new TCP connection per request. |
| Binary sizes | ronin-pocket.exe 11.4 MiB, pocket-agent.exe 1.7 MiB | Release profile, symbols stripped. |

Raw numbers of the last run: `tests/.tmp/measure.json` (git-ignored).
