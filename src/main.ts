// Ronin Pocket: the shell around the screens (top bar with the master caution and master warning
// lights, the link banner, the bottom navigation and the toast), the refresh loop and routing.

import "@fontsource/b612/400.css";
import "@fontsource/b612/700.css";
import "@fontsource/b612-mono/400.css";
import "@fontsource/b612-mono/700.css";
import "./styles.css";

import { acknowledge, alerts, masterLit } from "./lib/annunciator.ts";
import { ApiError, api, whenLocked } from "./lib/api.ts";
import { h, icon, mount } from "./lib/dom.ts";
import { clock } from "./lib/format.ts";
import type { FeedItem, ServerCard, Theme } from "./lib/types.ts";
import type { Ctx, Route, Store, Tab } from "./ctx.ts";
import { renderUnlock } from "./screens/unlock.ts";
import { renderServerScreen } from "./screens/servers.ts";
import { renderDeploys } from "./screens/deploys.ts";
import { renderLogs, stopLogs } from "./screens/logs.ts";
import { renderVault } from "./screens/vault.ts";

const store: Store = {
  status: null,
  overview: null,
  feed: { items: [], unread: 0 },
  route: { tab: "servers", view: "list", id: null },
  acked: new Set(),
  busy: new Set(),
  refreshing: false,
  lastRefreshAt: 0,
  online: navigator.onLine,
  logServer: null,
};

const root = document.getElementById("app") as HTMLElement;
let screenEl: HTMLElement | null = null;
let screenKey = "";
let refreshTimer: number | undefined;
let toastTimer: number | undefined;
/** Deploy events already announced, so each one is toasted once. */
const announced = new Set<string>();
let feedPrimed = false;

const TABS: { tab: Tab; label: string; icon: "servers" | "deploys" | "logs" | "vault" }[] = [
  { tab: "servers", label: "SERVERS", icon: "servers" },
  { tab: "deploys", label: "DEPLOYS", icon: "deploys" },
  { tab: "logs", label: "LOGS", icon: "logs" },
  { tab: "vault", label: "VAULT", icon: "vault" },
];

function applyTheme(theme: Theme | undefined): void {
  // The lock screen has no settings yet (they are inside the vault): it is always night.
  const t = theme ?? "night";
  const night = t === "night" || (t === "auto" && !window.matchMedia("(prefers-color-scheme: light)").matches);
  document.documentElement.dataset.theme = night ? "night" : "day";
}

const ctx: Ctx = {
  store,
  go(route: Partial<Route>) {
    const next: Route = { ...store.route, ...route };
    if (route.tab && route.tab !== store.route.tab && !route.view) {
      next.view = "list";
      next.id = null;
    }
    if (store.route.tab === "logs" && next.tab !== "logs") stopLogs();
    store.route = next;
    render(true);
    screenEl?.focus({ preventScroll: true });
    screenEl?.scrollTo({ top: 0 });
  },
  render,
  refreshAll,
  reload,
  updateCard(card: ServerCard) {
    const list = store.overview?.servers;
    if (!list) return;
    const i = list.findIndex((s) => s.id === card.id);
    if (i >= 0) list[i] = card;
    else list.push(card);
  },
  toast,
  async withServer(id: string, fn: () => Promise<ServerCard | void>) {
    store.busy.add(id);
    render();
    try {
      const card = await fn();
      if (card) ctx.updateCard(card);
    } catch (err) {
      if (err instanceof ApiError && err.code !== "locked") toast(err.message, "red");
    } finally {
      store.busy.delete(id);
      render(true);
    }
  },
};

function toast(text: string, tone?: "red" | "green"): void {
  const el = document.getElementById("toast");
  if (!el) return;
  el.className = `toast${tone ? ` ${tone}` : ""}`;
  el.textContent = text;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    el.textContent = "";
  }, 4500);
}

async function boot(): Promise<void> {
  store.status = await api.status();
  applyTheme(store.status.settings?.theme);
  if (store.status.vault === "unlocked") await reload();
  render(true);
  // Read by scripts/measure.mjs: time from the start of navigation to the first screen.
  performance.mark("ronin:first-screen");
}

/** Reads everything again after an unlock or an edit. */
async function reload(): Promise<void> {
  try {
    store.status = await api.status();
    if (store.status.vault !== "unlocked") {
      store.overview = null;
      render(true);
      return;
    }
    store.overview = await api.overview();
    applyTheme(store.overview.settings.theme);
    store.feed = await api.feed();
    primeFeed(store.feed.items);
    scheduleRefresh();
  } catch (err) {
    if (!(err instanceof ApiError && err.code === "locked")) throw err;
  }
}

function primeFeed(items: FeedItem[]): void {
  for (const i of items) announced.add(`${i.server_id}:${i.event.seq}`);
  feedPrimed = true;
}

/** Toasts deploy events not seen before; returns whether it did. */
function announceNew(items: FeedItem[]): boolean {
  const fresh = items.filter((i) => i.unread && !announced.has(`${i.server_id}:${i.event.seq}`));
  for (const i of items) announced.add(`${i.server_id}:${i.event.seq}`);
  if (!feedPrimed || fresh.length === 0) return false;
  const e = fresh[0].event;
  const tone = e.status === "failed" ? "red" : e.status === "succeeded" ? "green" : undefined;
  const more = fresh.length > 1 ? ` (+${fresh.length - 1} more)` : "";
  toast(`DEPLOY ${e.project} ${e.version} ${e.status.replace("_", " ").toUpperCase()} on ${fresh[0].server_name}${more}`, tone);
  return true;
}

function scheduleRefresh(): void {
  window.clearTimeout(refreshTimer);
  const seconds = store.overview?.settings.refresh_seconds ?? 30;
  refreshTimer = window.setTimeout(() => {
    void refreshAll(false);
  }, seconds * 1000);
}

async function refreshAll(manual: boolean): Promise<void> {
  if (store.status?.vault !== "unlocked" || store.refreshing) return;
  store.refreshing = true;
  render();
  try {
    const cards = await api.refreshAll();
    if (store.overview) store.overview.servers = cards;
    store.feed = await api.feed();
    const announcedDeploy = announceNew(store.feed.items);
    store.lastRefreshAt = Date.now();
    if (manual && !announcedDeploy) {
      const down = cards.filter((c) => c.link.kind === "unreachable").length;
      toast(down ? `REFRESHED ${clock(Date.now())} - ${down} NO LINK` : `REFRESHED ${clock(Date.now())}`);
    }
  } catch (err) {
    if (err instanceof ApiError && err.code !== "locked" && manual) toast(err.message, "red");
  } finally {
    store.refreshing = false;
    render();
    if (store.status?.vault === "unlocked") scheduleRefresh();
  }
}

// The vault can lock without the page asking (auto-lock after inactivity): look every few seconds.
window.setInterval(() => {
  if (store.status?.vault !== "unlocked") return;
  void api
    .status()
    .then((s) => {
      if (s.vault !== "unlocked") lockedElsewhere();
    })
    .catch(() => undefined);
}, 3000);

whenLocked(() => lockedElsewhere());

function lockedElsewhere(): void {
  window.clearTimeout(refreshTimer);
  stopLogs();
  store.overview = null;
  store.feed = { items: [], unread: 0 };
  store.acked.clear();
  announced.clear();
  feedPrimed = false;
  void api.status().then((s) => {
    store.status = s;
    store.route = { tab: "servers", view: "list", id: null };
    render(true);
  });
}

// ---------- the shell ----------

function masterButtons(): HTMLElement[] {
  const cards = store.overview?.servers ?? [];
  const current = alerts(cards);
  const warnLit = masterLit(current.warnings, store.acked);
  const cautLit = masterLit(current.cautions, store.acked);
  const make = (which: "warnings" | "cautions", lit: boolean, top: string, bottom: string, cls: string, count: number) =>
    h(
      "button",
      {
        class: `master ${cls}${lit ? " lit" : ""}`,
        "aria-label": `Master ${cls}: ${count} active${lit ? ", not acknowledged" : ""}. Press to acknowledge.`,
        "data-test": `master-${cls}`,
        on: {
          click: () => {
            store.acked = acknowledge(current, store.acked, which);
            render();
          },
        },
      },
      top,
      h("br"),
      bottom,
    );
  return [
    make("cautions", cautLit, "MASTER", "CAUTION", "caution", current.cautions.length),
    make("warnings", warnLit, "MASTER", "WARNING", "warning", current.warnings.length),
  ];
}

function bannerText(): { text: string; red: boolean } {
  if (!store.online) return { text: "OFFLINE - NO NETWORK. LAST READINGS SHOWN.", red: true };
  const cards = store.overview?.servers ?? [];
  const lost = cards.filter((c) => c.link.kind === "unreachable");
  if (lost.length === 0) return { text: "", red: false };
  const names = lost.map((c) => c.name).join(", ");
  const stale = lost.some((c) => c.stale) ? " LAST READINGS SHOWN." : "";
  return { text: `NO LINK - ${lost.length === 1 ? names : `${lost.length} SERVERS`}.${stale}`, red: lost.length === cards.length };
}

function tabs(): HTMLElement {
  return h(
    "nav",
    { class: "tabs", "aria-label": "Sections" },
    TABS.map((t) =>
      h(
        "button",
        {
          class: "tab",
          "aria-current": store.route.tab === t.tab ? "page" : undefined,
          "data-test": `tab-${t.tab}`,
          on: { click: () => ctx.go({ tab: t.tab, view: "list", id: null }) },
        },
        icon(t.icon),
        t.label,
        t.tab === "deploys" && store.feed.unread > 0
          ? h("span", { class: "badge", "aria-label": `${store.feed.unread} unread`, "data-test": "deploy-badge" }, String(store.feed.unread))
          : null,
      ),
    ),
  );
}

function screenFor(): { key: string; live: boolean; node: () => HTMLElement } {
  const r = store.route;
  switch (r.tab) {
    case "servers":
      return { key: `servers:${r.view}:${r.id ?? ""}`, live: r.view !== "edit", node: () => renderServerScreen(ctx) };
    case "deploys":
      return { key: "deploys", live: true, node: () => renderDeploys(ctx) };
    case "logs":
      return { key: "logs", live: false, node: () => renderLogs(ctx) };
    case "vault":
      return { key: "vault", live: false, node: () => renderVault(ctx) };
  }
}

let shellBuilt = false;

function render(screen = false): void {
  const vault = store.status?.vault;
  if (vault !== "unlocked") {
    shellBuilt = false;
    screenKey = "";
    screenEl = null;
    root.className = "locked";
    mount(root, renderUnlock(ctx));
    return;
  }
  if (!shellBuilt) {
    root.className = "shell";
    mount(
      root,
      h(
        "header",
        { class: "topbar" },
        h("h1", { class: "brand" }, "RONIN POCKET", h("small", { id: "brand-sub" })),
        h("div", { id: "masters", class: "row" }),
      ),
      h("div", { id: "banner", class: "banner", role: "status", "aria-live": "polite" }),
      h("main", { id: "screen", tabindex: "-1" }),
      h("div", { id: "tabs" }),
      h("div", { id: "toast", class: "toast", role: "status", "aria-live": "polite" }),
    );
    shellBuilt = true;
    screen = true;
  }
  const sub = document.getElementById("brand-sub");
  if (sub) {
    sub.textContent = store.refreshing ? "REFRESHING..." : store.lastRefreshAt ? `UPDATED ${clock(store.lastRefreshAt)}` : "UNLOCKED";
    sub.dataset.refreshedAt = String(store.lastRefreshAt);
  }
  mount(document.getElementById("masters") as HTMLElement, masterButtons());
  const banner = document.getElementById("banner") as HTMLElement;
  const b = bannerText();
  banner.className = `banner${b.red ? " red" : ""}`;
  if (banner.textContent !== b.text) banner.textContent = b.text;
  mount(document.getElementById("tabs") as HTMLElement, tabs());
  screenEl = document.getElementById("screen");
  const s = screenFor();
  if (screen || s.key !== screenKey || s.live) {
    const keep = s.key === screenKey ? screenEl?.scrollTop ?? 0 : 0;
    screenKey = s.key;
    if (screenEl) {
      mount(screenEl, s.node());
      screenEl.scrollTop = keep;
    }
  }
}

// ---------- activity, connectivity, theme ----------

let lastTouch = 0;
function activity(): void {
  const now = Date.now();
  if (store.status?.vault !== "unlocked" || now - lastTouch < 10_000) return;
  lastTouch = now;
  void api.touch().catch(() => undefined);
}
window.addEventListener("pointerdown", activity, { passive: true });
window.addEventListener("keydown", activity, { passive: true });
window.addEventListener("online", () => {
  store.online = true;
  render();
  void refreshAll(false);
});
window.addEventListener("offline", () => {
  store.online = false;
  render();
});
window.matchMedia("(prefers-color-scheme: light)").addEventListener("change", () => applyTheme(store.overview?.settings.theme));
document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && store.status?.vault === "unlocked") void refreshAll(false);
});

void boot().catch((err) => {
  mount(root, h("div", { class: "unlock" }, h("p", { class: "form-error" }, `Ronin Pocket could not start: ${String(err)}`)));
});
