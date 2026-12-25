#!/usr/bin/env bash
# Install Dudel for the current user, no root needed, and open .dudel files with
# it. Projects and preferences live elsewhere, so --uninstall leaves them in place.
# Usage: ./install.sh [--uninstall]
set -euo pipefail
cd "$(dirname "$0")"
data="${XDG_DATA_HOME:-$HOME/.local/share}"
bin="$HOME/.local/bin/dudel"
entry="$data/applications/dudel.desktop"
icon="$data/icons/hicolor/256x256/apps/dudel.png"
mime="$data/mime/packages/dudel.xml"
type=application/x-dudel

# Run a desktop tool if this system has it. File types are a convenience: a
# missing or failing tool must not stop the installation.
optional() {
    if command -v "$1" >/dev/null 2>&1; then "$@" >/dev/null 2>&1 || true; fi
}

# Rebuild the indexes file managers read, after the files themselves changed.
refresh() {
    optional update-mime-database "$data/mime"
    optional update-desktop-database "$data/applications"
}

case "${1:-}" in
    "")
        install -Dm755 dudel "$bin"
        install -Dm644 dudel.png "$icon"
        install -Dm644 dudel-mime.xml "$mime"
        # Launchers may not have ~/.local/bin on PATH, so name the file exactly.
        # The quotes keep a home folder with a space in it working.
        mkdir -p "$(dirname "$entry")"
        sed "s|^Exec=dudel|Exec=\"$bin\"|" dudel.desktop > "$entry"
        refresh
        # Keep another program the user already chose for these files.
        if command -v xdg-mime >/dev/null 2>&1 && [ -z "$(xdg-mime query default "$type" 2>/dev/null || true)" ]; then
            optional xdg-mime default dudel.desktop "$type"
        fi
        echo "Installed $bin, the Dudel launcher and the .dudel file type"
        ;;
    --uninstall)
        rm -f "$bin" "$entry" "$icon" "$mime"
        # xdg-mime can set a default but not take it back.
        defaults="${XDG_CONFIG_HOME:-$HOME/.config}/mimeapps.list"
        if [ -f "$defaults" ] && grep -q "^$type=dudel\.desktop;\{0,1\}$" "$defaults"; then
            sed -i --follow-symlinks "\|^$type=dudel\.desktop;\{0,1\}$|d" "$defaults" || true
        fi
        refresh
        echo 'Removed Dudel, its launcher and its file type; projects and preferences were kept'
        ;;
    *) echo 'Usage: install.sh [--uninstall]' >&2; exit 2;;
esac
