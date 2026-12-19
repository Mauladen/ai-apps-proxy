// Логика окна: чистая reduce(model, msg) и runAction(action, api), порт Window::handle и App::dispatch.

import type { Api } from "../ipc/api";
import type {
  AppInfo,
  AppState,
  Proxy,
  ProxyDraft,
  ProxyProfile,
  ProxyProtocol,
  Report,
  ServiceInfo,
  ToolInfo,
} from "../ipc/types";
import { copyText } from "../lib/clipboard";
import { COUNTRY } from "../lib/country";
import { T } from "../lib/texts";

export const BUSY_SAVE = "save-proxy";
export const BUSY_ADOPT = "adopt";
export const BUSY_AUTOSTART = "autostart";
export const BUSY_SERVICE = "refresh-service";
export const BUSY_DIAGNOSTICS = "copy-diagnostics";
export const BUSY_PROFILE = "save-profile";
export const REFRESH_EVERY_MS = 4000;
export const TOAST_MS = 4000;
export const OPEN_BUSY_MS = 1500;

/** Инструменты терминала в порядке списка: id команды `tool_set`, имя и состояние. */
export const TOOLS = [
  {
    id: "claude-code",
    name: "Claude Code",
    check: "claude_ai",
    wrapper: null,
    info: (s: AppState) => s.claude_code,
  },
  {
    id: "codex-cli",
    name: "Codex CLI",
    check: "openai",
    wrapper: "~/.ai-apps-proxy-codex/bin/codex",
    info: (s: AppState) => s.codex_cli,
  },
  {
    id: "antigravity-cli",
    name: "Antigravity CLI",
    check: "google",
    wrapper: "~/.ai-apps-proxy-agy/bin/agy",
    info: (s: AppState) => s.antigravity_cli,
  },
] as const;

export type Action =
  | { kind: "refresh"; seq: number }
  | { kind: "adoptLegacy" }
  | { kind: "saveProxy"; raw: string }
  | { kind: "checkProxy"; seq: number }
  | { kind: "setRouted"; id: string; on: boolean }
  | { kind: "appAction"; id: string; restart: boolean }
  | { kind: "toolSet"; id: string; on: boolean }
  | { kind: "setAutostart"; on: boolean }
  | { kind: "refreshService" }
  | { kind: "copyDiagnostics"; report: Report | null }
  | { kind: "selectProfile"; id: string }
  | { kind: "deleteProfile"; id: string }
  | { kind: "saveProfile"; draft: ProxyDraft }
  | { kind: "testProxy"; draft: ProxyDraft; seq: number };

export type Confirm = {
  text: string;
  ok: string;
  then: Action | null;
  busy: string | null;
};

export type DraftTest = {
  checking: boolean;
  report: Report | null;
  error: string;
  seq: number;
};

export type Model = {
  state: AppState | null;
  report: Report | null;
  checking: boolean;
  editing: boolean;
  input: string;
  parseError: string;
  busy: ReadonlySet<string>;
  toast: { text: string; seq: number } | null;
  confirm: Confirm | null;
  refreshing: boolean;
  awaitingFirstState: boolean;
  checkSeq: number;
  stateSeq: number;
  /** Из demo_overlay(): читается один раз при старте. */
  overlay: "toast" | "dialog" | null;
  view: "home" | "settings";
  draft: ProxyDraft | null;
  draftTest: DraftTest;
};

export type Msg =
  // ответы логики
  | { kind: "state"; state: AppState; seq?: number }
  | { kind: "stateFailed"; seq?: number }
  | { kind: "report"; report: Report | null; seq: number }
  | { kind: "toast"; text: string }
  | { kind: "done"; id: string }
  | { kind: "check" }
  | { kind: "askRestart"; id: string; on: boolean }
  | { kind: "toolEnabled" }
  | { kind: "saved" }
  | { kind: "parseError"; text: string }
  | { kind: "profileSaved" }
  | { kind: "draftReport"; report: Report; seq: number }
  | { kind: "draftError"; text: string; seq?: number }
  // намерения пользователя
  | { kind: "input"; text: string }
  | { kind: "submit"; viaEnter: boolean }
  | { kind: "edit" }
  | { kind: "cancelEdit" }
  | { kind: "adoptClicked" }
  | { kind: "openClicked"; id: string }
  | { kind: "appSwitch"; id: string }
  | { kind: "toolSwitch"; id: string }
  | { kind: "autostartSwitch" }
  | { kind: "refreshServiceClicked" }
  | { kind: "copyDiagnostics" }
  | { kind: "confirmOk" }
  | { kind: "confirmCancel" }
  | { kind: "toastExpired"; seq: number }
  | { kind: "tick" }
  | { kind: "start" }
  | { kind: "overlay"; value: Model["overlay"] }
  | { kind: "openSettings" }
  | { kind: "closeSettings" }
  | { kind: "addProfile" }
  | { kind: "profileClicked"; id: string }
  | { kind: "draftChange"; patch: Partial<ProxyDraft> }
  | { kind: "testDraft" }
  | { kind: "saveDraft" }
  | { kind: "profileDeleteClicked"; id: string };

const emptyDraftTest = (): DraftTest => ({
  checking: false,
  report: null,
  error: "",
  seq: 0,
});

export function initialModel(): Model {
  return {
    state: null,
    report: null,
    checking: false,
    editing: false,
    input: "",
    parseError: "",
    busy: new Set(),
    toast: null,
    confirm: null,
    refreshing: false,
    awaitingFirstState: true,
    checkSeq: 0,
    stateSeq: 0,
    overlay: null,
    view: "home",
    draft: null,
    draftTest: emptyDraftTest(),
  };
}

const capitalize = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

export function emptyDraft(): ProxyDraft {
  return {
    id: null,
    protocol: "http",
    host: "",
    port: 0,
    user: null,
    pass: null,
    keep_password: false,
  };
}

export function draftFromProfile(profile: ProxyProfile): ProxyDraft {
  return {
    id: profile.id,
    protocol: profile.proxy.protocol,
    host: profile.proxy.host,
    port: profile.proxy.port,
    user: profile.proxy.user ?? null,
    pass: null,
    keep_password: profile.proxy.has_password ?? false,
  };
}

/** Локальная проверка формы до вызова бэкенда. */
export function draftError(draft: ProxyDraft): string | null {
  const host = draft.host.trim();
  if (!host) return "Укажите хост";
  if (/[\s@/]/.test(host)) return `«${host}» не похоже на адрес прокси`;
  if (!Number.isInteger(draft.port) || draft.port < 1 || draft.port > 65535) {
    return `«${draft.port}» не похоже на порт (нужно число 1–65535)`;
  }
  if (!draft.user && draft.pass) return "Есть пароль, но нет логина";
  return null;
}

/** Разбирает вставленный в поле «Хост» адрес вида `socks5://user:pass@host:1080`. */
export function parseDraftPaste(text: string): Partial<ProxyDraft> | null {
  const trimmed = text.trim();
  const match = /^([a-z0-9]+):\/\//i.exec(trimmed);
  if (!match) return null;
  const scheme = match[1].toLowerCase();
  let protocol: ProxyProtocol;
  if (scheme === "http" || scheme === "https") protocol = "http";
  else if (scheme === "socks5" || scheme === "socks5h") protocol = "socks5";
  else return null;
  let rest = trimmed.slice(match[0].length).split("/")[0];
  let user: string | null = null;
  let pass: string | null = null;
  const at = rest.lastIndexOf("@");
  if (at >= 0) {
    const creds = rest.slice(0, at);
    rest = rest.slice(at + 1);
    const colon = creds.indexOf(":");
    if (colon >= 0) {
      user = creds.slice(0, colon) || null;
      pass = creds.slice(colon + 1) || null;
    } else {
      user = creds || null;
    }
  }
  let host: string;
  let portText: string;
  if (rest.startsWith("[")) {
    const end = rest.indexOf("]");
    if (end < 0) return null;
    host = rest.slice(1, end);
    portText = rest.slice(end + 1).replace(/^:/, "");
  } else {
    const colon = rest.lastIndexOf(":");
    if (colon < 0) return null;
    host = rest.slice(0, colon);
    portText = rest.slice(colon + 1);
  }
  const port = Number(portText);
  if (!host || !/^[0-9]+$/.test(portText) || port < 1 || port > 65535) {
    return null;
  }
  return { protocol, host, port, user, pass, keep_password: false };
}

const busy = (m: Model, id: string, on: boolean): Model => {
  const next = new Set(m.busy);
  if (on) next.add(id);
  else next.delete(id);
  return { ...m, busy: next };
};

const toast = (m: Model, text: string): Model => ({
  ...m,
  toast: { text, seq: (m.toast?.seq ?? 0) + 1 },
});

/** Выдать проверку прокси. Пока она идёт, статус «Проверяю», а прежний отчёт скрыт. */
const checking = (m: Model): [Model, Action[]] => {
  const checkSeq = m.checkSeq + 1;
  return [
    { ...m, checking: true, report: null, checkSeq },
    [{ kind: "checkProxy", seq: checkSeq }],
  ];
};

const refreshing = (m: Model): [Model, Action[]] => {
  const stateSeq = m.stateSeq + 1;
  return [
    { ...m, refreshing: true, stateSeq },
    [{ kind: "refresh", seq: stateSeq }],
  ];
};

export function reduce(m: Model, msg: Msg): [Model, Action[]] {
  switch (msg.kind) {
    case "start":
      return refreshing(m);
    case "state": {
      if (msg.seq !== undefined && msg.seq < m.stateSeq) return [m, []];
      const first = m.awaitingFirstState;
      let next: Model = {
        ...m,
        state: msg.state,
        refreshing: false,
        awaitingFirstState: false,
        stateSeq: msg.seq === undefined ? m.stateSeq + 1 : m.stateSeq,
      };
      if (first && m.overlay === "toast") next = toast(next, T.restartTerminal);
      if (first && m.overlay === "dialog") {
        next = {
          ...next,
          confirm: { text: T.vpnConfirm, ok: T.enable, then: null, busy: null },
        };
      }
      const draftId = next.draft?.id;
      if (
        next.view === "settings" &&
        draftId &&
        !msg.state.profiles.some((profile) => profile.id === draftId)
      ) {
        const active =
          msg.state.profiles.find(
            (profile) => profile.id === msg.state.active_profile_id,
          ) ?? msg.state.profiles[0];
        next = {
          ...next,
          draft: active ? draftFromProfile(active) : emptyDraft(),
          draftTest: { ...emptyDraftTest(), seq: next.draftTest.seq + 1 },
        };
      }
      if (first && msg.state.proxy && !m.checking) return checking(next);
      return [next, []];
    }
    case "stateFailed":
      if (msg.seq !== undefined && msg.seq < m.stateSeq) return [m, []];
      return [{ ...m, refreshing: false }, []];
    case "report":
      if (msg.seq < m.checkSeq) return [m, []];
      return [{ ...m, checking: false, report: msg.report }, []];
    case "toast":
      return [toast(m, msg.text), []];
    case "done":
      return [busy(m, msg.id, false), []];
    case "saved":
      return checking({
        ...busy(m, BUSY_SAVE, false),
        editing: false,
        input: "",
        parseError: "",
      });
    case "parseError":
      // Как страница оригинала: первая буква заглавная.
      return [
        {
          ...busy(m, BUSY_SAVE, false),
          parseError: msg.text.charAt(0).toUpperCase() + msg.text.slice(1),
        },
        [],
      ];
    case "check":
      return checking(m);
    case "askRestart": {
      const app = m.state?.apps.find((app) => app.id === msg.id);
      if (!app) return [m, []];
      // Уже открытая программа новые настройки не подхватывает, только после перезапуска.
      if (app.running) {
        return [
          {
            ...m,
            confirm: {
              text: T.restartApp(app.name, msg.on),
              ok: T.restart,
              then: { kind: "appAction", id: msg.id, restart: true },
              busy: msg.id,
            },
          },
          [],
        ];
      }
      return [busy(m, msg.id, false), []];
    }
    case "toolEnabled":
      return [toast(m, T.restartTerminal), []];
    case "input":
      return [{ ...m, input: msg.text }, []];
    case "submit": {
      // Кнопка отправляет и пустую строку (ошибку вернёт логика), Enter на пустом поле — нет.
      if (msg.viaEnter && !m.input.trim()) return [m, []];
      if (m.busy.has(BUSY_SAVE)) return [m, []];
      return [
        { ...busy(m, BUSY_SAVE, true), parseError: "" },
        [{ kind: "saveProxy", raw: m.input }],
      ];
    }
    case "edit":
      return [{ ...m, editing: true }, []];
    case "cancelEdit":
      if (!m.editing) return [m, []];
      return [{ ...m, editing: false, input: "", parseError: "" }, []];
    case "adoptClicked":
      if (m.busy.has(BUSY_ADOPT)) return [m, []];
      return [busy(m, BUSY_ADOPT, true), [{ kind: "adoptLegacy" }]];
    case "openClicked":
      if (m.busy.has(msg.id)) return [m, []];
      return [
        busy(m, msg.id, true),
        [{ kind: "appAction", id: msg.id, restart: false }],
      ];
    case "appSwitch": {
      if (m.busy.has(msg.id)) return [m, []];
      const app = m.state?.apps.find((app) => app.id === msg.id);
      if (!app) return [m, []];
      const on = !app.routed;
      const service = m.state?.service;
      if (on && service && !service.active && service.conflicts.length > 0) {
        return [
          {
            ...m,
            confirm: {
              text: T.vpnConfirm,
              ok: T.enable,
              then: { kind: "setRouted", id: msg.id, on },
              busy: msg.id,
            },
          },
          [],
        ];
      }
      return [busy(m, msg.id, true), [{ kind: "setRouted", id: msg.id, on }]];
    }
    case "toolSwitch": {
      if (m.busy.has(msg.id)) return [m, []];
      const info =
        m.state && TOOLS.find((tool) => tool.id === msg.id)?.info(m.state);
      if (!info) return [m, []];
      return [
        busy(m, msg.id, true),
        [{ kind: "toolSet", id: msg.id, on: !info.configured }],
      ];
    }
    case "autostartSwitch": {
      if (!m.state || m.busy.has(BUSY_AUTOSTART)) return [m, []];
      return [
        busy(m, BUSY_AUTOSTART, true),
        [{ kind: "setAutostart", on: !m.state.autostart }],
      ];
    }
    case "refreshServiceClicked": {
      if (m.busy.has(BUSY_SERVICE)) return [m, []];
      return [busy(m, BUSY_SERVICE, true), [{ kind: "refreshService" }]];
    }
    case "copyDiagnostics": {
      if (m.busy.has(BUSY_DIAGNOSTICS)) return [m, []];
      return [
        busy(m, BUSY_DIAGNOSTICS, true),
        [{ kind: "copyDiagnostics", report: m.report }],
      ];
    }
    case "confirmOk": {
      const { confirm } = m;
      if (!confirm) return [m, []];
      const next = confirm.busy ? busy(m, confirm.busy, true) : m;
      return [{ ...next, confirm: null }, confirm.then ? [confirm.then] : []];
    }
    case "confirmCancel": {
      const { confirm } = m;
      if (!confirm) return [m, []];
      const next = confirm.busy ? busy(m, confirm.busy, false) : m;
      return [{ ...next, confirm: null }, []];
    }
    case "toastExpired":
      // Старый таймер не гасит новый тост.
      return m.toast?.seq === msg.seq ? [{ ...m, toast: null }, []] : [m, []];
    case "tick":
      // Пока открыт диалог или идёт обновление, новое не начинается. Без состояния оно повторяется.
      if (m.confirm || m.refreshing) return [m, []];
      return refreshing(m);
    case "overlay":
      return [{ ...m, overlay: msg.value }, []];
    case "openSettings":
      return [
        {
          ...m,
          view: "settings",
          draft: (() => {
            const active =
              m.state?.profiles.find(
                (profile) => profile.id === m.state?.active_profile_id,
              ) ?? m.state?.profiles[0];
            return active ? draftFromProfile(active) : emptyDraft();
          })(),
          draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
        },
        [],
      ];
    case "closeSettings":
      if (m.view === "home") return [m, []];
      return [
        {
          ...m,
          view: "home",
          draft: null,
          draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
        },
        [],
      ];
    case "addProfile":
      return [
        {
          ...m,
          draft: emptyDraft(),
          draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
        },
        [],
      ];
    case "profileClicked": {
      if (m.busy.has(BUSY_PROFILE)) return [m, []];
      const profile = m.state?.profiles.find(
        (profile) => profile.id === msg.id,
      );
      if (!profile) return [m, []];
      return [
        {
          ...busy(m, BUSY_PROFILE, true),
          draft: draftFromProfile(profile),
          draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
        },
        [{ kind: "selectProfile", id: msg.id }],
      ];
    }
    case "draftChange": {
      if (!m.draft || m.busy.has(BUSY_PROFILE)) return [m, []];
      return [
        {
          ...m,
          draft: { ...m.draft, ...msg.patch },
          draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
        },
        [],
      ];
    }
    case "testDraft": {
      if (!m.draft || m.draftTest.checking || m.busy.has(BUSY_PROFILE)) {
        return [m, []];
      }
      const seq = m.draftTest.seq + 1;
      const invalid = draftError(m.draft);
      if (invalid) {
        return [
          {
            ...m,
            draftTest: { checking: false, report: null, error: invalid, seq },
          },
          [],
        ];
      }
      return [
        {
          ...m,
          draftTest: { checking: true, report: null, error: "", seq },
        },
        [{ kind: "testProxy", draft: m.draft, seq }],
      ];
    }
    case "saveDraft": {
      if (!m.draft || m.busy.has(BUSY_PROFILE)) return [m, []];
      const invalid = draftError(m.draft);
      if (invalid) {
        return [
          {
            ...m,
            draftTest: {
              ...m.draftTest,
              checking: false,
              report: null,
              error: invalid,
            },
          },
          [],
        ];
      }
      return [
        busy(m, BUSY_PROFILE, true),
        [{ kind: "saveProfile", draft: m.draft }],
      ];
    }
    case "profileDeleteClicked": {
      if (m.busy.has(BUSY_PROFILE)) return [m, []];
      return [
        busy(m, BUSY_PROFILE, true),
        [{ kind: "deleteProfile", id: msg.id }],
      ];
    }
    case "profileSaved":
      return checking({
        ...busy(m, BUSY_PROFILE, false),
        view: "home",
        draft: null,
        draftTest: { ...emptyDraftTest(), seq: m.draftTest.seq + 1 },
      });
    case "draftReport":
      if (msg.seq < m.draftTest.seq) return [m, []];
      return [
        {
          ...m,
          draftTest: {
            checking: false,
            report: msg.report,
            error: "",
            seq: m.draftTest.seq,
          },
        },
        [],
      ];
    case "draftError":
      if (msg.seq !== undefined && msg.seq < m.draftTest.seq) return [m, []];
      return [
        {
          ...m,
          draftTest: {
            ...m.draftTest,
            checking: false,
            report: null,
            error: capitalize(msg.text),
          },
        },
        [],
      ];
  }
}

const sleep = (ms: number) =>
  new Promise<void>((resolve) => setTimeout(resolve, ms));

/** Порт App::dispatch: выполняет действие и возвращает сообщения, которые оно вызвало. */
export async function runAction(action: Action, api: Api): Promise<Msg[]> {
  // Само перечитывание может не удаться: тогда окно только выходит из «обновляется».
  const readState = async (seq?: number): Promise<Msg> => {
    try {
      const state = await api.getState();
      return seq === undefined
        ? { kind: "state", state }
        : { kind: "state", state, seq };
    } catch {
      return seq === undefined
        ? { kind: "stateFailed" }
        : { kind: "stateFailed", seq };
    }
  };
  // Не удалось: текст ошибки в тост, «занято» снять, состояние перечитать.
  const failed = async (e: unknown, ...busy: string[]): Promise<Msg[]> => [
    { kind: "toast", text: String(e) },
    ...busy.map((id): Msg => ({ kind: "done", id })),
    await readState(),
  ];

  switch (action.kind) {
    case "refresh":
      return [await readState(action.seq)];
    case "adoptLegacy":
      try {
        await api.adoptLegacy();
        return [
          { kind: "done", id: BUSY_ADOPT },
          await readState(),
          { kind: "check" },
        ];
      } catch (e) {
        return failed(e, BUSY_ADOPT);
      }
    case "saveProxy":
      try {
        await api.saveProxy(action.raw);
        return [{ kind: "saved" }, await readState()];
      } catch (e) {
        return [{ kind: "parseError", text: String(e) }];
      }
    case "checkProxy":
      try {
        return [
          { kind: "report", report: await api.checkProxy(), seq: action.seq },
        ];
      } catch (e) {
        return [
          { kind: "toast", text: String(e) },
          { kind: "report", report: null, seq: action.seq },
        ];
      }
    case "setRouted":
      try {
        await api.setRouted(action.id, action.on);
        return [
          await readState(),
          { kind: "askRestart", id: action.id, on: action.on },
        ];
      } catch (e) {
        return failed(e, action.id);
      }
    case "appAction":
      try {
        await api.appAction(action.id, action.restart);
        // В оригинале: через 1,5 с после открытия «занято» снимается и состояние обновляется.
        if (!action.restart) await sleep(OPEN_BUSY_MS);
        return [{ kind: "done", id: action.id }, await readState()];
      } catch (e) {
        return failed(e, action.id);
      }
    case "toolSet": {
      const { id, on } = action;
      try {
        await api.toolSet(id, on);
        const msgs: Msg[] = [{ kind: "done", id }];
        if (on) msgs.push({ kind: "toolEnabled" });
        return [...msgs, await readState()];
      } catch (e) {
        return failed(e, id);
      }
    }
    case "setAutostart":
      try {
        await api.setAutostart(action.on);
        return [{ kind: "done", id: BUSY_AUTOSTART }, await readState()];
      } catch (e) {
        return failed(e, BUSY_AUTOSTART);
      }
    case "refreshService":
      try {
        await api.refreshService();
        return [{ kind: "done", id: BUSY_SERVICE }, await readState()];
      } catch (e) {
        return failed(e, BUSY_SERVICE);
      }
    case "copyDiagnostics":
      try {
        const text = await api.diagnostics(action.report);
        await copyText(text);
        return [
          { kind: "done", id: BUSY_DIAGNOSTICS },
          { kind: "toast", text: T.diagnosticsCopied },
        ];
      } catch (e) {
        return failed(e, BUSY_DIAGNOSTICS);
      }
    case "selectProfile":
      try {
        await api.selectProfile(action.id);
        return [
          { kind: "done", id: BUSY_PROFILE },
          await readState(),
          { kind: "check" },
        ];
      } catch (e) {
        return failed(e, BUSY_PROFILE);
      }
    case "deleteProfile":
      try {
        await api.deleteProfile(action.id);
        const state = await api.getState();
        const msgs: Msg[] = [
          { kind: "done", id: BUSY_PROFILE },
          { kind: "state", state },
        ];
        if (state.proxy) msgs.push({ kind: "check" });
        return msgs;
      } catch (e) {
        return failed(e, BUSY_PROFILE);
      }
    case "testProxy":
      try {
        return [
          {
            kind: "draftReport",
            report: await api.testProxy(action.draft),
            seq: action.seq,
          },
        ];
      } catch (e) {
        return [{ kind: "draftError", text: String(e), seq: action.seq }];
      }
    case "saveProfile":
      try {
        await api.saveProfile(action.draft);
        return [{ kind: "profileSaved" }, await readState()];
      } catch (e) {
        return [
          { kind: "draftError", text: String(e) },
          { kind: "done", id: BUSY_PROFILE },
        ];
      }
  }
}

/** `regionBad(check)`: прокси отвечает, а сервис не обслуживает страну этого IP. */
export function regionBad(report: Report | null, check: string): boolean {
  if (report?.link !== "ok") return false;
  switch (check) {
    case "anthropic":
    case "claude_ai":
    case "openai":
    case "google":
      return report[check].verdict === "region";
    default:
      return false;
  }
}

/** Предупреждение «Не та страна» в строке включённого инструмента терминала. */
export function toolWarning(
  info: ToolInfo,
  check: string,
  report: Report | null,
): string | null {
  return info.configured && regionBad(report, check) ? T.wrongCountry : null;
}

/** Некритичная проблема инструмента: пояснение бэкенда или устаревший прокси. */
export function toolProblem(info: ToolInfo): string | null {
  const detail = info.detail?.trim();
  if (detail && !detail.startsWith("~/") && !detail.startsWith("/"))
    return detail;
  if (info.configured && !info.current) return T.proxyChanged;
  return null;
}

/** Форма показывается, пока идёт правка, состояние не получено или прокси нет ни своего, ни прежнего. */
export const showForm = (m: Model): boolean =>
  m.editing || !m.state || (!m.state.proxy && !m.state.legacy);

export type Tone = "ok" | "now" | "busy";

/** Статус прокси, как proxyStatus() в оригинале. */
export function proxyStatus(m: Model): { tone: Tone; text: string } | null {
  if (m.checking) return { tone: "busy", text: T.checking };
  switch (m.report?.link) {
    case "auth":
      return { tone: "now", text: T.wrongPassword };
    case "ok":
      return { tone: "ok", text: T.works };
    case "refused":
    case "unreachable":
      return { tone: "now", text: T.noAnswer };
    default:
      return null;
  }
}

/** Подпись под адресом: название страны, незнакомый код как есть, для прежней установки — пояснение. */
export function proxySub(report: Report | null, hasProxy: boolean): string {
  if (!hasProxy) return T.fromPrevious;
  const code = report?.country ?? "";
  return COUNTRY[code] || code;
}

/** Предупреждение в строке программы. */
export function appWarning(
  app: AppInfo,
  service: ServiceInfo,
  report: Report | null,
): string | null {
  if (app.routed && service.active && !service.up) return T.noAnswer;
  if (app.routed && regionBad(report, app.check)) return T.wrongCountry;
  return null;
}

/** Переключатель выключен, если прокси нет и маршрут выключен, или строка занята. */
export const switchDisabled = (
  proxy: Proxy | null,
  on: boolean,
  isBusy: boolean,
): boolean => (!proxy && !on) || isBusy;
