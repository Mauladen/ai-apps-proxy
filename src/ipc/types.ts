// Зеркало src-tauri/src/model.rs в том виде, в каком его отдаёт serde.
// Совпадение проверяют фикстуры в fixtures.ts: их порождает Rust-тест.

export type ProxyProtocol = "http" | "socks5";
export type Proxy = {
  host: string;
  port: number;
  protocol: ProxyProtocol;
  has_password?: boolean;
  user?: string;
  pass?: string;
};
export type ProxyProfile = {
  id: string;
  proxy: Proxy;
  country: string | null;
  latency_ms: number | null;
};
export type ProxyDraft = {
  id: string | null;
  protocol: ProxyProtocol;
  host: string;
  port: number;
  user: string | null;
  pass: string | null;
  keep_password: boolean;
};
export type LegacyProxy = { host: string; port: number };
export type CheckName = "anthropic" | "claude_ai" | "openai" | "google";
export type AppInfo = {
  id: string;
  name: string;
  installed: boolean;
  running: boolean;
  routed: boolean;
  /** Имя проверки, по которой программа получает предупреждение «Не та страна», или "". */
  check: string;
  /** `data:image/png;base64,…` */
  icon: string | null;
};
export type ServiceInfo = {
  active: boolean;
  up: boolean;
  port: number;
  pac_ok: boolean;
  conflicts: string[];
  agent_stale: boolean;
};
export type ToolInfo = {
  configured: boolean;
  current: boolean;
  detail: string | null;
};
export type AppState = {
  proxy: Proxy | null;
  legacy: LegacyProxy | null;
  apps: AppInfo[];
  service: ServiceInfo;
  claude_code: ToolInfo;
  codex_cli: ToolInfo;
  antigravity_cli: ToolInfo;
  autostart: boolean;
  profiles: ProxyProfile[];
  active_profile_id: string | null;
};
export type Link = "ok" | "auth" | "refused" | "unreachable";
export type Verdict = "ok" | "region" | "unreachable" | "skipped";
export type Check = {
  verdict: Verdict;
  code: string | null;
  note: string | null;
};
export type Report = {
  link: Link;
  link_note: string;
  ip: string;
  country: string;
  anthropic: Check;
  claude_ai: Check;
  openai: Check;
  google: Check;
  latency_ms: number | null;
};
export type DemoFixture = {
  state: AppState;
  report: Report;
  overlay: "toast" | "dialog" | null;
};
