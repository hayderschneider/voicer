#!/usr/bin/env python3
"""Paste target for tests: a GTK 4 window (title = argv[1]) with a text view whose contents
are written to argv[2] on every change. Enter shows up as a newline."""
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402

title, out = sys.argv[1], sys.argv[2]


def activate(app):
    win = Gtk.ApplicationWindow(application=app, title=title, default_width=500, default_height=200)
    view = Gtk.TextView()
    buf = view.get_buffer()

    def changed(b):
        with open(out, "w") as f:
            f.write(b.get_text(b.get_start_iter(), b.get_end_iter(), False))

    buf.connect("changed", changed)
    changed(buf)
    win.set_child(view)
    win.present()
    view.grab_focus()


app = Gtk.Application(application_id=f"dev.voicer.Target.{title}")
app.connect("activate", activate)
app.run([])
