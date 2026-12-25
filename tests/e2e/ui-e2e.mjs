// UI end-to-end test: the real Ronin Pocket executable, driven through its WebView2 over CDP, at two
// phone sizes, against the test lab (a scripted russh test server and a pocket-agent on
// 127.0.0.1 with throwaway keys; see lab.mjs). Nothing here talks to a real host.
//
//   node tests/e2e/ui-e2e.mjs [--profile release|debug]
//
// Run 1 (390x844) goes through everything once: vault, key, host-key confirmation, agent
// enrolment, health, services, deploy notifications, logs (agent and SSH), hostile log text,
// lock and unlock with a wrong PIN, a changed host key, a lost link. Run 2 (412x915) reopens the
// same vault with the passphrase field, checks every screen for touch-target sizes, sideways
// overflow and an axe-core accessibility audit, then waits for the auto-lock.
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { makeLab, ROOT, PORTS } from "./lab.mjs";
import { launchApp } from "./driver.mjs";
import * as f from "./flow.mjs";

const profile = process.argv.includes("--profile") ? process.argv[process.argv.indexOf("--profile") + 1] : undefined;
const CDP_PORT = 47266;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const failDir = path.join(ROOT, "tests", ".tmp", "e2e-failures");
let app = null;
let lab = null;

function check(cond, message) {
  if (!cond) throw new Error(message);
}

async function step(name, fn) {
  const t0 = Date.now();
  try {
    await fn();
    results.push({ name, ok: true, ms: Date.now() - t0 });
    console.log(`  ok   ${name} (${Date.now() - t0} ms)`);
  } catch (err) {
    results.push({ name, ok: false, ms: Date.now() - t0, error: String(err?.message ?? err) });
    console.log(`  FAIL ${name}\n       ${String(err?.stack ?? err).split("\n").slice(0, 6).join("\n       ")}`);
    if (app) {
      fs.mkdirSync(failDir, { recursive: true });
      await app.page.screenshot({ path: path.join(failDir, `${name.replace(/[^a-z0-9]+/gi, "-")}.png`) }).catch(() => undefined);
    }
    throw err;
  }
}

async function auditA11y(page, label) {
  const axePath = createRequire(import.meta.url).resolve("axe-core/axe.min.js");
  // page.evaluate goes through the DevTools protocol, which the page's CSP does not govern.
  const loaded = await page.evaluate(() => typeof window.axe !== "undefined");
  if (!loaded) await page.evaluate(fs.readFileSync(axePath, "utf8"));
  const res = await page.evaluate(async () => {
    const r = await window.axe.run(document, { resultTypes: ["violations"], runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } });
    return r.violations.map((v) => ({ id: v.id, impact: v.impact, nodes: v.nodes.length, target: v.nodes[0]?.target?.join(" ") }));
  });
  check(res.length === 0, `axe found ${res.length} problem(s) on ${label}: ${JSON.stringify(res)}`);
}

async function screenChecks(page, label) {
  const small = await f.smallTargets(page, 44);
  check(small.length === 0, `${label}: controls under 44 px: ${JSON.stringify(small)}`);
  const over = await f.overflowX(page);
  check(over.length === 0, `${label}: content wider than the screen: ${over.join(", ")}`);
  const down = await f.overflowY(page);
  check(down === 0, `${label}: the page itself scrolls ${down} px (only the main area should)`);
  const fit = await f.shellFit(page);
  check(fit.tabs === null || fit.tabs === fit.h, `${label}: the tab bar ends at ${fit.tabs}, the window at ${fit.h}`);
  await auditA11y(page, label);
}

async function run1() {
  console.log("run 1: 390x844, full flow");
  lab = makeLab("ui-e2e", { fresh: true, profile });
  await lab.startAgent();
  await lab.startSsh();
  app = await launchApp({ port: CDP_PORT, dataDir: lab.appData, webviewDataDir: lab.webviewData, size: "390x844", profile });
  const page = app.page;

  await step("window is phone sized", async () => {
    await page.waitForSelector('[data-test="vault-lamp"]');
    const [w, h] = await page.evaluate(() => [innerWidth, innerHeight]);
    check(Math.abs(w - 390) <= 2 && Math.abs(h - 844) <= 2, `viewport is ${w}x${h}`);
    check((await page.getAttribute("html", "data-theme")) === "night", "the lock screen is not night-themed");
  });

  await step("vault: a short PIN is refused, then a PIN is set twice", async () => {
    check((await f.lampText(page)).includes("CHOOSE A PIN"), "no first-run prompt");
    await f.pressPin(page, "1234");
    await f.until(page, () => document.querySelector('[data-test="vault-lamp"]').textContent.includes("AT LEAST 6"));
    await f.createVault(page);
    check(fs.existsSync(path.join(lab.appData, "pocket.vault")), "no vault file written");
    const raw = fs.readFileSync(path.join(lab.appData, "pocket.vault"));
    check(raw.subarray(0, 7).toString() === "RPVAULT", "vault file has no header");
  });

  let publicKey = "";
  await step("vault: make an ed25519 key; only the public half is shown", async () => {
    publicKey = await f.makeKey(page, "e2e-phone");
    check(/^ssh-ed25519 [A-Za-z0-9+/=]+ ronin-pocket:e2e-phone$/.test(publicKey), `odd public key: ${publicKey}`);
    const text = await page.textContent("body");
    check(!text.includes("PRIVATE KEY"), "private key text is on screen");
    lab.authorize(publicKey);
  });

  // The page's clipboard is replaced by a stub, so the test never writes to the user's clipboard.
  // This checks what the button hands over and its fallback, not the system clipboard itself.
  await step("COPY hands over the public key, and shows the key when copying is refused", async () => {
    await page.evaluate(() => {
      window.__copied = [];
      const writeText = async (t) => void window.__copied.push(t);
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    });
    await page.click('[aria-label="Copy the public key of e2e-phone"]');
    await f.until(page, () => document.querySelector("#toast")?.textContent?.includes("PUBLIC KEY COPIED"));
    const copied = await page.evaluate(() => window.__copied);
    check(copied.length === 1 && copied[0] === publicKey, `the button copied ${JSON.stringify(copied)}`);
    await page.click('[data-key-label="e2e-phone"] [data-test="show-pubkey"]'); // hide it again
    await page.evaluate(() => {
      const writeText = async () => {
        throw new DOMException("refused by the test", "NotAllowedError");
      };
      Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText } });
    });
    await page.click('[aria-label="Copy the public key of e2e-phone"]');
    await f.until(page, () => document.querySelector("#toast")?.textContent?.includes("COPY NOT ALLOWED HERE"));
    const shown = (await page.textContent('[data-key-label="e2e-phone"] [data-test="pubkey"]'))?.trim();
    check(shown === publicKey, "the key text is not shown after a refused copy");
    await page.evaluate(() => delete navigator.clipboard); // the page's own clipboard again
  });

  await step("first contact stops at the host key; fingerprint equals the test server's", async () => {
    await f.addServer(page, { name: "pocket-demo", host: "127.0.0.1", port: PORTS.ssh, user: "demo", agentPort: PORTS.agent });
    await page.click('[data-test="connect"]');
    await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
    const shown = await page.getAttribute('[data-test="presented-fp"]', "data-fp");
    check(shown === lab.fingerprint(), `shown ${shown}, server has ${lab.fingerprint()}`);
  });

  await step("trust pins the key and logs in; agent enrolment over SSH", async () => {
    await page.click('[data-test="trust"]');
    await page.waitForSelector('[data-test="enroll"]', { timeout: 20000 });
    check((await page.textContent('[data-test="pinned-fp"]')).trim() === lab.fingerprint(), "pinned fingerprint differs");
    // Before enrolment the readings come from SSH commands; after it, from the agent.
    await page.click('[data-test="enroll"]');
    await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("local test agent"), undefined, 20000);
    const detail = await page.textContent('[data-test="server-detail"]');
    check(detail.includes("local test agent"), "agent label missing");
    check(detail.includes("pocket-demo"), "agent hostname missing");
    await page.waitForSelector('[data-service="ssh-test-server"] [data-level="normal"]');
    await page.waitForSelector('[data-project="shop-api"]');
  });

  await step("agentless server: test-server health, failed unit, label shown", async () => {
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
    check(await page.isVisible('[data-test="fixture-plate"]'), "no TEST SERVER label on scripted data");
    await page.waitForSelector('[data-service="worker"] [data-level="warning"]');
    await page.waitForSelector('[data-service="nginx"] [data-level="normal"]');
  });

  await step("unreachable server shows NO LINK", async () => {
    await f.addServer(page, { name: "staging-db", host: "127.0.0.1", port: PORTS.dead, user: "demo" });
    await page.click('[data-test="connect"]');
    await f.until(page, () => document.querySelector('[data-test="server-detail"]')?.textContent.includes("NO LINK"));
    await f.tab(page, "servers");
    const lamps = await f.tileLamps(page, "staging-db");
    check(lamps.link.level === "warning", `staging-db link lamp is ${lamps.link.level}`);
    check((await page.textContent("#banner")).includes("NO LINK - staging-db"), "no NO LINK banner");
  });

  await step("server list: lamps, master caution and warning, acknowledge", async () => {
    const demo = await f.tileLamps(page, "pocket-demo");
    check(demo.link.level === "on", `pocket-demo link ${demo.link.level}`);
    check(demo.deploy.level === "off" || demo.deploy.level === "on", `pocket-demo deploy ${demo.deploy.level}`);
    const fix = await f.tileLamps(page, "fixture-web-01");
    check(fix.disk.level === "caution", `fixture disk ${fix.disk.level} (${fix.disk.text})`);
    check(fix.svc.level === "warning", `fixture svc ${fix.svc.level}`);
    check(await page.isVisible('[data-test="master-warning"].lit'), "master warning not lit");
    await page.click('[data-test="master-warning"]');
    check(!(await page.isVisible('[data-test="master-warning"].lit')), "master warning still lit after acknowledging");
  });

  await step("390x844: no page scroll, touch targets and axe on the list and a server detail", async () => {
    await screenChecks(page, "servers list at 390x844");
    await f.openServer(page, "pocket-demo");
    await page.waitForSelector('[data-test="readouts"]');
    await screenChecks(page, "server detail at 390x844");
    await f.tab(page, "servers");
    await page.waitForSelector('[data-test="server-list"]');
  });

  await step("pull to refresh refreshes every server", async () => {
    const before = await page.getAttribute("#brand-sub", "data-refreshed-at");
    const armed = await f.pullToRefresh(page);
    check(armed.includes("RELEASE"), `pull indicator said "${armed}"`);
    await f.until(page, (b) => document.querySelector("#brand-sub").dataset.refreshedAt !== b && !document.querySelector("#brand-sub").textContent.includes("REFRESHING"), before);
  });

  await step("deploy notifications: agent events arrive, badge, toast, mark read", async () => {
    lab.notify(["--project", "shop-api", "--version", "1.4.3", "--status", "started", "--commit", "9f3c2e1a7b44", "--actor", "ci", "--message", "Release from the e2e lab"]);
    lab.notify(["--project", "shop-api", "--version", "1.4.3", "--status", "failed", "--commit", "9f3c2e1a7b44", "--actor", "ci", "--message", "Health check failed after release (e2e lab)"]);
    await page.click('[data-test="refresh-all"]');
    await page.waitForSelector('[data-test="deploy-badge"]', { timeout: 15000 });
    check((await page.textContent('[data-test="deploy-badge"]')).trim() === "2", "badge does not say 2");
    await f.until(page, () => /DEPLOY shop-api 1\.4\.3 (FAILED|STARTED)/.test(document.querySelector("#toast")?.textContent ?? ""));
    const fixDeploy = await f.tileLamps(page, "pocket-demo");
    check(fixDeploy.deploy.level === "warning", `pocket-demo deploy lamp ${fixDeploy.deploy.level} after a failed deploy`);
    await f.tab(page, "deploys");
    const items = await page.$$eval('[data-test="deploy-list"] li', (els) => els.map((e) => e.dataset.status));
    check(items.join(",") === "failed,started", `deploy list is ${items.join(",")}`);
    await page.click('[data-test="mark-read"]');
    await f.until(page, () => !document.querySelector('[data-test="deploy-badge"]'));
  });

  await step("logs over the agent: backlog, live lines, levels, hostile text stays text", async () => {
    await f.tab(page, "logs");
    await page.waitForSelector('[data-source="shop-api"][aria-pressed="true"]', { timeout: 15000 });
    await f.until(page, () => document.querySelectorAll('[data-test="logpane"] .ln').length >= 20);
    lab.appendLog(`${new Date().toISOString()} INFO shop-api live line from the e2e test`);
    lab.appendLog(`${new Date().toISOString()} ERROR shop-api \u001b[31mred\u001b[0m and \u202Eevil <img src=x onerror=alert(1)>`);
    await f.until(page, () => document.querySelector('[data-test="logpane"]').textContent.includes("live line from the e2e test"));
    await f.until(page, () => document.querySelector('[data-test="logpane"]').textContent.includes("onerror"));
    const pane = await page.textContent('[data-test="logpane"]');
    check(!pane.includes("\u001b") && !pane.includes("\u202E"), "raw control or bidi characters reached the screen");
    check(pane.includes("\\u{001B}") && pane.includes("\\u{202E}"), "control characters were not made visible");
    check((await page.$$('[data-test="logpane"] img')).length === 0, "log text was parsed as HTML");
    check((await page.$$('[data-test="logpane"] .ln.error')).length >= 1, "no error-level lines marked");
    await page.click('[data-level-filter="error"]');
    const levels = await page.$$eval('[data-test="logpane"] .ln:not(.notice)', (els) => [...new Set(els.map((e) => e.className))]);
    check(levels.length === 1 && levels[0].includes("error"), `error filter shows ${levels.join(",")}`);
    await page.click('[data-level-filter="all"]');
  });

  await step("logs over SSH: tail -F on the test server streams lines", async () => {
    await page.click('[data-log-server="fixture-web-01"]');
    await page.waitForSelector('[data-source="api"][aria-pressed="true"]', { timeout: 15000 });
    await f.until(page, () => document.querySelectorAll('[data-test="logpane"] .ln').length >= 10, undefined, 15000);
    const n1 = await page.$$eval('[data-test="logpane"] .ln', (e) => e.length);
    await sleep(2000);
    const n2 = await page.$$eval('[data-test="logpane"] .ln', (e) => e.length);
    check(n2 > n1, `no new lines in 2 s (${n1} -> ${n2})`);
    await page.click('[data-source="worker"]');
    await f.until(page, () => document.querySelector('[data-test="log-status"]').textContent.startsWith("worker"));
  });

  await step("lock: secrets dropped; a wrong PIN is counted; the right one reopens", async () => {
    await f.tab(page, "vault");
    await page.click('[data-test="lock-now"]');
    await page.waitForSelector('[data-test="vault-lamp"]');
    check(!(await page.isVisible('[data-test="tab-servers"]')), "tabs still shown while locked");
    await page.click('[data-key="9"]');
    await page.click('[data-key="9"]');
    check((await page.textContent('[data-test="pin-count"]')).trim() === "2 digits entered", "the number of digits typed is not announced");
    await page.click('[data-key="del"]');
    await page.click('[data-key="del"]');
    await f.pressPin(page, "999999");
    await f.until(page, () => document.querySelector('[data-test="vault-lamp"]').textContent.includes("WRONG PIN"));
    check((await f.lampText(page)).includes("4 BEFORE A WAIT"), `lamp says ${await f.lampText(page)}`);
    await f.unlock(page);
    await f.until(page, () => document.querySelectorAll(".tile").length === 3);
  });

  await step("a changed host key blocks the connection; guarded forget; re-verify", async () => {
    const oldFp = lab.fingerprint();
    await lab.stopSsh();
    await lab.startSsh({ newHostKey: true });
    const newFp = lab.fingerprint();
    check(newFp !== oldFp, "the test server kept its key");
    await f.tab(page, "servers");
    await page.click('[data-test="refresh-all"]');
    await f.until(page, () => document.querySelector('.tile[data-server="pocket-demo"] [data-lamp="link"]')?.dataset.level === "warning", undefined, 20000);
    const lamps = await f.tileLamps(page, "pocket-demo");
    check(lamps.link.text.includes("CHANGED"), `link lamp says ${lamps.link.text}`);
    await f.openServer(page, "pocket-demo");
    await page.click('[data-test="mismatch-details"]');
    await page.waitForSelector('[data-test="mismatch-screen"]');
    check((await page.getAttribute('[data-test="mm-pinned"]', "data-fp")) === oldFp, "pinned fingerprint is not the old key");
    check((await page.getAttribute('[data-test="mm-presented"]', "data-fp")) === newFp, "presented fingerprint is not the new key");
    check(!(await page.isVisible('[data-test="forget-pin"]')), "forget is reachable without lifting the guard");
    await page.click('[data-test="lift-guard"]');
    await page.click('[data-test="forget-pin"]');
    await page.waitForSelector('[data-test="connect"]');
    await page.click('[data-test="connect"]');
    await page.waitForSelector('[data-test="hostkey-screen"]', { timeout: 20000 });
    check((await page.getAttribute('[data-test="presented-fp"]', "data-fp")) === newFp, "re-verification shows a different key");
    await page.click('[data-test="trust"]');
    await page.waitForSelector('[data-test="readouts"]', { timeout: 20000 });
  });

  await step("lost link: stale readings and a NO LINK banner", async () => {
    await lab.stopSsh();
    await f.tab(page, "servers");
    await page.click('[data-test="refresh-all"]');
    await f.until(page, () => document.querySelector("#banner").textContent.includes("LAST READINGS SHOWN"), undefined, 20000);
    const t = await page.textContent('.tile[data-server="pocket-demo"]');
    check(t.includes("STALE"), "pocket-demo tile not marked stale");
  });

  await step("no errors in the page console", async () => {
    const real = app.errors.filter((e) => !/favicon/i.test(e));
    check(real.length === 0, `console errors: ${real.join(" | ")}`);
  });

  await app.close();
  app = null;
}

async function run2() {
  console.log("run 2: 412x915, same vault, layout, accessibility, auto-lock");
  await lab.startSsh();
  app = await launchApp({ port: CDP_PORT, dataDir: lab.appData, webviewDataDir: lab.webviewData, size: "412x915", profile, env: { RONIN_POCKET_AUTO_LOCK_SECONDS: "20" } });
  const page = app.page;

  await step("window is 412x915 and the vault is locked", async () => {
    await page.waitForSelector('[data-test="vault-lamp"]');
    const [w, h] = await page.evaluate(() => [innerWidth, innerHeight]);
    check(Math.abs(w - 412) <= 2 && Math.abs(h - 915) <= 2, `viewport is ${w}x${h}`);
    check((await f.lampText(page)).includes("LOCKED"), "not locked at start");
  });

  await step("unlock with the passphrase field", async () => {
    await page.click("text=USE PASSPHRASE");
    await page.fill("#passphrase", f.PIN);
    await page.click('[data-test="pass-submit"]');
    await page.waitForSelector('[data-test="tab-servers"]', { timeout: 20000 });
    await f.until(page, () => document.querySelectorAll(".tile").length === 3);
    await f.until(page, () => document.querySelector('.tile[data-server="pocket-demo"] [data-lamp="link"]')?.dataset.level === "on", undefined, 20000);
  });

  await step("touch targets, overflow and axe audit on every screen", async () => {
    await screenChecks(page, "servers list");
    await f.openServer(page, "pocket-demo");
    await page.waitForSelector('[data-test="readouts"]');
    await screenChecks(page, "server detail");
    await f.openServer(page, "staging-db");
    await screenChecks(page, "unreachable server");
    await f.tab(page, "deploys");
    await screenChecks(page, "deploys");
    await f.tab(page, "logs");
    await f.until(page, () => document.querySelectorAll('[data-test="logpane"] .ln').length > 5, undefined, 15000);
    await screenChecks(page, "logs");
    await f.tab(page, "vault");
    await screenChecks(page, "vault");
    await f.tab(page, "servers");
    await page.click('[data-test="add-server"]');
    await screenChecks(page, "add server form");
    await page.click("[aria-label='Back']");
  });

  await step("day theme keeps working contrast", async () => {
    await f.tab(page, "vault");
    await page.click('[data-theme-choice="day"]');
    await f.until(page, () => document.documentElement.dataset.theme === "day");
    await f.tab(page, "servers");
    await screenChecks(page, "servers list, day theme");
    await f.openServer(page, "fixture-web-01");
    await page.waitForSelector('[data-test="readouts"]');
    await screenChecks(page, "server detail, day theme");
    await f.tab(page, "deploys");
    await screenChecks(page, "deploys, day theme");
    await f.tab(page, "logs");
    await f.until(page, () => document.querySelectorAll('[data-test="logpane"] .ln').length > 5, undefined, 15000);
    await screenChecks(page, "logs, day theme");
    await f.tab(page, "vault");
    await screenChecks(page, "vault, day theme");
    await page.click('[data-theme-choice="night"]');
  });

  // The system setting is emulated in the page (Emulation.setEmulatedMedia); Windows is not changed.
  await step("AUTO theme follows the system's light or dark setting, also when it changes", async () => {
    await f.tab(page, "vault");
    await page.emulateMedia({ colorScheme: "light" });
    await page.click('[data-theme-choice="auto"]');
    await f.until(page, () => document.documentElement.dataset.theme === "day");
    await page.emulateMedia({ colorScheme: "dark" });
    await f.until(page, () => document.documentElement.dataset.theme === "night");
    await page.emulateMedia({ colorScheme: "light" });
    await f.until(page, () => document.documentElement.dataset.theme === "day");
    await page.click('[data-theme-choice="night"]');
    await page.emulateMedia({ colorScheme: null });
    await f.until(page, () => document.documentElement.dataset.theme === "night");
  });

  await step("keyboard: tab order reaches the navigation and Enter activates", async () => {
    await f.tab(page, "servers");
    let reached = false;
    for (let i = 0; i < 60 && !reached; i++) {
      await page.keyboard.press("Tab");
      reached = await page.evaluate(() => document.activeElement?.dataset?.test === "tab-deploys");
    }
    check(reached, "Tab never reached the DEPLOYS tab");
    const outline = await page.evaluate(() => getComputedStyle(document.activeElement).outlineStyle);
    check(outline !== "none", "focused control has no visible outline");
    await page.keyboard.press("Enter");
    await page.waitForSelector('[data-test="deploys-screen"]');
  });

  await step("auto-lock after inactivity drops back to the lock screen", async () => {
    const idleFrom = Date.now();
    await page.waitForSelector('[data-test="vault-lamp"]', { timeout: 45000 });
    console.log(`       locked after ${((Date.now() - idleFrom) / 1000).toFixed(1)} s without input (limit 20 s)`);
    check(!(await page.isVisible('[data-test="tab-servers"]')), "tabs still visible after auto-lock");
  });

  await step("no errors in the page console", async () => {
    const real = app.errors.filter((e) => !/favicon/i.test(e));
    check(real.length === 0, `console errors: ${real.join(" | ")}`);
  });

  await app.close();
  app = null;
}

let failed = false;
const t0 = Date.now();
try {
  await run1();
  await run2();
} catch (err) {
  failed = true;
  if (!results.some((r) => !r.ok)) {
    results.push({ name: "setup", ok: false, ms: 0, error: String(err?.message ?? err) });
    console.log(`  FAIL setup: ${String(err?.stack ?? err)}`);
  }
} finally {
  if (app) await app.close().catch(() => undefined);
  // The lab folder (keys, vault, WebView2 profile) goes also after a failure; screenshots of a failed
  // step stay in tests/.tmp/e2e-failures.
  if (lab) await lab.remove().catch((err) => console.log(`could not remove the lab: ${err.message}`));
}
const passed = results.filter((r) => r.ok).length;
console.log(`\nUI e2e: ${passed} passed, ${results.length - passed} failed, ${((Date.now() - t0) / 1000).toFixed(1)} s`);
fs.mkdirSync(path.join(ROOT, "tests", ".tmp"), { recursive: true });
fs.writeFileSync(path.join(ROOT, "tests", ".tmp", "ui-e2e-result.json"), JSON.stringify({ passed, failed: results.length - passed, results }, null, 2));
process.exit(failed ? 1 : 0);
