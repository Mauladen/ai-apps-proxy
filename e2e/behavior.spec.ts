import { expect, test, type Page } from "@playwright/test";

const open = (page: Page, demo: string) => page.goto(`/?demo=${demo}&delay=0`);
// exact: «Прокси для Codex» иначе находит и строку Codex CLI.
const proxySwitch = (page: Page, name: string) =>
  page.getByRole("switch", { name: `Прокси для ${name}`, exact: true });
const dialog = (page: Page) => page.getByRole("dialog");

test("чужой прокси в системе: включение маршрута спрашивает, «Отмена» ничего не меняет", async ({
  page,
}) => {
  await open(page, "warn");
  // В образце warn релей работает, а вопрос задают, только когда он выключен. Выключаем маршруты без перезапуска.
  for (const name of ["Claude Desktop", "Antigravity"]) {
    await proxySwitch(page, name).click();
    await page.getByRole("button", { name: "Отмена" }).click();
    await expect(proxySwitch(page, name)).toHaveAttribute(
      "aria-checked",
      "false",
    );
  }

  await proxySwitch(page, "Codex").click();
  await expect(dialog(page)).toContainText(
    "В системе уже включён прокси (обычно его ставит VPN). Всё равно включить?",
  );
  await page.getByRole("button", { name: "Отмена" }).click();
  await expect(dialog(page)).toBeHidden();
  await expect(proxySwitch(page, "Codex")).toHaveAttribute(
    "aria-checked",
    "false",
  );
});

test("поле прокси: Enter на пустом молчит, плохая строка остаётся с ошибкой, хорошая сохраняется", async ({
  page,
}) => {
  await open(page, "form");
  const input = page.getByPlaceholder("Вставьте прокси");
  await input.focus();
  await input.press("Enter");
  await expect(page.locator(".error")).toHaveCount(0);

  await input.fill("abc");
  await page.getByRole("button", { name: "Сохранить" }).click();
  await expect(page.locator(".error")).toHaveText(
    "Ожидал от двух до четырёх частей, а получил 1",
  );
  await expect(input).toHaveValue("abc");

  await input.fill("h.example:8080");
  await page.getByRole("button", { name: "Сохранить" }).click();
  await expect(page.locator(".endpoint")).toHaveText("h.example:8080");
  await expect(page.locator(".pill.ok")).toHaveText("Работает");
});

test("«Изменить» ставит фокус в поле, Enter сохраняет новый адрес", async ({
  page,
}) => {
  await open(page, "ok");
  await page.getByRole("button", { name: "Изменить" }).click();
  const input = page.getByPlaceholder("Вставьте прокси");
  await expect(input).toBeFocused();
  await input.fill("new.example:3128");
  await input.press("Enter");
  await expect(page.locator(".endpoint")).toHaveText("new.example:3128");
  await expect(page.getByRole("button", { name: "Изменить" })).toBeVisible();
});

test("«Отмена» в правке возвращает к просмотру без сохранения", async ({
  page,
}) => {
  await open(page, "ok");
  await expect(page.locator(".endpoint")).toHaveText("proxy.example.com:8000");
  await page.getByRole("button", { name: "Изменить" }).click();
  const input = page.getByPlaceholder("Вставьте прокси");
  await input.fill("new.example:3128");
  await page.getByRole("button", { name: "Отмена" }).click();
  await expect(page.locator(".endpoint")).toHaveText("proxy.example.com:8000");
  await expect(input).toHaveCount(0);

  await page.getByRole("button", { name: "Изменить" }).click();
  await expect(input).toHaveValue("");
});

test("переключатель «Запускать при входе» работает", async ({ page }) => {
  await open(page, "form");
  const sw = page.getByRole("switch", { name: "Запускать при входе" });
  await expect(sw).toHaveAttribute("aria-checked", "false");
  await sw.click();
  await expect(sw).toHaveAttribute("aria-checked", "true");
  await sw.click();
  await expect(sw).toHaveAttribute("aria-checked", "false");
});

test("путь обёртки CLI показывается и копируется", async ({ page }) => {
  await open(page, "tools");
  const codex = page.locator(".tool-row", { hasText: "Codex CLI" });
  const path = codex.locator(".tool-path");
  await expect(path).toHaveText("~/.ai-apps-proxy-codex/bin/codex");
  await path.click();
  await expect(page.locator(".toast")).toContainText(/скопирован/);
});

test("клик по статусу прокси запускает повторную проверку", async ({
  page,
}) => {
  await page.goto("/?demo=ok&delay=300");
  await page.locator('[data-ready="true"]').waitFor();
  await expect(page.locator(".proxy-card .pill")).toHaveText("Работает");
  await page.getByRole("button", { name: "Работает" }).click();
  await expect(page.locator(".proxy-card .pill")).toHaveText("Проверяю");
  await expect(page.locator(".proxy-card .pill")).toHaveText("Работает");
});

test("инструмент терминала: подсказка про перезапуск только после включения и живёт 4 с", async ({
  page,
}) => {
  await open(page, "tools");
  const toast = page.locator(".toast");
  await proxySwitch(page, "Claude Code").click();
  await expect(proxySwitch(page, "Claude Code")).toHaveAttribute(
    "aria-checked",
    "false",
  );
  await expect(toast).toHaveCount(0);

  await proxySwitch(page, "Claude Code").click();
  await expect(toast).toHaveText("Перезапустите терминал и редактор");
  await expect(toast).toBeHidden({ timeout: 6000 });
});

test("Antigravity CLI: подсказка про перезапуск только при включении", async ({
  page,
}) => {
  await open(page, "tools");
  const toast = page.locator(".toast");
  const sw = proxySwitch(page, "Antigravity CLI");
  await sw.click();
  await expect(sw).toHaveAttribute("aria-checked", "false");
  await expect(toast).toHaveCount(0);

  await sw.click();
  await expect(sw).toHaveAttribute("aria-checked", "true");
  await expect(toast).toHaveText("Перезапустите терминал и редактор");
});

test("терминал: «Не та страна» и некритичные проблемы инструментов", async ({
  page,
}) => {
  await open(page, "diagnostics");
  const rows = page.locator(".tool-row");
  await expect(rows).toHaveCount(3);

  const claude = rows.filter({ hasText: "Claude Code" });
  await expect(claude).toContainText("settings.json повреждён");
  await expect(claude.getByText("Не та страна")).toHaveCount(0);

  const codex = rows.filter({ hasText: "Codex CLI" });
  await expect(codex).toContainText(
    "обёртка есть, но не подключена в ~/.zshrc",
  );
  await expect(codex.getByText("Не та страна")).toBeVisible();

  const agy = rows.filter({ hasText: "Antigravity CLI" });
  await expect(agy).toContainText("Прокси сменился — перевключите");
  await expect(agy.getByText("Не та страна")).toBeVisible();

  const stale = page.locator(".setting-row", { hasText: "Служба релея" });
  await expect(stale).toBeVisible();
  await stale.getByRole("button", { name: "Обновить службу" }).click();
  await expect(stale).toHaveCount(0);
});

test("маршрут запущенной программы: предложение перезапустить на выключение и на включение", async ({
  page,
}) => {
  await open(page, "ok");
  const claude = proxySwitch(page, "Claude Desktop");
  await claude.click();
  await expect(dialog(page)).toContainText(
    "Перезапустить Claude Desktop, чтобы он пошёл напрямую?",
  );
  await page.getByRole("button", { name: "Отмена" }).click();
  await expect(dialog(page)).toBeHidden();

  await claude.click();
  await expect(dialog(page)).toContainText(
    "Перезапустить Claude Desktop, чтобы он пошёл через прокси?",
  );
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await expect(claude).toHaveAttribute("aria-checked", "true");
});

test("«Открыть» держит строку занятой 1,5 с", async ({ page }) => {
  await open(page, "ok");
  const codex = page.locator(".app-row", { hasText: "Codex" });
  const openButton = codex.getByRole("button", { name: "Открыть" });
  await openButton.click();
  await expect(openButton).toBeDisabled();
  await expect(proxySwitch(page, "Codex")).toBeDisabled();
  await page.waitForTimeout(1300);
  await expect(openButton).toBeDisabled();
  await expect(openButton).toBeEnabled({ timeout: 2000 });
  await expect(proxySwitch(page, "Codex")).toBeEnabled();
});

test("кнопка диалога отвечает на Enter без кольца фокуса; кольцо даёт Tab, щелчок его снимает", async ({
  page,
}) => {
  await open(page, "dialog");
  await expect(page.getByRole("button", { name: "Включить" })).toHaveCSS(
    "outline-style",
    "none",
  );
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();

  // WebKit не переводит Tab на кнопки, поэтому фокус ставим программно, как это делает диалог.
  const first = page.getByRole("button", { name: "Открыть" }).first();
  await page.keyboard.press("Tab");
  await first.focus();
  await expect(first).toHaveCSS("outline-style", "solid");

  await page.mouse.click(440, 900);
  await first.focus();
  await expect(first).toHaveCSS("outline-style", "none");
});

test("настройки прокси: выбор профиля меняет активный сервер", async ({
  page,
}) => {
  await open(page, "settings");
  await page.getByRole("button", { name: "Настройки прокси" }).click();
  await expect(
    page.getByRole("heading", { name: "Настройка прокси" }),
  ).toBeVisible();
  await page
    .getByRole("button", { name: /eu-central\.proxy\.ai:1080/ })
    .click();
  await page.getByRole("button", { name: "Назад к статусу" }).click();
  await expect(page.locator(".endpoint")).toHaveText("eu-central.proxy.ai:1080");
});

test("новый профиль: SOCKS5, разбор вставки, проверка и сохранение", async ({
  page,
}) => {
  await open(page, "settings");
  await page.getByRole("button", { name: "Настройки прокси" }).click();
  await page.getByRole("button", { name: "+ Добавить" }).click();

  // Пустой черновик не уходит на проверку.
  await page.getByRole("button", { name: "Проверить" }).click();
  await expect(page.locator(".error")).toHaveText("Укажите хост");

  await page.getByRole("button", { name: "SOCKS5", exact: true }).click();
  await page
    .getByRole("button", { name: "HTTP / HTTPS", exact: true })
    .click();
  // Вставка полного адреса разбирает протокол, логин, пароль, хост и порт.
  await page
    .getByLabel("Хост")
    .fill("socks5://u:p@new.proxy.ai:1080");
  await expect(page.getByLabel("Хост")).toHaveValue("new.proxy.ai");
  await expect(page.getByLabel("Порт")).toHaveValue("1080");
  await expect(page.getByLabel("Логин")).toHaveValue("u");
  await expect(page.getByLabel("Пароль")).toHaveValue("p");

  await page.getByRole("button", { name: "Проверить" }).click();
  await expect(page.getByText("Доступен · 42 ms")).toBeVisible();
  await page.getByRole("button", { name: "Сохранить и применить" }).click();
  await expect(page.locator(".endpoint")).toHaveText("new.proxy.ai:1080");

  await page.getByRole("button", { name: "Настройки прокси" }).click();
  const row = page.getByRole("button", { name: /new\.proxy\.ai:1080/ });
  await expect(row).toContainText("SOCKS5");
});

test("«Отмена» в настройках возвращает на главный экран без сохранения", async ({
  page,
}) => {
  await open(page, "settings");
  await expect(page.locator(".endpoint")).toHaveText("us-west.proxy.ai:8443");
  await page.getByRole("button", { name: "Настройки прокси" }).click();
  await page.getByLabel("Хост").fill("changed.example");
  await page.getByRole("button", { name: "Отмена" }).click();
  await expect(page.locator(".endpoint")).toHaveText("us-west.proxy.ai:8443");
});
