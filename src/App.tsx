import { api } from "./ipc/api";
import { AppsGroup } from "./components/AppsGroup";
import { ConfirmDialog } from "./components/ConfirmDialog";
import { Header } from "./components/Header";
import { ProxyCard } from "./components/ProxyCard";
import { ProxySettingsView } from "./components/ProxySettingsView";
import { SettingsGroup } from "./components/SettingsGroup";
import { Toast } from "./components/Toast";
import { ToolsGroup } from "./components/ToolsGroup";
import { TOOLS } from "./state/controller";
import { useController } from "./state/useController";

export default function App() {
  const [model, dispatch] = useController(api);
  const { state, report, busy } = model;
  const activeCount = state
    ? state.apps.filter((app) => app.installed && app.routed).length +
      TOOLS.filter((tool) => tool.info(state).configured).length
    : 0;

  return (
    <div className="relative h-screen w-full">
      <div aria-hidden="true" className="popover-arrow" />
      <div className="absolute inset-x-0 top-2.5 bottom-0 overflow-hidden rounded-lg bg-background">
        {/* data-ready — сигнал для снимков: первое состояние получено и первая проверка прокси закончилась. */}
        <main
          className="h-full w-full max-w-[390px] mx-auto p-page-margin flex flex-col gap-gutter-lg overflow-y-auto"
          data-ready={state !== null && !model.checking ? "true" : undefined}
        >
          {model.view === "settings" ? (
            <ProxySettingsView model={model} dispatch={dispatch} />
          ) : (
            <>
              <Header
                activeCount={activeCount}
                onOpenSettings={() => dispatch({ kind: "openSettings" })}
              />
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
            </>
          )}
        </main>
        {model.toast && <Toast text={model.toast.text} />}
        {model.confirm && (
          <ConfirmDialog confirm={model.confirm} dispatch={dispatch} />
        )}
      </div>
    </div>
  );
}
