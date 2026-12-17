import { T } from "../lib/texts";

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
      className="switch"
      disabled={disabled}
      onClick={onClick}
    />
  );
}
