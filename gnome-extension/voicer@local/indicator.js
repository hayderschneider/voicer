// Top-bar indicator for the voicer dictation service: state colours, waveform, and the menu
// (actions only, in workflow order: record with start/stop and input; correct with re-paste, fix
// last dictation and dictionary; Preferences).
// Recognition language is also available here for switching before a recording.
// The latest three dictations are kept by the service in memory for manual recovery.
import GObject from 'gi://GObject';
import Gvc from 'gi://Gvc';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import Pango from 'gi://Pango';
import Clutter from 'gi://Clutter';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';

import * as Daemon from './daemon.js';
import {EscapeCancel} from './escape.js';
import {Paster} from './paste.js';
import {fixLast, closeFixDialog, editDictionary} from './fixDialog.js';
import {SettingsSync} from './settingsSync.js';
import {keyLabel} from './keys.js';
import {LANGUAGE_CHOICES} from './language.js';
import * as Stats from './stats.js';

const DONE_MS = 1500;
const WAVE_BARS = 4;
const BAR_MIN_PX = 3;
const BAR_MAX_PX = 14;
const TICK_MS = 80;
// Transcribing: bars sweep in amber; after COUNTER_AFTER_S an elapsed counter shows a slow run.
const SWEEP_PERIOD_S = 0.9;
const SWEEP_PHASE = 0.7; // radians between neighbouring bars
const COUNTER_AFTER_S = 5;
// After a menu closes, give focus back to the target window before pasting.
const FOCUS_DELAY_MS = 250;
const STATES = ['offline', 'connecting', 'loading', 'ready', 'recording', 'transcribing', 'done', 'error'];
const LABELS = {
    offline: 'Service not running', connecting: 'Connecting…', loading: 'Loading model…', ready: 'Ready',
    recording: 'Recording', transcribing: 'Transcribing', done: 'Done', error: 'Error',
};

export const Indicator = GObject.registerClass(
class VoicerIndicator extends PanelMenu.Button {
    // `ext`: the Extension (for preferences); `keyboard`: the shared virtual keyboard.
    _init(ext, keyboard) {
        super._init(0.5, 'Voicer');
        this._ext = ext;
        this._settings = ext.getSettings();

        // Own mixer connection (public Gvc API) to list microphones and set the default input.
        // voicer opens the default input at every recording start, so a switch applies next time.
        this._mixer = new Gvc.MixerControl({name: 'Voicer'});
        this._mixer.open();

        const box = new St.BoxLayout({style_class: 'panel-status-menu-box'});
        this._icon = new St.Icon({style_class: 'system-status-icon vr-icon'});
        // Fixed-width waveform: only bar heights move, so the panel never shifts.
        this._wave = new St.BoxLayout({style_class: 'vr-wave', y_align: Clutter.ActorAlign.CENTER});
        this._bars = [];
        for (let i = 0; i < WAVE_BARS; i++) {
            const bar = new St.Widget({style_class: 'vr-bar', y_align: Clutter.ActorAlign.CENTER});
            this._wave.add_child(bar);
            this._bars.push(bar);
        }
        this._label = new St.Label({style_class: 'vr-label', y_align: Clutter.ActorAlign.CENTER});
        box.add_child(this._icon);
        box.add_child(this._wave);
        box.add_child(this._label);
        this.add_child(box);

        this._state = 'offline';
        this._attachedOwner = null;
        this._nextWarning = 0;
        this._holdDown = false;
        this._holdQueue = Promise.resolve();
        this._settings.connectObject('changed::hotkey-hold', () => this.hold(false), this);
        this._msg = '';
        this._preview = null;
        this._settings.connectObject('changed::live-preview', () => {
            this._clearPreview();
            this._render();
        }, this);
        this._since = Date.now();
        this._levels = new Array(WAVE_BARS).fill(0); // recent mic levels, oldest first
        this._levelPending = false;
        this._tickId = 0;
        this._delayId = 0;
        this._sigId = 0;
        this._ownerId = 0;
        // The service can run paste while I speak and auto-stop (Silero VAD loaded).
        this._vad = false;
        this._fixedLanguage = true;
        this._sync = new SettingsSync(this._settings, () => this._proxy);
        this._escape = new EscapeCancel(keyboard, () => this.call('Cancel'));
        // Exported before Attach, so the service can paste as soon as it knows the shell.
        this._paster = new Paster(keyboard,
            sender => Boolean(sender) && sender === this._proxy?.g_name_owner);

        this._createMenu();
        this.menu.connect('open-state-changed', (_m, open) => {
            if (open) {
                this._clearPreview();
                this._refreshMenu();
            }
        });

        this._proxy = Daemon.connect((proxy, error) => {
            if (error) {
                if (this._proxy) {
                    this._setState('error', 'Could not connect to voicer.');
                    this._warn('Could not connect to voicer.', error);
                }
                return;
            }
            if (proxy !== this._proxy)
                return;
            this._sigId = proxy.connectSignal('Changed', (_p, sender, [state, msg]) => {
                if (this._online() && sender === this._attachedOwner)
                    this._setState(state, msg);
            });
            this._previewId = proxy.connectSignal('Preview', (_p, sender, [draft]) => {
                if (this._online() && sender === this._attachedOwner)
                    this._showPreview(draft);
            });
            this._ownerId = proxy.connect('notify::g-name-owner', () => this._connect());
            this._connect();
        });

        this._refreshMenu();
        this._render();
    }

    _online() {
        return Boolean(this._attachedOwner) && this._attachedOwner === this._proxy?.g_name_owner;
    }

    _warn(message, error = null) {
        if (error)
            console.warn(`voicer: ${message} ${error.message}`);
        const now = GLib.get_monotonic_time();
        if (now < this._nextWarning)
            return;
        this._nextWarning = now + 5 * GLib.USEC_PER_SEC;
        Main.notify('voicer', message);
    }

    _canControl() {
        if (this._online())
            return true;
        this._warn(this._proxy?.g_name_owner
            ? 'Not connected. Open the voicer menu to reconnect.'
            : 'Voicer is offline. Start it from the top bar.');
        return false;
    }

    // Used by the menu and the hotkeys.
    call(method, ...args) {
        if (!this._canControl())
            return;
        if (method === 'Cancel') {
            this._clearPreview();
            this._paster.cancelPending();
        }
        if (['Toggle', 'ToggleSend'].includes(method) &&
            !['recording', 'transcribing', 'loading'].includes(this._state))
            this._startWindow = global.display.focus_window;
        const owner = this._attachedOwner;
        this._proxy[`${method}Remote`](...args, (_res, err) => {
            if (!err || this._proxy?.g_name_owner !== owner)
                return;
            const message = {
                Toggle: 'Could not start or stop recording.',
                ToggleSend: 'Could not start or send the dictation.',
                Repaste: 'Could not paste the last dictation.',
                Cancel: 'Could not cancel recording.',
            }[method] ?? err.message;
            this._warn(message, err);
        });
    }

    hold(pressed) {
        if (pressed === this._holdDown || !this._canControl())
            return;
        this._holdDown = pressed;
        if (pressed && !['recording', 'transcribing', 'loading'].includes(this._state))
            this._startWindow = global.display.focus_window;
        const proxy = this._proxy;
        const owner = this._attachedOwner;
        // The daemon authenticates asynchronously. Preserve the order of quick taps.
        this._holdQueue = this._holdQueue.then(async () => {
            if (proxy.g_name_owner !== owner)
                return;
            try {
                await proxy.HoldAsync(pressed);
            } catch (error) {
                if (this._proxy === proxy)
                    this._warn('Hold to talk failed. Check the microphone in the top bar.', error);
            }
        });
    }

    fixLast() {
        if (this._canControl())
            fixLast(this._proxy, message => this._warn(message));
    }

    _callAfterFocus(method) {
        if (this._delayId)
            GLib.source_remove(this._delayId);
        this._delayId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, FOCUS_DELAY_MS, () => {
            this._delayId = 0;
            this.call(method);
            return GLib.SOURCE_REMOVE;
        });
    }

    // The service appeared (or went away).
    _connect() {
        closeFixDialog(); // dialog snapshots belong to the previous service connection
        this._attachedOwner = null;
        this._holdDown = false;
        const owner = this._proxy?.g_name_owner;
        if (!owner) {
            this._mRecent.menu.removeAll();
            this._mRetry.visible = false;
            this._mDiscardRetry.visible = false;
            this._setState('offline', '');
            return;
        }
        // Status is public. Don't show Ready until the privileged handshake succeeds.
        this._setState('connecting', '');
        this._proxy.AttachRemote((_result, err) => {
            if (owner !== this._proxy?.g_name_owner || this._state !== 'connecting')
                return;
            if (err) {
                this._setState('error', 'Could not connect to voicer. Try reconnecting.');
                this._warn('Could not connect to voicer. Try reconnecting from the top bar.', err);
                return;
            }
            this._attachedOwner = owner;
            this._sync.connected();
            this._fetchFeatures();
            this._proxy.StatusRemote(([state, msg] = [], statusErr) => {
                if (owner !== this._proxy?.g_name_owner || this._state !== 'connecting')
                    return;
                if (statusErr)
                    this._setState('error', 'Could not read the recording status.');
                else
                    this._setState(state, msg);
            });
        });
    }

    // Whether the VAD loaded; checked on connect and after every model load.
    _fetchFeatures() {
        this._proxy?.FeaturesRemote(([features] = [{}], err) => {
            if (err)
                return;
            const vad = features.vad;
            this._vad = Boolean(vad instanceof GLib.Variant ? vad.deepUnpack() : vad);
            const fixed = features.fixed_language;
            this._fixedLanguage = fixed === undefined || Boolean(fixed instanceof GLib.Variant ? fixed.deepUnpack() : fixed);
            this._refreshLanguage();
            this._render();
        });
    }

    // Paste while I speak is on and can run: the top bar marks the recording with ∞.
    get _streamOn() {
        return this._vad && !this._holdDown && !this._settings.get_boolean('live-preview') &&
            this._settings.get_boolean('paste-while-speaking');
    }

    _clearPreview() {
        this._preview?.destroy();
        this._preview = null;
    }

    _showPreview(draft) {
        if (!draft || this._state !== 'recording' || this.menu.isOpen ||
            !this._settings.get_boolean('live-preview') || Main.sessionMode.isLocked)
            return;
        if (!this._preview) {
            const label = new St.Label({
                style_class: 'vr-preview', reactive: false, can_focus: false,
            });
            label.clutter_text.set_line_wrap(true);
            label.clutter_text.set_line_wrap_mode(Pango.WrapMode.WORD_CHAR);
            label.clutter_text.set_ellipsize(Pango.EllipsizeMode.NONE);
            // A non-reactive child, not tracked chrome: clicks pass to the app.
            Main.uiGroup.add_child(label);
            this._preview = label;
        }
        // Plain text only. Position on the panel's monitor, never near the caret.
        const monitor = Main.layoutManager.primaryMonitor;
        const scale = St.ThemeContext.get_for_stage(global.stage).scale_factor;
        const width = Math.min(440 * scale, monitor.width - 32 * scale);
        const [x, y] = this.get_transformed_position();
        const left = Math.max(monitor.x + 12 * scale,
            Math.min(x + (this.width - width) / 2, monitor.x + monitor.width - width - 12 * scale));
        this._preview.width = width;
        this._preview.text = draft.replace(/\s+/gu, ' ').trim();
        const bottom = Math.max(y + this.height, monitor.y + Main.panel.height);
        this._preview.set_position(Math.round(left), Math.round(bottom + 8 * scale));
    }

    _setState(state, msg) {
        if (state !== 'recording')
            this._clearPreview();
        const prev = this._state;
        this._state = STATES.includes(state) ? state : 'error';
        if (prev === 'loading' && this._state !== 'loading')
            this._fetchFeatures();
        if (this._state === 'recording' && prev !== 'recording') {
            this._paster.trackOrigin(this._startWindow === undefined
                ? global.display.focus_window : this._startWindow);
            this._startWindow = undefined;
            this._escape.arm();
        } else if (!['recording', 'transcribing'].includes(this._state)) {
            this._startWindow = undefined;
            this._escape.disarm();
        }
        this._msg = msg ?? '';
        // While recording the service only changes the message (text held for the original
        // window); the clock and the level bars keep running.
        if (!(prev === 'recording' && this._state === 'recording')) {
            this._since = Date.now();
            this._levels.fill(0);
        }
        const animated = ['recording', 'transcribing', 'done'].includes(this._state);
        if (animated && !this._tickId)
            this._tickId = GLib.timeout_add(GLib.PRIORITY_DEFAULT, TICK_MS, () => this._tick());
        else if (!animated)
            this._stopTick();
        this._render();
        if (this.menu.isOpen)
            this._refreshMenu();
    }

    _tick() {
        if (this._state === 'done' && Date.now() - this._since > DONE_MS) {
            this._tickId = 0;
            this._state = 'ready';
            this._render();
            return GLib.SOURCE_REMOVE;
        }
        if (this._state === 'recording' && !this._levelPending) {
            this._levelPending = true;
            this._proxy.LevelRemote(([level] = [0], err) => {
                this._levelPending = false;
                if (!err) { // scroll the wave: newest sample enters on the right
                    this._levels.shift();
                    this._levels.push(level);
                }
            });
        }
        this._render();
        return GLib.SOURCE_CONTINUE;
    }

    _stopTick() {
        if (this._tickId) {
            GLib.source_remove(this._tickId);
            this._tickId = 0;
        }
    }

    _render() {
        for (const s of STATES)
            this.remove_style_class_name(`vr-${s}`);
        this.add_style_class_name(`vr-${this._state}`);

        const secs = (Date.now() - this._since) / 1000;
        const icons = {
            done: 'object-select-symbolic',
            error: 'dialog-warning-symbolic',
            offline: 'microphone-disabled-symbolic',
        };
        this._icon.icon_name = icons[this._state] ?? 'audio-input-microphone-symbolic';

        this._wave.visible = ['recording', 'transcribing'].includes(this._state);
        if (this._state === 'transcribing') { // travelling sine wave, left to right
            const w = (2 * Math.PI * secs) / SWEEP_PERIOD_S;
            this._bars.forEach((_b, i) => {
                this._levels[i] = 0.5 + 0.5 * Math.sin(w - i * SWEEP_PHASE);
            });
        }
        this._bars.forEach((bar, i) => {
            const px = Math.round(BAR_MIN_PX + this._levels[i] * (BAR_MAX_PX - BAR_MIN_PX));
            bar.set_style(`height: ${px}px;`);
        });

        let text = '';
        if (this._state === 'recording') {
            const clock = `${Math.floor(secs / 60)}:${String(Math.floor(secs % 60)).padStart(2, '0')}`;
            text = this._streamOn ? `∞ ${clock}` : clock;
            if (this._msg)
                text += ' · waiting';
        }
        else if (this._state === 'transcribing' && secs >= COUNTER_AFTER_S)
            text = `${Math.floor(secs / 60)}:${String(Math.floor(secs % 60)).padStart(2, '0')}`;
        else if (this._state === 'done')
            text = this._msg;
        this._label.text = text;
        this._label.visible = text !== '';
    }

    // Menu: GNOME's usual pattern. Every item is created once in _createMenu (GNOME won't open
    // an empty menu, and recreating items while the menu opens is fragile); _refreshMenu only
    // updates labels, visibility and the input list each time the menu opens.
    _createMenu() {
        this._mStatus = new PopupMenu.PopupMenuItem('', {reactive: false});
        this._mError = new PopupMenu.PopupMenuItem('', {reactive: false});
        this._mStart = new PopupMenu.PopupMenuItem('Start voicer service');
        this._mStart.connect('activate', () => {
            if (this._proxy?.g_name_owner)
                this._connect();
            else
                GLib.spawn_command_line_async('systemctl --user start voicer');
        });
        for (const item of [this._mStatus, this._mError, this._mStart])
            this.menu.addMenuItem(item);

        // Everything below only makes sense while the service runs.
        this._mOnline = new PopupMenu.PopupMenuSection();
        this.menu.addMenuItem(this._mOnline);
        const on = this._mOnline;

        this._mPrimary = new PopupMenu.PopupImageMenuItem('', 'media-record-symbolic');
        this._mPrimary.add_style_class_name('vr-primary');
        this._mPrimary.connect('activate', () => this._callAfterFocus('Toggle'));
        // While recording, all three ways to end it, each with its key: the menu teaches them.
        // Paper plane, the usual send symbol (Adwaita has none; ours is symbolic, so it takes
        // the menu's text colour).
        const plane = new Gio.FileIcon({file: this._ext.dir.get_child('icons/voicer-send-symbolic.svg')});
        this._mSend = new PopupMenu.PopupImageMenuItem('Stop and send', plane);
        this._mSend.connect('activate', () => this._callAfterFocus('ToggleSend'));
        this._mCancel = new PopupMenu.PopupImageMenuItem('Cancel', 'process-stop-symbolic');
        this._mCancel.connect('activate', () => this.call('Cancel'));
        // Three groups in workflow order: record, correct, configure.
        // Record: start/stop, cancel, and the microphone it records from (the first thing to
        // check when nothing is heard).
        on.addMenuItem(this._mPrimary);
        on.addMenuItem(this._mSend);
        on.addMenuItem(this._mCancel);
        this._mInput = new PopupMenu.PopupSubMenuMenuItem('Input', true);
        this._mInput.icon.icon_name = 'audio-input-microphone-symbolic';
        on.addMenuItem(this._mInput);
        this._mLanguage = new PopupMenu.PopupSubMenuMenuItem('Language');
        this._mLanguageOptions = new Map();
        for (const [value, label] of LANGUAGE_CHOICES) {
            const item = this._mLanguage.menu.addAction(label, () =>
                this._settings.set_string('language-mode', value));
            this._mLanguageOptions.set(value, item);
        }
        this._mLanguage.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        this._mLanguage.menu.addMenuItem(new PopupMenu.PopupMenuItem(
            'Applies to the next recording', {reactive: false}));
        on.addMenuItem(this._mLanguage);
        on.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        // Correct: the last dictation and the words voicer gets wrong.
        this._mRepaste = on.addAction('Paste last dictation again', () => this._callAfterFocus('Repaste'));
        this._mRecent = new PopupMenu.PopupSubMenuMenuItem('Recent dictations');
        on.addMenuItem(this._mRecent);
        this._mFix = on.addAction('Fix last dictation…', () => this.fixLast());
        this._mRetry = on.addAction('Retry failed transcription', () => this.call('Retry'));
        this._mDiscardRetry = on.addAction('Discard failed recording', () => this.call('DiscardRetry'));
        this._mRetry.visible = false;
        this._mDiscardRetry.visible = false;
        on.addAction('Edit dictionary…', () => editDictionary(this._proxy));
        on.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());

        // Configure.
        on.addAction('Preferences…', () => this._ext.openPreferences());
        // The top bar's ∞ follows the paste-while-speaking setting.
        this._settings.connectObject('changed::paste-while-speaking', () => this._render(), this);
        this._settings.connectObject('changed::language-mode', () => this._refreshLanguage(), this);
        this._refreshLanguage();
        this._settings.connectObject('changed', (_settings, key) => {
            if (key.startsWith('hotkey-') && this.menu.isOpen)
                this._showShortcuts();
        }, this);
    }

    _refreshMenu() {
        const online = this._online();
        const header = LABELS[this._state];
        this._mStatus.label.text = header;
        this._mError.visible = ['error', 'recording'].includes(this._state) && this._msg !== '';
        this._mError.label.text = this._state === 'recording' && this._msg === 'Text waiting for the original window'
            ? 'Text is waiting for the window where you started. Switch back to paste it.'
            : this._msg.slice(0, 80);
        this._mStart.label.text = this._proxy?.g_name_owner ? 'Reconnect' : 'Start voicer service';
        this._mStart.visible = !online && this._state !== 'connecting';
        this._mOnline.actor.visible = online;
        if (!online)
            return;

        // Header: "Ready · GPU · about 21 min saved today". Info is "model · GPU": only GPU/CPU
        // is kept (the model is in Preferences). Today's words only once there are some.
        const parts = {device: '', today: ''};
        const showHeader = () => {
            if (this._online() && LABELS[this._state] === header)
                this._mStatus.label.text = [header, parts.device, parts.today].filter(Boolean).join(' · ');
        };
        this._proxy.InfoRemote(([info] = [], err) => {
            parts.device = !err && info ? info.split(' · ').at(-1) : '';
            showHeader();
        });
        this._proxy.StatsRemote(([days] = [[]], err) => {
            const today = err ? undefined : Stats.byDay(days).get(Stats.dayKey());
            // Only the payoff; the word count is in Preferences.
            parts.today = today?.words > 0 ? `${Stats.savedTime(today)} saved today` : '';
            showHeader();
        });

        const recording = this._state === 'recording';
        this._mPrimary.label.text = recording ? 'Stop and paste' : 'Start recording';
        this._mPrimary.setIcon(recording ? 'media-playback-stop-symbolic' : 'media-record-symbolic');
        this._mSend.visible = recording;
        this._mCancel.visible = recording;
        this._refreshRecovery();
        this._showShortcuts();

        this._refreshInputs();
    }

    _refreshLanguage() {
        this._mLanguage.setSensitive(this._fixedLanguage);
        if (!this._fixedLanguage) {
            this._mLanguage.label.text = 'Language: Automatic (Parakeet)';
            return;
        }
        const selected = this._settings.get_string('language-mode');
        const label = LANGUAGE_CHOICES.find(([value]) => value === selected)?.[1] ?? 'English';
        this._mLanguage.label.text = `Language: ${label}`;
        for (const [value, item] of this._mLanguageOptions) {
            item.setOrnament(value === selected ? PopupMenu.Ornament.DOT : PopupMenu.Ornament.NONE);
            item.accessible_name = `${item.label.text}${value === selected ? ', selected' : ''}`;
        }
    }

    _refreshRecovery() {
        const proxy = this._proxy;
        const owner = proxy.g_name_owner;
        proxy.RecentDictationsRemote(([entries] = [[]], err) => {
            if (this._proxy !== proxy || proxy.g_name_owner !== owner)
                return;
            const menu = this._mRecent.menu;
            if (err || entries.length === 0) {
                menu.removeAll();
                menu.addMenuItem(new PopupMenu.PopupMenuItem(
                    err ? 'Could not load recent dictations' : 'No dictations yet', {reactive: false}));
                return;
            }
            // An older service has no SpokenDictations: the menu then simply has no "As spoken" lines.
            proxy.SpokenDictationsRemote(([pairs] = [[]], spokenErr) => {
                if (this._proxy !== proxy || proxy.g_name_owner !== owner)
                    return;
                this._showRecent(entries, new Map(spokenErr ? [] : pairs));
            });
        });
        proxy.RetryAvailableRemote(([available] = [false], err) => {
            if (this._proxy !== proxy || proxy.g_name_owner !== owner)
                return;
            const busy = ['loading', 'recording', 'transcribing'].includes(this._state);
            this._mRetry.visible = !err && available;
            this._mDiscardRetry.visible = !err && available;
            this._mRetry.setSensitive(!busy);
            this._mDiscardRetry.setSensitive(!busy);
        });
    }

    // Each recent dictation copies its pasted text. When cleanup removed fillers or applied a spoken
    // correction, an indented "As spoken" line below it copies the text before that cleanup.
    _showRecent(entries, spoken) {
        const menu = this._mRecent.menu;
        menu.removeAll();
        const preview = (text, max) => {
            const chars = Array.from(text);
            return chars.length > max ? `${chars.slice(0, max).join('')}…` : text;
        };
        const copy = (text, message) => {
            this._paster.copy(text);
            Main.notify('voicer', message);
        };
        for (const [id, text] of entries.slice(0, 3)) {
            const item = menu.addAction(preview(text, 64),
                () => copy(text, 'Dictation copied. Paste it into the window you want.'));
            item.accessible_name = `Copy dictation: ${text}`;
            const original = spoken.get(id);
            if (!original || original === text)
                continue;
            const asSpoken = menu.addAction(`As spoken: ${preview(original, 52)}`,
                () => copy(original, 'Copied as spoken. Paste it into the window you want.'));
            asSpoken.label.add_style_class_name('vr-spoken');
            asSpoken.accessible_name = `Copy as spoken: ${original}`;
        }
        menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        menu.addMenuItem(new PopupMenu.PopupMenuItem('Memory only · cleared on restart', {reactive: false}));
    }

    // Each action with a hotkey shows it right-aligned and dimmed, like GNOME's app menus: the
    // first key set in Preferences (the user decides by their order). No key, no label.
    _showShortcuts() {
        const first = key => this._settings.get_strv(key)[0] ?? '';
        for (const [item, accel] of [
            [this._mPrimary, keyLabel(first('hotkey-toggle'))],
            [this._mSend, keyLabel(first('hotkey-send'))],
            [this._mCancel, 'Esc Esc'],
            [this._mRepaste, keyLabel(first('hotkey-repaste'))],
            [this._mFix, keyLabel(first('hotkey-fix'))],
        ]) {
            if (!item._voicerAccel) {
                item._voicerAccel = new St.Label({
                    style_class: 'vr-accel', x_expand: true,
                    x_align: Clutter.ActorAlign.END, y_align: Clutter.ActorAlign.CENTER,
                });
                item.add_child(item._voicerAccel);
            }
            item._voicerAccel.opacity = 140; // dimmed in either shell style
            item._voicerAccel.text = accel;
            item._voicerAccel.visible = accel !== '';
            // Screen readers announce the key with the action.
            item.accessible_name = accel ? `${item.label.text}, ${accel}` : item.label.text;
        }
    }

    _refreshInputs() {
        const current = this._mixer?.get_default_source();
        const name = current?.get_description();
        this._mInput.label.text = name ? `Input: ${name}` : 'Input';
        const sub = this._mInput.menu;
        sub.removeAll();
        const sources = (this._mixer?.get_sources() ?? []).filter(s => s.get_description());
        if (sources.length === 0) {
            sub.addMenuItem(new PopupMenu.PopupMenuItem('No inputs found', {reactive: false}));
            return;
        }
        for (const source of sources) {
            const item = sub.addAction(source.get_description(), () =>
                this._mixer?.set_default_source(source));
            item.setOrnament(source.get_id() === current?.get_id()
                ? PopupMenu.Ornament.CHECK : PopupMenu.Ornament.NONE);
        }
    }

    destroy() {
        this.hold(false);
        closeFixDialog();
        this._stopTick();
        if (this._delayId)
            GLib.source_remove(this._delayId);
        this._escape.destroy();
        this._paster.destroy();
        this._sync.destroy();
        this._settings.disconnectObject(this);
        this._settings = null;
        this._clearPreview();
        if (this._previewId)
            this._proxy.disconnectSignal(this._previewId);
        if (this._sigId)
            this._proxy.disconnectSignal(this._sigId);
        if (this._ownerId)
            this._proxy.disconnect(this._ownerId);
        this._proxy = null;
        this._mixer?.close();
        this._mixer = null;
        super.destroy();
    }
});
