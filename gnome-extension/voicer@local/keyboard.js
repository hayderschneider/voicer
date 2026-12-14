// A virtual keyboard inside GNOME Shell: the same API as GNOME's on-screen keyboard
// (ui/keyboard.js) and Clipboard Indicator's paste. Keys are sent by keysym, so the keyboard
// layout doesn't matter.
import Clutter from 'gi://Clutter';
import GLib from 'gi://GLib';

export class Keyboard {
    constructor() {
        this._device = global.stage.context.get_backend().get_default_seat()
            .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
    }

    // Press the keys in order, release them in reverse: tap([KEY_Shift_L, KEY_Insert]).
    tap(keys) {
        const at = () => GLib.get_monotonic_time();
        for (const k of keys)
            this._device.notify_keyval(at(), k, Clutter.KeyState.PRESSED);
        for (const k of [...keys].reverse())
            this._device.notify_keyval(at(), k, Clutter.KeyState.RELEASED);
    }

    destroy() {
        this._device = null;
    }
}
