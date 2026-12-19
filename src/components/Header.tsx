import { T } from "../lib/texts";

import { Badge } from "./ui/Badge";
import { Button } from "./ui/Button";
import { BrandMarkIcon, TuneIcon } from "./ui/Icons";

export function Header({
  activeCount,
  onOpenSettings,
}: {
  activeCount: number;
  onOpenSettings: () => void;
}) {
  return (
    <header className="flex items-center justify-between gap-gutter-sm">
      <div className="flex items-center gap-gutter-sm min-w-0">
        <span
          className="inline-flex items-center justify-center w-8 h-8 rounded bg-brand text-brand-fg shadow-sm shrink-0"
          aria-hidden="true"
        >
          <BrandMarkIcon />
        </span>
        <h1 className="font-headline text-headline-md text-on-surface whitespace-nowrap">
          AI Apps Proxy
        </h1>
      </div>
      <div className="flex items-center gap-gutter-xs">
        <Badge tone="neutral" dot={false}>
          {T.activeCount(activeCount)}
        </Badge>
        <Button
          variant="icon"
          aria-label={T.proxySettings}
          onClick={onOpenSettings}
        >
          <TuneIcon />
        </Button>
      </div>
    </header>
  );
}
