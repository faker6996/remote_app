import { useCallback, useRef, useState } from "react";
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
    <div className="fixed bottom-5 right-5 z-40 w-80 space-y-2 pointer-events-none text-sm">
      {transfers.map(({ transfer_id, file_name, percent, is_sender }) => (
        <div key={transfer_id} className="rounded-xl border border-border bg-card p-4 space-y-2 shadow-lg">
          <div className="flex justify-between gap-3">
            <span className="truncate">
              {is_sender ? t("Sending {0}", file_name) : t("Receiving {0}", file_name)}
            </span>
            <span className="tabular-nums">{percent}%</span>
          </div>
          <progress value={percent} max={100} aria-label={file_name} className="w-full h-1.5 accent-primary" />
        </div>
      ))}
      {notices.map(({ id, title, text, isError }) => (
        <div
          key={id}
          role={isError ? "alert" : "status"}
          className={`rounded-xl border bg-card p-4 shadow-lg ${isError ? "border-destructive" : "border-border"}`}
        >
          <div className={`font-medium ${isError ? "text-destructive" : ""}`}>{title}</div>
          {text && <div className="text-muted-foreground break-words">{text}</div>}
        </div>
      ))}
    </div>
  );
}
