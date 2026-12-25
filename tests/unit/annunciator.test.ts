import { test } from "node:test";
import assert from "node:assert/strict";
import { acknowledge, alerts, lamps, levelFor, linkLamp, masterLit } from "../../src/lib/annunciator.ts";
import type { ServerCard, ServerReport } from "../../src/lib/types.ts";

const GiB = 1024 ** 3;

function report(over: Partial<ServerReport> = {}): ServerReport {
  return {
    health: {
      hostname: "web-01",
      os: "Linux",
      uptime_s: 1000,
      cpu: { usage_pct: 20, cores: 4, load: [0.5, 0.4, 0.3] },
      memory: { total_bytes: 8 * GiB, used_bytes: 2 * GiB, swap_total_bytes: 0, swap_used_bytes: 0 },
      disks: [{ mount: "/", filesystem: "ext4", total_bytes: 100 * GiB, used_bytes: 40 * GiB }],
      collected_at: 0,
      source: "agent",
    },
    history: [],
    services: [{ name: "api", kind: "tcp", target: "127.0.0.1:8080", state: "up", detail: "", latency_ms: 1, checked_at: 0 }],
    projects: [],
    agent: null,
    new_deploys: [],
    latest_deploy_seq: null,
    problems: [],
    refreshed_at: 0,
    ...over,
  };
}

function card(over: Partial<ServerCard> = {}): ServerCard {
  return {
    id: "s1",
    name: "web",
    host: "10.0.0.5",
    port: 22,
    user: "deploy",
    key_id: "k",
    key_label: "phone",
    agent_port: null,
    agent_enrolled: false,
    log_files: [],
    units: [],
    pin: null,
    link: { kind: "connected" },
    report: report(),
    stale: false,
    checked_at: 0,
    ...over,
  };
}

const byId = (c: ServerCard) => Object.fromEntries(lamps(c).map((l) => [l.id, l]));

test("a healthy server is dark except the verified link", () => {
  const l = byId(card());
  assert.equal(l.link.level, "on");
  assert.equal(l.cpu.level, "normal");
  assert.equal(l.mem.level, "normal");
  assert.equal(l.disk.level, "normal");
  assert.equal(l.svc.level, "normal");
  assert.equal(l.deploy.level, "off", "no projects means no deploy lamp");
  assert.deepEqual(alerts([card()]), { warnings: [], cautions: [] });
});

test("thresholds light amber then red", () => {
  assert.equal(levelFor(74.9, { caution: 75, warning: 90 }), "normal");
  assert.equal(levelFor(75, { caution: 75, warning: 90 }), "caution");
  assert.equal(levelFor(90, { caution: 75, warning: 90 }), "warning");
  assert.equal(levelFor(null, { caution: 75, warning: 90 }), "off");
  const r = report();
  r.health!.disks = [
    { mount: "/", filesystem: "ext4", total_bytes: 100, used_bytes: 88 },
    { mount: "/data", filesystem: "ext4", total_bytes: 100, used_bytes: 10 },
  ];
  const l = byId(card({ report: r }));
  assert.equal(l.disk.level, "caution");
  assert.equal(l.disk.value, "88%");
  assert.match(l.disk.spoken, /on \//);
});

test("a failed service and a failed deploy are warnings", () => {
  const r = report({
    services: [
      { name: "api", kind: "tcp", target: "x", state: "up", detail: "", latency_ms: 1, checked_at: 0 },
      { name: "worker", kind: "systemd", target: "worker", state: "down", detail: "failed", latency_ms: null, checked_at: 0 },
    ],
    projects: [{ name: "shop", environment: "production", state: "failed", version: "1.4.2", commit: null, last_deploy: null, services: [], logs: [] }],
  });
  const l = byId(card({ report: r }));
  assert.equal(l.svc.level, "warning");
  assert.equal(l.svc.label, "SVC FAIL");
  assert.equal(l.deploy.level, "warning");
  const a = alerts([card({ report: r })]);
  assert.deepEqual(a.warnings.sort(), ["s1:deploy:warning", "s1:svc:warning"]);
});

test("link states: changed key and lost link are warnings, first contact a caution", () => {
  const presented = { algorithm: "ssh-ed25519", fingerprint: "SHA256:x", public_openssh: "ssh-ed25519 AAAA" };
  assert.equal(linkLamp({ kind: "unknown_host", presented, grouped: "" }, false).level, "caution");
  const pinned = { host: "h", port: 22, algorithm: "ssh-ed25519", fingerprint: "SHA256:y", public_openssh: "", pinned_at: 0 };
  assert.equal(linkLamp({ kind: "mismatch", pinned, presented, pinned_grouped: "", presented_grouped: "" }, false).level, "warning");
  assert.equal(linkLamp({ kind: "idle" }, false).level, "off");
  assert.equal(linkLamp({ kind: "unreachable", message: "refused" }, true).label, "NO LINK");
});

test("stale readings never show as normal or green", () => {
  const l = lamps(card({ link: { kind: "unreachable", message: "x" }, stale: true }));
  assert.equal(l[0].level, "warning");
  for (const lamp of l.slice(1)) assert.ok(lamp.level === "off" || lamp.level === "caution" || lamp.level === "warning", `${lamp.id} is ${lamp.level}`);
});

test("master lights: acknowledge, stay dark, relight on a new alert", () => {
  const busy = report();
  busy.health!.cpu.usage_pct = 80;
  let acked = new Set<string>();
  const a1 = alerts([card({ report: busy })]);
  assert.ok(masterLit(a1.cautions, acked));
  acked = acknowledge(a1, acked, "cautions");
  assert.ok(!masterLit(a1.cautions, acked));
  // The same alert stays acknowledged across refreshes...
  assert.ok(!masterLit(alerts([card({ report: busy })]).cautions, acked));
  // ...a new one relights the master caution.
  const full = report();
  full.health!.cpu.usage_pct = 80;
  full.health!.disks[0].used_bytes = 90 * GiB;
  const a2 = alerts([card({ report: full })]);
  assert.ok(masterLit(a2.cautions, acked));
  // Once an alert clears it is forgotten, so its return relights too.
  const a3 = alerts([card()]);
  acked = acknowledge(a3, acked, "cautions");
  assert.equal(acked.size, 0);
});
