#!/bin/sh
# Build the portable Linux tarball (and an AppImage when appimagetool is on PATH or
# APPIMAGETOOL points at it). Run from anywhere on a Linux x86_64 host:
#
#   apps/kanbas/packaging/linux/package.sh [path/to/kanbas-binary] [out-dir]
#
# Defaults: binary from $CARGO_TARGET_DIR (or <repo>/target)/release/kanbas,
# out dir <repo>/target/linux-release.
set -eu
pkg=$(cd "$(dirname "$0")" && pwd)
app=$(cd "$pkg/../.." && pwd)
repo=$(cd "$app/../.." && pwd)
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$app/Cargo.toml" | head -n1)
binary=${1:-${CARGO_TARGET_DIR:-$repo/target}/release/kanbas}
out=${2:-$repo/target/linux-release}
name=Kanbas-$version-linux-x86_64

[ -x "$binary" ] || { echo "no binary at $binary (build with: cargo build --release -p kanbas)" >&2; exit 1; }
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

# Tarball
dir=$stage/$name
mkdir -p "$dir"
install -m755 "$binary" "$dir/kanbas"
strip "$dir/kanbas" 2>/dev/null || true
# The MCP server for AI assistants, built next to the app.
install -m755 "$(dirname "$binary")/kanbas-mcp" "$dir/kanbas-mcp"
strip "$dir/kanbas-mcp" 2>/dev/null || true
install -m644 "$pkg/kanbas.desktop" "$dir/kanbas.desktop"
install -m644 "$app/assets/icon/kanbas-256.png" "$dir/kanbas.png"
install -m755 "$pkg/install.sh" "$dir/install.sh"
sed "s/@VERSION@/$version/" "$pkg/README.txt" > "$dir/README.txt"
tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
echo "wrote $out/$name.tar.gz"

# AppImage (optional)
tool=${APPIMAGETOOL:-$(command -v appimagetool || true)}
if [ -n "$tool" ]; then
    appdir=$stage/Kanbas.AppDir
    install -Dm755 "$dir/kanbas" "$appdir/usr/bin/kanbas"
    install -Dm755 "$dir/kanbas-mcp" "$appdir/usr/bin/kanbas-mcp"
    install -Dm644 "$dir/kanbas.desktop" "$appdir/usr/share/applications/kanbas.desktop"
    install -Dm644 "$dir/kanbas.png" "$appdir/usr/share/icons/hicolor/256x256/apps/kanbas.png"
    cp "$dir/kanbas.desktop" "$appdir/kanbas.desktop"
    cp "$dir/kanbas.png" "$appdir/kanbas.png"
    ln -s kanbas.png "$appdir/.DirIcon"
    printf '#!/bin/sh\nhere=$(dirname "$(readlink -f "$0")")\nexec "$here/usr/bin/kanbas" "$@"\n' > "$appdir/AppRun"
    chmod 755 "$appdir/AppRun"
    ARCH=x86_64 "$tool" --no-appstream "$appdir" "$out/$name.AppImage"
    echo "wrote $out/$name.AppImage"
fi
