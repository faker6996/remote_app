import { useEffect, useState } from "react";
import { api } from "../backend";
import { LANGUAGES, t, tMessage, type Language } from "../i18n";
import type { Theme } from "../theme";
import { Button, Choice, Dialog, Switch, TextInput } from "./ui";

interface Props {
  onClose: () => void;
  language: Language;
  onLanguage: (l: Language) => void;
  theme: Theme;
  onTheme: (t: Theme) => void;
  keepRunning: boolean;
  onKeepRunning: (k: boolean) => void;
  serverUrl: string;
  onServerUrl: (url: string) => void;
  serverError: string | null;
}

export function SettingsDialog({
  onClose,
  language,
  onLanguage,
  theme,
  onTheme,
  keepRunning,
  onKeepRunning,
  serverUrl,
  onServerUrl,
  serverError,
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

  return (
    <Dialog title={t("Settings")} onClose={onClose} className="w-lg">
      <div className="max-h-[calc(100vh-13rem)] overflow-y-auto -mx-1 px-1 pb-1 space-y-5">
        <div className="flex flex-wrap gap-4">
          <div className="flex-auto">
            <Choice label={t("Language")} value={language} onChange={onLanguage} options={LANGUAGES} />
          </div>
          <div className="flex-auto">
            <Choice
              label={t("Appearance")}
              value={theme}
              onChange={onTheme}
              options={{
                system: t("Like the system"),
                light: t("Light"),
                dark: t("Dark"),
              }}
            />
          </div>
        </div>

        <section className="border-t border-border pt-5 space-y-3">
          <h3 className="font-semibold">{t("Background")}</h3>
          <Switch
            checked={keepRunning}
            onChange={onKeepRunning}
            label={t("Keep running when I close the window")}
            hint={t("Open the app again to get the window back.")}
          />
          <Switch checked={autostart} onChange={changeAutostart} label={t("Start with the computer")} />
          {autostartError && (
            <p role="alert" className="text-destructive break-words">
              {t("Cannot change this setting: {0}", autostartError)}
            </p>
          )}
        </section>

        <section className="border-t border-border pt-5 space-y-3">
          <h3 className="font-semibold">{t("Server")}</h3>
          {serverError && (
            <p role="alert" className="text-destructive break-words">
              {t("{0}. Trying again...", tMessage(serverError))}
            </p>
          )}
          <form
            className="space-y-3"
            onSubmit={(e) => {
              e.preventDefault();
              if (isValid && trimmed !== serverUrl) onServerUrl(trimmed);
            }}
          >
            <label htmlFor="server-url" className="block text-muted-foreground">
              {t("Both devices need the same server. It introduces them to each other and never sees the screen.")}
            </label>
            <div className="flex gap-2">
              <TextInput
                id="server-url"
                value={draft}
                onChange={(e) => setDraft(e.target.value)}
                placeholder="wss://server.example.com"
                spellCheck={false}
                className="font-mono text-xs"
              />
              <Button type="submit" disabled={!isValid || trimmed === serverUrl}>
                {t("Save")}
              </Button>
            </div>
            {isUnencrypted && (
              <p className="text-warning">
                {t("This connection to the server is not encrypted. Use wss:// outside your own network.")}
              </p>
            )}
          </form>
        </section>
      </div>

      <div className="flex justify-end">
        <Button variant="primary" data-autofocus onClick={onClose}>
          {t("Close")}
        </Button>
      </div>
    </Dialog>
  );
}
