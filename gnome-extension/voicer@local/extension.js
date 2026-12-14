// SPDX-License-Identifier: GPL-3.0-or-later

// voicer: top-bar indicator, hotkeys and pasting for the local voicer dictation service.
//   indicator.js  panel button, state, menu
//   paste.js      pasting inside GNOME Shell (D-Bus interface the service calls)
//   escape.js     Escape twice cancels
//   hotkeys.js    global hotkeys from the extension's settings
//   fixDialog.js  "Fix last dictation" and "Edit dictionary…"
//   keyboard.js   the virtual keyboard used for pasting and passing Escape on
//   daemon.js     proxy for the service (dev.voicer.Daemon)
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

import {Hotkeys} from './hotkeys.js';
import {Indicator} from './indicator.js';
import {Keyboard} from './keyboard.js';

export default class VoicerExtension extends Extension {
    enable() {
        this._keyboard = new Keyboard();
        this._indicator = new Indicator(this, this._keyboard);
        Main.panel.addToStatusArea(this.uuid, this._indicator);
        this._hotkeys = new Hotkeys(this.getSettings(), {
            'hotkey-hold': pressed => this._indicator.hold(pressed),
            'hotkey-toggle': () => this._indicator.call('Toggle'),
            'hotkey-send': () => this._indicator.call('ToggleSend'),
            'hotkey-repaste': () => this._indicator.call('Repaste'),
            'hotkey-fix': () => this._indicator.fixLast(),
        });
    }

    disable() {
        this._hotkeys?.destroy();
        this._hotkeys = null;
        this._indicator?.destroy();
        this._indicator = null;
        this._keyboard?.destroy();
        this._keyboard = null;
    }
}
