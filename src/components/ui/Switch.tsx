import { T } from "../../lib/texts";

export function Switch({
  on,
  name,
  label,
  disabled,
  onClick,
}: {
  on: boolean;
  name: string;
  label?: string;
  disabled: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={on}
      aria-label={label ?? T.proxyFor(name)}
      className={`relative inline-flex h-6 w-11 shrink-0 cursor-pointer rounded-full p-0.5 transition-colors duration-state-change ease-state-change disabled:opacity-40 disabled:cursor-default ${
        on ? "bg-success" : "bg-surface-container-highest"
      }`}
      disabled={disabled}
      onClick={onClick}
    >
      <span
        className={`pointer-events-none inline-block h-5 w-5 rounded-full shadow-sm transition-transform duration-state-change ease-state-change ${
          on ? "translate-x-5 bg-switch-thumb-on" : "translate-x-0 bg-switch-thumb-off"
        }`}
      />
    </button>
  );
}
