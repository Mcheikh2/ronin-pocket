// Pull to refresh as a small state machine, separate from the DOM so it can be tested.
// A drag that starts at the top of the list and travels down past THRESHOLD px, then lets go,
// asks for a refresh. Sideways drags and drags that start lower in the list do nothing.

export const THRESHOLD = 72;
const MAX_PULL = 120;

export type PullPhase = "idle" | "pulling" | "armed" | "refreshing";

export interface PullState {
  phase: PullPhase;
  startY: number;
  startX: number;
  distance: number;
}

export const initialPull: PullState = { phase: "idle", startY: 0, startX: 0, distance: 0 };

export function pullStart(s: PullState, x: number, y: number, scrollTop: number): PullState {
  if (s.phase === "refreshing" || scrollTop > 0) return s;
  return { phase: "pulling", startX: x, startY: y, distance: 0 };
}

export function pullMove(s: PullState, x: number, y: number): PullState {
  if (s.phase !== "pulling" && s.phase !== "armed") return s;
  const dy = y - s.startY;
  const dx = Math.abs(x - s.startX);
  if (dy <= 0 || dx > dy) return { ...s, phase: "pulling", distance: 0 };
  // Resistance: the indicator moves less than the finger.
  const distance = Math.min(MAX_PULL, dy * 0.6);
  return { ...s, distance, phase: distance >= THRESHOLD ? "armed" : "pulling" };
}

/** Returns the next state and whether to refresh now. */
export function pullEnd(s: PullState): [PullState, boolean] {
  if (s.phase === "armed") return [{ ...initialPull, phase: "refreshing" }, true];
  if (s.phase === "refreshing") return [s, false];
  return [initialPull, false];
}

export function pullDone(): PullState {
  return initialPull;
}
