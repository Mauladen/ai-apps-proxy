import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "e2e",
  webServer: [
    {
      command: "bun run dev",
      url: "http://localhost:1420",
      reuseExistingServer: true,
    },
    // Собранный `dist/` для проверки под CSP окна (csp.spec.ts).
    {
      command: "bun run preview",
      url: "http://localhost:4173",
      reuseExistingServer: true,
    },
  ],
  use: {
    baseURL: "http://localhost:1420",
    viewport: { width: 448, height: 960 },
    deviceScaleFactor: 2,
  },
  // WebKit ближе всего к WKWebView внутри Tauri.
  projects: [
    {
      name: "webkit",
      use: {
        ...devices["Desktop Safari"],
        viewport: { width: 448, height: 960 },
        deviceScaleFactor: 2,
      },
    },
  ],
  // 0.02%: сдвиг блока на 2 px даёт 0.06–0.09%, а рендер на одной машине байт-в-байт одинаков.
  expect: { toHaveScreenshot: { maxDiffPixelRatio: 0.0002 } },
});
