import { describe, expect, it, vi } from "vitest";

import type { Api } from "../ipc/api";
import { FIXTURES } from "../ipc/fixtures";
import type { AppState, Report } from "../ipc/types";
import { copyText } from "../lib/clipboard";
import {
  BUSY_ADOPT,
  BUSY_AUTOSTART,
  BUSY_DIAGNOSTICS,
  BUSY_PROFILE,
  BUSY_SAVE,
  BUSY_SERVICE,
  OPEN_BUSY_MS,
  TOOLS,
  appWarning,
  draftError,
  emptyDraft,
  initialModel,
  parseDraftPaste,
  proxyStatus,
  proxySub,
  reduce,
  regionBad,
  runAction,
  showForm,
  switchDisabled,
  toolProblem,
  toolWarning,
} from "./controller";
import type { Action, Model, Msg } from "./controller";

vi.mock("../lib/clipboard", () => ({ copyText: vi.fn(async () => {}) }));

const state = (name = "ok"): AppState => structuredClone(FIXTURES[name].state);
const report = (name = "ok"): Report => structuredClone(FIXTURES[name].report);
const kinds = (msgs: Msg[]) => msgs.map((msg) => msg.kind);

/** Прогоняет сообщения по очереди и возвращает модель и все выданные действия. */
function handle(messages: Msg[], from: Model = initialModel()) {
  let model = from;
  const actions: Action[] = [];
  for (const msg of messages) {
    const [next, issued] = reduce(model, msg);
    model = next;
    actions.push(...issued);
  }
  return { model, actions };
}

const first = (name = "ok"): Msg[] => [
  { kind: "start" },
  { kind: "state", state: state(name) },
];

/** Подставной backend: пишет имена вызовов в `calls`. */
function fakeApi(overrides: Partial<Api> = {}) {
  const calls: string[] = [];
  const api: Api = {
    getState: async () => {
      calls.push("getState");
      return state();
    },
    saveProxy: async (raw) => {
      calls.push(`saveProxy ${raw}`);
    },
    adoptLegacy: async () => {
      calls.push("adoptLegacy");
    },
    checkProxy: async () => {
      calls.push("checkProxy");
      return report();
    },
    setRouted: async (id, on) => {
      calls.push(`setRouted ${id} ${on}`);
    },
    appAction: async (id, restart) => {
      calls.push(`appAction ${id} ${restart}`);
    },
    toolSet: async (id, on) => {
      calls.push(`toolSet ${id} ${on}`);
    },
    setAutostart: async (on) => {
      calls.push(`setAutostart ${on}`);
    },
    refreshService: async () => {
      calls.push("refreshService");
    },
    diagnostics: async () => {
      calls.push("diagnostics");
      return "{}";
    },
    demoOverlay: async () => null,
    saveProfile: async (draft) => {
      calls.push(`saveProfile ${draft.host}:${draft.port}`);
      return draft.id ?? "p-1";
    },
    selectProfile: async (id) => {
      calls.push(`selectProfile ${id}`);
    },
    deleteProfile: async (id) => {
      calls.push(`deleteProfile ${id}`);
    },
    testProxy: async (draft) => {
      calls.push(`testProxy ${draft.host}:${draft.port}`);
      return report();
    },
    ...overrides,
  };
  return { api, calls };
}

const fails = (text: string) => async () => {
  throw text;
};

describe("reduce", () => {
  it("R1: первое состояние проверяет сохранённый прокси, второе и состояние без прокси — нет", () => {
    const started = handle([{ kind: "start" }]);
    const once = handle([{ kind: "state", state: state("ok") }], started.model);
    expect(once.actions).toEqual([{ kind: "checkProxy", seq: 1 }]);
    // R22: вместе с проверкой статус «Проверяю», прежний отчёт скрыт.
    expect(once.model).toMatchObject({
      checking: true,
      report: null,
      refreshing: false,
      awaitingFirstState: false,
    });

    const again = handle([{ kind: "state", state: state("ok") }], once.model);
    expect(again.actions).toEqual([]);

    const noProxy = handle(first("form"));
    expect(noProxy.actions).toEqual([{ kind: "refresh", seq: 1 }]);
    expect(noProxy.model.checking).toBe(false);
  });

  it("R1: демо-подсказка показывается только с первым состоянием", () => {
    const overlay = (value: Model["overlay"], name = "ok") =>
      handle([{ kind: "overlay", value }, ...first(name)]).model;

    expect(overlay("toast", "form").toast).toEqual({
      text: "Перезапустите терминал и редактор",
      seq: 1,
    });
    expect(overlay("dialog", "form").confirm).toEqual({
      text: "В системе уже включён прокси (обычно его ставит VPN). Всё равно включить?",
      ok: "Включить",
      then: null,
      busy: null,
    });
    expect(overlay(null).toast).toBeNull();
    expect(overlay(null).confirm).toBeNull();

    // Второе состояние не показывает подсказку заново: тост остаётся прежний, диалог не возвращается.
    const shown = overlay("toast");
    expect(
      handle([{ kind: "state", state: state() }], shown).model.toast,
    ).toEqual(shown.toast);
    const closed = handle(
      [{ kind: "confirmCancel" }, { kind: "state", state: state() }],
      overlay("dialog"),
    ).model;
    expect(closed.confirm).toBeNull();
  });

  it("R2, R3: состояние пришло или не пришло — обновление закончено; отчёт снимает «Проверяю»", () => {
    expect(
      handle([{ kind: "start" }, { kind: "stateFailed" }]).model.refreshing,
    ).toBe(false);
    const done = handle(
      [{ kind: "report", report: report("warn"), seq: 1 }],
      handle(first()).model,
    );
    expect(done.model).toMatchObject({
      checking: false,
      report: report("warn"),
    });
    expect(
      handle([{ kind: "report", report: null, seq: 1 }], done.model).model
        .report,
    ).toBeNull();
  });

  it("R8: команда «проверить» запускает проверку и скрывает прежний отчёт", () => {
    const ready = handle([
      ...first(),
      { kind: "report", report: report(), seq: 1 },
    ]).model;
    expect(handle([{ kind: "check" }], ready)).toEqual({
      model: { ...ready, checking: true, report: null, checkSeq: 2 },
      actions: [{ kind: "checkProxy", seq: 2 }],
    });
  });

  it("R4, R5: тост получает следующий номер, «занято» снимается", () => {
    const m = handle([
      ...first(),
      { kind: "openClicked", id: "codex" },
      { kind: "toast", text: "а" },
      { kind: "toast", text: "б" },
      { kind: "done", id: "codex" },
    ]).model;
    expect(m.toast).toEqual({ text: "б", seq: 2 });
    expect(m.busy.size).toBe(0);
  });

  it("R6: сохранённый прокси закрывает форму, чистит поле и запускает проверку", () => {
    // Прокси уже есть и проверен, форму открыли кнопкой «Изменить».
    const editing = handle([
      ...first(),
      { kind: "report", report: report(), seq: 1 },
      { kind: "edit" },
    ]).model;
    const m = handle(
      [
        { kind: "input", text: "h.example:8080" },
        { kind: "submit", viaEnter: true },
        { kind: "saved" },
      ],
      editing,
    );
    expect(m.model).toMatchObject({
      editing: false,
      input: "",
      parseError: "",
      checking: true,
      report: null,
      checkSeq: 2,
    });
    expect(m.model.busy.has(BUSY_SAVE)).toBe(false);
    expect(showForm(m.model)).toBe(false);
    expect(m.actions).toEqual([
      { kind: "saveProxy", raw: "h.example:8080" },
      { kind: "checkProxy", seq: 2 },
    ]);
  });

  it("R7: ошибка строки остаётся под полем, форма и текст не тронуты", () => {
    const editing = handle([...first(), { kind: "edit" }]).model;
    const m = handle(
      [
        { kind: "input", text: "abc" },
        { kind: "submit", viaEnter: false },
        {
          kind: "parseError",
          text: "ожидал от двух до четырёх частей, а получил 1",
        },
      ],
      editing,
    ).model;
    expect(m).toMatchObject({
      editing: true,
      input: "abc",
      parseError: "Ожидал от двух до четырёх частей, а получил 1",
    });
    expect(m.busy.has(BUSY_SAVE)).toBe(false);
    expect(showForm(m)).toBe(true);
  });

  it("правка сохранённого прокси отменяется без сохранения и очищает поле", () => {
    const editing = handle([
      ...first(),
      { kind: "report", report: report(), seq: 1 },
      { kind: "edit" },
      { kind: "input", text: "abc" },
      { kind: "submit", viaEnter: false },
      { kind: "parseError", text: "пустая строка" },
    ]).model;
    expect(editing).toMatchObject({
      editing: true,
      input: "abc",
      parseError: "Пустая строка",
    });

    const cancelled = handle([{ kind: "cancelEdit" }], editing);
    expect(cancelled.actions).toEqual([]);
    expect(cancelled.model).toMatchObject({
      editing: false,
      input: "",
      parseError: "",
    });
    expect(showForm(cancelled.model)).toBe(false);

    // Вне правки отмена ничего не меняет.
    expect(handle([{ kind: "cancelEdit" }], cancelled.model)).toEqual({
      model: cancelled.model,
      actions: [],
    });
  });

  it("R12: Enter на пустом поле молчит, кнопка на пустом поле сохраняет, во время сохранения — молчит", () => {
    const base = handle(first("form")).model;
    expect(handle([{ kind: "submit", viaEnter: true }], base)).toEqual({
      model: base,
      actions: [],
    });

    // Поле не очищается, пока идёт сохранение.
    const saving = handle(
      [
        { kind: "input", text: "  " },
        { kind: "submit", viaEnter: false },
      ],
      base,
    );
    expect(saving.actions).toEqual([{ kind: "saveProxy", raw: "  " }]);
    expect(saving.model).toMatchObject({
      input: "  ",
      busy: new Set([BUSY_SAVE]),
    });

    expect(handle([{ kind: "submit", viaEnter: true }], saving.model)).toEqual({
      model: saving.model,
      actions: [],
    });
    expect(handle([{ kind: "submit", viaEnter: false }], saving.model)).toEqual(
      { model: saving.model, actions: [] },
    );
  });

  it("R9: запущенной программе предлагают перезапуск, незапущенную отпускают", () => {
    const base = handle(first("form")).model;
    const switched = handle(
      [{ kind: "appSwitch", id: "claude-desktop" }],
      base,
    );
    const on = handle(
      [{ kind: "askRestart", id: "claude-desktop", on: true }],
      switched.model,
    );
    expect(on.model.confirm).toEqual({
      text: "Перезапустить Claude Desktop, чтобы он пошёл через прокси?",
      ok: "Перезапустить",
      then: { kind: "appAction", id: "claude-desktop", restart: true },
      busy: "claude-desktop",
    });
    expect(on.model.busy.has("claude-desktop")).toBe(true);

    const off = handle(
      [{ kind: "askRestart", id: "claude-desktop", on: false }],
      switched.model,
    );
    expect(off.model.confirm?.text).toBe(
      "Перезапустить Claude Desktop, чтобы он пошёл напрямую?",
    );
    expect(off.model.busy.has("claude-desktop")).toBe(true);

    const idle = handle(
      [{ kind: "askRestart", id: "codex", on: true }],
      handle([{ kind: "openClicked", id: "codex" }], base).model,
    );
    expect(idle.model.confirm).toBeNull();
    expect(idle.model.busy.has("codex")).toBe(false);

    expect(
      handle([{ kind: "askRestart", id: "no-such-app", on: true }], base),
    ).toEqual({ model: base, actions: [] });
  });

  it("R10, R11, R13, R14: тост, поле, правка и перенос прежних настроек", () => {
    expect(handle([{ kind: "toolEnabled" }]).model.toast).toEqual({
      text: "Перезапустите терминал и редактор",
      seq: 1,
    });
    expect(handle([{ kind: "input", text: "x" }]).model.input).toBe("x");
    const edit = handle([{ kind: "edit" }], handle(first()).model);
    expect(edit.model.editing).toBe(true);
    expect(showForm(edit.model)).toBe(true);
    expect(handle([{ kind: "adoptClicked" }]).actions).toEqual([
      { kind: "adoptLegacy" },
    ]);
  });

  it("R15: «Открыть» занимает строку до ответа", () => {
    expect(handle([{ kind: "openClicked", id: "codex" }])).toMatchObject({
      model: { busy: new Set(["codex"]) },
      actions: [{ kind: "appAction", id: "codex", restart: false }],
    });
  });

  it("R16: чужой прокси в системе при выключенном релее требует подтверждения, иначе маршрут меняется сразу", () => {
    const ready = handle(first()).model;
    // В образце warn есть конфликт; релей в нём работает, поэтому active выключаем руками.
    const vpn = { ...state("warn").service, active: false };
    const on = (name: string, service: AppState["service"], id: string) =>
      handle([{ kind: "appSwitch", id }], {
        ...ready,
        state: { ...state(name), service },
      });

    const asked = on("warn", vpn, "codex");
    expect(asked.model.confirm).toEqual({
      text: "В системе уже включён прокси (обычно его ставит VPN). Всё равно включить?",
      ok: "Включить",
      then: { kind: "setRouted", id: "codex", on: true },
      busy: "codex",
    });
    expect(asked.actions).toEqual([]);

    const setNow = (id: string, on: boolean) => ({
      model: expect.objectContaining({ confirm: null, busy: new Set([id]) }),
      actions: [{ kind: "setRouted", id, on }],
    });
    // Релей уже работает или конфликта нет: оригинал не спрашивает.
    expect(on("warn", { ...vpn, active: true }, "codex")).toEqual(
      setNow("codex", true),
    );
    expect(on("form", { ...vpn, conflicts: [] }, "claude-desktop")).toEqual(
      setNow("claude-desktop", true),
    );
    // Выключение маршрута не спрашивает никогда.
    expect(on("warn", vpn, "claude-desktop")).toEqual(
      setNow("claude-desktop", false),
    );

    expect(handle([{ kind: "appSwitch", id: "no-such-app" }], ready)).toEqual({
      model: ready,
      actions: [],
    });
  });

  it("R17: переключатель инструмента занимает строку и переворачивает настройку", () => {
    const base = handle(first("tools")).model;
    const off = handle([{ kind: "toolSwitch", id: "claude-code" }], base);
    expect(off.actions).toEqual([
      { kind: "toolSet", id: "claude-code", on: false },
    ]);
    expect(off.model.busy.has("claude-code")).toBe(true);
    expect(
      handle(
        [{ kind: "toolSwitch", id: "codex-cli" }],
        handle(first("form")).model,
      ).actions,
    ).toEqual([{ kind: "toolSet", id: "codex-cli", on: true }]);
    const agyOff = handle(
      [{ kind: "toolSwitch", id: "antigravity-cli" }],
      base,
    );
    expect(agyOff.actions).toEqual([
      { kind: "toolSet", id: "antigravity-cli", on: false },
    ]);
    expect(agyOff.model.busy.has("antigravity-cli")).toBe(true);
    expect(
      handle(
        [{ kind: "toolSwitch", id: "antigravity-cli" }],
        handle(first("form")).model,
      ).actions,
    ).toEqual([{ kind: "toolSet", id: "antigravity-cli", on: true }]);
    expect(
      handle([{ kind: "toolSwitch", id: "no-such-tool" }], base),
    ).toMatchObject({ model: base });
  });

  it("переключатель автозапуска занимает строку и переворачивает настройку", () => {
    const base = handle(first("ok")).model;
    expect(base.state?.autostart).toBe(true);
    const off = handle([{ kind: "autostartSwitch" }], base);
    expect(off.actions).toEqual([{ kind: "setAutostart", on: false }]);
    expect(off.model.busy.has(BUSY_AUTOSTART)).toBe(true);
    expect(handle([{ kind: "autostartSwitch" }], off.model)).toEqual({
      model: off.model,
      actions: [],
    });

    const form = handle(first("form")).model;
    expect(form.state?.autostart).toBe(false);
    expect(handle([{ kind: "autostartSwitch" }], form).actions).toEqual([
      { kind: "setAutostart", on: true },
    ]);
    expect(handle([{ kind: "autostartSwitch" }], initialModel())).toEqual({
      model: initialModel(),
      actions: [],
    });
  });

  it("обновление службы после переноса приложения", () => {
    const base = handle(first("ok")).model;
    const service = handle([{ kind: "refreshServiceClicked" }], base);
    expect(service.actions).toEqual([{ kind: "refreshService" }]);
    expect(service.model.busy.has(BUSY_SERVICE)).toBe(true);
    expect(handle([{ kind: "refreshServiceClicked" }], service.model)).toEqual({
      model: service.model,
      actions: [],
    });
  });

  it("копирование диагностики занимает кнопку до ответа", () => {
    const base = handle([
      ...first("ok"),
      { kind: "report", report: report(), seq: 1 },
    ]).model;
    const copied = handle([{ kind: "copyDiagnostics" }], base);
    expect(copied.actions).toEqual([
      { kind: "copyDiagnostics", report: report() },
    ]);
    expect(copied.model.busy.has(BUSY_DIAGNOSTICS)).toBe(true);
    expect(handle([{ kind: "copyDiagnostics" }], copied.model)).toEqual({
      model: copied.model,
      actions: [],
    });
  });

  it("adopt и переключатели защищены busy внутри reduce", () => {
    const adopt = handle([{ kind: "adoptClicked" }]);
    expect(adopt.actions).toEqual([{ kind: "adoptLegacy" }]);
    expect(adopt.model.busy.has(BUSY_ADOPT)).toBe(true);
    expect(handle([{ kind: "adoptClicked" }], adopt.model)).toEqual({
      model: adopt.model,
      actions: [],
    });

    const base = handle(first("form")).model;
    const open = handle([{ kind: "openClicked", id: "codex" }], base);
    expect(handle([{ kind: "openClicked", id: "codex" }], open.model)).toEqual({
      model: open.model,
      actions: [],
    });
    const sw = handle([{ kind: "appSwitch", id: "claude-desktop" }], base);
    expect(
      handle([{ kind: "appSwitch", id: "claude-desktop" }], sw.model),
    ).toEqual({ model: sw.model, actions: [] });
    const tools = handle(first("tools")).model;
    const tool = handle([{ kind: "toolSwitch", id: "codex-cli" }], tools);
    expect(
      handle([{ kind: "toolSwitch", id: "codex-cli" }], tool.model),
    ).toEqual({ model: tool.model, actions: [] });
  });

  it("checkSeq: устаревший отчёт проверки не перетирает новый", () => {
    const ready = handle([
      ...first(),
      { kind: "report", report: report(), seq: 1 },
    ]).model;
    const second = handle([{ kind: "check" }], ready);
    expect(second.actions).toEqual([{ kind: "checkProxy", seq: 2 }]);
    const stale = handle(
      [{ kind: "report", report: report("warn"), seq: 1 }],
      second.model,
    );
    expect(stale).toEqual({ model: second.model, actions: [] });
    const fresh = handle(
      [{ kind: "report", report: report("warn"), seq: 2 }],
      second.model,
    );
    expect(fresh.model.report).toEqual(report("warn"));
    expect(fresh.model.checking).toBe(false);
  });

  it("stateSeq: устаревший refresh не откатывает более свежее состояние", () => {
    const started = handle([{ kind: "start" }]);
    expect(started.actions).toEqual([{ kind: "refresh", seq: 1 }]);
    const freshState = handle(
      [{ kind: "state", state: state("warn") }],
      started.model,
    );
    expect(freshState.model).toMatchObject({ stateSeq: 2, refreshing: false });
    const stale = handle(
      [{ kind: "state", state: state("ok"), seq: 1 }],
      freshState.model,
    );
    expect(stale).toEqual({ model: freshState.model, actions: [] });
    const staleFailure = handle(
      [{ kind: "stateFailed", seq: 1 }],
      freshState.model,
    );
    expect(staleFailure).toEqual({ model: freshState.model, actions: [] });

    const next = handle([{ kind: "tick" }], freshState.model);
    expect(next.actions).toEqual([{ kind: "refresh", seq: 3 }]);
    const accepted = handle(
      [{ kind: "state", state: state("ok"), seq: 3 }],
      next.model,
    );
    expect(accepted.model.state).toEqual(state("ok"));
    expect(accepted.model.stateSeq).toBe(3);
  });

  it("R18, R19: подтверждение выполняет `then` и занимает строку, отмена отпускает её", () => {
    // Чужой прокси в системе и релей выключен: строка свободна, пока человек не ответил.
    const vpn = { ...state("warn").service, active: false };
    const asked = handle([{ kind: "appSwitch", id: "codex" }], {
      ...handle(first()).model,
      state: { ...state("warn"), service: vpn },
    }).model;
    expect(asked.busy.size).toBe(0);

    const ok = handle([{ kind: "confirmOk" }], asked);
    expect(ok.actions).toEqual([{ kind: "setRouted", id: "codex", on: true }]);
    expect(ok.model).toMatchObject({ confirm: null, busy: new Set(["codex"]) });

    const cancelled = handle([{ kind: "confirmCancel" }], asked);
    expect(cancelled.actions).toEqual([]);
    expect(cancelled.model).toMatchObject({ confirm: null, busy: new Set() });

    // Диалог перезапуска: строка занята с момента переключения, отмена отпускает её.
    const restart = handle(
      [
        { kind: "appSwitch", id: "claude-desktop" },
        { kind: "askRestart", id: "claude-desktop", on: true },
      ],
      handle(first("form")).model,
    ).model;
    expect(restart.busy.has("claude-desktop")).toBe(true);
    expect(handle([{ kind: "confirmOk" }], restart).actions).toEqual([
      { kind: "appAction", id: "claude-desktop", restart: true },
    ]);
    expect(
      handle([{ kind: "confirmCancel" }], restart).model.busy.has(
        "claude-desktop",
      ),
    ).toBe(false);

    // Демо-диалог ничего не делает и никого не занимает.
    const demo = handle([
      { kind: "overlay", value: "dialog" },
      ...first(),
    ]).model;
    const closed = handle([{ kind: "confirmOk" }], demo);
    expect(closed.actions).toEqual([]);
    expect(closed.model.confirm).toBeNull();
    expect(closed.model.busy.size).toBe(0);

    expect(handle([{ kind: "confirmOk" }])).toEqual({
      model: initialModel(),
      actions: [],
    });
    expect(handle([{ kind: "confirmCancel" }])).toEqual({
      model: initialModel(),
      actions: [],
    });
  });

  it("R20: таймер старого тоста не гасит новый", () => {
    const m = handle([
      { kind: "toast", text: "а" },
      { kind: "toast", text: "б" },
    ]).model;
    expect(handle([{ kind: "toastExpired", seq: 1 }], m).model.toast).toEqual({
      text: "б",
      seq: 2,
    });
    expect(
      handle([{ kind: "toastExpired", seq: 2 }], m).model.toast,
    ).toBeNull();
  });

  it("R21: состояние обновляется по таймеру, кроме времени открытого диалога и идущего обновления", () => {
    const ready = handle(first()).model;
    expect(handle([{ kind: "tick" }], ready)).toMatchObject({
      model: { refreshing: true, stateSeq: 3 },
      actions: [{ kind: "refresh", seq: 3 }],
    });
    expect(
      handle([{ kind: "tick" }], { ...ready, refreshing: true }).actions,
    ).toEqual([]);
    expect(
      handle([{ kind: "tick" }], {
        ...ready,
        confirm: { text: "x", ok: "y", then: null, busy: null },
      }).actions,
    ).toEqual([]);
    // Пока идёт первое обновление, таймер его не дублирует.
    const starting = handle([{ kind: "start" }]).model;
    expect(handle([{ kind: "tick" }], starting)).toEqual({
      model: starting,
      actions: [],
    });
  });

  it("R21: если первое состояние не получено, чтение повторяется по таймеру", () => {
    const failed = handle([{ kind: "start" }, { kind: "stateFailed" }]).model;
    expect(failed).toMatchObject({ state: null, refreshing: false });
    expect(handle([{ kind: "tick" }], failed)).toEqual({
      model: { ...failed, refreshing: true, stateSeq: 2 },
      actions: [{ kind: "refresh", seq: 2 }],
    });
  });
});

describe("runAction", () => {
  it("refresh → state или stateFailed", async () => {
    expect(await runAction({ kind: "refresh", seq: 1 }, fakeApi().api)).toEqual(
      [{ kind: "state", state: state(), seq: 1 }],
    );
    const { api } = fakeApi({ getState: fails("нет") });
    expect(await runAction({ kind: "refresh", seq: 1 }, api)).toEqual([
      { kind: "stateFailed", seq: 1 },
    ]);
  });

  it("adoptLegacy → state, check; при ошибке toast, state", async () => {
    const ok = fakeApi();
    expect(kinds(await runAction({ kind: "adoptLegacy" }, ok.api))).toEqual([
      "done",
      "state",
      "check",
    ]);
    expect(ok.calls).toEqual(["adoptLegacy", "getState"]);

    const bad = fakeApi({ adoptLegacy: fails("Прежних настроек не нашлось") });
    expect(await runAction({ kind: "adoptLegacy" }, bad.api)).toEqual([
      { kind: "toast", text: "Прежних настроек не нашлось" },
      { kind: "done", id: BUSY_ADOPT },
      { kind: "state", state: state() },
    ]);
  });

  it("saveProxy → saved, state; при ошибке parseError без перечитывания", async () => {
    const ok = fakeApi();
    expect(await runAction({ kind: "saveProxy", raw: "h:1" }, ok.api)).toEqual([
      { kind: "saved" },
      { kind: "state", state: state() },
    ]);
    expect(ok.calls).toEqual(["saveProxy h:1", "getState"]);

    const bad = fakeApi({ saveProxy: fails("пустая строка") });
    expect(await runAction({ kind: "saveProxy", raw: "" }, bad.api)).toEqual([
      { kind: "parseError", text: "пустая строка" },
    ]);
    // После ошибки строка не читается заново: поле не перерисовывается.
    expect(bad.calls).toEqual([]);
  });

  it("checkProxy → report; при ошибке toast и пустой отчёт", async () => {
    expect(
      await runAction({ kind: "checkProxy", seq: 1 }, fakeApi().api),
    ).toEqual([{ kind: "report", report: report(), seq: 1 }]);
    expect(
      await runAction(
        { kind: "checkProxy", seq: 1 },
        fakeApi({ checkProxy: fails("Прокси не ответил") }).api,
      ),
    ).toEqual([
      { kind: "toast", text: "Прокси не ответил" },
      { kind: "report", report: null, seq: 1 },
    ]);
  });

  it("setRouted → свежее состояние раньше askRestart; при ошибке toast, done, state", async () => {
    const ok = fakeApi();
    expect(
      await runAction({ kind: "setRouted", id: "codex", on: true }, ok.api),
    ).toEqual([
      { kind: "state", state: state() },
      { kind: "askRestart", id: "codex", on: true },
    ]);
    expect(ok.calls).toEqual(["setRouted codex true", "getState"]);

    const bad = fakeApi({
      setRouted: fails("Сначала вставьте и сохраните прокси."),
    });
    expect(
      await runAction({ kind: "setRouted", id: "codex", on: false }, bad.api),
    ).toEqual([
      { kind: "toast", text: "Сначала вставьте и сохраните прокси." },
      { kind: "done", id: "codex" },
      { kind: "state", state: state() },
    ]);
  });

  it("Открыть держит строку занятой 1,5 с, перезапуск и ошибка — сразу", async () => {
    vi.useFakeTimers();
    try {
      const open = fakeApi();
      let msgs: Msg[] | undefined;
      runAction(
        { kind: "appAction", id: "codex", restart: false },
        open.api,
      ).then((out) => (msgs = out));
      await vi.advanceTimersByTimeAsync(OPEN_BUSY_MS - 1);
      expect(msgs).toBeUndefined();
      await vi.advanceTimersByTimeAsync(1);
      expect(msgs).toEqual([
        { kind: "done", id: "codex" },
        { kind: "state", state: state() },
      ]);
      expect(open.calls).toEqual(["appAction codex false", "getState"]);

      const restart = fakeApi();
      let out: Msg[] | undefined;
      runAction(
        { kind: "appAction", id: "codex", restart: true },
        restart.api,
      ).then((m) => (out = m));
      await vi.advanceTimersByTimeAsync(0);
      expect(out).toEqual([
        { kind: "done", id: "codex" },
        { kind: "state", state: state() },
      ]);

      const bad = fakeApi({ appAction: fails("Не удалось открыть") });
      let failed: Msg[] | undefined;
      runAction(
        { kind: "appAction", id: "codex", restart: false },
        bad.api,
      ).then((m) => (failed = m));
      await vi.advanceTimersByTimeAsync(0);
      expect(failed).toEqual([
        { kind: "toast", text: "Не удалось открыть" },
        { kind: "done", id: "codex" },
        { kind: "state", state: state() },
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("toolSet → done, подсказка только при включении, state; при ошибке toast, done, state", async () => {
    const on = fakeApi();
    expect(
      kinds(
        await runAction(
          { kind: "toolSet", id: "claude-code", on: true },
          on.api,
        ),
      ),
    ).toEqual(["done", "toolEnabled", "state"]);
    expect(on.calls).toEqual(["toolSet claude-code true", "getState"]);

    const off = fakeApi();
    expect(
      kinds(
        await runAction(
          { kind: "toolSet", id: "codex-cli", on: false },
          off.api,
        ),
      ),
    ).toEqual(["done", "state"]);

    const bad = fakeApi({ toolSet: fails("Неизвестная программа") });
    expect(
      await runAction({ kind: "toolSet", id: "x", on: true }, bad.api),
    ).toEqual([
      { kind: "toast", text: "Неизвестная программа" },
      { kind: "done", id: "x" },
      { kind: "state", state: state() },
    ]);
  });

  it("setAutostart → done, state; при ошибке toast, done, state", async () => {
    const ok = fakeApi();
    expect(await runAction({ kind: "setAutostart", on: true }, ok.api)).toEqual(
      [
        { kind: "done", id: BUSY_AUTOSTART },
        { kind: "state", state: state() },
      ],
    );
    expect(ok.calls).toEqual(["setAutostart true", "getState"]);

    const bad = fakeApi({
      setAutostart: fails("Не удалось сохранить автозапуск"),
    });
    expect(
      await runAction({ kind: "setAutostart", on: false }, bad.api),
    ).toEqual([
      { kind: "toast", text: "Не удалось сохранить автозапуск" },
      { kind: "done", id: BUSY_AUTOSTART },
      { kind: "state", state: state() },
    ]);
  });

  it("refreshService → done и state", async () => {
    const service = fakeApi();
    expect(await runAction({ kind: "refreshService" }, service.api)).toEqual([
      { kind: "done", id: BUSY_SERVICE },
      { kind: "state", state: state() },
    ]);
    expect(service.calls).toEqual(["refreshService", "getState"]);

    const bad = fakeApi({
      refreshService: fails("Не удалось обновить службу"),
    });
    expect(await runAction({ kind: "refreshService" }, bad.api)).toEqual([
      { kind: "toast", text: "Не удалось обновить службу" },
      { kind: "done", id: BUSY_SERVICE },
      { kind: "state", state: state() },
    ]);
  });

  it("copyDiagnostics → буфер, тост; при ошибке тост, done, state", async () => {
    const ok = fakeApi();
    expect(
      await runAction({ kind: "copyDiagnostics", report: report() }, ok.api),
    ).toEqual([
      { kind: "done", id: BUSY_DIAGNOSTICS },
      { kind: "toast", text: "Диагностика скопирована" },
    ]);
    expect(ok.calls).toEqual(["diagnostics"]);
    expect(copyText).toHaveBeenCalledWith("{}");

    const bad = fakeApi({ diagnostics: fails("Не удалось скопировать") });
    expect(
      await runAction({ kind: "copyDiagnostics", report: null }, bad.api),
    ).toEqual([
      { kind: "toast", text: "Не удалось скопировать" },
      { kind: "done", id: BUSY_DIAGNOSTICS },
      { kind: "state", state: state() },
    ]);
  });

  it("если состояние после действия не читается, окно выходит из «обновляется»", async () => {
    const { api } = fakeApi({ getState: fails("нет") });
    expect(
      kinds(
        await runAction({ kind: "toolSet", id: "codex-cli", on: false }, api),
      ),
    ).toEqual(["done", "stateFailed"]);
  });
});

describe("что видит окно", () => {
  // Состояние после первой проверки: отчёт получен, «Проверяю» снят.
  const modelWith = (patch: Partial<Model>): Model => ({
    ...handle([...first(), { kind: "report", report: report(), seq: 1 }]).model,
    ...patch,
  });

  it("статус прокси", () => {
    expect(
      proxyStatus(modelWith({ checking: true, report: report() })),
    ).toEqual({ tone: "busy", text: "Проверяю" });
    const link = (name: Report["link"]) =>
      proxyStatus(modelWith({ report: { ...report(), link: name } }));
    expect(link("auth")).toEqual({ tone: "now", text: "Неверный пароль" });
    expect(link("ok")).toEqual({ tone: "ok", text: "Работает" });
    expect(link("refused")).toEqual({ tone: "now", text: "Не отвечает" });
    expect(link("unreachable")).toEqual({ tone: "now", text: "Не отвечает" });
    expect(proxyStatus(modelWith({ report: null }))).toBeNull();
  });

  it("подпись под адресом", () => {
    expect(proxySub(report(), true)).toBe("США");
    expect(proxySub({ ...report(), country: "ZZ" }, true)).toBe("ZZ");
    expect(proxySub(null, true)).toBe("");
    expect(proxySub(report(), false)).toBe("С прошлой установки");
  });

  it("предупреждение в строке программы", () => {
    const warn = state("warn");
    const [claude, codex, antigravity] = warn.apps;
    // В образце warn релей не работает, поэтому у всех включённых «Не отвечает» раньше «Не той страны».
    expect(
      warn.apps
        .filter((app) => app.routed)
        .map((app) => appWarning(app, warn.service, report("warn"))),
    ).toEqual(["Не отвечает", "Не отвечает"]);
    const up = { ...warn.service, up: true };
    expect(appWarning(claude, up, report("warn"))).toBe("Не та страна");
    expect(appWarning(antigravity, up, report("warn"))).toBe("Не та страна");
    expect(appWarning(codex, up, report("warn"))).toBeNull();
    expect(appWarning(claude, up, report("ok"))).toBeNull();
    expect(appWarning(claude, up, null)).toBeNull();
    const dictator = { ...claude, check: "" };
    expect(appWarning(dictator, up, report("warn"))).toBeNull();
  });

  it("regionBad: только у отвечающего прокси и известной проверки", () => {
    expect(regionBad(report("warn"), "google")).toBe(true);
    expect(regionBad(report("ok"), "google")).toBe(false);
    expect(regionBad({ ...report("warn"), link: "auth" }, "google")).toBe(
      false,
    );
    expect(regionBad(report("warn"), "")).toBe(false);
    expect(regionBad(null, "google")).toBe(false);
  });

  it("предупреждение «Не та страна» для включённых инструментов терминала", () => {
    expect(TOOLS.find((tool) => tool.id === "claude-code")?.check).toBe(
      "claude_ai",
    );
    expect(TOOLS.find((tool) => tool.id === "codex-cli")?.wrapper).toBe(
      "~/.ai-apps-proxy-codex/bin/codex",
    );
    expect(TOOLS.find((tool) => tool.id === "antigravity-cli")?.wrapper).toBe(
      "~/.ai-apps-proxy-agy/bin/agy",
    );
    const on = {
      configured: true,
      current: true,
      detail: "~/.claude/settings.json",
    };
    const off = {
      configured: false,
      current: false,
      detail: "~/.claude/settings.json",
    };
    expect(toolWarning(on, "anthropic", report("warn"))).toBe("Не та страна");
    expect(toolWarning(on, "openai", report("warn"))).toBe("Не та страна");
    expect(toolWarning(on, "google", report("warn"))).toBe("Не та страна");
    expect(toolWarning(off, "google", report("warn"))).toBeNull();
    expect(toolWarning(on, "google", report("ok"))).toBeNull();
    expect(toolWarning(on, "google", null)).toBeNull();
  });

  it("некритичные проблемы инструментов: detail и устаревший прокси", () => {
    expect(
      toolProblem({
        configured: true,
        current: true,
        detail: "~/.ai-apps-proxy-agy/bin/agy",
      }),
    ).toBeNull();
    expect(
      toolProblem({
        configured: false,
        current: false,
        detail: "~/.claude/settings.json",
      }),
    ).toBeNull();
    expect(
      toolProblem({
        configured: true,
        current: false,
        detail: "~/.claude/settings.json",
      }),
    ).toBe("Прокси сменился — перевключите");
    expect(
      toolProblem({
        configured: false,
        current: false,
        detail: "settings.json повреждён",
      }),
    ).toBe("settings.json повреждён");
    expect(
      toolProblem({
        configured: true,
        current: false,
        detail: "обёртка есть, но не подключена в ~/.zshrc",
      }),
    ).toBe("обёртка есть, но не подключена в ~/.zshrc");
    expect(
      toolProblem({ configured: true, current: false, detail: null }),
    ).toBe("Прокси сменился — перевключите");
  });

  it("переключатель без прокси выключен, пока маршрут выключен; занятая строка тоже", () => {
    const proxy = state().proxy;
    expect(switchDisabled(null, false, false)).toBe(true);
    expect(switchDisabled(null, true, false)).toBe(false);
    expect(switchDisabled(proxy, false, false)).toBe(false);
    expect(switchDisabled(proxy, true, true)).toBe(true);
  });

  it("форма: правка, состояние ещё не пришло, прокси нет ни своего, ни прежнего", () => {
    expect(showForm(initialModel())).toBe(true);
    expect(showForm(handle(first()).model)).toBe(false);
    expect(showForm(handle(first("form")).model)).toBe(true);
    expect(showForm(handle(first("legacy")).model)).toBe(false);
    expect(
      showForm(handle([{ kind: "edit" }], handle(first()).model).model),
    ).toBe(true);
  });
});


describe("настройки прокси", () => {
  it("разбор вставленного адреса и проверка черновика", () => {
    expect(parseDraftPaste("socks5://u:p@h.example:1080")).toEqual({
      protocol: "socks5",
      host: "h.example",
      port: 1080,
      user: "u",
      pass: "p",
      keep_password: false,
    });
    expect(parseDraftPaste("https://u@h:443/")).toMatchObject({
      protocol: "http",
      host: "h",
      port: 443,
      user: "u",
      pass: null,
    });
    expect(parseDraftPaste("http://[2001:db8::1]:8080")).toMatchObject({
      host: "2001:db8::1",
      port: 8080,
    });
    expect(parseDraftPaste("h.example:8080")).toBeNull();
    expect(parseDraftPaste("ftp://h:21")).toBeNull();
    expect(parseDraftPaste("socks5://h")).toBeNull();

    const base = { ...emptyDraft(), host: "h", port: 8080 };
    expect(draftError(base)).toBeNull();
    expect(draftError({ ...base, host: " " })).toBe("Укажите хост");
    expect(draftError({ ...base, host: "a/b" })).toBe(
      "«a/b» не похоже на адрес прокси",
    );
    expect(draftError({ ...base, port: 0 })).toBe(
      "«0» не похоже на порт (нужно число 1–65535)",
    );
    expect(draftError({ ...base, port: 70000 })).toBe(
      "«70000» не похоже на порт (нужно число 1–65535)",
    );
    expect(draftError({ ...base, pass: "secret" })).toBe(
      "Есть пароль, но нет логина",
    );
  });

  it("открытие настроек, профиль, черновик, проверка и сохранение", () => {
    const ready = handle([
      ...first("settings"),
      { kind: "report", report: report(), seq: 1 },
    ]).model;

    const opened = handle([{ kind: "openSettings" }], ready).model;
    expect(opened.view).toBe("settings");
    expect(opened.draft).toEqual({
      id: "us-west",
      protocol: "socks5",
      host: "us-west.proxy.ai",
      port: 8443,
      user: null,
      pass: null,
      keep_password: false,
    });

    const added = handle([{ kind: "addProfile" }], opened).model;
    expect(added.draft).toEqual(emptyDraft());
    const picked = handle([{ kind: "profileClicked", id: "eu-central" }], opened);
    expect(picked.actions).toEqual([{ kind: "selectProfile", id: "eu-central" }]);
    expect(picked.model.draft).toMatchObject({
      id: "eu-central",
      protocol: "http",
      host: "eu-central.proxy.ai",
      port: 1080,
    });
    expect(picked.model.busy.has(BUSY_PROFILE)).toBe(true);

    const changed = handle(
      [
        {
          kind: "draftChange",
          patch: { host: "h.example", port: 8080, user: "u", pass: "p" },
        },
      ],
      added,
    ).model;
    expect(changed.draft).toMatchObject({
      host: "h.example",
      port: 8080,
      user: "u",
      pass: "p",
    });

    const seq = changed.draftTest.seq + 1;
    const testing = handle([{ kind: "testDraft" }], changed);
    expect(testing.actions).toEqual([
      { kind: "testProxy", draft: changed.draft, seq },
    ]);
    expect(testing.model.draftTest).toMatchObject({
      checking: true,
      report: null,
      error: "",
    });
    const reported = handle(
      [{ kind: "draftReport", report: report(), seq }],
      testing.model,
    );
    expect(reported.model.draftTest).toMatchObject({
      checking: false,
      report: report(),
      error: "",
    });
    // Старый ответ проверки не перетирает новый черновик.
    expect(
      handle(
        [{ kind: "draftReport", report: report("warn"), seq: 0 }],
        testing.model,
      ),
    ).toEqual({ model: testing.model, actions: [] });

    const invalid = handle([{ kind: "saveDraft" }], added);
    expect(invalid.actions).toEqual([]);
    expect(invalid.model.draftTest.error).toBe("Укажите хост");

    const saving = handle([{ kind: "saveDraft" }], changed);
    expect(saving.actions).toEqual([
      { kind: "saveProfile", draft: changed.draft },
    ]);
    expect(saving.model.busy.has(BUSY_PROFILE)).toBe(true);

    const saved = handle([{ kind: "profileSaved" }], saving.model);
    expect(saved.model).toMatchObject({
      view: "home",
      draft: null,
      checking: true,
      report: null,
    });
    expect(saved.model.busy.has(BUSY_PROFILE)).toBe(false);
    expect(saved.actions).toEqual([{ kind: "checkProxy", seq: 2 }]);
    expect(saved.model.draftTest.seq).toBe(saving.model.draftTest.seq + 1);

    const closed = handle([{ kind: "closeSettings" }], opened);
    expect(closed.model).toMatchObject({ view: "home", draft: null });
  });

  it("runAction: проверка черновика, сохранение и выбор профиля", async () => {
    const ok = fakeApi();
    expect(
      await runAction({ kind: "testProxy", draft: emptyDraft(), seq: 1 }, ok.api),
    ).toEqual([{ kind: "draftReport", report: report(), seq: 1 }]);
    const bad = fakeApi({ testProxy: fails("Прокси не ответил") });
    expect(
      await runAction(
        { kind: "testProxy", draft: emptyDraft(), seq: 1 },
        bad.api,
      ),
    ).toEqual([
      { kind: "draftError", text: "Прокси не ответил", seq: 1 },
    ]);

    const save = fakeApi();
    const draft = { ...emptyDraft(), host: "h.example", port: 8080 };
    expect(
      await runAction({ kind: "saveProfile", draft }, save.api),
    ).toEqual([{ kind: "profileSaved" }, { kind: "state", state: state() }]);
    expect(save.calls).toEqual(["saveProfile h.example:8080", "getState"]);

    const failedSave = fakeApi({ saveProfile: fails("Диск недоступен") });
    expect(
      await runAction({ kind: "saveProfile", draft }, failedSave.api),
    ).toEqual([
      { kind: "draftError", text: "Диск недоступен" },
      { kind: "done", id: BUSY_PROFILE },
    ]);

    const select = fakeApi();
    expect(
      await runAction({ kind: "selectProfile", id: "us-west" }, select.api),
    ).toEqual([
      { kind: "done", id: BUSY_PROFILE },
      { kind: "state", state: state() },
      { kind: "check" },
    ]);
    expect(select.calls).toEqual(["selectProfile us-west", "getState"]);

    const remove = fakeApi();
    expect(
      await runAction({ kind: "deleteProfile", id: "old" }, remove.api),
    ).toEqual([
      { kind: "done", id: BUSY_PROFILE },
      { kind: "state", state: state() },
      { kind: "check" },
    ]);
    expect(remove.calls).toEqual(["deleteProfile old", "getState"]);

    const removeLast = fakeApi({ getState: async () => state("form") });
    expect(
      await runAction({ kind: "deleteProfile", id: "only" }, removeLast.api),
    ).toEqual([
      { kind: "done", id: BUSY_PROFILE },
      { kind: "state", state: state("form") },
    ]);
  });
});

describe("удаление профиля в настройках", () => {
  it("свежее состояние без редактируемого профиля сбрасывает черновик", () => {
    const ready = handle([
      ...first("settings"),
      { kind: "report", report: report(), seq: 1 },
    ]).model;
    const opened = handle([{ kind: "openSettings" }], ready).model;
    const next = state("settings");
    next.profiles = next.profiles.filter((profile) => profile.id !== "us-west");
    next.active_profile_id = "eu-central";
    const updated = handle([{ kind: "state", state: next }], opened).model;
    expect(updated.draft).toMatchObject({
      id: "eu-central",
      host: "eu-central.proxy.ai",
    });
    expect(updated.draftTest.report).toBeNull();
  });
});
