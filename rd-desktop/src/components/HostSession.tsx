import { IconEye, IconFileUpload, IconPhoneOff } from "@tabler/icons-react";
import { api, type LinkStatus, type SessionPermissions, type SessionStatus } from "../backend";
import { t } from "../i18n";
import { Button } from "./ui";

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
    <main className="h-full overflow-y-auto flex items-center justify-center p-6">
      <section className="w-lg max-w-full rounded-2xl border border-border bg-card p-6 space-y-5 shadow-sm">
        <h1 className="flex items-center gap-3 text-xl! font-semibold">
          <span className="size-10 rounded-xl bg-destructive/10 text-destructive flex items-center justify-center">
            <IconEye className="size-6" />
          </span>
          {active ? t("Someone else sees your screen") : t("The other device lost the connection")}
        </h1>
        {active ? (
          <>
            <ul className="space-y-1.5 text-sm">
              {LABELS.map(([key, label]) => (
                <li key={key} className="flex justify-between gap-4">
                  {t(label)}
                  <span className={session.permissions[key] ? "font-medium" : "text-muted-foreground"}>
                    {session.permissions[key] ? t("Allowed") : t("Not allowed")}
                  </span>
                </li>
              ))}
            </ul>
            {link?.unstable && (
              <p role="status" className="text-sm text-destructive">
                {t("The connection is unstable")}
              </p>
            )}
          </>
        ) : (
          <p role="status" className="text-sm text-muted-foreground">
            {t("Waiting up to one minute for them to come back. They cannot see or control anything now.")}
          </p>
        )}
        <div className="flex gap-3">
          <Button variant="destructive" className="flex-1" onClick={() => api.stopSession()}>
            <IconPhoneOff className="size-4" />
            {t("End session")}
          </Button>
          {active && session.permissions.files && (
            <Button onClick={onSendFile}>
              <IconFileUpload className="size-4" />
              {t("Send a file")}
            </Button>
          )}
        </div>
      </section>
    </main>
  );
}
