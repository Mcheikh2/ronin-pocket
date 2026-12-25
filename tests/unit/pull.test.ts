import { test } from "node:test";
import assert from "node:assert/strict";
import { THRESHOLD, initialPull, pullEnd, pullMove, pullStart } from "../../src/lib/pull.ts";

test("a long pull from the top arms and refreshes on release", () => {
  let s = pullStart(initialPull, 100, 100, 0);
  assert.equal(s.phase, "pulling");
  s = pullMove(s, 102, 100 + THRESHOLD / 0.6 + 2);
  assert.equal(s.phase, "armed");
  const [next, refresh] = pullEnd(s);
  assert.equal(refresh, true);
  assert.equal(next.phase, "refreshing");
  // Further gestures are ignored while the refresh runs.
  assert.equal(pullStart(next, 0, 0, 0).phase, "refreshing");
});

test("a short pull, a sideways drag or a drag lower in the list does nothing", () => {
  let s = pullMove(pullStart(initialPull, 100, 100, 0), 100, 140);
  assert.equal(s.phase, "pulling");
  assert.deepEqual(pullEnd(s), [initialPull, false]);
  s = pullMove(pullStart(initialPull, 100, 100, 0), 400, 200);
  assert.equal(s.distance, 0);
  assert.equal(pullEnd(s)[1], false);
  assert.equal(pullStart(initialPull, 100, 100, 250).phase, "idle");
  // Pulling back up disarms.
  s = pullMove(pullStart(initialPull, 0, 0, 0), 0, 300);
  assert.equal(s.phase, "armed");
  s = pullMove(s, 0, 20);
  assert.equal(s.phase, "pulling");
});
