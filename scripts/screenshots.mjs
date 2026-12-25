// Takes the README screenshots from the real app, driven through its WebView2 over CDP, against
// the test lab (scripted russh test server + local pocket-agent on 127.0.0.1, throwaway keys).
// Every server shown is the test server or the local test agent; deploy events are recorded by
// this script with `pocket-agent notify deploy` and say so in their messages.
//
//   node scripts/screenshots.mjs [--profile release|debug]
//
// Writes docs/screenshots/*.png (390x844 and 412x915 CSS pixels, rendered at device scale 2)
// and one native window capture made with tools/winshot.ps1.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { makeLab, ROOT, PORTS } from "../tests/e2e/lab.mjs";
import { launchApp } from "../tests/e2e/driver.mjs";
import * as f from "../tests/e2e/flow.mjs";

const profile = process.argv.includes("--profile") ? process.argv[process.argv.indexOf("--profile") + 1] : undefined;
const OUT = path.join(ROOT, "docs", "screenshots");
const CDP_PORT = 47267;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
fs.mkdirSync(OUT, { recursive: true });

const sessions = new WeakMap();

/** Renders the page at device scale 2 (same CSS layout as the window) for crisp captures. */
async function scale(page, w, h) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 2, mobile: false });
  sessions.set(page, cdp);
  return cdp;
}

async function quiet(page) {
  // Let toasts time out and the pull indicator settle before a capture.
  await page.waitForFunction(() => !document.querySelector("#toast")?.textContent, undefined, { timeout: 8000 }).catch(() => undefined);
  await sleep(250);
}

async function shot(page, name) {
  await quiet(page);
  // Refuse to save a capture of a broken layout: the shell must fill the window exactly and the
  // page itself must not scroll.
  const fit = await f.shellFit(page);
  if (fit.app !== fit.h || fit.doc > fit.h || (fit.tabs !== null && fit.tabs !== fit.h)) throw new Error(`${name}: layout does not fit the window (${JSON.stringify(fit)})`);
  const file = path.join(OUT, `${name}.png`);
  const cdp = sessions.get(page);
  if (cdp) {
    const { data } = await cdp.send("Page.captureScreenshot", { format: "png" });
    fs.writeFileSync(file, Buffer.from(data, "base64"));
  } else {
    await page.screenshot({ path: file });
  }
  console.log(`wrote docs/screenshots/${name}.png`);
}

const lab = makeLab("screenshots", { fresh: true, profile });
let app = null;
try {
  await lab.startAgent();
  await lab.startSsh();
  app = await launchApp({ port: CDP_PORT, dataDir: lab.appData, size: "390x844", profile });
  const page = app.page;
  await scale(page, 390, 844);
  await f.createVault(page);
  lab.authorize(await f.makeKey(page, "pixel-8"));

  // Host-key confirmation at first contact.
  await f.addServer(page, { name: "pocket-demo", host: "127.0.0.1", port: PORTS.ssh, user: "demo", agentPort: PORTS.agent });
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
  await shot(page, "03-host-key-confirmation");
  await page.click('[data-test="trust"]');
  await page.waitForSelector('[data-test="enroll"]', { timeout: 20000 });
  await page.click('[data-test="enroll"]');
  await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("local test agent"), undefined, 20000);

  await f.addServer(page, {
    name: "fixture-web-01",
    host: "127.0.0.1",
    port: PORTS.ssh,
    user: "demo",
    logs: "api=/var/log/demo/api.log\nworker=/var/log/demo/worker.log",
    units: "nginx api postgresql worker",
  });
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="readouts"]', { timeout: 20000 });
  await f.addServer(page, { name: "staging-db", host: "127.0.0.1", port: PORTS.dead, user: "demo" });
  await page.click('[data-test="connect"]');
  await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("NO LINK"), undefined, 20000);

  // Deploy events, recorded on the test agent by this script.
  const note = "(screenshot run)";
  lab.notify(["--project", "shop-api", "--version", "1.4.2", "--status", "started", "--commit", "4be1c0d93a", "--actor", "ci", "--message", `Release 1.4.2 ${note}`]);
  lab.notify(["--project", "shop-api", "--version", "1.4.2", "--status", "succeeded", "--commit", "4be1c0d93a", "--actor", "ci", "--message", `Release 1.4.2 ${note}`]);
  lab.notify(["--project", "billing-worker", "--environment", "staging", "--version", "0.9.0", "--status", "succeeded", "--commit", "77ad01e5c2", "--actor", "mina", "--message", `Queue retry fix ${note}`]);
  lab.notify(["--project", "shop-api", "--version", "1.4.3", "--status", "started", "--commit", "9f3c2e1a7b", "--actor", "ci", "--message", `Release 1.4.3 ${note}`]);
  lab.notify(["--project", "shop-api", "--version", "1.4.3", "--status", "failed", "--commit", "9f3c2e1a7b", "--actor", "ci", "--message", `Health check /healthz answered 503 ${note}`]);

  // Let the agent collect some history for the charts.
  await sleep(25000);
  await f.tab(page, "servers");
  await page.click('[data-test="refresh-all"]');
  await page.waitForSelector('[data-test="deploy-badge"]', { timeout: 15000 });
  await page.evaluate(() => document.getElementById("screen")?.scrollTo({ top: 0 }));
  await shot(page, "01-server-list");

  await f.openServer(page, "pocket-demo");
  await shot(page, "02-live-metrics");
  await page.evaluate(() => document.getElementById("screen")?.scrollTo({ top: 520 }));
  await shot(page, "02b-services-and-projects");

  await f.tab(page, "deploys");
  await shot(page, "05-deploy-notifications");

  for (let i = 0; i < 4; i++) {
    lab.appendLog(`${new Date().toISOString()} INFO shop-api GET /api/cart/${4200 + i} 200 ${18 + i} ms (test data)`);
  }
  lab.appendLog(`${new Date().toISOString()} WARN shop-api retrying payment provider call, attempt 2 (test data)`);
  lab.appendLog(`${new Date().toISOString()} ERROR shop-api /healthz returned 503: database pool exhausted (test data)`);
  await f.tab(page, "logs");
  await page.waitForSelector('[data-source="shop-api"][aria-pressed="true"]', { timeout: 15000 });
  await f.until(page, () => document.querySelector('[data-test="logpane"]').textContent.includes("database pool exhausted"), undefined, 15000);
  await shot(page, "04-log-tail");

  await f.tab(page, "vault");
  await shot(page, "07-vault-settings");

  // A changed host key: the test server restarts with a new key.
  await lab.stopSsh();
  await lab.startSsh({ newHostKey: true });
  await f.tab(page, "servers");
  await page.click('[data-test="refresh-all"]');
  await f.until(page, () => document.querySelector('.tile[data-server="pocket-demo"] [data-lamp="link"]')?.dataset.level === "warning", undefined, 20000);
  await f.openServer(page, "pocket-demo");
  await page.click('[data-test="mismatch-details"]');
  await page.waitForSelector('[data-test="mismatch-screen"]');
  await shot(page, "08-host-key-changed");
  // Forget the old pin behind the guard and trust the new key, as a user would after checking it.
  await page.click('[data-test="lift-guard"]');
  await page.click('[data-test="forget-pin"]');
  await page.waitForSelector('[data-test="connect"]');
  await page.click('[data-test="connect"]');
  await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
  await page.click('[data-test="trust"]');
  await page.waitForSelector('[data-test="readouts"]', { timeout: 20000 });

  // The unlock screen, three digits typed.
  await f.tab(page, "vault");
  await page.click('[data-test="lock-now"]');
  await page.waitForSelector('[data-test="vault-lamp"]');
  for (const d of "246") await page.click(`[data-key="${d}"]`);
  await shot(page, "06-vault-unlock");

  // A native capture of the window itself (not the DevTools renderer), for comparison.
  await f.pressPin(page, "810");
  await page.waitForSelector('[data-test="tab-servers"]', { timeout: 20000 });
  await sessions.get(page).send("Emulation.clearDeviceMetricsOverride");
  sessions.delete(page);
  await quiet(page);
  await sleep(500);
  const winshot = path.join(ROOT, "..", "..", "tools", "winshot.ps1");
  execFileSync("powershell.exe", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", winshot, "-ProcessId", String(app.pid), "-Out", path.join(OUT, "10-native-window.png")], {
    stdio: "inherit",
    windowsHide: true,
  });
  console.log("wrote docs/screenshots/10-native-window.png");
  await app.close();
  app = null;

  // The day theme at the other phone size.
  app = await launchApp({ port: CDP_PORT, dataDir: lab.appData, size: "412x915", profile });
  await f.unlock(app.page);
  await scale(app.page, 412, 915);
  await f.tab(app.page, "vault");
  await app.page.click('[data-theme-choice="day"]');
  await f.tab(app.page, "servers");
  await app.page.click('[data-test="refresh-all"]');
  await f.until(app.page, () => document.querySelectorAll(".tile").length === 3);
  await sleep(1500);
  await shot(app.page, "09-server-list-day-412");
  await f.tab(app.page, "vault");
  await app.page.click('[data-theme-choice="night"]');
} finally {
  if (app) await app.close().catch(() => undefined);
  await lab.stopAll();
}
