// Review check (2026-12-25): probes a real pocket-agent on 127.0.0.1:47264 from outside, the way a
// local user on the server could: refusal of a non-loopback config, tokens, traversal, oversized and
// slow requests, chunked bodies and the limit of 32 connections. Run from the repository root after
// `npm run build:tools`:
//
//   node tests/review/agent-probe.mjs [path-to-pocket-agent.exe]
//
// Uses port 47264 and tests/.tmp/review/agent-probe. Prints what each probe got back.
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import net from "node:net";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, "..", "..");
const { binary } = await import(pathToFileURL(path.join(ROOT, "tests", "e2e", "lab.mjs")).href);
const bin = process.argv[2] || binary("pocket-agent", "release");
const dir = path.join(ROOT, "tests", ".tmp", "review", "agent-probe");
fs.rmSync(dir, { recursive: true, force: true });
fs.mkdirSync(path.join(dir, "logs"), { recursive: true });
const token = crypto.randomBytes(32).toString("hex");
fs.writeFileSync(path.join(dir, "token"), token + "\n");
fs.writeFileSync(path.join(dir, "logs", "app.log"), "2026-12-25T10:00:00Z INFO review probe line\n");
const config = (listen) => `listen = "${listen}"\nlabel = "review probe"\ntoken_file = "token"\ndata_dir = "data"\n\n[[log]]\nname = "app"\npath = "logs/app.log"\n`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = {};

// 1. A config that listens beyond loopback is refused.
fs.writeFileSync(path.join(dir, "bad.toml"), config("0.0.0.0:47264"));
try {
  execFileSync(bin, ["serve", "--config", path.join(dir, "bad.toml")], { encoding: "utf8", stdio: "pipe", timeout: 10000 });
  out.nonLoopback = "STARTED (unexpected)";
} catch (e) {
  out.nonLoopback = `exit ${e.status}: ${String(e.stderr).trim().slice(0, 160)}`;
}

fs.writeFileSync(path.join(dir, "agent.toml"), config("127.0.0.1:47264"));
const agent = spawn(bin, ["serve", "--config", path.join(dir, "agent.toml")], { stdio: ["ignore", "pipe", "pipe"], windowsHide: true });
let log = "";
agent.stdout.on("data", (d) => (log += d));
agent.stderr.on("data", (d) => (log += d));
for (let i = 0; i < 100 && !/listening on/.test(log); i++) await sleep(100);

function raw(bytes, { wait = 8000 } = {}) {
  return new Promise((resolve) => {
    const s = net.connect(47264, "127.0.0.1");
    let data = "";
    const t0 = Date.now();
    const done = (why) => {
      s.destroy();
      resolve({ status: data.split("\r\n")[0] || `(no answer: ${why})`, ms: Date.now() - t0 });
    };
    s.on("data", (d) => (data += d));
    s.on("end", () => done("closed"));
    s.on("error", (e) => done(e.code));
    s.setTimeout(wait, () => done("timeout"));
    s.on("connect", () => bytes && s.write(bytes));
  });
}
const get = (target, auth = `Bearer ${token}`) => raw(`GET ${target} HTTP/1.1\r\nHost: x\r\n${auth ? `Authorization: ${auth}\r\n` : ""}\r\n`);

out.noToken = (await get("/v1/snapshot", null)).status;
out.wrongToken = (await get("/v1/snapshot", `Bearer ${"0".repeat(64)}`)).status;
out.lowercaseScheme = (await get("/v1/snapshot", `bearer ${token}`)).status;
out.withToken = (await get("/v1/info")).status;
out.traversal = (await get("/v1/logs/..%2F..%2Fagent.toml")).status;
out.encodedDots = (await get("/v1/logs/%2e%2e")).status;
out.absolutePath = (await get("/v1/logs/C:%5Cwindows%5Cwin.ini")).status;
out.hugeHeader = (await raw(`GET /v1/info HTTP/1.1\r\nX: ${"a".repeat(9000)}\r\nAuthorization: Bearer ${token}\r\n\r\n`)).status;
out.bigBody = (await raw(`POST /v1/deploys HTTP/1.1\r\nAuthorization: Bearer ${token}\r\nContent-Length: 20000\r\n\r\n${"x".repeat(20000)}`)).status;
out.chunked = (await raw(`POST /v1/deploys HTTP/1.1\r\nAuthorization: Bearer ${token}\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n`)).status;
const slow = await raw(`GET /v1/info HTTP/1.1\r\n`, { wait: 12000 });
out.slowClient = `${slow.status} after ${slow.ms} ms`;

// 2. Connection limit: hold 32 idle connections, then a 33rd full request.
const idle = [];
for (let i = 0; i < 32; i++) {
  const s = net.connect(47264, "127.0.0.1");
  s.on("error", () => undefined);
  idle.push(s);
}
await sleep(500);
const over = await get("/v1/info");
out.connection33 = `${over.status} in ${over.ms} ms`;
idle.forEach((s) => s.destroy());
await sleep(300);
out.afterRelease = (await get("/v1/info")).status;

execFileSync("taskkill.exe", ["/PID", String(agent.pid), "/T", "/F"], { stdio: "ignore" });
console.log(JSON.stringify(out, null, 1));
