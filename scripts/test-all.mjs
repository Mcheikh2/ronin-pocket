// Runs every test suite and writes tests/last-run.txt with the real counts.
//
//   node scripts/test-all.mjs [--profile release|debug] [--skip-e2e]
//
// 1. cargo test --workspace        (Rust unit tests, SSH end-to-end, agent end-to-end)
// 2. node --test tests/unit/*.ts   (frontend logic)
// 3. tsc --noEmit                  (frontend types)
// 4. node tests/e2e/ui-e2e.mjs     (the built app at two phone sizes; needs the app, pocket-agent
//                                   and pocket-testserver built for the chosen profile)
// The UI end-to-end test needs Windows (WebView2); on other systems it is reported as not run.
//
// Temporary files stay inside the repository: every suite runs with TMP, TEMP and TMPDIR pointing at
// .scratch/tmp-test-all, the tests' own folders live in .scratch/test-tmp (Rust) and tests/.tmp (UI),
// and a last check reports and removes whatever is left in those three places.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const profile = args.includes("--profile") ? args[args.indexOf("--profile") + 1] : "release";
const skipE2e = args.includes("--skip-e2e");
const exe = (n) => (process.platform === "win32" ? `${n}.exe` : n);

const TMP_DIR = path.join(ROOT, ".scratch", "tmp-test-all");
const RUST_TEST_DIR = path.join(ROOT, ".scratch", "test-tmp");
const UI_TEST_DIR = path.join(ROOT, "tests", ".tmp");
fs.rmSync(TMP_DIR, { recursive: true, force: true });
fs.mkdirSync(TMP_DIR, { recursive: true });
const TMP_ENV = { TMP: TMP_DIR, TEMP: TMP_DIR, TMPDIR: TMP_DIR };
// What was already there (another script's lab, a kept folder) is not this run's to judge or delete.
const entries = (dir) => {
  try {
    return fs.readdirSync(dir);
  } catch {
    return [];
  }
};
const RUST_BEFORE = new Set(entries(RUST_TEST_DIR));
const UI_BEFORE = new Set(entries(UI_TEST_DIR));

function run(label, cmd, cmdArgs, opts = {}) {
  return new Promise((resolve) => {
    const t0 = Date.now();
    console.log(`\n== ${label}: ${cmd} ${cmdArgs.join(" ")}`);
    const child = spawn(cmd, cmdArgs, { cwd: ROOT, shell: opts.shell ?? false, env: { ...process.env, ...TMP_ENV, ...(opts.env ?? {}) }, windowsHide: true });
    let out = "";
    const take = (d) => {
      const s = d.toString();
      out += s;
      process.stdout.write(s);
    };
    child.stdout.on("data", take);
    child.stderr.on("data", take);
    child.on("error", (err) => {
      out += `\n${err.message}\n`;
    });
    child.on("close", (code) => resolve({ code: code ?? 1, out, secs: ((Date.now() - t0) / 1000).toFixed(1) }));
  });
}

const suites = [];

// 1. Rust
{
  const r = await run("rust", "cargo", ["test", "--workspace"]);
  let passed = 0;
  let failed = 0;
  const lines = [];
  let current = "";
  for (const line of r.out.split(/\r?\n/)) {
    const running = line.match(/^\s*Running (?:unittests )?(\S+) \(([^)]+)\)/);
    if (running) current = `${running[1]} (${path.basename(running[2]).replace(/-[0-9a-f]{16}(\.exe)?$/, "")})`;
    const doc = line.match(/^\s*Doc-tests (\S+)/);
    if (doc) current = `doc-tests ${doc[1]}`;
    const res = line.match(/test result: (\w+)\. (\d+) passed; (\d+) failed; (\d+) ignored/);
    if (res) {
      passed += Number(res[2]);
      failed += Number(res[3]);
      if (Number(res[2]) + Number(res[3]) + Number(res[4]) > 0) lines.push(`  ${current}: ${res[2]} passed, ${res[3]} failed, ${res[4]} ignored`);
    }
  }
  suites.push({ name: "Rust (cargo test --workspace)", ran: true, ok: r.code === 0 && failed === 0, passed, failed, secs: r.secs, detail: lines });
}

// 2. Frontend unit tests (Node's runner expands the glob itself)
{
  const r = await run("unit", process.execPath, ["--test", "tests/unit/*.test.ts"]);
  const passed = Number(r.out.match(/ℹ pass (\d+)/)?.[1] ?? 0);
  const failed = Number(r.out.match(/ℹ fail (\d+)/)?.[1] ?? 0);
  const detail = r.out
    .split(/\r?\n/)
    .filter((l) => /^[✔✖] /.test(l.trim()) || /^(not )?ok \d+ - /.test(l.trim()))
    .map((l) => `  ${l.trim().replace(/\s*\([\d.]+ms\)$/, "")}`);
  suites.push({ name: "Frontend unit (node --test)", ran: true, ok: r.code === 0 && failed === 0 && passed > 0, passed, failed, secs: r.secs, detail });
}

// 3. Types
{
  const tsc = path.join(ROOT, "node_modules", "typescript", "bin", "tsc");
  const r = await run("types", process.execPath, [tsc, "--noEmit"]);
  // A check, not a test: it passes or fails but adds nothing to the test counts.
  suites.push({ name: "Frontend types (tsc --noEmit)", check: true, ran: true, ok: r.code === 0, passed: 0, failed: 0, secs: r.secs, detail: r.code === 0 ? ["  no type errors"] : r.out.split(/\r?\n/).slice(0, 20).map((l) => `  ${l}`) });
}

// 4. UI end-to-end
{
  const need = ["ronin-pocket", "pocket-agent", "pocket-testserver"].map((n) => path.join(ROOT, "target", profile, exe(n)));
  const missing = need.filter((p) => !fs.existsSync(p));
  if (skipE2e) {
    suites.push({ name: "UI end-to-end", ran: false, ok: false, passed: 0, failed: 0, secs: "0", detail: ["  not run (--skip-e2e)"] });
  } else if (process.platform !== "win32") {
    suites.push({ name: "UI end-to-end", ran: false, ok: false, passed: 0, failed: 0, secs: "0", detail: ["  not run: the driver attaches to WebView2, which is Windows only"] });
  } else if (missing.length) {
    suites.push({
      name: "UI end-to-end",
      ran: false,
      ok: false,
      passed: 0,
      failed: 0,
      secs: "0",
      detail: [`  not run: build first (missing ${missing.map((p) => path.relative(ROOT, p)).join(", ")})`, "  npm run build:app && cargo build --release -p pocket-agent -p pocket-testserver"],
    });
  } else {
    const resultFile = path.join(ROOT, "tests", ".tmp", "ui-e2e-result.json");
    fs.rmSync(resultFile, { force: true });
    const r = await run("ui-e2e", process.execPath, ["tests/e2e/ui-e2e.mjs", "--profile", profile]);
    let res = { passed: 0, failed: 1, results: [] };
    try {
      res = JSON.parse(fs.readFileSync(resultFile, "utf8"));
    } catch {
      /* the run did not get far enough to write it */
    }
    fs.rmSync(resultFile, { force: true });
    suites.push({
      name: `UI end-to-end (${profile} build, 390x844 and 412x915)`,
      ran: true,
      ok: r.code === 0 && res.failed === 0,
      passed: res.passed,
      failed: res.failed,
      secs: r.secs,
      detail: res.results.map((t) => `  ${t.ok ? "ok  " : "FAIL"} ${t.name}${t.ok ? "" : `: ${t.error}`}`),
    });
  }
}

// 5. Temporary files. A test folder this run left in .scratch/test-tmp or tests/.tmp fails the check
// (screenshots of a failed UI step in tests/.tmp/e2e-failures are kept on purpose); what tools left in
// TMP is listed for information. All of it is then removed, unless RONIN_POCKET_KEEP_TEST_DIRS=1.
{
  const list = (dir) => entries(dir).sort();
  const keep = process.env.RONIN_POCKET_KEEP_TEST_DIRS === "1";
  const rustLeft = list(RUST_TEST_DIR).filter((n) => !RUST_BEFORE.has(n));
  const uiLeft = list(UI_TEST_DIR).filter((n) => !UI_BEFORE.has(n) && n !== "e2e-failures");
  const toolsLeft = list(TMP_DIR);
  const show = (names) => (names.length ? `: ${names.slice(0, 8).join(", ")}${names.length > 8 ? ", ..." : ""}` : "");
  const detail = [
    `  TMP, TEMP and TMPDIR of every suite: ${path.relative(ROOT, TMP_DIR)}`,
    `  test folders left in ${path.relative(ROOT, RUST_TEST_DIR)}: ${rustLeft.length}${show(rustLeft)}`,
    `  test folders left in ${path.relative(ROOT, UI_TEST_DIR)}: ${uiLeft.length}${show(uiLeft)}`,
    `  left in TMP by the tools (information): ${toolsLeft.length}${show(toolsLeft)}`,
  ];
  if (keep) {
    detail.push("  kept (RONIN_POCKET_KEEP_TEST_DIRS=1)");
  } else {
    const rm = (p) => fs.rmSync(p, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
    for (const n of rustLeft) rm(path.join(RUST_TEST_DIR, n));
    for (const n of uiLeft) rm(path.join(UI_TEST_DIR, n));
    rm(TMP_DIR);
    for (const dir of [RUST_TEST_DIR, path.dirname(RUST_TEST_DIR), UI_TEST_DIR]) {
      try {
        fs.rmdirSync(dir); // only when empty
      } catch {
        /* not empty or not there */
      }
    }
    detail.push("  all removed");
  }
  suites.push({ name: "Temporary files (none left behind by the tests)", check: true, ran: true, ok: keep || (rustLeft.length === 0 && uiLeft.length === 0), passed: 0, failed: 0, secs: "0", detail });
}

const git = (a) => {
  try {
    return execFileSync("git", a, { cwd: ROOT, encoding: "utf8" }).trim();
  } catch {
    return "";
  }
};
const commit = git(["rev-parse", "HEAD"]) || "unknown";
const dirty = git(["status", "--porcelain"]) ? " (with uncommitted changes)" : "";
const total = suites.reduce((a, s) => ({ passed: a.passed + s.passed, failed: a.failed + s.failed }), { passed: 0, failed: 0 });
const allRan = suites.every((s) => s.ran);
const green = suites.every((s) => s.ok);
const text = [
  "Ronin Pocket - last full test run",
  `Date: ${new Date().toISOString()}`,
  `Commit: ${commit}${dirty}`,
  `Machine: ${os.type()} ${os.release()}, ${os.cpus()[0]?.model.trim()}, ${os.cpus().length} logical CPUs, Node ${process.version}`,
  `Command: node scripts/test-all.mjs${args.length ? " " + args.join(" ") : ""}`,
  "",
  ...suites.flatMap((s) => [`${s.ok ? "PASS" : s.ran ? "FAIL" : "NOT RUN"}  ${s.name}${s.check ? "" : `: ${s.passed} passed, ${s.failed} failed`} (${s.secs} s)`, ...s.detail, ""]),
  `Total: ${total.passed} passed, ${total.failed} failed${allRan ? "" : " (some suites not run)"}`,
  `Result: ${green ? "GREEN" : "NOT GREEN"}`,
  "",
].join("\n");
fs.writeFileSync(path.join(ROOT, "tests", "last-run.txt"), text);
console.log(`\n${text}`);
process.exit(green ? 0 : 1);
