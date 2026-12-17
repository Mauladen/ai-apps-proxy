import {
  BUSY_AUTOSTART,
  BUSY_DIAGNOSTICS,
  BUSY_SERVICE,
} from "../state/controller";
import { T } from "../lib/texts";

import { GroupTitle } from "./GroupTitle";
import type { GroupProps } from "./GroupTitle";
import { PillButton } from "./PillButton";
import { Switch } from "./Switch";

export function SettingsGroup({ state, busy, dispatch }: GroupProps) {
  return (
    <section className="group">
      <GroupTitle>{T.application}</GroupTitle>
      <div className="card">
        <div className="row setting-row">
          <span className="name">{T.autostart}</span>
          <Switch
            on={state.autostart}
            name={T.autostart}
            label={T.autostart}
            disabled={busy.has(BUSY_AUTOSTART)}
            onClick={() => dispatch({ kind: "autostartSwitch" })}
          />
        </div>
        {state.service.agent_stale && (
          <div className="row setting-row">
            <div className="tool-text">
              <span className="name">{T.staleService}</span>
            </div>
            <PillButton
              variant="ghost"
              size={32}
              disabled={busy.has(BUSY_SERVICE)}
              onClick={() => dispatch({ kind: "refreshServiceClicked" })}
            >
              {T.refreshService}
            </PillButton>
          </div>
        )}
        <div className="row setting-row">
          <span className="name">{T.diagnostics}</span>
          <PillButton
            variant="ghost"
            size={32}
            disabled={busy.has(BUSY_DIAGNOSTICS)}
            onClick={() => dispatch({ kind: "copyDiagnostics" })}
          >
            {T.copyDiagnostics}
          </PillButton>
        </div>
      </div>
    </section>
  );
}
