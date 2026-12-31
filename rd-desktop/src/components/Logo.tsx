/** Two screens that share a corner; same drawing as src-tauri/icons/icon.svg */
export function Logo({ className }: { className: string }) {
  return (
    <svg viewBox="0 0 32 32" className={className} aria-hidden>
      <rect x="1" y="4" width="20" height="15" rx="3.5" className="fill-primary" />
      <rect x="10" y="12" width="21" height="16" rx="4" className="fill-theirs stroke-background" strokeWidth="2" />
    </svg>
  );
}
