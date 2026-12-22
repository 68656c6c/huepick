#!/usr/bin/env bash
# appimage.sh <huepick> <out.AppImage>: packs a built huepick into one file
# that runs by itself. Needs mksquashfs and curl.
set -euo pipefail
id=io.github._68656c6c.huepick
binary=$1
out=$2
# the part in front that mounts the rest: AppImage/type2-runtime, release 20251108
runtime=https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d

here=$(dirname "$0")
work=$(mktemp -d)
dir=$work/dir
install -Dm755 "$binary" "$dir/usr/bin/huepick"
install -Dm644 "$here/$id.desktop" -t "$dir/usr/share/applications"
install -Dm644 "$here/$id.metainfo.xml" -t "$dir/usr/share/metainfo"
install -Dm644 "$here/$id.svg" -t "$dir/usr/share/icons/hicolor/scalable/apps"
ln -s "usr/share/applications/$id.desktop" "$dir/$id.desktop"
ln -s "usr/share/icons/hicolor/scalable/apps/$id.svg" "$dir/$id.svg"
ln -s "$id.svg" "$dir/.DirIcon"
# opened from a file manager it has no arguments, and is to show the window
cat > "$dir/AppRun" <<'RUN'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/bin/huepick" "${@:-window}"
RUN
chmod 755 "$dir/AppRun"

curl -fsSL --retry 3 -o "$work/runtime" "$runtime"
echo "$sum  $work/runtime" | sha256sum -c --quiet
mksquashfs "$dir" "$work/image" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$work/runtime" "$work/image" > "$out"
chmod 755 "$out"
