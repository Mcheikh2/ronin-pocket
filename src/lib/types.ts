// The shapes the Rust side sends (serde, snake_case). Kept in one place so a change on one side
// shows up as a type error on the other.

export type Theme = "auto" | "night" | "day";

export interface Settings {
  theme: Theme;
  auto_lock_minutes: number;
  refresh_seconds: number;
}

export interface Status {
  vault: "missing" | "locked" | "unlocked" | "unreadable";
  detail: string | null;
  version: string;
  data_dir: string;
  wait_ms: number;
  attempts_left: number;
  settings: Settings | null;
}

export interface UiError {
  code: string;
  message: string;
  wait_ms?: number;
  attempts_left?: number;
}

export interface PresentedKey {
  algorithm: string;
  fingerprint: string;
  public_openssh: string;
}

export interface HostPin {
  host: string;
  port: number;
  algorithm: string;
  fingerprint: string;
  public_openssh: string;
  pinned_at: number;
}

export type Link =
  | { kind: "idle" }
  | { kind: "connected" }
  | { kind: "unknown_host"; presented: PresentedKey; grouped: string }
  | { kind: "mismatch"; pinned: HostPin; presented: PresentedKey; pinned_grouped: string; presented_grouped: string }
  | { kind: "auth_rejected"; public_key: string }
  | { kind: "unreachable"; message: string }
  | { kind: "certificate" }
  | { kind: "error"; message: string };

export type Source = "agent" | "ssh_commands" | "fixture";

export interface Health {
  hostname: string;
  os: string;
  uptime_s: number;
  cpu: { usage_pct: number | null; cores: number; load: [number, number, number] | null };
  memory: { total_bytes: number; used_bytes: number; swap_total_bytes: number; swap_used_bytes: number };
  disks: { mount: string; filesystem: string; total_bytes: number; used_bytes: number }[];
  collected_at: number;
  source: Source;
}

export interface Sample {
  at: number;
  cpu_pct: number;
  mem_pct: number;
}

export type ServiceState = "up" | "down" | "unknown";

export interface ServiceStatus {
  name: string;
  kind: "tcp" | "http" | "process" | "systemd";
  target: string;
  state: ServiceState;
  detail: string;
  latency_ms: number | null;
  checked_at: number;
}

export type DeployStatus = "started" | "succeeded" | "failed" | "rolled_back";

export interface DeployEvent {
  seq: number;
  at: number;
  project: string;
  environment: string;
  version: string;
  status: DeployStatus;
  commit: string | null;
  message: string;
  actor: string | null;
}

export type ProjectState = "live" | "deploying" | "failed" | "degraded" | "unknown";

export interface ProjectStatus {
  name: string;
  environment: string;
  state: ProjectState;
  version: string | null;
  commit: string | null;
  last_deploy: DeployEvent | null;
  services: string[];
  logs: string[];
}

export interface AgentInfo {
  agent_version: string;
  api_version: number;
  hostname: string;
  label: string | null;
}

export interface ServerReport {
  health: Health | null;
  history: Sample[];
  services: ServiceStatus[];
  projects: ProjectStatus[];
  agent: AgentInfo | null;
  new_deploys: DeployEvent[];
  latest_deploy_seq: number | null;
  problems: string[];
  refreshed_at: number;
}

export interface LogFile {
  name: string;
  path: string;
}

export interface PinView {
  algorithm: string;
  fingerprint: string;
  grouped: string;
  pinned_at: number;
}

export interface ServerCard {
  id: string;
  name: string;
  host: string;
  port: number;
  user: string;
  key_id: string;
  key_label: string;
  agent_port: number | null;
  agent_enrolled: boolean;
  log_files: LogFile[];
  units: string[];
  pin: PinView | null;
  link: Link;
  report: ServerReport | null;
  stale: boolean;
  checked_at: number | null;
}

export interface ServerInput {
  name: string;
  host: string;
  port: number;
  user: string;
  key_id: string;
  agent_port: number | null;
  log_files: LogFile[];
  units: string[];
}

export interface KeyView {
  id: string;
  label: string;
  algorithm: string;
  fingerprint: string;
  public_openssh: string;
  created_at: number;
  used_by: string[];
}

export interface Overview {
  servers: ServerCard[];
  keys: KeyView[];
  settings: Settings;
  pins: HostPin[];
  feed_unread: number;
  kdf: string;
}

export interface FeedItem {
  server_id: string;
  server_name: string;
  event: DeployEvent;
  unread: boolean;
}

export interface FeedView {
  items: FeedItem[];
  unread: number;
}

export type LogVia = "agent" | "ssh";

export interface LogSourceRef {
  name: string;
  via: LogVia;
}

export interface LogSources {
  sources: LogSourceRef[];
  problem: string | null;
}

export type LogLevel = "error" | "warn" | "info" | "debug";

export interface LogLine {
  text: string;
  level: LogLevel | null;
}

export type TailEvent = { kind: "lines"; lines: LogLine[] } | { kind: "notice"; text: string } | { kind: "ended"; reason: string };
