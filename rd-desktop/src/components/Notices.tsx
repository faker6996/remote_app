import { useCallback, useRef, useState } from "react";
import { IconAlertTriangle, IconArrowDown, IconArrowUp, IconCheck } from "@tabler/icons-react";
import type { FileProgress } from "../backend";
import { t } from "../i18n";

export interface Notice {
  id: number;
  title: string;
  text?: string;
  isError?: boolean;
}

/** Messages that disappear by themselves */
export function useNotices() {
  const [notices, setNotices] = useState<Notice[]>([]);
  const nextId = useRef(0);
  const notify = useCallback((notice: Omit<Notice, "id">, seconds = 6) => {
    const id = nextId.current++;
    // The same message again replaces the earlier one
    setNotices((current) => [...current.filter((n) => n.title !== notice.title).slice(-3), { ...notice, id }]);
    setTimeout(() => setNotices((current) => current.filter((n) => n.id !== id)), seconds * 1000);
  }, []);
  return { notices, notify };
}

export function Notices({ notices, transfers }: { notices: Notice[]; transfers: FileProgress[] }) {
  return (
    <div className="pointer-events-none fixed right-5 bottom-5 z-40 w-88 max-w-[calc(100vw-2.5rem)] space-y-2.5">
      {transfers.map(({ transfer_id, file_name, percent, is_sender }) => {
        const clamped = Math.max(0, Math.min(100, percent));
        return (
          <div
            key={transfer_id}
            className="space-y-2.5 rounded-card border border-border-strong bg-card p-3.5 shadow-float animate-enter"
          >
            <div className="flex items-center gap-2.5">
              {is_sender ? (
                <IconArrowUp className="size-5 shrink-0 text-primary" stroke={1.75} aria-hidden="true" />
              ) : (
                <IconArrowDown className="size-5 shrink-0 text-theirs-text" stroke={1.75} aria-hidden="true" />
              )}
              <span className="min-w-0 flex-1 truncate font-[560]">
                {is_sender ? t("Sending {0}", file_name) : t("Receiving {0}", file_name)}
              </span>
              <span className="shrink-0 text-muted-foreground tabular-nums">{clamped}%</span>
            </div>
            <div
              role="progressbar"
              aria-valuenow={clamped}
              aria-valuemin={0}
              aria-valuemax={100}
              aria-label={file_name}
              className="h-1.5 w-full overflow-hidden rounded-full bg-strong"
            >
              <div
                className={`h-full w-full origin-left rounded-full transition-transform duration-150 ease-out ${
                  is_sender ? "bg-primary" : "bg-theirs"
                }`}
                style={{ transform: `scaleX(${clamped / 100})` }}
              />
            </div>
          </div>
        );
      })}
      {notices.map(({ id, title, text, isError }) => (
        <div
          key={id}
          role={isError ? "alert" : "status"}
          className="flex items-start gap-3 rounded-card border border-border-strong bg-card p-3.5 shadow-float animate-enter"
        >
          {isError ? (
            <IconAlertTriangle className="mt-0.5 size-5 shrink-0 text-destructive" stroke={1.75} aria-hidden="true" />
          ) : (
            <IconCheck className="mt-0.5 size-5 shrink-0 text-success" stroke={1.75} aria-hidden="true" />
          )}
          <div className="min-w-0 flex-1 space-y-0.5">
            <div className="font-[560]">{title}</div>
            {text && <div className="break-words text-muted-foreground">{text}</div>}
          </div>
        </div>
      ))}
    </div>
  );
}
