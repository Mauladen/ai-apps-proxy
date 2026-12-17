import type { Report } from "../ipc/types";
import { copyText } from "../lib/clipboard";
import {
  TOOLS,
  switchDisabled,
  toolProblem,
  toolWarning,
} from "../state/controller";
import { T } from "../lib/texts";

import { GroupTitle } from "./GroupTitle";
import type { GroupProps } from "./GroupTitle";
import { StatusPill } from "./StatusPill";
import { Switch } from "./Switch";

export function ToolsGroup({
  state,
  report,
  busy,
  dispatch,
}: GroupProps & { report: Report | null }) {
  return (
    <section className="group">
      <GroupTitle>{T.terminal}</GroupTitle>
      <div className="card">
        {TOOLS.map(({ id, name, check, wrapper, info }) => {
          const isBusy = busy.has(id);
          const tool = info(state);
          const on = tool.configured;
          const warning = toolWarning(tool, check, report);
          const problem = toolProblem(tool);
          return (
            <div className="row tool-row" key={id}>
              <div className="tool-text">
                <span className="name">{name}</span>
                {problem && <span className="tool-problem">{problem}</span>}
                {wrapper && on && (
                  <button
                    type="button"
                    className="tool-path"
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
              </div>
              {warning && <StatusPill tone="now">{warning}</StatusPill>}
              <Switch
                on={on}
                name={name}
                disabled={switchDisabled(state.proxy, on, isBusy)}
                onClick={() => dispatch({ kind: "toolSwitch", id })}
              />
            </div>
          );
        })}
      </div>
    </section>
  );
}
