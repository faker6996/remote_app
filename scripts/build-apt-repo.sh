#!/usr/bin/env bash
# Builds a signed APT repository from one .deb, as static files for GitHub Pages.
#   APT_GPG_PRIVATE_KEY=... scripts/build-apt-repo.sh package.deb output-folder
# The key is the armored private key; APT_GPG_PASSPHRASE is needed if it has one.
set -euo pipefail

deb=${1:?usage: build-apt-repo.sh package.deb output-folder}
out=${2:?usage: build-apt-repo.sh package.deb output-folder}
: "${APT_GPG_PRIVATE_KEY:?is not set}"

if [ -e "$out" ]; then
    echo "$out exists already" >&2
    exit 1
fi
package=$(dpkg-deb -f "$deb" Package)
version=$(dpkg-deb -f "$deb" Version)
arch=$(dpkg-deb -f "$deb" Architecture)

pool=pool/main/${package:0:1}/$package
dist=dists/stable
mkdir -p "$out/$pool" "$out/$dist/main/binary-$arch"
cp "$deb" "$out/$pool/${package}_${version}_$arch.deb"
cd "$out"

dpkg-scanpackages --multiversion pool > "$dist/main/binary-$arch/Packages"
gzip -k "$dist/main/binary-$arch/Packages"
# Written elsewhere first, or the file would list itself
release=$(apt-ftparchive \
    -o "APT::FTPArchive::Release::Origin=Remote Desktop" \
    -o "APT::FTPArchive::Release::Label=Remote Desktop" \
    -o "APT::FTPArchive::Release::Suite=stable" \
    -o "APT::FTPArchive::Release::Codename=stable" \
    -o "APT::FTPArchive::Release::Architectures=$arch" \
    -o "APT::FTPArchive::Release::Components=main" \
    release "$dist")
printf '%s\n' "$release" > "$dist/Release"

GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
printf '%s\n' "$APT_GPG_PRIVATE_KEY" | gpg --batch --quiet --import
sign() {
    # The passphrase goes through a pipe, so that it does not show up in the list of processes
    gpg --batch --yes --quiet --pinentry-mode loopback --passphrase-fd 3 "$@" 3<<< "${APT_GPG_PASSPHRASE:-}"
}
sign --clearsign --output "$dist/InRelease" "$dist/Release"
sign --armor --detach-sign --output "$dist/Release.gpg" "$dist/Release"
gpg --batch --armor --export > key.asc
echo "APT repository with $package $version is in $out"
