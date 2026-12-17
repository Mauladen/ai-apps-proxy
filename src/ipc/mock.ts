// Бэкенд для браузера: разработка и Playwright. В окне Tauri не вызывается.
// Параметры адреса: `?demo=<вид>` (по умолчанию `ok`) и `&delay=<мс>` (по умолчанию 300).

import { TOOLS } from "../state/controller";

import type { Api } from "./api";
import { FIXTURES } from "./fixtures";
import type { AppState } from "./types";

export function createMock(search: string): Api {
  const params = new URLSearchParams(search);
  const demo = params.get("demo") ?? "ok";
  const fixture = FIXTURES[demo] ?? FIXTURES.ok;
  const delay = Number(params.get("delay") ?? 300);
  let state: AppState = structuredClone(fixture.state);

  // Ошибка команды, как в Tauri: отклонённый промис со строкой.
  const reply = <T>(work: () => T): Promise<T> =>
    new Promise((resolve, reject) =>
      setTimeout(() => {
        try {
          resolve(structuredClone(work()));
        } catch (text) {
          reject(text);
        }
      }, delay),
    );

  return {
    getState: () => reply(() => state),
    checkProxy: () => reply(() => fixture.report),
    demoOverlay: () => Promise.resolve(fixture.overlay),
    setRouted: (id, on) =>
      reply(() => {
        const app = state.apps.find((app) => app.id === id);
        if (app) app.routed = on;
        state.service.active = state.apps.some((app) => app.routed);
      }),
    appAction: () => reply(() => {}),
    toolSet: (id, on) =>
      reply(() => {
        const info = TOOLS.find((tool) => tool.id === id)?.info(state);
        if (info) info.configured = on;
      }),
    setAutostart: (on) =>
      reply(() => {
        state.autostart = on;
      }),
    refreshService: () =>
      reply(() => {
        state.service.agent_stale = false;
      }),
    diagnostics: (report) =>
      reply(() => JSON.stringify({ state, report }, null, 2)),
    // shortcut: разбор упрощён до `host:port` после `@`, полные правила — в `core/proxy.rs`.
    // Тексты ошибок — из `proxy::parse` (MECHANICS.md §3).
    saveProxy: (raw) =>
      reply(() => {
        const text = raw.trim();
        if (!text) throw "пустая строка";
        const [host, port, ...rest] = text
          .slice(text.indexOf("@") + 1)
          .split(":");
        if (port === undefined)
          throw "ожидал от двух до четырёх частей, а получил 1";
        if (rest.length === 1) throw "три части — не хватает пароля или порта";
        if (rest.length > 1)
          throw `ожидал от двух до четырёх частей, а получил ${rest.length + 2}`;
        if (
          !/^[0-9]+$/.test(port) ||
          Number(port) < 1 ||
          Number(port) > 65535
        ) {
          throw `«${port}» не похоже на порт (нужно число 1–65535)`;
        }
        state.proxy = { host, port: Number(port) };
        state.legacy = null;
      }),
    adoptLegacy: () =>
      reply(() => {
        if (state.proxy) return;
        if (!state.legacy) throw "Прежних настроек не нашлось";
        state.proxy = { host: state.legacy.host, port: state.legacy.port };
        state.legacy = null;
      }),
  };
}
