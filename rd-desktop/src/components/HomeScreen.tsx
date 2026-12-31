import { useRef, useState } from "react";
import { IconCheck, IconCopy, IconX } from "@tabler/icons-react";
import { api, type HostStatus, type SessionStatus } from "../backend";
import { t, tMessage } from "../i18n";
import { PermissionsNotice } from "./PermissionsNotice";
import { Badge, Button, Callout, Code, Page, Panel, Row, Rows, TextInput } from "./ui";

interface Props {
  session: SessionStatus;
  host: HostStatus;
  sharing: boolean;
  recentPeers: string[];
  onForget: (peer: string) => void;
  onConnect: (peer: string, password: string) => void;
}

/** The ID of this device, and the way to another one */
export function HomeScreen({ session, host, sharing, recentPeers, onForget, onConnect }: Props) {
  const [peer, setPeer] = useState("");
  const [password, setPassword] = useState("");
  const passwordRef = useRef<HTMLInputElement>(null);
  const connecting = session.state === "connecting" || session.state === "verifying";

  if (connecting) {
    return (
      <Page
        title={t("Connecting")}
        description={t("The other person has to accept, unless you gave a password.")}
        badge={<Badge tone="live">{t("Waiting for the other device")}</Badge>}
      >
        <Panel>
          <Code value={session.peer} className="text-[3.5rem] leading-[1.12] font-[480] tracking-[-0.02em]" />
          <span className="text-sm text-muted-foreground">{t("ID of the other device")}</span>
        </Panel>
        <Button size="lg" className="w-full" autoFocus onClick={() => api.stopSession()}>
          {t("Cancel")}
        </Button>
      </Page>
    );
  }

  return (
    <Page
      title={t("Connect")}
      description={t("Enter the ID of the other device, or give yours to the other person.")}
      badge={
        !sharing ? (
          <Badge tone="neutral">{t("Not shared")}</Badge>
        ) : host.peer_id ? (
          <Badge tone="good">{t("Ready for connections")}</Badge>
        ) : (
          <Badge tone="waiting">{t("Connecting to the server...")}</Badge>
        )
      }
    >
      {host.error && <Callout tone="danger">{t("{0}. Trying again...", tMessage(host.error))}</Callout>}
      {session.state === "idle" && session.message && <Callout tone="neutral">{tMessage(session.message)}</Callout>}
      <PermissionsNotice />

      <ThisDevice id={host.peer_id} />

      <form
        className="space-y-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (peer.length === 6) onConnect(peer, password);
        }}
      >
        <Rows>
          <Row label={t("ID of the other device")} htmlFor="peer-id">
            <IdInput value={peer} onChange={setPeer} />
          </Row>
          <Row label={t("Password")} htmlFor="peer-password">
            <TextInput
              ref={passwordRef}
              id="peer-password"
              type="password"
              autoComplete="off"
              placeholder={t("Leave empty to ask for permission")}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </Row>
        </Rows>
        <Button type="submit" variant="primary" size="lg" className="w-full" disabled={peer.length !== 6}>
          {t("Connect")}
        </Button>
      </form>

      {recentPeers.length > 0 && (
        <section className="space-y-3">
          <h2 className="font-[620] leading-tight">{t("Recent devices")}</h2>
          <Rows>
            {recentPeers.map((id) => (
              <div key={id} className="flex h-12 items-center gap-1.5 pr-2 pl-4">
                <Code value={id} className="flex-1 font-[560]" />
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setPeer(id);
                    passwordRef.current?.focus();
                  }}
                >
                  {t("Use this ID")}
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t("Remove {0} from the list", id)}
                  title={t("Remove from the list")}
                  onClick={() => onForget(id)}
                >
                  <IconX className="size-4" stroke={1.75} aria-hidden="true" />
                </Button>
              </div>
            ))}
          </Rows>
        </section>
      )}
    </Page>
  );
}

function ThisDevice({ id }: { id: string | null }) {
  const [copied, setCopied] = useState(false);
  const copyId = async () => {
    if (!id) return;
    await navigator.clipboard.writeText(id);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  return (
    <Panel>
      <span className="text-sm text-muted-foreground">{t("ID of this device")}</span>
      <Code
        value={id ?? "––––––"}
        className={`text-[3.5rem] leading-[1.12] font-[480] tracking-[-0.02em] select-text ${id ? "" : "opacity-35"}`}
      />
      <Button size="sm" className="mt-1 min-w-24" onClick={copyId} disabled={!id}>
        {copied ? (
          <IconCheck className="size-4 text-success" stroke={2} aria-hidden="true" />
        ) : (
          <IconCopy className="size-4" stroke={1.75} aria-hidden="true" />
        )}
        {copied ? t("Copied") : t("Copy ID")}
      </Button>
    </Panel>
  );
}

/** One field that looks like six, so that a wrong or missing character is easy to spot */
function IdInput({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  // The real caret is invisible, so it always stays where the marker is
  const caretToEnd = () => ref.current?.setSelectionRange(value.length, value.length);
  return (
    <div className="group relative w-full">
      <input
        ref={ref}
        id="peer-id"
        value={value}
        onChange={(e) => onChange(e.target.value.toUpperCase().replace(/[^0-9A-F]/g, "").slice(0, 6))}
        onSelect={caretToEnd}
        autoComplete="off"
        spellCheck={false}
        autoFocus
        className="absolute inset-0 z-10 w-full cursor-text opacity-0"
      />
      <div aria-hidden className="flex gap-1.5 text-lg font-[560] tabular-nums">
        {Array.from({ length: 6 }, (_, i) => (
          <span
            key={i}
            className={`flex h-11 flex-1 items-center justify-center rounded-control border border-border-strong
              bg-control transition-[border-color,box-shadow] duration-140 nth-3:mr-2.5 ${
                i === Math.min(value.length, 5)
                  ? "group-focus-within:border-ring group-focus-within:ring-2 group-focus-within:ring-ring/30"
                  : ""
              }`}
          >
            {value[i]}
          </span>
        ))}
      </div>
    </div>
  );
}
