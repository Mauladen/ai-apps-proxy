import type { Report } from "../ipc/types";
import { COUNTRY } from "../lib/country";
import { appWarning, switchDisabled } from "../state/controller";
import { T } from "../lib/texts";

import { Badge } from "./ui/Badge";
import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import { Section } from "./ui/Section";
import { Switch } from "./ui/Switch";
import type { GroupProps } from "./ui/Section";

export function AppsGroup({
  state,
  report,
  busy,
  dispatch,
}: GroupProps & { report: Report | null }) {
  const apps = state.apps.filter((app) => app.installed);
  if (apps.length === 0) return null;
  const active = apps.filter((app) => app.routed).length;
  const country = report?.country
    ? COUNTRY[report.country] || report.country
    : undefined;

  return (
    <Section title={T.apps} meta={T.countOf(active, apps.length)}>
      <Card variant="outlined" divided>
        {apps.map((app) => {
          const isBusy = busy.has(app.id);
          const warning = appWarning(app, state.service, report);
          return (
            <div
              className="p-gutter-md flex items-center justify-between gap-gutter-sm app-row"
              key={app.id}
            >
              <div
                className={`flex gap-gutter-sm min-w-0 ${
                  warning ? "items-start" : "items-center"
                }`}
              >
                <div
                  className={`w-8 h-8 rounded bg-control border border-outline-variant flex items-center justify-center shrink-0 overflow-hidden ${
                    warning ? "mt-0.5" : ""
                  }`}
                >
                  {app.icon ? (
                    <img
                      className="w-full h-full object-cover"
                      src={app.icon}
                      alt=""
                    />
                  ) : (
                    <span className="font-headline text-title-sm text-on-surface">
                      {Array.from(app.name)[0]}
                    </span>
                  )}
                </div>
                <div className="flex flex-col items-start gap-gutter-xs min-w-0">
                  <span className="font-title text-title-sm text-on-surface">
                    {app.name}
                  </span>
                  {warning ? (
                    <Badge tone="now">{warning}</Badge>
                  ) : (
                    <span className="font-body text-body-sm text-on-surface-variant">
                      {app.routed ? T.viaProxy(country) : T.direct}
                    </span>
                  )}
                </div>
              </div>

              <div className="flex items-center gap-gutter-sm shrink-0">
                <Button
                  variant="tertiary"
                  disabled={isBusy}
                  onClick={() => dispatch({ kind: "openClicked", id: app.id })}
                >
                  {T.open}
                </Button>
                <Switch
                  on={app.routed}
                  name={app.name}
                  disabled={switchDisabled(state.proxy, app.routed, isBusy)}
                  onClick={() => dispatch({ kind: "appSwitch", id: app.id })}
                />
              </div>
            </div>
          );
        })}
      </Card>
    </Section>
  );
}
