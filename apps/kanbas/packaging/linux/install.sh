#!/bin/sh
# Per-user install of the Kanbas Linux tarball (no root needed).
#   ./install.sh               install into ~/.local
#   ./install.sh --uninstall   remove it again (boards in ~/.local/share/kanbas are kept)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}
bin=$prefix/bin/kanbas
mcp=$prefix/bin/kanbas-mcp
desktop=$prefix/share/applications/kanbas.desktop
icon=$prefix/share/icons/hicolor/256x256/apps/kanbas.png

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin" "$mcp" "$desktop" "$icon"
    echo "Kanbas removed."
else
    install -Dm755 "$here/kanbas" "$bin"
    install -Dm755 "$here/kanbas-mcp" "$mcp"
    install -Dm644 "$here/kanbas.png" "$icon"
    mkdir -p "$(dirname "$desktop")"
    sed "s|^Exec=kanbas|Exec=$bin|; s|^TryExec=kanbas|TryExec=$bin|" "$here/kanbas.desktop" > "$desktop"
    echo "Kanbas installed to $bin"
    case ":$PATH:" in *":$prefix/bin:"*) ;; *) echo "Note: $prefix/bin is not on your PATH." ;; esac
fi
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$prefix/share/applications" || true
command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" || true
