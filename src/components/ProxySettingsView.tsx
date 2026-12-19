import { COUNTRY } from "../lib/country";
import { T } from "../lib/texts";
import { BUSY_PROFILE, emptyDraft, parseDraftPaste } from "../state/controller";
import type { Model } from "../state/controller";
import type { Dispatch } from "../state/useController";

import { Badge } from "./ui/Badge";
import { Button } from "./ui/Button";
import { Card } from "./ui/Card";
import {
  ArrowBackIcon,
  RadioCheckedIcon,
  RadioUncheckedIcon,
} from "./ui/Icons";
import { Section } from "./ui/Section";
import { TextField } from "./ui/TextField";

const PROTOCOLS = [
  { value: "socks5", label: "SOCKS5" },
  { value: "http", label: "HTTP / HTTPS" },
] as const;

export function ProxySettingsView({
  model,
  dispatch,
}: {
  model: Model;
  dispatch: Dispatch;
}) {
  const draft = model.draft ?? emptyDraft();
  const state = model.state;
  const profiles = state?.profiles ?? [];
  const busy = model.busy.has(BUSY_PROFILE);
  const test = model.draftTest;
  const testError =
    test.error ||
    (test.report && test.report.link !== "ok"
      ? test.report.link_note || T.noAnswer
      : "");

  return (
    <>
      <header className="flex items-center justify-between gap-gutter-sm">
        <div className="flex items-center gap-gutter-sm min-w-0">
          <Button
            variant="icon"
            aria-label={T.backToStatus}
            onClick={() => dispatch({ kind: "closeSettings" })}
          >
            <ArrowBackIcon />
          </Button>
          <h1 className="font-headline text-headline-md text-on-surface truncate">
            {T.proxySettingsTitle}
          </h1>
        </div>
        <Button variant="accent" onClick={() => dispatch({ kind: "addProfile" })}>
          {T.addProfile}
        </Button>
      </header>

      <Section title={T.serverProfiles}>
        {profiles.length > 0 && (
          <Card variant="outlined" divided>
            {profiles.map((profile) => {
              const active = profile.id === state?.active_profile_id;
              const country = profile.country
                ? COUNTRY[profile.country] || profile.country
                : "";
              const protocol =
                profile.proxy.protocol === "socks5" ? "SOCKS5" : "HTTP";
              const sub = [country, protocol].filter(Boolean).join(" · ");
              return (
                <button
                  key={profile.id}
                  type="button"
                  className={`w-full text-left p-gutter-md flex items-center justify-between gap-gutter-sm transition-colors duration-state-change ease-state-change ${
                    active
                      ? "bg-row-active hover:bg-control-hover"
                      : "hover:bg-row-active"
                  }`}
                  onClick={() =>
                    dispatch({ kind: "profileClicked", id: profile.id })
                  }
                >
                  <div className="flex items-center gap-gutter-sm min-w-0">
                    {active ? (
                      <RadioCheckedIcon className="h-[18px] w-[18px] text-primary shrink-0" />
                    ) : (
                      <RadioUncheckedIcon className="h-[18px] w-[18px] text-outline shrink-0" />
                    )}
                    <div className="flex flex-col min-w-0">
                      <span className="font-mono text-mono-sm text-on-surface truncate">
                        {profile.proxy.host}:{profile.proxy.port}
                      </span>
                      <span className="font-body text-body-sm text-on-surface-variant">
                        {sub}
                      </span>
                    </div>
                  </div>
                  {profile.latency_ms != null && (
                    <span
                      className={`font-mono text-mono-sm tabular-nums shrink-0 ${
                        active ? "text-success" : "text-on-surface-variant"
                      }`}
                    >
                      {profile.latency_ms} ms
                    </span>
                  )}
                </button>
              );
            })}
          </Card>
        )}
      </Section>

      <Section title={T.connectionParams}>
        <Card
          variant="elevated"
          className="p-gutter-md gap-gutter-md shadow-sm"
        >
          <div className="flex flex-col gap-gutter-xs">
            <span className="font-label text-label-sm text-on-surface-variant">
              {T.protocol}
            </span>
            <div className="grid grid-cols-2 gap-gutter-xs p-1 rounded bg-segment border border-outline-variant">
              {PROTOCOLS.map((option) => (
                <button
                  key={option.value}
                  type="button"
                  className={`py-gutter-xs rounded-sm font-label text-label-sm text-center transition-colors duration-state-change ease-state-change ${
                    draft.protocol === option.value
                      ? "bg-segment-active text-on-surface shadow-sm"
                      : "text-on-surface-variant hover:text-on-surface"
                  }`}
                  onClick={() =>
                    dispatch({
                      kind: "draftChange",
                      patch: { protocol: option.value },
                    })
                  }
                >
                  {option.label}
                </button>
              ))}
            </div>
          </div>

          <div className="grid grid-cols-3 gap-gutter-sm">
            <TextField
              label={T.host}
              className="col-span-2"
              value={draft.host}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              autoComplete="off"
              onChange={(event) => {
                const text = event.target.value;
                const parsed = parseDraftPaste(text);
                dispatch({
                  kind: "draftChange",
                  patch: parsed ?? { host: text },
                });
              }}
            />
            <TextField
              label={T.port}
              className="col-span-1"
              inputMode="numeric"
              value={draft.port === 0 ? "" : String(draft.port)}
              onChange={(event) => {
                const digits = event.target.value.replace(/\D/g, "").slice(0, 5);
                dispatch({
                  kind: "draftChange",
                  patch: { port: digits ? Number(digits) : 0 },
                });
              }}
            />
          </div>

          <div className="grid grid-cols-2 gap-gutter-sm">
            <TextField
              label={T.username}
              value={draft.user ?? ""}
              spellCheck={false}
              autoCapitalize="off"
              autoCorrect="off"
              autoComplete="off"
              onChange={(event) => {
                const text = event.target.value;
                dispatch({
                  kind: "draftChange",
                  patch: { user: text === "" ? null : text },
                });
              }}
            />
            <TextField
              label={T.password}
              type="password"
              value={draft.pass ?? ""}
              placeholder={draft.keep_password ? "••••••••" : undefined}
              autoComplete="off"
              onChange={(event) => {
                const text = event.target.value;
                dispatch({
                  kind: "draftChange",
                  patch: {
                    pass: text === "" ? null : text,
                    keep_password: false,
                  },
                });
              }}
            />
          </div>

          <div className="pt-gutter-xs border-t border-outline-variant flex items-center justify-between gap-gutter-sm">
            <div className="min-w-0">
              {test.report?.link === "ok" ? (
                <Badge tone="ok">
                  {T.available(test.report.latency_ms)}
                </Badge>
              ) : testError ? (
                <span className="error font-body text-body-sm text-error">
                  {testError}
                </span>
              ) : null}
            </div>
            <Button
              variant="secondary"
              disabled={test.checking || busy}
              onClick={() => dispatch({ kind: "testDraft" })}
            >
              {test.checking ? T.checking : T.testConnection}
            </Button>
          </div>
        </Card>
      </Section>

      <footer className="mt-auto pt-gutter-sm flex items-center justify-end gap-gutter-sm">
        <Button
          variant="secondary"
          size="md"
          onClick={() => dispatch({ kind: "closeSettings" })}
        >
          {T.cancel}
        </Button>
        <Button
          variant="primary"
          size="md"
          disabled={busy}
          onClick={() => dispatch({ kind: "saveDraft" })}
        >
          {T.saveAndApply}
        </Button>
      </footer>
    </>
  );
}
