import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

// The types mirror their counterparts in src-tauri/src

export type Role = "host" | "viewer";
export type VideoCodec = "h264" | "jpeg";
export type StreamQuality = "speed" | "balanced" | "best";

export interface SessionPermissions {
  input: boolean;
  clipboard: boolean;
  files: boolean;
  audio: boolean;
}

export type SessionStatus =
  | { state: "idle"; message: string | null }
  | { state: "connecting"; peer: string }
  | { state: "verifying"; peer: string; code: string }
  | { state: "requested"; peer: string; code: string }
  | { state: "active"; peer: string; role: Role; permissions: SessionPermissions }
  | { state: "reconnecting"; peer: string; role: Role };

export interface HostStatus {
  sharing: boolean;
  peer_id: string | null;
  error: string | null;
}

export interface LinkStatus {
  rtt_ms: number;
  unstable: boolean;
}

export interface DisplayInfo {
  id: number;
  name: string;
  width: number;
  height: number;
  /** Position among the monitors */
  x: number;
  y: number;
}

export interface DisplayList {
  displays: DisplayInfo[];
  selected: number;
}

/** The remote mouse pointer. `rgba` is empty while it is hidden. */
export interface CursorShape {
  width: number;
  height: number;
  hot_x: number;
  hot_y: number;
  rgba: number[];
}

export interface FileOffer {
  transfer_id: string;
  file_name: string;
  file_size: number;
}

export interface FileProgress {
  transfer_id: string;
  file_name: string;
  percent: number;
  is_sender: boolean;
}

/** Names that the user gave to other devices, by ID */
export type PeerNames = Record<string, string>;

export const api = {
  startHost: (signalingUrl: string) => invoke("start_host", { signalingUrl }),
  stopHost: () => invoke("stop_host"),
  connect: (signalingUrl: string, remotePeerId: string, password: string) =>
    invoke("connect_peer", { signalingUrl, remotePeerId, password: password || null }),
  stopSession: () => invoke("stop_session"),
  respondToRequest: (accepted: boolean, permissions: SessionPermissions) =>
    invoke("respond_connection_request", { accepted, permissions }),
  setPassword: (password: string) =>
    invoke<{ enabled: boolean; storage_error: string | null }>("set_unattended_password", { password }),
  setCodec: (codec: VideoCodec) => invoke("set_video_codec", { codec }),
  setQuality: (quality: StreamQuality) => invoke("set_stream_quality", { quality }),
  selectDisplay: (displayId: number) => invoke("select_display", { displayId }),
  /** What was reported by `display_list` and `cursor_shape` before anyone listened */
  getRemoteScreen: () => invoke<{ displays: DisplayList | null; cursor: CursorShape | null }>("get_remote_screen"),
  setAudioMuted: (muted: boolean) => invoke("set_audio_muted", { muted }),
  /** Resolves to false if the user picked no file */
  sendFile: () => invoke<boolean>("send_file"),
  respondToFile: (transferId: string, accepted: boolean) => invoke("respond_file_transfer", { transferId, accepted }),
  checkPermissions: () => invoke<{ screen_recording: boolean; accessibility: boolean }>("check_permissions"),
  setBackground: (keepRunning: boolean, showLabel: string, quitLabel: string) =>
    invoke("set_background", { keepRunning, showLabel, quitLabel }),
  getAutostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (enabled: boolean) => invoke("set_autostart", { enabled }),
  /** Whether APT installs the updates of this app */
  isFromApt: () => invoke<boolean>("is_from_apt"),
  openDownloads: () => invoke("open_downloads"),
  openAccessibilitySettings: () => invoke("open_accessibility_settings"),
};

/**
 * Calls `handler`, always its latest version, for each backend event of this name. Events from
 * before that are lost; `onListening` is the moment to ask for what they said.
 */
export function useBackendEvent<T>(name: string, handler: (payload: T) => void, onListening?: () => void) {
  const latest = useRef({ handler, onListening });
  latest.current = { handler, onListening };
  useEffect(() => {
    let disposed = false;
    const unlisten = listen<T>(name, (event) => latest.current.handler(event.payload));
    unlisten.then(() => !disposed && latest.current.onListening?.());
    return () => {
      disposed = true;
      unlisten.then((stop) => stop());
    };
  }, [name]);
}

/** State that the backend owns. `null` until it is known. */
export function useBackendStatus() {
  const [session, setSession] = useState<SessionStatus | null>(null);
  const [host, setHost] = useState<HostStatus | null>(null);
  const [passwordEnabled, setPasswordEnabled] = useState(false);

  useEffect(() => {
    let disposed = false;
    const unlisteners: (() => void)[] = [];
    const init = async () => {
      // Subscribe first, so that no change is missed
      const subscriptions = await Promise.all([
        listen<SessionStatus>("session_status", (event) => setSession(event.payload)),
        listen<HostStatus>("host_status", (event) => setHost(event.payload)),
        listen<boolean>("password_enabled", (event) => setPasswordEnabled(event.payload)),
      ]);
      if (disposed) {
        subscriptions.forEach((unlisten) => unlisten());
        return;
      }
      unlisteners.push(...subscriptions);
      const status = await invoke<{ session: SessionStatus; host: HostStatus; password_enabled: boolean }>("get_status");
      setSession((current) => current ?? status.session);
      setHost((current) => current ?? status.host);
      setPasswordEnabled((current) => current || status.password_enabled);
    };
    init().catch((error) => console.error("Cannot reach the backend:", error));
    return () => {
      disposed = true;
      unlisteners.forEach((unlisten) => unlisten());
    };
  }, []);

  return { session, host, passwordEnabled, setPasswordEnabled };
}

/** Like useState, but remembered between runs */
export function useStored<T>(key: string, initial: T) {
  const [value, setValue] = useState<T>(() => {
    try {
      const stored = localStorage.getItem(key);
      return stored === null ? initial : (JSON.parse(stored) as T);
    } catch {
      return initial;
    }
  });
  useEffect(() => localStorage.setItem(key, JSON.stringify(value)), [key, value]);
  return [value, setValue] as const;
}
