// Review check (2026-12-25): a fake pocket-agent that answers with control and bidirectional
// characters in every text field, reached by the real app through the scripted SSH test server,
// as a modified agent on a compromised server would be. It counts raw control and bidirectional
// characters in the rendered page (0 means everything was made visible) and lists the log sources
// the app offers (a "../../etc/passwd" name must not be among them). Fake test data only: every
// deploy message starts with "fake agent:". Run from the repository root after
// `npm run build:app` and `npm run build:tools`:
//
//   node tests/review/hostile-agent.mjs [path-to-ronin-pocket.exe] [label] [capture.png]
//
// Uses ports 47261 (the fake agent), 47262 (test server) and 47267 (CDP), and tests/.tmp/review-hostile.
// The capture needs the studio's tools/winshot.ps1 next to the repository (skipped when missing).
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..", "..");
const WINSHOT = path.join(ROOT, "..", "..", "tools", "winshot.ps1");
const imp = (p) => import(pathToFileURL(path.join(ROOT, p)).href);
const { makeLab, PORTS } = await imp("tests/e2e/lab.mjs");
const { launchApp, findApp } = await imp("tests/e2e/driver.mjs");
const f = await imp("tests/e2e/flow.mjs");
const [exeArg, label = "run", shotOut] = process.argv.slice(2);
const exe = exeArg || findApp("release");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const RLO = "\u202E";
const now = Date.now();
const snapshot = {
  agent: { agent_version: "0.1.0", api_version: 1, hostname: "web-01", label: `review fake agent ${RLO}tset` },
  health: {
    hostname: `web-01${RLO}10-bew`,
    os: "Linux \u001b[31mred\u001b[0m",
    uptime_s: 86400,
    cpu: { usage_pct: 12.5, cores: 4, load: [0.1, 0.2, 0.3] },
    memory: { total_bytes: 8 * 2 ** 30, used_bytes: 2 * 2 ** 30, swap_total_bytes: 0, swap_used_bytes: 0 },
    disks: [{ mount: `/data${RLO}gol`, filesystem: "ext4", total_bytes: 100 * 2 ** 30, used_bytes: 40 * 2 ** 30 }],
    collected_at: now,
    source: "agent",
  },
  history: [],
  services: [{ name: `api${RLO}x`, kind: "tcp", target: "127.0.0.1:80", state: "up", detail: "ok\u0007", latency_ms: 1, checked_at: now }],
  projects: [{ name: `shop${RLO}x`, environment: "production", state: "live", version: `1.4.2${RLO}`, commit: "abc1234", last_deploy: null, services: [`api${RLO}x`], logs: ["app"] }],
  latest_deploy_seq: 2,
};
const deploys = {
  events: [
    { seq: 1, at: now - 60000, project: `shop${RLO}x`, environment: "production", version: "1.4.2", status: "succeeded", commit: "abc1234", message: `fake agent: Release ${RLO}desaeler <img src=x onerror=alert(1)>`, actor: "ci\u0007" },
    { seq: 2, at: now - 30000, project: "shop", environment: "prod\u001b[2J", version: "1.4.3", status: "failed", commit: null, message: "fake agent: \u001b[2Jwiped", actor: null },
  ],
  latest_seq: 2,
};
const sources = [
  { name: "app", exists: true, size_bytes: 10 },
  { name: "../../etc/passwd", exists: true, size_bytes: 1 },
];

const lab = makeLab("review-hostile", { fresh: true, profile: "release" });
const token = fs.readFileSync(lab.agentToken, "utf8").trim();
const requests = [];
const fake = http.createServer((req, res) => {
  requests.push(`${req.method} ${req.url}`);
  const send = (status, value) => {
    const body = Buffer.from(JSON.stringify(value));
    res.writeHead(status, { "content-type": "application/json", "content-length": body.length, connection: "close" });
    res.end(body);
  };
  // A loopback test fixture, not a real agent: a plain comparison is enough here.
  if (req.headers.authorization !== `Bearer ${token}`) return send(401, { error: "bad token" });
  const url = new URL(req.url, "http://x");
  if (url.pathname === "/v1/snapshot") return send(200, snapshot);
  if (url.pathname === "/v1/deploys") return send(200, deploys);
  if (url.pathname === "/v1/logs") return send(200, sources);
  if (url.pathname === "/v1/logs/app") return send(200, { source: "app", lines: [{ text: "fake agent log line", level: null }], cursor: "0.1.1", rotated: false, skipped_bytes: 0 });
  return send(404, { error: "no such route" });
});
await new Promise((r) => fake.listen(PORTS.agent, "127.0.0.1", r));

const result = { label, exe: path.relative(ROOT, exe) };
let app = null;
try {
  await lab.startSsh();
  app = await launchApp({ exe, port: 47267, dataDir: lab.appData, webviewDataDir: path.join(lab.dir, "webview"), size: "390x844" });
  const page = app.page;
  await f.createVault(page);
  lab.authorize(await f.makeKey(page, "review"));
  await f.addServer(page, { name: "hostile-agent", host: "127.0.0.1", port: PORTS.ssh, user: "demo", agentPort: PORTS.agent });
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
  await page.click('[data-test="trust"]');
  await page.waitForSelector('[data-test="enroll"]', { timeout: 20000 });
  await page.click('[data-test="enroll"]');
  await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("review fake agent"), undefined, 30000);
  const badChars = () =>
    page.evaluate(() => {
      const re = /[\u0000-\u0008\u000B-\u001F\u007F-\u009F\u200E\u200F\u061C\u202A-\u202E\u2066-\u2069]/g;
      const text = document.body.innerText;
      return { raw: (text.match(re) ?? []).length, made_visible: (text.match(/\\u\{[0-9A-F]{4}\}/g) ?? []).length, imgs: document.querySelectorAll("img").length };
    });
  result.serverDetail = await badChars();
  await f.tab(page, "deploys");
  await f.until(page, () => (document.getElementById("screen")?.textContent ?? "").includes("fake agent:"), undefined, 30000);
  await sleep(500);
  result.deploys = await badChars();
  result.deployText = (await page.evaluate(() => document.getElementById("screen")?.innerText ?? "")).replace(/\s+/g, " ").slice(0, 500);
  await f.tab(page, "logs");
  await sleep(1500);
  result.logSources = await page.evaluate(() => [...document.querySelectorAll("[data-source]")].map((e) => e.getAttribute("data-source")));
  await f.tab(page, "deploys");
  await sleep(500);
  if (shotOut && fs.existsSync(WINSHOT)) {
    execFileSync("powershell.exe", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", WINSHOT, "-ProcessId", String(app.pid), "-Out", path.resolve(shotOut)], { stdio: "inherit" });
    result.shot = shotOut;
  }
  result.pageErrors = app.errors.slice();
} catch (err) {
  result.error = String(err?.stack ?? err);
} finally {
  if (app) await app.close();
  await lab.stopSsh();
  fake.close();
}
result.agentRequests = [...new Set(requests.map((r) => r.replace(/\?.*$/, "")))];
console.log(JSON.stringify(result, null, 1));
const clean = !result.error && result.serverDetail?.raw === 0 && result.deploys?.raw === 0 && result.deploys?.imgs === 0 && !result.logSources?.some((s) => s.includes(".."));
console.log(clean ? "PASS: every hostile character was shown as text, no element was created, the traversal name was dropped" : "FAIL: see above");
process.exitCode = clean ? 0 : 1;
