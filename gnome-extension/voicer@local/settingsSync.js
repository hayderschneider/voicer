// Keeps the voicer service in step with the extension's settings: all of them when the service
// connects, single ones when they change. The first time, the service's own values (imported
// from the old config.toml) are copied into the settings instead.
import GLib from 'gi://GLib';

// Settings the service doesn't use.
const LOCAL = new Set(['hotkey-toggle', 'hotkey-hold', 'hotkey-send', 'hotkey-repaste', 'hotkey-fix', 'imported']);

export class SettingsSync {
    // `settings`: the extension's Gio.Settings. `proxy()`: the service proxy, or null if offline.
    constructor(settings, proxy) {
        this._settings = settings;
        this._proxy = proxy;
        this._importing = false;
        this._changedId = settings.connect('changed', (_s, key) => {
            if (!LOCAL.has(key) && !this._importing)
                this._configure([key]);
        });
    }

    _keys() {
        return this._settings.settings_schema.list_keys().filter(k => !LOCAL.has(k));
    }

    // The service (re)appeared.
    connected() {
        const proxy = this._proxy();
        if (!proxy)
            return;
        if (this._settings.get_boolean('imported')) {
            this._configure(this._keys());
            return;
        }
        proxy.SettingsRemote(([values] = [{}], err) => {
            if (err) {
                console.error(`voicer: Settings failed: ${err.message}`);
                return;
            }
            this._importing = true;
            for (const [key, value] of Object.entries(values)) {
                if (!this._settings.settings_schema.has_key(key))
                    continue;
                const type = this._settings.settings_schema.get_key(key).get_value_type();
                try {
                    this._settings.set_value(key, new GLib.Variant(type.dup_string(),
                        value instanceof GLib.Variant ? value.deepUnpack() : value));
                } catch (e) {
                    console.error(`voicer: can't import ${key}: ${e.message}`);
                }
            }
            this._settings.set_boolean('imported', true);
            this._importing = false;
            this._configure(this._keys());
        });
    }

    _configure(keys) {
        const proxy = this._proxy();
        if (!proxy?.g_name_owner)
            return;
        const values = {};
        for (const key of keys)
            values[key] = this._settings.get_value(key);
        proxy.ConfigureRemote(values, (_r, err) => {
            if (err)
                console.error(`voicer: Configure failed: ${err.message}`);
        });
    }

    destroy() {
        this._settings.disconnect(this._changedId);
        this._settings = null;
    }
}
