// The state the screens share, and the few things they may ask of the shell.

import type { FeedView, Overview, ServerCard, Status } from "./lib/types.ts";

export type Tab = "servers" | "deploys" | "logs" | "vault";
export type View = "list" | "server" | "edit" | "hostkey" | "mismatch";

export interface Route {
  tab: Tab;
  view: View;
  id: string | null;
}

export interface Store {
  status: Status | null;
  overview: Overview | null;
  feed: FeedView;
  route: Route;
  /** Alerts acknowledged with the master caution and master warning buttons. */
  acked: Set<string>;
  /** Server ids with a connect or refresh in flight. */
  busy: Set<string>;
  refreshing: boolean;
  lastRefreshAt: number;
  online: boolean;
  /** The server the LOGS tab follows. */
  logServer: string | null;
}

export interface Ctx {
  store: Store;
  go(route: Partial<Route>): void;
  /** Redraws the shell, and the screen too when `screen` is true or the screen is a live one. */
  render(screen?: boolean): void;
  refreshAll(manual: boolean): Promise<void>;
  reload(): Promise<void>;
  updateCard(card: ServerCard): void;
  toast(text: string, tone?: "red" | "green"): void;
  /** Runs `fn` with the server marked busy, reporting failures in a toast. */
  withServer(id: string, fn: () => Promise<ServerCard | void>): Promise<void>;
}

export function card(store: Store, id: string | null): ServerCard | null {
  if (!id) return null;
  return store.overview?.servers.find((s) => s.id === id) ?? null;
}
