// Бэкенд для браузера: разработка и Playwright. В окне Tauri не вызывается.
// Параметры адреса: `?demo=<вид>` (по умолчанию `ok`) и `&delay=<мс>` (по умолчанию 300).

import { TOOLS } from "../state/controller";

import type { Api } from "./api";
import { FIXTURES } from "./fixtures";
import type { AppState, Proxy, ProxyDraft, ProxyProtocol } from "./types";

export function createMock(search: string): Api {
  const params = new URLSearchParams(search);
  const demo = params.get("demo") ?? "ok";
  const fixture = FIXTURES[demo] ?? FIXTURES.ok;
  const delay = Number(params.get("delay") ?? 300);
  let state: AppState = structuredClone(fixture.state);
  // Пароли профилей хранятся отдельно от state и наружу не отдаются.
  const passwords = new Map<string, string>();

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

  // shortcut: разбор упрощён до `host:port` после `@`, полные правила — в `core/proxy.rs`.
  // Тексты ошибок совпадают с `proxy::parse`.
  const parseProxyString = (raw: string): Proxy => {
    const text = raw.trim();
    if (!text) throw "пустая строка";
    let body = text;
    let protocol: ProxyProtocol = "http";
    const scheme = text.match(/^([a-z0-9]+):\/\//i);
    if (scheme) {
      const name = scheme[1].toLowerCase();
      if (name === "socks5" || name === "socks5h") protocol = "socks5";
      else if (name !== "http" && name !== "https")
        throw `непонятный тип прокси «${name}»`;
      body = text.slice(scheme[0].length).split("/")[0];
    }
    const [host, port, ...rest] = body
      .slice(body.indexOf("@") + 1)
      .split(":");
    if (port === undefined)
      throw "ожидал от двух до четырёх частей, а получил 1";
    if (rest.length === 1) throw "три части — не хватает пароля или порта";
    if (rest.length > 1)
      throw `ожидал от двух до четырёх частей, а получил ${rest.length + 2}`;
    if (!/^[0-9]+$/.test(port) || Number(port) < 1 || Number(port) > 65535) {
      throw `«${port}» не похоже на порт (нужно число 1–65535)`;
    }
    return { host, port: Number(port), protocol, has_password: false };
  };

  const validateDraft = (draft: ProxyDraft): string => {
    const host = draft.host.trim();
    if (!host) throw "Укажите хост";
    if (/[\s@/]/.test(host)) throw `«${host}» не похоже на адрес прокси`;
    if (!Number.isInteger(draft.port) || draft.port < 1 || draft.port > 65535)
      throw `«${draft.port}» не похоже на порт (нужно число 1–65535)`;
    if (!draft.user && draft.pass) throw "есть пароль, но нет логина";
    return host;
  };

  const existingPass = (draft: ProxyDraft): string | null => {
    if (!draft.id) return null;
    return passwords.get(draft.id) ?? null;
  };

  const draftProxy = (
    draft: ProxyDraft,
  ): { proxy: Proxy; pass: string | null } => {
    const host = validateDraft(draft);
    const pass = draft.keep_password ? (draft.pass ?? existingPass(draft)) : draft.pass;
    const user = draft.user || undefined;
    return {
      proxy: {
        host,
        port: draft.port,
        protocol: draft.protocol,
        has_password: Boolean(pass),
        ...(user ? { user } : {}),
      },
      pass: pass || null,
    };
  };

  const applyProxy = (proxy: Proxy) => {
    state.legacy = null;
    const active = state.profiles.find(
      (profile) => profile.id === state.active_profile_id,
    );
    if (active) {
      if (
        active.proxy.host !== proxy.host ||
        active.proxy.port !== proxy.port ||
        active.proxy.protocol !== proxy.protocol
      ) {
        active.country = null;
        active.latency_ms = null;
      }
      active.proxy = { ...proxy };
      passwords.delete(active.id);
    } else {
      const id = state.profiles.some((profile) => profile.id === "default")
        ? `p-${state.profiles.length + 1}`
        : "default";
      state.profiles.push({
        id,
        proxy: { ...proxy },
        country: null,
        latency_ms: null,
      });
      state.active_profile_id = id;
      passwords.delete(id);
    }
    state.proxy = { ...proxy };
  };

  return {
    getState: () => reply(() => state),
    checkProxy: () =>
      reply(() => {
        const active = state.profiles.find(
          (profile) => profile.id === state.active_profile_id,
        );
        if (active && fixture.report.link === "ok") {
          if (fixture.report.country) active.country = fixture.report.country;
          active.latency_ms = fixture.report.latency_ms ?? active.latency_ms;
        }
        return fixture.report;
      }),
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
      reply(() => {
        const copy = structuredClone(state);
        const scrub = (proxy: Proxy) => {
          delete proxy.user;
          delete proxy.pass;
        };
        if (copy.proxy) scrub(copy.proxy);
        for (const profile of copy.profiles) scrub(profile.proxy);
        return JSON.stringify({ state: copy, report }, null, 2);
      }),
    saveProxy: (raw) =>
      reply(() => {
        applyProxy(parseProxyString(raw));
      }),
    adoptLegacy: () =>
      reply(() => {
        if (state.proxy) return;
        if (!state.legacy) throw "Прежних настроек не нашлось";
        applyProxy({
          host: state.legacy.host,
          port: state.legacy.port,
          protocol: "http",
          has_password: false,
        });
      }),
    saveProfile: (draft) =>
      reply(() => {
        const { proxy, pass } = draftProxy(draft);
        state.legacy = null;
        const existingId =
          draft.id && state.profiles.some((profile) => profile.id === draft.id)
            ? draft.id
            : null;
        let id: string;
        if (existingId) {
          id = existingId;
          const profile = state.profiles.find((p) => p.id === id)!;
          if (
            profile.proxy.host !== proxy.host ||
            profile.proxy.port !== proxy.port ||
            profile.proxy.protocol !== proxy.protocol
          ) {
            profile.country = null;
            profile.latency_ms = null;
          }
          profile.proxy = proxy;
        } else {
          let n = state.profiles.length + 1;
          while (state.profiles.some((profile) => profile.id === `p-${n}`)) n++;
          id = `p-${n}`;
          state.profiles.push({
            id,
            proxy,
            country: null,
            latency_ms: null,
          });
        }
        if (pass) passwords.set(id, pass);
        else passwords.delete(id);
        state.active_profile_id = id;
        state.proxy = { ...proxy };
        return id;
      }),
    selectProfile: (id) =>
      reply(() => {
        const profile = state.profiles.find((profile) => profile.id === id);
        if (!profile) throw "Профиль не найден";
        state.active_profile_id = id;
        state.proxy = { ...profile.proxy };
      }),
    deleteProfile: (id) =>
      reply(() => {
        const before = state.profiles.length;
        state.profiles = state.profiles.filter((profile) => profile.id !== id);
        if (state.profiles.length === before) throw "Профиль не найден";
        passwords.delete(id);
        if (state.active_profile_id === id) {
          state.active_profile_id = state.profiles[0]?.id ?? null;
        }
        const active = state.profiles.find(
          (profile) => profile.id === state.active_profile_id,
        );
        state.proxy = active ? { ...active.proxy } : null;
      }),
    testProxy: (draft) =>
      reply(() => {
        validateDraft(draft);
        return {
          ...fixture.report,
          latency_ms: fixture.report.latency_ms ?? 42,
        };
      }),
  };
}
