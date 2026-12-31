# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.5.0] - 2026-12-31

### Added

- The app says when there is a new version and how to get it. It asks GitHub when it starts and every few hours; this can be turned off under Settings.
- Recent devices can have a name. The name is also shown while connecting and during a session.

### Changed

- On networks that lose packets, such as weak Wi-Fi and mobile networks, the picture arrives earlier and the mouse and keyboard no longer stall.
- The mouse and keyboard stay quick while a file is sent over a slow network.

### Fixed

- On a bad network, the picture could fall behind further and further, up to many seconds.

This version also works together with 0.4.0. The improvements for weak networks need 0.5.0 on both computers.

## [0.4.0] - 2026-12-31

### Added

- Buttons for the monitors of the other computer, in the bar at the top of a session.
- In full screen, the bar hides by itself, so the picture can use every pixel of the screen.
- The host sees how long a session has been running.

### Changed

- Sharper picture: small changes, and everything that stands still, are sent in full colour and high quality. Video compression is only used while much of the screen moves. The quality "Faster" works as before.
- A picture that is made smaller to fit the window stays readable.
- New interface with a side bar for Connect, Access and Settings.

### Fixed

- The choice of monitors did not appear, because the list arrived before the window was ready for it. The shape of the remote pointer could be lost in the same way.
- On Linux computers with an NVIDIA card, the picture fell back to strongly compressed images.

This version also works together with 0.3.1. The sharper picture needs 0.4.0 on both computers.

## [0.3.1] - 2026-12-31

### Changed

- The app comes with a server, so two computers can connect right after the installation. Your own server can still be set under Settings.

## [0.3.0] - 2026-12-31

### Added

- Sessions reconnect by themselves after a network failure and keep their permissions.
- The remote mouse pointer is shown with its real shape and moves without delay.
- Several monitors: the viewer chooses which one to see.
- Keep running in the background with a tray icon, and start with the system.
- Vietnamese user interface.
- A dark look, which follows the system unless you choose one.
- Fit to window, original size and full screen; special key combinations; figures for frame rate, bandwidth and delay.
- Recent devices, and a notice on the host that shows who is connected and what they may do.
- Relay for networks that do not allow direct connections. The signaling server hands out short-lived credentials for it.
- Everything needed to run your own server, in `deploy/`.
- Log files with a size limit, without passwords, keys or clipboard content.
- Automatic checks on Linux, Windows and macOS.
- Installation and updates with APT and Homebrew, and an installer for Windows.

### Changed

- New interface: this device and the other one appear as two screens side by side, language, server and background options moved to Settings, and the app has its own icon.
- Both devices and the signaling server must run this version; it cannot connect to earlier ones.
- A still picture is no longer sent again and again, and large files no longer slow down the mouse and keyboard.
- Files are read and written piece by piece, so their size no longer matters for the memory.
- Memory is given back to the system after each session (Linux).
- Screen capture on Linux (X11) and Windows is faster and covers all monitors.
- The bitrate follows the speed of the network.
- All libraries were updated, among them WebRTC (0.21), Tauri (2.12), React (19) and Vite (8).

### Removed

- The unfinished QUIC server, agent and command-line client.

### Security

- Received files can no longer be written outside the download folder or replace existing files, and are only saved after the recipient confirms.
- The host chooses input, clipboard, file and microphone access for each session; the backend enforces it.
- The microphone is no longer streamed by default.
- Unattended access uses OPAQUE instead of sending a password hash, is tied to the encrypted connection, and locks after repeated wrong passwords. Existing passwords must be set again (at least 8 characters); they are now kept in the system keychain.
- Both devices show a matching verification code before a connection is accepted.
- The signaling server no longer lets another device take over an ID that is online, no longer tells who is online, and limits connections, messages and guesses.
- The desktop app has a content security policy.

### Fixed

- A host without a microphone no longer loses the session right after connecting.
- The host keeps its ID and waits for the next viewer after a session, a wrong password or a lost connection.
- Connecting to an ID that is not online fails immediately, and every connection step has a time limit.
- Ending a session now also stops its capture, clipboard and input tasks.
- The remote screen no longer stays black when this computer cannot decode H.264: the session switches to JPEG and says so.
- Keys reach Windows, Linux and macOS hosts as the same physical key, now including F1-F12, Delete, Insert, Home, End, Page Up/Down, the numpad and the right-hand modifiers.
- Keys and mouse buttons no longer stay pressed on the host when the viewer loses focus, disconnects or crashes.
- Scrolling goes in the right direction and by the right amount on every host.
- Middle clicks are sent as middle clicks, drags continue outside the picture, and the screen edges can be reached (macOS hosts keep a small margin because of hot corners).
- The remote picture is no longer cut off in smaller windows, and the FPS display counts frames instead of tiles.
- Text received on Linux stays in the clipboard.
- When someone asks to connect, the keyboard focus is on "Decline" and not on a permission.

## [0.2.0] - 2026-09-27

### Added

- **WebRTC DataChannel P2P Streaming**:
  - Direct low-latency P2P data transport with `webrtc-rs` and STUN candidate negotiation.
  - Axum-based WebSocket signaling server (`rd-signaling`) on port 3030 with room-based SDP offer/answer routing.
  - Automatic SCTP packet chunking (`ProtocolMessage::FrameChunk`) at 50KB to respect MTU and avoid buffer drops.
  - Streaming frame reassembly (`PendingChunkedFrame`) on viewer side with obsolete sequence dropping.

- **Cross-Platform Screen Capture & Input Injection**:
  - **macOS**: ScreenCaptureKit and CoreGraphics capture loop; `CGEvent` mouse movement, clicks, scrolling, and keyboard events.
  - **Windows**: Win32 GDI Desktop Capture with top-down BGRA DIB; Win32 `SendInput` API with normalized coordinates ($0..65535$).
  - **Linux**: X11 `x11rb` `ZPixmap` capture; XTest extension (`xtest_fake_input`) for pointer, buttons, and keys.

- **AnyDesk-Grade UX & Security**:
  - 9-digit Peer ID generation with one-click copy.
  - Unattended Access with SHA-256 hashed password verification.
  - Incoming Connection Prompt with explicit Accept / Decline and granular input permission toggle (`allow_input`).
  - Floating Session Toolbar with live FPS monitoring, dynamic stream quality selector (Speed, Balanced, Best), and fullscreen toggle.
  - Full keyboard event forwarding with W3C code to OS virtual keycode mapping.

- **Advanced Features**:
  - **Bidirectional File Transfer**: Streaming file transfer with 32KB chunks, progress bar, and auto-saving to the system `Downloads` directory.
  - **Bidirectional Clipboard Sharing**: Background clipboard monitor using `arboard` (400ms polling) with anti-reflection loop protection and visual sync badges.
  - **Low-Latency Audio Streaming**: System audio capture via `cpal` (48kHz 16-bit PCM Stereo) on dedicated OS thread; browser playback via Web Audio API (`AudioContext`) with real-time Mute/Unmute toggle.

## [0.1.0] - 2025-12-30

### Added

- **Core Architecture**

  - Clean Architecture / Hexagonal pattern implementation
  - 9 Rust crates workspace structure
  - Domain models: Session, Peer, ScreenFrame, InputEvent
  - Ports/traits for dependency inversion
  - Comprehensive error handling with ApplicationError

- **Transport Layer**

  - QUIC client and server implementation using quinn 0.11
  - TLS 1.3 encryption with rustls and aws-lc-rs
  - ALPN protocol "rdp/1" support
  - Self-signed certificate generation for development
  - QuicTransport wrapper for QUIC connections

- **Protocol**

  - 13 protocol message types (bincode serialization)
  - Hello/HelloAck for device registration
  - SessionRequest/SessionResponse for session management
  - ScreenFrame for frame data
  - InputEvent for mouse/keyboard events
  - Ping/Pong for keep-alive

- **Codec**

  - JPEG encoder implementation (quality 1-100)
  - JPEG decoder implementation
  - ScreenFrame encoding/decoding

- **Server Binary** (`rd-server`)

  - QUIC server on 0.0.0.0:4433
  - Connection handler with state management
  - CLI with clap (--version, --help)
  - Logging with tracing/env_logger

- **Agent Binary** (`rd-agent`)

  - QUIC client connection to server
  - Device registration with hostname
  - Platform detection (Windows/Linux/macOS)
  - Screen capture loop (stub implementation)

- **Client Library** (`rd-client`)

  - RemoteSession API for connection management
  - Frame receiver task with async channel
  - Input event sending
  - Connection lifecycle management

- **CLI Tool** (`rd-cli`)

  - Debug command for QUIC transport testing
  - Connection diagnostics
  - List and connect commands (stubs)

- **Desktop Application** (`rd-desktop`)

  - Tauri v2 + React 18 + TypeScript stack
  - Connection panel with server/agent inputs
  - Connect/Disconnect buttons
  - Status bar with connection state
  - Canvas viewer for remote screen (UI only)
  - 4 Tauri commands: connect_agent, disconnect, get_frame, send_input

- **Documentation**

  - Architecture documentation (18 sections)
  - Protocol specification
  - Development guide
  - README with quick start guide

- **Build System**
  - Cargo workspace with 9 members
  - Shared dependencies configuration
  - npm/Vite for Tauri frontend
  - .gitignore for Rust and Node.js

### Changed

- Updated Rust requirement to 1.92+
- Switched from custom Result type to std::result::Result in traits
- Fixed ALPN protocol configuration in QUIC client

### Fixed

- Result type compilation errors in domain ports
- Missing rustls crypto provider initialization
- QUIC TLS handshake failures
- Tauri dependency issues (rustls, lib name)
- Port conflicts in development server

### Security

- ⚠️ Using self-signed certificates (development only)
- ⚠️ No authentication beyond device ID
- ⚠️ Not suitable for production use

## [0.0.1] - 2025-12-29

### Added

- Initial project scaffolding
- Basic project structure planning

---

**Legend**:

- ✅ Fully implemented and tested
- 🚧 Partially implemented or in progress
- ⏳ Planned but not started
- ⚠️ Known limitations or warnings
