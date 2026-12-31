import { useEffect, useRef, useState } from "react";
import {
  IconAdjustments,
  IconDeviceDesktop,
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
  type DisplayList,
  type LinkStatus,
  type SessionStatus,
  type StreamQuality,
  type VideoCodec,
} from "../backend";
import { t } from "../i18n";
import { MediaPlayer } from "../mediaPlayer";
import { RemoteCursor } from "../remoteCursor";
import { attachRemoteInput, sendShortcut, SHORTCUTS } from "../remoteInput";
import { SmoothView } from "../smoothView";
import { Button, Code, Segmented } from "./ui";

interface Props {
  session: Extract<SessionStatus, { state: "active" | "reconnecting" }>;
  /** What the user calls the other device */
  name?: string;
  link: LinkStatus | null;
  onSendFile: () => void;
  onNotice: (text: string) => void;
}

/** False once this computer failed to decode it, so that later sessions do not start with a black screen */
let h264Works = true;

/** The screen of the other device, with a toolbar */
export function RemoteScreen({ session, name, link, onSendFile, onNotice }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const containerRef = useRef<HTMLDivElement>(null);
  const playerRef = useRef<MediaPlayer | null>(null);
  const cursorRef = useRef<RemoteCursor | null>(null);

  const [codec, setCodec] = useState<VideoCodec>(h264Works ? "h264" : "jpeg");
  const [quality, setQuality] = useStored<StreamQuality>("quality", "balanced");
  const [actualSize, setActualSize] = useState(false);
  const [muted, setMuted] = useState(true);
  const [displays, setDisplays] = useState<DisplayList | null>(null);
  const [stats, setStats] = useState({ fps: 0, mbps: 0, size: "" });
  const [fullscreen, setFullscreen] = useState(false);
  // For trying the app on one computer: there, hovering would move the one shared cursor back and forth
  const [hover, setHover] = useState(true);
  const hoverRef = useRef(hover);
  hoverRef.current = hover;

  const active = session.state === "active";
  const permissions = active ? session.permissions : null;
  const canControl = permissions?.input ?? false;

  // The host reports both once at the start, which is often before this component listens
  useBackendEvent<DisplayList>("display_list", setDisplays, () => {
    api.getRemoteScreen().then((screen) => setDisplays((current) => current ?? screen.displays), console.error);
  });
  const hasShape = useRef(false);
  const setShape = (shape: CursorShape) => {
    hasShape.current = true;
    cursorRef.current?.setShape(shape);
  };
  useBackendEvent<CursorShape>("cursor_shape", setShape, () => {
    api.getRemoteScreen().then(({ cursor }) => cursor && !hasShape.current && setShape(cursor), console.error);
  });
  useBackendEvent<{ x: number; y: number }>("cursor_position", ({ x, y }) => cursorRef.current?.setPosition(x, y));

  const latest = useRef({ onNotice });
  latest.current = { onNotice };
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    // Before the pointer, which belongs on top of it
    const view = new SmoothView(canvas);
    const player = new MediaPlayer(
      canvas,
      () => view.update(),
      (reason) => {
        console.warn("Falling back to JPEG:", reason);
        h264Works = false;
        setCodec("jpeg");
        latest.current.onNotice(t("This computer could not decode H.264 video, so the session switched to JPEG."));
        api.setCodec("jpeg").catch(console.error);
      },
    );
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
      view.dispose();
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

  const monitors = [...(displays?.displays ?? [])].sort((a, b) => a.x - b.x || a.y - b.y);

  return (
    <div ref={containerRef} className="dark relative flex h-full flex-col bg-[#0b0c0e] text-foreground">
      <Bar floating={fullscreen}>
        <span className="flex shrink-0 items-center gap-2.25 pl-1.5">
          <span aria-hidden="true" className={`size-2.25 rounded-full bg-theirs ${active ? "" : "animate-blink"}`} />
          {name ? (
            <span title={session.peer} className="max-w-44 truncate font-[600]">
              {name}
            </span>
          ) : (
            <Code value={session.peer} className="font-[600]" />
          )}
        </span>
        <span
          title={t("Pictures per second, data rate, round trip time")}
          className="hidden items-center gap-3 pl-1 text-[0.8rem] whitespace-nowrap text-muted-foreground tabular-nums
            min-[960px]:flex"
        >
          <span className="min-w-16">{stats.fps ? `${stats.fps} FPS` : t("Still picture")}</span>
          <span className="min-w-18">{stats.mbps.toFixed(1)} Mbit/s</span>
          {link && <span className="min-w-10">{link.rtt_ms} ms</span>}
        </span>
        {active && !canControl && (
          <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-strong px-2.5 py-0.5 text-[0.8rem] font-[540]">
            <IconEye className="size-4" stroke={1.75} aria-hidden="true" />
            {t("View only")}
          </span>
        )}
        <span className="flex-1" />

        {displays && monitors.length > 1 && (
          <Segmented
            label={t("Monitor")}
            value={String(displays.selected)}
            onChange={(id) => {
              const selected = Number(id);
              setDisplays({ ...displays, selected });
              api.selectDisplay(selected).catch(console.error);
              focusScreen();
            }}
            options={monitors.map(({ id, name, width, height }, index) => ({
              value: String(id),
              title: t("Monitor {0}: {1}", index + 1, `${name} (${width}×${height})`),
              text: (
                <>
                  <IconDeviceDesktop className="size-4" stroke={1.75} aria-hidden="true" />
                  {index + 1}
                </>
              ),
            }))}
          />
        )}
        {canControl && (
          <Menu label={t("Send keys")} icon={<IconKeyboard className="size-4.5" stroke={1.75} aria-hidden="true" />}>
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
        <Menu label={t("View")} icon={<IconAdjustments className="size-4.5" stroke={1.75} aria-hidden="true" />}>
          {() => (
            <div className="space-y-3.5 p-2">
              <Setting
                label={t("Quality")}
                value={quality}
                onChange={setQuality}
                options={[
                  { value: "speed", text: t("Faster") },
                  { value: "balanced", text: t("Balanced") },
                  { value: "best", text: t("Sharper") },
                ]}
              />
              <Setting
                label={t("Size")}
                value={actualSize ? "actual" : "fit"}
                onChange={(size) => setActualSize(size === "actual")}
                options={[
                  { value: "fit", text: t("Fit to window") },
                  { value: "actual", text: t("Actual size") },
                ]}
              />
              <Setting
                label={t("Video format")}
                value={codec}
                onChange={changeCodec}
                options={[
                  { value: "h264", text: "H.264" },
                  { value: "jpeg", text: "JPEG" },
                ]}
              />
              {import.meta.env.DEV && (
                <Setting
                  label="Mouse (developer option)"
                  value={hover ? "full" : "clicks"}
                  onChange={(mouse) => setHover(mouse === "full")}
                  options={[
                    { value: "full", text: "All moves" },
                    { value: "clicks", text: "Only clicks" },
                  ]}
                />
              )}
              <p className="text-[0.8rem] text-muted-foreground tabular-nums">{t("Remote screen: {0}", stats.size)}</p>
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
            {muted ? <IconVolumeOff className="size-4.5" stroke={1.75} /> : <IconVolume className="size-4.5" stroke={1.75} />}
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
            <IconFileUpload className="size-4.5" stroke={1.75} />
          </IconButton>
        )}
        <IconButton label={fullscreen ? t("Leave full screen") : t("Full screen")} onClick={toggleFullscreen}>
          {fullscreen ? <IconMinimize className="size-4.5" stroke={1.75} /> : <IconMaximize className="size-4.5" stroke={1.75} />}
        </IconButton>
        <Button
          size="sm"
          className="ml-1 h-8! border-transparent! bg-[#d92d33]! px-3! text-white hover:bg-[#c4252b]!"
          onClick={() => api.stopSession()}
        >
          <IconPhoneOff className="size-4" stroke={1.75} aria-hidden="true" />
          {t("Disconnect")}
        </Button>
      </Bar>

      <div className="flex-1 min-h-0 relative">
        <div className={`absolute inset-0 flex ${actualSize ? "overflow-auto" : "overflow-hidden"}`}>
          <canvas
            ref={canvasRef}
            tabIndex={0}
            aria-label={t("Screen of {0}", name ?? session.peer)}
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
              className="inline-flex items-center gap-2.5 rounded-full border border-border-strong bg-card px-4 py-2
                text-sm font-[540] shadow-float animate-enter"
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

/**
 * The toolbar. In full screen the remote screen gets all the space, so that every pixel is shown as
 * it is, and the bar floats above it: it hides by itself and comes back at the top edge.
 */
function Bar({ floating, children }: { floating: boolean; children: React.ReactNode }) {
  const [shown, setShown] = useState(true);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const hideIn = (time: number) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setShown(false), time);
  };
  const show = () => {
    clearTimeout(timer.current);
    setShown(true);
  };
  useEffect(() => {
    show();
    // Long enough to notice where it goes
    if (floating) hideIn(2500);
    return () => clearTimeout(timer.current);
  }, [floating]);

  if (!floating) {
    return (
      <div role="toolbar" aria-label={t("Session")} className="flex h-12 shrink-0 items-center gap-1.5 border-b border-border bg-background px-2.5">
        {children}
      </div>
    );
  }
  return (
    <>
      <button
        type="button"
        aria-label={t("Show the toolbar")}
        onMouseEnter={show}
        onMouseLeave={() => hideIn(700)}
        onFocus={show}
        onClick={show}
        className="group absolute top-0 left-1/2 z-10 flex h-2.5 w-40 -translate-x-1/2 justify-center"
      >
        <span className="h-1.25 w-16 rounded-b-full border border-t-0 border-white/30 bg-[#191a1e]/80" />
      </button>
      <div
        role="toolbar"
        aria-label={t("Session")}
        inert={!shown}
        onMouseEnter={show}
        onMouseLeave={() => hideIn(700)}
        className={`absolute top-2.5 left-1/2 z-20 flex h-12 w-max max-w-[calc(100%-1.25rem)] -translate-x-1/2 items-center
          gap-1.5 rounded-full border border-border-strong bg-card pr-2 pl-3 shadow-float
          transition-[opacity,translate,visibility] duration-180 ease-out ${
            shown ? "" : "invisible -translate-y-3 opacity-0"
          }`}
      >
        {children}
      </div>
    </>
  );
}

/** A labelled choice in the view menu */
function Setting<T extends string>(props: React.ComponentProps<typeof Segmented<T>>) {
  return (
    <div className="space-y-1.5">
      <div aria-hidden="true" className="text-[0.82rem] font-[540] text-muted-foreground">
        {props.label}
      </div>
      <Segmented {...props} className="w-full" />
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
        className="aria-expanded:bg-strong aria-expanded:text-foreground min-[1080px]:w-auto min-[1080px]:px-2.5"
      >
        {icon}
        <span className="hidden min-[1080px]:inline">{label}</span>
      </Button>
      {open && (
        <div
          className="absolute top-full right-0 z-20 mt-2.5 min-w-68 origin-top-right rounded-card border
            border-border-strong bg-card p-1.5 shadow-float animate-enter"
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
        duration-140 hover:bg-strong focus-visible:bg-strong focus-visible:outline-none"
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
          <kbd className="rounded-[0.375rem] border border-border-strong px-1.75 py-0.5 text-[0.78rem] font-[560] text-secondary-foreground">
            {key}
          </kbd>
        </span>
      ))}
    </span>
  );
}
