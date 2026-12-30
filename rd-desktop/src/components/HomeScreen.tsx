import { useEffect, useState } from "react";
import {
  IconAlertTriangle,
  IconCheck,
  IconCopy,
  IconDeviceDesktop,
  IconEye,
  IconLock,
  IconPlayerPlay,
  IconScreenShare,
  IconServer,
} from "@tabler/icons-react";
import { api, type HostStatus, type SessionStatus } from "../backend";
import { LANGUAGES, t, tMessage, type Language } from "../i18n";
import { Button, Card, TextInput } from "./ui";

interface Props {
  session: SessionStatus;
  host: HostStatus;
  passwordEnabled: boolean;
  onPasswordEnabled: (enabled: boolean) => void;
  serverUrl: string;
  onServerUrl: (url: string) => void;
  sharing: boolean;
  onSharing: (sharing: boolean) => void;
  keepRunning: boolean;
  onKeepRunning: (keepRunning: boolean) => void;
  recentPeers: string[];
  onConnect: (peer: string, password: string) => void;
  language: Language;
  onLanguage: (language: Language) => void;
}

export function HomeScreen(props: Props) {
  const { session, host } = props;
  return (
    <main className="h-full overflow-y-auto">
      <div className="max-w-5xl mx-auto p-6 space-y-6">
        <header className="flex items-center gap-3">
          <span className="size-10 rounded-xl bg-primary/15 text-primary flex items-center justify-center">
            <IconDeviceDesktop className="size-6" />
          </span>
          <h1 className="flex-1 text-xl! font-bold">Remote Desktop</h1>
          <select
            aria-label={t("Language")}
            value={props.language}
            onChange={(e) => props.onLanguage(e.target.value as Language)}
            className="h-9 rounded-lg border border-input bg-background px-2 text-sm"
          >
            {Object.entries(LANGUAGES).map(([code, name]) => (
              <option key={code} value={code}>
                {name}
              </option>
            ))}
          </select>
        </header>

        {session.state === "idle" && session.message && (
          <p role="status" className="rounded-xl border border-border bg-card px-4 py-3 text-sm">
            {tMessage(session.message)}
          </p>
        )}
        <SystemPermissionsNotice />

        <div className="grid gap-6 md:grid-cols-2 items-start">
          <ThisDevice {...props} />
          <OtherDevice {...props} />
        </div>
        <BackgroundSettings {...props} />
        <ServerSettings url={props.serverUrl} onUrl={props.onServerUrl} error={host.error} />
      </div>
    </main>
  );
}

function ThisDevice({ host, passwordEnabled, onPasswordEnabled, sharing, onSharing }: Props) {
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
    <Card title={t("This device")} icon={<IconScreenShare className="size-5" />}>
      <div className="space-y-2">
        <div className="flex items-center gap-3">
          <span className="text-4xl font-bold font-mono tracking-widest text-primary select-text">
            {host.peer_id ?? "------"}
          </span>
          <Button onClick={copyId} disabled={!host.peer_id} className="h-8! px-3! text-xs!">
            {copied ? <IconCheck className="size-4 text-success" /> : <IconCopy className="size-4" />}
            {copied ? t("Copied") : t("Copy ID")}
          </Button>
        </div>
        <p className="text-sm text-muted-foreground">{t("Give this ID to the person who should see your screen.")}</p>
        <p role="status" className="flex items-center gap-2 text-sm">
          <span className={`size-2 rounded-full ${host.peer_id ? "bg-success" : "bg-muted-foreground"}`} />
          {state}
        </p>
      </div>
      <label className="flex items-center gap-3 text-sm select-none cursor-pointer">
        <input
          type="checkbox"
          checked={sharing}
          onChange={(e) => onSharing(e.target.checked)}
          className="size-4 accent-primary"
        />
        {t("Let others ask to connect to this device")}
      </label>
      <PasswordForm enabled={passwordEnabled} onEnabled={onPasswordEnabled} />
    </Card>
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
      className="border-t border-border pt-5 space-y-3"
      onSubmit={(e) => {
        e.preventDefault();
        if (password.trim()) save(password);
      }}
    >
      <label htmlFor="access-password" className="flex items-center gap-2 text-sm font-medium">
        <IconLock className="size-4 text-primary" />
        {t("Access password")}
      </label>
      <p className="text-sm text-muted-foreground">
        {enabled
          ? t("On: anyone who knows the password can control this device without asking you.")
          : t("Off: you confirm each connection yourself.")}
      </p>
      <div className="flex gap-2">
        <TextInput
          id="access-password"
          type="password"
          autoComplete="new-password"
          placeholder={enabled ? t("New password") : t("At least 8 characters")}
          value={password}
          onChange={(e) => setPassword(e.target.value)}
        />
        <Button type="submit" disabled={busy || !password.trim()}>
          {t("Save")}
        </Button>
        {enabled && (
          <Button variant="destructive" disabled={busy} onClick={() => save("")} className="shrink-0">
            {t("Turn off")}
          </Button>
        )}
      </div>
      {message && (
        <p role="status" className={`text-sm ${message.isError ? "text-destructive" : "text-success"}`}>
          {message.text}
        </p>
      )}
    </form>
  );
}

function OtherDevice({ session, recentPeers, onConnect }: Props) {
  const [peer, setPeer] = useState("");
  const [password, setPassword] = useState("");
  const connecting = session.state === "connecting" || session.state === "verifying";

  return (
    <Card title={t("Connect to another device")} icon={<IconEye className="size-5" />}>
      <form
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault();
          onConnect(peer, password);
          setPassword("");
        }}
      >
        <div className="space-y-1.5">
          <label htmlFor="peer-id" className="text-sm font-medium">
            {t("ID of the other device")}
          </label>
          <TextInput
            id="peer-id"
            placeholder="8F2A1C"
            value={peer}
            onChange={(e) => setPeer(e.target.value.toUpperCase().replace(/[^0-9A-F]/g, ""))}
            maxLength={6}
            autoComplete="off"
            spellCheck={false}
            disabled={connecting}
            className="h-14! text-2xl! font-mono tracking-widest text-center"
          />
        </div>
        <div className="space-y-1.5">
          <label htmlFor="peer-password" className="text-sm font-medium">
            {t("Password")}{" "}
            <span className="font-normal text-muted-foreground">{t("(leave empty to ask for permission)")}</span>
          </label>
          <TextInput
            id="peer-password"
            type="password"
            autoComplete="off"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            disabled={connecting}
          />
        </div>
        {connecting ? (
          <Button variant="destructive" className="w-full" onClick={() => api.stopSession()}>
            {t("Connecting to {0}... Cancel", session.peer)}
          </Button>
        ) : (
          <Button type="submit" variant="primary" className="w-full" disabled={peer.length !== 6}>
            {t("Connect")}
          </Button>
        )}
      </form>
      {recentPeers.length > 0 && (
        <div className="border-t border-border pt-5 space-y-2">
          <h3 className="text-sm! font-medium">{t("Recent devices")}</h3>
          <div className="flex flex-wrap gap-2">
            {recentPeers.map((id) => (
              <Button key={id} onClick={() => setPeer(id)} disabled={connecting} className="h-8! px-3! font-mono">
                {id}
              </Button>
            ))}
          </div>
        </div>
      )}
    </Card>
  );
}

function BackgroundSettings({ keepRunning, onKeepRunning }: Props) {
  const [autostart, setAutostart] = useState(false);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    api.getAutostart().then(setAutostart).catch(console.error);
  }, []);
  const changeAutostart = async (enabled: boolean) => {
    setError(null);
    try {
      await api.setAutostart(enabled);
      setAutostart(enabled);
      // It starts without a window
      if (enabled) onKeepRunning(true);
    } catch (error) {
      setError(String(error));
    }
  };
  const box = "size-4 accent-primary";
  const row = "flex items-center gap-3 select-none cursor-pointer";
  return (
    <details className="rounded-2xl border border-border bg-card px-6 py-4 text-sm">
      <summary className="flex items-center gap-2 font-medium cursor-pointer">
        <IconPlayerPlay className="size-4 text-primary" />
        {t("Background")}
      </summary>
      <div className="pt-4 space-y-3">
        <label className={row}>
          <input
            type="checkbox"
            checked={keepRunning}
            onChange={(e) => onKeepRunning(e.target.checked)}
            className={box}
          />
          {t("Keep running when I close the window")}
        </label>
        <label className={row}>
          <input
            type="checkbox"
            checked={autostart}
            onChange={(e) => changeAutostart(e.target.checked)}
            className={box}
          />
          {t("Start with the computer")}
        </label>
        <p className="text-muted-foreground">{t("Open the app again to get the window back.")}</p>
        {error && <p className="text-destructive">{t("Cannot change this setting: {0}", error)}</p>}
      </div>
    </details>
  );
}

function ServerSettings({ url, onUrl, error }: { url: string; onUrl: (url: string) => void; error: string | null }) {
  const [draft, setDraft] = useState(url);
  const isValid = /^wss?:\/\/[^\s/]+/.test(draft.trim());
  return (
    <details className="rounded-2xl border border-border bg-card px-6 py-4 text-sm" open={error !== null || undefined}>
      <summary className="flex items-center gap-2 font-medium cursor-pointer">
        <IconServer className="size-4 text-primary" />
        {t("Server")}
        {error && <span className="font-normal text-destructive">{t("{0}. Trying again...", tMessage(error))}</span>}
      </summary>
      <form
        className="pt-4 space-y-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (isValid) onUrl(draft.trim());
        }}
      >
        <label htmlFor="server-url" className="text-muted-foreground">
          {t("Both devices need the same server. It introduces them to each other and never sees the screen.")}
        </label>
        <div className="flex gap-2">
          <TextInput
            id="server-url"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            placeholder="wss://server.example.com"
            spellCheck={false}
            className="font-mono"
          />
          <Button type="submit" disabled={!isValid || draft.trim() === url}>
            {t("Save")}
          </Button>
        </div>
        {draft.trim().startsWith("ws://") && !/^ws:\/\/(localhost|127\.|\[::1\])/.test(draft.trim()) && (
          <p className="text-muted-foreground">
            {t("This connection to the server is not encrypted. Use wss:// outside your own network.")}
          </p>
        )}
      </form>
    </details>
  );
}

/** macOS needs the user's consent for screen recording and remote input */
function SystemPermissionsNotice() {
  const [granted, setGranted] = useState({ screen_recording: true, accessibility: true });
  useEffect(() => {
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    const check = async () => {
      const permissions = await api.checkPermissions().catch(() => null);
      if (disposed || !permissions) return;
      setGranted(permissions);
      // Other systems always report that everything is allowed
      if (!permissions.accessibility || !permissions.screen_recording) timer = setTimeout(check, 3000);
    };
    check();
    return () => {
      disposed = true;
      clearTimeout(timer);
    };
  }, []);

  if (granted.accessibility && granted.screen_recording) return null;
  const missing = [
    !granted.screen_recording && t("Screen Recording (to show this screen)"),
    !granted.accessibility && t("Accessibility (to let others use the mouse and keyboard)"),
  ].filter(Boolean);
  return (
    <div role="alert" className="flex items-center gap-4 rounded-xl border border-warning bg-warning/10 px-4 py-3 text-sm">
      <IconAlertTriangle className="size-5 shrink-0" />
      <p className="flex-1">
        {t(
          "To share this device, allow Remote Desktop in System Settings, Privacy & Security: {0}.",
          missing.join(t(" and ")),
        )}
      </p>
      {!granted.accessibility && <Button onClick={() => api.openAccessibilitySettings()}>{t("Open settings")}</Button>}
    </div>
  );
}
