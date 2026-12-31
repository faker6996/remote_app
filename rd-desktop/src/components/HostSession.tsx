import { useEffect, useState } from "react";
import { IconCheck, IconFileUpload, IconMinus } from "@tabler/icons-react";
import { api, type LinkStatus, type SessionPermissions, type SessionStatus } from "../backend";
import { t } from "../i18n";
import { Badge, Button, Callout, Page, Panel, Row, Rows } from "./ui";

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
    <Page
      title={active ? t("Someone else sees your screen") : t("The other device lost the connection")}
      description={
        active
          ? t("You can end the session at any time.")
          : t("Waiting up to one minute for them to come back. They cannot see or control anything now.")
      }
      badge={active ? <Badge tone="live">{t("In session")}</Badge> : <Badge tone="waiting">{t("Waiting")}</Badge>}
    >
      <Panel>
        <Elapsed />
        <span className="text-sm text-muted-foreground">{t("Time in this session")}</span>
      </Panel>
      {link?.unstable && active && <Callout tone="warning">{t("The connection is unstable")}</Callout>}
      {active && (
        <Rows label={t("What they may do")}>
          {LABELS.map(([key, label]) => {
            const allowed = session.permissions[key];
            return (
              <Row key={key} wide label={t(label)}>
                <span
                  className={`flex items-center gap-1.5 pr-1 text-sm ${
                    allowed ? "font-[540] text-success" : "text-muted-foreground"
                  }`}
                >
                  {allowed ? (
                    <IconCheck className="size-4" stroke={2} aria-hidden="true" />
                  ) : (
                    <IconMinus className="size-4" stroke={2} aria-hidden="true" />
                  )}
                  {allowed ? t("Allowed") : t("Not allowed")}
                </span>
              </Row>
            );
          })}
        </Rows>
      )}
      <div className="flex gap-3">
        <Button variant="danger" size="lg" className="flex-1" onClick={() => api.stopSession()}>
          <span aria-hidden="true" className="size-3 rounded-[3px] bg-current" />
          {t("End session")}
        </Button>
        {active && session.permissions.files && (
          <Button size="lg" onClick={onSendFile}>
            <IconFileUpload className="size-4.5" stroke={1.75} aria-hidden="true" />
            {t("Send a file")}
          </Button>
        )}
      </div>
    </Page>
  );
}

/** Time since the session started */
function Elapsed() {
  const [started] = useState(() => Date.now());
  const [now, setNow] = useState(started);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const seconds = Math.max(0, Math.floor((now - started) / 1000));
  const parts = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return (
    <span className="text-[3.5rem] leading-[1.12] font-[480] tracking-[-0.02em] tabular-nums">
      {parts.map((part) => String(part).padStart(2, "0")).join(":")}
    </span>
  );
}
