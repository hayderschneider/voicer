# Helpers for driving the headless session started by agents/session.sh.
# Source this file:  . agents/ns.sh
#
#   E '<js>'            run JS inside the nested shell and print the result
#   shot <name>         save a screenshot to $VOICER_AGENT_DIR/shots/<name>.png, print the path
#   pause <secs>        sleep
#   app <cmd...>        launch a Wayland app into the nested session (backgrounded)
#   fake                start agents/fake-service.py (owns dev.voicer.Daemon on the private bus)
#   target <name>       open agents/target.py; its text is mirrored to $VOICER_AGENT_DIR/out/<name>.txt
#   svc <method> [args] call the fake service, e.g.  svc TestPaste '"hi "' false false
#
# JS helpers installed in the shell (reinstalled on every source):
#   __kb.tap('Escape'), __kb.combo(['Shift_L', 'Insert'])   virtual keyboard (Clutter KEY_* names)
#   __kb.press('Shift_L') / __kb.release('Shift_L')          hold and let go of a key
#   __vr.ind()            the extension's indicator
#   __vr.focus(title)     give the window with this title focus; returns the focused title
#   __vr.clip()           clipboard text (sync, via a cached read)
#   __vr.setClip(text)    set clipboard and primary selection

export VOICER_AGENT_DIR="${VOICER_AGENT_DIR:-${XDG_RUNTIME_DIR:-/tmp}/voicer-agent}"
export DBUS_SESSION_BUS_ADDRESS="$(cat "$VOICER_AGENT_DIR/bus.txt")"
_AGENTS="$(cd "$(dirname "${BASH_SOURCE:-$0}")" && pwd)"

# Eval returns (true, '<result>'). The 10 s cap keeps a stuck shell from hanging the caller.
E() { timeout 10 gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell -m org.gnome.Shell.Eval "$1"; }
pause() { sleep "$1"; }
shot() {
    timeout 10 gdbus call --session -d org.gnome.Shell.Screenshot -o /org/gnome/Shell/Screenshot \
        -m org.gnome.Shell.Screenshot.Screenshot false false "$VOICER_AGENT_DIR/shots/$1.png" >/dev/null \
        && echo "$VOICER_AGENT_DIR/shots/$1.png"
}
app() {
    # Never fall back to the host's display: a test window must not open on the real desktop.
    wl="$(cat "$VOICER_AGENT_DIR/wayland.txt" 2>/dev/null)"
    case "$wl" in wayland-0|"") echo "no nested Wayland display found" >&2; return 1 ;; esac
    env WAYLAND_DISPLAY="$wl" GDK_BACKEND=wayland GSETTINGS_BACKEND=memory \
        XDG_DATA_HOME="$VOICER_AGENT_DIR/data" "$@" >> "$VOICER_AGENT_DIR/apps.log" 2>&1 &
    echo $! >> "$VOICER_AGENT_DIR/helpers.pids"
}
fake() {
    python3 -I "$_AGENTS/fake-service.py" >> "$VOICER_AGENT_DIR/fake.log" 2>&1 &
    echo $! >> "$VOICER_AGENT_DIR/helpers.pids"
    sleep 1
}
target() { app python3 -I "$_AGENTS/target.py" "$1" "$VOICER_AGENT_DIR/out/$1.txt"; sleep 1.5; }
svc() {
    m=$1; shift
    timeout 10 gdbus call --session -d dev.voicer.Daemon -o /dev/voicer/Daemon -m "dev.voicer.Daemon.$m" "$@"
}

# The nested shell's Wayland socket, as it logged it.
sed -n "s/.*Using Wayland display name '\(wayland-[0-9]*\)'.*/\1/p" "$VOICER_AGENT_DIR/shell.log" \
    | head -1 > "$VOICER_AGENT_DIR/wayland.txt"

E "
const C = imports.gi.Clutter;
const St = imports.gi.St;
if (!globalThis.__kb) {
  const seat = global.stage.context.get_backend().get_default_seat();
  const dev = seat.create_virtual_device(C.InputDeviceType.KEYBOARD_DEVICE);
  const t = () => GLib.get_monotonic_time();
  const sym = n => n.length === 1 ? n.charCodeAt(0) : C['KEY_' + n];
  globalThis.__kb = {
    tap(n) { this.combo([n]); },
    press(n) { dev.notify_keyval(t(), sym(n), C.KeyState.PRESSED); },
    release(n) { dev.notify_keyval(t(), sym(n), C.KeyState.RELEASED); },
    combo(keys) { const ks = keys.map(sym); ks.forEach(k => dev.notify_keyval(t(), k, C.KeyState.PRESSED)); ks.slice().reverse().forEach(k => dev.notify_keyval(t(), k, C.KeyState.RELEASED)); },
  };
}
globalThis.__vr = {
  ind: () => Main.panel.statusArea['voicer@local'],
  focus(title) {
    Main.overview.hide();
    const w = global.get_window_actors().map(a => a.meta_window).find(w => w.get_title() === title);
    if (!w) return 'no window';
    Main.activateWindow(w);
    return global.display.focus_window?.get_title() ?? 'none';
  },
  focused: () => global.display.focus_window?.get_title() ?? 'none',
  _clip: null,
  clip() { St.Clipboard.get_default().get_text(St.ClipboardType.CLIPBOARD, (_c, t) => { this._clip = t; }); return String(this._clip); },
  setClip(t) { const c = St.Clipboard.get_default(); c.set_text(St.ClipboardType.CLIPBOARD, t); c.set_text(St.ClipboardType.PRIMARY, t); return 'set'; },
};
'helpers ready'" >/dev/null
