import { useCallback, useEffect, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";

const LATEST = "https://api.github.com/repos/faker6996/remote_app/releases/latest";
const INTERVAL = 6 * 60 * 60 * 1000;

/** Compares number by number, as "0.10.0" is newer than "0.9.0" */
function isNewer(version: string, than: string): boolean {
  const [a, b] = [version, than].map((v) => v.split(".").map(Number));
  for (let i = 0; i < 3; i++) {
    if (a[i] !== b[i]) return a[i] > b[i];
  }
  return false;
}

export interface Updates {
  /** Of this app; empty until it is known */
  version: string;
  /** The version to update to, if there is one */
  available: string | null;
  state: "unknown" | "checking" | "known" | "failed";
  check: () => void;
}

/** Asks GitHub for the latest version: at the start and every few hours, if `enabled` */
export function useUpdates(enabled: boolean): Updates {
  const [version, setVersion] = useState("");
  const [latest, setLatest] = useState<string | null>(null);
  const [state, setState] = useState<Updates["state"]>("unknown");

  useEffect(() => {
    getVersion().then(setVersion).catch(console.error);
  }, []);

  const check = useCallback(async () => {
    setState("checking");
    try {
      const response = await fetch(LATEST, { signal: AbortSignal.timeout(15_000) });
      if (!response.ok) throw new Error(`GitHub answered ${response.status}`);
      const found = /^v?(\d+\.\d+\.\d+)$/.exec((await response.json()).tag_name)?.[1];
      if (!found) throw new Error("Unexpected version");
      setLatest(found);
      setState("known");
    } catch (error) {
      console.warn("Cannot look for a new version:", error);
      setState("failed");
    }
  }, []);

  useEffect(() => {
    if (!enabled) return;
    check();
    const timer = setInterval(check, INTERVAL);
    return () => clearInterval(timer);
  }, [enabled, check]);

  return { version, available: version && latest && isNewer(latest, version) ? latest : null, state, check };
}
