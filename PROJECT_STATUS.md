# Project status

Version 0.5.0, in development. Updated on 2026-12-31.

The app works from end to end on Linux with X11, and has been used between two real Linux computers in one company network (0.3.1). Take a published version as an early one: the app has not been tried on real Windows and macOS computers or between different networks, and the installers are not signed.

## Tested

On one computer (i5-11400, Linux) with virtual X11 screens, release build. The figures for CPU, memory, time and the relay were measured with 0.3:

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

With 0.4.0, in the same way:

| | Result |
|---|---|
| Still picture in full screen, quality "Balanced" | The same as the original at JPEG quality 90 with full colour, also after scrolling and after a film |
| Text that scrolls at 30 FPS | 2.4 Mbit/s |
| WebView of the viewer meanwhile, picture made smaller to fit the window | 49% of a core (45% with 0.3.1) |
| Two monitors | Switching works, the pointer lands exactly on both |
| NVIDIA decoder installed | The app uses another decoder and keeps H.264 |
| 0.3.1 with 0.4.0 | Works in both directions |

On simulated networks, 1920×1080 with a page that scrolls; how late the picture is, median and 95th percentile:

| Network | 0.4.0 | 0.5.0 |
|---|---|---|
| 60 ms round trip, 20 Mbit/s | 0.17 / 0.20 s | 0.17 / 0.23 s |
| The same, 1% of the packets lost | 0.3–0.5 / 1.0 s | 0.17 / 0.25 s |
| 80 ms, 10 Mbit/s, 3% lost | 0.8–10 / 1–10 s | 0.2–0.5 / 0.3–1.0 s |
| 80 ms, 1.5 Mbit/s | 0.20 / 0.53 s | 0.20 / 0.27 s |

Input while a file is sent, 1% lost: 60 ms instead of 660 ms (median, connection only). `scripts/weak-network.sh` repeats the measurements of the connection.

Also tried by hand: connecting with code and with password, wrong password, unknown ID, busy host, clipboard in both directions, remote pointer, both languages, running in the background, starting hidden.

Windows: capture, monitors, pointer position and pointer shapes were tested under Wine.

## Not tested

- Windows and macOS on real computers. Both are compiled for each release.
- Wayland on a real desktop
- Real mobile networks, and computers in different networks
- Days of continuous use

## Missing

- Hardware video encoding, needed for the CPU goal at 1080p
- More speed on networks that lose packets: at 1% lost, the connection only reaches 1–3 Mbit/s, so movement looks blurred
- Sound of the system (only the microphone can be shared)
- Homebrew: the release is prepared for it, but the tap has no access token yet
- Signed installers, updates by themselves on Windows, crash reports
- Resuming interrupted files
- A hint when the system keychain stays locked at the start: password access is then off until the password is set again
- A relay for the server that the app comes with, needed when networks do not allow a direct connection; [Deployment](docs/deployment.md) explains how to run one
- A legal check of the H.264 patents before selling the app

Details are in the [production plan](docs/PRODUCTION_PLAN.md) (Vietnamese).
