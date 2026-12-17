import { useCallback, useEffect, useRef, useState } from "react";

import type { Api } from "../ipc/api";
import {
  REFRESH_EVERY_MS,
  TOAST_MS,
  initialModel,
  reduce,
  runAction,
} from "./controller";
import type { Msg } from "./controller";

export type Dispatch = (msg: Msg) => void;

/** Модель окна и `dispatch` для неё: `reduce` отвечает сразу, действия выполняются в фоне. */
export function useController(api: Api) {
  const [model, setModel] = useState(initialModel);
  const ref = useRef(model);
  const dispatch = useCallback<Dispatch>(
    (msg) => {
      const [next, actions] = reduce(ref.current, msg);
      ref.current = next;
      setModel(next);
      for (const action of actions)
        void runAction(action, api).then((msgs) => msgs.forEach(dispatch));
    },
    [api],
  );

  useEffect(() => {
    let cancelled = false;
    // Порядок важен: демо-подсказка должна прийти раньше первого состояния.
    api
      .demoOverlay()
      .catch(() => null)
      .then((overlay) => {
        if (cancelled) return;
        dispatch({ kind: "overlay", value: overlay });
        dispatch({ kind: "start" });
      });
    // Скрытое окно не опрашивает бэкенд; при возврате видимости состояние читается сразу.
    const id = setInterval(() => {
      if (!document.hidden) dispatch({ kind: "tick" });
    }, REFRESH_EVERY_MS);
    const onVisibility = () => {
      if (!document.hidden) dispatch({ kind: "tick" });
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      cancelled = true;
      clearInterval(id);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [dispatch, api]);

  useEffect(() => {
    if (!model.toast) return;
    const seq = model.toast.seq;
    const t = setTimeout(
      () => dispatch({ kind: "toastExpired", seq }),
      TOAST_MS,
    );
    return () => clearTimeout(t);
  }, [model.toast, dispatch]);

  return [model, dispatch] as const;
}
