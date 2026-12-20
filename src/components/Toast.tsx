export function Toast({ text }: { text: string }) {
  return (
    <div
      className="toast absolute bottom-5 left-1/2 -translate-x-1/2 z-30 w-max max-w-[calc(100%-2.5rem)] px-gutter-lg py-2.5 rounded-md bg-inverse-surface text-inverse-on-surface font-body text-body-md shadow-lg pointer-events-none"
      role="status"
      aria-live="polite"
    >
      {text}
    </div>
  );
}
