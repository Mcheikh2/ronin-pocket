// Launches the real Ronin Pocket executable and attaches playwright-core to its WebView2 over the
// Chrome DevTools Protocol. WebView2 reads WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS from the
// environment, which is how the debugging port is opened; the app has no debugging switch.
// Used by the UI end-to-end test, the screenshot script and the measurements.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { ROOT } from "./lab.mjs";

export function findApp(profile) {
  const exe = process.platform === "win32" ? "ronin-pocket.exe" : "ronin-pocket";
  const candidates = [
    process.env.RONIN_POCKET_EXE,
    profile ? path.join(ROOT, "target", profile, exe) : null,
    path.join(ROOT, "target", "release", exe),
    path.join(ROOT, "target", "debug", exe),
  ].filter(Boolean);
  const found = candidates.find((p) => fs.existsSync(p));
  if (!found) throw new Error(`ronin-pocket not built. Looked in:\n${candidates.join("\n")}`);
  return found;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function waitForCdp(port, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  let last = null;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`http://127.0.0.1:${port}/json/version`);
      if (res.ok) return await res.json();
    } catch (err) {
      last = err;
    }
    await sleep(100);
  }
  throw new Error(`WebView2 did not open its debugging port ${port} in ${timeoutMs} ms (${last?.message ?? "no answer"}).`);
}

/** Process ids and working sets of `pid` and its descendants (Windows, via CIM). */
export function processTree(pid) {
  const out = execFileSync(
    "powershell.exe",
    ["-NoProfile", "-NonInteractive", "-Command", "Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,WorkingSetSize,PrivatePageCount | ConvertTo-Json -Compress"],
    { encoding: "utf8", windowsHide: true, maxBuffer: 32 * 1024 * 1024 },
  );
  const all = JSON.parse(out);
  const byParent = new Map();
  for (const p of all) {
    if (!byParent.has(p.ParentProcessId)) byParent.set(p.ParentProcessId, []);
    byParent.get(p.ParentProcessId).push(p);
  }
  const root = all.find((p) => p.ProcessId === pid);
  if (!root) return [];
  const result = [];
  const stack = [root];
  while (stack.length) {
    const p = stack.pop();
    result.push({ pid: p.ProcessId, name: p.Name, workingSet: Number(p.WorkingSetSize), private: Number(p.PrivatePageCount) });
    for (const c of byParent.get(p.ProcessId) ?? []) stack.push(c);
  }
  return result;
}

function killTree(pid) {
  try {
    execFileSync("taskkill.exe", ["/PID", String(pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
  } catch {
    /* already gone */
  }
}

/** A WebView2 profile for test runs inside tests/.tmp, never the user's own. */
export const TEST_WEBVIEW_DATA = path.join(ROOT, "tests", ".tmp", "webview2-profile");

/**
 * Starts the app. Options: port (CDP), dataDir (vault folder), size ("390x844"), env, profile.
 * Returns { child, pid, browser, page, started, close, errors }.
 */
export async function launchApp(opts) {
  const { chromium } = await import("playwright-core");
  const exe = opts.exe ?? findApp(opts.profile);
  fs.mkdirSync(opts.dataDir, { recursive: true });
  const env = {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${opts.port}`,
    WEBVIEW2_USER_DATA_FOLDER: opts.webviewDataDir ?? TEST_WEBVIEW_DATA,
    RONIN_POCKET_DATA_DIR: opts.dataDir,
    RONIN_POCKET_WINDOW: opts.size ?? "412x915",
    ...(opts.env ?? {}),
  };
  const started = Date.now();
  const child = spawn(exe, [], { env, stdio: ["ignore", "ignore", "pipe"], windowsHide: false });
  let stderr = "";
  child.stderr.setEncoding("utf8").on("data", (d) => {
    if (stderr.length < 65536) stderr += d;
  });
  const exited = new Promise((resolve) => child.once("exit", (code) => resolve(code)));
  let browser;
  try {
    await waitForCdp(opts.port, opts.timeoutMs ?? 30000);
    browser = await chromium.connectOverCDP(`http://127.0.0.1:${opts.port}`);
  } catch (err) {
    killTree(child.pid);
    throw err;
  }
  let page = null;
  const deadline = Date.now() + 15000;
  while (!page && Date.now() < deadline) {
    for (const ctx of browser.contexts()) for (const p of ctx.pages()) if (/tauri\.localhost|127\.0\.0\.1:47260/.test(p.url())) page = p;
    if (!page) await sleep(100);
  }
  if (!page) {
    await browser.close().catch(() => undefined);
    killTree(child.pid);
    throw new Error("The app page did not appear over CDP.");
  }
  const errors = [];
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(m.text());
  });
  page.on("pageerror", (e) => errors.push(String(e)));
  const close = async () => {
    await browser.close().catch(() => undefined);
    try {
      execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { [void]$p.CloseMainWindow() }`], {
        stdio: "ignore",
        windowsHide: true,
      });
    } catch {
      /* fall through */
    }
    const done = await Promise.race([exited.then(() => true), sleep(6000).then(() => false)]);
    if (!done) {
      killTree(child.pid);
      await Promise.race([exited, sleep(5000)]);
    }
    // WebView2's browser process can outlive the app for a moment; wait until its debugging
    // port is gone so the next launch does not attach to the old one.
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      try {
        await fetch(`http://127.0.0.1:${opts.port}/json/version`);
        await sleep(200);
      } catch {
        break;
      }
    }
  };
  return { child, pid: child.pid, exe, browser, page, started, exited, errors, stderr: () => stderr, close };
}
