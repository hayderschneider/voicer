// Preferences: all voicer settings. Runs in its own GTK process, not in GNOME Shell. Settings
// go into the extension's settings (the extension passes them on to the voicer service). The
// model store and the language list belong to the service: this window only shows them and
// asks the service to download or remove a model.
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';
import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

import * as Daemon from './daemon.js';
import {hotkeysPage} from './hotkeyEditor.js';
import {LANGUAGE_CHOICES, isParakeet} from './language.js';
import * as Stats from './stats.js';

const size = bytes => {
    const mb = bytes / 1e6;
    return mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${Math.round(mb)} MB`;
};
const title = name => name.replace(/\b\w/g, c => c.toUpperCase());

// A text row that saves on Enter (apply button); `parse` returns the value or null if invalid.
function entryRow(title, text, parse, save) {
    const row = new Adw.EntryRow({title, text, show_apply_button: true});
    row.connect('apply', () => {
        const value = parse(row.text);
        if (value === null) {
            row.add_css_class('error');
            return;
        }
        row.remove_css_class('error');
        save(value);
    });
    row.connect('changed', () => row.remove_css_class('error'));
    return row;
}

function switchRow(settings, key, title, subtitle = '') {
    const row = new Adw.SwitchRow({title, subtitle});
    settings.bind(key, row, 'active', Gio.SettingsBindFlags.DEFAULT);
    return row;
}

// A number row for an `i` or `d` setting, within the schema's range.
function spinRow(settings, key, title, subtitle, step, digits) {
    const range = settings.settings_schema.get_key(key).get_range().deepUnpack()[1].deepUnpack();
    const isInt = settings.settings_schema.get_key(key).get_value_type().dup_string() === 'i';
    const get = () => isInt ? settings.get_int(key) : settings.get_double(key);
    const row = Adw.SpinRow.new_with_range(range[0], range[1], step);
    row.set({title, subtitle, digits, value: get()});
    row.connect('notify::value', () => {
        if (isInt)
            settings.set_int(key, Math.round(row.value));
        else
            settings.set_double(key, Math.round(row.value * 10) / 10);
    });
    const id = settings.connect(`changed::${key}`, () => {
        if (row.value !== get())
            row.value = get();
    });
    row.connect('destroy', () => settings.disconnect(id));
    return row;
}

function group(page, title, description = '') {
    const g = new Adw.PreferencesGroup({title, description: GLib.markup_escape_text(description, -1)});
    page.add(g);
    return g;
}

const MODEL_SUBTITLE = 'Choose Whisper or Parakeet. Switching loads the selected model.';

export default class VoicerPreferences extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        window.set_default_size(640, 720);
        // The model store lives in the service; this window shows it and follows its signals.
        this._store = {dir: '', source: '', models: [], online: false};
        this._storeListeners = new Set();
        this._svc = Daemon.connect((proxy, error) => {
            if (error)
                return;
            const ids = [
                proxy.connectSignal('ModelsChanged', () => this._loadStore()),
                // "loading" tells a model switch in progress apart from one that failed.
                proxy.connectSignal('Changed', (_p, _s, [state]) => {
                    if (state === this._store.state)
                        return;
                    const loading = [state, this._store.state].includes('loading');
                    this._store.state = state;
                    if (loading)
                        this._notify({});
                }),
                proxy.connectSignal('DownloadProgress', (_p, _s, [name, done, total]) =>
                    this._notify({progress: [name, Number(done), Number(total)]})),
                proxy.connectSignal('DownloadFinished', (_p, _s, [name, err]) => {
                    if (err && err !== 'cancelled') {
                        const m = this._store.models.find(x => x.name === name);
                        window.add_toast(new Adw.Toast({title: `${m?.label ?? name}: ${err}`, timeout: 0}));
                    }
                }),
            ];
            const owner = proxy.connect('notify::g-name-owner', () => {
                this._loadStore();
                this._loadStats();
            });
            window.connect('destroy', () => {
                ids.forEach(id => proxy.disconnectSignal(id));
                proxy.disconnect(owner);
            });
            this._loadStore();
            this._loadStats();
        });
        window.add(this._general(settings, window));
        window.add(this._recognition(settings, window));
        window.add(hotkeysPage(settings, window));
    }

    // Words dictated per day from the service; `show(days)` gets [[day, words], ...] ([] when
    // offline). Each view registers itself here and is refreshed by `_loadStats`.
    _onStats(show) {
        this._statsViews ??= new Set();
        this._statsViews.add(show);
        show(this._statsDays ?? []);
        return () => this._statsViews.delete(show);
    }

    _loadStats() {
        this._svc?.StatsRemote(([days] = [[]], err) => {
            this._statsDays = err ? [] : days;
            this._statsViews?.forEach(show => show(this._statsDays));
        });
    }

    // Statistics are information, not a setting: a summary row at the end of General opens the
    // details as a subpage (like Manage models), so they don't get a tab of their own.
    _statisticsRow(window) {
        const row = new Adw.ActionRow({title: 'Words dictated', activatable: true});
        row.add_suffix(new Gtk.Image({icon_name: 'go-next-symbolic'}));
        row.connect('activated', () => window.push_subpage(this._statisticsPage(window)));
        const forget = this._onStats(days => {
            const today = Stats.byDay(days).get(Stats.dayKey());
            row.subtitle = `Today: ${Stats.describe(today)}`;
        });
        row.connect('destroy', forget);
        row.connect('map', () => this._loadStats());
        return row;
    }

    // Details: totals, the last 7 days as level bars (GNOME's pattern for comparing amounts,
    // no chart), and a way to forget them.
    _statisticsPage(window) {
        const page = new Adw.PreferencesPage();
        const valueRow = (title, before = null) => {
            const row = new Adw.ActionRow({title});
            const value = new Gtk.Label({css_classes: ['dim-label', 'numeric'], xalign: 1, width_chars: before ? 6 : -1});
            if (before)
                row.add_suffix(before);
            row.add_suffix(value);
            return {row, value};
        };

        const totals = group(page, 'Words dictated',
            `Counted on this computer, per day: only the number of words, never the text. ` +
            `Time saved is how long typing them would take at ${Stats.TYPING_WPM} words per minute, ` +
            'minus the time you spent dictating them.');
        const today = valueRow('Today');
        const week = valueRow('Last 7 days');
        const all = valueRow('All time');
        for (const r of [today, week, all])
            totals.add(r.row);

        const recent = group(page, 'Per day');
        const dayRows = Array.from({length: 7}, () => {
            const bar = new Gtk.LevelBar({valign: Gtk.Align.CENTER, width_request: 160, min_value: 0, max_value: 1});
            // Plain bars: the default offsets would colour low days as a warning.
            for (const name of ['low', 'high', 'full'])
                bar.remove_offset_value(name);
            const r = valueRow('', bar);
            recent.add(r.row);
            return {...r, bar};
        });

        const clear = new Adw.ButtonRow({title: 'Clear statistics…'});
        clear.add_css_class('destructive-action');
        clear.connect('activated', () => {
            const dialog = new Adw.AlertDialog({
                heading: 'Clear statistics?',
                body: 'All word counts are deleted. This can\'t be undone.',
            });
            dialog.add_response('cancel', 'Cancel');
            dialog.add_response('clear', 'Clear');
            dialog.set_response_appearance('clear', Adw.ResponseAppearance.DESTRUCTIVE);
            dialog.choose(window, null, (d, res) => {
                if (d.choose_finish(res) === 'clear')
                    this._svc?.ClearStatsRemote((_r, e) => e
                        ? window.add_toast(new Adw.Toast({title: `Can't clear: ${e.message}`}))
                        : this._loadStats());
            });
        });
        group(page, '').add(clear);

        const show = days => {
            const perDay = Stats.byDay(days);
            const last7 = dayRows.map((_, i) => perDay.get(Stats.dayKey(i)) ?? {words: 0, secs: 0});
            today.value.label = Stats.describe(last7[0]);
            week.value.label = Stats.describe(Stats.total(last7));
            // Today and the 6 days before it.
            week.row.subtitle = `Since ${GLib.DateTime.new_now_local().add_days(-6).format('%e %b').trim()}`;
            all.value.label = Stats.describe(Stats.total([...perDay.values()]));
            all.row.subtitle = days.length ? `Since ${GLib.DateTime.new_from_iso8601(`${days[0][0]}T00:00:00`, GLib.TimeZone.new_local())?.format('%e %b %Y').trim() ?? days[0][0]}` : '';
            const max = Math.max(1, ...last7.map(d => d.words));
            dayRows.forEach((r, i) => {
                const date = GLib.DateTime.new_now_local().add_days(-i);
                r.row.title = i === 0 ? 'Today' : i === 1 ? 'Yesterday' : date.format('%a %e %b').replace(/\s+/g, ' ');
                r.value.label = last7[i].words.toLocaleString();
                r.bar.value = last7[i].words / max;
            });
            clear.sensitive = days.length > 0;
        };
        const forget = this._onStats(show);
        this._loadStats();
        const view = new Adw.ToolbarView({content: page});
        view.add_top_bar(new Adw.HeaderBar());
        const nav = new Adw.NavigationPage({title: 'Statistics', child: view});
        nav.connect('hidden', forget); // popped: a new page is built on every visit
        return nav;
    }

    _general(settings, window) {
        const page = new Adw.PreferencesPage({title: 'General', icon_name: 'emblem-system-symbolic'});

        // A switch with its own settings underneath: they only open while it's on.
        const expander = (key, title, subtitle, rows) => {
            const row = new Adw.ExpanderRow({title, subtitle, show_enable_switch: true});
            settings.bind(key, row, 'enable-expansion', Gio.SettingsBindFlags.DEFAULT);
            for (const r of rows)
                row.add_row(r);
            // Open while on, so its settings show without an extra click.
            const sync = () => {
                row.expanded = settings.get_boolean(key);
            };
            const id = settings.connect(`changed::${key}`, sync);
            row.connect('destroy', () => settings.disconnect(id));
            sync();
            return row;
        };

        const recording = group(page, 'Recording');
        recording.add(expander('live-preview', 'Preview before pasting',
            'See a draft below the microphone. Only the final text is pasted when recording stops.', [
                spinRow(settings, 'processing-interval-secs', 'Preview interval',
                    'Seconds between updates, at least 0.75. Shared with live paste.', 0.5, 1),
                spinRow(settings, 'session-end-secs', 'End of a session',
                    'Seconds of silence before stopping, except when holding the talk key', 1, 0),
            ]));
        const paste = expander('paste-while-speaking', 'Paste while I speak',
            'Text appears at pauses; switching away holds it until you return or finish', [
                spinRow(settings, 'chunk-pause-secs', 'Pause that pastes',
                    'Seconds of silence that end a chunk. Recognizing and pasting it takes a moment longer', 0.1, 1),
                spinRow(settings, 'session-end-secs', 'End of a session',
                    'Seconds without speech that end the recording', 1, 0),
                spinRow(settings, 'processing-interval-secs', 'Processing interval',
                    'Minimum seconds between updates. Voicer slows updates if recognition falls behind.', 0.5, 1),
            ]);
        settings.bind('live-preview', paste, 'sensitive',
            Gio.SettingsBindFlags.GET | Gio.SettingsBindFlags.INVERT_BOOLEAN);
        recording.add(paste);
        // Auto-stop is the fallback when paste while I speak is off (that has its own pauses).
        const autoStop = expander('auto-stop', 'Stop after silence',
            'When both preview and live paste are off', [
                spinRow(settings, 'auto-stop-secs', 'Silence that stops',
                    'Seconds of silence once you have spoken', 0.5, 1),
            ]);
        const syncStop = () => {
            autoStop.sensitive = !settings.get_boolean('live-preview') && !settings.get_boolean('paste-while-speaking');
        };
        const pasteId = settings.connect('changed::paste-while-speaking', syncStop);
        const previewId = settings.connect('changed::live-preview', syncStop);
        autoStop.connect('destroy', () => {
            settings.disconnect(pasteId);
            settings.disconnect(previewId);
        });
        syncStop();
        recording.add(autoStop);
        recording.add(switchRow(settings, 'pause-media', 'Pause music while recording'));
        // Applies in both modes, so it stands apart from the mode switches above: under the open
        // "Stop after silence" it would read as one of its settings.
        group(page, '').add(spinRow(settings, 'max-secs', 'Time limit',
            'Longest recording in seconds, in either mode (counted from the last pause with paste ' +
            'while I speak). Longer ones are copied, not pasted', 30, 0));

        group(page, 'Pasting').add(switchRow(settings, 'paste-origin', 'Return to the original window',
            'Paste where the recording started, even after switching windows'));

        group(page, 'Statistics').add(this._statisticsRow(window));
        return page;
    }

    // Ask the service for the model store, then tell every open view.
    _loadStore() {
        if (!this._svc?.g_name_owner) {
            this._store = {dir: '', source: '', models: [], online: false};
            this._notify({});
            return;
        }
        this._svc.ModelsRemote(([dir, source, models] = [], err) => {
            if (err)
                return;
            this._store = {dir, source, online: true, state: this._store.state, models: models.map(m => Object.fromEntries(
                Object.entries(m).map(([k, v]) => [k, v instanceof GLib.Variant ? v.deepUnpack() : v])))};
            this._notify({});
        });
        this._svc.StatusRemote(([state] = [], err) => {
            if (err || !state || state === this._store.state)
                return;
            this._store.state = state;
            this._notify({});
        });
    }

    // The model whose controls apply: the one the service has loaded. After a failed switch that
    // is still the previous model. Offline, or before anything is loaded, it is the selected one.
    _activeModel(settings) {
        const active = this._store.online ? this._store.models.find(m => m.active)?.name : undefined;
        return active || settings.get_string('model');
    }

    // Views register a listener and get {} (store changed) or {progress: [name, done, total]}.
    _listen(widget, fn) {
        this._storeListeners.add(fn);
        widget.connect('destroy', () => this._storeListeners.delete(fn));
        fn({});
    }

    _notify(event) {
        for (const fn of this._storeListeners)
            fn(event);
    }

    _recognition(settings, window) {
        const page = new Adw.PreferencesPage({title: 'Recognition', icon_name: 'audio-input-microphone-symbolic'});
        const speech = group(page, 'Speech');
        speech.add(this._language(settings));

        // Choosing a model: only downloaded ones. Getting or removing models is a separate page
        // ("Manage models"), so nothing here starts a download.
        const modelRow = new Adw.ComboRow({
            title: 'Model',
            subtitle: MODEL_SUBTITLE,
        });
        const manage = new Adw.ActionRow({title: 'Manage models', activatable: true});
        manage.add_suffix(new Gtk.Image({icon_name: 'go-next-symbolic'}));
        speech.add(modelRow);
        speech.add(manage);

        const combo = {choices: [], updating: false};
        const refresh = () => {
            const {models, online} = this._store;
            const current = settings.get_string('model');
            const active = this._activeModel(settings);
            const label = name => models.find(m => m.name === name)?.label ?? name;
            modelRow.subtitle = active === current ? MODEL_SUBTITLE
                : this._store.state === 'loading' ? `Loading ${label(current)}…`
                    : `${label(current)} could not be loaded. Still using ${label(active)}; ` +
                      'the settings below apply to it.';
            const choices = models.filter(m => m.state === 'downloaded').map(m => [m.name, m.label]);
            if (!choices.some(([name]) => name === current))
                choices.unshift([current, models.find(m => m.name === current)?.label ?? current]);
            const changed = choices.length !== combo.choices.length || choices.some(([id, label], i) =>
                combo.choices[i]?.[0] !== id || combo.choices[i]?.[1] !== label);
            combo.choices = choices;
            combo.updating = true;
            // Keep the Gtk selection model alive during its notify::selected callback.
            if (changed)
                modelRow.model = Gtk.StringList.new(choices.map(([, label]) => label));
            const selected = choices.findIndex(([name]) => name === current);
            if (modelRow.selected !== selected)
                modelRow.selected = selected;
            combo.updating = false;
            manage.sensitive = online;
            const more = models.filter(m => m.state !== 'downloaded').length;
            manage.subtitle = !online ? 'Needs the voicer service running'
                : models.some(m => m.state === 'downloading') ? 'A download is running'
                    : `${more} more available to download`;
        };
        modelRow.connect('notify::selected', () => {
            const choice = combo.choices[modelRow.selected];
            if (!combo.updating && choice)
                settings.set_string('model', choice[0]);
        });
        const changedId = settings.connect('changed::model', refresh);
        modelRow.connect('destroy', () => settings.disconnect(changedId));
        this._listen(modelRow, ev => {
            if (!ev.progress)
                refresh();
        });
        manage.connect('activated', () => window.push_subpage(this._modelsPage(window)));

        // Languages: a row showing the choice, opening a searchable list (Whisper's own list,
        // from the service).
        const langRow = new Adw.ActionRow({title: 'Auto languages', activatable: true});
        langRow.add_suffix(new Gtk.Image({icon_name: 'go-next-symbolic'}));
        speech.add(langRow);
        const langs = {all: []};
        const showLangs = () => {
            const chosen = settings.get_strv('languages');
            const name = code => langs.all.find(([c]) => c === code)?.[1] ?? code;
            langRow.subtitle = chosen.length ? chosen.map(name).join(', ')
                : 'Any: detected from what you say';
            langRow.sensitive = this._store.online && settings.get_string('language-mode') === 'auto';
            if (isParakeet(this._activeModel(settings))) {
                langRow.subtitle = 'Whisper only. Parakeet detects its 25 supported languages automatically.';
                langRow.sensitive = false;
            }
        };
        const langId = settings.connect('changed::languages', showLangs);
        const modeId = settings.connect('changed::language-mode', showLangs);
        const modelId = settings.connect('changed::model', showLangs);
        langRow.connect('destroy', () => {
            settings.disconnect(langId);
            settings.disconnect(modeId);
            settings.disconnect(modelId);
        });
        this._listen(langRow, ev => {
            if (ev.progress)
                return;
            if (!this._store.online || langs.all.length)
                return showLangs();
            this._svc.LanguagesRemote(([all] = [[]], err) => {
                if (err)
                    return;
                langs.all = all.map(([code, name]) => [code, title(name)])
                    .sort((a, b) => a[1].localeCompare(b[1]));
                showLangs();
            });
        });
        langRow.connect('activated', () => window.push_subpage(this._languagesPage(settings, langs.all)));

        const vocabulary = entryRow('Vocabulary hint: names, product terms',
            settings.get_string('prompt'), text => text.trim(),
            text => settings.set_string('prompt', text));
        const vocabularyState = () => {
            vocabulary.sensitive = !isParakeet(this._activeModel(settings));
            vocabulary.title = vocabulary.sensitive ? 'Vocabulary hint: names, product terms' : 'Vocabulary hint (Whisper only)';
        };
        const vocabularyId = settings.connect('changed::model', vocabularyState);
        vocabulary.connect('destroy', () => settings.disconnect(vocabularyId));
        this._listen(vocabulary, ev => {
            if (!ev.progress)
                vocabularyState();
        });
        speech.add(vocabulary);

        // Changes the transcript, like the dictionary and the vocabulary hint.
        speech.add(switchRow(settings, 'corrections', 'Remove fillers and fix spoken corrections',
            'Removes hesitations and short repeated starts; "the app, sorry, the repository" becomes "the repository". ' +
            'Recent dictations keep the text as spoken'));
        const cleanupChoices = [['auto', 'Auto'], ['en', 'English'], ['de', 'German']];
        const cleanup = new Adw.ComboRow({
            title: 'Cleanup language',
            model: Gtk.StringList.new(cleanupChoices.map(([, label]) => label)),
        });
        const refreshCleanup = () => {
            const mode = settings.get_string('cleanup-language');
            cleanup.selected = cleanupChoices.findIndex(([value]) => value === mode);
            cleanup.sensitive = settings.get_boolean('corrections');
            cleanup.subtitle = mode === 'auto'
                ? 'Uses the detected language when available. Short or mixed dictations may keep “um”.'
                : mode === 'en' ? 'Removes English “um”, including in short dictations. Applies to the next recording.'
                    : 'Keeps German “um” and removes “äh” and “ähm”. Applies to the next recording.';
        };
        refreshCleanup();
        cleanup.connect('notify::selected', () => {
            const choice = cleanupChoices[cleanup.selected];
            if (choice && settings.get_string('cleanup-language') !== choice[0])
                settings.set_string('cleanup-language', choice[0]);
        });
        const cleanupId = settings.connect('changed::cleanup-language', refreshCleanup);
        const correctionsId = settings.connect('changed::corrections', refreshCleanup);
        cleanup.connect('destroy', () => {
            settings.disconnect(cleanupId);
            settings.disconnect(correctionsId);
        });
        speech.add(cleanup);

        const advanced = group(page, 'Advanced');
        const minutes = [-1, 0, 5, 15, 60];
        const idle = new Adw.ComboRow({
            title: 'Unload idle model',
            subtitle: 'Free memory between dictations. The next transcription may take longer.',
            model: Gtk.StringList.new(['Never', 'Immediately', 'After 5 minutes', 'After 15 minutes', 'After 1 hour']),
        });
        const syncIdle = () => {
            idle.selected = Math.max(0, minutes.indexOf(settings.get_int('unload-minutes')));
        };
        syncIdle();
        const idleId = settings.connect('changed::unload-minutes', syncIdle);
        idle.connect('destroy', () => settings.disconnect(idleId));
        idle.connect('notify::selected', () => {
            const value = minutes[idle.selected];
            if (value !== undefined && value !== settings.get_int('unload-minutes'))
                settings.set_int('unload-minutes', value);
        });
        advanced.add(idle);
        advanced.add(switchRow(settings, 'gpu', 'Use the GPU',
            'Vulkan; much faster. Only has an effect in a GPU build. Reloads the model'));
        advanced.add(spinRow(settings, 'threads', 'CPU threads', 'Usually the number of physical cores', 1, 0));
        return page;
    }

    _language(settings) {
        const row = new Adw.ComboRow({
            title: 'Language',
            model: Gtk.StringList.new(LANGUAGE_CHOICES.map(([, label]) => label)),
        });
        let updating = false;
        const refresh = () => {
            updating = true;
            const mode = settings.get_string('language-mode');
            const parakeet = isParakeet(this._activeModel(settings));
            row.sensitive = !parakeet;
            row.selected = LANGUAGE_CHOICES.findIndex(([value]) => value === (parakeet ? 'auto' : mode));
            row.subtitle = parakeet ? 'Parakeet detects its 25 supported languages automatically.' : mode === 'auto'
                ? 'Detects among Auto languages. Applies to the next recording.'
                : 'Skips language detection. Applies to the next recording.';
            updating = false;
        };
        refresh();
        row.connect('notify::selected', () => {
            const choice = LANGUAGE_CHOICES[row.selected];
            if (!updating && choice)
                settings.set_string('language-mode', choice[0]);
        });
        const id = settings.connect('changed::language-mode', refresh);
        const modelId = settings.connect('changed::model', refresh);
        row.connect('destroy', () => { settings.disconnect(id); settings.disconnect(modelId); });
        this._listen(row, ev => {
            if (!ev.progress)
                refresh();
        });
        return row;
    }

    // Languages: Whisper picks among the checked ones (more reliable than among all ~100);
    // none checked = any. Search by name or code.
    _languagesPage(settings, all) {
        const page = new Adw.PreferencesPage();
        const box = group(page, '', 'Whisper detects which of the checked languages you speak, ' +
            'per dictation. Fewer languages make detection more reliable. None checked: any language.');
        const search = new Gtk.SearchEntry({placeholder_text: 'Search languages', margin_bottom: 12});
        box.add(search);
        const list = new Gtk.ListBox({selection_mode: Gtk.SelectionMode.NONE, css_classes: ['boxed-list']});
        box.add(list);

        const chosen = () => new Set(settings.get_strv('languages'));
        const rows = all.map(([code, name]) => {
            const check = new Gtk.CheckButton({active: chosen().has(code), valign: Gtk.Align.CENTER});
            const row = new Adw.ActionRow({title: name, subtitle: code, activatable_widget: check});
            row.add_prefix(check);
            check.connect('toggled', () => {
                const set = chosen();
                if (check.active)
                    set.add(code);
                else
                    set.delete(code);
                settings.set_strv('languages', all.map(([c]) => c).filter(c => set.has(c)));
            });
            list.append(row);
            return [row, `${name} ${code}`.toLowerCase()];
        });
        // Languages checked when the page opened first, then alphabetical. Not re-sorted on
        // click, so rows don't jump away under the pointer.
        const initial = chosen();
        list.set_sort_func((a, b) => {
            const set = initial;
            const ca = set.has(a.subtitle), cb = set.has(b.subtitle);
            return ca === cb ? a.title.localeCompare(b.title) : ca ? -1 : 1;
        });
        search.connect('search-changed', () => {
            const q = search.text.trim().toLowerCase();
            for (const [row, key] of rows)
                row.visible = key.includes(q);
        });
        const view = new Adw.ToolbarView({content: page});
        view.add_top_bar(new Adw.HeaderBar());
        return new Adw.NavigationPage({title: 'Auto languages', child: view});
    }

    // "Manage models": the service's model store. Every offered model with its size and state;
    // download (in the service, in the background, with progress) or remove. A finished
    // download is not selected automatically: that's the Model row's job.
    _modelsPage(window) {
        const page = new Adw.PreferencesPage();
        const about = group(page, '');
        const list = group(page, 'Models', 'Large v3 Turbo is best for German and English; Small ' +
            'and Base are faster but weaker. Parakeet v3 is fast and supports 25 European languages. ' +
            'Choose the one to use on the Recognition page.');
        const rows = new Map();
        this._listen(list, ev => {
            if (ev.progress) {
                rows.get(ev.progress[0])?.progress(ev.progress[1], ev.progress[2]);
                return;
            }
            const {dir, source, models} = this._store;
            about.description = GLib.markup_escape_text(`Source: ${source}. Stored in ` +
                `${dir.replace(GLib.get_home_dir(), '~')}. Every file is checked against its known ` +
                'size and checksum. Downloads continue when this window is closed.', -1);
            for (const m of models) {
                if (!rows.has(m.name)) {
                    const row = this._modelRow(m, window);
                    rows.set(m.name, row);
                    list.add(row.widget);
                }
                rows.get(m.name).update(m);
            }
        });
        const view = new Adw.ToolbarView({content: page});
        view.add_top_bar(new Adw.HeaderBar());
        return new Adw.NavigationPage({title: 'Manage models', child: view});
    }

    _modelRow(model, window) {
        const row = new Adw.ActionRow({title: model.label});
        const center = Gtk.Align.CENTER;
        const bar = new Gtk.ProgressBar({valign: center, width_request: 120});
        const download = new Gtk.Button({label: 'Download', valign: center});
        const cancel = new Gtk.Button({label: 'Cancel', valign: center});
        const remove = new Gtk.Button({
            icon_name: 'user-trash-symbolic', valign: center, tooltip_text: 'Remove', css_classes: ['flat'],
        });
        for (const w of [bar, download, cancel, remove])
            row.add_suffix(w);

        let m = model;
        const failed = (verb, err) => err &&
            window.add_toast(new Adw.Toast({title: `Can't ${verb} ${m.label}: ${err.message}`}));
        download.connect('clicked', () => this._svc.DownloadModelRemote(m.name, (_r, e) => failed('download', e)));
        cancel.connect('clicked', () => this._svc.CancelDownloadRemote(m.name, (_r, e) => failed('cancel', e)));
        remove.connect('clicked', () => {
            const dialog = new Adw.AlertDialog({
                heading: `Remove ${m.label}?`,
                body: `Frees ${size(m.bytes)}. You can download it again later.`,
            });
            dialog.add_response('cancel', 'Cancel');
            dialog.add_response('remove', 'Remove');
            dialog.set_response_appearance('remove', Adw.ResponseAppearance.DESTRUCTIVE);
            dialog.choose(window, null, (d, res) => {
                if (d.choose_finish(res) === 'remove')
                    this._svc.RemoveModelRemote(m.name, (_r, e) => failed('remove', e));
            });
        });

        const progress = (done, total) => {
            bar.fraction = total ? done / total : 0;
            row.subtitle = `Downloading ${Math.floor(100 * bar.fraction)} % · ${size(done)} of ${size(total)}`;
        };
        const update = next => {
            m = next;
            const busy = m.state === 'downloading';
            const have = m.state === 'downloaded';
            bar.visible = cancel.visible = busy;
            download.visible = m.state === 'missing';
            remove.visible = have && !m.in_use;
            if (busy)
                progress(Number(m.done), Number(m.bytes));
            else
                row.subtitle = `${size(m.bytes)} · ${m.in_use
                    ? have ? 'In use' : 'Selected, but not downloaded'
                    : have ? 'Downloaded' : 'Not downloaded'}`;
        };
        return {widget: row, update, progress};
    }
}
