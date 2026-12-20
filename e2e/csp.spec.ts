import { expect, test } from "@playwright/test";

import config from "../src-tauri/tauri.conf.json" with { type: "json" };

// Окно Tauri загружает не dev-сервер, а собранный `dist/` под CSP из tauri.conf.json.
// Нарушение CSP даёт белое окно, поэтому проверяем собранный бандл под той же политикой.
test("собранный фронтенд стартует под CSP окна", async ({ page }) => {
  const url = "http://localhost:4173/?demo=form&delay=0";
  // CSP действует на документ, поэтому заголовок нужен только его ответу.
  // Перехват шрифтов падает при закрытии страницы: WebKit ещё качает их после проверок.
  await page.route(url, async (route) => {
    const response = await route.fetch();
    await route.fulfill({
      response,
      headers: {
        ...response.headers(),
        "content-security-policy": config.app.security.csp,
      },
    });
  });

  const problems: string[] = [];
  page.on("console", (message) => {
    if (message.type() === "error") problems.push(message.text());
  });
  page.on("pageerror", (error) => problems.push(String(error)));

  await page.goto(url);
  await page.locator('[data-ready="true"]').waitFor();
  await expect(page.getByPlaceholder("Вставьте прокси")).toBeVisible();

  expect(problems).toEqual([]);
});
