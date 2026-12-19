import form from "../../src-tauri/fixtures/demo/form.json";
import view from "../../src-tauri/fixtures/demo/view.json";
import ok from "../../src-tauri/fixtures/demo/ok.json";
import warn from "../../src-tauri/fixtures/demo/warn.json";
import legacy from "../../src-tauri/fixtures/demo/legacy.json";
import tools from "../../src-tauri/fixtures/demo/tools.json";
import toast from "../../src-tauri/fixtures/demo/toast.json";
import dialog from "../../src-tauri/fixtures/demo/dialog.json";
import diagnostics from "../../src-tauri/fixtures/demo/diagnostics.json";
import settings from "../../src-tauri/fixtures/demo/settings.json";

import type { DemoFixture } from "./types";

// TypeScript расширяет строки JSON до `string`, поэтому сверить фикстуру с типом IPC можно только
// по строению. Значения перечислений (link, verdict, overlay) гарантирует Rust-тест, который их породил.
// Обновить фикстуры: UPDATE_FIXTURES=1 cargo test в src-tauri.
type Shape<T> = T extends object
  ? { [K in keyof T]: Shape<T[K]> }
  : T extends string
    ? string
    : T;

const fixtures = {
  form,
  view,
  ok,
  warn,
  legacy,
  tools,
  toast,
  dialog,
  diagnostics,
  settings,
} satisfies Record<string, Shape<DemoFixture>>;

export const FIXTURES = fixtures as Record<string, DemoFixture>;
