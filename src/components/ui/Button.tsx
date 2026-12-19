import type { ButtonHTMLAttributes } from "react";

type Props = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant: "primary" | "secondary" | "tertiary" | "accent" | "icon";
  size?: "sm" | "md";
};

const VARIANTS: Record<Props["variant"], string> = {
  primary:
    "bg-primary-btn text-primary-btn-fg hover:bg-primary-btn-hover hover:text-primary-btn-hover-fg",
  secondary:
    "bg-control text-on-surface border border-outline-variant hover:bg-control-hover",
  tertiary:
    "text-on-surface-variant hover:bg-control hover:text-on-surface",
  accent: "text-primary hover:bg-control",
  icon:
    "w-8 h-8 shrink-0 text-on-surface-variant hover:bg-control hover:text-on-surface",
};

export function Button({
  variant,
  size = "sm",
  className = "",
  type = "button",
  ...rest
}: Props) {
  const sizing =
    variant === "icon"
      ? ""
      : size === "md"
        ? "px-gutter-md py-gutter-sm"
        : "px-gutter-sm py-gutter-xs";
  const text = variant === "icon" ? "" : size === "md" ? "text-label-lg" : "text-label-sm";
  return (
    <button
      type={type}
      className={`inline-flex items-center justify-center gap-gutter-xs rounded font-label whitespace-nowrap shrink-0 cursor-pointer transition-colors duration-state-change ease-state-change disabled:opacity-40 disabled:cursor-default ${VARIANTS[variant]} ${sizing} ${text} ${className}`}
      {...rest}
    />
  );
}
