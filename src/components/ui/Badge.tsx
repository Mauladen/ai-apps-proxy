import type { Tone } from "../../state/controller";

type Props = {
  tone: Tone | "neutral";
  dot?: boolean;
  children: string;
  onClick?: () => void;
  title?: string;
};

const TONES: Record<Props["tone"], string> = {
  ok: "bg-success-container text-on-success-container",
  now: "bg-warning-container text-on-warning-container",
  busy: "bg-control text-on-surface-variant",
  neutral: "bg-control text-on-surface-variant",
};

const DOTS: Record<Props["tone"], string> = {
  ok: "bg-success",
  now: "bg-warning",
  busy: "bg-on-surface-variant",
  neutral: "bg-on-surface-variant",
};

export function Badge({
  tone,
  dot = true,
  children,
  onClick,
  title,
}: Props) {
  const className = `pill ${tone} inline-flex items-center gap-1.5 px-gutter-sm py-0.5 rounded-full font-label text-label-sm whitespace-nowrap shrink-0 ${TONES[tone]}`;
  const content = (
    <>
      {dot && (
        <span
          className={`w-1.5 h-1.5 rounded-full ${DOTS[tone]} ${tone === "busy" ? "animate-blink" : ""}`}
          aria-hidden="true"
        />
      )}
      <span>{children}</span>
    </>
  );
  if (!onClick) {
    return (
      <span className={className} role="status">
        {content}
      </span>
    );
  }
  return (
    <button
      type="button"
      className={`${className} cursor-pointer transition-colors duration-state-change ease-state-change hover:brightness-95`}
      title={title}
      onClick={onClick}
    >
      {content}
    </button>
  );
}
