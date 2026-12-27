"""A window covering the monitor that writes down each click it gets, in its own (logical) coordinates: target.py <log>."""

import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gtk  # noqa: E402

LOG = open(sys.argv[1], "a", buffering=1)


def activate(app):
    window = Gtk.ApplicationWindow(application=app)
    area = Gtk.DrawingArea()
    click = Gtk.GestureClick()
    click.connect("pressed", lambda _gesture, _count, x, y: print(f"click {x:.1f} {y:.1f}", file=LOG))
    area.add_controller(click)
    window.set_child(area)
    window.fullscreen_on_monitor(Gdk.Display.get_default().get_monitors().get_item(0))
    window.present()
    print("shown", file=LOG)


app = Gtk.Application(application_id="dev.codync.screen.e2e")
app.connect("activate", activate)
app.run([])
