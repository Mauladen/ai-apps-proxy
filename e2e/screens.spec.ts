import { expect, test } from "@playwright/test";

const DEMOS = [
  "form",
  "view",
  "ok",
  "warn",
  "legacy",
  "tools",
  "toast",
  "dialog",
  "diagnostics",
  "settings",
] as const;

// reducedMotion гасит мигание точки «Проверяю», иначе снимки нестабильны.
for (const demo of DEMOS) {
  for (const scheme of ["light", "dark"] as const) {
    test(`${demo} ${scheme}`, async ({ page }) => {
      await page.emulateMedia({ colorScheme: scheme, reducedMotion: "reduce" });
      await page.goto(`/?demo=${demo}&delay=0`);
      await page.locator('[data-ready="true"]').waitFor();
      if (demo === "settings") {
        await page.getByRole("button", { name: "Настройки прокси" }).click();
        await page.getByRole("heading", { name: "Настройка прокси" }).waitFor();
      }
      await expect(page).toHaveScreenshot(`${demo}-${scheme}.png`, {
        fullPage: true,
      });
    });
  }
}
