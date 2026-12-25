// The test lab: a pocket-agent and the Ronin Pocket test server (a scripted russh server, not a
// real machine) on 127.0.0.1, with throwaway keys and data in a git-ignored folder under
// tests/.tmp. Used by the UI end-to-end test, the screenshot script and the measurements.
//
// Ports (this project's block is 47260-47269):
//   47261 pocket-agent, reached by the app only through the test server's direct-tcpip channel
//   47262 test SSH server
//   47269 never listened on: a server that cannot be reached
import { spawn, execFileSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
export const PORTS = { agent: 47261, ssh: 47262, dead: 47269 };

const exe = (name) => (process.platform === "win32" ? `${name}.exe` : name);

export function binary(name, profile) {
  const candidates = [
    process.env[`RONIN_POCKET_${name.replace(/-/g, "_").toUpperCase()}`],
    profile ? path.join(ROOT, "target", profile, exe(name)) : null,
    path.join(ROOT, "target", "release", exe(name)),
    path.join(ROOT, "target", "debug", exe(name)),
  ].filter(Boolean);
  const found = candidates.find((p) => fs.existsSync(p));
  if (!found) throw new Error(`${name} not built. Looked in:\n${candidates.join("\n")}`);
  return found;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** Starts a process and resolves once a line of its output matches `ready`. */
function startProcess(file, args, ready, label, timeoutMs = 20000) {
  const child = spawn(file, args, { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
  let out = "";
  const exited = new Promise((resolve) => child.once("exit", (code) => resolve(code)));
  const ok = new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label} did not start in ${timeoutMs} ms:\n${out}`)), timeoutMs);
    const onData = (d) => {
      out += d;
      if (ready.test(out)) {
        clearTimeout(timer);
        resolve();
      }
    };
    child.stdout.setEncoding("utf8").on("data", onData);
    child.stderr.setEncoding("utf8").on("data", onData);
    child.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error(`${label} exited with ${code}:\n${out}`));
    });
  });
  return ok.then(() => ({ child, pid: child.pid, exited, output: () => out }));
}

export async function stopProcess(p) {
  if (!p || p.child.exitCode !== null) return;
  if (process.platform === "win32") {
    try {
      execFileSync("taskkill.exe", ["/PID", String(p.pid), "/T", "/F"], { stdio: "ignore", windowsHide: true });
    } catch {
      /* already gone */
    }
  } else {
    p.child.kill("SIGTERM");
  }
  await Promise.race([p.exited, sleep(5000)]);
}

const AGENT_CONFIG = (ports) => `# Written by tests/e2e/lab.mjs for test runs. Not a real server's config.
listen = "127.0.0.1:${ports.agent}"
label = "local test agent"
hostname = "pocket-demo"
token_file = "token"
data_dir = "data"
sample_interval_secs = 1
history_samples = 120
check_interval_secs = 5

[[service]]
name = "ssh-test-server"
kind = "tcp"
target = "127.0.0.1:${ports.ssh}"

[[service]]
name = "pocket-agent"
kind = "process"
target = "pocket-agent"

[[log]]
name = "shop-api"
path = "logs/shop-api.log"

[[project]]
name = "shop-api"
environment = "production"
services = ["ssh-test-server"]
logs = ["shop-api"]
`;

/**
 * Creates (or reuses) a lab folder. `fresh` wipes it first.
 * Returns paths and start/stop helpers.
 */
export function makeLab(name, { fresh = true, profile } = {}) {
  const dir = path.join(ROOT, "tests", ".tmp", name);
  if (fresh) fs.rmSync(dir, { recursive: true, force: true });
  const p = {
    dir,
    appData: path.join(dir, "app-data"),
    // A WebView2 profile of the lab's own, so removing the lab removes it too.
    webviewData: path.join(dir, "webview2"),
    sshState: path.join(dir, "ssh-state"),
    agentDir: path.join(dir, "agent"),
  };
  p.agentConfig = path.join(p.agentDir, "agent.toml");
  p.agentToken = path.join(p.agentDir, "token");
  p.agentLog = path.join(p.agentDir, "logs", "shop-api.log");
  fs.mkdirSync(p.appData, { recursive: true });
  fs.mkdirSync(p.sshState, { recursive: true });
  fs.mkdirSync(path.dirname(p.agentLog), { recursive: true });
  if (!fs.existsSync(p.agentConfig)) fs.writeFileSync(p.agentConfig, AGENT_CONFIG(PORTS));
  if (!fs.existsSync(p.agentToken)) fs.writeFileSync(p.agentToken, randomBytes(32).toString("hex") + "\n");
  if (!fs.existsSync(p.agentLog)) {
    const t = Date.now() - 60_000;
    const lines = [];
    for (let i = 0; i < 40; i++) {
      const at = new Date(t + i * 1500).toISOString();
      const level = i % 13 === 7 ? "ERROR" : i % 5 === 3 ? "WARN" : "INFO";
      const text =
        level === "ERROR" ? "payment webhook timed out after 5000 ms (test data)" : level === "WARN" ? "slow query on orders: 812 ms (test data)" : `GET /api/orders/${1000 + i} 200 ${12 + (i % 9)} ms (test data)`;
      lines.push(`${at} ${level} shop-api ${text}`);
    }
    fs.writeFileSync(p.agentLog, lines.join("\n") + "\n");
  }
  const agentBin = binary("pocket-agent", profile);
  const serverBin = binary("pocket-testserver", profile);
  const lab = {
    ...p,
    agentBin,
    serverBin,
    agent: null,
    ssh: null,
    async startAgent() {
      lab.agent = await startProcess(agentBin, ["serve", "--config", p.agentConfig], /listening on/, "pocket-agent");
      return lab.agent;
    },
    async startSsh({ newHostKey = false } = {}) {
      const args = ["--listen", `127.0.0.1:${PORTS.ssh}`, "--state", p.sshState, "--forward", String(PORTS.agent), "--agent-token-file", p.agentToken, "--log-interval-ms", "700"];
      if (newHostKey) args.push("--new-host-key");
      lab.ssh = await startProcess(serverBin, args, /ready/, "pocket-testserver");
      return lab.ssh;
    },
    fingerprint() {
      return fs.readFileSync(path.join(p.sshState, "fingerprint.txt"), "utf8").trim();
    },
    authorize(publicKey) {
      fs.appendFileSync(path.join(p.sshState, "authorized_keys"), publicKey.trim() + "\n");
    },
    appendLog(text) {
      fs.appendFileSync(p.agentLog, text + "\n");
    },
    notify(args) {
      return execFileSync(agentBin, ["notify", "deploy", "--config", p.agentConfig, ...args], { encoding: "utf8", windowsHide: true });
    },
    async stopSsh() {
      await stopProcess(lab.ssh);
      lab.ssh = null;
    },
    async stopAll() {
      await stopProcess(lab.ssh);
      await stopProcess(lab.agent);
      lab.ssh = lab.agent = null;
    },
    /** Stops the lab and deletes its folder (keys, vault, WebView2 profile) unless
     *  RONIN_POCKET_KEEP_TEST_DIRS=1. Returns true when the folder is gone. */
    async remove() {
      await lab.stopAll();
      return removeTestFolder(dir);
    },
  };
  return lab;
}

/**
 * Deletes a test folder inside the repository, retrying while Windows still holds a file in it (a
 * WebView2 process that is exiting). Keeps it when RONIN_POCKET_KEEP_TEST_DIRS=1, for debugging.
 */
export function removeTestFolder(dir) {
  if (process.env.RONIN_POCKET_KEEP_TEST_DIRS === "1") {
    console.log(`kept the test folder ${dir}`);
    return false;
  }
  if (!path.resolve(dir).startsWith(path.join(ROOT, "tests", ".tmp") + path.sep)) throw new Error(`refusing to delete ${dir}: not under tests/.tmp`);
  try {
    fs.rmSync(dir, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  } catch (err) {
    console.log(`could not remove the test folder ${dir}: ${err.message}`);
  }
  return !fs.existsSync(dir);
}
