"""codync-screen on a real GNOME without a login or a monitor: gnome.py <codync-screen>.

Starts a headless GNOME Shell on a bus of its own, stands in for codync-host on screen.sock, approves the sharing
dialog as a person would (clicks sent by the compositor itself) and checks what bots rely on: a still, clicks landing
where they were aimed, the approval surviving a restart where the desktop remembers it, and GNOME's fractional scaling.
Needs gnome-shell, xdg-desktop-portal-gnome, PipeWire with WirePlumber, GTK 4 and PyGObject.
"""

import base64
import contextlib
import json
import os
import queue
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
WIDTH, HEIGHT = 1920, 1080
ESCAPE, CONTROL, LEFT = 0xFF1B, 0xFFE3, 0x110


def wait(what, check, seconds=30):
    end = time.time() + seconds
    while time.time() < end:
        found = check()
        if found:
            return found
        time.sleep(0.1)
    raise SystemExit(f"FAIL: no {what} within {seconds} s")


def passed(what):
    print(f"ok: {what}", flush=True)


class Compositor:
    """The person at the computer: Mutter's own D-Bus, which the sharing dialog can't be skipped with."""

    REMOTE, CAST, CONFIG = "org.gnome.Mutter.RemoteDesktop", "org.gnome.Mutter.ScreenCast", "org.gnome.Mutter.DisplayConfig"

    def __init__(self):
        from gi.repository import Gio, GLib

        self.variant = GLib.Variant
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)

    def call(self, name, path, interface, method, signature=None, *args):
        body = self.variant(signature, args) if signature else None
        return self.bus.call_sync(name, path, interface, method, body, None, 0, 10_000, None).unpack()

    def monitors(self):
        try:
            return self.call(self.CONFIG, "/org/gnome/Mutter/DisplayConfig", self.CONFIG, "GetCurrentState")
        except Exception:  # not up yet
            return None

    def act(self, clicks=(), keys=()):
        """Clicks at pixels of the monitor (`("ctrl", x, y)` holds Ctrl) and presses keys, as one person at the desk."""
        session = self.call(self.REMOTE, "/org/gnome/Mutter/RemoteDesktop", self.REMOTE, "CreateSession")[0]
        ident = self.call(self.REMOTE, session, "org.freedesktop.DBus.Properties", "Get", "(ss)", f"{self.REMOTE}.Session", "SessionId")[0]
        cast = self.call(self.CAST, "/org/gnome/Mutter/ScreenCast", self.CAST, "CreateSession", "(a{sv})", {"remote-desktop-session-id": self.variant("s", ident)})[0]
        connector = self.monitors()[1][0][0][0]
        stream = self.call(self.CAST, cast, f"{self.CAST}.Session", "RecordMonitor", "(sa{sv})", connector, {})[0]

        def send(method, signature, *args):
            self.call(self.REMOTE, session, f"{self.REMOTE}.Session", method, signature, *args)

        self.call(self.REMOTE, session, f"{self.REMOTE}.Session", "Start")
        time.sleep(0.5)
        for key in keys:
            send("NotifyKeyboardKeysym", "(ub)", key, True)
            send("NotifyKeyboardKeysym", "(ub)", key, False)
        if clicks:
            # The first motion of a session wakes its pointer up.
            send("NotifyPointerMotionAbsolute", "(sdd)", stream, 5.0, HEIGHT - 5.0)
            time.sleep(0.5)
        for held, x, y in clicks:
            if held:
                send("NotifyKeyboardKeysym", "(ub)", CONTROL, True)
            send("NotifyPointerMotionAbsolute", "(sdd)", stream, float(x), float(y))
            time.sleep(0.3)
            send("NotifyPointerButton", "(ib)", LEFT, True)
            time.sleep(0.1)
            send("NotifyPointerButton", "(ib)", LEFT, False)
            if held:
                send("NotifyKeyboardKeysym", "(ub)", CONTROL, False)
            time.sleep(0.5)
        self.call(self.REMOTE, session, f"{self.REMOTE}.Session", "Stop")

    def scale(self, factor):
        """One monitor at `factor`, in logical pixels: GNOME's layout with fractional scaling on."""
        serial, monitors, _, properties = self.monitors()
        spec, modes, _ = monitors[0]
        mode = next(m[0] for m in modes if m[6].get("is-current"))
        layout = {"layout-mode": self.variant("u", 1)} if properties.get("supports-changing-layout-mode") else {}
        self.call(self.CONFIG, "/org/gnome/Mutter/DisplayConfig", self.CONFIG, "ApplyMonitorsConfig", "(uua(iiduba(ssa{sv}))a{sv})",
                  serial, 1, [(0, 0, factor, 0, True, [(spec[0], mode, {})])], layout)


class Host:
    """codync-host's side of screen.sock: starts the helper, as its parent, and asks it things."""

    def __init__(self, program, home):
        self.program, self.home = program, home
        path = home / "screen.sock"
        path.unlink(missing_ok=True)
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(path))
        self.listener.listen()
        self.listener.settimeout(30)
        self.helper, self.status, self.last_id = None, {}, 0

    def start(self):
        self.status, self.replies = {}, queue.Queue()
        self.helper = subprocess.Popen([self.program], env={**os.environ, "CODYNC_HOME": str(self.home)})
        self.link, _ = self.listener.accept()
        threading.Thread(target=self.read, args=(self.link.makefile(), self.replies), daemon=True).start()
        wait("status from the helper", lambda: self.status)

    def stop(self):
        self.helper.kill()
        self.helper.wait()
        self.link.close()

    def read(self, lines, replies):
        for line in lines:
            message = json.loads(line)
            if message.get("method") == "status":
                self.status = message["params"]
            elif "id" in message:
                replies.put(message)

    def send(self, method, **params):
        self.last_id += 1
        self.link.sendall((json.dumps({"jsonrpc": "2.0", "id": self.last_id, "method": method, "params": params}) + "\n").encode())

    def answer(self, seconds=60):
        reply = self.replies.get(timeout=seconds)
        if "error" in reply:
            raise SystemExit(f"FAIL: the helper answered {reply['error']}")
        return reply["result"]

    def ask(self, method, **params):
        self.send(method, **params)
        return self.answer()

    def granted(self):
        return self.status.get("capture") and self.status.get("input")


def clicks_land(host, compositor, log, scale):
    """A click at a point of the picture arrives at that point of the window, which counts in logical pixels."""
    display = host.status["displays"][0]
    window = subprocess.Popen([sys.executable, HERE / "target.py", log])
    try:
        wait("window", lambda: log.exists() and "shown" in log.read_text())
        compositor.act(keys=[ESCAPE])  # the overview a new session opens with
        time.sleep(2)
        shot = base64.b64decode(host.ask("screenshot", display=display["id"], width=1280, height=720)["data"])
        assert shot[:2] == b"\xff\xd8", "the still isn't a JPEG"
        # The same spot of the monitor, as a share of the picture.
        for across, down in ((0.25, 0.3), (0.75, 0.8)):
            want = (WIDTH / scale * across, HEIGHT / scale * down)
            host.ask("input", display=display["id"], event={"type": "move", "x": 5, "y": 5})
            seen = log.read_text().count("click")
            host.ask("input", display=display["id"], event={
                "type": "click", "x": display["width"] * across, "y": display["height"] * down, "button": "left", "count": 1, "modifiers": []})
            wait(f"click at {want}", lambda: log.read_text().count("click") > seen, 10)
            x, y = map(float, log.read_text().split()[-2:])
            assert abs(x - want[0]) < 3 and abs(y - want[1]) < 3, f"aimed at {want}, landed at {(x, y)} (display {display})"
    finally:
        window.kill()
        window.wait()
        log.unlink(missing_ok=True)


def inside(program, work):
    version = int(subprocess.check_output(["gnome-shell", "--version"], text=True).split()[2].split(".")[0])
    subprocess.run(["gsettings", "set", "org.gnome.mutter", "experimental-features", "['scale-monitor-framebuffer']"], check=True)
    logs = open(work / "session.log", "w")
    started = [subprocess.Popen(command, stdout=logs, stderr=logs) for command in (["pipewire"], ["wireplumber"])]
    started.append(subprocess.Popen(["gnome-shell", "--headless", "--wayland", "--no-x11", "--wayland-display", os.environ["WAYLAND_DISPLAY"],
                                     "--virtual-monitor", f"{WIDTH}x{HEIGHT}"], stdout=logs, stderr=logs, env={**os.environ, "WAYLAND_DISPLAY": ""}))
    home = work / "codync"
    home.mkdir()
    try:
        compositor = Compositor()
        wait("GNOME Shell", compositor.monitors, 60)
        compositor.act(keys=[ESCAPE])
        host = Host(program, home)
        host.start()
        assert not host.granted(), "shared without an approval"
        host.send("requestPermission", permission="portal")
        time.sleep(8)  # the dialog, drawn by a portal that starts on demand
        compositor.act(clicks=DIALOG[version])
        host.answer()
        wait("approval", host.granted)
        passed(f"GNOME {version}: approved once, {host.status['portal']}")
        clicks_land(host, compositor, work / "clicks", 1)
        passed("clicks land where they were aimed")

        host.stop()
        remembered = home / "screen-restore-token"
        remembered.write_text(str(uuid.uuid4()))
        host.start()
        wait("restoring the approval", lambda: host.status.get("portal") == "reopening")
        wait("word that a person has to approve", lambda: host.status.get("portal") is None, 20)
        assert not host.granted(), "shared without an approval"
        host.send("requestPermission", permission="portal")
        time.sleep(1)
        compositor.act(clicks=DIALOG[version])
        host.answer()
        wait("approval", host.granted)
        passed("an approval the desktop forgot asks with one dialog, and says it waits for a person")

        host.stop()
        if version < 46:
            remembered.unlink(missing_ok=True)
        host.start()
        if version < 46:
            time.sleep(5)
            assert not host.granted(), "a desktop that remembers nothing was shared by itself"
            passed("after a restart it waits for a person")
            return
        wait("approval restored by itself", host.granted)
        passed("after a restart it shares again with no dialog")
        host.stop()
        compositor.scale(2.0)
        time.sleep(2)
        host.start()
        wait("approval restored by itself", host.granted)
        clicks_land(host, compositor, work / "clicks", 2)
        passed("clicks land where they were aimed at 200 % with fractional scaling on")
    except BaseException:
        print((work / "session.log").read_text()[-4000:], file=sys.stderr)
        raise
    finally:
        if "host" in locals() and host.helper:
            host.helper.kill()
        for process in reversed(started):
            process.terminate()


# The dialog of each GNOME on this monitor (the only one, so it is picked already): allow interaction, share.
DIALOG = {
    42: [(False, 1148, 626), (False, 1173, 428)],
    46: [(False, 1216, 462), (False, 1242, 328)],
}

if __name__ == "__main__":
    program = str(Path(sys.argv[1]).resolve())
    if len(sys.argv) > 2:
        inside(program, Path(sys.argv[2]))
    else:
        work = Path(tempfile.mkdtemp(prefix="codync-gnome-"))
        runtime = work / "run"
        runtime.mkdir(mode=0o700)
        env = {k: v for k, v in os.environ.items() if k not in ("DISPLAY", "DBUS_SESSION_BUS_ADDRESS")}
        env |= {
            "XDG_RUNTIME_DIR": str(runtime), "XDG_CURRENT_DESKTOP": "GNOME", "XDG_SESSION_TYPE": "wayland", "WAYLAND_DISPLAY": "codync-e2e",
            "XDG_DATA_HOME": str(work / "data"), "XDG_CONFIG_HOME": str(work / "config"), "XDG_CACHE_HOME": str(work / "cache"),
            "GSETTINGS_BACKEND": "keyfile", "GDK_BACKEND": "wayland",
        }
        try:
            sys.exit(subprocess.run(["dbus-run-session", "--", sys.executable, __file__, program, str(work)], env=env).returncode)
        finally:
            # The portal's document mount in there may be going away: rmtree raises that even so.
            with contextlib.suppress(OSError):
                shutil.rmtree(work, ignore_errors=True)
