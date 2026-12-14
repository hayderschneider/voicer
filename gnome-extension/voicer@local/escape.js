// Escape twice cancels a recording, or a transcription in progress (its text is discarded).
// Escape is only grabbed while armed; a single press is passed on to the focused app: the grab
// is released for PASS_MS while that key press is replayed on the virtual keyboard.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const DOUBLE_MS = 500;
const PASS_MS = 120;

export class EscapeCancel {
    constructor(keyboard, onCancel) {
        this._kbd = keyboard;
        this._onCancel = onCancel;
        this._armed = false;
        this._action = 0;
        this._last = 0;
        this._regrabId = 0;
        this._accelId = global.display.connect('accelerator-activated', (_d, action) => {
            if (action && action === this._action)
                this._onEscape();
        });
    }

    arm() {
        if (!this._armed)
            this._last = 0;
        this._armed = true;
        this._grab();
    }

    disarm() {
        this._armed = false;
        this._ungrab();
    }

    _grab() {
        if (this._action)
            return;
        const action = global.display.grab_accelerator('Escape', Meta.KeyBindingFlags.NONE);
        if (action === Meta.KeyBindingAction.NONE) {
            console.warn('voicer: could not grab Escape; cancel from the menu instead');
            return;
        }
        this._action = action;
        Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.ALL);
    }

    _ungrab() {
        if (this._regrabId) {
            GLib.source_remove(this._regrabId);
            this._regrabId = 0;
        }
        if (this._action) {
            global.display.ungrab_accelerator(this._action);
            this._action = 0;
        }
    }

    // A second Escape in time cancels. A first one goes on to the app.
    _onEscape() {
        const now = Date.now();
        if (now - this._last < DOUBLE_MS) {
            this._last = 0;
            this._onCancel();
            return;
        }
        this._last = now;
        this._ungrab();
        // Grab again even if replaying fails, so the second press still cancels.
        this._regrabId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, PASS_MS, () => {
            this._regrabId = 0;
            if (this._armed)
                this._grab();
            return GLib.SOURCE_REMOVE;
        });
        try {
            this._kbd.tap([Clutter.KEY_Escape]);
        } catch (e) {
            console.error(`voicer: couldn't pass Escape on: ${e.message}`);
        }
    }

    destroy() {
        this.disarm();
        if (this._accelId)
            global.display.disconnect(this._accelId);
        this._accelId = 0;
        this._kbd = null;
    }
}
