// Turns a server's state into annunciator lamps, in the "dark cockpit" manner: a normal reading is
// unlit, green only marks a positive state that is really there (a verified link, a live
// deploy), amber is a caution and red a warning. Pure functions, unit-tested.

import type { Link, ServerCard } from "./types.ts";
import { pct, percent } from "./format.ts";

export type Level = "off" | "normal" | "on" | "caution" | "warning";

export interface Lamp {
  id: "link" | "cpu" | "mem" | "disk" | "svc" | "deploy";
  label: string;
  value: string;
  level: Level;
  /** Spoken form for screen readers. */
  spoken: string;
}

export const LIMITS = {
  cpu: { caution: 75, warning: 90 },
  mem: { caution: 80, warning: 92 },
  disk: { caution: 85, warning: 95 },
} as const;

export function levelFor(value: number | null, limits: { caution: number; warning: number }): Level {
  if (value === null) return "off";
  if (value >= limits.warning) return "warning";
  if (value >= limits.caution) return "caution";
  return "normal";
}

const LEVEL_WORD: Record<Level, string> = { off: "no data", normal: "normal", on: "on", caution: "caution", warning: "warning" };

function lamp(id: Lamp["id"], label: string, value: string, level: Level, spokenValue = value): Lamp {
  return { id, label, value, level, spoken: `${label} ${spokenValue}, ${LEVEL_WORD[level]}` };
}

export function linkLamp(link: Link, stale: boolean): Lamp {
  switch (link.kind) {
    case "connected":
      return lamp("link", "LINK", "OK", "on", "connected");
    case "idle":
      return lamp("link", "LINK", "STBY", "off", "not connected");
    case "unknown_host":
      return lamp("link", "HOST KEY", "VERIFY", "caution", "needs verification");
    case "mismatch":
      return lamp("link", "HOST KEY", "CHANGED", "warning", "changed, connection blocked");
    case "auth_rejected":
      return lamp("link", "LOGIN", "REFUSED", "warning", "key refused");
    case "unreachable":
      return lamp("link", stale ? "NO LINK" : "LINK", stale ? "STALE" : "LOST", "warning", "unreachable");
    case "certificate":
      return lamp("link", "HOST KEY", "CERT", "warning", "certificate refused");
    case "error":
      return lamp("link", "LINK", "FAULT", "warning", "error");
  }
}

/** The six lamps of a server tile, in panel order. */
export function lamps(card: ServerCard): Lamp[] {
  const out: Lamp[] = [linkLamp(card.link, card.stale)];
  const health = card.report?.health ?? null;
  const cpu = health?.cpu.usage_pct ?? null;
  const mem = health ? percent(health.memory.used_bytes, health.memory.total_bytes) : null;
  const fullest = health?.disks.reduce<{ mount: string; p: number } | null>((best, d) => {
    const p = percent(d.used_bytes, d.total_bytes);
    return p !== null && (!best || p > best.p) ? { mount: d.mount, p } : best;
  }, null);
  out.push(lamp("cpu", "CPU", pct(cpu), levelFor(cpu, LIMITS.cpu)));
  out.push(lamp("mem", "MEM", pct(mem), levelFor(mem, LIMITS.mem)));
  out.push(lamp("disk", "DISK", pct(fullest?.p ?? null), levelFor(fullest?.p ?? null, LIMITS.disk), fullest ? `${pct(fullest.p)} on ${fullest.mount}` : "no data"));
  const services = card.report?.services ?? [];
  const down = services.filter((s) => s.state === "down").length;
  const unknown = services.filter((s) => s.state === "unknown").length;
  if (!card.report || services.length === 0) out.push(lamp("svc", "SVC", "--", "off"));
  else if (down > 0) out.push(lamp("svc", "SVC FAIL", String(down), "warning", `${down} down`));
  else if (unknown > 0) out.push(lamp("svc", "SVC", `${unknown}?`, "caution", `${unknown} unknown`));
  else out.push(lamp("svc", "SVC", `${services.length} UP`, "normal", `${services.length} up`));
  const projects = card.report?.projects ?? [];
  const failed = projects.filter((p) => p.state === "failed").length;
  const deploying = projects.filter((p) => p.state === "deploying").length;
  const degraded = projects.filter((p) => p.state === "degraded").length;
  if (projects.length === 0) out.push(lamp("deploy", "DEPLOY", "--", "off"));
  else if (failed > 0) out.push(lamp("deploy", "DEPLOY", "FAIL", "warning", `${failed} failed`));
  else if (deploying > 0) out.push(lamp("deploy", "DEPLOY", "ACTIVE", "caution", `${deploying} in progress`));
  else if (degraded > 0) out.push(lamp("deploy", "DEPLOY", "DEGR", "caution", `${degraded} degraded`));
  else out.push(lamp("deploy", "DEPLOY", "LIVE", "on", "live"));
  // Readings from a refresh that can no longer be repeated are cautions at best.
  if (card.stale) {
    for (const l of out.slice(1)) {
      if (l.level === "normal" || l.level === "on") {
        l.level = "off";
        l.spoken = `${l.label} ${l.value}, last known`;
      }
    }
  }
  return out;
}

export interface MasterState {
  warnings: string[];
  cautions: string[];
}

/** Keys of the lit cautions and warnings across all servers, e.g. "srv1:disk:caution". */
export function alerts(cards: ServerCard[]): MasterState {
  const warnings: string[] = [];
  const cautions: string[] = [];
  for (const c of cards) {
    for (const l of lamps(c)) {
      const key = `${c.id}:${l.id}:${l.level}`;
      if (l.level === "warning") warnings.push(key);
      else if (l.level === "caution") cautions.push(key);
    }
  }
  return { warnings, cautions };
}

/** A master light is lit while any of its alerts has not been acknowledged. */
export function masterLit(keys: string[], acknowledged: ReadonlySet<string>): boolean {
  return keys.some((k) => !acknowledged.has(k));
}

/** Acknowledging keeps only the alerts still present, so one that clears and comes back relights. */
export function acknowledge(current: MasterState, acknowledged: ReadonlySet<string>, which: "warnings" | "cautions"): Set<string> {
  const still = new Set([...current.warnings, ...current.cautions].filter((k) => acknowledged.has(k)));
  for (const k of current[which]) still.add(k);
  return still;
}
