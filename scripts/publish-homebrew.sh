#!/usr/bin/env bash
# Writes the cask for a published .dmg into the Homebrew tap and pushes it.
#   HOMEBREW_TAP_TOKEN=... scripts/publish-homebrew.sh 0.3.0 file.dmg https://.../file.dmg
# With --print instead of a token it only shows the cask.
set -euo pipefail

print=
if [ "${1:-}" = --print ]; then
    print=1
    shift
fi
version=${1:?version is missing}
dmg=${2:?file is missing}
url=${3:?URL is missing}
sha=$(sha256sum "$dmg" | cut -d' ' -f1)

cask=$(cat <<EOF
cask "remote-desktop" do
  version "$version"
  sha256 "$sha"

  url "$url"
  name "Remote Desktop"
  desc "See and control another computer"
  homepage "https://github.com/faker6996/remote_app"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :ventura"

  app "Remote Desktop.app"

  zap trash: [
    "~/Library/Application Support/com.bachtv.rd",
    "~/Library/Caches/com.bachtv.rd",
    "~/Library/Logs/com.bachtv.rd",
    "~/Library/Preferences/com.bachtv.rd.plist",
    "~/Library/WebKit/com.bachtv.rd",
  ]
end
EOF
)
if [ -n "$print" ]; then
    printf '%s\n' "$cask"
    exit
fi

: "${HOMEBREW_TAP_TOKEN:?is not set}"
tap=${HOMEBREW_TAP_REPOSITORY:-faker6996/homebrew-tap}
folder=$(mktemp -d)
trap 'rm -rf "$folder"' EXIT
git clone --quiet --depth 1 "https://x-access-token:$HOMEBREW_TAP_TOKEN@github.com/$tap.git" "$folder"
mkdir -p "$folder/Casks"
printf '%s\n' "$cask" > "$folder/Casks/remote-desktop.rb"
cd "$folder"
git add Casks/remote-desktop.rb
if git diff --cached --quiet; then
    echo "The tap is up to date"
    exit
fi
git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
    commit --quiet -m "Update remote-desktop to $version"
git push --quiet
echo "Published remote-desktop $version to $tap"
