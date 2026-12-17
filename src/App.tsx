import { api } from "./ipc/api";
import { AppsGroup } from "./components/AppsGroup";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { ProxyCard } from "./components/ProxyCard";
import { SettingsGroup } from "./components/SettingsGroup";
import { Toast } from "./components/Toast";
import { ToolsGroup } from "./components/ToolsGroup";
import { Wordmark } from "./components/Wordmark";
import { useController } from "./state/useController";

export default function App() {
  const [model, dispatch] = useController(api);
  const { state, report, busy } = model;

  return (
    <>
      {/* data-ready — сигнал для снимков: первое состояние получено и первая проверка прокси закончилась. */}
      <main
        className="column"
        data-ready={state !== null && !model.checking ? "true" : undefined}
      >
        <Wordmark />
        <ProxyCard model={model} dispatch={dispatch} />
        {state && (
          <AppsGroup
            state={state}
            report={report}
            busy={busy}
            dispatch={dispatch}
          />
        )}
        {state && (
          <ToolsGroup
            state={state}
            report={report}
            busy={busy}
            dispatch={dispatch}
          />
        )}
        {state && (
          <SettingsGroup state={state} busy={busy} dispatch={dispatch} />
        )}
      </main>
      {model.toast && <Toast text={model.toast.text} />}
      {model.confirm && (
        <ConfirmDialog confirm={model.confirm} dispatch={dispatch} />
      )}
    </>
  );
}
