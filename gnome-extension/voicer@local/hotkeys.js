// Global hotkeys, registered by the extension and stored in its settings (set them in the
// extension's preferences). None are preset: the user picks keys that don't clash.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

// Normal desktop, overview and open menus; never the lock screen.
const MODES = Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW | Shell.ActionMode.POPUP;

export class Hotkeys {
    // `actions`: settings key -> function.
    constructor(settings, actions) {
        this._releaseWatch = 0;
        this._names = [];
        for (const [name, run] of Object.entries(actions)) {
            let flags = Meta.KeyBindingFlags.IGNORE_AUTOREPEAT;
            const hold = name === 'hotkey-hold';
            if (hold)
                flags |= Meta.KeyBindingFlags.TRIGGER_RELEASE;
            Main.wm.addKeybinding(name, settings, flags, MODES, hold
                ? (_display, _window, event, binding) => this._hold(run, event, binding)
                : run);
            this._names.push(name);
        }
    }

    _hold(run, event, binding) {
        this._stopWatch();
        const pressed = event.type() === Clutter.EventType.KEY_PRESS;
        run(pressed);
        const mask = binding.get_mask();
        if (!pressed || !mask)
            return;
        // Mutter can omit KEY_RELEASE when a required modifier goes up
        // before the main key. Watch only those modifiers while held.
        this._releaseWatch = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 40, () => {
            if ((global.get_pointer()[2] & mask) === mask)
                return GLib.SOURCE_CONTINUE;
            this._releaseWatch = 0;
            run(false);
            return GLib.SOURCE_REMOVE;
        });
    }

    _stopWatch() {
        if (this._releaseWatch)
            GLib.source_remove(this._releaseWatch);
        this._releaseWatch = 0;
    }

    destroy() {
        this._stopWatch();
        for (const name of this._names)
            Main.wm.removeKeybinding(name);
        this._names = [];
    }
}
