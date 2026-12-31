import { useEffect, useState } from "react";
import { IconAlertTriangle } from "@tabler/icons-react";
import { api } from "../backend";
import { t } from "../i18n";
import { Button } from "./ui";

/** macOS needs the user's consent for screen recording and remote input */
export function PermissionsNotice() {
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
    <div role="alert" className="flex items-center gap-3 rounded-control border border-border bg-card px-4 py-3">
      <IconAlertTriangle className="size-5 shrink-0 text-warning" stroke={1.75} />
      <p className="flex-1 min-w-0">
        {t(
          "To share this device, allow Remote Desktop in System Settings, Privacy & Security: {0}.",
          missing.join(t(" and ")),
        )}
      </p>
      {!granted.accessibility && (
        <Button variant="secondary" size="sm" onClick={() => api.openAccessibilitySettings()}>
          {t("Open settings")}
        </Button>
      )}
    </div>
  );
}
