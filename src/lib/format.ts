// Formatting helpers. Pure functions, unit-tested in tests/unit/format.test.ts.

const UNITS = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

export function bytes(n: number): string {
  if (!Number.isFinite(n) || n < 0) return "-";
  let i = 0;
  let v = n;
  while (v >= 1024 && i < UNITS.length - 1) {
    v /= 1024;
    i++;
  }
  const digits = i === 0 || v >= 100 ? 0 : v >= 10 ? 1 : 2;
  return `${v.toFixed(digits)} ${UNITS[i]}`;
}

/** "41.7 / 63.2 GiB": one unit when both sides share it, else "512 MiB / 2.00 GiB". */
export function bytesOf(used: number, total: number): string {
  const a = bytes(used);
  const b = bytes(total);
  const ua = a.split(" ")[1];
  const ub = b.split(" ")[1];
  return ua && ua === ub ? `${a.split(" ")[0]} / ${b}` : `${a} / ${b}`;
}

export function percent(used: number, total: number): number | null {
  if (!Number.isFinite(used) || !Number.isFinite(total) || total <= 0) return null;
  return Math.min(100, Math.max(0, (used / total) * 100));
}

export function pct(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) return "--";
  return `${Math.round(v)}%`;
}

/** 93784 s -> "1d 2h", 3720 -> "1h 2m", 59 -> "59s". */
export function duration(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "-";
  const s = Math.floor(seconds);
  const d = Math.floor(s / 86400);
  const h = Math.floor((s % 86400) / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (d > 0) return `${d}d ${h}h`;
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s % 60}s`;
  return `${s}s`;
}

/** How long ago `at` (ms) was, relative to `now` (ms): "now", "42s", "5m", "3h", "2d". */
export function ago(at: number, now: number): string {
  const s = Math.max(0, Math.round((now - at) / 1000));
  if (s < 5) return "now";
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m`;
  if (s < 86400) return `${Math.floor(s / 3600)}h`;
  return `${Math.floor(s / 86400)}d`;
}

/** 24-hour clock time of `at` (ms) in local time, "14:05". */
export function clock(at: number): string {
  const d = new Date(at);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** "SHA256:abcd..." -> ["SHA256:", "abcd", "efgh", ...] for a fingerprint shown in groups of four. */
export function fingerprintGroups(fp: string): string[] {
  const i = fp.indexOf(":");
  const prefix = i >= 0 ? fp.slice(0, i + 1) : "";
  const body = i >= 0 ? fp.slice(i + 1) : fp;
  const groups: string[] = [];
  for (let k = 0; k < body.length; k += 4) groups.push(body.slice(k, k + 4));
  return prefix ? [prefix, ...groups] : groups;
}

export function shortCommit(commit: string | null | undefined): string {
  return commit ? commit.slice(0, 7) : "";
}

/** "1.2.3.4", 22 -> "1.2.3.4:22"; IPv6 literals get brackets. */
export function address(host: string, port: number): string {
  return host.includes(":") ? `[${host}]:${port}` : `${host}:${port}`;
}

/** Parses "name=/path" lines of the edit form; returns errors for lines it cannot read. */
export function parseLogLines(text: string): { logs: { name: string; path: string }[]; errors: string[] } {
  const logs: { name: string; path: string }[] = [];
  const errors: string[] = [];
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (!line) continue;
    const eq = line.indexOf("=");
    if (eq <= 0) {
      errors.push(`"${line}" is not name=/path`);
      continue;
    }
    logs.push({ name: line.slice(0, eq).trim(), path: line.slice(eq + 1).trim() });
  }
  return { logs, errors };
}

/** Splits a list typed with commas, spaces or new lines. */
export function words(text: string): string[] {
  return text
    .split(/[\s,]+/)
    .map((w) => w.trim())
    .filter(Boolean);
}
