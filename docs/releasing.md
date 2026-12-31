# Release a version

Push a new version number to `master`, and the workflow [`release.yml`](../.github/workflows/release.yml) does the rest: it runs the tests, builds the installers, creates the tag and the GitHub release, and updates the APT repository and the Homebrew tap. A push without a new version publishes nothing.

1. Set the version in `Cargo.toml`, `rd-desktop/package.json`, `rd-desktop/src-tauri/Cargo.toml` and `rd-desktop/src-tauri/tauri.conf.json`. The last one decides.
2. In `CHANGELOG.md`, give the section `[Unreleased]` the version and the date.
3. Push to `master`.

To try the build without publishing, start the workflow by hand on the page **Actions**. The installers are then attached to the run.

GitHub is sometimes short of macOS computers. The other systems do not wait: the `.dmg` and the Homebrew tap follow once it is built. If that job was given up, choose **Re-run failed jobs**.

## Set up once

Everything is under **Settings** of the repository on GitHub.

| Where | Name | For |
|---|---|---|
| **Pages**, Source | **GitHub Actions** | The APT repository |
| **Secrets and variables**, **Actions**, Secrets | `APT_GPG_PRIVATE_KEY` | Signs the APT repository |
| the same | `APT_GPG_PASSPHRASE` | Only if the key has a passphrase |
| the same | `HOMEBREW_TAP_TOKEN` | A fine-grained token that may write the contents of `faker6996/homebrew-tap` |
| the same, Variables | `SIGNALING_URL` | The server that new installations use, such as `wss://rd.example.com` |

A part without its secret is skipped with a warning. Add the secret and choose **Re-run all jobs** to complete the release. Without `SIGNALING_URL`, the app uses the default server in `rd-desktop/src/App.tsx`.

The names are the same as in `record-screen`, and the same key and token work here. To make a new key:

```bash
gpg --quick-gen-key "Remote Desktop packages" ed25519 sign never
gpg --armor --export-secret-keys "Remote Desktop packages"     # the value of APT_GPG_PRIVATE_KEY
```

Keep a copy of the key. If it is lost, everyone has to add the APT repository again.

## What people get

| | |
|---|---|
| APT | `https://faker6996.github.io/remote_app/apt`, only the newest version, for amd64 |
| Homebrew | `faker6996/tap/remote-desktop` |
| GitHub release | `.deb`, `.rpm`, `.msi`, `-setup.exe`, `.dmg` and `SHA256SUMS` |

The installers for Windows and macOS are not signed by a known developer, so these systems warn about them until there are certificates. The macOS app has a local signature only, which changes with each version: after an update macOS may ask for its permissions again.

On Linux, H.264 needs the GStreamer plugins that the `.deb` recommends; without them the app uses JPEG. In the `.rpm` the names of the required packages have not been tested.
