#! /usr/bin/env bash
# AppRun reads this before it starts Voffice from the AppImage.

unset GTK_THEME

# Wayland first, then X11. The libraries in this file are older than those of
# some desktops. When a start on Wayland ended before a window came, the mark
# is still there, and the next start uses X11. Voffice takes the mark away.
if [ -n "${WAYLAND_DISPLAY:-}" ] && [ -z "${VOFFICE_KEEP_BACKEND:-}" ]; then
    VOFFICE_START_MARK="${XDG_STATE_HOME:-$HOME/.local/state}/voffice/start-wayland"
    if [ -e "$VOFFICE_START_MARK" ]; then
        rm -f -- "$VOFFICE_START_MARK"
        unset VOFFICE_START_MARK
        export GDK_BACKEND=x11
    elif mkdir -p -- "${VOFFICE_START_MARK%/*}" 2>/dev/null && : 2>/dev/null > "$VOFFICE_START_MARK"; then
        export VOFFICE_START_MARK
    fi
fi
