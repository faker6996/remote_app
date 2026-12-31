import { useEffect, useRef, useState } from "react";
import {
  IconAdjustments,
  IconEye,
  IconFileUpload,
  IconKeyboard,
  IconMaximize,
  IconMinimize,
  IconPhoneOff,
  IconVolume,
  IconVolumeOff,
} from "@tabler/icons-react";
import {
  api,
  useBackendEvent,
  useStored,
  type CursorShape,
  type DisplayInfo,
  type LinkStatus,
  type SessionStatus,
  type StreamQuality,
  type VideoCodec,
} from "../backend";
import { t } from "../i18n";
import { MediaPlayer } from "../mediaPlayer";
import { RemoteCursor } from "../remoteCursor";
import { attachRemoteInput, sendShortcut, SHORTCUTS } from "../remoteInput";
import { Button, Choice, Code } from "./ui";

interface Props {
  session: Extract<SessionStatus, { state: "active" | "reconnecting" }>;
  link: LinkStatus | null;
  onSendFile: () => void;
  onNotice: (text: string) => void;
}

/** False once this computer failed to decode it, so that later sessions do not start with a black screen */
let h264Works = true;

/** The screen of the other device, with a toolbar */
export function RemoteScreen({ session, link, onSendFile, onNotice }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const playerRef = useRef<MediaPlayer | null>(null);
  const cursorRef = useRef<RemoteCursor | null>(null);

  const [codec, setCodec] = useState<VideoCodec>(h264Works ? "h264" : "jpeg");
  const [quality, setQuality] = useStored<StreamQuality>("quality", "balanced");
  const [actualSize, setActualSize] = useState(false);
  const [muted, setMuted] = useState(true);
  const [displays, setDisplays] = useState<{ displays: DisplayInfo[]; selected: number } | null>(null);
  const [stats, setStats] = useState({ fps: 0, mbps: 0, size: "" });
  const [fullscreen, setFullscreen] = useState(false);
  // For trying the app on one computer: there, hovering would move the one shared cursor back and forth
  const [hover, setHover] = useState(true);
  const hoverRef = useRef(hover);
  hoverRef.current = hover;

  const active = session.state === "active";
  const permissions = active ? session.permissions : null;
  const canControl = permissions?.input ?? false;

  useBackendEvent<{ displays: DisplayInfo[]; selected: number }>("display_list", setDisplays);
  useBackendEvent<CursorShape>("cursor_shape", (shape) => cursorRef.current?.setShape(shape));
  useBackendEvent<{ x: number; y: number }>("cursor_position", ({ x, y }) => cursorRef.current?.setPosition(x, y));

  const latest = useRef({ onNotice });
  latest.current = { onNotice };
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const player = new MediaPlayer(canvas, (reason) => {
      console.warn("Falling back to JPEG:", reason);
      h264Works = false;
      setCodec("jpeg");
      latest.current.onNotice(t("This computer could not decode H.264 video, so the session switched to JPEG."));
      api.setCodec("jpeg").catch(console.error);
    });
    playerRef.current = player;
    const cursor = new RemoteCursor(canvas);
    cursorRef.current = cursor;
    const controller = new AbortController();
    player.run(controller.signal);
    // The backend keeps the settings of earlier sessions
    api.setCodec(h264Works ? "h264" : "jpeg").catch(console.error);
    api.setAudioMuted(true).catch(console.error);
    const timer = setInterval(() => {
      setStats({ fps: player.frames, mbps: (player.bytes * 8) / 1e6, size: `${canvas.width}×${canvas.height}` });
      player.frames = 0;
      player.bytes = 0;
    }, 1000);
    const onFullscreenChange = () => setFullscreen(document.fullscreenElement !== null);
    document.addEventListener("fullscreenchange", onFullscreenChange);
    return () => {
      controller.abort();
      clearInterval(timer);
      document.removeEventListener("fullscreenchange", onFullscreenChange);
      if (document.fullscreenElement) document.exitFullscreen().catch(console.error);
      playerRef.current = null;
      cursorRef.current = null;
      cursor.dispose();
    };
  }, []);

  useEffect(() => {
    api.setQuality(quality).catch(console.error);
  }, [quality]);

  useEffect(() => {
    cursorRef.current?.setControlling(canControl);
    if (!canControl || !canvasRef.current) return;
    return attachRemoteInput(
      canvasRef.current,
      () => hoverRef.current,
      (x, y) => cursorRef.current?.movedHere(x, y),
    );
  }, [canControl]);

  const changeCodec = (codec: VideoCodec) => {
    setCodec(codec);
    playerRef.current?.retryH264();
    api.setCodec(codec).catch(console.error);
  };
  const changeMuted = (muted: boolean) => {
    setMuted(muted);
    if (muted) playerRef.current?.stopAudio();
    api.setAudioMuted(muted).catch(console.error);
  };
  const toggleFullscreen = () => {
    const change = document.fullscreenElement ? document.exitFullscreen() : containerRef.current?.requestFullscreen();
    change?.catch(console.error);
    focusScreen();
  };
  /** Keys should go to the remote device again after using the toolbar */
  const focusScreen = () => canvasRef.current?.focus();

  return (
    <div ref={containerRef} className="h-full flex flex-col bg-[#081214]">
      <div
        role="toolbar"
        aria-label={t("Session")}
        className="flex h-12 shrink-0 items-center gap-2 bg-mine px-3 text-mine-foreground"
      >
        <span
          className="inline-flex shrink-0 items-center rounded-control bg-theirs px-2.5 py-1 text-theirs-foreground"
        >
          <Code value={session.peer} />
        </span>
        <div
          title={t("Pictures per second, data rate, round trip time")}
          className="hidden min-[900px]:flex items-center gap-3 text-[0.8125rem] tabular-nums whitespace-nowrap
            opacity-75"
        >
          <span className="min-w-20">{stats.fps ? `${stats.fps} FPS` : t("Still picture")}</span>
          <span className="min-w-20">{stats.mbps.toFixed(1)} Mbit/s</span>
          {link && <span className="min-w-12">{link.rtt_ms} ms</span>}
        </div>
        {active && !canControl && (
          <span
            className="inline-flex shrink-0 items-center gap-1.5 rounded-control border border-current/25 px-2 py-0.5
              text-[0.8125rem] font-medium whitespace-nowrap"
          >
            <IconEye className="size-5" stroke={1.75} />
            {t("View only")}
          </span>
        )}
        <span className="flex-1" />

        {displays && displays.displays.length > 1 && (
          <select
            aria-label={t("Monitor")}
            value={displays.selected}
            onChange={(e) => {
              const selected = Number(e.target.value);
              setDisplays({ ...displays, selected });
              api.selectDisplay(selected).catch(console.error);
              focusScreen();
            }}
            className="h-9 max-w-48 min-w-0 truncate rounded-control border border-current/25 bg-transparent px-2.5
              text-sm"
          >
            {displays.displays.map((display) => (
              <option key={display.id} value={display.id} className="bg-card text-foreground">
                {display.name} ({display.width}×{display.height})
              </option>
            ))}
          </select>
        )}
        {canControl && (
          <Menu label={t("Send keys")} icon={<IconKeyboard className="size-4" stroke={1.75} />}>
            {(close) =>
              SHORTCUTS.map(({ label, keys }) => (
                <MenuItem
                  key={label}
                  onClick={() => {
                    sendShortcut(keys).catch(console.error);
                    close();
                    focusScreen();
                  }}
                >
                  <ShortcutLabel label={label} />
                </MenuItem>
              ))
            }
          </Menu>
        )}
        <Menu label={t("View")} icon={<IconAdjustments className="size-4" stroke={1.75} />}>
          {() => (
            <div className="space-y-4 p-2.5">
              <Choice
                label={t("Quality")}
                value={quality}
                onChange={setQuality}
                options={{ speed: t("Faster"), balanced: t("Balanced"), best: t("Sharper") }}
              />
              <Choice
                label={t("Size")}
                value={actualSize ? "actual" : "fit"}
                onChange={(size) => setActualSize(size === "actual")}
                options={{ fit: t("Fit to window"), actual: t("Actual size") }}
              />
              <Choice
                label={t("Video format")}
                value={codec}
                onChange={changeCodec}
                options={{ h264: "H.264", jpeg: "JPEG" }}
              />
              {import.meta.env.DEV && (
                <Choice
                  label="Mouse (developer option)"
                  value={hover ? "full" : "clicks"}
                  onChange={(mouse) => setHover(mouse === "full")}
                  options={{ full: "All moves", clicks: "Only clicks" }}
                />
              )}
              <p className="text-[0.8125rem] tabular-nums text-muted-foreground">
                {t("Remote screen: {0}", stats.size)}
              </p>
            </div>
          )}
        </Menu>
        {permissions?.audio && (
          <IconButton
            label={muted ? t("Turn sound on") : t("Turn sound off")}
            onClick={() => {
              changeMuted(!muted);
              focusScreen();
            }}
          >
            {muted ? (
              <IconVolumeOff className="size-4" stroke={1.75} />
            ) : (
              <IconVolume className="size-4" stroke={1.75} />
            )}
          </IconButton>
        )}
        {permissions?.files && (
          <IconButton
            label={t("Send a file")}
            onClick={() => {
              onSendFile();
              focusScreen();
            }}
          >
            <IconFileUpload className="size-4" stroke={1.75} />
          </IconButton>
        )}
        <IconButton label={fullscreen ? t("Leave full screen") : t("Full screen")} onClick={toggleFullscreen}>
          {fullscreen ? (
            <IconMinimize className="size-4" stroke={1.75} />
          ) : (
            <IconMaximize className="size-4" stroke={1.75} />
          )}
        </IconButton>
        <Button variant="danger" size="sm" onClick={() => api.stopSession()}>
          <IconPhoneOff className="size-4" stroke={1.75} />
          {t("Disconnect")}
        </Button>
      </div>

      <div className="flex-1 min-h-0 relative">
        <div className={`absolute inset-0 flex ${actualSize ? "overflow-auto" : "overflow-hidden"}`}>
          <canvas
            ref={canvasRef}
            tabIndex={0}
            aria-label={t("Screen of {0}", session.peer)}
            className={`m-auto focus:outline-none ${actualSize ? "max-w-none" : "max-w-full max-h-full"}`}
          />
        </div>
        {(!active || link?.unstable) && (
          <div
            className={`absolute inset-0 flex items-start justify-center pt-4 pointer-events-none ${
              active ? "" : "bg-black/50"
            }`}
          >
            <p
              role="status"
              className="inline-flex items-center gap-2.5 rounded-control bg-card px-4 py-2 text-sm font-medium
                text-foreground shadow-float animate-enter"
            >
              <span aria-hidden="true" className="size-2 shrink-0 rounded-full bg-theirs animate-blink" />
              {active ? t("The connection is unstable...") : t("Connection lost. Reconnecting...")}
            </p>
          </div>
        )}
      </div>
    </div>
  );
}

function IconButton({ label, onClick, children }: { label: string; onClick: () => void; children: React.ReactNode }) {
  return (
    <Button variant="ghost" size="icon" aria-label={label} title={label} onClick={onClick}>
      {children}
    </Button>
  );
}

function Menu({
  label,
  icon,
  children,
}: {
  label: string;
  icon: React.ReactNode;
  children: (close: () => void) => React.ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const controller = new AbortController();
    const { signal } = controller;
    window.addEventListener("mousedown", (e) => !ref.current?.contains(e.target as Node) && setOpen(false), { signal });
    window.addEventListener("keydown", (e) => e.key === "Escape" && setOpen(false), { signal });
    return () => controller.abort();
  }, [open]);
  return (
    <div ref={ref} className="relative">
      <Button
        variant="ghost"
        size="icon"
        aria-label={label}
        title={open ? undefined : label}
        aria-haspopup="true"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="min-[1000px]:w-auto min-[1000px]:px-3"
      >
        {icon}
        <span className="hidden min-[1000px]:inline">{label}</span>
      </Button>
      {open && (
        <div
          className="absolute right-0 top-full mt-2 z-20 min-w-64 origin-top-right rounded-control bg-card p-1.5
            text-foreground shadow-float animate-enter"
        >
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}

function MenuItem({ onClick, children }: { onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full items-center gap-1.5 rounded-inner px-3 py-2 text-left text-sm transition-colors
        duration-150 hover:bg-sunken focus-visible:bg-sunken focus-visible:outline-none"
    >
      {children}
    </button>
  );
}

function ShortcutLabel({ label }: { label: string }) {
  if (label === "Windows / Command key") return t(label);
  return (
    <span className="inline-flex items-center gap-1">
      {label.split(" + ").map((key, index) => (
        <span key={key} className="inline-flex items-center gap-1">
          {index > 0 && <span className="text-muted-foreground">+</span>}
          <kbd className="rounded-inner border border-border bg-sunken px-1.5 py-0.5 text-[0.8125rem] font-medium">
            {key}
          </kbd>
        </span>
      ))}
    </span>
  );
}
