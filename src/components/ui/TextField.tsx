import type { InputHTMLAttributes } from "react";

type Props = InputHTMLAttributes<HTMLInputElement> & {
  label: string;
  className?: string;
};

export function TextField({ label, className = "", ...props }: Props) {
  return (
    <label className={`flex flex-col gap-gutter-xs ${className}`}>
      <span className="font-label text-label-sm text-on-surface-variant">
        {label}
      </span>
      <input
        {...props}
        className="w-full min-w-0 rounded bg-input border border-outline-variant px-gutter-sm py-gutter-xs font-mono text-mono-sm text-on-surface tabular-nums focus:border-primary focus:ring-1 focus:ring-primary"
      />
    </label>
  );
}
