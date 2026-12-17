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

import { PillButton } from "./PillButton";
import { StatusPill } from "./StatusPill";

type Props = { model: Model; dispatch: Dispatch };

export function ProxyCard(props: Props) {
  return (
    <div className="card proxy-card">
      {showForm(props.model) ? (
        <ProxyForm {...props} />
      ) : (
        <ProxyView {...props} />
      )}
    </div>
  );
}

function ProxyForm({ model, dispatch }: Props) {
  const cancellable = model.editing && model.state?.proxy != null;
  return (
    <>
      {/* Enter в поле отправляет форму, как `type="submit"`. */}
      <form
        className="row form-row"
        onSubmit={(event) => {
          event.preventDefault();
          dispatch({ kind: "submit", viaEnter: true });
        }}
      >
        <input
          className="proxy-input"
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
          <PillButton
            variant="ghost"
            size={44}
            disabled={model.busy.has(BUSY_SAVE)}
            onClick={() => dispatch({ kind: "cancelEdit" })}
          >
            {T.cancel}
          </PillButton>
        )}
        <PillButton
          variant="orange"
          size={44}
          disabled={model.busy.has(BUSY_SAVE)}
          onClick={() => dispatch({ kind: "submit", viaEnter: false })}
        >
          {T.save}
        </PillButton>
      </form>
      {model.parseError && <p className="error">{model.parseError}</p>}
    </>
  );
}

function ProxyView({ model, dispatch }: Props) {
  const { state } = model;
  // Свои настройки показываются раньше прежних.
  const endpoint = state?.proxy
    ? `${state.proxy.host}:${state.proxy.port}`
    : state?.legacy
      ? `${state.legacy.host}:${state.legacy.port}`
      : null;
  if (!state || endpoint === null) return null;

  const hasProxy = state.proxy !== null;
  const status = proxyStatus(model);
  const sub = proxySub(model.report, hasProxy);
  const canRecheck = hasProxy && !model.checking;
  return (
    <div className="row proxy-view">
      <div className="proxy-text">
        <div className="endpoint">{endpoint}</div>
        {sub && <div className="sub">{sub}</div>}
      </div>
      {status && (
        <StatusPill
          tone={status.tone}
          onClick={canRecheck ? () => dispatch({ kind: "check" }) : undefined}
          title={canRecheck ? T.recheck : undefined}
        >
          {status.text}
        </StatusPill>
      )}
      <PillButton
        variant={hasProxy ? "ghost" : "orange"}
        size={36}
        disabled={!hasProxy && model.busy.has(BUSY_ADOPT)}
        onClick={() =>
          dispatch(hasProxy ? { kind: "edit" } : { kind: "adoptClicked" })
        }
      >
        {hasProxy ? T.edit : T.use}
      </PillButton>
    </div>
  );
}
