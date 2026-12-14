// "Fix last dictation": edit the text, then confirm which word fixes go into the dictionary.
// Also "Edit dictionary…".
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as ModalDialog from 'resource:///org/gnome/shell/ui/modalDialog.js';
import * as Dialog from 'resource:///org/gnome/shell/ui/dialog.js';
import * as CheckBox from 'resource:///org/gnome/shell/ui/checkBox.js';

let activeDialog = null;
let pending = false;
let generation = 0;

export function fixLast(proxy, warn) {
    if (activeDialog || pending)
        return;
    const token = generation;
    pending = true;
    let supportsHints = false;
    proxy.FeaturesRemote(([features] = [{}], err) => {
        if (!err && token === generation) {
            const value = features.recognition_prompt;
            supportsHints = value === undefined || Boolean(value instanceof GLib.Variant ? value.deepUnpack() : value);
        }
    });
    proxy.RecentDictationsRemote(([entries] = [[]], err) => {
        if (token !== generation)
            return;
        if (err) {
            pending = false;
            warn('Could not load the last dictation. Try again when the service is ready.');
            return;
        }
        const [id, text] = entries[0] ?? [];
        if (!text) {
            pending = false;
            Main.notify('voicer', 'Nothing to fix yet: dictate something first.');
            return;
        }
        // An older service has no SpokenDictations: the dialog then opens without the extra button.
        proxy.SpokenDictationsRemote(([spoken] = [[]], spokenErr) => {
            if (token !== generation)
                return;
            pending = false;
            const original = spokenErr ? null : spoken.find(([sid]) => sid === id)?.[1];
            openFix(proxy, id, text, original && original !== text ? original : null, supportsHints);
        });
    });
}

// `spoken` is the text before filler removal and spoken corrections, or null when cleanup
// changed nothing. Its button swaps the field between both versions; edits are replaced.
function openFix(proxy, id, text, spoken, supportsHints) {
    const entry = new St.Entry({style_class: 'vr-fix-entry', text, can_focus: true, x_expand: true});
    entry.clutter_text.set_single_line_mode(false);
    entry.clutter_text.set_line_wrap(true);
    entry.clutter_text.set_activatable(false);
    const extra = [];
    if (spoken) {
        let showingSpoken = false;
        extra.push({label: 'Use as spoken', action: button => {
            showingSpoken = !showingSpoken;
            entry.set_text(showingSpoken ? spoken : text);
            button.label = showingSpoken ? 'Use cleaned text' : 'Use as spoken';
            global.stage.set_key_focus(entry);
        }});
    }
    dialog('Fix last dictation',
        'Correct the words that came out wrong. voicer then offers to remember them, ' +
        'and "Paste last dictation again" pastes the corrected text.' +
        (spoken ? ' "Use as spoken" restores the words cleanup removed.' : ''),
        entry, 'Continue', () => correct(proxy, id, text, entry.get_text(), supportsHints), entry, extra);
}

function correct(proxy, id, original, text, supportsHints) {
    const token = generation;
    pending = true;
    proxy.CorrectDictationRemote(id, original, text, ([pairs] = [[]], err) => {
        if (token !== generation)
            return;
        pending = false;
        if (err) {
            Main.notify('voicer', `Could not save the correction. ${err.message}`);
            return;
        }
        if (pairs.length === 0) {
            Main.notify('voicer', 'Corrected text saved for re-paste. No word fixes to remember.');
            return;
        }
        const box = new St.BoxLayout({orientation: Clutter.Orientation.VERTICAL, style_class: 'vr-fix-list'});
        const choices = pairs.map(([from, to]) => {
            const row = new St.BoxLayout({orientation: Clutter.Orientation.VERTICAL, style_class: 'vr-fix-choice'});
            const spelling = new CheckBox.CheckBox(`Remember spelling: ${to}`);
            const replace = new CheckBox.CheckBox(`Always replace “${from}” with “${to}”`);
            spelling.checked = supportsHints;
            spelling.visible = supportsHints;
            replace.checked = !supportsHints;
            // Both can be unchecked to skip this suggestion. Choosing one clears the other.
            spelling.connect('clicked', () => { if (spelling.checked) replace.checked = false; });
            replace.connect('clicked', () => { if (replace.checked) spelling.checked = false; });
            for (const choice of [spelling, replace]) {
                choice.getLabelActor().clutter_text.set_line_wrap(true);
                row.add_child(choice);
            }
            box.add_child(row);
            return {spelling, replace, from, to};
        });
        const scroll = new St.ScrollView({style_class: 'vr-fix-scroll',
            hscrollbar_policy: St.PolicyType.NEVER});
        scroll.add_child(box);
        dialog('Remember these words?',
            (supportsHints ? 'Spelling hints help recognition without changing other words. ' : '') +
            'Always replace changes every matching phrase. Leave both unchecked to skip a word. ' +
            'Your corrected text is already saved for re-paste.',
            scroll, 'Save choices', () => {
                const words = choices.filter(c => c.spelling.checked).map(c => c.to);
                const replacements = choices.filter(c => c.replace.checked).map(c => [c.from, c.to]);
                if (words.length === 0 && replacements.length === 0)
                    return;
                pending = true;
                proxy.RememberChoicesRemote(words, replacements, ([n] = [0], e) => {
                    if (token !== generation)
                        return;
                    pending = false;
                    if (e)
                        Main.notify('voicer', `Could not save the dictionary choices. ${e.message}`);
                    else
                        Main.notify('voicer', `Added ${n} ${n === 1 ? 'entry' : 'entries'} to the dictionary.`);
                });
            });
    });
}

// A modal dialog with a title, description, one content actor, Cancel and an OK action.
// `extra` buttons come first and keep the dialog open; their action receives the button.
function dialog(title, description, content, okLabel, onOk, focus = null, extra = []) {
    const d = new ModalDialog.ModalDialog({styleClass: 'vr-fix-dialog'});
    activeDialog = d;
    d.connect('closed', () => { if (activeDialog === d) activeDialog = null; });
    d.contentLayout.add_child(new Dialog.MessageDialogContent({title, description}));
    d.contentLayout.add_child(content);
    let buttons = [];
    d.setButtons([
        ...extra.map(({label, action}, i) => ({label, action: () => action(buttons[i])})),
        {label: 'Cancel', action: () => d.close(), key: Clutter.KEY_Escape},
        {label: okLabel, default: true, action: () => {
            // With animations disabled, close() can dispose the entry and checkboxes immediately.
            try {
                onOk();
            } finally {
                d.close();
            }
        }},
    ]);
    buttons = d.buttonLayout.get_children().slice(0, extra.length);
    if (focus)
        d.setInitialKeyFocus(focus);
    d.open();
}

export function closeFixDialog() {
    generation++;
    pending = false;
    activeDialog?.close();
    activeDialog = null;
}

// Open the dictionary in the default text editor; the service creates it if missing.
export function editDictionary(proxy) {
    proxy.DictionaryPathRemote(([path] = [], err) => {
        if (err || !path) {
            console.error(`voicer: DictionaryPath failed: ${err?.message}`);
            return;
        }
        try {
            Gio.AppInfo.launch_default_for_uri(GLib.filename_to_uri(path, null), null);
        } catch (e) {
            console.error(`voicer: can't open ${path}: ${e.message}`);
        }
    });
}
