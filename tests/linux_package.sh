#!/usr/bin/env bash
# Run the packaged programs under Xvfb without installing them on the host.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])')
packages=release/linux
deb="$packages/autoduty-$version-amd64.deb"
archive="$packages/AutoDuty-$version-linux-x86_64.tar.gz"
(cd "$packages" && sha256sum -c SHA256SUMS.txt)
[[ $(dpkg-deb -f "$deb" Package) == autoduty ]]
[[ $(dpkg-deb -f "$deb" Architecture) == amd64 ]]
[[ $(dpkg-deb -f "$deb" Version) == "$(printf %s "$version" | sed 's/-/~/')" ]]
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
mkdir "$work/portable"
dpkg-deb -x "$deb" "$work/package"
tar -xzf "$archive" -C "$work/portable"
installed="$work/package/usr/bin/autoduty"
portable="$work/portable/AutoDuty/autoduty"
[[ -x "$installed" && -x "$portable" ]]
cmp "$installed" "$portable"
for file in NOTICE.txt README-Linux.md; do
    cmp "$work/package/usr/share/doc/autoduty/$file" "$work/portable/AutoDuty/$file"
done
cmp "$work/package/usr/share/applications/autoduty.desktop" packaging/autoduty.desktop
cmp "$work/package/usr/share/icons/hicolor/256x256/apps/autoduty.png" icons/icon.png
cmp "$work/portable/AutoDuty/autoduty.png" icons/icon.png
for size in 16 20 24 32 48 64 128; do
    cmp "$work/package/usr/share/icons/hicolor/${size}x${size}/apps/autoduty.png" "icons/icon-$size.png"
done
cmp "$work/package/usr/share/icons/hicolor/scalable/apps/autoduty.svg" icons/icon.svg
bash tests/gui.sh "$installed" 1020x700
timeout 150 xvfb-run -a -s '-screen 0 1600x1000x24' dbus-run-session -- \
    python3 tests/calendar_edit.py "$portable" --size 850 580
