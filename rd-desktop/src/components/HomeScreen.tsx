import { useRef, useState } from "react";
import { IconCheck, IconCopy, IconSettings } from "@tabler/icons-react";
import { api, type HostStatus, type SessionStatus } from "../backend";
import { t, tMessage } from "../i18n";
import { Logo } from "./Logo";
import { PermissionsNotice } from "./PermissionsNotice";
import { Button, Code, Switch, TextInput } from "./ui";

interface Props {
  session: SessionStatus;
  host: HostStatus;
  passwordEnabled: boolean;
  onPasswordEnabled: (enabled: boolean) => void;
  sharing: boolean;
  onSharing: (sharing: boolean) => void;
  recentPeers: string[];
  onConnect: (peer: string, password: string) => void;
  onSettings: () => void;
}

/** Two screens side by side: this device is on, the other one waits for its ID */
export function HomeScreen(props: Props) {
  const { session, host, recentPeers, onSettings } = props;
  const [peer, setPeer] = useState("");
  const connecting = session.state === "connecting" || session.state === "verifying";
  return (
    <main className="h-full overflow-y-auto">
      <div className="mx-auto max-w-6xl space-y-6 px-8 pt-5 pb-8">
        <header className="flex items-center gap-3">
          <Logo className="size-8" />
          <h1 className="flex-1 text-base font-semibold">Remote Desktop</h1>
          <Button variant="ghost" className="-mr-4" onClick={onSettings}>
            <IconSettings className="size-4.5" stroke={1.75} />
            {t("Settings")}
          </Button>
        </header>

        {host.error && (
          <p role="alert" className="rounded-control border border-destructive/40 bg-card px-4 py-3 text-destructive">
            {t("{0}. Trying again...", tMessage(host.error))}
          </p>
        )}
        {session.state === "idle" && session.message && (
          <p role="status" className="rounded-control bg-theirs-soft px-4 py-3 text-theirs-text">
            {tMessage(session.message)}
          </p>
        )}
        <PermissionsNotice />

        <div className="grid grid-cols-2 gap-x-6 gap-y-7">
          <ThisScreen {...props} />
          {connecting ? (
            <Connecting peer={session.peer} />
          ) : (
            <OtherScreen peer={peer} onPeer={setPeer} onConnect={props.onConnect} />
          )}
          <div className="space-y-5">
            <Switch
              label={t("Let others ask to connect to this device")}
              checked={props.sharing}
              onChange={props.onSharing}
            />
            <PasswordForm enabled={props.passwordEnabled} onEnabled={props.onPasswordEnabled} />
          </div>
          <RecentDevices peers={recentPeers} disabled={connecting} onSelect={setPeer} />
        </div>
      </div>
    </main>
  );
}

const SCREEN = "flex min-h-76 flex-col rounded-screen p-7";

function ThisScreen({ host, sharing }: Props) {
  const [copied, setCopied] = useState(false);
  const copyId = async () => {
    if (!host.peer_id) return;
    await navigator.clipboard.writeText(host.peer_id);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  const state = !sharing
    ? t("Not shared")
    : host.peer_id
      ? t("Ready for connections")
      : t("Connecting to the server...");

  return (
    <section className={`${SCREEN} bg-mine text-mine-foreground`}>
      <div className="flex items-baseline justify-between gap-4">
        <h2 className="text-base font-semibold">{t("This device")}</h2>
        <p role="status" className="flex items-center gap-2 text-[0.8125rem]">
          <span
            className={`size-2 rounded-full ${
              host.peer_id ? "bg-[#7ff0c0]" : sharing ? "animate-blink bg-current" : "border border-current"
            }`}
          />
          {state}
        </p>
      </div>
      <div className="my-auto py-6">
        <Code
          value={host.peer_id ?? "------"}
          className={`text-[clamp(2.25rem,5.4vw,3.75rem)] leading-none select-text ${host.peer_id ? "" : "opacity-35"}`}
        />
      </div>
      <div className="flex items-end justify-between gap-6">
        <p className="text-pretty opacity-80">{t("Give this ID to the person who should see your screen.")}</p>
        <Button variant="ghost" className="border border-current/30" onClick={copyId} disabled={!host.peer_id}>
          {copied ? <IconCheck className="size-4" /> : <IconCopy className="size-4" stroke={1.75} />}
          {copied ? t("Copied") : t("Copy ID")}
        </Button>
      </div>
    </section>
  );
}

function OtherScreen({
  peer,
  onPeer,
  onConnect,
}: {
  peer: string;
  onPeer: (peer: string) => void;
  onConnect: (peer: string, password: string) => void;
}) {
  const [password, setPassword] = useState("");
  return (
    <section className={`${SCREEN} bg-card outline-2 -outline-offset-2 outline-mine/20`}>
      <h2 className="text-base font-semibold">{t("Connect to another device")}</h2>
      <form
        className="mt-auto space-y-4"
        onSubmit={(e) => {
          e.preventDefault();
          if (peer.length !== 6) return;
          onConnect(peer, password);
        }}
      >
        <IdInput value={peer} onChange={onPeer} />
        <div className="space-y-1.5">
          <label htmlFor="peer-password" className="block">
            <span className="font-medium">{t("Password")}</span>{" "}
            <span className="text-muted-foreground">{t("(leave empty to ask for permission)")}</span>
          </label>
          <div className="flex gap-2">
            <TextInput
              id="peer-password"
              type="password"
              autoComplete="off"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
            <Button type="submit" variant="primary" className="px-6" disabled={peer.length !== 6}>
              {t("Connect")}
            </Button>
          </div>
        </div>
      </form>
    </section>
  );
}

/** One field that looks like six, so that a wrong or missing character is easy to spot */
function IdInput({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  // The real caret is invisible, so it always stays where the marker is
  const caretToEnd = () => ref.current?.setSelectionRange(value.length, value.length);
  return (
    <div className="space-y-1.5">
      <label htmlFor="peer-id" className="block font-medium">
        {t("ID of the other device")}
      </label>
      <div className="group relative">
        <input
          ref={ref}
          id="peer-id"
          value={value}
          onChange={(e) => onChange(e.target.value.toUpperCase().replace(/[^0-9A-F]/g, "").slice(0, 6))}
          onSelect={caretToEnd}
          autoComplete="off"
          spellCheck={false}
          className="absolute inset-0 z-10 w-full cursor-text opacity-0"
        />
        <div aria-hidden className="flex gap-1.5 font-mono text-2xl font-semibold">
          {Array.from({ length: 6 }, (_, i) => (
            <span
              key={i}
              className={`flex h-14 flex-1 items-center justify-center rounded-control border border-border bg-sunken
                nth-3:mr-3 ${
                  i === Math.min(value.length, 5)
                    ? "group-focus-within:border-ring group-focus-within:ring-2 group-focus-within:ring-ring/35"
                    : ""
                }`}
            >
              {value[i]}
            </span>
          ))}
        </div>
      </div>
    </div>
  );
}

/** The other screen lights up */
function Connecting({ peer }: { peer: string }) {
  return (
    <section className={`${SCREEN} bg-theirs text-theirs-foreground`}>
      <p role="status" className="flex items-center gap-2 text-base font-semibold">
        <span className="size-2 animate-blink rounded-full bg-current" />
        {t("Connecting")}
      </p>
      <div className="my-auto py-6">
        <Code value={peer} className="text-[clamp(2.25rem,5.4vw,3.75rem)] leading-none" />
      </div>
      <Button
        variant="ghost"
        className="self-end border border-current/40 focus-visible:outline-current"
        autoFocus
        onClick={() => api.stopSession()}
      >
        {t("Cancel")}
      </Button>
    </section>
  );
}

function RecentDevices({
  peers,
  disabled,
  onSelect,
}: {
  peers: string[];
  disabled: boolean;
  onSelect: (peer: string) => void;
}) {
  return (
    <section className="space-y-3">
      <h3 className="font-medium">{t("Recent devices")}</h3>
      {peers.length === 0 ? (
        <p className="text-muted-foreground">{t("Devices that you connect to appear here.")}</p>
      ) : (
        <div className="flex flex-wrap gap-2">
          {peers.map((id) => (
            <Button
              key={id}
              disabled={disabled}
              onClick={() => {
                onSelect(id);
                document.getElementById("peer-password")?.focus();
              }}
            >
              <Code value={id} className="text-[0.8125rem]" />
            </Button>
          ))}
        </div>
      )}
    </section>
  );
}

/** Password for access without confirmation */
function PasswordForm({ enabled, onEnabled }: { enabled: boolean; onEnabled: (enabled: boolean) => void }) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; isError: boolean } | null>(null);

  // An empty password turns password access off
  const save = async (newPassword: string) => {
    setMessage(null);
    setBusy(true);
    try {
      const result = await api.setPassword(newPassword);
      onEnabled(result.enabled);
      setPassword("");
      if (!result.storage_error) {
        setMessage({ text: result.enabled ? t("Password saved") : t("Password access is off"), isError: false });
      } else if (result.enabled) {
        setMessage({
          text: t("Works until you close the app. The system keychain is unavailable: {0}", result.storage_error),
          isError: true,
        });
      } else {
        setMessage({
          text: t("Off for now, but the old password is still in the system keychain and returns next time: {0}", result.storage_error),
          isError: true,
        });
      }
    } catch (error) {
      setMessage({ text: tMessage(error), isError: true });
    } finally {
      setBusy(false);
    }
  };

  return (
    <form
      className="space-y-3 border-t border-border pt-5"
      onSubmit={(e) => {
        e.preventDefault();
        if (password.trim()) save(password);
      }}
    >
      <div>
        <label htmlFor="access-password" className="font-medium">
          {t("Access password")}
        </label>
        <p className="text-muted-foreground">
          {enabled
            ? t("On: anyone who knows the password can control this device without asking you.")
            : t("Off: you confirm each connection yourself.")}
        </p>
      </div>
      <div className="flex gap-2">
        <TextInput
          id="access-password"
          type="password"
          autoComplete="new-password"
          placeholder={enabled ? t("New password") : t("At least 8 characters")}
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          className="bg-card"
        />
        <Button type="submit" disabled={busy || !password.trim()}>
          {t("Save")}
        </Button>
        {enabled && (
          <Button disabled={busy} onClick={() => save("")} className="text-destructive!">
            {t("Turn off")}
          </Button>
        )}
      </div>
      {message && (
        <p role="status" className={message.isError ? "text-destructive" : "text-success"}>
          {message.text}
        </p>
      )}
    </form>
  );
}
