// Readable names for hotkeys, the way GNOME Settings writes them: "<Shift><Super>r" ->
// "Shift+Super+R", "XF86Dictate" -> "Dictate". Used in the top-bar menu, where GTK
// isn't available (the preferences window uses GTK's own labels, which match).
const MODIFIERS = {
    primary: 'Ctrl', control: 'Ctrl', ctrl: 'Ctrl', shift: 'Shift', alt: 'Alt', mod1: 'Alt',
    super: 'Super', meta: 'Meta', hyper: 'Hyper',
};
// GNOME Settings' order for modifiers.
const ORDER = ['Shift', 'Ctrl', 'Alt', 'Super', 'Meta', 'Hyper'];
const KEYS = {
    Escape: 'Esc', Return: 'Enter', KP_Enter: 'Enter', space: 'Space', BackSpace: 'Backspace',
    Delete: 'Delete', Insert: 'Insert', Page_Up: 'Page Up', Page_Down: 'Page Down',
    Print: 'Print', Pause: 'Pause',
};

export function keyLabel(accel) {
    if (!accel)
        return '';
    const mods = [...accel.matchAll(/<([^>]+)>/g)]
        .map(([, m]) => MODIFIERS[m.toLowerCase()])
        .filter(Boolean);
    let key = accel.replace(/<[^>]+>/g, '');
    if (key.startsWith('XF86'))
        key = key.slice(4).replace(/([a-z])([A-Z])/g, '$1 $2');
    else if (KEYS[key])
        key = KEYS[key];
    else if (key.length === 1)
        key = key.toUpperCase();
    const sorted = ORDER.filter(m => mods.includes(m));
    return [...sorted, key].join('+');
}
