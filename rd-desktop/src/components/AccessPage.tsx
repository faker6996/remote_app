import { useState } from "react";
import { api } from "../backend";
import { t, tMessage } from "../i18n";
import { PermissionsNotice } from "./PermissionsNotice";
import { Button, Callout, Page, Row, Rows, Switch, TextInput } from "./ui";

/** Who may connect to this device */
export function AccessPage({
  sharing,
  onSharing,
  passwordEnabled,
  onPasswordEnabled,
}: {
  sharing: boolean;
  onSharing: (sharing: boolean) => void;
  passwordEnabled: boolean;
  onPasswordEnabled: (enabled: boolean) => void;
}) {
  const [password, setPassword] = useState("");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ text: string; isError: boolean } | null>(null);

  // An empty password turns password access off
  const save = async (newPassword: string) => {
    setMessage(null);
    setBusy(true);
    try {
      const result = await api.setPassword(newPassword);
      onPasswordEnabled(result.enabled);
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
    <Page title={t("Access")} description={t("Decide who may connect to this device.")}>
      <PermissionsNotice />
      <Rows>
        <Row
          wide
          htmlFor="sharing"
          label={t("Let others ask to connect to this device")}
          note={t("Nobody sees your screen before you accept.")}
        >
          <Switch id="sharing" checked={sharing} onChange={onSharing} />
        </Row>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            if (password.trim()) save(password);
          }}
        >
          <Row
            wide
            htmlFor="access-password"
            label={t("Access password")}
            note={
              passwordEnabled
                ? t("On: anyone who knows the password can control this device without asking you.")
                : t("Off: you confirm each connection yourself.")
            }
          >
            <TextInput
              id="access-password"
              type="password"
              autoComplete="new-password"
              placeholder={passwordEnabled ? t("New password") : t("At least 8 characters")}
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="w-44!"
            />
            <Button type="submit" disabled={busy || !password.trim()}>
              {t("Save")}
            </Button>
            {passwordEnabled && (
              <Button variant="danger" disabled={busy} onClick={() => save("")}>
                {t("Turn off")}
              </Button>
            )}
          </Row>
        </form>
      </Rows>
      {message && <Callout tone={message.isError ? "danger" : "neutral"}>{message.text}</Callout>}
    </Page>
  );
}
