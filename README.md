# Remote Desktop

Remote control for Windows, macOS and Linux, built with Rust, Tauri and React. Devices connect directly and encrypted; you can run your own server.

![Entering the ID of another computer, comparing the code on both screens, accepting, and typing in a text editor on the other computer](docs/images/demo.gif)

**Status:** 0.3.0, in development. It has been tested on Linux with X11. The Windows and macOS versions still need tests on real computers. See [PROJECT_STATUS.md](PROJECT_STATUS.md).

## What it does

- Shows and controls another screen, with several monitors, H.264 video and JPEG as a fallback
- Asks before a connection and shows the same 6-digit code on both devices, or lets you in with a password
- Lets the host decide about mouse and keyboard, clipboard, files and microphone for each session
- Sends files in both directions and shares the text clipboard
- Reconnects by itself after a network failure
- Stays reachable in the tray and starts with the system, if you want that
- Works in English and Vietnamese, with a light and a dark look

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.png">
  <img alt="The start screen: the ID of this device on the left, six boxes for the ID of the other device on the right" src="docs/images/home-light.png">
</picture>

## Try it

You need Rust 1.92 or newer and Node.js 22.

```bash
scripts/setup.sh         # libraries on Debian and Ubuntu, npm packages
scripts/quick-dev.sh     # signaling server and app
```

Start the app on a second device, open Settings and enter the address of the first computer (`ws://192.168.1.10:3030`) as the server. Then type the ID that the first app shows.

macOS asks for the permissions "Screen Recording" and "Accessibility" on the host. Wayland asks which screen to share.

## Documentation

| | |
|---|---|
| [Architecture](docs/architecture.md) | How the parts work together, security |
| [Protocol](docs/protocol.md) | Messages between the devices and the server |
| [Development](docs/development.md) | Build, test, update libraries, release |
| [Deployment](docs/deployment.md) | Run your own server with TLS and TURN |
| [Production plan](docs/PRODUCTION_PLAN.md) | What is done and what is missing (Vietnamese) |
| [Changelog](CHANGELOG.md) | |

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your choice. The app includes the fonts Be Vietnam Pro and Martian Mono, which are under the [SIL Open Font License 1.1](https://openfontlicense.org).
