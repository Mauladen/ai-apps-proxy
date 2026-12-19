import type { ReactNode } from "react";

import type { AppState } from "../../ipc/types";
import type { Dispatch } from "../../state/useController";

export type GroupProps = {
  state: AppState;
  busy: ReadonlySet<string>;
  dispatch: Dispatch;
};

export function Section({
  title,
  meta,
  children,
}: {
  title: string;
  meta?: string;
  children: ReactNode;
}) {
  return (
    <section className="flex flex-col gap-gutter-sm">
      <div className="flex items-center justify-between px-gutter-xs">
        <h2 className="font-label text-label-md uppercase text-on-surface-variant">
          {title}
        </h2>
        {meta !== undefined && (
          <span className="font-label text-label-sm text-on-surface-variant tabular-nums">
            {meta}
          </span>
        )}
      </div>
      {children}
    </section>
  );
}
