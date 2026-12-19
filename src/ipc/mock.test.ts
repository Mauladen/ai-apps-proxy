import { expect, it } from "vitest";

import { FIXTURES } from "./fixtures";
import { createMock } from "./mock";

const mock = (query = "?demo=ok&delay=0") => createMock(query);

it("отдаёт копии фикстуры, а не её саму", async () => {
  const api = mock();
  const first = await api.getState();
  first.apps[0].routed = false;
  expect((await api.getState()).apps[0].routed).toBe(
    FIXTURES.ok.state.apps[0].routed,
  );
});

it("неизвестный вид показывает ok; задержка задаётся в адресе", async () => {
  expect((await mock("?demo=nope&delay=0").getState()).proxy).toEqual(
    FIXTURES.ok.state.proxy,
  );
  const started = Date.now();
  await mock("?delay=120").getState();
  expect(Date.now() - started).toBeGreaterThanOrEqual(100);
});

it("переключает маршрут и пересчитывает active", async () => {
  const api = mock();
  await api.setRouted("codex", true);
  expect(await api.getState()).toMatchObject({
    service: { active: true },
    apps: expect.arrayContaining([
      expect.objectContaining({ id: "codex", routed: true }),
    ]),
  });
  for (const app of FIXTURES.ok.state.apps.filter((app) => app.routed))
    await api.setRouted(app.id, false);
  await api.setRouted("codex", false);
  expect((await api.getState()).service.active).toBe(false);
});

it("переключает инструмент, «Открыть» ничего не меняет", async () => {
  const api = mock();
  await api.toolSet("claude-code", true);
  expect((await api.getState()).claude_code.configured).toBe(true);
  await api.toolSet("antigravity-cli", true);
  expect((await api.getState()).antigravity_cli.configured).toBe(true);
  await api.toolSet("no-such-tool", true);
  await api.appAction("codex", false);
  await api.toolSet("claude-code", false);
  await api.toolSet("antigravity-cli", false);
  expect(await api.getState()).toEqual(FIXTURES.ok.state);
});

it("переключает автозапуск", async () => {
  const api = mock("?demo=form&delay=0");
  expect((await api.getState()).autostart).toBe(false);
  await api.setAutostart(true);
  expect((await api.getState()).autostart).toBe(true);
  await api.setAutostart(false);
  expect((await api.getState()).autostart).toBe(false);
});

it("возвращает диагностику и обновляет службу", async () => {
  const api = mock("?demo=form&delay=0");
  const diagnostics = await api.diagnostics(FIXTURES.ok.report);
  expect(diagnostics).toContain('"country": "US"');
  await api.refreshService();
});

it("сохраняет прокси и повторяет ошибки разбора оригинала", async () => {
  const api = mock("?demo=legacy&delay=0");
  await expect(api.saveProxy("  ")).rejects.toBe("пустая строка");
  await expect(api.saveProxy("abc")).rejects.toBe(
    "ожидал от двух до четырёх частей, а получил 1",
  );
  await expect(api.saveProxy("a:b:c")).rejects.toBe(
    "три части — не хватает пароля или порта",
  );
  await expect(api.saveProxy("h.example:http")).rejects.toBe(
    "«http» не похоже на порт (нужно число 1–65535)",
  );
  await api.saveProxy(" user:pass@h.example:8080 ");
  expect(await api.getState()).toMatchObject({
    legacy: null,
    proxy: { host: "h.example", port: 8080 },
  });
});

it("переносит прежние настройки, а без них отказывает текстом оригинала", async () => {
  const api = mock("?demo=legacy&delay=0");
  await api.adoptLegacy();
  expect(await api.getState()).toMatchObject({
    legacy: null,
    proxy: { host: "old.example.com", port: 3128 },
  });
  await expect(api.adoptLegacy()).resolves.toBeUndefined();

  const empty = mock("?demo=form&delay=0");
  await expect(empty.adoptLegacy()).rejects.toBe("Прежних настроек не нашлось");
});

it("отдаёт отчёт и подсказку своего вида", async () => {
  expect(await mock("?demo=warn&delay=0").checkProxy()).toEqual(
    FIXTURES.warn.report,
  );
  expect(await mock("?demo=toast&delay=0").demoOverlay()).toBe("toast");
  expect(await mock().demoOverlay()).toBeNull();
});

it("профили: сохраняет, выбирает, удаляет и проверяет черновик", async () => {
  const api = mock("?demo=settings&delay=0");
  const draft = {
    id: null,
    protocol: "socks5" as const,
    host: "h.example",
    port: 1080,
    user: "u",
    pass: "p",
    keep_password: false,
  };
  const id = await api.saveProfile(draft);
  expect(await api.getState()).toMatchObject({
    active_profile_id: id,
    proxy: {
      host: "h.example",
      port: 1080,
      protocol: "socks5",
      has_password: true,
    },
  });
  await api.selectProfile("us-west");
  expect((await api.getState()).proxy).toMatchObject({
    host: "us-west.proxy.ai",
    port: 8443,
  });
  await api.deleteProfile(id);
  expect(
    (await api.getState()).profiles.some((profile) => profile.id === id),
  ).toBe(false);
  expect((await api.testProxy(draft)).latency_ms).toBe(42);
  await expect(
    api.saveProfile({ ...draft, port: 0 }),
  ).rejects.toBe("«0» не похоже на порт (нужно число 1–65535)");
});
