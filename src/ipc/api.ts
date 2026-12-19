import { invoke } from "@tauri-apps/api/core";

import { createMock } from "./mock";
import type { AppState, ProxyDraft, Report } from "./types";

export interface Api {
  getState(): Promise<AppState>;
  saveProxy(raw: string): Promise<void>;
  adoptLegacy(): Promise<void>;
  checkProxy(): Promise<Report>;
  setRouted(id: string, on: boolean): Promise<void>;
  appAction(id: string, restart: boolean): Promise<void>;
  toolSet(id: string, on: boolean): Promise<void>;
  setAutostart(on: boolean): Promise<void>;
  refreshService(): Promise<void>;
  diagnostics(report: Report | null): Promise<string>;
  demoOverlay(): Promise<"toast" | "dialog" | null>;
  saveProfile(draft: ProxyDraft): Promise<string>;
  selectProfile(id: string): Promise<void>;
  deleteProfile(id: string): Promise<void>;
  testProxy(draft: ProxyDraft): Promise<Report>;
}

const tauriApi: Api = {
  getState: () => invoke("get_state"),
  saveProxy: (raw) => invoke("save_proxy", { raw }),
  adoptLegacy: () => invoke("adopt_legacy"),
  checkProxy: () => invoke("check_proxy"),
  setRouted: (id, on) => invoke("set_routed", { id, on }),
  appAction: (id, restart) => invoke("app_action", { id, restart }),
  toolSet: (id, on) => invoke("tool_set", { id, on }),
  setAutostart: (on) => invoke("set_autostart", { on }),
  refreshService: () => invoke("refresh_service"),
  diagnostics: (report) => invoke("diagnostics", { report }),
  demoOverlay: () => invoke("demo_overlay"),
  saveProfile: (draft) => invoke("save_profile", { draft }),
  selectProfile: (id) => invoke("select_profile", { id }),
  deleteProfile: (id) => invoke("delete_profile", { id }),
  testProxy: (draft) => invoke("test_proxy", { draft }),
};

export const api: Api =
  "__TAURI_INTERNALS__" in window ? tauriApi : createMock(location.search);
