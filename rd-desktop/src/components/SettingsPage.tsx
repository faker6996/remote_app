import { useEffect, useState } from "react";
import { api } from "../backend";
import { LANGUAGES, t, tMessage, type Language } from "../i18n";
import type { Theme } from "../theme";
import type { Updates } from "../updates";
import { Button, Callout, Page, Row, Rows, Segmented, Switch, TextInput } from "./ui";
import { VersionSection } from "./VersionSection";

interface Props {
  language: Language;
  onLanguage: (l: Language) => void;
  theme: Theme;
  onTheme: (t: Theme) => void;
  keepRunning: boolean;
  onKeepRunning: (k: boolean) => void;
  serverUrl: string;
  onServerUrl: (url: string) => void;
  serverError: string | null;
  updates: Updates;
  lookForUpdates: boolean;
  onLookForUpdates: (l: boolean) => void;
}

export function SettingsPage({
  language,
  onLanguage,
  theme,
  onTheme,
  keepRunning,
  onKeepRunning,
  serverUrl,
  onServerUrl,
  serverError,
  updates,
  lookForUpdates,
  onLookForUpdates,
}: Props) {
  const [autostart, setAutostart] = useState(false);
  const [autostartError, setAutostartError] = useState<string | null>(null);
  const [draft, setDraft] = useState(serverUrl);

  useEffect(() => {
    api.getAutostart().then(setAutostart).catch(console.error);
  }, []);

  useEffect(() => setDraft(serverUrl), [serverUrl]);

  const changeAutostart = async (enabled: boolean) => {
    setAutostartError(null);
    try {
      await api.setAutostart(enabled);
      setAutostart(enabled);
      // It starts without a window
      if (enabled) onKeepRunning(true);
    } catch (error) {
      setAutostartError(String(error));
    }
  };

  const trimmed = draft.trim();
  const isValid = /^wss?:\/\/[^\s/]+/.test(trimmed);
  const isUnencrypted = trimmed.startsWith("ws://") && !/^ws:\/\/(localhost|127\.|\[::1\])/.test(trimmed);

  const versionSection = <VersionSection updates={updates} enabled={lookForUpdates} onEnabled={onLookForUpdates} />;

  return (
    <Page title={t("Settings")} description={t("Changes take effect at once.")}>
      {/* At the top if there is something to do */}
      {updates.available && versionSection}
      <Rows>
        <Row wide label={t("Language")}>
          <Segmented
            label={t("Language")}
            value={language}
            onChange={onLanguage}
            options={(Object.keys(LANGUAGES) as Language[]).map((value) => ({ value, text: LANGUAGES[value] }))}
          />
        </Row>
        <Row wide label={t("Appearance")}>
          <Segmented
            label={t("Appearance")}
            value={theme}
            onChange={onTheme}
            options={[
              { value: "system", text: t("Like the system") },
              { value: "light", text: t("Light") },
              { value: "dark", text: t("Dark") },
            ]}
          />
        </Row>
        <Row
          wide
          htmlFor="keep-running"
          label={t("Keep running when I close the window")}
          note={t("Open the app again to get the window back.")}
        >
          <Switch id="keep-running" checked={keepRunning} onChange={onKeepRunning} />
        </Row>
        <Row wide htmlFor="autostart" label={t("Start with the computer")}>
          <Switch id="autostart" checked={autostart} onChange={changeAutostart} />
        </Row>
      </Rows>
      {autostartError && <Callout tone="danger">{t("Cannot change this setting: {0}", autostartError)}</Callout>}

      <section className="space-y-3">
        <h2 className="font-[620] leading-tight">{t("Server")}</h2>
        <form
          className="space-y-3 rounded-card border border-border bg-card p-4"
          onSubmit={(e) => {
            e.preventDefault();
            if (isValid && trimmed !== serverUrl) onServerUrl(trimmed);
          }}
        >
          <label htmlFor="server-url" className="block text-sm text-muted-foreground">
            {t("Both devices need the same server. It introduces them to each other and never sees the screen.")}
          </label>
          <div className="flex gap-2">
            <TextInput
              id="server-url"
              value={draft}
              onChange={(e) => setDraft(e.target.value)}
              placeholder="wss://server.example.com"
              spellCheck={false}
            />
            <Button type="submit" disabled={!isValid || trimmed === serverUrl}>
              {t("Save")}
            </Button>
          </div>
          {isUnencrypted && (
            <p className="text-sm text-warning">
              {t("This connection to the server is not encrypted. Use wss:// outside your own network.")}
            </p>
          )}
        </form>
        {serverError && <Callout tone="danger">{t("{0}. Trying again...", tMessage(serverError))}</Callout>}
      </section>

      {!updates.available && versionSection}
    </Page>
  );
}
