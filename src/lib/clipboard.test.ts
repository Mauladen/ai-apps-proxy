import { afterEach, expect, it, vi } from "vitest";

import { copyText } from "./clipboard";

const area = () => ({
  value: "",
  style: {} as Record<string, string>,
  setAttribute: vi.fn(),
  select: vi.fn(),
  remove: vi.fn(),
});

function stubFallback(execCommandResult: boolean) {
  const element = area();
  const appendChild = vi.fn();
  const execCommand = vi.fn(() => execCommandResult);
  vi.stubGlobal("document", {
    createElement: vi.fn(() => element),
    body: { appendChild },
    execCommand,
  });
  return { element, appendChild, execCommand };
}

afterEach(() => {
  vi.unstubAllGlobals();
});

it("копирует через Clipboard API, когда он доступен", async () => {
  const writeText = vi.fn(async () => {});
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const createElement = vi.fn();
  vi.stubGlobal("document", { createElement });

  await copyText("текст");

  expect(writeText).toHaveBeenCalledWith("текст");
  expect(createElement).not.toHaveBeenCalled();
});

it("при отказе Clipboard API падает на execCommand и убирает поле", async () => {
  const writeText = vi.fn(async () => {
    throw new Error("denied");
  });
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const { element, appendChild, execCommand } = stubFallback(true);

  await copyText("запасной путь");

  expect(writeText).toHaveBeenCalledWith("запасной путь");
  expect(element.value).toBe("запасной путь");
  expect(element.setAttribute).toHaveBeenCalledWith("readonly", "");
  expect(appendChild).toHaveBeenCalledWith(element);
  expect(element.select).toHaveBeenCalled();
  expect(execCommand).toHaveBeenCalledWith("copy");
  expect(element.remove).toHaveBeenCalled();
});

it("без Clipboard API использует execCommand и сообщает об отказе", async () => {
  vi.stubGlobal("navigator", {});
  const { element, execCommand } = stubFallback(false);

  await expect(copyText("не вышло")).rejects.toThrow(
    "Не удалось скопировать в буфер обмена",
  );
  expect(execCommand).toHaveBeenCalledWith("copy");
  expect(element.remove).toHaveBeenCalled();
});
