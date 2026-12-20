import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  envPrefix: ["VITE_", "TAURI_ENV_*"],
  build: {
    target: "safari15",
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
    // CSP окна разрешает шрифты только с 'self': не инлайнить их в CSS как data:.
    assetsInlineLimit: 0,
  },
  test: {
    include: ["src/**/*.test.ts"],
    environment: "node",
    coverage: {
      provider: "v8",
      reporter: ["text", "lcov"],
      thresholds: {
        statements: 88,
        branches: 80,
        functions: 88,
        lines: 90,
        "src/state/**": {
          statements: 90,
          branches: 88,
          functions: 92,
          lines: 94,
        },
        "src/ipc/**": {
          statements: 85,
          branches: 65,
          functions: 90,
          lines: 88,
        },
      },
    },
  },
});
