#!/bin/sh
# Headless nested GNOME Shell for testing the extension without logging out
# (pattern from Clipboard Indicator's agents/ folder).
#
#   agents/session.sh start    start a session (stops a previous one first)
#   agents/session.sh stop     stop it
#   agents/session.sh status   print whether it is running
#
# The shell runs headless (no window on the host) with a 1280x800 virtual monitor, in unsafe
# mode (enables org.gnome.Shell.Eval and Screenshot), on its own private D-Bus, with in-memory
# settings (the real dconf, hotkeys and enabled extensions are never touched), and loads the
# extension straight from this repository's working tree.
#
# State lives in $VOICER_AGENT_DIR (default: $XDG_RUNTIME_DIR/voicer-agent):
#   bus.txt     private bus address (read by agents/ns.sh)
#   pid         gnome-shell pid
#   shell.log   gnome-shell output, including the extension's console.log / JS ERROR lines
#   data/       the session's XDG_DATA_HOME (extension symlinked in)
#   shots/      screenshots taken with `shot`

DIR="${VOICER_AGENT_DIR:-${XDG_RUNTIME_DIR:-/tmp}/voicer-agent}"
REPO="$(cd "$(dirname "$0")/.." && pwd)"
UUID=voicer@local

running() { [ -f "$DIR/pid" ] && kill -0 "$(cat "$DIR/pid")" 2>/dev/null; }

stop() {
    if running; then
        kill "$(cat "$DIR/pid")"
        for _ in $(seq 50); do running || break; sleep 0.1; done
    fi
    [ -f "$DIR/helpers.pids" ] && xargs -r kill < "$DIR/helpers.pids" 2>/dev/null
    rm -f "$DIR/pid" "$DIR/bus.txt" "$DIR/helpers.pids"
}

case "$1" in
start)
    stop
    rm -rf "$DIR/data" "$DIR/shell.log" "$DIR/out"
    mkdir -p "$DIR/data/gnome-shell/extensions" "$DIR/shots" "$DIR/out"
    glib-compile-schemas "$REPO/gnome-extension/$UUID/schemas"
    ln -s "$REPO/gnome-extension/$UUID" "$DIR/data/gnome-shell/extensions/$UUID"
    # The inner script runs inside dbus-run-session, so its bus is private.
    # WAYLAND_DISPLAY/DISPLAY are unset so it cannot attach to the host session.
    # Settings and data are set before the bus starts: programs it starts on demand (the
    # extension's preferences window) inherit the bus's environment, and must never read or
    # write the real settings.
    setsid env XDG_DATA_HOME="$DIR/data" GSETTINGS_BACKEND=memory dbus-run-session -- sh -c '
        echo "$DBUS_SESSION_BUS_ADDRESS" > "$1/bus.txt"
        unset WAYLAND_DISPLAY DISPLAY
        gnome-shell --headless --virtual-monitor 1280x800 --unsafe-mode > "$1/shell.log" 2>&1 &
        echo $! > "$1/pid"
        wait
    ' sh "$DIR" < /dev/null > /dev/null 2>&1 &
    for _ in $(seq 120); do
        grep -q 'GNOME Shell started' "$DIR/shell.log" 2>/dev/null && break
        sleep 0.5
    done
    if ! grep -q 'GNOME Shell started' "$DIR/shell.log" 2>/dev/null; then
        echo "gnome-shell did not start, see $DIR/shell.log" >&2
        exit 1
    fi
    export DBUS_SESSION_BUS_ADDRESS="$(cat "$DIR/bus.txt")"
    timeout 10 gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell \
        -m org.gnome.Shell.Extensions.EnableExtension "$UUID" > /dev/null
    # The shell starts in the overview, whose search field would take all key presses.
    timeout 10 gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell \
        -m org.gnome.Shell.Eval "Main.overview.hide(); 'ok'" > /dev/null
    sleep 1
    state=$(timeout 10 gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell \
        -m org.gnome.Shell.Eval "Main.panel.statusArea['$UUID'] ? 'extension loaded' : 'extension NOT loaded'")
    echo "session started: $DIR ($state)"
    ;;
stop)
    stop
    echo "session stopped"
    ;;
status)
    if running; then echo "running: $DIR"; else echo "not running"; exit 1; fi
    ;;
*)
    echo "usage: $0 start|stop|status" >&2
    exit 2
    ;;
esac
