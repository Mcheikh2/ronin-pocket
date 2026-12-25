import { test } from "node:test";
import assert from "node:assert/strict";
import { address, ago, bytes, bytesOf, duration, fingerprintGroups, parseLogLines, pct, percent, shortCommit, words } from "../../src/lib/format.ts";

test("bytes uses binary units with sensible digits", () => {
  assert.equal(bytes(0), "0 B");
  assert.equal(bytes(1023), "1023 B");
  assert.equal(bytes(1536), "1.50 KiB");
  assert.equal(bytes(15 * 1024 * 1024), "15.0 MiB");
  assert.equal(bytes(512 * 1024 ** 3), "512 GiB");
  assert.equal(bytes(-1), "-");
  assert.equal(bytes(Number.NaN), "-");
});

test("bytesOf names the unit once when both sides share it", () => {
  assert.equal(bytesOf(41.7 * 1024 ** 3, 63.2 * 1024 ** 3), "41.7 / 63.2 GiB");
  assert.equal(bytesOf(512 * 1024 ** 2, 2 * 1024 ** 3), "512 MiB / 2.00 GiB");
  assert.equal(bytesOf(-1, 1024), "- / 1.00 KiB");
});

test("percent clamps and refuses an empty total", () => {
  assert.equal(percent(50, 200), 25);
  assert.equal(percent(300, 200), 100);
  assert.equal(percent(1, 0), null);
  assert.equal(pct(null), "--");
  assert.equal(pct(37.6), "38%");
});

test("duration and ago read like a cockpit clock", () => {
  assert.equal(duration(59), "59s");
  assert.equal(duration(3720), "1h 2m");
  assert.equal(duration(93784), "1d 2h");
  assert.equal(duration(-5), "-");
  assert.equal(ago(10_000, 12_000), "now");
  assert.equal(ago(0, 42_000), "42s");
  assert.equal(ago(0, 5 * 60_000), "5m");
  assert.equal(ago(0, 3 * 3_600_000), "3h");
  assert.equal(ago(0, 2 * 86_400_000), "2d");
  // A timestamp from the future (clock skew) is "now", not negative.
  assert.equal(ago(50_000, 10_000), "now");
});

test("fingerprints split into groups of four after the prefix", () => {
  assert.deepEqual(fingerprintGroups("SHA256:abcdefghij"), ["SHA256:", "abcd", "efgh", "ij"]);
  assert.deepEqual(fingerprintGroups("abcdefgh"), ["abcd", "efgh"]);
});

test("addresses bracket IPv6 literals", () => {
  assert.equal(address("10.0.0.5", 22), "10.0.0.5:22");
  assert.equal(address("::1", 2222), "[::1]:2222");
  assert.equal(shortCommit("0123456789abcdef"), "0123456");
  assert.equal(shortCommit(null), "");
});

test("log file lines parse as name=/path and report bad lines", () => {
  const r = parseLogLines(" api=/var/log/api.log \n\nbad line\n=nameless\nworker = /var/log/w.log");
  assert.deepEqual(r.logs, [
    { name: "api", path: "/var/log/api.log" },
    { name: "worker", path: "/var/log/w.log" },
  ]);
  assert.equal(r.errors.length, 2);
  assert.deepEqual(words(" nginx, api\npostgresql  "), ["nginx", "api", "postgresql"]);
});
