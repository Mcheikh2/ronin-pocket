// Review check (2026-12-25): launches the real app against damaged and crafted vault files and
// records what it shows, whether an unlock attempt is refused quickly, and whether the file was
// left untouched. Run from the repository root after `npm run build:app`:
//
//   node tests/review/vault-cases.mjs [path-to-ronin-pocket.exe] [case-to-capture] [capture.png]
//
// Uses CDP port 47267 and folders under tests/.tmp/review, removed at the end; the capture needs the
// studio's tools/winshot.ps1 next to the repository (it is skipped when that file is missing).
// Wave 3 added the cases "old-ceiling-kdf" (1 GiB, 16 passes, 8 lanes: inside the ceiling of 0.1.0,
// outside the one of 0.1.1) and "new-ceiling-kdf" (256 MiB, 8 passes, 4 lanes: the ceiling of 0.1.1),
// and the peak memory of the app process for every case.
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..", "..");
const WORK = path.join(ROOT, "tests", ".tmp", "review", "vault-cases");
const WINSHOT = path.join(ROOT, "..", "..", "tools", "winshot.ps1");
const { launchApp, findApp } = await import(pathToFileURL(path.join(ROOT, "tests", "e2e", "driver.mjs")).href);
const [exeArg, shotCase, shotOut] = process.argv.slice(2);
const exe = exeArg || findApp("release");
const PORT = 47267;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const MAGIC = Buffer.from("RPVAULT\0", "latin1");
function header({ version = 1, kdf = 1, m = 65536, t = 3, p = 1, ctLen = 32 }) {
  const h = Buffer.alloc(68);
  MAGIC.copy(h, 0);
  h.writeUInt16LE(version, 8);
  h[10] = kdf;
  h.writeUInt32LE(m, 12);
  h.writeUInt32LE(t, 16);
  h.writeUInt32LE(p, 20);
  crypto.randomBytes(40).copy(h, 24);
  h.writeUInt32LE(ctLen, 64);
  return h;
}
const garbage = crypto.randomBytes(200);
garbage[0] = 0x00;
const cases = {
  garbage,
  newer: Buffer.concat([header({ version: 2 }), Buffer.alloc(32)]),
  cut: Buffer.concat([MAGIC, Buffer.from([1, 0]), Buffer.alloc(20)]),
  "hostile-kdf": Buffer.concat([header({ m: 4 * 1024 * 1024 }), crypto.randomBytes(32)]),
  "extra-bytes": Buffer.concat([header({}), crypto.randomBytes(40)]),
  "weak-kdf": Buffer.concat([header({ m: 8, t: 1 }), crypto.randomBytes(32)]),
  "random-ciphertext": Buffer.concat([header({}), crypto.randomBytes(32)]),
  "old-ceiling-kdf": Buffer.concat([header({ m: 1024 * 1024, t: 16, p: 8 }), crypto.randomBytes(32)]),
  // Exactly the ceiling of 0.1.1: accepted, so an unlock try shows the most a crafted file can cost now.
  "new-ceiling-kdf": Buffer.concat([header({ m: 256 * 1024, t: 8, p: 4 }), crypto.randomBytes(32)]),
};

/** Peak memory of the app process itself (where Argon2id runs), from Win32_Process, in MiB. */
function peakMemory(pid) {
  const ps = `Get-CimInstance Win32_Process -Filter "ProcessId=${pid}" | Select-Object PeakWorkingSetSize,PeakPageFileUsage | ConvertTo-Json -Compress`;
  const j = JSON.parse(execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", ps], { encoding: "utf8", windowsHide: true }));
  // Both values are in KiB.
  return { peakWorkingSetMiB: Math.round(j.PeakWorkingSetSize / 102.4) / 10, peakPrivateMiB: Math.round(j.PeakPageFileUsage / 102.4) / 10 };
}

const results = [];
try {
  for (const [name, bytes] of Object.entries(cases)) {
    const base = path.join(WORK, name);
    fs.rmSync(base, { recursive: true, force: true });
    // Relative, so the screen shows no absolute folder of this machine.
    const dataDir = path.relative(process.cwd(), path.join(base, "data"));
    fs.mkdirSync(dataDir, { recursive: true });
    const vault = path.join(dataDir, "pocket.vault");
    fs.writeFileSync(vault, bytes);
    const app = await launchApp({ exe, port: PORT, dataDir, webviewDataDir: path.join(WORK, "webview"), size: "390x844" });
    const r = { case: name };
    try {
      await app.page.waitForSelector(".unlock", { timeout: 15000 });
      await sleep(500);
      r.screen = (await app.page.evaluate(() => document.body.innerText)).replace(/\s+/g, " ").trim().slice(0, 300);
      const status = await app.page.evaluate(() => window.__TAURI_INTERNALS__.invoke("app_status"));
      r.status = { vault: status.vault, detail: status.detail };
      if (status.vault === "locked") {
        // Try to open it through the real command: it must be refused quickly, not hang or crash.
        const t0 = Date.now();
        r.unlock = await app.page
          .evaluate(() => window.__TAURI_INTERNALS__.invoke("vault_unlock", { pin: "123456" }).then(() => "opened", (e) => e))
          .catch((e) => ({ thrown: String(e) }));
        r.unlockMs = Date.now() - t0;
      }
      r.peak = peakMemory(app.pid);
      if (name === shotCase && shotOut && fs.existsSync(WINSHOT)) {
        execFileSync("powershell.exe", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", WINSHOT, "-ProcessId", String(app.pid), "-Out", path.resolve(shotOut)], { stdio: "inherit" });
        r.shot = shotOut;
      }
      r.pageErrors = app.errors.slice();
    } catch (err) {
      r.error = String(err);
    } finally {
      await app.close();
    }
    r.fileUntouched = Buffer.compare(fs.readFileSync(vault), bytes) === 0;
    r.filesAfter = fs.readdirSync(dataDir);
    results.push(r);
    console.log(JSON.stringify(r));
  }
} finally {
  // The crafted vaults and the WebView2 profile go, also after a failure.
  fs.rmSync(WORK, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}
const bad = results.filter((r) => r.error || !r.fileUntouched || r.pageErrors?.length || r.unlock === "opened");
console.log(bad.length ? `PROBLEMS in: ${bad.map((r) => r.case).join(", ")}` : `all ${results.length} cases refused, files untouched`);
process.exitCode = bad.length ? 1 : 0;
