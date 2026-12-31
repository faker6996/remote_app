import { useEffect, useState } from "react";
import { IconCheck, IconCopy } from "@tabler/icons-react";
import { api } from "../backend";
import { t } from "../i18n";
import type { Updates } from "../updates";
import { Button, Row, Rows, Switch } from "./ui";

const APT_COMMAND = "sudo apt update && sudo apt install remote-desktop";

/** The version of this app, and how to get a newer one */
export function VersionSection({
  updates,
  enabled,
  onEnabled,
}: {
  updates: Updates;
  enabled: boolean;
  onEnabled: (enabled: boolean) => void;
}) {
  const { version, available, state, check } = updates;
  const [fromApt, setFromApt] = useState(false);
  useEffect(() => {
    api.isFromApt().then(setFromApt).catch(console.error);
  }, []);

  const openDownloads = () => api.openDownloads().catch(console.error);
  const note = available
    ? t("Version {0} is available. Update the other device, too.", available)
    : { unknown: undefined, checking: t("Checking..."), known: t("This is the latest version."), failed: t("Cannot reach GitHub. Try again later.") }[state];
  return (
    <section className="space-y-3">
      <h2 className="font-[620] leading-tight">{t("Version")}</h2>
      <Rows>
        <Row wide label={version && `Remote Desktop ${version}`} note={<span role="status">{note}</span>}>
          {available ? (
            <Button variant={fromApt ? "secondary" : "primary"} onClick={openDownloads}>
              {fromApt ? t("What is new") : t("Download")}
            </Button>
          ) : (
            <Button disabled={state === "checking"} onClick={check}>
              {t("Check now")}
            </Button>
          )}
        </Row>
        {available && fromApt && <Command text={APT_COMMAND} />}
        <Row
          wide
          htmlFor="look-for-updates"
          label={t("Look for new versions")}
          note={t("Asks GitHub when the app starts and every few hours.")}
        >
          <Switch id="look-for-updates" checked={enabled} onChange={onEnabled} />
        </Row>
      </Rows>
    </section>
  );
}

function Command({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard.writeText(text);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };
  return (
    <div className="space-y-2 py-3 pr-3 pl-4">
      <p className="text-sm text-muted-foreground">
        {t("Run this in a terminal, then quit the app and open it again:")}
      </p>
      <div className="flex items-center gap-2.5">
        <code className="min-w-0 flex-1 rounded-control bg-strong px-3 py-2 font-mono text-[0.84rem] wrap-anywhere select-text">
          {text}
        </code>
        <Button variant="primary" className="min-w-24" onClick={copy}>
          {copied ? (
            <IconCheck className="size-4" stroke={2} aria-hidden="true" />
          ) : (
            <IconCopy className="size-4" stroke={1.75} aria-hidden="true" />
          )}
          {copied ? t("Copied") : t("Copy")}
        </Button>
      </div>
    </div>
  );
}
