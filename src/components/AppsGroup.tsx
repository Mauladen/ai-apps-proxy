import type { Report } from "../ipc/types";
import { appWarning, switchDisabled } from "../state/controller";
import { T } from "../lib/texts";

import { GroupTitle } from "./GroupTitle";
import type { GroupProps } from "./GroupTitle";
import { PillButton } from "./PillButton";
import { StatusPill } from "./StatusPill";
import { Switch } from "./Switch";

export function AppsGroup({
  state,
  report,
  busy,
  dispatch,
}: GroupProps & { report: Report | null }) {
  const apps = state.apps.filter((app) => app.installed);
  if (apps.length === 0) return null;

  return (
    <section className="group">
      <GroupTitle>{T.apps}</GroupTitle>
      <div className="card">
        {apps.map((app) => {
          const isBusy = busy.has(app.id);
          const warning = appWarning(app, state.service, report);
          return (
            <div className="row app-row" key={app.id}>
              {app.icon ? (
                <img className="ico" src={app.icon} alt="" />
              ) : (
                <span className="ico letter">{Array.from(app.name)[0]}</span>
              )}
              <span className="name">{app.name}</span>
              {warning && <StatusPill tone="now">{warning}</StatusPill>}
              <PillButton
                variant="ghostQuiet"
                size={32}
                disabled={isBusy}
                onClick={() => dispatch({ kind: "openClicked", id: app.id })}
              >
                {T.open}
              </PillButton>
              <Switch
                on={app.routed}
                name={app.name}
                disabled={switchDisabled(state.proxy, app.routed, isBusy)}
                onClick={() => dispatch({ kind: "appSwitch", id: app.id })}
              />
            </div>
          );
        })}
      </div>
    </section>
  );
}
