import { useState } from "react";
import { IconFile } from "@tabler/icons-react";
import { api, type FileOffer, type SessionPermissions } from "../backend";
import { t } from "../i18n";
import { Button, Code, Dialog, Row, Rows, Switch } from "./ui";

const formatBytes = (bytes: number): string => {
  const units = ["B", "KB", "MB", "GB"];
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? value : value.toFixed(1)} ${units[unit]}`;
};

const PERMISSIONS: [keyof SessionPermissions, Parameters<typeof t>[0]][] = [
  ["input", "Use the mouse and keyboard"],
  ["clipboard", "Share copied text in both directions"],
  ["files", "Send files (you confirm each one you receive)"],
  ["audio", "Hear this computer's microphone"],
];

function VerificationCode({ code }: { code: string }) {
  return (
    <div className="grid justify-items-center rounded-card border border-theirs/30 bg-theirs-soft px-4 py-5">
      <Code value={code} className="text-[2.75rem] leading-[1.12] font-[520] tracking-[-0.02em] text-theirs-text" />
    </div>
  );
}

/** Host: someone wants to see this screen */
export function RequestDialog({ code }: { code: string }) {
  // The microphone is off unless the host turns it on for this session
  const [permissions, setPermissions] = useState({ input: true, clipboard: true, files: true, audio: false });
  return (
    <Dialog
      title={t("Another device wants to see your screen")}
      description={t(
        "The other person must see this same code. If theirs differs, someone is intercepting the connection: decline.",
      )}
      className="w-120"
    >
      <VerificationCode code={code} />
      <div className="space-y-2.5">
        <h3 className="text-sm font-[560] text-muted-foreground">{t("Also allow them to")}</h3>
        <Rows label={t("Also allow them to")}>
          {PERMISSIONS.map(([key, label]) => (
            <Row key={key} wide htmlFor={`allow-${key}`} label={t(label)}>
              <Switch
                id={`allow-${key}`}
                checked={permissions[key]}
                onChange={(checked) => setPermissions((current) => ({ ...current, [key]: checked }))}
              />
            </Row>
          ))}
        </Rows>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Button className="h-10!" data-autofocus onClick={() => api.respondToRequest(false, permissions)}>
          {t("Decline")}
        </Button>
        <Button variant="primary" className="h-10!" onClick={() => api.respondToRequest(true, permissions)}>
          {t("Accept")}
        </Button>
      </div>
    </Dialog>
  );
}

/** Viewer: the host user is asked right now */
export function VerificationDialog({ peer, code }: { peer: string; code: string }) {
  return (
    <Dialog
      title={t("Waiting for {0} to accept", peer)}
      description={t("Ask them to accept only if their screen shows this same code.")}
    >
      <VerificationCode code={code} />
      <p role="status" className="flex items-center justify-center gap-2 text-sm text-muted-foreground">
        <span aria-hidden="true" className="size-2 animate-blink rounded-full bg-theirs" />
        {t("Waiting for the other device")}
      </p>
      <Button className="h-10! w-full" onClick={() => api.stopSession()}>
        {t("Cancel")}
      </Button>
    </Dialog>
  );
}

export function FileOfferDialog({ offer, onAnswer }: { offer: FileOffer; onAnswer: (accepted: boolean) => void }) {
  return (
    <Dialog title={t("Receive this file?")} description={t("It will be saved in your Downloads folder.")}>
      <div className="flex items-start gap-3 rounded-card border border-border bg-soft p-4">
        <IconFile className="mt-0.5 size-5 shrink-0 text-muted-foreground" stroke={1.75} aria-hidden="true" />
        <div className="min-w-0">
          <div className="font-[560] wrap-anywhere">{offer.file_name}</div>
          <div className="text-muted-foreground tabular-nums">{formatBytes(offer.file_size)}</div>
        </div>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Button className="h-10!" data-autofocus onClick={() => onAnswer(false)}>
          {t("Decline")}
        </Button>
        <Button variant="primary" className="h-10!" onClick={() => onAnswer(true)}>
          {t("Save file")}
        </Button>
      </div>
    </Dialog>
  );
}
