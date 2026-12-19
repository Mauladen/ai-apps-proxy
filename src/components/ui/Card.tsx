import type { ReactNode } from "react";

export function Card({
  variant,
  divided = false,
  surface = "card",
  className = "",
  children,
}: {
  variant: "elevated" | "outlined";
  divided?: boolean;
  surface?: "card" | "dialog";
  className?: string;
  children: ReactNode;
}) {
  const base =
    `w-full rounded-md border border-outline-variant overflow-hidden ${
      surface === "dialog" ? "bg-dialog" : "bg-card"
    } ` +
    (variant === "elevated"
      ? "flex flex-col "
      : divided
        ? "divide-y divide-outline-variant "
        : "");
  return <div className={`${base}${className}`}>{children}</div>;
}
