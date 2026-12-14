#!/usr/bin/env python3
"""Stand-in for the voicer service on the nested session's private bus (test only).

Owns dev.voicer.Daemon, answers the calls the extension makes, records the ones that would
record or paste (Toggle, ToggleSend, Cancel, Repaste) and adds test methods:

  TestPaste(text, enter, refocus) -> s   forward a Paste to the shell, as the real service does
  TestEnter(refocus) -> b                forward an Enter
  TestCopy(text)                         forward a Copy
  TestState(state, msg)                  emit Changed (e.g. "recording", to set the start window)
  Calls() -> as                          the recorded calls, oldest first
  Configured() -> a{sv}                  the settings received through Configure so far

Settings() answers with values that differ from the schema defaults (as an imported old
config.toml would), so the first-connect import can be checked.
"""
from gi.repository import Gio, GLib

XML = """
<node>
  <interface name="dev.voicer.Daemon">
    <method name="Hold"><arg type="b" direction="in"/></method>
    <method name="Toggle"/><method name="ToggleSend"/><method name="Cancel"/><method name="Repaste"/>
    <method name="Status"><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
    <method name="Level"><arg type="d" direction="out"/></method>
    <method name="Info"><arg type="s" direction="out"/></method>
    <method name="Features"><arg type="a{sv}" direction="out"/></method>
    <method name="Settings"><arg type="a{sv}" direction="out"/></method>
    <method name="Configure"><arg type="a{sv}" direction="in"/></method>
    <method name="Configured"><arg type="a{sv}" direction="out"/></method>
    <method name="Stats"><arg type="a(suu)" direction="out"/></method>
    <method name="ClearStats"/>
    <method name="Attach"/>
    <method name="TestReject"><arg type="s" direction="in"/></method>
    <method name="RecentDictations"><arg type="a(us)" direction="out"/></method>
    <method name="SpokenDictations"><arg type="a(us)" direction="out"/></method>
    <method name="TestSpoken"><arg type="a(us)" direction="in"/></method>
    <method name="CorrectDictation"><arg type="u" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="a(ss)" direction="out"/></method>
    <method name="RememberChoices"><arg type="as" direction="in"/><arg type="a(ss)" direction="in"/><arg type="u" direction="out"/></method>
    <method name="RetryAvailable"><arg type="b" direction="out"/></method>
    <method name="Retry"/><method name="DiscardRetry"/>
    <method name="TestRecovery"><arg type="a(us)" direction="in"/><arg type="b" direction="in"/></method>
    <method name="Learned"><arg type="as" direction="out"/><arg type="a(ss)" direction="out"/></method>
    <method name="TestPaste"><arg type="s" direction="in"/><arg type="b" direction="in"/><arg type="b" direction="in"/><arg type="s" direction="out"/></method>
    <method name="TestEnter"><arg type="b" direction="in"/><arg type="b" direction="out"/></method>
    <method name="TestPasteLive"><arg type="s" direction="in"/><arg type="s" direction="out"/></method>
    <method name="TestCopy"><arg type="s" direction="in"/></method>
    <method name="TestPreview"><arg type="s" direction="in"/></method>
    <signal name="Preview"><arg type="s"/></signal>
    <method name="TestState"><arg type="s" direction="in"/><arg type="s" direction="in"/></method>
    <method name="Calls"><arg type="as" direction="out"/></method>
    <signal name="Changed"><arg type="s"/><arg type="s"/></signal>
  </interface>
</node>"""
PATH = "/dev/voicer/Daemon"
IFACE = "dev.voicer.Daemon"
SHELL_PATH = "/org/gnome/Shell/Extensions/Voicer"
SHELL_IFACE = "org.gnome.Shell.Extensions.Voicer"

calls = []
configured = {}
recent = []
spoken = []
retry_available = False
learned = ([], [])
IMPORTED = {
    "model": GLib.Variant("s", "small"),
    "chunk-pause-secs": GLib.Variant("d", 0.9),
    "languages": GLib.Variant("as", ["de"]),
    "corrections": GLib.Variant("b", False),
    "max-secs": GLib.Variant("i", 120),
}
shell = None
reject = ""
bus = None


def forward(inv, method, args, reply_type):
    if shell is None:
        inv.return_dbus_error("org.freedesktop.DBus.Error.Failed", "no shell attached")
        return

    def done(conn, res):
        try:
            inv.return_value(conn.call_finish(res))
        except GLib.Error as e:
            inv.return_dbus_error("org.freedesktop.DBus.Error.Failed", e.message)

    bus.call(shell, SHELL_PATH, SHELL_IFACE, method, args,
             GLib.VariantType(reply_type) if reply_type else None,
             Gio.DBusCallFlags.NONE, 5000, None, done)


def on_call(conn, sender, path, iface, method, params, inv):
    global shell, recent, spoken, retry_available, learned, reject
    args = params.unpack()
    if method == "TestReject":
        reject = args[0]
        inv.return_value(None)
        return
    if method == reject:
        inv.return_dbus_error("org.freedesktop.DBus.Error.AccessDenied", "Test rejection")
        return
    if method == "Hold":
        calls.append("HoldDown" if args[0] else "HoldUp")
        inv.return_value(None)
    elif method in ("Toggle", "ToggleSend", "Cancel", "Repaste"):
        calls.append(method if not args else f"{method}{args}")
        inv.return_value(None)
    elif method == "Attach":
        shell = sender
        calls.append("Attach")
        inv.return_value(None)
    elif method == "Status":
        inv.return_value(GLib.Variant("(ss)", ("ready", "")))
    elif method == "RecentDictations":
        calls.append(method)
        inv.return_value(GLib.Variant("(a(us))", (recent,)))
    elif method == "SpokenDictations":
        calls.append(method)
        inv.return_value(GLib.Variant("(a(us))", (spoken,)))
    elif method == "TestSpoken":
        spoken = args[0]
        inv.return_value(None)
    elif method == "CorrectDictation":
        calls.append(method)
        entry_id, original, corrected = args
        found = next((i for i, entry in enumerate(recent) if entry[0] == entry_id), None)
        if found is None or recent[found][1] != original:
            inv.return_dbus_error("org.freedesktop.DBus.Error.Failed", "Dictation changed")
            return
        recent[found] = (entry_id, corrected)
        pairs = [("Cloud", "Claude")] if "Cloud" in original and "Claude" in corrected else []
        inv.return_value(GLib.Variant("(a(ss))", (pairs,)))
    elif method == "RememberChoices":
        calls.append(method)
        learned = args
        inv.return_value(GLib.Variant("(u)", (sum(map(len, args)),)))
    elif method == "Learned":
        inv.return_value(GLib.Variant("(asa(ss))", learned))
    elif method == "RetryAvailable":
        inv.return_value(GLib.Variant("(b)", (retry_available,)))
    elif method == "TestRecovery":
        recent, retry_available = args
        spoken = []
        inv.return_value(None)
    elif method == "Retry":
        calls.append(method)
        retry_available = False
        forward(inv, "Copy", GLib.Variant("(s)", ("recovered tail ",)), None)
        conn.emit_signal(None, PATH, IFACE, "Changed", GLib.Variant("(ss)", ("done", "Recovered – Ctrl+V")))
    elif method == "DiscardRetry":
        calls.append(method)
        retry_available = False
        conn.emit_signal(None, PATH, IFACE, "Changed", GLib.Variant("(ss)", ("done", "Recording discarded")))
        inv.return_value(None)
    elif method == "Level":
        inv.return_value(GLib.Variant("(d)", (0.0,)))
    elif method == "Info":
        inv.return_value(GLib.Variant("(s)", ("fake · CPU",)))
    elif method == "Features":
        model = configured.get("model", GLib.Variant("s", "small")).unpack()
        hints = model != "parakeet-v3-q8"
        inv.return_value(GLib.Variant("(a{sv})", ({
            "vad": GLib.Variant("b", True),
            "fixed_language": GLib.Variant("b", hints),
            "recognition_prompt": GLib.Variant("b", hints),
        },)))
    elif method == "Settings":
        inv.return_value(GLib.Variant("(a{sv})", (IMPORTED,)))
    elif method == "Configure":
        values = params.get_child_value(0)
        for i in range(values.n_children()):
            entry = values.get_child_value(i)
            configured[entry.get_child_value(0).get_string()] = entry.get_child_value(1).get_variant()
        calls.append(f"Configure({values.n_children()})")
        inv.return_value(None)
    elif method == "Configured":
        inv.return_value(GLib.Variant("(a{sv})", (configured,)))
    elif method == "TestPaste":
        forward(inv, "Paste", GLib.Variant("(sbb)", args), "(s)")
    elif method == "TestEnter":
        forward(inv, "Enter", GLib.Variant("(b)", args), "(b)")
    elif method == "TestPasteLive":
        forward(inv, "PasteLive", GLib.Variant("(s)", args), "(s)")
    elif method == "TestCopy":
        forward(inv, "Copy", GLib.Variant("(s)", args), None)
    elif method == "TestPreview":
        assert shell
        conn.emit_signal(shell, PATH, IFACE, "Preview", GLib.Variant("(s)", args))
        inv.return_value(None)
    elif method == "TestState":
        conn.emit_signal(None, PATH, IFACE, "Changed", GLib.Variant("(ss)", args))
        inv.return_value(None)
    elif method == "Stats":
        today = GLib.DateTime.new_now_local()
        days = [(today.add_days(-d).format("%F"), n, s)
                for d, n, s in ((5, 300, 130), (2, 2400, 1030), (1, 890, 380), (0, 1240, 610))]
        inv.return_value(GLib.Variant("(a(suu))", (days,)))
    elif method == "ClearStats":
        calls.append("ClearStats")
        inv.return_value(None)
    elif method == "Calls":
        inv.return_value(GLib.Variant("(as)", (calls,)))
    else:
        inv.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method)


def on_bus(conn, _name):
    global bus
    bus = conn
    info = Gio.DBusNodeInfo.new_for_xml(XML).interfaces[0]
    conn.register_object(PATH, info, on_call, None, None)


Gio.bus_own_name(Gio.BusType.SESSION, "dev.voicer.Daemon", Gio.BusNameOwnerFlags.NONE,
                 on_bus, lambda *_: print("fake service ready", flush=True),
                 lambda *_: print("lost dev.voicer.Daemon", flush=True))
GLib.MainLoop().run()
