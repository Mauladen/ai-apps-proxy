export function Wordmark() {
  return (
    <header className="wordmark">
      <span>apps</span>
      {/* Плитка 25 × 22 со стрелками: верхняя вправо, нижняя влево. */}
      <svg width="25" height="22" viewBox="0 0 25 22" aria-hidden="true">
        <rect width="25" height="22" rx="6" />
        <path className="line" d="M6 8.4h13M6 13.6h13" />
        <path d="M19.6 8.4l-3.2-3.2v6.4zM5.4 13.6l3.2-3.2v6.4z" />
      </svg>
      <span>proxy</span>
    </header>
  );
}
