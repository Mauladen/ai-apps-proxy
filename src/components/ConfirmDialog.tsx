import { useEffect } from "react";

import type { Confirm } from "../state/controller";
import type { Dispatch } from "../state/useController";
import { T } from "../lib/texts";

import { PillButton } from "./PillButton";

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
    <div className="backdrop">
      <div className="dialog" role="dialog" aria-modal="true">
        <p>{confirm.text}</p>
        <div className="dialog-actions">
          <PillButton
            variant="ghost"
            size={36}
            onClick={() => dispatch({ kind: "confirmCancel" })}
          >
            {T.cancel}
          </PillButton>
          <PillButton
            variant="ink"
            size={36}
            autoFocus
            onClick={() => dispatch({ kind: "confirmOk" })}
          >
            {confirm.ok}
          </PillButton>
        </div>
      </div>
    </div>
  );
}
