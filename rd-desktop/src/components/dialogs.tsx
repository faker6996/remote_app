import { useState, type ReactNode } from "react";
import { IconFile } from "@tabler/icons-react";
import { api, type FileOffer, type SessionPermissions } from "../backend";
import { t } from "../i18n";
import { Button, Code, Dialog, Switch } from "./ui";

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

function VerificationCode({ code, waiting, children }: { code: string; waiting?: boolean; children: ReactNode }) {
  return (
    <div className="space-y-3">
      <div role={waiting ? "status" : undefined} className="rounded-control bg-theirs-soft px-4 py-4 text-center">
        <Code value={code} className="text-4xl text-theirs-text" />
      </div>
      <p className={waiting ? "flex items-start gap-2.5 text-muted-foreground" : "text-muted-foreground"}>
        {waiting && <span aria-hidden="true" className="mt-1.5 size-2 shrink-0 rounded-full bg-theirs animate-blink" />}
        <span>{children}</span>
      </p>
    </div>
  );
}

/** Host: someone wants to see this screen */
export function RequestDialog({ code }: { code: string }) {
  // The microphone is off unless the host turns it on for this session
  const [permissions, setPermissions] = useState({ input: true, clipboard: true, files: true, audio: false });
  return (
    <Dialog title={t("Another device wants to see your screen")}>
      <VerificationCode code={code}>
        {t(
          "The other person must see this same code. If theirs differs, someone is intercepting the connection: decline.",
        )}
      </VerificationCode>
      <fieldset className="space-y-2">
        <legend className="font-medium text-muted-foreground">{t("Also allow them to")}</legend>
        <div className="divide-y divide-border">
          {PERMISSIONS.map(([key, label]) => (
            <div key={key} className="py-2.5 first:pt-0 last:pb-0">
              <Switch
                checked={permissions[key]}
                onChange={(checked) => setPermissions((current) => ({ ...current, [key]: checked }))}
                label={t(label)}
              />
            </div>
          ))}
        </div>
      </fieldset>
      <div className="grid grid-cols-2 gap-3">
        <Button variant="secondary" data-autofocus onClick={() => api.respondToRequest(false, permissions)}>
          {t("Decline")}
        </Button>
        <Button variant="primary" onClick={() => api.respondToRequest(true, permissions)}>
          {t("Accept")}
        </Button>
      </div>
    </Dialog>
  );
}

/** Viewer: the host user is asked right now */
export function VerificationDialog({ peer, code }: { peer: string; code: string }) {
  return (
    <Dialog title={t("Waiting for {0} to accept", peer)}>
      <VerificationCode code={code} waiting>
        {t("Ask them to accept only if their screen shows this same code.")}
      </VerificationCode>
      <Button variant="secondary" className="w-full" onClick={() => api.stopSession()}>
        {t("Cancel")}
      </Button>
    </Dialog>
  );
}

export function FileOfferDialog({ offer, onAnswer }: { offer: FileOffer; onAnswer: (accepted: boolean) => void }) {
  return (
    <Dialog title={t("Receive this file?")}>
      <div className="flex items-start gap-3 rounded-control bg-sunken p-4">
        <IconFile className="mt-0.5 size-5 shrink-0 text-muted-foreground" stroke={1.75} aria-hidden="true" />
        <div className="min-w-0">
          <div className="font-medium wrap-anywhere">{offer.file_name}</div>
          <div className="text-muted-foreground tabular-nums">{formatBytes(offer.file_size)}</div>
        </div>
      </div>
      <p className="text-muted-foreground">{t("It will be saved in your Downloads folder.")}</p>
      <div className="grid grid-cols-2 gap-3">
        <Button variant="secondary" data-autofocus onClick={() => onAnswer(false)}>
          {t("Decline")}
        </Button>
        <Button variant="primary" onClick={() => onAnswer(true)}>
          {t("Save file")}
        </Button>
      </div>
    </Dialog>
  );
}
