#!/bin/bash
# End-to-end test of the extension in a fresh headless nested shell, against
# agents/fake-service.py: settings import and sync, menu switches, pasting, hotkeys and double
# Escape. Prints PASS/FAIL per check; exit code = failures.
#   agents/test-extension.sh
set -u
cd "$(dirname "$0")/.."
agents/session.sh start || exit 1
. agents/ns.sh
O=$VOICER_AGENT_DIR/out
fails=0
check() { # name expected actual
    if [ "$2" == "$3" ]; then echo "PASS $1"; else echo "FAIL $1: expected [$2], got [$3]"; fails=$((fails + 1)); fi
}
ev() { E "$1" | sed "s/^(true, '\"\(.*\)\"')$/\1/"; }
clip() {
    # Clipboard transfers are asynchronous; wait for this read rather than reusing an old cache.
    E "__vr._clip = null; __vr.clip()" >/dev/null
    local value=null
    for _ in $(seq 30); do
        value=$(ev "String(__vr._clip)")
        if [ "$value" != null ]; then printf '%s\n' "$value"; return; fi
        sleep 0.02
    done
    printf '%s\n' "$value"
}
result() { sed "s/^('\(.*\)',)$/\1/"; }

fake
sleep 0.5
E "new imports.gi.Gio.Settings({schema_id: 'org.gnome.desktop.notifications'}).set_boolean('show-banners', false); 'ok'" >/dev/null

# A public Ready signal must not override a failed privileged handshake.
svc TestReject '"Attach"' >/dev/null
E "__vr.ind()._connect(); 'ok'" >/dev/null
sleep 0.3
svc TestState ready "''" >/dev/null
sleep 0.2
check "failed attach stays disconnected despite Ready" "error|false|Reconnect" \
    "$(ev "const i = __vr.ind(); i._refreshMenu(); [i._state, i._online(), i._mStart.label.text].join('|')")"
svc TestReject '"Toggle"' >/dev/null
E "__vr.ind()._mStart.emit('activate', null); 'ok'" >/dev/null
sleep 0.3
check "reconnect restores control" "ready|true" \
    "$(ev "const i = __vr.ind(); [i._state, i._online()].join('|')")"
E "const i = __vr.ind(); i._nextWarning = 0; i.call('Toggle'); 'ok'" >/dev/null
sleep 0.2
check "failed hotkey warns" true "$(ev "const i = __vr.ind(); __vr.warning = i._nextWarning; String(__vr.warning > 0)")"
E "__vr.ind().call('Toggle'); 'ok'" >/dev/null
sleep 0.2
check "repeat failure is throttled" true "$(ev "String(__vr.warning === __vr.ind()._nextWarning)")"
svc TestReject "''" >/dev/null

# Settings: the first connect imports the service's values, then pushes all of them.
check "import from the service" "0.9|false|small|true" \
    "$(ev "const s = __vr.ind()._settings; [s.get_double('chunk-pause-secs'), s.get_boolean('corrections'), s.get_string('model'), s.get_boolean('imported')].join('|')")"
check "all settings pushed" 19 "$(svc Configured | grep -o "'[a-z-]*': <" | sort -u | wc -l)"
E "__vr.ind()._settings.set_double('session-end-secs', 12.0); 'ok'" >/dev/null
sleep 0.3
check "a changed setting is pushed" "12.0" \
    "$(svc Configured | grep -o "'session-end-secs': <[0-9.]*>" | grep -o '[0-9.]*>' | tr -d '>')"
E "__vr.ind()._settings.set_boolean('paste-while-speaking', false); 'ok'" >/dev/null
sleep 0.3
check "a switch reaches the service" "false" \
    "$(svc Configured | grep -o "'paste-while-speaking': <[a-z]*>" | grep -o '<[a-z]*>' | tr -d '<>')"
check "the menu holds actions only" "0" \
    "$(ev "String(__vr.ind().menu._getMenuItems().flatMap(i => i.menu ? i.menu._getMenuItems() : [i]).filter(i => i._switch).length)")"

# Language choice is explicit, retained in settings, and independent of the Auto language list.
check "English is the initial language" "Language: English" "$(ev "__vr.ind()._mLanguage.label.text")"
check "German menu action activates" ok "$(ev "__vr.ind()._mLanguageOptions.get('de').activate(null); 'ok'")"
sleep 0.3
check "German choice is synced" "'language-mode': <'de'>" "$(svc Configured | grep -o "'language-mode': <'[^']*'>")"
check "German selection is marked" "German, selected" "$(ev "__vr.ind()._mLanguageOptions.get('de').accessible_name")"
check "manual choice preserves Auto languages" de "$(ev "__vr.ind()._settings.get_strv('languages').join(',')")"
check "Auto menu action activates" ok "$(ev "__vr.ind()._mLanguageOptions.get('auto').activate(null); 'ok'")"
check "Auto choice is visible" "Language: Auto" "$(ev "__vr.ind()._mLanguage.label.text")"
check "Auto restores configured languages" de "$(ev "__vr.ind()._settings.get_strv('languages').join(',')")"
E "__vr.ind().menu.open(); __vr.ind()._mLanguage.menu.open(); 'ok'" >/dev/null
sleep 0.3
shot language-selector >/dev/null
E "__vr.ind().menu.close(); __vr.ind()._settings.set_string('language-mode', 'en'); 'ok'" >/dev/null
check "settings changes update the quick selector" "Language: English" "$(ev "__vr.ind()._mLanguage.label.text")"
E "__vr.ind()._settings.set_string('model', 'parakeet-v3-q8'); 'ok'" >/dev/null
sleep 0.3
svc TestState loading "''" >/dev/null
svc TestState ready "''" >/dev/null
sleep 0.3
check "Parakeet reports automatic language" "Language: Automatic (Parakeet)" "$(ev "__vr.ind()._mLanguage.label.text")"
check "Parakeet preserves the Whisper language choice" en "$(ev "__vr.ind()._settings.get_string('language-mode')")"
E "__vr.ind()._settings.set_string('model', 'small'); 'ok'" >/dev/null
sleep 0.3
svc TestState loading "''" >/dev/null
svc TestState ready "''" >/dev/null
sleep 0.3
check "switching back restores Whisper language" "Language: English" "$(ev "__vr.ind()._mLanguage.label.text")"
E "__vr.ind()._settings.set_boolean('paste-while-speaking', true); 'ok'" >/dev/null
target A
E "__vr.focus('A')" >/dev/null
E "__vr.setClip('OLD')" >/dev/null

check "paste" pasted "$(svc TestPaste '"hello "' false false | result)"
sleep 0.2
check "text arrives" "hello " "$(cat $O/A.txt)"
sleep 0.6
check "clipboard restored" OLD "$(clip)"

svc TestPaste '"send "' true false >/dev/null
sleep 0.4
check "Enter after paste" "hello send |1" "$(head -n1 $O/A.txt)|$(wc -l < $O/A.txt)"

svc TestPaste '"a
b "' false false >/dev/null
sleep 0.3
check "line breaks become spaces" "a b " "$(tail -n1 $O/A.txt)"

check "other callers are refused" "AccessDenied" "$(timeout 5 gdbus call --session -d org.gnome.Shell \
    -o /org/gnome/Shell/Extensions/Voicer -m org.gnome.Shell.Extensions.Voicer.Paste x true false 2>&1 \
    | grep -o AccessDenied | head -1)"

# Return to the original window.
svc TestState recording '""' >/dev/null
target B
E "__vr.focus('B')" >/dev/null
svc TestPaste '"origin "' false true >/dev/null
sleep 0.3
check "refocus pastes into the start window" "a b origin " "$(tail -n1 $O/A.txt)"
check "nothing in the other window" "" "$(cat $O/B.txt)"

# ...also from another workspace: the switch animation's grab must not swallow the paste.
E "const wm = global.workspace_manager; if (wm.n_workspaces < 2) wm.append_new_workspace(false, global.get_current_time()); const b = global.get_window_actors().map(a => a.meta_window).find(w => w.title === 'B'); b.change_workspace_by_index(1, false); wm.get_workspace_by_index(1).activate_with_focus(b, global.get_current_time()); 'ok'" >/dev/null
sleep 1
svc TestPaste '"far "' false true >/dev/null
sleep 0.3
check "refocus across workspaces pastes" "a b origin far " "$(tail -n1 $O/A.txt)"

# Live chunks never activate a window. Text stays in the service while another target has
# focus, including during the asynchronous clipboard preparation before a paste.
svc TestState ready '""' >/dev/null
E "__vr.focus('A'); __vr.ind().call('Toggle'); __vr.focus('B'); 'ok'" >/dev/null
sleep 1
svc TestState recording '""' >/dev/null
sleep 0.2
check "start target survives switching before recording acknowledgement" A \
    "$(ev "__vr.ind()._paster._origin?.get_title() ?? 'missing'")"
E "__vr.focus('A')" >/dev/null
sleep 1
sleep 0.6
E "__vr.setClip('LIVE_OLD')" >/dev/null
check "live chunk in original window" pasted "$(svc TestPasteLive '"live "' | result)"
sleep 0.6
E "__kb.press('Shift_L'); 'ok'" >/dev/null
check "live insertion defers while a shortcut is held" deferred "$(svc TestPasteLive '"held shortcut "' | result)"
E "__kb.release('Shift_L'); 'ok'" >/dev/null
before_live=$(cat "$O/A.txt")
E "__vr.focus('B')" >/dev/null
sleep 1
E "__vr.setClip('AWAY')" >/dev/null
check "live chunk away is deferred" deferred "$(svc TestPasteLive '"held one held two "' | result)"
check "live chunk leaves original text unchanged" "$before_live" "$(cat "$O/A.txt")"
check "live chunk leaves other window empty" "" "$(cat "$O/B.txt")"
check "live chunk leaves clipboard unchanged" AWAY "$(clip)"
check "live chunk keeps the current workspace" 1 "$(ev "String(global.workspace_manager.get_active_workspace_index())")"
E "__vr.focus('A')" >/dev/null
sleep 1
check "returning allows pending text" pasted "$(svc TestPasteLive '"held one held two "' | result)"
sleep 0.6
check "pending text inserted once on return" "${before_live}held one held two " "$(cat "$O/A.txt")"
before_live=$(cat "$O/A.txt")
E "const p = __vr.ind()._paster; globalThis.__liveWait = p._wait; p._wait = async function(ms) { if (ms === 60) __vr.focus('B'); return __liveWait.call(this, ms); }; 'ok'" >/dev/null
check "switching during paste preparation defers" deferred "$(svc TestPasteLive '"race "' | result)"
E "__vr.ind()._paster._wait = __liveWait; delete globalThis.__liveWait; 'ok'" >/dev/null
sleep 1
check "focus race does not insert into either window" "$before_live|" "$(cat "$O/A.txt")|$(cat "$O/B.txt")"
check "focus race restores the clipboard" AWAY "$(clip)"
check "final delivery returns and inserts the remainder" pasted "$(svc TestPaste '"final "' false true | result)"
sleep 0.6
check "final remainder goes to the original window" "${before_live}final " "$(cat "$O/A.txt")"
E "const p = __vr.ind()._paster; globalThis.__liveWait = p._wait; p._wait = async function(ms) { if (ms === 60) __vr.focus('B'); return __liveWait.call(this, ms); }; 'ok'" >/dev/null
check "final paste copies if focus changes again" copied "$(svc TestPaste '"final race "' false true | result)"
E "__vr.ind()._paster._wait = __liveWait; delete globalThis.__liveWait; 'ok'" >/dev/null
sleep 1
check "final focus race does not type into the other window" "" "$(cat "$O/B.txt")"
check "final focus race retains the text on clipboard" "final race " "$(clip)"
E "__vr.focus('A')" >/dev/null
sleep 1
check "live interface rejects other callers" AccessDenied "$(timeout 5 gdbus call --session -d org.gnome.Shell \
    -o /org/gnome/Shell/Extensions/Voicer -m org.gnome.Shell.Extensions.Voicer.PasteLive x 2>&1 \
    | grep -o AccessDenied | head -1)"

# Cancellation during clipboard preparation or the paste-to-Enter delay invalidates that
# operation immediately in Shell, without waiting for the service's recognition thread.
before_cancel=$(cat "$O/A.txt")
E "__vr.setClip('CANCEL_OLD'); const p = __vr.ind()._paster; globalThis.__cancelWait = p._wait; p._wait = async function(ms) { if (ms === 60) this.cancelPending(); return __cancelWait.call(this, ms); }; 'ok'" >/dev/null
check "cancel prevents a pending live paste" deferred "$(svc TestPasteLive '"cancelled "' | result)"
E "__vr.ind()._paster._wait = __cancelWait; delete globalThis.__cancelWait; 'ok'" >/dev/null
sleep 0.6
check "cancelled live paste leaves the text unchanged" "$before_cancel" "$(cat "$O/A.txt")"
check "cancelled live paste restores the clipboard" CANCEL_OLD "$(clip)"
lines_before=$(wc -l < $O/A.txt)
E "const p = __vr.ind()._paster; globalThis.__cancelWait = p._wait; p._wait = async function(ms) { if (ms > 60) this.cancelPending(); return __cancelWait.call(this, ms); }; 'ok'" >/dev/null
svc TestPaste '"kept "' false true >/dev/null
check "cancel prevents pending double-tap Enter" "(false,)" "$(svc TestEnter true)"
E "__vr.ind()._paster._wait = __cancelWait; delete globalThis.__cancelWait; 'ok'" >/dev/null
sleep 0.6
check "cancellation keeps inserted text without sending" "${before_cancel}kept |$lines_before" \
    "$(cat "$O/A.txt")|$(wc -l < $O/A.txt)"

# Paste while I speak: chunks faster than the restore delay.
sleep 0.6
E "__vr.setClip('ORIG')" >/dev/null
for c in c1 c2 c3; do svc TestPaste "\"$c \"" false false >/dev/null; sleep 0.1; done
sleep 0.7
check "chunks restore the clipboard from before them" ORIG "$(clip)"
svc TestPaste '"d1 "' false false >/dev/null
E "__vr.setClip('NEW')" >/dev/null
svc TestPaste '"d2 "' false false >/dev/null
sleep 0.7
check "a copy between chunks is kept" NEW "$(clip)"

check "Enter method" "(true,)" "$(svc TestEnter true)"

# Double-tap uses separate Paste and Enter calls. Measure at actual key injection, so the
# D-Bus return or an asynchronous clipboard read cannot make Enter overtake the inserted text.
E "globalThis.__sendTimes = {}; const k = __vr.ind()._paster._kbd; globalThis.__sendTap = k.tap; k.tap = function(keys) { if (keys.includes(imports.gi.Clutter.KEY_Insert)) __sendTimes.paste = GLib.get_monotonic_time(); if (keys.includes(imports.gi.Clutter.KEY_Return)) __sendTimes.enter = GLib.get_monotonic_time(); return __sendTap.call(this, keys); }; 'ok'" >/dev/null
lines_before=$(wc -l < $O/A.txt)
svc TestPaste '"double tap "' false false >/dev/null
check "double-tap Enter method" "(true,)" "$(svc TestEnter true)"
check "double-tap Enter waits for paste" yes \
    "$(ev "__sendTimes.enter - __sendTimes.paste >= 150000 ? 'yes' : 'no'")"
sleep 0.2
check "double-tap inserts text before Enter" "double tap |$((lines_before + 1))" \
    "$(tail -n1 $O/A.txt)|$(wc -l < $O/A.txt)"
E "__vr.ind()._paster._kbd.tap = __sendTap; delete globalThis.__sendTap; delete globalThis.__sendTimes; 'ok'" >/dev/null

# Stop and send with Shift still held: Enter waits for Shift to be released.
lines_before=$(wc -l < $O/A.txt)
E "__kb.press('Shift_L'); 'ok'" >/dev/null
( sleep 0.6; E "__kb.release('Shift_L'); 'ok'" >/dev/null ) &
releaser=$!
t0=$(date +%s%N)
svc TestEnter true >/dev/null
waited=$(( ($(date +%s%N) - t0) / 1000000 ))
wait "$releaser" # only this one: the fake service and the targets keep running
check "Enter waits while Shift is held" yes "$( [ "$waited" -ge 500 ] && echo yes || echo "no (${waited} ms)")"
sleep 0.2
check "...and arrives once Shift is released" $((lines_before + 1)) "$(wc -l < $O/A.txt)"
svc TestCopy '"copied text"' >/dev/null
sleep 0.6
check "copy stays on the clipboard" "copied text" "$(clip)"

# Start window closed before the paste: copy only.
svc TestState ready '""' >/dev/null
E "__vr.focus('B')" >/dev/null
svc TestState recording '""' >/dev/null
E "global.display.focus_window.delete(global.get_current_time()); 'closed'" >/dev/null
sleep 0.5
check "closed start window: copied" copied "$(svc TestPaste '"lost "' false true | result)"
check "closed start window: text on clipboard" "lost " "$(clip)"
check "closed start window: live text deferred" deferred "$(svc TestPasteLive '"held after close "' | result)"
check "closed start window: live text leaves clipboard alone" "lost " "$(clip)"

# Hotkeys from the extension's settings.
E "__vr.ind()._ext.getSettings().set_strv('hotkey-toggle', ['<Super>F9']); 'ok'" >/dev/null
E "__vr.ind()._ext.getSettings().set_strv('hotkey-send', ['<Shift><Super>F9']); 'ok'" >/dev/null
sleep 0.3
E "__kb.combo(['Super_L', 'F9']); 'ok'" >/dev/null
sleep 0.2
E "__kb.combo(['Shift_L', 'Super_L', 'F9']); 'ok'" >/dev/null
sleep 0.3
check "hotkeys reach the service" "Toggle ToggleSend" \
    "$(svc Calls | grep -o "'Toggle[A-Za-z]*'" | tr -d "'" | tail -2 | xargs)"

E "__vr.ind()._settings.set_strv('hotkey-hold', ['<Super>F8']); 'ok'" >/dev/null
sleep 0.3
E "__kb.press('Super_L'); __kb.press('F8'); 'ok'" >/dev/null
sleep 0.2
check "hold starts only once" HoldDown "$(svc Calls | grep -o 'Hold[A-Za-z]*' | xargs)"
E "__kb.release('F8'); __kb.release('Super_L'); 'ok'" >/dev/null
sleep 0.2
check "release stops without toggling" "HoldDown HoldUp" "$(svc Calls | grep -o 'Hold[A-Za-z]*' | xargs)"
E "__kb.press('Super_L'); __kb.press('F8'); __kb.release('Super_L'); __kb.release('F8'); 'ok'" >/dev/null
sleep 0.3
check "quick tap with modifier released first" "HoldDown HoldUp HoldDown HoldUp" "$(svc Calls | grep -o 'Hold[A-Za-z]*' | xargs)"
E "__vr.ind()._settings.reset('hotkey-hold'); 'ok'" >/dev/null

# Escape twice while recording cancels; once passes through.
svc TestState recording '""' >/dev/null
sleep 0.2
E "__kb.tap('Escape'); 'ok'" >/dev/null
sleep 0.2
E "__kb.tap('Escape'); 'ok'" >/dev/null
sleep 0.3
check "Esc Esc cancels" "Cancel" "$(svc Calls | grep -o "'Cancel'" | tr -d "'" | tail -1)"

# The menu shows each action's first hotkey; Stop and send only while recording.
svc TestState ready '""' >/dev/null
E "const s = __vr.ind()._settings; s.set_strv('hotkey-toggle', ['XF86Dictate', '<Super>r']); s.set_strv('hotkey-send', ['<Shift><Super>r']); 'ok'" >/dev/null
E "__vr.ind().menu.open(); 'ok'" >/dev/null
check "menu shows hotkeys" "Dictate|false" \
    "$(ev "const i = __vr.ind(); [i._mPrimary._voicerAccel.text, i._mSend.visible].join('|')")"
check "header shows minutes saved today" "Ready · CPU · about 21 min saved today" \
    "$(ev "__vr.ind()._mStatus.label.text")"
E "__vr.ind().menu.close(); 'ok'" >/dev/null
svc TestState recording '""' >/dev/null
E "__vr.ind().menu.open(); 'ok'" >/dev/null
check "while recording: stop and send with its key" "true|Shift+Super+R|Esc Esc" \
    "$(ev "const i = __vr.ind(); [i._mSend.visible, i._mSend._voicerAccel.text, i._mCancel._voicerAccel.text].join('|')")"
E "__vr._since = __vr.ind()._since; 'ok'" >/dev/null
svc TestState recording '"Text waiting for the original window"' >/dev/null
sleep 0.3
check "held text: top bar says waiting, menu explains, clock keeps running" \
    "true|true|Text is waiting for the window where you started. Switch back to paste it." \
    "$(ev "const i = __vr.ind(); [i._label.text.endsWith(' · waiting'), i._since === __vr._since, i._mError.visible ? i._mError.label.text : 'hidden'].join('|')")"
shot held-text >/dev/null
svc TestState recording '"Live paste unavailable. Text is saved until you stop."' >/dev/null
sleep 0.2
check "unavailable live paste does not blame window focus" "Live paste unavailable. Text is saved until you stop." \
    "$(ev "__vr.ind()._mError.label.text")"
svc TestState recording '""' >/dev/null
sleep 0.3
check "delivered text clears the waiting status" "false|false" \
    "$(ev "const i = __vr.ind(); [i._label.text.includes('waiting'), i._mError.visible].join('|')")"
E "__vr.ind().menu.close(); 'ok'" >/dev/null

# Provisional text is opt-in and never replaces or focuses the target.
sleep 0.2
svc TestPreview '"Off by default"' >/dev/null
sleep 0.2
check "preview off by default" true "$(ev "String(__vr.ind()._preview === null)")"
E "const i = __vr.ind(); i._settings.set_boolean('live-preview', true); __vr.origin = global.display.focus_window; 'ok'" >/dev/null
svc TestPreview '"First draft"' >/dev/null
sleep 0.2
svc TestPreview '"Please move our meeting to Thursday and send the updated notes to the team."' >/dev/null
sleep 0.3
check "draft is replaced below the panel without focus" "true|false|true|true" \
    "$(ev "const p = __vr.ind()._preview; [p.text.startsWith('Please move'), p.reactive, p.get_transformed_position()[1] >= Main.panel.height, global.display.focus_window === __vr.origin].join('|')")"
shot dictation-preview >/dev/null
svc TestState transcribing '""' >/dev/null
svc TestPreview '"Late draft"' >/dev/null
sleep 0.2
check "late previews are discarded" true "$(ev "String(__vr.ind()._preview === null)")"
E "__vr.ind()._settings.reset('live-preview'); 'ok'" >/dev/null

# Recovery: recent text is copied explicitly and must survive a pending clipboard restore.
svc TestState ready '""' >/dev/null
E "__vr.ind().menu.open(); 'ok'" >/dev/null
sleep 0.3
check "recent history starts empty" "No dictations yet" \
    "$(ev "__vr.ind()._mRecent.menu._getMenuItems()[0].label.text")"
svc TestRecovery "[(3, 'Hello Cloud.'), (2, 'Earlier dictation'), (1, 'First dictation')]" true >/dev/null
svc TestState error '"Transcription failed. Retry is available."' >/dev/null
sleep 0.3
check "three recent dictations, newest first" "Hello Cloud.|Earlier dictation|First dictation" \
    "$(ev "__vr.ind()._mRecent.menu._getMenuItems().slice(0, 3).map(i => i.label.text).join('|')")"
check "retry and discard available after failure" "true|true" \
    "$(ev "const i = __vr.ind(); [i._mRetry.visible, i._mDiscardRetry.visible].join('|')")"
E "__vr.ind()._mRecent.menu.open(); 'ok'" >/dev/null
sleep 0.4
check "recent dictations submenu is visible" yes \
    "$(ev "const item = __vr.ind()._mRecent.menu._getMenuItems()[0]; item.mapped && item.height > 0 ? 'yes' : 'no'")"
shot recovery-menu >/dev/null
E "__vr.ind().menu.close(); __vr.focus('A'); 'ok'" >/dev/null
svc TestPaste '"temporary "' false false >/dev/null
E "__vr.ind()._mRecent.menu._getMenuItems()[1].emit('activate', null); 'ok'" >/dev/null
sleep 0.7
check "copying an older dictation cancels clipboard restore" "Earlier dictation" "$(clip)"

# "As spoken" appears only under a dictation whose cleanup changed it, and copies, never pastes.
svc TestSpoken "[(3, 'Um, hello Cloud.'), (2, 'Earlier dictation')]" >/dev/null
E "__vr.ind().menu.open(); 'ok'" >/dev/null
sleep 0.4
check "as spoken line only under the cleaned dictation" \
    "Hello Cloud.|As spoken: Um, hello Cloud.|Earlier dictation|First dictation" \
    "$(ev "__vr.ind()._mRecent.menu._getMenuItems().slice(0, 4).map(i => i.label.text).join('|')")"
E "__vr.ind()._mRecent.menu.open(); 'ok'" >/dev/null
sleep 0.4
shot as-spoken-menu >/dev/null
E "__vr.ind().menu.close(); __vr.focus('A'); 'ok'" >/dev/null
E "__vr.ind()._mRecent.menu._getMenuItems()[1].emit('activate', null); 'ok'" >/dev/null
sleep 0.7
check "as spoken copies the text before cleanup" "Um, hello Cloud." "$(clip)"

# Helpers inspect the real modal actors, without opening anything on the host desktop.
E "globalThis.__ui = {
  all(root = global.stage) { const out = []; const visit = a => { out.push(a); for (const c of a.get_children()) visit(c); }; visit(root); return out; },
  dialog() { return this.all().find(a => a.has_style_class_name?.('vr-fix-dialog')); },
  button(label) { return this.all(this.dialog()).find(a => a instanceof imports.gi.St.Button && a.label === label); },
  entry() { return this.all(this.dialog()).find(a => a instanceof imports.gi.St.Entry); },
  choices() { return this.all(this.dialog()).filter(a => typeof a.getLabelActor === 'function'); },
}; 'ok'" >/dev/null
E "__vr.ind()._settings.set_strv('hotkey-fix', ['<Super>F8']); 'ok'" >/dev/null
svc TestState ready '""' >/dev/null
E "__vr.focus('A'); __kb.combo(['Super_L', 'F8']); 'ok'" >/dev/null
sleep 0.4
check "correction shortcut opens the latest dictation" "Hello Cloud." "$(ev "__ui.entry()?.get_text() ?? 'missing'")"
E "__ui.button('Use as spoken').emit('clicked', 0); 'ok'" >/dev/null
check "use as spoken fills the text before cleanup" "Um, hello Cloud.|Use cleaned text" \
    "$(ev "[__ui.entry().get_text(), __ui.all(__ui.dialog()).filter(a => a instanceof imports.gi.St.Button)[0].label].join('|')")"
E "__ui.button('Use cleaned text').emit('clicked', 0); 'ok'" >/dev/null
check "use cleaned text switches back" "Hello Cloud." "$(ev "__ui.entry().get_text()")"
E "__vr.ind().fixLast(); 'ok'" >/dev/null
sleep 0.2
check "repeated correction shortcut keeps one dialog" 1 \
    "$(ev "String(__ui.all().filter(a => a.has_style_class_name?.('vr-fix-dialog')).length)")"
E "__ui.entry().set_text('Hello Claude.'); __ui.button('Continue').emit('clicked', 0); 'ok'" >/dev/null
sleep 0.5
check "dictionary defaults to spelling, not replacement" "true|false" \
    "$(ev "__ui.choices().map(c => c.checked).join('|')")"
shot dictionary-choices >/dev/null
E "__ui.button('Save choices').emit('clicked', 0); 'ok'" >/dev/null
sleep 0.4
learned=$(svc Learned)
check "spelling hint sent without a forced replacement" yes \
    "$( [[ "$learned" == *"'Claude'"* && "$learned" == *"@a(ss) []"* ]] && echo yes || echo "$learned")"
check "corrected text retained in recent history" yes \
    "$(svc RecentDictations | grep -q 'Hello Claude.' && echo yes || echo no)"

svc TestRecovery "[(4, 'Hello Cloud.')]" true >/dev/null
E "__vr.ind().fixLast(); 'ok'" >/dev/null
sleep 0.4
E "__ui.entry().set_text('Hello Claude.'); __ui.button('Continue').emit('clicked', 0); 'ok'" >/dev/null
sleep 0.5
E "const replacement = __ui.choices()[1]; replacement.checked = true; replacement.emit('clicked', 0); 'ok'" >/dev/null
check "choosing replacement clears spelling hint" "false|true" \
    "$(ev "__ui.choices().map(c => c.checked).join('|')")"
E "__ui.button('Save choices').emit('clicked', 0); 'ok'" >/dev/null
sleep 0.4
learned=$(svc Learned)
check "forced replacement requires an explicit choice" yes \
    "$( [[ "$learned" == *"@as []"* && "$learned" == *"'Cloud', 'Claude'"* ]] && echo yes || echo "$learned")"

# Retry output is copied, never typed or sent into whichever window is now focused.
svc TestState transcribing '""' >/dev/null
E "__vr.ind().menu.open(); 'ok'" >/dev/null
sleep 0.3
check "retry is disabled while transcribing" false "$(ev "String(__vr.ind()._mRetry.reactive)")"
svc TestState error '"Transcription failed."' >/dev/null
sleep 0.3
before_retry=$(cat "$O/A.txt")
E "__vr.ind()._mRetry.emit('activate', null); 'ok'" >/dev/null
sleep 0.4
check "retry reaches the service" Retry "$(svc Calls | grep -o "'Retry'" | tr -d "'" | tail -1)"
check "recovered text is copied" "recovered tail " "$(clip)"
check "retry does not type into the focused window" "$before_retry" "$(cat "$O/A.txt")"
E "__vr.ind().menu.open(); 'ok'" >/dev/null
sleep 0.3
check "retry disappears after success" false "$(ev "String(__vr.ind()._mRetry.visible)")"
check "menu shows correction shortcut" Super+F8 "$(ev "__vr.ind()._mFix._voicerAccel.text")"
svc TestRecovery "[]" true >/dev/null
svc TestState error '"Transcription failed."' >/dev/null
sleep 0.3
E "__vr.ind()._mDiscardRetry.emit('activate', null); 'ok'" >/dev/null
sleep 0.3
check "discard clears the retry" "(false,)" "$(svc RetryAvailable)"
E "__vr.ind().menu.close(); 'ok'" >/dev/null

# Render and exercise the actual Recognition page with private in-memory settings.
cat > "$O/preview-recognition.js" <<'JS'
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
Gio.Resource.load('/usr/share/gnome-shell/org.gnome.Shell.Extensions.src.gresource')._register();
const root = ARGV[0];
const {default: Prefs} = await import(`file://${root}/gnome-extension/voicer@local/prefs.js`);
if (typeof Prefs.prototype._agents !== 'undefined') throw new Error('Experimental Agents page must stay off this branch');
const source = Gio.SettingsSchemaSource.new_from_directory(`${root}/gnome-extension/voicer@local/schemas`,
    Gio.SettingsSchemaSource.get_default(), false);
const settings = new Gio.Settings({settings_schema: source.lookup('org.gnome.shell.extensions.voicer', false)});
const app = new Adw.Application({application_id: 'dev.voicer.TestPreferences',
    // Each preview is its own process: a second launch must not activate the first one.
    flags: Gio.ApplicationFlags.NON_UNIQUE});
app.connect('activate', () => {
    const prefs = Object.create(Prefs.prototype);
    prefs._store = {models: [
        {name: 'large-v3-turbo-q5_0', label: 'Whisper Large v3 Turbo', state: 'downloaded'},
        {name: 'small', label: 'Whisper Small', state: 'downloaded'},
        {name: 'parakeet-v3-q8', label: 'Parakeet v3 (Q8)', state: 'downloaded'},
    ], online: true};
    const listeners = [];
    prefs._listen = (_widget, fn) => { listeners.push(fn); fn({}); };
    const storeChanged = () => listeners.forEach(fn => fn({}));
    prefs._svc = {LanguagesRemote: callback => callback([[['en', 'english'], ['de', 'german']]])};
    if (ARGV[1] === 'general') {
        prefs._svc.StatsRemote = callback => callback([[]]);
        const general = new Adw.PreferencesWindow({application: app, title: 'Voicer General', default_width: 640, default_height: 720});
        const page = prefs._general(settings, general);
        general.add(page);
        const rows = [];
        const walk = w => {
            if (w instanceof Adw.PreferencesRow) rows.push(w);
            for (let child = w.get_first_child(); child; child = child.get_next_sibling()) walk(child);
        };
        walk(page);
        const interval = rows.find(row => row.title === 'Processing interval');
        if (interval?.value !== 1.5) throw new Error('Live processing interval default');
        interval.value = 0;
        if (settings.get_double('processing-interval-secs') !== 0) throw new Error('Disable early updates');
        settings.set_double('processing-interval-secs', 2.5);
        if (interval.value !== 2.5) throw new Error('Live interval follows settings');
        settings.set_double('processing-interval-secs', 1.5);
        GLib.file_set_contents(`${GLib.getenv('VOICER_AGENT_DIR')}/out/live-preferences.txt`, 'passed');
        general.present();
        return;
    }
    const recognition = new Adw.PreferencesWindow({application: app, title: 'Voicer Recognition', default_width: 640, default_height: 720});
    const page = prefs._recognition(settings, recognition);
    recognition.add(page);
    const rows = [];
    const walk = widget => {
        if (widget instanceof Adw.PreferencesRow) rows.push(widget);
        for (let child = widget.get_first_child(); child; child = child.get_next_sibling()) walk(child);
    };
    walk(page);
    const language = rows.find(row => row.title === 'Language');
    const auto = rows.find(row => row.title === 'Auto languages');
    const assert = (condition, message) => { if (!condition) throw new Error(message); };
    const cleanup = rows.find(row => row.title === 'Cleanup language');
    const corrections = rows.find(row => row.title === 'Remove fillers and fix spoken corrections');
    assert(cleanup.selected === 0 && cleanup.sensitive, 'Cleanup defaults to Auto');
    cleanup.selected = 1;
    assert(settings.get_string('cleanup-language') === 'en', 'English cleanup choice saved');
    settings.set_string('cleanup-language', 'de');
    assert(cleanup.selected === 2, 'Cleanup follows external settings');
    corrections.active = false;
    assert(!cleanup.sensitive && settings.get_string('cleanup-language') === 'de', 'Disabled cleanup retains its language');
    corrections.active = true;
    assert(language.selected === 0 && !auto.sensitive, `English default and Auto languages disabled: ${language.selected}/${auto.sensitive}/${settings.get_string('model')}/${settings.get_string('language-mode')}`);
    language.selected = 1;
    assert(settings.get_string('language-mode') === 'de' && !auto.sensitive, 'German selection saved');
    const before = settings.get_strv('languages').join(',');
    language.selected = 2;
    assert(auto.sensitive && settings.get_strv('languages').join(',') === before, 'Auto restores languages');
    settings.set_string('language-mode', 'en');
    assert(language.selected === 0 && !auto.sensitive, 'External change updates preferences');
    const model = rows.find(row => row.title === 'Model');
    const vocabulary = rows.find(row => row.title.startsWith('Vocabulary hint'));
    model.selected = 2;
    assert(settings.get_string('model') === 'parakeet-v3-q8', 'Parakeet selectable in the model picker');
    assert(language.selected === 2 && !language.sensitive && !auto.sensitive && !vocabulary.sensitive,
        'Parakeet uses automatic language and disables unsupported hints');
    assert(settings.get_string('language-mode') === 'en', 'Whisper language setting retained');
    assert(cleanup.sensitive && cleanup.selected === 2, 'Cleanup language remains available for Parakeet');
    cleanup.selected = 1;
    model.selected = 1;
    assert(settings.get_string('model') === 'small' && language.sensitive && vocabulary.sensitive && language.selected === 0,
        'Switching back restores Whisper controls');
    assert(cleanup.selected === 1, 'Cleanup language survives model switches');
    model.selected = 2;
    // A failed switch keeps the loaded engine: its controls stay usable, and Model says why.
    const loaded = name => { prefs._store.models = prefs._store.models.map(m => ({...m, active: m.name === name})); };
    loaded('small');
    prefs._store.state = 'error';
    storeChanged();
    assert(language.sensitive && vocabulary.sensitive && model.subtitle.includes('could not be loaded') &&
        model.subtitle.includes('Still using Whisper Small'), `Failed switch to Parakeet keeps Whisper controls: ${model.subtitle}`);
    prefs._store.state = 'loading';
    storeChanged();
    assert(model.subtitle === 'Loading Parakeet v3 (Q8)…', `Switch in progress: ${model.subtitle}`);
    loaded('parakeet-v3-q8');
    prefs._store.state = 'ready';
    storeChanged();
    assert(!language.sensitive && !vocabulary.sensitive && model.subtitle.startsWith('Choose Whisper or Parakeet'),
        'Completed switch shows Parakeet controls');
    model.selected = 1;
    prefs._store.state = 'error';
    storeChanged();
    assert(!language.sensitive && !auto.sensitive && !vocabulary.sensitive && model.subtitle.includes('Still using Parakeet'),
        `Failed switch to Whisper keeps Parakeet controls: ${model.subtitle}`);
    loaded('small');
    prefs._store.state = 'ready';
    storeChanged();
    model.selected = 2;
    GLib.file_set_contents(`${GLib.getenv('VOICER_AGENT_DIR')}/out/language-preferences.txt`, 'passed');
    recognition.present();
});
app.run([]);
JS
app env GI_TYPELIB_PATH="/usr/lib64/gnome-shell/girepository-1.0:${GI_TYPELIB_PATH:-}" \
    LD_LIBRARY_PATH="/usr/lib64/gnome-shell:${LD_LIBRARY_PATH:-}" gjs -m "$O/preview-recognition.js" "$PWD"
sleep 1
check "language preferences save and follow settings" passed "$(cat "$O/language-preferences.txt" 2>/dev/null)"
check "Recognition preferences page opens" yes \
    "$(ev "global.get_window_actors().some(a => a.meta_window.get_title() === 'Voicer Recognition') ? 'yes' : 'no'")"
shot language-preferences >/dev/null
E "const w = global.display.focus_window; if (w && w.get_title() !== 'A') w.delete(global.get_current_time()); 'ok'" >/dev/null

app env GI_TYPELIB_PATH="/usr/lib64/gnome-shell/girepository-1.0:${GI_TYPELIB_PATH:-}" \
    LD_LIBRARY_PATH="/usr/lib64/gnome-shell:${LD_LIBRARY_PATH:-}" gjs -m "$O/preview-recognition.js" "$PWD" general
sleep 1
check "live processing preferences save and follow settings" passed "$(cat "$O/live-preferences.txt" 2>/dev/null)"
shot live-preferences >/dev/null

errors=$(grep -Ec "JS ERROR|Exception in callback for signal: Preview|Gjs-CRITICAL.*already disposed" "$VOICER_AGENT_DIR/shell.log")
check "no JS errors" 0 "$errors"
agents/session.sh stop >/dev/null
echo "$fails failure(s)"
exit "$fails"
