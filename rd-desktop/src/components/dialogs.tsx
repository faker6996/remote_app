import { useState } from "react";
import { IconDownload, IconShieldLock } from "@tabler/icons-react";
import { api, type FileOffer, type SessionPermissions } from "../backend";
import { Button, Dialog } from "./ui";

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

const PERMISSIONS: [keyof SessionPermissions, string][] = [
  ["input", "Use the mouse and keyboard"],
  ["clipboard", "Share copied text in both directions"],
  ["files", "Send files (you confirm each one you receive)"],
  ["audio", "Hear this computer's microphone"],
];

/** Host: someone wants to see this screen */
export function RequestDialog({ code }: { code: string }) {
  // The microphone is off unless the host turns it on for this session
  const [permissions, setPermissions] = useState({ input: true, clipboard: true, files: true, audio: false });
  return (
    <Dialog title="Another device wants to see your screen" icon={<IconShieldLock className="size-6" />}>
      <div className="flex items-center gap-4 rounded-xl bg-muted p-4">
        <span className="text-2xl font-mono font-bold whitespace-nowrap">{code}</span>
        <p className="text-sm text-muted-foreground">
          The other person must see this same code. If theirs differs, someone is intercepting the connection: decline.
        </p>
      </div>
      <fieldset className="space-y-2">
        <legend className="text-sm font-medium mb-2">Also allow them to</legend>
        {PERMISSIONS.map(([key, label]) => (
          <label key={key} className="flex items-center gap-3 text-sm cursor-pointer select-none">
            <input
              type="checkbox"
              checked={permissions[key]}
              onChange={(e) => {
                const { checked } = e.target;
                setPermissions((current) => ({ ...current, [key]: checked }));
              }}
              className="size-4 accent-primary"
            />
            {label}
          </label>
        ))}
      </fieldset>
      <div className="flex gap-3">
        <Button variant="destructive" className="flex-1" autoFocus onClick={() => api.respondToRequest(false, permissions)}>
          Decline
        </Button>
        <Button variant="success" className="flex-1" onClick={() => api.respondToRequest(true, permissions)}>
          Accept
        </Button>
      </div>
    </Dialog>
  );
}

/** Viewer: the host user is asked right now */
export function VerificationDialog({ peer, code }: { peer: string; code: string }) {
  return (
    <Dialog title={`Waiting for ${peer} to accept`} icon={<IconShieldLock className="size-6" />}>
      <p role="status" className="rounded-xl bg-muted p-4 text-center text-4xl font-mono font-bold">
        {code}
      </p>
      <p className="text-sm text-muted-foreground">Ask them to accept only if their screen shows this same code.</p>
      <Button className="w-full" onClick={() => api.stopSession()}>
        Cancel
      </Button>
    </Dialog>
  );
}

export function FileOfferDialog({ offer, onAnswer }: { offer: FileOffer; onAnswer: (accepted: boolean) => void }) {
  return (
    <Dialog title="Receive this file?" icon={<IconDownload className="size-6" />}>
      <div className="rounded-xl bg-muted p-4 text-sm">
        <div className="font-medium break-all">{offer.file_name}</div>
        <div className="text-muted-foreground">{formatBytes(offer.file_size)}</div>
      </div>
      <p className="text-sm text-muted-foreground">It will be saved in your Downloads folder.</p>
      <div className="flex gap-3">
        <Button className="flex-1" autoFocus onClick={() => onAnswer(false)}>
          Decline
        </Button>
        <Button variant="primary" className="flex-1" onClick={() => onAnswer(true)}>
          Save file
        </Button>
      </div>
    </Dialog>
  );
}
