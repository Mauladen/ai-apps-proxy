import type { ButtonHTMLAttributes } from "react";

/** Кнопка-пилюля: цвет (`variant`) и высота в px (`size`). */
export function PillButton({
  variant,
  size,
  ...rest
}: ButtonHTMLAttributes<HTMLButtonElement> & {
  variant: "ink" | "orange" | "ghost" | "ghostQuiet";
  size: 32 | 36 | 44;
}) {
  return (
    <button type="button" className={`btn ${variant} h${size}`} {...rest} />
  );
}
