<div align="center">
  <img src="rd-desktop/src-tauri/icons/128x128@2x.png" width="96" alt="" />
  <h1>Remote Desktop</h1>
  <p>See and control another computer, over an encrypted connection.<br />Free and open source, for Linux, macOS and Windows.</p>

  <p>
    <a href="https://github.com/faker6996/remote_app/releases/latest"><img src="https://img.shields.io/github/v/release/faker6996/remote_app?label=release&color=0b6b70" alt="Latest release" /></a>
    <img src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS%20%7C%20Windows-555" alt="Linux, macOS and Windows" />
    <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-555" alt="MIT or Apache 2.0 license" /></a>
  </p>

  <p>
    <a href="#install">Install</a> ·
    <a href="#connect-to-another-computer">Connect</a> ·
    <a href="#the-server">Server</a> ·
    <a href="#send-a-file">Files</a> ·
    <a href="#security-and-privacy">Security</a> ·
    <a href="#development">Development</a>
  </p>

  <img src="docs/images/demo.gif" width="820" alt="Entering the ID of another computer, comparing the code on both screens, accepting, switching to the second monitor, and typing in a text editor on the other computer" />
</div>

## Features

- **Control another computer.** Its screen, mouse and keyboard, with the real mouse pointer.
- **Switch between its monitors.** One click in the bar at the top.
- **Read small text.** Whatever stands still is shown sharp, pixel by pixel in full screen if both screens have the same size.
- **Know who is there.** Both screens show the same 6-digit code before anyone gets in.
- **Decide what others may do.** The host allows mouse and keyboard, clipboard, files and microphone for each session.
- **Reach your own computer.** Set a password to connect without anyone at the other end.
- **Send files and copied text.** In both directions; received files are only saved after a confirmation.
- **Stay connected.** Sessions come back by themselves after a network failure, and stay usable on weak Wi-Fi and mobile networks.
- **Run your own server, if you like.** It introduces the two computers to each other and never sees the screen.
- **English and Vietnamese**, with a light and a dark look.

> [!NOTE]
> Version 0.5 is young. It has been used between Linux computers. The Windows and macOS versions pass automatic checks, but have hardly been used on real computers yet. [Project status](PROJECT_STATUS.md)

## Install

### Linux (Ubuntu 24.04 or newer, Debian 13)

Add the APT repository, so that updates arrive with the rest of your system:

```bash
URL=https://faker6996.github.io/remote_app/apt
KEY=/usr/share/keyrings/remote-desktop.asc

sudo curl -fsSLo "$KEY" "$URL/key.asc"
echo "deb [signed-by=$KEY] $URL stable main" \
  | sudo tee /etc/apt/sources.list.d/remote-desktop.list

sudo apt update && sudo apt install remote-desktop
```

### macOS (13 or newer)

Download the `.dmg` from the [latest release](https://github.com/faker6996/remote_app/releases/latest), open it and drag **Remote Desktop** into **Applications**.

The app is not signed by Apple. If macOS blocks it the first time, choose **Open Anyway** in System Settings, **Privacy & Security**.

### Windows

Download the `*-setup.exe` installer from the [latest release](https://github.com/faker6996/remote_app/releases/latest) and run it. The installer is not signed: if Windows warns about it, choose **More info**, then **Run anyway**.

The app tells you when there is a new version. Update both computers.

<details>
<summary><b>Update, install from a file, or uninstall</b></summary>

| System | Update | Install from a [release](https://github.com/faker6996/remote_app/releases/latest) file | Uninstall |
| :--- | :--- | :--- | :--- |
| Ubuntu, Debian | `sudo apt update && sudo apt install remote-desktop` | `sudo apt install ./Remote.Desktop_*_amd64.deb` | `sudo apt remove remote-desktop` |
| Fedora | Install the newer file | `sudo dnf install ./Remote.Desktop-*.x86_64.rpm` | `sudo dnf remove remote-desktop` |
| macOS | Install the newer file | Open the `.dmg` and drag **Remote Desktop** into **Applications** | Delete it from **Applications** |
| Windows | Run the newer installer | Run the `*-setup.exe` installer | **Settings**, **Apps** |

`SHA256SUMS` in each release has the checksums of the files.

</details>

## Connect to another computer

1. Open the app on both computers. Each one shows its own ID.
2. Enter the ID of the other computer and click **Connect**.
3. Compare the code on the two screens. If it is the same, the other person clicks **Accept**.

The app remembers the computers you connected to. Click the pencil next to one to give it a name.

To reach a computer when nobody is there, set a password under **Access** on it first. Enter that password together with the ID. Under **Settings** you can also keep the app running when its window is closed, and start it with the computer.

During a session, the bar at the top has these:

| Button | What it does |
| :--- | :--- |
| **1**, **2**, … | Shows another monitor of that computer, if it has several (not when it runs Linux with Wayland) |
| **Send keys** | Sends combinations that your own system would catch, such as <kbd>Ctrl</kbd> + <kbd>Alt</kbd> + <kbd>Delete</kbd> |
| **View** | Quality (**Sharper** is best for reading), fit to window or actual size, video format |
| **Send a file** | Offers a file to the other computer |
| **Full screen** | Uses the whole screen. Move the pointer to the top edge to get the bar back |
| **Disconnect** | Ends the session |

The person at the other computer sees all the time who is connected and what they may do, and can end the session with one click.

## The server

The two computers find each other through a small server. The app comes with one, so there is nothing to set up. The author runs it without any guarantee. It cannot help if a network, such as some mobile and company networks, blocks direct connections between the computers.

For your own use, [run your own server](docs/deployment.md) with Docker, including a relay for such networks. Then enter its address, such as `wss://rd.example.com`, under **Settings** on both computers.

## Send a file

<div align="center">
  <img src="docs/images/send-file.gif" width="820" alt="Choosing a file during a session, accepting it on the other computer, and the message that it was saved" />
</div>

Both sides can send files. A file lands in the **Downloads** folder and never replaces an existing one.

## Security and privacy

- Screen, input, clipboard and files travel encrypted between the two computers. If they cannot reach each other directly, a relay on your own server passes the encrypted data on.
- The server sees the addresses and IDs of the computers and who connects to whom, but not what they do.
- The 6-digit code reveals whether someone placed themselves between the two computers. Decline if it differs.
- The access password itself is never sent. The host keeps only a value to check it, in the keychain of the system, and too many wrong attempts lock access for a while.
- The microphone is off unless the host allows it for the session.
- The app sends no usage data. It asks GitHub for the latest version, unless you turn that off under **Settings**.

The systems ask for permissions themselves: **macOS** for **Screen Recording** and **Accessibility** on the computer that is shown, **Linux on Wayland** for the screen to share.

[How it works](docs/architecture.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home-dark.png">
  <img alt="The start screen: the ID of this device, below it six boxes for the ID of the other device, and a side bar with Connect, Access and Settings" src="docs/images/home-light.png">
</picture>

## Development

Remote Desktop is built with [Tauri 2](https://tauri.app), Rust and React. You need Rust 1.92 or newer and Node.js 22.

```bash
scripts/setup.sh         # libraries on Debian and Ubuntu, npm packages
scripts/quick-dev.sh     # signaling server and app
```

| | |
| :--- | :--- |
| [Architecture](docs/architecture.md) | How the parts work together, security |
| [Protocol](docs/protocol.md) | Messages between the devices and the server |
| [Development](docs/development.md) | Build, test, update libraries |
| [Releasing](docs/releasing.md) | Publish a version for Linux, macOS and Windows |
| [Deployment](docs/deployment.md) | Run your own server with TLS and TURN |
| [Production plan](docs/PRODUCTION_PLAN.md) | What is done and what is missing (Vietnamese) |
| [Changelog](CHANGELOG.md) | |

## License

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your choice. The app includes the font IBM Plex Sans, which is under the [SIL Open Font License 1.1](https://openfontlicense.org).
