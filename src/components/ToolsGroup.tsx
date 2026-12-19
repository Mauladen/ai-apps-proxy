import type { Report } from "../ipc/types";
import { copyText } from "../lib/clipboard";
import {
  TOOLS,
  switchDisabled,
  toolProblem,
  toolWarning,
} from "../state/controller";
import { T } from "../lib/texts";

import { Badge } from "./ui/Badge";
import { Card } from "./ui/Card";
import { Section } from "./ui/Section";
import { Switch } from "./ui/Switch";
import type { GroupProps } from "./ui/Section";

export function ToolsGroup({
  state,
  report,
  busy,
  dispatch,
}: GroupProps & { report: Report | null }) {
  const active = TOOLS.filter((tool) => tool.info(state).configured).length;
  return (
    <Section title={T.terminal} meta={T.countOf(active, TOOLS.length)}>
      <Card variant="outlined" divided>
        {TOOLS.map(({ id, name, check, wrapper, info }) => {
          const isBusy = busy.has(id);
          const tool = info(state);
          const on = tool.configured;
          const warning = toolWarning(tool, check, report);
          const problem = toolProblem(tool);
          return (
            <div
              className="p-gutter-md flex items-start justify-between gap-gutter-sm tool-row"
              key={id}
            >
              <div className="flex flex-col items-start gap-gutter-xs min-w-0 flex-1">
                <span className="font-title text-title-sm text-on-surface">
                  {name}
                </span>
                {problem && (
                  <p className="font-body text-body-sm text-on-surface-variant">
                    {problem}
                  </p>
                )}
                {wrapper && on && (
                  <button
                    type="button"
                    className="tool-path font-mono text-mono-sm text-on-surface-variant hover:text-on-surface text-left cursor-pointer"
                    title={T.copyPath}
                    onClick={() => {
                      void copyText(wrapper).then(
                        () =>
                          dispatch({
                            kind: "toast",
                            text: T.wrapperPathCopied,
                          }),
                        (err) => dispatch({ kind: "toast", text: String(err) }),
                      );
                    }}
                  >
                    {wrapper}
                  </button>
                )}
                {warning && <Badge tone="now">{warning}</Badge>}
              </div>
              <Switch
                on={on}
                name={name}
                disabled={switchDisabled(state.proxy, on, isBusy)}
                onClick={() => dispatch({ kind: "toolSwitch", id })}
              />
            </div>
          );
        })}
      </Card>
    </Section>
  );
}
