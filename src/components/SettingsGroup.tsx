import {
  BUSY_AUTOSTART,
  BUSY_DIAGNOSTICS,
  BUSY_SERVICE,
} from "../state/controller";
import { T } from "../lib/texts";

import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import { CopyIcon } from "./ui/Icons";
import { Section } from "./ui/Section";
import type { GroupProps } from "./ui/Section";
import { Switch } from "./ui/Switch";

export function SettingsGroup({ state, busy, dispatch }: GroupProps) {
  return (
    <Section title={T.application}>
      <Card variant="outlined" divided>
        <div className="p-gutter-md setting-row">
          <label className="flex items-center justify-between gap-gutter-md w-full cursor-pointer">
            <span className="font-body text-body-md text-on-surface">
              {T.autostart}
            </span>
            <Switch
              on={state.autostart}
              name={T.autostart}
              label={T.autostart}
              disabled={busy.has(BUSY_AUTOSTART)}
              onClick={() => dispatch({ kind: "autostartSwitch" })}
            />
          </label>
        </div>
        {state.service.agent_stale && (
          <div className="p-gutter-md flex items-center justify-between gap-gutter-sm setting-row">
            <span className="font-body text-body-md text-on-surface min-w-0">
              {T.staleService}
            </span>
            <Button
              variant="accent"
              disabled={busy.has(BUSY_SERVICE)}
              onClick={() => dispatch({ kind: "refreshServiceClicked" })}
            >
              {T.refreshService}
            </Button>
          </div>
        )}
        <div className="p-gutter-md flex items-center justify-between gap-gutter-sm setting-row">
          <span className="font-body text-body-md text-on-surface">
            {T.diagnostics}
          </span>
          <Button
            variant="secondary"
            disabled={busy.has(BUSY_DIAGNOSTICS)}
            onClick={() => dispatch({ kind: "copyDiagnostics" })}
          >
            <CopyIcon className="h-4 w-4 text-on-surface-variant" />
            {T.copyDiagnostics}
          </Button>
        </div>
      </Card>
    </Section>
  );
}
