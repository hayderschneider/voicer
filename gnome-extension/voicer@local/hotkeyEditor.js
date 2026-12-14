// The Hotkeys page of the preferences window: each action's keys as key symbols, "Add hotkey…"
// captures the combination you press, and a clash with a GNOME shortcut (or another voicer
// action) is shown with the option to take the key over, the way GNOME Settings does it.
//
// GNOME's shortcuts are found the way GNOME Settings finds them: its keybinding description
// files (/usr/share/gnome-control-center/keybindings/*.xml) name every system shortcut with its
// settings key, plus the user's custom shortcuts. Shortcuts of other extensions and inside apps
// have no common index and can't be checked.
import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';

const ACTIONS = [
    ['hotkey-toggle', 'Start and stop', 'Tap again within 0.6 s after stopping to press Enter'],
    ['hotkey-hold', 'Hold to talk', 'Hold to record, release to paste. Pauses won’t stop recording.'],
    ['hotkey-send', 'Stop and send', 'Stops, pastes and presses Enter; usually Shift + the start key'],
    ['hotkey-repaste', 'Paste last dictation again', ''],
    ['hotkey-fix', 'Fix last dictation', 'Correct the text and choose what the dictionary remembers'],
];
const KEYBINDINGS_DIRS = ['/usr/share/gnome-control-center/keybindings'];
const CUSTOM = 'org.gnome.settings-daemon.plugins.media-keys';
// Keys that may be used without Ctrl, Alt or Super: they don't type text.
const BARE_OK = /^(F\d+|XF86.*|Print|Pause|Scroll_Lock|Cancel|Help)$/;

// Special keys by code range: the classic XF86 keys and the newer ones xkbcommon derives from
// Linux key codes (phone, dictation, emoji, ...). The newer ones are missing from GTK's name
// table (it calls them "0x100811bd"), so the dedicated keys that exist on real keyboards get
// their name here (from xkbcommon's xkb_keysym_get_name); rarer ones are kept as the raw code,
// which GNOME Shell also accepts as a hotkey.
const isSpecial = k => (k >= 0x1008ff00 && k <= 0x1008ffff) || (k >= 0x10081000 && k <= 0x10081fff);
const XF86_NAMES = {
    0x100811b6: 'XF86ContextMenu', 0x100811bc: 'XF86NotificationCenter',
    0x100811bd: 'XF86PickupPhone', 0x100811be: 'XF86HangupPhone',
    0x10081232: 'XF86RefreshRateToggle', 0x10081246: 'XF86VoiceCommand',
    0x10081247: 'XF86Assistant', 0x10081249: 'XF86EmojiPicker', 0x1008124a: 'XF86Dictate',
    0x1008124e: 'XF86Accessibility', 0x1008124f: 'XF86DoNotDisturb',
    0x10081278: 'XF86OnScreenKeyboard', 0x1008127a: 'XF86SelectiveScreenshot',
};

function keyName(keyval) {
    if (XF86_NAMES[keyval])
        return XF86_NAMES[keyval];
    if (keyval >= 0x10081290 && keyval <= 0x100812ad) // XF86Macro1 … XF86Macro30
        return `XF86Macro${keyval - 0x1008128f}`;
    return Gdk.keyval_name(keyval) ?? '';
}

// The accelerator string GNOME stores, e.g. "<Shift><Super>r".
function accelName(keyval, mods) {
    const name = keyName(keyval);
    if (!isSpecial(keyval) || !(name.startsWith('XF86') || name.startsWith('0x')))
        return Gtk.accelerator_name(keyval, mods);
    const prefix = Gtk.accelerator_name(Gdk.KEY_a, mods).slice(0, -1); // "<Shift><Super>"
    return prefix + name;
}

// GTK's key-name table lacks some newer keys GNOME Shell knows (e.g. XF86Dictate).
// Keep these combinations as text: modifiers plus the raw key name.
function split(accel) {
    const [ok, key, mods] = Gtk.accelerator_parse(accel);
    if (ok && key)
        return {key, mods, name: Gdk.keyval_name(key) ?? ''};
    const name = accel.replace(/<[^>]+>/g, '');
    const [, , modsOnly] = Gtk.accelerator_parse(`${accel.match(/(<[^>]+>)*/)[0]}a`);
    return {key: 0, mods: modsOnly ?? 0, name};
}

// Comparable form of an accelerator: "<Shift><Super>r" and "<Super><Shift>R" are the same.
function normalize(accel) {
    const {key, mods, name} = split(accel);
    return key ? `${mods}:${Gdk.keyval_to_lower(key)}` : `${mods}:${name.toLowerCase()}`;
}

// What GNOME shows for a key combination, e.g. "Shift+Super+R"; special keys by a readable
// name ("XF86Dictate" -> "Dictate").
function label(accel) {
    const {key, mods, name} = split(accel);
    if (/^0x/i.test(name)) {
        const prefix = Gtk.accelerator_get_label(0, mods);
        return prefix ? `${prefix}+Key ${name}` : `Key ${name}`;
    }
    if (key && !name.startsWith('XF86'))
        return Gtk.accelerator_get_label(key, mods);
    const pretty = name.replace(/^XF86/, '').replace(/([a-z])([A-Z])/g, '$1 $2');
    const prefix = Gtk.accelerator_get_label(0, mods);
    return prefix ? `${prefix}+${pretty}` : pretty;
}

// Key caps drawn like Gtk.ShortcutLabel's, for keys it can't draw.
const CAP_CSS = `
.voicer-keycap {
  min-width: 20px; padding: 3px 8px; border-radius: 6px; font-size: smaller;
  background: alpha(currentColor, 0.1); box-shadow: inset 0 -2px alpha(currentColor, 0.15);
}`;
let capStyled = false;

function keyCaps(accel) {
    const {key, mods, name} = split(accel);
    if (key && !name.startsWith('XF86'))
        return new Gtk.ShortcutLabel({accelerator: accel, valign: Gtk.Align.CENTER});
    if (!capStyled) {
        const css = new Gtk.CssProvider();
        css.load_from_string(CAP_CSS);
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), css,
            Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION);
        capStyled = true;
    }
    const box = new Gtk.Box({spacing: 6, valign: Gtk.Align.CENTER});
    const prefix = Gtk.accelerator_get_label(0, mods);
    const parts = [...(prefix ? prefix.split('+').filter(Boolean) : []), label(name)];
    parts.forEach((part, i) => {
        if (i)
            box.append(new Gtk.Label({label: '+', css_classes: ['dim-label']}));
        box.append(new Gtk.Label({label: part, css_classes: ['voicer-keycap']}));
    });
    return box;
}

function schemaExists(id) {
    return Boolean(Gio.SettingsSchemaSource.get_default()?.lookup(id, true));
}

// Every GNOME shortcut that has a key: {name, accels, take(accel)}; `take` removes `accel` from
// it (when voicer takes the key over).
function gnomeShortcuts() {
    const out = [];
    const settingsCache = new Map();
    const settingsFor = id => {
        if (!settingsCache.has(id))
            settingsCache.set(id, schemaExists(id) ? new Gio.Settings({schema_id: id}) : null);
        return settingsCache.get(id);
    };
    const add = (settings, key, name) => {
        if (!settings?.settings_schema.has_key(key))
            return;
        const type = settings.settings_schema.get_key(key).get_value_type().dup_string();
        const accels = type === 'as' ? settings.get_strv(key) : [settings.get_string(key)];
        out.push({
            name,
            accels: accels.filter(Boolean),
            take: accel => {
                const keep = accels.filter(a => normalize(a) !== normalize(accel));
                if (type === 'as')
                    settings.set_strv(key, keep);
                else
                    settings.set_string(key, keep[0] ?? '');
            },
        });
    };

    for (const dir of KEYBINDINGS_DIRS) {
        let files;
        try {
            files = Gio.File.new_for_path(dir).enumerate_children('standard::name', 0, null);
        } catch {
            continue;
        }
        for (let info = files.next_file(null); info; info = files.next_file(null)) {
            if (!info.get_name().endsWith('.xml'))
                continue;
            const [, bytes] = Gio.File.new_for_path(`${dir}/${info.get_name()}`).load_contents(null);
            const xml = new TextDecoder().decode(bytes);
            const fileSchema = xml.match(/<KeyListEntries[^>]*\sschema="([^"]+)"/)?.[1];
            for (const [entry] of xml.matchAll(/<KeyListEntry\b[^>]*>/g)) {
                const attr = n => entry.match(new RegExp(`\\s${n}="([^"]*)"`))?.[1];
                const schema = attr('schema') ?? fileSchema;
                const key = attr('name');
                if (schema && key)
                    add(settingsFor(schema), key, attr('description') ?? key);
            }
        }
    }

    // Custom shortcuts (Settings → Keyboard → Custom Shortcuts).
    const media = settingsFor(CUSTOM);
    for (const path of media?.get_strv('custom-keybindings') ?? []) {
        const custom = new Gio.Settings({schema_id: `${CUSTOM}.custom-keybinding`, path});
        out.push({
            name: `Custom: ${custom.get_string('name')}`,
            accels: [custom.get_string('binding')].filter(Boolean),
            take: () => custom.set_string('binding', ''),
        });
    }
    return out;
}

// Who else uses `accel`: [{name, take}] (other voicer actions first).
function clashes(settings, accel, ownKey) {
    const n = normalize(accel);
    const found = [];
    for (const [key, name] of ACTIONS) {
        if (key !== ownKey && settings.get_strv(key).some(a => normalize(a) === n)) {
            found.push({name: `voicer: ${name}`, take: () =>
                settings.set_strv(key, settings.get_strv(key).filter(a => normalize(a) !== n))});
        }
    }
    for (const s of gnomeShortcuts()) {
        if (s.accels.some(a => normalize(a) === n))
            found.push({name: s.name, take: () => s.take(accel)});
    }
    return found;
}

// Wait for a key combination; resolves to an accelerator string, or null if cancelled. While
// it listens, GNOME's own shortcuts are held back so their keys reach this window.
function capture(window, actionName) {
    return new Promise(resolve => {
        const hint = new Gtk.Label({
            label: 'Press the key combination.\nEsc cancels.',
            justify: Gtk.Justification.CENTER, css_classes: ['dim-label'],
        });
        const status = new Gtk.Label({css_classes: ['error'], wrap: true, justify: Gtk.Justification.CENTER});
        const box = new Gtk.Box({
            orientation: Gtk.Orientation.VERTICAL, spacing: 12,
            margin_top: 24, margin_bottom: 24, margin_start: 24, margin_end: 24,
        });
        box.append(new Gtk.Image({icon_name: 'input-keyboard-symbolic', pixel_size: 64, css_classes: ['dim-label']}));
        box.append(hint);
        box.append(status);
        const view = new Adw.ToolbarView({content: box});
        view.add_top_bar(new Adw.HeaderBar());
        const dialog = new Adw.Dialog({title: `Hotkey: ${actionName}`, child: view, content_width: 380});

        let result = null;
        const keys = new Gtk.EventControllerKey();
        keys.connect('key-pressed', (_c, keyval, _code, state) => {
            const mods = state & Gtk.accelerator_get_default_mod_mask();
            const key = Gdk.keyval_to_lower(keyval);
            const name = keyName(key);
            if (/^(Shift|Control|Alt|Super|Meta|Hyper|ISO_Level\d)_/.test(name))
                return Gdk.EVENT_STOP; // a modifier alone: wait for the key
            if (key === Gdk.KEY_Escape && !mods) {
                dialog.close();
                return Gdk.EVENT_STOP;
            }
            const strong = mods & (Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK |
                Gdk.ModifierType.SUPER_MASK);
            if (!strong && !isSpecial(key) && !BARE_OK.test(name)) {
                status.label = `${label(accelName(key, mods))} would get in the way of ` +
                    'typing. Add Ctrl, Alt or Super.';
                return Gdk.EVENT_STOP;
            }
            result = accelName(key, mods);
            dialog.close();
            return Gdk.EVENT_STOP;
        });
        dialog.add_controller(keys);

        const surface = () => window.get_surface();
        dialog.connect('closed', () => {
            surface()?.restore_system_shortcuts();
            resolve(result);
        });
        dialog.present(window);
        surface()?.inhibit_system_shortcuts(null);
    });
}

// Ask whether to take the key over from `others`; resolves true to go ahead.
function confirmTakeOver(window, accel, others) {
    return new Promise(resolve => {
        const names = others.map(o => `“${o.name}”`).join(', ');
        const dialog = new Adw.AlertDialog({
            heading: `${label(accel)} is already in use`,
            body: `It's used for ${names}. Use it for voicer instead? ${others.length > 1 ? 'They lose' : 'That loses'} this key.`,
        });
        dialog.add_response('cancel', 'Cancel');
        dialog.add_response('replace', 'Replace');
        dialog.set_response_appearance('replace', Adw.ResponseAppearance.DESTRUCTIVE);
        dialog.set_default_response('cancel');
        dialog.choose(window, null, (d, res) => resolve(d.choose_finish(res) === 'replace'));
    });
}

export function hotkeysPage(settings, window) {
    const page = new Adw.PreferencesPage({title: 'Hotkeys', icon_name: 'input-keyboard-symbolic'});
    const known = gnomeShortcuts().length > 0;
    const group = new Adw.PreferencesGroup({
        title: 'Hotkeys',
        description: GLib.markup_escape_text(known
            ? 'Clashes with GNOME shortcuts and your custom shortcuts are shown when you add a key. ' +
              'Shortcuts of other extensions and inside apps can\'t be checked. The first time, ' +
              'GNOME asks whether this window may catch keys that are already shortcuts.'
            : 'GNOME\'s shortcut list wasn\'t found, so clashes can\'t be checked here.', -1),
    });
    page.add(group);

    for (const [key, name, hint] of ACTIONS) {
        const row = new Adw.ExpanderRow({title: name, subtitle: hint, expanded: true});
        row.subtitle = hint;
        group.add(row);
        const added = [];
        const render = () => {
            for (const r of added.splice(0))
                row.remove(r);
            const accels = settings.get_strv(key);
            if (!accels.length) {
                const none = new Adw.ActionRow({title: 'No hotkey', css_classes: ['dim-label']});
                row.add_row(none);
                added.push(none);
            }
            for (const accel of accels) {
                const r = new Adw.ActionRow({tooltip_text: label(accel)});
                r.add_prefix(keyCaps(accel));
                const remove = new Gtk.Button({
                    icon_name: 'edit-delete-symbolic', valign: Gtk.Align.CENTER,
                    tooltip_text: 'Remove', css_classes: ['flat'],
                });
                remove.connect('clicked', () =>
                    settings.set_strv(key, settings.get_strv(key).filter(a => a !== accel)));
                r.add_suffix(remove);
                row.add_row(r);
                added.push(r);
            }
            const add = new Adw.ButtonRow({title: 'Add hotkey…', start_icon_name: 'list-add-symbolic'});
            add.connect('activated', async () => {
                const accel = await capture(window, name);
                if (!accel)
                    return;
                if (settings.get_strv(key).some(a => normalize(a) === normalize(accel))) {
                    window.add_toast(new Adw.Toast({title: `${label(accel)} is already set for ${name}`}));
                    return;
                }
                const others = clashes(settings, accel, key);
                if (others.length && !await confirmTakeOver(window, accel, others))
                    return;
                others.forEach(o => o.take());
                settings.set_strv(key, [...settings.get_strv(key), accel]);
            });
            row.add_row(add);
            added.push(add);
        };
        const id = settings.connect(`changed::${key}`, render);
        row.connect('destroy', () => settings.disconnect(id));
        render();
    }
    return page;
}
