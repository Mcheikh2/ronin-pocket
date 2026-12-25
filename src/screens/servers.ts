// SERVERS tab: the list of annunciator tiles (pull to refresh), one server's readings, the host-key
// confirmation and mismatch screens, and the add/edit form.

import { card as findCard } from "../ctx.ts";
import type { Ctx } from "../ctx.ts";
import { LIMITS, lamps, levelFor } from "../lib/annunciator.ts";
import type { Lamp, Level } from "../lib/annunciator.ts";
import { ApiError, api } from "../lib/api.ts";
import { h, icon, svg } from "../lib/dom.ts";
import { address, ago, bytes, clock, duration, fingerprintGroups, parseLogLines, pct, percent, shortCommit, words } from "../lib/format.ts";
import { THRESHOLD, initialPull, pullDone, pullEnd, pullMove, pullStart } from "../lib/pull.ts";
import type { PullState } from "../lib/pull.ts";
import type { DeployStatus, ProjectState, Sample, ServerCard, ServerInput, ServiceState } from "../lib/types.ts";

export function renderServerScreen(ctx: Ctx): HTMLElement {
  const r = ctx.store.route;
  const c = findCard(ctx.store, r.id);
  if (r.view === "edit") return renderEdit(ctx, c);
  if (!c) return renderList(ctx);
  if (r.view === "hostkey") return renderHostKey(ctx, c);
  if (r.view === "mismatch") return renderMismatch(ctx, c);
  return renderDetail(ctx, c);
}

// ---------- list ----------

let pull: PullState = initialPull;

function lampEl(l: Lamp): HTMLElement {
  return h("div", { class: `lamp ${l.level}`, "data-lamp": l.id, "data-level": l.level }, h("span", { class: "label" }, l.label), h("span", { class: "value" }, l.value));
}

function tile(ctx: Ctx, c: ServerCard): HTMLElement {
  const ls = lamps(c);
  const busy = ctx.store.busy.has(c.id);
  const now = Date.now();
  const foot = c.stale
    ? h("span", { class: "stale" }, `LAST READING ${c.report ? clock(c.report.refreshed_at) : "--"} - STALE`)
    : h("span", {}, c.report ? `UPDATED ${clock(c.report.refreshed_at)} (${ago(c.report.refreshed_at, now)})` : c.link.kind === "idle" ? "NOT CONNECTED - OPEN TO CONNECT" : "NO READING YET");
  const source = c.report?.health?.source === "fixture" ? h("span", { class: "plate" }, "TEST SERVER") : null;
  return h(
    "button",
    {
      class: "tile",
      "data-server": c.name,
      on: { click: () => ctx.go({ view: "server", id: c.id }) },
    },
    // The name comes from the content: the visible name and address, the lamps spelled out for
    // screen readers (the lamp grid itself is hidden from them), and the footer.
    h("div", { class: "tile-head" }, h("span", { class: "tile-name" }, c.name), h("span", { class: "tile-addr" }, address(c.host, c.port))),
    h("div", { class: "lamps", "aria-hidden": "true" }, ls.map(lampEl)),
    h("span", { class: "sr-only" }, `${ls.map((l) => l.spoken).join(". ")}.${c.stale ? " Readings are stale." : ""}`),
    h("div", { class: "tile-foot" }, foot, busy ? h("span", {}, "WORKING...") : source),
  );
}

function renderList(ctx: Ctx): HTMLElement {
  const cards = ctx.store.overview?.servers ?? [];
  const indicator = h("div", { class: "pull", "aria-hidden": "true", "data-test": "pull" });
  const paintPull = () => {
    indicator.style.height = `${pull.phase === "refreshing" ? 32 : pull.distance}px`;
    indicator.className = `pull${pull.phase === "armed" ? " armed" : ""}`;
    indicator.textContent = pull.phase === "armed" ? "RELEASE TO REFRESH" : pull.phase === "refreshing" ? "REFRESHING..." : pull.distance > 8 ? "PULL TO REFRESH" : "";
  };
  if (ctx.store.refreshing) pull = { ...initialPull, phase: "refreshing" };
  else if (pull.phase === "refreshing") pull = pullDone();
  paintPull();
  const list = h(
    "div",
    { class: "server-list", "data-test": "server-list" },
    cards.length === 0
      ? h(
          "div",
          { class: "empty" },
          h("p", {}, h("strong", {}, "NO SERVERS YET")),
          h(
            "ol",
            {},
            h("li", {}, "Make a key in VAULT (it never leaves this device)."),
            h("li", {}, "Add its public key to ~/.ssh/authorized_keys on the server."),
            h("li", {}, "Add the server here. The first connection shows its host key for you to confirm."),
          ),
          h("button", { class: "btn primary block", on: { click: () => ctx.go({ view: "edit", id: null }) } }, icon("plus"), "ADD SERVER"),
        )
      : cards.map((c) => tile(ctx, c)),
  );
  const wrap = h(
    "section",
    { "aria-labelledby": "servers-h" },
    h(
      "div",
      { class: "section-head" },
      h("h2", { id: "servers-h" }, `SERVERS ${cards.length ? `(${cards.length})` : ""}`),
      h(
        "button",
        { class: "btn", "aria-label": "Refresh all servers", "data-test": "refresh-all", disabled: ctx.store.refreshing, on: { click: () => void ctx.refreshAll(true) } },
        icon("refresh"),
        "REFRESH",
      ),
      h("button", { class: "btn", "aria-label": "Add server", "data-test": "add-server", on: { click: () => ctx.go({ view: "edit", id: null }) } }, icon("plus")),
    ),
    indicator,
    list,
  );
  // Pull to refresh with a finger or a mouse, from the top of the list.
  const scroller = () => document.getElementById("screen");
  const start = (x: number, y: number) => {
    pull = pullStart(pull, x, y, scroller()?.scrollTop ?? 0);
  };
  const move = (x: number, y: number) => {
    if (pull.phase !== "pulling" && pull.phase !== "armed") return;
    pull = pullMove(pull, x, y);
    paintPull();
  };
  const end = () => {
    const [next, go] = pullEnd(pull);
    pull = next;
    paintPull();
    if (go) void ctx.refreshAll(true);
  };
  wrap.addEventListener("pointerdown", (e) => {
    if (e.pointerType !== "touch") start(e.clientX, e.clientY);
  });
  wrap.addEventListener("pointermove", (e) => {
    if (e.pointerType !== "touch") move(e.clientX, e.clientY);
  });
  wrap.addEventListener("pointerup", (e) => {
    if (e.pointerType !== "touch") end();
  });
  wrap.addEventListener("pointerleave", (e) => {
    if (e.pointerType !== "touch" && (pull.phase === "pulling" || pull.phase === "armed")) end();
  });
  wrap.addEventListener("touchstart", (e) => start(e.touches[0].clientX, e.touches[0].clientY), { passive: true });
  wrap.addEventListener("touchmove", (e) => move(e.touches[0].clientX, e.touches[0].clientY), { passive: true });
  wrap.addEventListener("touchend", end, { passive: true });
  // A drag that ends in a click on a tile should not also open the tile.
  wrap.addEventListener(
    "click",
    (e) => {
      if (pull.phase === "refreshing" && ctx.store.refreshing) e.stopPropagation();
    },
    true,
  );
  void THRESHOLD;
  return wrap;
}

// ---------- detail ----------

function readout(label: string, big: string, sub: string, level: Level = "normal", test?: string): HTMLElement {
  return h(
    "div",
    { class: `readout ${level === "caution" || level === "warning" ? level : ""}`, "data-test": test, role: "group", "aria-label": `${label} ${big}${sub ? `, ${sub}` : ""}${level === "caution" || level === "warning" ? `, ${level}` : ""}` },
    h("div", { class: "label", "aria-hidden": "true" }, label),
    h("div", { class: "big", "aria-hidden": "true" }, big),
    h("div", { class: "sub", "aria-hidden": "true" }, sub),
  );
}

function chart(history: Sample[]): HTMLElement {
  const W = 360;
  const H = 116;
  const el = svg("svg", { class: "chart", viewBox: `0 0 ${W} ${H}`, preserveAspectRatio: "none", role: "img" });
  const last = history.at(-1);
  el.setAttribute(
    "aria-label",
    history.length ? `CPU and memory over the last ${history.length} samples. Latest CPU ${pct(last?.cpu_pct)}, memory ${pct(last?.mem_pct)}.` : "No history yet",
  );
  for (const g of [25, 50, 75]) el.appendChild(svg("line", { class: "grid", x1: 0, x2: W, y1: H - (g / 100) * H, y2: H - (g / 100) * H }));
  el.appendChild(svg("line", { class: "limit", x1: 0, x2: W, y1: H - (LIMITS.cpu.caution / 100) * H, y2: H - (LIMITS.cpu.caution / 100) * H }));
  if (history.length >= 2) {
    const pts = (pick: (s: Sample) => number) =>
      history.map((s, i) => `${((i / (history.length - 1)) * W).toFixed(1)},${(H - (Math.min(100, Math.max(0, pick(s))) / 100) * H).toFixed(1)}`).join(" ");
    el.appendChild(svg("polyline", { class: "mem", points: pts((s) => s.mem_pct) }));
    el.appendChild(svg("polyline", { class: "cpu", points: pts((s) => s.cpu_pct) }));
  }
  return el as unknown as HTMLElement;
}

function gauge(p: number | null, limits: { caution: number; warning: number }): HTMLElement {
  const lit = p === null ? 0 : Math.round(p / 5);
  return h(
    "div",
    { class: "gauge", "aria-hidden": "true" },
    Array.from({ length: 20 }, (_, i) => {
      const segPct = (i + 1) * 5;
      const tone = segPct > limits.warning ? " warning" : segPct > limits.caution ? " caution" : "";
      return h("span", { class: `seg${i < lit ? ` fill${tone}` : ""}` });
    }),
  );
}

const SERVICE_CAP: Record<ServiceState, [string, Level]> = { up: ["UP", "normal"], down: ["DOWN", "warning"], unknown: ["UNKNOWN", "caution"] };
const PROJECT_CAP: Record<ProjectState, [string, Level]> = {
  live: ["LIVE", "on"],
  deploying: ["DEPLOYING", "caution"],
  failed: ["FAILED", "warning"],
  degraded: ["DEGRADED", "caution"],
  unknown: ["NO DATA", "off"],
};
export const DEPLOY_CAP: Record<DeployStatus, [string, Level]> = {
  started: ["STARTED", "caution"],
  succeeded: ["SUCCEEDED", "on"],
  failed: ["FAILED", "warning"],
  rolled_back: ["ROLLED BACK", "caution"],
};

export function cap(text: string, level: Level): HTMLElement {
  return h("span", { class: `cap ${level}`, "data-level": level }, text);
}

function linkPanel(ctx: Ctx, c: ServerCard): HTMLElement | null {
  const l = c.link;
  switch (l.kind) {
    case "connected":
      return null;
    case "idle":
      return h(
        "div",
        { class: "panel" },
        h("p", {}, c.pin ? "Not connected in this session." : "Never connected. The first connection shows the server's host key for you to check before anything is sent."),
        h("button", { class: "btn primary block", "data-test": "connect", on: { click: () => connect(ctx, c) } }, "CONNECT"),
      );
    case "unknown_host":
      return h(
        "div",
        { class: "panel caution" },
        h("p", {}, h("strong", {}, "HOST KEY NOT YET TRUSTED. "), "Check the fingerprint before logging in."),
        h("button", { class: "btn primary block", "data-test": "verify-key", on: { click: () => ctx.go({ view: "hostkey", id: c.id }) } }, "VERIFY HOST KEY"),
      );
    case "mismatch":
      return h(
        "div",
        { class: "panel warning", role: "alert" },
        h("p", {}, h("strong", {}, "HOST KEY CHANGED. CONNECTION BLOCKED. "), "Nothing was sent to the server."),
        h("button", { class: "btn danger block", "data-test": "mismatch-details", on: { click: () => ctx.go({ view: "mismatch", id: c.id }) } }, "SEE BOTH KEYS"),
      );
    case "auth_rejected":
      return h(
        "div",
        { class: "panel warning" },
        h("p", {}, h("strong", {}, "THE SERVER REFUSED THE KEY. "), `Add this line to ~/.ssh/authorized_keys of ${c.user} on the server, then connect again:`),
        h("code", { class: "code", "data-test": "public-key" }, l.public_key),
        h("div", { class: "row", style: undefined }, h("button", { class: "btn primary", on: { click: () => connect(ctx, c) } }, "CONNECT AGAIN")),
      );
    case "unreachable":
      return h(
        "div",
        { class: "panel warning" },
        h("p", {}, h("strong", {}, "NO LINK. "), l.message, c.stale ? " Readings below are the last ones received." : ""),
        h("button", { class: "btn block", on: { click: () => connect(ctx, c) } }, "TRY AGAIN"),
      );
    case "certificate":
      return h("div", { class: "panel warning" }, h("p", {}, "The server presented an SSH host certificate. Ronin Pocket pins plain host keys only and did not log in."));
    case "error":
      return h("div", { class: "panel warning" }, h("p", {}, h("strong", {}, "FAULT. "), l.message), h("button", { class: "btn block", on: { click: () => connect(ctx, c) } }, "TRY AGAIN"));
  }
}

function connect(ctx: Ctx, c: ServerCard): void {
  void ctx.withServer(c.id, async () => {
    const next = await api.connect(c.id);
    ctx.updateCard(next);
    if (next.link.kind === "unknown_host") ctx.go({ view: "hostkey", id: c.id });
    else if (next.link.kind === "mismatch") ctx.go({ view: "mismatch", id: c.id });
    return next;
  });
}

function renderDetail(ctx: Ctx, c: ServerCard): HTMLElement {
  const report = c.report;
  const health = report?.health ?? null;
  const busy = ctx.store.busy.has(c.id);
  const cpu = health?.cpu.usage_pct ?? null;
  const mem = health ? percent(health.memory.used_bytes, health.memory.total_bytes) : null;
  const now = Date.now();
  const parts: (HTMLElement | null)[] = [];
  parts.push(
    h(
      "div",
      { class: "back" },
      h("button", { class: "btn", "aria-label": "Back to servers", on: { click: () => ctx.go({ view: "list", id: null }) } }, icon("back")),
      h("h2", { "data-test": "detail-name" }, c.name),
      h(
        "button",
        { class: "btn", "aria-label": `Refresh ${c.name}`, disabled: busy || c.link.kind === "mismatch", "data-test": "refresh-one", on: { click: () => void ctx.withServer(c.id, () => api.refresh(c.id)) } },
        icon("refresh"),
      ),
    ),
  );
  parts.push(
    h(
      "dl",
      { class: "kv", style: undefined },
      h("dt", {}, "ADDRESS"),
      h("dd", { class: "mono" }, `${c.user}@${address(c.host, c.port)}`),
      h("dt", {}, "HOST KEY"),
      h("dd", { class: "mono", "data-test": "pinned-fp" }, c.pin ? `${c.pin.fingerprint}` : "not pinned yet"),
      h("dt", {}, "KEY"),
      h("dd", {}, c.key_label || c.key_id),
      h("dt", {}, "AGENT"),
      h(
        "dd",
        {},
        report?.agent
          ? `pocket-agent ${report.agent.agent_version}${report.agent.label ? ` - ${report.agent.label}` : ""}`
          : c.agent_port
            ? c.agent_enrolled
              ? `port ${c.agent_port}, not answering`
              : `port ${c.agent_port}, not enrolled`
            : "none: readings come from SSH commands",
      ),
    ),
  );
  parts.push(h("div", { style: undefined, class: "spacer" }));
  parts.push(linkPanel(ctx, c));
  if (busy) parts.push(h("p", { class: "note", role: "status" }, "WORKING..."));
  if (health?.source === "fixture") {
    parts.push(
      h(
        "p",
        {},
        h("span", { class: "plate", "data-test": "fixture-plate" }, "TEST SERVER - SCRIPTED DATA"),
        " ",
        h("span", { class: "note" }, "These readings come from the Ronin Pocket test server, not a real machine."),
      ),
    );
  }
  if (c.stale) parts.push(h("p", { class: "problem" }, `STALE: last reading ${report ? clock(report.refreshed_at) : ""}.`));
  if (health) {
    parts.push(
      h(
        "div",
        { class: "readouts", "data-test": "readouts" },
        readout("CPU", pct(cpu), `${health.cpu.cores} cores`, levelFor(cpu, LIMITS.cpu), "cpu"),
        readout("MEMORY", pct(mem), `${bytes(health.memory.used_bytes)} / ${bytes(health.memory.total_bytes)}`, levelFor(mem, LIMITS.mem), "mem"),
        readout("LOAD", health.cpu.load ? health.cpu.load[0].toFixed(2) : "--", health.cpu.load ? `5m ${health.cpu.load[1].toFixed(2)}  15m ${health.cpu.load[2].toFixed(2)}` : "not reported", "normal"),
        readout("UPTIME", duration(health.uptime_s), health.hostname, "normal"),
      ),
    );
    if (report && report.history.length) {
      parts.push(chart(report.history));
      parts.push(
        h(
          "div",
          { class: "legend", "aria-hidden": "true" },
          h("span", {}, "SOLID: CPU"),
          h("span", {}, "DASHED: MEMORY"),
          h("span", {}, `AMBER: ${LIMITS.cpu.caution}%`),
          h("span", {}, `${report.history.length} SAMPLES`),
        ),
      );
    }
    parts.push(
      h(
        "section",
        { class: "panel", "aria-labelledby": "disks-h" },
        h("h3", { id: "disks-h" }, "DISKS"),
        health.disks.length === 0
          ? h("p", { class: "note" }, "No disks reported.")
          : h(
              "ul",
              { class: "list" },
              health.disks.map((d) => {
                const p = percent(d.used_bytes, d.total_bytes);
                const lvl = levelFor(p, LIMITS.disk);
                return h(
                  "li",
                  { class: "item" },
                  h("span", { class: "sr-only" }, `Disk ${d.mount}: ${pct(p)} used of ${bytes(d.total_bytes)}${lvl === "caution" || lvl === "warning" ? `, ${lvl}` : ""}`),
                  h(
                    "div",
                    { class: "main", "aria-hidden": "true" },
                    h("div", { class: "title mono" }, `${d.mount}  ${pct(p)}`),
                    gauge(p, LIMITS.disk),
                    h("div", { class: "meta" }, `${bytes(d.used_bytes)} of ${bytes(d.total_bytes)} - ${d.filesystem}`),
                  ),
                );
              }),
            ),
      ),
    );
    parts.push(h("p", { class: "note" }, `${health.os} - read ${ago(health.collected_at, now)} ago`));
  }
  if (report) {
    parts.push(
      h(
        "section",
        { class: "panel", "aria-labelledby": "svc-h" },
        h("h3", { id: "svc-h" }, "SERVICES"),
        report.services.length === 0
          ? h("p", { class: "note" }, c.agent_enrolled ? "The agent checks no services. Add [[service]] entries to its config." : "Add systemd units in EDIT, or enrol the agent.")
          : h(
              "ul",
              { class: "list", "data-test": "services" },
              report.services.map((s) => {
                const [text, lvl] = SERVICE_CAP[s.state];
                return h(
                  "li",
                  { class: "item", "data-service": s.name },
                  cap(text, lvl),
                  h(
                    "div",
                    { class: "main" },
                    h("div", { class: "title" }, s.name),
                    h("div", { class: "meta" }, `${s.kind} ${s.target}${s.latency_ms !== null ? ` - ${s.latency_ms} ms` : ""}${s.detail ? ` - ${s.detail}` : ""}`),
                  ),
                );
              }),
            ),
      ),
    );
    if (report.projects.length) {
      parts.push(
        h(
          "section",
          { class: "panel", "aria-labelledby": "proj-h" },
          h("h3", { id: "proj-h" }, "PROJECTS"),
          h(
            "ul",
            { class: "list", "data-test": "projects" },
            report.projects.map((p) => {
              const [text, lvl] = PROJECT_CAP[p.state];
              return h(
                "li",
                { class: "item", "data-project": p.name },
                cap(text, lvl),
                h(
                  "div",
                  { class: "main" },
                  h("div", { class: "title" }, `${p.name} - ${p.environment}`),
                  h(
                    "div",
                    { class: "meta" },
                    `${p.version ?? "no version"}${p.commit ? ` @ ${shortCommit(p.commit)}` : ""}${p.last_deploy ? ` - last deploy ${ago(p.last_deploy.at, now)} ago (${p.last_deploy.status.replace("_", " ")})` : ""}`,
                  ),
                ),
              );
            }),
          ),
        ),
      );
    }
    for (const p of report.problems) parts.push(h("p", { class: "problem" }, p));
  }
  if (c.agent_port && !c.agent_enrolled && c.link.kind === "connected") {
    parts.push(
      h(
        "div",
        { class: "panel" },
        h("h3", {}, "ENROL THE AGENT"),
        h("p", { class: "note" }, `Runs "pocket-agent token" over this SSH connection and keeps the token in the vault. The agent must run on the server and listen on 127.0.0.1:${c.agent_port}.`),
        h("button", { class: "btn primary block", "data-test": "enroll", disabled: busy, on: { click: () => void ctx.withServer(c.id, () => api.enroll(c.id, null)) } }, "ENROL AGENT"),
      ),
    );
  }
  parts.push(
    h(
      "div",
      { class: "row" },
      h(
        "button",
        {
          class: "btn",
          "data-test": "open-logs",
          on: {
            click: () => {
              ctx.store.logServer = c.id;
              ctx.go({ tab: "logs", view: "list", id: null });
            },
          },
        },
        "LOGS",
      ),
      h("button", { class: "btn", "data-test": "edit-server", on: { click: () => ctx.go({ view: "edit", id: c.id }) } }, "EDIT"),
      c.link.kind === "connected"
        ? h("button", { class: "btn", "data-test": "disconnect", on: { click: () => void ctx.withServer(c.id, () => api.disconnect(c.id)) } }, "DISCONNECT")
        : null,
    ),
  );
  return h("section", { "aria-label": `Server ${c.name}`, "data-test": "server-detail" }, parts);
}

// ---------- host key ----------

function fingerprint(fp: string, other?: string): HTMLElement {
  const groups = fingerprintGroups(fp);
  const otherGroups = other ? fingerprintGroups(other) : null;
  return h(
    "div",
    { class: "fp", role: "img", "aria-label": `Fingerprint ${fp.split("").join(" ")}` },
    groups.map((g, i) =>
      i === 0 && g.endsWith(":")
        ? h("span", { class: "prefix", "aria-hidden": "true" }, g.slice(0, -1))
        : h("span", { class: otherGroups && otherGroups[i] !== g ? "diff" : "", "aria-hidden": "true" }, g),
    ),
  );
}

function renderHostKey(ctx: Ctx, c: ServerCard): HTMLElement {
  if (c.link.kind !== "unknown_host") return renderDetail(ctx, c);
  const presented = c.link.presented;
  const busy = ctx.store.busy.has(c.id);
  return h(
    "section",
    { "aria-labelledby": "hk-h", "data-test": "hostkey-screen" },
    h("div", { class: "back" }, h("button", { class: "btn", "aria-label": "Back", on: { click: () => ctx.go({ view: "server", id: c.id }) } }, icon("back")), h("h2", { id: "hk-h" }, "VERIFY HOST KEY")),
    h("div", { class: "lamp caution", role: "img", "aria-label": "Host key not trusted yet, caution" }, h("span", { class: "label" }, "FIRST CONTACT"), h("span", { class: "value" }, "CHECK THE KEY")),
    h(
      "p",
      {},
      `First connection to ${c.name} at `,
      h("span", { class: "mono" }, address(c.host, c.port)),
      ". The connection stopped at the host key: nothing has been sent to the server yet.",
    ),
    h("dl", { class: "kv" }, h("dt", {}, "TYPE"), h("dd", { class: "mono" }, presented.algorithm)),
    h("div", { "data-test": "presented-fp", "data-fp": presented.fingerprint }, fingerprint(presented.fingerprint)),
    h("p", { class: "note" }, "Compare it with the server's own fingerprint, read through a channel you already trust (its console, your provider's panel, or an existing session):"),
    h("code", { class: "code" }, "ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub"),
    h("p", { class: "note" }, "Once trusted, this key is pinned in the vault. If the server ever presents another key, Ronin Pocket blocks the connection."),
    h(
      "div",
      { class: "stack" },
      h(
        "button",
        {
          class: "btn primary block",
          "data-test": "trust",
          disabled: busy,
          on: {
            click: () =>
              void ctx.withServer(c.id, async () => {
                const next = await api.trust(c.id, presented.fingerprint);
                ctx.updateCard(next);
                ctx.go({ view: "server", id: c.id });
                return next;
              }),
          },
        },
        "KEYS MATCH - TRUST AND CONNECT",
      ),
      h("button", { class: "btn block", "data-test": "cancel-trust", on: { click: () => ctx.go({ view: "list", id: null }) } }, "CANCEL"),
    ),
  );
}

let guardLifted = false;

function renderMismatch(ctx: Ctx, c: ServerCard): HTMLElement {
  if (c.link.kind !== "mismatch") {
    guardLifted = false;
    return renderDetail(ctx, c);
  }
  const l = c.link;
  const pinnedOn = new Date(l.pinned.pinned_at);
  return h(
    "section",
    { "aria-labelledby": "mm-h", "data-test": "mismatch-screen" },
    h("div", { class: "back" }, h("button", { class: "btn", "aria-label": "Back", on: { click: () => ctx.go({ view: "server", id: c.id }) } }, icon("back")), h("h2", { id: "mm-h" }, "HOST KEY CHANGED")),
    h("div", { class: "lamp warning", role: "alert" }, h("span", { class: "label" }, "WARNING"), h("span", { class: "value" }, "CONNECTION BLOCKED")),
    h(
      "p",
      {},
      `${c.name} (`,
      h("span", { class: "mono" }, address(c.host, c.port)),
      `) presented a different host key from the one pinned on ${pinnedOn.toISOString().slice(0, 10)}. Ronin Pocket stopped before logging in.`,
    ),
    h("p", { class: "note" }, "This is expected after a reinstall or a planned key rotation. It is also what an interception of the connection looks like. Check with whoever runs the server before going further."),
    h("div", { class: "panel" }, h("h3", {}, `PINNED (${l.pinned.algorithm})`), h("div", { "data-test": "mm-pinned", "data-fp": l.pinned.fingerprint }, fingerprint(l.pinned.fingerprint))),
    h(
      "div",
      { class: "panel warning" },
      h("h3", {}, `PRESENTED NOW (${l.presented.algorithm})`),
      h("div", { "data-test": "mm-presented", "data-fp": l.presented.fingerprint }, fingerprint(l.presented.fingerprint, l.pinned.fingerprint)),
    ),
    h(
      "div",
      { class: "guard" },
      guardLifted
        ? [
            h("p", {}, "Forgetting the pin makes the next connection a first contact again, with the new key shown for you to check."),
            h(
              "div",
              { class: "row" },
              h(
                "button",
                {
                  class: "btn danger",
                  "data-test": "forget-pin",
                  on: {
                    click: async () => {
                      try {
                        const next = await api.forget(c.id, l.pinned.fingerprint);
                        ctx.updateCard(next);
                        guardLifted = false;
                        ctx.toast("PIN FORGOTTEN - VERIFY THE NEW KEY BEFORE TRUSTING IT");
                        ctx.go({ view: "server", id: c.id });
                      } catch (err) {
                        if (err instanceof ApiError) ctx.toast(err.message, "red");
                      }
                    },
                  },
                },
                "FORGET PINNED KEY",
              ),
              h(
                "button",
                {
                  class: "btn",
                  on: {
                    click: () => {
                      guardLifted = false;
                      ctx.render(true);
                    },
                  },
                },
                "CLOSE GUARD",
              ),
            ),
          ]
        : h(
            "button",
            {
              class: "btn block",
              "data-test": "lift-guard",
              on: {
                click: () => {
                  guardLifted = true;
                  ctx.render(true);
                },
              },
            },
            "LIFT GUARD: FORGET THE PIN",
          ),
    ),
  );
}

// ---------- add / edit ----------

function renderEdit(ctx: Ctx, c: ServerCard | null): HTMLElement {
  const keys = ctx.store.overview?.keys ?? [];
  const field = (label: string, id: string, input: HTMLElement, hint?: string) =>
    h("label", { class: "field", for: id }, label, input, hint ? h("span", { class: "hint" }, hint) : null);
  const name = h("input", { id: "f-name", value: c?.name ?? "", autocomplete: "off", required: true, maxlength: 40 });
  const host = h("input", { id: "f-host", value: c?.host ?? "", autocomplete: "off", spellcheck: "false", required: true, inputmode: "url" });
  const port = h("input", { id: "f-port", value: String(c?.port ?? 22), inputmode: "numeric", autocomplete: "off" });
  const user = h("input", { id: "f-user", value: c?.user ?? "", autocomplete: "off", spellcheck: "false", required: true });
  const key = h(
    "select",
    { id: "f-key" },
    keys.map((k) => h("option", { value: k.id, selected: (c?.key_id ?? keys[0]?.id) === k.id }, `${k.label} (${k.fingerprint.slice(7, 19)})`)),
  );
  const agent = h("input", { id: "f-agent", value: c?.agent_port ? String(c.agent_port) : "", inputmode: "numeric", placeholder: "47261", autocomplete: "off" });
  const logs = h("textarea", { id: "f-logs", spellcheck: "false" });
  logs.value = (c?.log_files ?? []).map((l) => `${l.name}=${l.path}`).join("\n");
  const units = h("input", { id: "f-units", value: (c?.units ?? []).join(" "), autocomplete: "off", spellcheck: "false" });
  const error = h("p", { class: "form-error", role: "alert" });
  let confirmDelete = false;
  const del = c
    ? h(
        "button",
        {
          class: "btn danger block",
          "data-test": "delete-server",
          on: {
            click: async () => {
              if (!confirmDelete) {
                confirmDelete = true;
                del!.textContent = "PRESS AGAIN TO DELETE";
                return;
              }
              try {
                await api.deleteServer(c.id);
                await ctx.reload();
                ctx.go({ view: "list", id: null });
              } catch (err) {
                if (err instanceof ApiError) error.textContent = err.message;
              }
            },
          },
        },
        "DELETE SERVER",
      )
    : null;
  const save = async () => {
    error.textContent = "";
    const parsedLogs = parseLogLines(logs.value);
    if (parsedLogs.errors.length) {
      error.textContent = parsedLogs.errors[0];
      return;
    }
    const portNum = Number(port.value.trim());
    const agentText = agent.value.trim();
    const agentNum = agentText ? Number(agentText) : null;
    if (!Number.isInteger(portNum) || portNum < 1 || portNum > 65535) {
      error.textContent = "Port must be a number from 1 to 65535.";
      return;
    }
    if (agentNum !== null && (!Number.isInteger(agentNum) || agentNum < 1 || agentNum > 65535)) {
      error.textContent = "Agent port must be a number from 1 to 65535, or empty.";
      return;
    }
    if (!key.value) {
      error.textContent = "Make a key in VAULT first.";
      return;
    }
    const input: ServerInput = {
      name: name.value.trim(),
      host: host.value.trim(),
      port: portNum,
      user: user.value.trim(),
      key_id: key.value,
      agent_port: agentNum,
      log_files: parsedLogs.logs,
      units: words(units.value),
    };
    try {
      const saved = await api.saveServer(c?.id ?? null, input);
      await ctx.reload();
      ctx.toast(c ? "SERVER SAVED" : "SERVER ADDED - CONNECT TO CHECK ITS HOST KEY");
      ctx.go({ view: "server", id: saved.id });
    } catch (err) {
      error.textContent = err instanceof ApiError ? err.message : String(err);
    }
  };
  return h(
    "section",
    { "aria-labelledby": "edit-h", "data-test": "edit-screen" },
    h(
      "div",
      { class: "back" },
      h("button", { class: "btn", "aria-label": "Back", on: { click: () => ctx.go({ view: c ? "server" : "list", id: c?.id ?? null }) } }, icon("back")),
      h("h2", { id: "edit-h" }, c ? `EDIT ${c.name}` : "ADD SERVER"),
    ),
    keys.length === 0 ? h("p", { class: "problem" }, "There is no key yet. Make one in VAULT first.") : null,
    field("NAME", "f-name", name),
    field("HOST", "f-host", host, "Host name or IP address."),
    field("PORT", "f-port", port),
    field("USER", "f-user", user),
    field("KEY", "f-key", key, "Its public key must be in the user's ~/.ssh/authorized_keys."),
    field("AGENT PORT", "f-agent", agent, "Optional. pocket-agent's port on the server's 127.0.0.1, reached through SSH."),
    field("LOG FILES", "f-logs", logs, "One per line: name=/absolute/path. Followed with tail -F when there is no agent."),
    field("SYSTEMD UNITS", "f-units", units, "Optional, separated by spaces. Checked with systemctl is-active when there is no agent."),
    error,
    h("button", { class: "btn primary block", "data-test": "save-server", on: { click: () => void save() } }, "SAVE"),
    h("div", { style: undefined, class: "spacer" }),
    del,
  );
}
