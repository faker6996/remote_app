# Architecture

Two devices run the same app. The **host** shows its screen, the **viewer** controls it. They find each other through the signaling server and then talk directly, or through a TURN relay when their networks do not allow that. The server never sees the content of a session.

```
 viewer                                                         host
┌───────────────────────────┐                     ┌───────────────────────────┐
│ React UI (WebView)        │                     │ React UI (WebView)        │
│  WebCodecs, canvas, input │                     │  requests, permissions    │
│        ▲  Tauri IPC       │                     │        ▲  Tauri IPC       │
│ src-tauri                 │   WebRTC channels   │ src-tauri                 │
│  viewer, session, files   │◄───────────────────►│  host, session, video     │
│ rd-transport              │   (DTLS, encrypted) │ rd-transport, rd-codec    │
└───────────┬───────────────┘                     │ rd-platform               │
            │                                     └─────────────┬─────────────┘
            │   WebSocket: IDs, offers, answers, candidates     │
            └───────────────────► rd-signaling ◄────────────────┘
```

## Parts

| Part | Task |
|---|---|
| `crates/rd-core` | Protocol messages, shared types, the traits `ScreenCapture` and `InputInjector` |
| `crates/rd-codec` | H.264 (OpenH264) and JPEG encoding, detection of changed areas |
| `crates/rd-platform` | Screen capture, input, clipboard and microphone for each operating system |
| `crates/rd-transport` | WebRTC connection, its channels, client of the signaling server |
| `crates/rd-signaling` | The signaling server |
| `rd-desktop/src-tauri` | The app: sessions, login, files, video, tray |
| `rd-desktop/src` | The user interface, video decoding, input events |

The app is a Cargo workspace of its own with its own `Cargo.lock`, so that the server can be built without the libraries of a desktop app.

## The app

| File in `rd-desktop/src-tauri/src` | Task |
|---|---|
| `app.rs` | State of the app and its role as host or viewer; runs sessions and reconnects |
| `host.rs` | Waits for viewers, lets one in, runs the host side of a session |
| `viewer.rs` | The viewer side of a session |
| `session.rs` | What both sides do: heartbeat, clipboard, files |
| `auth.rs` | Password login, verification code, resuming, key storage |
| `video.rs` | Thread that captures, compresses and sends the screen |
| `sharpen.rs` | Decides which parts of the picture are sent sharp instead of as video |
| `media.rs` | Queue of video and audio between the network and the WebView |
| `input.rs` | Input in both directions, releases keys that stay pressed |
| `files.rs` | File transfers |
| `background.rs` | Tray, start with the system |
| `logging.rs` | Log files with a size limit |

A session is a set of tasks in a `JoinSet`. The first task that returns a reason ends the session, and all others stop with it. `session::run` returns why it ended:

- `Local` or `Ended`: over.
- `Lost`: the viewer connects again and proves with a secret of the session that it is the same one. The host keeps the session and its permissions for 60 seconds.
- `Replaced`: the viewer came back before the host noticed that the old connection was gone.

## Video

The video thread of the host repeats this up to 30 times a second:

1. Wait if the previous picture is still in the send queue. Pictures are never queued up, so a slow network lowers the frame rate and not the response time.
2. Capture into a buffer that is reused.
3. Find the changed areas. If nothing changed, send nothing; after a while look only 10 times a second. Input from the viewer brings the full rate back at once.
4. Compress. `sharpen.rs` chooses how:
   - Few changed areas, such as typing: as JPEG with full colour, right away sharp.
   - Many: as H.264, which stores colours at half the resolution. Once the picture has been calm for a few frames, all areas that are still soft follow as JPEG, spread over several frames.
   - With the quality "Faster", H.264 only. If the viewer cannot decode H.264, JPEG only.

The bitrate follows how fast the send queue empties. The queue holds what the network carries within its round trip and 100 ms, so that the picture stays current; the round trip counts with at most 400 ms, because a full queue makes it longer. Key frames are only sent when a stream starts or the viewer asks for one.

The viewer passes the data to the WebView in binary form. WebCodecs decodes it, a canvas shows it. JPEG areas are drawn over it, after the video that was sent before them. If the picture has to be made smaller, `smoothView.ts` shows a copy that is scaled without dropping pixels; at full size every pixel is shown as it is. If decoding fails or shows nothing, the viewer asks for JPEG. On Linux the app tells GStreamer to avoid the NVIDIA decoder, which refuses the stream inside WebKit.

The host sends the list of its monitors and the shape of the pointer once. `app.rs` keeps them, because they can arrive before the user interface listens.

The mouse pointer is sent separately where the system captures the screen without it (X11, Windows). The viewer uses the shape for its own pointer, so moving it has no delay.

## Platforms

| | Capture | Input | Pointer |
|---|---|---|---|
| Windows | GDI | `SendInput` | Sent separately |
| Linux, X11 | MIT-SHM, RandR | XTest | Sent separately |
| Linux, Wayland | Portal and PipeWire | Portal | In the picture |
| macOS | ScreenCaptureKit, CoreGraphics | `CGEvent` | In the picture |

## Security

- The channels are encrypted with DTLS. The certificates are made for each connection, and the signaling server could exchange them, so both sides check them:
  - **With a password:** OPAQUE, bound to the fingerprints of both certificates. The server and the host never learn the password. After 5 wrong attempts the host waits, longer each time.
  - **Without:** both sides show a 6-digit code computed from the fingerprints and two random numbers. The people compare it before the host accepts.
- The host decides about input, clipboard, files and microphone for each session. The backend enforces it.
- Everything from the other device is untrusted: messages have a size limit, file names are cleaned, files only go to the download folder and never replace another.
- The password verifier is in the keychain of the system. Logs contain no passwords, keys or clipboard content.
- The signaling server limits connections, messages and attempts to guess IDs for each address.
