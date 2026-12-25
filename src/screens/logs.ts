// LOGS tab: follow one log of one server, live. Through the agent the app polls with a cursor;
// without one it runs `tail -F` over SSH. Server text is shown with textContent only, and control
// characters were already made visible on the Rust side.

import type { Ctx } from "../ctx.ts";
import { ApiError, api } from "../lib/api.ts";
import { h, mount } from "../lib/dom.ts";
import type { LogLevel, LogSourceRef, TailEvent } from "../lib/types.ts";

const MAX_LINES = 2000;

interface Entry {
  text: string;
  level: LogLevel | null;
  notice: boolean;
}

let root: HTMLElement | null = null;
let serverId: string | null = null;
let tail: number | null = null;
let startToken = 0;
let entries: Entry[] = [];
let paused = false;
let held = 0;
let levelFilter: "all" | "warn" | "error" = "all";
let textFilter = "";
let sources: LogSourceRef[] = [];
let source: LogSourceRef | null = null;
let live = false;

let pane: HTMLElement;
let sourceChips: HTMLElement;
let liveBtn: HTMLButtonElement;
let statusLine: HTMLElement;

export function stopLogs(): void {
  startToken++;
  if (tail !== null) void api.stopTail(tail).catch(() => undefined);
  tail = null;
  root = null;
  live = false;
}

function passes(e: Entry): boolean {
  if (e.notice) return true;
  if (levelFilter === "error" && e.level !== "error") return false;
  if (levelFilter === "warn" && e.level !== "error" && e.level !== "warn") return false;
  return !textFilter || e.text.toLowerCase().includes(textFilter);
}

function lineEl(e: Entry): HTMLElement {
  return h("div", { class: `ln${e.notice ? " notice" : e.level ? ` ${e.level}` : ""}` }, e.text);
}

function atBottom(): boolean {
  return pane.scrollHeight - pane.scrollTop - pane.clientHeight < 32;
}

function redrawPane(): void {
  mount(pane, entries.filter(passes).map(lineEl));
  pane.scrollTop = pane.scrollHeight;
}

function paintStatus(): void {
  liveBtn.setAttribute("aria-pressed", paused ? "false" : "true");
  mount(liveBtn, h("span", { class: `live-dot${live && !paused ? " on" : ""}`, "aria-hidden": "true" }), paused ? ` PAUSED${held ? ` (${held})` : ""}` : live ? " LIVE" : " STOPPED");
}

function add(list: Entry[]): void {
  const follow = atBottom();
  for (const e of list) {
    entries.push(e);
    if (!paused && passes(e)) pane.appendChild(lineEl(e));
  }
  if (paused) held += list.length;
  if (entries.length > MAX_LINES) {
    entries = entries.slice(entries.length - MAX_LINES);
    while (pane.childElementCount > MAX_LINES) pane.firstElementChild?.remove();
  }
  if (!paused && follow) pane.scrollTop = pane.scrollHeight;
  paintStatus();
}

function onEvent(e: TailEvent): void {
  if (e.kind === "lines") add(e.lines.map((l) => ({ text: l.text, level: l.level, notice: false })));
  else if (e.kind === "notice") add([{ text: `NOTICE: ${e.text}`, level: null, notice: true }]);
  else {
    live = false;
    add([{ text: `ENDED: ${e.reason}`, level: null, notice: true }]);
  }
}

async function start(ctx: Ctx, src: LogSourceRef): Promise<void> {
  if (!serverId) return;
  if (tail !== null) void api.stopTail(tail).catch(() => undefined);
  tail = null;
  const token = ++startToken;
  source = src;
  entries = [];
  held = 0;
  paused = false;
  mount(pane);
  paintChips(ctx);
  statusLine.textContent = `${src.name} via ${src.via === "agent" ? "pocket-agent" : "tail -F over SSH"}`;
  try {
    live = true;
    paintStatus();
    const id = await api.follow(serverId, src, 200, (ev) => {
      if (token === startToken) onEvent(ev);
    });
    if (token !== startToken) void api.stopTail(id).catch(() => undefined);
    else tail = id;
  } catch (err) {
    live = false;
    paintStatus();
    if (token === startToken) add([{ text: `CANNOT FOLLOW: ${err instanceof ApiError ? err.message : String(err)}`, level: null, notice: true }]);
  }
}

function paintChips(ctx: Ctx): void {
  mount(
    sourceChips,
    sources.map((s) =>
      h(
        "button",
        {
          class: "chip",
          "aria-pressed": source?.name === s.name && source.via === s.via ? "true" : "false",
          "data-source": s.name,
          on: { click: () => void start(ctx, s) },
        },
        `${s.name}${s.via === "ssh" ? " (SSH)" : ""}`,
      ),
    ),
  );
}

async function loadSources(ctx: Ctx): Promise<void> {
  if (!serverId) return;
  const token = startToken;
  statusLine.textContent = "Reading the server's logs...";
  try {
    const res = await api.logSources(serverId);
    if (token !== startToken) return;
    sources = res.sources;
    paintChips(ctx);
    if (res.problem) add([{ text: `NOTICE: ${res.problem}`, level: null, notice: true }]);
    if (sources.length === 0) {
      statusLine.textContent = "This server has no logs set up: add log files in EDIT, or [[log]] entries to the agent's config.";
      return;
    }
    await start(ctx, sources[0]);
  } catch (err) {
    if (token !== startToken) return;
    statusLine.textContent = err instanceof ApiError ? err.message : String(err);
  }
}

export function renderLogs(ctx: Ctx): HTMLElement {
  const servers = (ctx.store.overview?.servers ?? []).filter((s) => s.pin);
  const wanted = ctx.store.logServer && servers.some((s) => s.id === ctx.store.logServer) ? ctx.store.logServer : (servers.find((s) => s.link.kind === "connected") ?? servers[0])?.id ?? null;
  if (root && serverId === wanted) return root;
  stopLogs();
  serverId = wanted;
  ctx.store.logServer = wanted;
  sources = [];
  source = null;
  entries = [];
  pane = h("div", { class: "logpane", role: "log", "aria-live": "off", "aria-label": "Log lines", tabindex: "0", "data-test": "logpane" });
  sourceChips = h("div", { class: "chips", role: "group", "aria-label": "Log sources", "data-test": "log-sources" });
  statusLine = h("p", { class: "note", "data-test": "log-status" });
  liveBtn = h("button", {
    class: "chip",
    "data-test": "live-toggle",
    on: {
      click: () => {
        paused = !paused;
        if (!paused) {
          held = 0;
          redrawPane();
        }
        paintStatus();
      },
    },
  });
  const levelBtn = (value: typeof levelFilter, label: string) =>
    h(
      "button",
      {
        class: "chip",
        "aria-pressed": levelFilter === value ? "true" : "false",
        "data-level-filter": value,
        on: {
          click: (ev: MouseEvent) => {
            levelFilter = value;
            for (const b of (ev.currentTarget as HTMLElement).parentElement?.querySelectorAll("[data-level-filter]") ?? []) b.setAttribute("aria-pressed", b === ev.currentTarget ? "true" : "false");
            redrawPane();
          },
        },
      },
      label,
    );
  const filter = h("input", {
    type: "search",
    placeholder: "FILTER",
    "aria-label": "Show only lines containing",
    value: textFilter,
    on: {
      input: (ev: Event) => {
        textFilter = (ev.target as HTMLInputElement).value.trim().toLowerCase();
        redrawPane();
      },
    },
  });
  root = h(
    "section",
    { class: "logs-screen", "aria-labelledby": "logs-h", "data-test": "logs-screen" },
    h("h2", { id: "logs-h", class: "sr-only" }, "LOGS"),
    servers.length === 0
      ? h("div", { class: "empty" }, h("p", {}, "Connect to a server first: its logs are followed over the same SSH connection."))
      : [
          h(
            "div",
            { class: "chips", role: "group", "aria-label": "Server" },
            servers.map((s) =>
              h(
                "button",
                {
                  class: "chip",
                  "aria-pressed": s.id === serverId ? "true" : "false",
                  "data-log-server": s.name,
                  on: {
                    click: () => {
                      ctx.store.logServer = s.id;
                      stopLogs();
                      ctx.render(true);
                    },
                  },
                },
                s.name,
              ),
            ),
          ),
          sourceChips,
          h("div", { class: "chips", role: "group", "aria-label": "Follow and level" }, liveBtn, levelBtn("all", "ALL"), levelBtn("warn", "WARN+"), levelBtn("error", "ERROR")),
          h("div", { class: "logbar" }, filter),
          statusLine,
          pane,
        ],
  );
  paintStatus();
  if (serverId) void loadSources(ctx);
  return root;
}
