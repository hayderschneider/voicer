// Pasting, done inside GNOME Shell. The voicer service calls this interface with the text; the
// shell sets the clipboard, presses Shift+Insert on its virtual keyboard and puts the previous
// clipboard back. No helper program is involved, so the target window never loses focus (the
// old wl-copy/wl-paste path opened a tiny window per call, which made it flicker).
//
// Only the current owner of the voicer bus name may call it, and the service sends the text
// to GNOME Shell directly (a method call, not a broadcast signal).
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const IFACE = `
<node>
  <interface name="org.gnome.Shell.Extensions.Voicer">
    <method name="Paste">
      <arg type="s" name="text" direction="in"/>
      <arg type="b" name="enter" direction="in"/>
      <arg type="b" name="refocus" direction="in"/>
      <arg type="s" name="result" direction="out"/>
    </method>
    <method name="PasteLive">
      <arg type="s" name="text" direction="in"/>
      <arg type="s" name="result" direction="out"/>
    </method>
    <method name="Enter">
      <arg type="b" name="refocus" direction="in"/>
      <arg type="b" name="ok" direction="out"/>
    </method>
    <method name="Copy">
      <arg type="s" name="text" direction="in"/>
    </method>
  </interface>
</node>`;
const OBJECT_PATH = '/org/gnome/Shell/Extensions/Voicer';

// Let the clipboard owner settle before the paste key; let the paste land before Enter (many
// apps fetch the clipboard asynchronously), and before the old clipboard goes back.
const SETTLE_MS = 60;
const ENTER_DELAY_MS = 150;
const RESTORE_MS = 400;
// Return to the original window: how long it may take to get focus, polled every FOCUS_POLL_MS.
const REFOCUS_TIMEOUT_MS = 300;
const FOCUS_POLL_MS = 20;
// Returning to a window on another workspace plays the switch animation, and while it runs the
// shell holds a stage grab that swallows our keys (the paste would vanish). Wait this long at
// most for it to end.
const GRAB_WAIT_MS = 1000;
// Keys from the shell's virtual keyboard combine with modifiers still held on the real one:
// pressing Return while the user holds Shift (Shift+hotkey = stop and send) gives Shift+Return,
// a line break instead of sending. Wait this long at most for them to be released.
const MODIFIER_WAIT_MS = 1500;
const HELD = Clutter.ModifierType.SHIFT_MASK | Clutter.ModifierType.CONTROL_MASK |
    Clutter.ModifierType.MOD1_MASK | Clutter.ModifierType.SUPER_MASK |
    Clutter.ModifierType.MOD4_MASK | Clutter.ModifierType.META_MASK;
// Larger clipboard text is left alone (not saved, not restored).
const RESTORE_MAX_CHARS = 1 << 20;

const CLIPBOARD = St.ClipboardType.CLIPBOARD;
const PRIMARY = St.ClipboardType.PRIMARY;

// Text only: an image or copied files can't be put back faithfully, so then the dictation
// simply stays on the clipboard.
function isTextType(t) {
    return t.startsWith('text/') || ['UTF8_STRING', 'STRING', 'TEXT', 'COMPOUND_TEXT', 'TARGETS',
        'TIMESTAMP', 'MULTIPLE', 'SAVE_TARGETS'].includes(t);
}

// The service never sends a line break (it would run a command in a terminal); make sure.
function oneLine(text) {
    return text.replace(/[\r\n\t\v\f]+/g, ' ');
}

export class Paster {
    // `keyboard`: a Keyboard. `isService(sender)`: whether a bus name is the voicer service.
    constructor(keyboard, isService) {
        this._kbd = keyboard;
        this._isService = isService;
        this._clip = St.Clipboard.get_default();
        this._sources = new Set();
        this._restoreId = 0;
        this._saved = null;
        this._pasted = null; // text of the last paste, while its restore is pending
        this._lastPasteAt = 0;
        this._generation = 0;
        this._origin = null;
        this._originLost = false;
        this._originGoneId = 0;
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, this);
        this._dbus.export(Gio.DBus.session, OBJECT_PATH);
    }

    // Remember the window focused when the recording started; if it closes, copy instead.
    trackOrigin(win) {
        this.cancelPending();
        this._untrackOrigin();
        this._origin = win;
        this._originLost = false;
        if (win && !win.get_compositor_private()) {
            this._origin = null;
            this._originLost = true;
            return;
        }
        if (win) {
            this._originGoneId = win.connect('unmanaged', () => {
                this._untrackOrigin();
                this._originLost = true;
            });
        }
    }

    _untrackOrigin() {
        if (this._originGoneId)
            this._origin?.disconnect(this._originGoneId);
        this._originGoneId = 0;
        this._origin = null;
    }

    // Escape/new recording invalidates work waiting on clipboard, focus or modifier events.
    cancelPending() {
        this._generation++;
    }

    // --- D-Bus methods (GJS calls FooAsync with the unpacked arguments and the invocation).

    PasteAsync([text, enter, refocus], invocation) {
        this._answer(invocation, '(s)', () => this._paste(oneLine(text), enter, refocus));
    }

    PasteLiveAsync([text], invocation) {
        this._answer(invocation, '(s)', () => this._paste(oneLine(text), false, false, true));
    }

    EnterAsync([refocus], invocation) {
        this._answer(invocation, '(b)', async () => {
            const generation = this._generation;
            if (refocus && !await this._refocus())
                return false;
            return this._enter(refocus, generation);
        });
    }

    CopyAsync([text], invocation) {
        this._answer(invocation, null, () => {
            this.copy(text);
        });
    }

    // Also used by Recent dictations. Cancel any pending restore so this explicit copy stays.
    copy(text) {
        this._copyOnly(oneLine(text));
    }

    async _answer(invocation, signature, work) {
        if (!this._isService(invocation.get_sender())) {
            invocation.return_dbus_error('org.freedesktop.DBus.Error.AccessDenied',
                'only the voicer service may paste');
            return;
        }
        try {
            const result = await work();
            invocation.return_value(signature ? new GLib.Variant(signature, [result]) : null);
        } catch (e) {
            console.error(`voicer: paste failed: ${e.message}`);
            invocation.return_dbus_error('org.freedesktop.DBus.Error.Failed', e.message);
        }
    }

    // --- Paste

    _canPasteLive() {
        const [, , mods] = global.get_pointer();
        return this._origin && !this._originLost && global.display.focus_window === this._origin &&
            !Main.overview.visible && !global.stage.get_grab_actor() && !(mods & HELD);
    }

    async _paste(text, enter, refocus, live = false) {
        const generation = this._generation;
        const cancelled = () => generation !== this._generation;
        if (live && !this._canPasteLive())
            return 'deferred';
        if (refocus && !await this._refocus()) {
            if (cancelled())
                return 'cancelled';
            this._copyOnly(text);
            return 'copied';
        }
        if (cancelled())
            return live ? 'deferred' : 'cancelled';
        // Paste while I speak: if the previous chunk's restore is still pending and its text is
        // still on the clipboard, keep what that restore would have put back (the clipboard from
        // before the first chunk). Anything copied since is the new clipboard to keep.
        const pending = this._restoreId !== 0;
        let saved = this._saved;
        if (!pending || await this._read(CLIPBOARD) !== this._pasted)
            saved = {[CLIPBOARD]: await this._read(CLIPBOARD), [PRIMARY]: await this._read(PRIMARY)};
        // Clipboard reads and modifier waits yield to Shell. The user may switch away during
        // either one; live insertion must never activate a window or type into the new target.
        if (cancelled() || live && !this._canPasteLive())
            return live ? 'deferred' : 'cancelled';
        this._cancelRestore();
        this._saved = saved;
        this._pasted = text;
        // Both selections: VTE terminals paste the primary selection on Shift+Insert.
        this._set(text);
        await this._wait(SETTLE_MS);
        // Live chunks defer while a shortcut is held. The final paste waits for its release.
        if (!live)
            await this._modifiersReleased(); // e.g. Super still held from Super+R
        if (cancelled() || live && !this._canPasteLive()) {
            this._restoreLater(text);
            return live ? 'deferred' : 'cancelled';
        }
        if (refocus && (this._originLost || this._origin && global.display.focus_window !== this._origin)) {
            this._copyOnly(text);
            return 'copied';
        }
        this._kbd.tap([Clutter.KEY_Shift_L, Clutter.KEY_Insert]);
        this._lastPasteAt = GLib.get_monotonic_time();
        if (enter)
            await this._enter(refocus, generation);
        this._restoreLater(text);
        return 'pasted';
    }

    // Double-tap sends Enter in a separate D-Bus call, potentially just after Paste returns.
    // Give asynchronous clipboard reads the same time to finish as Shift+hotkey does.
    async _enter(refocus = false, generation = this._generation) {
        const elapsed = (GLib.get_monotonic_time() - this._lastPasteAt) / 1000;
        const left = Math.ceil(ENTER_DELAY_MS - elapsed);
        if (left > 0)
            await this._wait(left);
        await this._modifiersReleased();
        if (generation !== this._generation)
            return false;
        if (refocus && (this._originLost || this._origin && global.display.focus_window !== this._origin))
            return false;
        this._kbd.tap([Clutter.KEY_Return]);
        return true;
    }

    // The text stays on the clipboard (no restore), e.g. when the start window is gone.
    _copyOnly(text) {
        this._cancelRestore();
        this._saved = null;
        this._set(text);
    }

    _set(text) {
        this._clip.set_text(CLIPBOARD, text);
        this._clip.set_text(PRIMARY, text);
    }

    _read(type) {
        return new Promise(resolve => {
            const types = this._clip.get_mimetypes(type) ?? [];
            if (types.length === 0 || !types.every(isTextType))
                return resolve(null);
            this._clip.get_text(type, (_c, text) =>
                resolve(text && text.length <= RESTORE_MAX_CHARS ? text : null));
        });
    }

    // Put the saved clipboard back, unless something else than `pasted` was copied meanwhile.
    _restoreLater(pasted) {
        this._restoreId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, RESTORE_MS, () => {
            this._restoreId = 0;
            const saved = this._saved;
            this._saved = null;
            for (const type of [CLIPBOARD, PRIMARY]) {
                const old = saved?.[type];
                if (old === null || old === undefined)
                    continue;
                this._clip.get_text(type, (_c, now) => {
                    if (now === pasted)
                        this._clip.set_text(type, old);
                });
            }
            return GLib.SOURCE_REMOVE;
        });
    }

    _cancelRestore() {
        if (this._restoreId) {
            GLib.source_remove(this._restoreId);
            this._restoreId = 0;
        }
    }

    // Give focus back to the start window. True when it has focus (or there is none to return
    // to), false when it's gone or didn't take focus.
    async _refocus() {
        if (this._originLost)
            return false;
        const win = this._origin;
        if (!win || global.display.focus_window === win)
            return true;
        Main.activateWindow(win);
        for (let waited = 0; waited < REFOCUS_TIMEOUT_MS; waited += FOCUS_POLL_MS) {
            await this._wait(FOCUS_POLL_MS);
            if (global.display.focus_window === win) {
                await this._grabReleased();
                return true;
            }
        }
        return false;
    }

    // Until the shell holds no stage grab (e.g. a workspace switch animation), or GRAB_WAIT_MS.
    async _grabReleased() {
        for (let waited = 0; waited < GRAB_WAIT_MS && global.stage.get_grab_actor(); waited += FOCUS_POLL_MS)
            await this._wait(FOCUS_POLL_MS);
    }

    // Until no modifier key is held on any keyboard (or MODIFIER_WAIT_MS passed).
    async _modifiersReleased() {
        for (let waited = 0; waited < MODIFIER_WAIT_MS; waited += FOCUS_POLL_MS) {
            const [, , mods] = global.get_pointer();
            if (!(mods & HELD))
                return;
            await this._wait(FOCUS_POLL_MS);
        }
    }

    _wait(ms) {
        return new Promise(resolve => {
            const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
                this._sources.delete(id);
                resolve();
                return GLib.SOURCE_REMOVE;
            });
            this._sources.add(id);
        });
    }

    destroy() {
        this.cancelPending();
        this._dbus.unexport();
        this._dbus = null;
        this._cancelRestore();
        for (const id of this._sources)
            GLib.source_remove(id);
        this._sources.clear();
        this._untrackOrigin();
        this._kbd = null;
    }
}
