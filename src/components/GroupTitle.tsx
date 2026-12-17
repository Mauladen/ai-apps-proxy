import type { AppState } from "../ipc/types";
import type { Dispatch } from "../state/useController";

export type GroupProps = {
  state: AppState;
  busy: ReadonlySet<string>;
  dispatch: Dispatch;
};

export function GroupTitle({ children }: { children: string }) {
  return <h2 className="group-title">{children}</h2>;
}
