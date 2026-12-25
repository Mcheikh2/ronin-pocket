// Measures the release build on this machine and writes docs/PERFORMANCE.md (numbers + method).
// Everything runs against the test lab on 127.0.0.1 (scripted test server, local pocket-agent).
//
//   node scripts/measure.mjs [--profile release]
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { makeLab, ROOT, PORTS } from "../tests/e2e/lab.mjs";
import { launchApp, processTree } from "../tests/e2e/driver.mjs";
import * as f from "../tests/e2e/flow.mjs";

const profile = process.argv.includes("--profile") ? process.argv[process.argv.indexOf("--profile") + 1] : "release";
const CDP_PORT = 47267;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const pctl = (xs, p) => [...xs].sort((a, b) => a - b)[Math.min(xs.length - 1, Math.floor((xs.length * p) / 100))];
const mib = (b) => (b / 1024 / 1024).toFixed(1);
const out = { machine: `${os.cpus()[0].model.trim()}, ${os.cpus().length} logical CPUs, ${(os.totalmem() / 1024 ** 3).toFixed(0)} GiB RAM, ${os.version()}`, profile };

function agentRequest(pathname, token) {
  return new Promise((resolve, reject) => {
    const t = process.hrtime.bigint();
    const req = http.request({ host: "127.0.0.1", port: PORTS.agent, path: pathname, headers: { authorization: `Bearer ${token}`, connection: "close" }, agent: false }, (res) => {
      let n = 0;
      res.on("data", (d) => (n += d.length));
      res.on("end", () => resolve({ status: res.statusCode, bytes: n, ms: Number(process.hrtime.bigint() - t) / 1e6 }));
    });
    req.on("error", reject);
    req.end();
  });
}

const lab = makeLab("measure", { fresh: true, profile });
let app = null;
try {
  await lab.startAgent();
  const agentStarted = Date.now();
  await lab.startSsh();

  // 1. Cold start to an interactive lock screen, three launches with a fresh vault folder each.
  const starts = [];
  for (let i = 0; i < 3; i++) {
    const dir = path.join(lab.dir, `start-${i}`);
    const t0 = Date.now();
    const a = await launchApp({ port: CDP_PORT, dataDir: dir, size: "390x844", profile });
    await a.page.waitForSelector('[data-test="vault-lamp"]');
    const wall = Date.now() - t0;
    const inPage = await a.page.evaluate(() => {
      const nav = performance.getEntriesByType("navigation")[0];
      const first = performance.getEntriesByName("ronin:first-screen")[0];
      return { dcl: nav ? Math.round(nav.domContentLoadedEventEnd) : null, first: first ? Math.round(first.startTime) : null };
    });
    starts.push({ wall, ...inPage });
    await a.close();
  }
  out.startup = { runs: starts, median_wall_ms: median(starts.map((s) => s.wall)), median_first_screen_ms: median(starts.map((s) => s.first ?? 0)), median_dcl_ms: median(starts.map((s) => s.dcl ?? 0)) };

  // 2. Vault creation and unlock (Argon2id 64 MiB, 3 passes), timed inside the page.
  app = await launchApp({ port: CDP_PORT, dataDir: lab.appData, size: "390x844", profile });
  const page = app.page;
  await page.waitForSelector('[data-test="vault-lamp"]');
  const invoke = (cmd, args) =>
    page.evaluate(
      async ([cmd, args]) => {
        const t = performance.now();
        const r = await window.__TAURI_INTERNALS__.invoke(cmd, args);
        return { ms: performance.now() - t, r };
      },
      [cmd, args],
    );
  out.vault_create_ms = Math.round((await invoke("vault_create", { pin: f.PIN })).ms);
  await invoke("vault_lock", {});
  const unlocks = [];
  for (let i = 0; i < 3; i++) {
    unlocks.push(Math.round((await invoke("vault_unlock", { pin: f.PIN })).ms));
    await invoke("vault_lock", {});
  }
  out.vault_unlock_ms = { runs: unlocks, median: median(unlocks) };
  await page.reload();
  await f.unlock(page);

  // 3. Set up two lab servers through the UI, then idle and read the memory of the app's
  //    process tree (the app and its WebView2 processes).
  lab.authorize(await f.makeKey(page, "measure"));
  await f.addServer(page, { name: "pocket-demo", host: "127.0.0.1", port: PORTS.ssh, user: "demo", agentPort: PORTS.agent });
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
  await page.click('[data-test="trust"]');
  await page.waitForSelector('[data-test="enroll"]', { timeout: 20000 });
  await page.click('[data-test="enroll"]');
  await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("local test agent"), undefined, 20000);
  await f.addServer(page, { name: "fixture-web-01", host: "127.0.0.1", port: PORTS.ssh, user: "demo", logs: "api=/var/log/demo/api.log", units: "nginx api postgresql worker" });
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="readouts"]', { timeout: 20000 });
  await f.tab(page, "servers");
  await sleep(10000);
  const tree = processTree(app.pid);
  out.app_memory = {
    processes: tree.length,
    app_exe_working_set_mib: Number(mib(tree.find((p) => p.pid === app.pid)?.workingSet ?? 0)),
    tree_working_set_mib: Number(mib(tree.reduce((s, p) => s + p.workingSet, 0))),
    tree_private_mib: Number(mib(tree.reduce((s, p) => s + p.private, 0))),
  };

  // 4. Refresh round trips through SSH (the agent through a direct-tcpip channel; agentless runs
  //    the health script and systemctl), session already open.
  const ids = await page.evaluate(async () => (await window.__TAURI_INTERNALS__.invoke("overview")).servers.map((s) => [s.name, s.id]));
  for (const [name, id] of ids) {
    const times = [];
    for (let i = 0; i < 20; i++) times.push((await invoke("server_refresh", { id })).ms);
    out[`refresh_${name}_ms`] = { median: Math.round(median(times)), p95: Math.round(pctl(times, 95)) };
  }

  // 5. Log line latency: a line appended to the agent's log until it is on screen
  //    (the app polls the agent every 1.5 s).
  await f.tab(page, "logs");
  await page.click('[data-log-server="pocket-demo"]');
  await page.waitForSelector('[data-source="shop-api"][aria-pressed="true"]', { timeout: 15000 });
  await f.until(page, () => document.querySelectorAll('[data-test="logpane"] .ln').length > 5, undefined, 15000);
  const lat = [];
  for (let i = 0; i < 10; i++) {
    // A random pause first, so the lines do not fall at the same point of the 1.5 s poll each time.
    await sleep(Math.round(Math.random() * 1500));
    const marker = `latency-marker-${i}-${Date.now()}`;
    const t = Date.now();
    lab.appendLog(`${new Date().toISOString()} INFO shop-api ${marker} (test data)`);
    await f.until(page, (m) => document.querySelector('[data-test="logpane"]').textContent.includes(m), marker, 10000);
    lat.push(Date.now() - t);
  }
  out.log_line_latency_ms = { runs: lat, median: median(lat) };
  await app.close();
  app = null;

  // 6. The agent on its own: memory after a minute of sampling every second, and request
  //    throughput over loopback (one TCP connection per request, as the agent closes each).
  const token = fs.readFileSync(lab.agentToken, "utf8").trim();
  const agentTree = processTree(lab.agent.pid);
  out.agent_memory_mib = {
    running_secs: Math.round((Date.now() - agentStarted) / 1000),
    working_set: Number(mib(agentTree[0]?.workingSet ?? 0)),
    private: Number(mib(agentTree[0]?.private ?? 0)),
  };
  const seq = [];
  const t0 = Date.now();
  for (let i = 0; i < 300; i++) seq.push((await agentRequest("/v1/snapshot", token)).ms);
  const seqSecs = (Date.now() - t0) / 1000;
  const t1 = Date.now();
  let done = 0;
  const conc = [];
  await Promise.all(
    Array.from({ length: 8 }, async () => {
      while (done < 800) {
        done++;
        conc.push((await agentRequest("/v1/snapshot", token)).ms);
      }
    }),
  );
  const concSecs = (Date.now() - t1) / 1000;
  const size = (await agentRequest("/v1/snapshot", token)).bytes;
  out.agent_snapshot = {
    response_bytes: size,
    sequential: { requests: seq.length, per_second: Math.round(seq.length / seqSecs), p50_ms: Number(median(seq).toFixed(2)), p95_ms: Number(pctl(seq, 95).toFixed(2)) },
    eight_parallel: { requests: conc.length, per_second: Math.round(conc.length / concSecs), p50_ms: Number(median(conc).toFixed(2)), p95_ms: Number(pctl(conc, 95).toFixed(2)) },
  };
  const agentAfter = processTree(lab.agent.pid);
  out.agent_memory_after_load_mib = { working_set: Number(mib(agentAfter[0]?.workingSet ?? 0)) };
  const sizes = {};
  for (const [name, rel] of [
    ["ronin-pocket.exe", `target/${profile}/ronin-pocket.exe`],
    ["pocket-agent.exe", `target/${profile}/pocket-agent.exe`],
  ]) {
    const p = path.join(ROOT, rel);
    if (fs.existsSync(p)) sizes[name] = Number(mib(fs.statSync(p).size));
  }
  out.binary_mib = sizes;
} finally {
  if (app) await app.close().catch(() => undefined);
  await lab.stopAll();
}

const commit = (() => {
  try {
    return execFileSync("git", ["rev-parse", "--short", "HEAD"], { cwd: ROOT, encoding: "utf8" }).trim();
  } catch {
    return "unknown";
  }
})();
fs.mkdirSync(path.join(ROOT, "tests", ".tmp"), { recursive: true });
fs.writeFileSync(path.join(ROOT, "tests", ".tmp", "measure.json"), JSON.stringify(out, null, 2));
const md = `# Performance

Measured on ${new Date().toISOString().slice(0, 10)} from commit \`${commit}\`, ${profile} build, with
\`node scripts/measure.mjs\`. Machine: ${out.machine}. One machine, one run of the script; treat
the numbers as a rough guide, not a benchmark. The phone builds have not been measured (they have
not been built).

| What | Result | How |
| --- | --- | --- |
| Cold start to the lock screen | median ${out.startup.median_wall_ms} ms (runs: ${out.startup.runs.map((s) => s.wall).join(", ")} ms) | Process spawn until the PIN keypad is in the page, read over CDP (includes attaching the debugger). Fresh vault folder each run. |
| First screen drawn | median ${out.startup.median_first_screen_ms} ms after navigation start (DOMContentLoaded at ${out.startup.median_dcl_ms} ms) | The app sets a \`ronin:first-screen\` performance mark once the lock screen is rendered; read from the page. |
| Vault creation | ${out.vault_create_ms} ms | \`vault_create\` timed in the page: Argon2id (64 MiB, 3 passes, 1 lane) + XChaCha20-Poly1305 + atomic write. |
| Vault unlock | median ${out.vault_unlock_ms.median} ms (runs: ${out.vault_unlock_ms.runs.join(", ")} ms) | \`vault_unlock\` timed in the page. |
| App memory, idle, 2 servers connected | ${out.app_memory.tree_working_set_mib} MiB working set over ${out.app_memory.processes} processes (${out.app_memory.app_exe_working_set_mib} MiB in ronin-pocket.exe itself); ${out.app_memory.tree_private_mib} MiB private | Sum over the app's process tree (the app and its WebView2 processes) from \`Win32_Process\`, 10 s after the last action. |
| Refresh, agent through SSH | median ${out["refresh_pocket-demo_ms"]?.median} ms, p95 ${out["refresh_pocket-demo_ms"]?.p95} ms | 20 \`server_refresh\` calls on an open session: snapshot over a direct-tcpip channel to pocket-agent. |
| Refresh, agentless | median ${out["refresh_fixture-web-01_ms"]?.median} ms, p95 ${out["refresh_fixture-web-01_ms"]?.p95} ms | 20 \`server_refresh\` calls: health script + systemctl over SSH exec, answered by the scripted test server (a real server's \`sleep 1\` between CPU readings is not simulated). |
| Log line to screen | median ${out.log_line_latency_ms.median} ms, max ${Math.max(...out.log_line_latency_ms.runs)} ms over ${out.log_line_latency_ms.runs.length} lines | A line appended to the agent's log until it appears in the LOGS pane, after a random pause; the app asks the agent for new lines every 1.5 s. |
| pocket-agent memory | ${out.agent_memory_mib.working_set} MiB working set (${out.agent_memory_mib.private} MiB private) before load, ${out.agent_memory_after_load_mib.working_set} MiB after | Read from \`Win32_Process\` after the agent had run ${out.agent_memory_mib.running_secs} s (sampling once a second, 2 service checks every 5 s, 1 log, 1 project; the app had been polling it), and again after the throughput test below. |
| pocket-agent snapshot throughput | ${out.agent_snapshot.sequential.per_second} req/s sequential (p50 ${out.agent_snapshot.sequential.p50_ms} ms, p95 ${out.agent_snapshot.sequential.p95_ms} ms); ${out.agent_snapshot.eight_parallel.per_second} req/s with 8 in parallel (p95 ${out.agent_snapshot.eight_parallel.p95_ms} ms) | \`GET /v1/snapshot\` (${out.agent_snapshot.response_bytes} bytes) from Node over loopback, a new TCP connection per request. |
| Binary sizes | ${Object.entries(out.binary_mib).map(([k, v]) => `${k} ${v} MiB`).join(", ")} | Release profile, symbols stripped. |

The script also writes the raw numbers to \`tests/.tmp/measure.json\` (git-ignored and not kept; run the
script again to get them).
`;
fs.writeFileSync(path.join(ROOT, "docs", "PERFORMANCE.md"), md);
console.log(JSON.stringify(out, null, 2));
