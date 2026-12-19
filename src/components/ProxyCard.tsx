import {
  BUSY_ADOPT,
  BUSY_SAVE,
  proxyStatus,
  proxySub,
  showForm,
} from "../state/controller";
import type { Model } from "../state/controller";
import type { Dispatch } from "../state/useController";
import { T } from "../lib/texts";

import { Badge } from "./ui/Badge";
import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import { ServerIcon } from "./ui/Icons";

type Props = { model: Model; dispatch: Dispatch };

export function ProxyCard(props: Props) {
  return showForm(props.model) ? <ProxyForm {...props} /> : <ProxyView {...props} />;
}

function ProxyForm({ model, dispatch }: Props) {
  const cancellable = model.editing && model.state?.proxy != null;
  return (
    <Card variant="elevated" className="proxy-card p-gutter-md gap-gutter-sm shadow-sm">
      {/* Enter в поле отправляет форму, как `type="submit"`. */}
      <form
        className="flex items-center gap-gutter-sm"
        onSubmit={(event) => {
          event.preventDefault();
          dispatch({ kind: "submit", viaEnter: true });
        }}
      >
        <input
          className="proxy-input flex-1 min-w-0 h-11 rounded bg-input border border-outline-variant px-gutter-sm font-mono text-mono-sm text-on-surface focus:border-primary focus:ring-1 focus:ring-primary"
          value={model.input}
          onChange={(event) =>
            dispatch({ kind: "input", text: event.target.value })
          }
          placeholder={T.proxyPlaceholder}
          autoFocus={model.editing}
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          autoComplete="off"
        />
        {cancellable && (
          <Button
            variant="tertiary"
            disabled={model.busy.has(BUSY_SAVE)}
            onClick={() => dispatch({ kind: "cancelEdit" })}
          >
            {T.cancel}
          </Button>
        )}
        <Button
          variant="primary"
          disabled={model.busy.has(BUSY_SAVE)}
          onClick={() => dispatch({ kind: "submit", viaEnter: false })}
        >
          {T.save}
        </Button>
      </form>
      {model.parseError && (
        <p className="error font-body text-body-sm text-error">
          {model.parseError}
        </p>
      )}
      <button
        type="button"
        className="self-start font-label text-label-sm text-primary hover:underline cursor-pointer"
        onClick={() => dispatch({ kind: "openSettings" })}
      >
        {T.manualSetup}
      </button>
    </Card>
  );
}

function ProxyView({ model, dispatch }: Props) {
  const { state, report } = model;
  // Свои настройки показываются раньше прежних.
  const endpoint = state?.proxy
    ? `${state.proxy.host}:${state.proxy.port}`
    : state?.legacy
      ? `${state.legacy.host}:${state.legacy.port}`
      : null;
  if (!state || endpoint === null) return null;

  const hasProxy = state.proxy !== null;
  const status = proxyStatus(model);
  const sub = proxySub(report, hasProxy);
  const latency = hasProxy ? report?.latency_ms : null;
  const canRecheck = hasProxy && !model.checking;
  return (
    <Card variant="elevated" className="proxy-card p-gutter-md gap-gutter-sm shadow-sm">
      <header className="flex items-center justify-between gap-gutter-sm">
        <div className="min-w-0 flex items-center gap-gutter-xs">
          <ServerIcon className="h-4 w-4 text-primary shrink-0" />
          <h2 className="endpoint font-mono text-mono-sm text-on-surface truncate">
            {endpoint}
          </h2>
        </div>
        {status && (
          <Badge
            tone={status.tone}
            onClick={canRecheck ? () => dispatch({ kind: "check" }) : undefined}
            title={canRecheck ? T.recheck : undefined}
          >
            {status.text}
          </Badge>
        )}
      </header>

      <div className="flex items-center justify-between gap-gutter-sm">
        <div className="flex items-center gap-gutter-sm min-w-0">
          {sub && (
            <span className="font-body text-body-sm text-on-surface-variant">
              {sub}
            </span>
          )}
          {sub && latency != null && (
            <span className="text-outline-variant" aria-hidden="true">
              ·
            </span>
          )}
          {latency != null && (
            <span className="font-mono text-mono-sm text-on-surface-variant tabular-nums">
              {latency} ms
            </span>
          )}
        </div>
        <Button
          variant={hasProxy ? "secondary" : "primary"}
          disabled={!hasProxy && model.busy.has(BUSY_ADOPT)}
          onClick={() =>
            dispatch(hasProxy ? { kind: "edit" } : { kind: "adoptClicked" })
          }
        >
          {hasProxy ? T.edit : T.use}
        </Button>
      </div>
    </Card>
  );
}
