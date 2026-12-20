import { useEffect } from "react";

import type { Confirm } from "../state/controller";
import type { Dispatch } from "../state/useController";
import { T } from "../lib/texts";

import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import { WarningIcon } from "./ui/Icons";

export function ConfirmDialog({
  confirm,
  dispatch,
}: {
  confirm: Confirm;
  dispatch: Dispatch;
}) {
  // Esc слушает окно целиком: фокус мог уйти с кнопки щелчком по затемнению.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") dispatch({ kind: "confirmCancel" });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [dispatch]);

  return (
    <div
      className="absolute inset-0 z-20 bg-scrim-overlay flex items-center justify-center p-gutter-lg"
      role="dialog"
      aria-modal="true"
    >
      <Card
        variant="elevated"
        surface="dialog"
        className="p-gutter-lg gap-gutter-md shadow-lg max-w-[360px]"
      >
        <div className="flex items-start gap-gutter-md">
          <span
            className="inline-flex items-center justify-center w-10 h-10 rounded-md bg-warning-container text-on-warning-container shrink-0"
            aria-hidden="true"
          >
            <WarningIcon />
          </span>
          <div className="flex flex-col gap-gutter-xs min-w-0">
            <p className="font-headline text-title-md text-on-surface text-balance">
              {confirm.text}
            </p>
          </div>
        </div>

        <footer className="flex items-center justify-end gap-gutter-sm pt-gutter-xs">
          <Button
            variant="secondary"
            size="md"
            onClick={() => dispatch({ kind: "confirmCancel" })}
          >
            {T.cancel}
          </Button>
          <Button
            variant="primary"
            size="md"
            autoFocus
            onClick={() => dispatch({ kind: "confirmOk" })}
          >
            {confirm.ok}
          </Button>
        </footer>
      </Card>
    </div>
  );
}
