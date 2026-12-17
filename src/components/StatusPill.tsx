import type { Tone } from "../state/controller";

type Props = {
  tone: Tone;
  children: string;
  onClick?: () => void;
  title?: string;
};

export function StatusPill({ tone, children, onClick, title }: Props) {
  if (!onClick) return <span className={`pill ${tone}`}>{children}</span>;
  return (
    <button
      type="button"
      className={`pill pill-action ${tone}`}
      title={title}
      onClick={onClick}
    >
      {children}
    </button>
  );
}
