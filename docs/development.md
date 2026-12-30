# Development

## Set up

Rust 1.92 or newer and Node.js 22 are needed. On Debian and Ubuntu, this installs the libraries:

```bash
scripts/setup.sh
```

On Windows, install the Visual Studio Build Tools with C++; on macOS, the Xcode command line tools.

## Run

```bash
scripts/quick-dev.sh          # signaling server and app
```

To try both sides on one computer, start a second app with its own settings folder. Only one app runs per user session, so it also needs its own D-Bus session:

```bash
HOME=/tmp/second dbus-run-session rd-desktop/src-tauri/target/debug/rd-desktop
```

| Variable | Effect |
|---|---|
| `RUST_LOG` | Log level, such as `debug` |
| `VITE_SIGNALING_URL` | When building: the server that new installations use |
| `RD_RELAY_ONLY` | When set, the app only connects through TURN. For checking the TURN server. |

The log is in the data folder of the app: `~/.local/share/com.bachtv.rd/logs` on Linux, `%LOCALAPPDATA%\com.bachtv.rd\logs` on Windows, `~/Library/Logs/com.bachtv.rd` on macOS.

## Check

There are two workspaces, so most commands are needed twice:

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
(cd rd-desktop && npm run build)      # the app does not compile without the page
(cd rd-desktop/src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings && cargo test)
```

Some tests need a display. They move the pointer and press keys, so run them on a virtual one:

```bash
xvfb-run -s '-screen 0 1280x800x24' cargo test -p rd-platform -- --ignored linux
```

Licences and known vulnerabilities, with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny):

```bash
cargo deny check
cargo deny --manifest-path rd-desktop/src-tauri/Cargo.toml --config deny.toml check
```

Codec speed:

```bash
cargo bench -p rd-codec
```

GitHub Actions runs all of this except the benchmark on Linux, Windows and macOS.

## Update libraries

Some versions are held back because newer ones need a newer Rust than 1.92:

- `tokio` stays at 1.54.1 in both `Cargo.lock` files. `cargo update` moves it, so afterwards run `cargo update -p tokio --precise 1.54.1` in both workspaces.
- Tauri stays at 2.12, for the crate and the npm packages alike. Their minor versions must match.
- `rand_core` 0.6, `sha2` 0.10 and `hmac` 0.12 in the app belong to `opaque-ke` 4.0. Update to version 5 once it is released: it also removes the exception in `deny.toml`.

`rust-version` in `Cargo.toml`, the workflows and `deploy/Dockerfile` name the Rust version; change them together.

## Release

1. Set the version in `Cargo.toml`, `rd-desktop/package.json`, `rd-desktop/src-tauri/Cargo.toml` and `tauri.conf.json`, and describe the changes in `CHANGELOG.md`.
2. Set the repository variable `SIGNALING_URL` once, such as `wss://rd.example.com`.
3. Push a tag such as `v0.3.0`. The workflow builds the installers and attaches them to a draft release.

On Linux, H.264 needs the GStreamer plugins that the `.deb` recommends; without them the app uses JPEG. In the `.rpm` the names of the required packages have not been tested.

The installers are not signed. Windows and macOS warn about them until certificates are added.
