// Typed calls into the Rust side. Each function names one command granted in
// src-tauri/capabilities/main.json; nothing else is reachable from the page.

import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  FeedView,
  KeyView,
  LogSourceRef,
  LogSources,
  Overview,
  ServerCard,
  ServerInput,
  Settings,
  Status,
  TailEvent,
  UiError,
} from "./types.ts";

export class ApiError extends Error {
  readonly code: string;
  readonly waitMs: number;
  readonly attemptsLeft: number | null;

  constructor(e: UiError) {
    super(e.message);
    this.code = e.code;
    this.waitMs = e.wait_ms ?? 0;
    this.attemptsLeft = e.attempts_left ?? null;
  }
}

function toApiError(err: unknown): ApiError {
  if (err instanceof ApiError) return err;
  if (err && typeof err === "object" && "code" in err && "message" in err) return new ApiError(err as UiError);
  return new ApiError({ code: "internal", message: String(err) });
}

/** Called when any command reports the vault locked (auto-lock, or locked elsewhere). */
let onLocked: () => void = () => undefined;
export function whenLocked(fn: () => void): void {
  onLocked = fn;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (err) {
    const e = toApiError(err);
    if (e.code === "locked") onLocked();
    throw e;
  }
}

export const api = {
  status: () => call<Status>("app_status"),
  create: (pin: string) => call<Status>("vault_create", { pin }),
  unlock: (pin: string) => call<Status>("vault_unlock", { pin }),
  lock: () => call<Status>("vault_lock"),
  changePin: (oldPin: string, newPin: string) => call<void>("vault_change_pin", { oldPin, newPin }),
  touch: () => call<void>("touch"),
  overview: () => call<Overview>("overview"),
  saveSettings: (settings: Settings) => call<Settings>("settings_save", { settings }),
  generateKey: (label: string) => call<KeyView>("key_generate", { label }),
  deleteKey: (id: string) => call<void>("key_delete", { id }),
  saveServer: (id: string | null, input: ServerInput) => call<ServerCard>("server_save", { id, input }),
  deleteServer: (id: string) => call<void>("server_delete", { id }),
  connect: (id: string) => call<ServerCard>("server_connect", { id }),
  disconnect: (id: string) => call<ServerCard>("server_disconnect", { id }),
  refresh: (id: string) => call<ServerCard>("server_refresh", { id }),
  refreshAll: () => call<ServerCard[]>("refresh_all"),
  trust: (id: string, fingerprint: string) => call<ServerCard>("hostkey_trust", { id, fingerprint }),
  forget: (id: string, fingerprint: string) => call<ServerCard>("hostkey_forget", { id, fingerprint }),
  enroll: (id: string, configPath: string | null) => call<ServerCard>("agent_enroll", { id, configPath }),
  setToken: (id: string, token: string) => call<ServerCard>("agent_token_set", { id, token }),
  logSources: (id: string) => call<LogSources>("log_sources", { id }),
  follow: (id: string, source: LogSourceRef, lines: number, onEvent: (e: TailEvent) => void) => {
    const channel = new Channel<TailEvent>();
    channel.onmessage = onEvent;
    return call<number>("log_follow", { id, source, lines, onEvent: channel });
  },
  stopTail: (tail: number) => call<void>("log_stop", { tail }),
  feed: () => call<FeedView>("deploy_feed"),
  markSeen: () => call<FeedView>("deploy_mark_seen"),
};
