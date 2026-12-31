import { IconCheck, IconEye, IconFileUpload, IconMinus, IconPhoneOff } from "@tabler/icons-react";
import { api, type LinkStatus, type SessionPermissions, type SessionStatus } from "../backend";
import { t } from "../i18n";
import { Button, Code } from "./ui";

const LABELS: [keyof SessionPermissions, Parameters<typeof t>[0]][] = [
  ["input", "Use your mouse and keyboard"],
  ["clipboard", "Share copied text"],
  ["files", "Send files"],
  ["audio", "Hear your microphone"],
];

/** Shown while someone else sees this screen */
export function HostSession({
  session,
  link,
  onSendFile,
}: {
  session: Extract<SessionStatus, { state: "active" | "reconnecting" }>;
  link: LinkStatus | null;
  onSendFile: () => void;
}) {
  const active = session.state === "active";
  return (
    <main className="flex h-full items-center justify-center overflow-y-auto p-6">
      <section className="w-lg max-w-full overflow-hidden rounded-screen bg-card">
        <header className={`p-6 ${active ? "bg-theirs text-theirs-foreground" : "bg-sunken text-muted-foreground"}`}>
          <div className="flex items-start gap-3">
            <IconEye className="mt-1 size-5 shrink-0" stroke={1.75} aria-hidden="true" />
            <div className="min-w-0 space-y-1">
              <h1 className="text-xl font-semibold text-balance">
                {active ? t("Someone else sees your screen") : t("The other device lost the connection")}
              </h1>
              <Code value={session.peer} className="block" />
            </div>
          </div>
        </header>
        <div className="space-y-5 p-6">
          {active ? (
            <>
              <ul className="divide-y divide-border">
                {LABELS.map(([key, label]) => {
                  const allowed = session.permissions[key];
                  return (
                    <li key={key} className="flex items-center gap-3 py-2.5 first:pt-0 last:pb-0">
                      {allowed ? (
                        <IconCheck className="size-5 shrink-0 text-success" stroke={1.75} aria-hidden="true" />
                      ) : (
                        <IconMinus className="size-5 shrink-0 text-muted-foreground" stroke={1.75} aria-hidden="true" />
                      )}
                      <span className="min-w-0 flex-1">{t(label)}</span>
                      <span className={`shrink-0 ${allowed ? "font-medium" : "text-muted-foreground"}`}>
                        {allowed ? t("Allowed") : t("Not allowed")}
                      </span>
                    </li>
                  );
                })}
              </ul>
              {link?.unstable && (
                <p role="status" className="font-medium text-warning">
                  {t("The connection is unstable")}
                </p>
              )}
            </>
          ) : (
            <p role="status" className="text-muted-foreground">
              {t("Waiting up to one minute for them to come back. They cannot see or control anything now.")}
            </p>
          )}
          <div className="flex gap-3">
            <Button variant="danger" className="flex-1" onClick={() => api.stopSession()}>
              <IconPhoneOff className="size-4" stroke={1.75} aria-hidden="true" />
              {t("End session")}
            </Button>
            {active && session.permissions.files && (
              <Button variant="secondary" onClick={onSendFile}>
                <IconFileUpload className="size-4" stroke={1.75} aria-hidden="true" />
                {t("Send a file")}
              </Button>
            )}
          </div>
        </div>
      </section>
    </main>
  );
}
