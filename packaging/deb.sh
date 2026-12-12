#!/bin/sh
set -eu

if [ "$#" -ne 3 ]; then
    echo "Usage: sh packaging/deb.sh amd64|i386|arm64 BINARY OUTPUT" >&2
    exit 2
fi

case "$1" in
    amd64|i386|arm64) ;;
    *) echo "Unsupported Debian architecture: $1" >&2; exit 2 ;;
esac

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT

install -Dm755 "$2" "$stage/usr/bin/climate-lab"
install -Dm644 "$root/packaging/climate-lab.desktop" "$stage/usr/share/applications/climate-lab.desktop"
install -Dm644 "$root/assets/climate-lab.png" "$stage/usr/share/icons/hicolor/256x256/apps/climate-lab.png"
mkdir -p "$stage/DEBIAN"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml")
glibc=$(readelf --version-info "$2" | sed -n 's/.*Name: GLIBC_\([0-9.]*\).*/\1/p' | sort -V | tail -n 1)
cat > "$stage/DEBIAN/control" <<EOF
Package: climate-lab
Version: ${version}
Section: education
Priority: optional
Architecture: $1
Maintainer: Climate Lab Project
Depends: libc6 (>= ${glibc:-2.34}), curl, fonts-liberation, libgl1, libegl1, libx11-6, libxkbcommon0, libwayland-client0, xdg-desktop-portal
Recommends: xdg-desktop-portal-gtk | xdg-desktop-portal-kde
Description: Climate station analysis laboratory
 Analyze monthly and annual temperatures, build charts and prepare a report.
EOF
mkdir -p "$(dirname -- "$3")"
dpkg-deb --root-owner-group --build "$stage" "$3"
