// Smoke test of a release folder made by scripts/release.mjs. It checks SHA256SUMS.txt, unpacks the zip
// into .scratch/release-smoke, reads the versions of both programs, and starts the packaged
// ronin-pocket.exe once: a new vault, a key, lock and unlock, no console errors, and the process ends
// when its window closes. Nothing is installed and no server is contacted. The result is written to
// SMOKE-TEST.txt beside the zip and added to SHA256SUMS.txt; the unpacked copy is deleted at the end.
//
//   node scripts/smoke-release.mjs [release-folder]      (default: release/)
//
// Opens a window and the WebView2 debugging port on 127.0.0.1:47267 (driver of the UI end-to-end test).
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { launchApp, processTree } from "../tests/e2e/driver.mjs";
import * as f from "../tests/e2e/flow.mjs";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const dir = path.resolve(process.argv[2] ?? path.join(ROOT, "release"));
const version = JSON.parse(fs.readFileSync(path.join(ROOT, "package.json"), "utf8")).version;
const NAME = `ronin-pocket-${version}-windows-x64`;
const zip = path.join(dir, `${NAME}.zip`);
const WORK = path.join(ROOT, ".scratch", "release-smoke");
const TAR = path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
const PORT = 47267;

const lines = [];
let failures = 0;
function check(name, ok, note = "") {
  if (!ok) failures++;
  const line = `  ${ok ? "ok  " : "FAIL"} ${name}${note ? `  (${note})` : ""}`;
  lines.push(line);
  console.log(line);
}
const sha256 = (p) => createHash("sha256").update(fs.readFileSync(p)).digest("hex");
const sumsFile = path.join(dir, "SHA256SUMS.txt");
const readSums = () =>
  fs
    .readFileSync(sumsFile, "utf8")
    .split(/\r?\n/)
    .filter(Boolean)
    .map((l) => l.match(/^([0-9a-f]{64})\s+\*?(.+)$/))
    .filter(Boolean)
    .map((m) => ({ hash: m[1], name: m[2] }))
    .filter((s) => s.name !== "SMOKE-TEST.txt");

const t0 = Date.now();
let exitCode = null;
try {
  // 1. The folder as shipped.
  const sums = readSums();
  const bad = sums.filter((s) => !fs.existsSync(path.join(dir, s.name)) || sha256(path.join(dir, s.name)) !== s.hash);
  check(`SHA256SUMS.txt matches its ${sums.length} files`, sums.length > 0 && bad.length === 0, bad.map((s) => s.name).join(", "));
  check(`${NAME}.zip is listed`, sums.some((s) => s.name === `${NAME}.zip`));

  // 2. Unpack, as a user would.
  fs.rmSync(WORK, { recursive: true, force: true });
  fs.mkdirSync(WORK, { recursive: true });
  execFileSync(TAR, ["-x", "-f", zip, "-C", WORK]);
  const top = path.join(WORK, NAME);
  const expected = ["ronin-pocket.exe", "pocket-agent.exe", "LICENSE", "THIRD_PARTY_NOTICES.md", "README.md", "BUILD.txt", "licenses/OFL-B612.txt", "examples/pocket-agent.example.toml", "examples/deploy-hook.sh"];
  const missing = expected.filter((n) => !fs.existsSync(path.join(top, n)));
  check(`the zip unpacks into ${NAME}/ with the programs, LICENSE, THIRD_PARTY_NOTICES.md and the font licence`, missing.length === 0, missing.length ? `missing: ${missing.join(", ")}` : `${expected.length} files`);

  // 3. Versions.
  const agentVersion = execFileSync(path.join(top, "pocket-agent.exe"), ["version"], { encoding: "utf8", windowsHide: true }).trim();
  check(`pocket-agent.exe version prints "pocket-agent ${version} (API 1)"`, agentVersion === `pocket-agent ${version} (API 1)`, agentVersion);
  const ps = `(Get-Item -LiteralPath '${path.join(top, "ronin-pocket.exe").replace(/'/g, "''")}').VersionInfo.ProductVersion`;
  const appVersion = execFileSync("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", ps], { encoding: "utf8", windowsHide: true }).trim();
  check(`ronin-pocket.exe carries product version ${version}`, appVersion === version, appVersion);

  // 4. The app, started once from the unpacked folder, with a fresh data folder inside .scratch.
  const dataDir = path.join(WORK, "data");
  const app = await launchApp({ exe: path.join(top, "ronin-pocket.exe"), port: PORT, dataDir, webviewDataDir: path.join(WORK, "webview2"), size: "390x844" });
  try {
    const page = app.page;
    await page.waitForSelector('[data-test="vault-lamp"]', { timeout: 20000 });
    check("the window opened on the lock screen", true, `${Date.now() - app.started} ms from spawn, attaching the test driver included`);
    const [w, h] = await page.evaluate(() => [innerWidth, innerHeight]);
    check("the page is 390x844", Math.abs(w - 390) <= 2 && Math.abs(h - 844) <= 2, `${w}x${h}`);
    const lamp = await f.lampText(page);
    check("a new data folder offers a new vault", /NEW|CHOOSE/i.test(lamp), lamp.replace(/\s+/g, " "));
    await f.createVault(page);
    check("a PIN set twice opens the app", await page.isVisible('[data-test="tab-servers"]'));
    const key = await f.makeKey(page, "smoke-test");
    check("VAULT: MAKE A KEY gives an ssh-ed25519 public key line", key.startsWith("ssh-ed25519 "));
    await f.tab(page, "vault");
    await page.click('[data-test="lock-now"]');
    await page.waitForSelector('[data-test="vault-lamp"]');
    await f.unlock(page);
    check("LOCK NOW, then the same PIN unlocks", await page.isVisible('[data-test="tab-servers"]'));
    const files = fs.readdirSync(dataDir).sort();
    check("the data folder holds the vault", files.includes("pocket.vault"), files.join(", "));
    const magic = fs.readFileSync(path.join(dataDir, "pocket.vault")).subarray(0, 8).toString("latin1");
    check("the vault file starts with the RPVAULT magic", magic === "RPVAULT\0");
    const tree = processTree(app.pid);
    check("the process tree while open", tree.length > 0, `${tree.length} processes: ${[...new Set(tree.map((p) => p.name))].join(", ")}`);
    const errors = app.errors.filter((e) => !/favicon/i.test(e));
    check("no errors in the page console", errors.length === 0, errors.join(" | ") || "0");
  } finally {
    await app.close();
    exitCode = app.child.exitCode;
  }
  check("closing the window ends the process with exit code 0", exitCode === 0, `exit code ${exitCode}`);
} catch (err) {
  check("the smoke test ran to the end", false, String(err?.message ?? err).split("\n")[0]);
} finally {
  fs.rmSync(WORK, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
}

const text = `Ronin Pocket ${version} - smoke test of this release folder

Date: ${new Date().toISOString()}
Command: node scripts/smoke-release.mjs ${path.relative(ROOT, dir).replace(/\\/g, "/")}
Machine: ${os.type()} ${os.release()} ${os.arch()}

What was done
  The zip was unpacked into a scratch folder inside the repository (.scratch/release-smoke), and
  ronin-pocket.exe was started once from there with RONIN_POCKET_DATA_DIR and the WebView2 data folder
  in that scratch folder, a 390x844 window, and WebView2's debugging port on 127.0.0.1:${PORT}, so that the
  driver of the UI end-to-end test could press the buttons. No server was contacted, nothing was
  installed, and the scratch folder was deleted afterwards.

Result (${((Date.now() - t0) / 1000).toFixed(1)} s)
${lines.join("\n")}
  RESULT: ${failures ? `FAIL (${failures})` : "PASS"}

Not done from this folder: connecting to a server (the full flows are covered by the UI end-to-end
test on the same source; see tests/last-run.txt in the repository), and any run on a phone.
`;
fs.writeFileSync(path.join(dir, "SMOKE-TEST.txt"), text);
const sums = readSums().map((s) => `${s.hash}  ${s.name}`);
sums.push(`${sha256(path.join(dir, "SMOKE-TEST.txt"))}  SMOKE-TEST.txt`);
fs.writeFileSync(sumsFile, sums.join("\n") + "\n");
console.log(`\n${text}`);
process.exit(failures ? 1 : 0);
