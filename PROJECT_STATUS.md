# Project status

Version 0.3.1, in development. Updated on 2026-12-31.

The app works from end to end on Linux with X11. Take a published version as an early one: the app has not been tried on real Windows and macOS computers or over the internet, and the installers are not signed.

## Tested

On one computer (i5-11400, Linux) with virtual X11 screens, release build:

| | Result |
|---|---|
| CPU of the app without changes on screen, host / viewer | 1–2% / 0.5% of a core |
| CPU while text scrolls at 30 FPS on 1100×760, host / viewer | 26% / 6% of a core, plus 21% for the WebView of the viewer |
| The same on 1920×1080, full screen | 66% / 7%, plus 45%. The goal was 30% for the host. |
| Private memory in a session at 1920×1080, host / viewer | 113 MB / 64 MB, plus 136 MB / 184 MB for the WebView |
| Private memory of the host after a session with a large file | 38 MB |
| Time until a key arrives, 95th percentile | 7 ms, 9 ms while a file is sent |
| File of 300 MB | 3.5 s, identical |
| 18 sessions in a row | All succeed; memory, threads and open files stay level |
| Session through a TURN relay (coturn, server image from `deploy/`) | Works, and only while the relay runs |
| Host frozen for 12 s | The session continues by itself |
| Signaling server with 5,000 devices | 65 MB of memory, 1.4% of a core, 7 ms for an offer and its answer (99th percentile) |

Also tried by hand: connecting with code and with password, wrong password, unknown ID, busy host, clipboard in both directions, remote pointer, both languages, running in the background, starting hidden.

Windows: capture, monitors, pointer position and pointer shapes were tested under Wine.

## Not tested

- Windows and macOS on real computers. The macOS code has not even been compiled since the last changes.
- Wayland on a real desktop
- Different networks and the internet, packet loss
- Days of continuous use

## Missing

- Hardware video encoding, needed for the CPU goal at 1080p
- Sound of the system (only the microphone can be shared)
- Signed installers, updates by themselves on Windows, crash reports
- Resuming interrupted files
- A hint when the system keychain stays locked at the start: password access is then off until the password is set again
- A relay for the server that the app comes with, needed when networks do not allow a direct connection; [Deployment](docs/deployment.md) explains how to run one
- A legal check of the H.264 patents before selling the app

Details are in the [production plan](docs/PRODUCTION_PLAN.md) (Vietnamese).
