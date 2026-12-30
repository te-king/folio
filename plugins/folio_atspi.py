"""Narrow AT-SPI adapter for an explicitly chosen single-window application."""
import contextlib
import time

import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib

from folio_plugin import Reading, Rejected, Session, serve, serve_glib_sidecar

Role, State = Atspi.Role, Atspi.StateType
SKIP = (Role.PASSWORD_TEXT, Role.TEXT, Role.ENTRY, Role.DOCUMENT_WEB)
NUMERIC = (Role.SLIDER, Role.SPIN_BUTTON)


def children(node, limit):
    count = node.get_child_count()
    if not 0 <= count <= limit:
        raise Rejected("Too many accessible objects. Use an app-specific integration.")
    for i in range(count):
        child = node.get_child_at_index(i)
        if child is not None:
            yield child


def dispatch_events():
    context = GLib.MainContext.default()
    for _ in range(32):
        if not context.iteration(False):
            return


def visible_window(app, pid):
    app.clear_cache()
    matches = [node for node in children(app, 32) if node.get_state_set().contains(State.SHOWING)]
    if len(matches) > 1:
        raise Rejected("Multiple accessible windows. Close extra windows and refresh.")
    if matches:
        node = matches[0]
        if node.get_process_id() != pid or node.get_role() not in (Role.FRAME, Role.WINDOW):
            raise Rejected("Return to the main window and refresh.")
        return node


def window_for(pid):
    # Registration can trail the first Wayland frame.
    deadline = time.monotonic() + 2.5
    while True:
        dispatch_events()
        windows = []
        for app in children(Atspi.get_desktop(0), 256):
            if app.get_process_id() == pid:
                window = visible_window(app, pid)
                if window is not None:
                    windows.append(window)
        if len(windows) > 1:
            raise Rejected("Multiple accessible windows. Close extra windows and refresh.")
        if windows:
            return windows[0]
        if time.monotonic() >= deadline:
            raise Rejected("No accessible window for this process. Check the AT-SPI bridge.")
        time.sleep(.05)


def control(node, number):
    states = node.get_state_set()
    # get_value_iface also works with AT-SPI 2.52, before is_value was exposed.
    if (not all(states.contains(s) for s in (State.ENABLED, State.SENSITIVE,
                                             State.SHOWING, State.VISIBLE))
            or any(states.contains(s) for s in (State.READ_ONLY, State.DEFUNCT, State.STALE))
            or node.get_value_iface() is None):
        return None
    fields = (node.get_minimum_value(), node.get_maximum_value(),
              node.get_minimum_increment(), node.get_current_value())
    if not all(x.is_integer() for x in fields):
        return None
    low, high, step, value = map(int, fields)
    if (not -1000000 <= low <= value <= high <= 1000000 or low == high
            or step <= 0 or (high-low) % step or (value-low) % step):
        return None
    label = " ".join((node.get_name() or "").split())
    if not label or len(label) > 40:
        return None
    return dict(name=f"value{number}", label=label, min=low, max=high, step=step, value=value)


class ControlWatch:
    """One app registration. Only the inspected objects can trigger a value read."""
    VALUE = "object:property-change:accessible-value"
    EVENTS = (VALUE, "object:state-changed:showing", "object:state-changed:visible",
              "object:state-changed:sensitive", "object:state-changed:enabled",
              "object:state-changed:read-only", "window:create", "window:destroy")

    def __init__(self, reading, changed):
        self.pid, self.window, self.targets = reading.identity
        self.controls = reading.controls
        self.app = self.window.get_application()
        self.changed = changed
        self.registered = []
        self.pending = self.revoked = False
        self.echo = None

    def start(self):
        if (not self.targets or self.app is None or self.app.get_process_id() != self.pid
                or self.app.get_role() != Role.APPLICATION):
            return False
        try:
            self.listener = Atspi.EventListener.new(self.event)
            for name in self.EVENTS:
                if not self.listener.register_with_app(name, [], self.app):
                    return False
                self.registered.append(name)
            return True
        except (AttributeError, GLib.Error, NotImplementedError):
            return False

    def close(self):
        self.revoked = True
        for name in self.registered:
            with contextlib.suppress(GLib.Error):
                self.listener.deregister(name)
        self.registered.clear()
        self.listener = None

    def event(self, event, *_):
        # Never inspect payloads, walk the tree or perform an AT-SPI call here.
        if self.revoked or event.sender != self.app:
            return
        if event.type == self.VALUE:
            if event.source not in self.targets:
                return
            if event.source == self.echo:
                self.echo = None
                return
        elif (event.type.startswith("window:") or event.source in self.targets
              or event.source == self.window):
            # Even a transient second window or a control losing permission
            # requires fresh inspection. Do not rearm on a later restore.
            self.revoked = True
        else:
            return
        if not self.pending:
            self.pending = True
            self.changed()

    def check(self):
        if self.pending or self.revoked:
            raise Rejected("The accessible control changed. Inspect the app again.")

    def attached(self, node):
        for _ in range(10):
            node = node.get_parent()
            if node == self.window:
                return True
            if node is None or node.get_process_id() != self.pid or node.get_role() in SKIP:
                return False
        return False

    def refresh(self, pid):
        # A notice can read the granted controls, never newly discovered ones.
        dispatch_events()
        self.pending = False
        if (self.revoked or pid != self.pid or self.app.get_process_id() != pid
                or visible_window(self.app, pid) != self.window):
            raise Rejected("The accessible window changed. Inspect the app again.")
        controls = []
        for i, node in enumerate(self.targets, 1):
            if (node.get_process_id() != pid or node.get_role() not in NUMERIC
                    or not self.attached(node)):
                raise Rejected("The accessible control moved. Inspect the app again.")
            spec = control(node, i)
            # Keep changed labels and limits local until a new inspection.
            if spec is None or spec != dict(self.controls[i - 1], value=spec["value"]):
                raise Rejected("The accessible control changed. Inspect the app again.")
            controls.append(spec)
        self.check()
        return snapshot(pid, self.window, self.targets, controls)


def snapshot(pid, window, targets, controls):
    facts = (["Change one control at a time."] if controls else
             ["No supported, labelled whole-number sliders or spin buttons."])
    return Reading((pid, window, tuple(targets)), "App controls",
                   "Accessibility · AT-SPI", controls, facts, reversible=bool(controls))


class AccessibleControls:
    def __init__(self):
        self.window = self.watch = None

    @property
    def subscribed(self):
        return self.watch is not None

    def stop_watching(self):
        if self.watch is not None:
            self.watch.close()
            self.watch = None

    def inspect_live(self, pid):
        self.stop_watching()
        reading = self.read(pid)
        watch = ControlWatch(reading, self.changed)
        if not watch.start():
            watch.close()
            return reading
        self.watch = watch
        # Close the gap between discovery and event registration.
        return self.refresh(pid)

    def refresh(self, pid):
        try:
            return self.watch.refresh(pid)
        except Exception:
            # Failed refresh retires the host binding and its subscription.
            self.stop_watching()
            raise

    def read(self, pid):
        # Explicit inspections and reviewed writes still perform full
        # discovery, including ambiguous labels and sibling windows.
        window = window_for(pid)
        if self.watch is not None:
            self.watch.check()
        if self.window is not None and window != self.window:
            raise Rejected("The accessible window was replaced. Reopen the application.")
        self.window = window
        pending = [(window, 0)]
        controls, targets = [], []
        budget = 256
        deadline = time.monotonic() + 2
        while pending:
            node, depth = pending.pop()
            budget -= 1
            if budget < 0 or depth > 10 or time.monotonic() > deadline:
                raise Rejected("The accessible tree is too complex for this adapter.")
            if node.get_process_id() != pid:
                continue
            role = node.get_role()
            if role in SKIP:
                continue
            if role in NUMERIC:
                spec = control(node, len(controls) + 1)
                if spec:
                    if len(controls) == 8 or any(c["label"] == spec["label"] for c in controls):
                        raise Rejected("Too many or ambiguous controls. Use an app integration.")
                    controls.append(spec)
                    targets.append(node)
            else:
                pending.extend((child, depth + 1) for child in reversed(
                    list(children(node, budget - len(pending)))))
        return snapshot(pid, window, targets, controls)

    def change(self, reading, values):
        changed = [(i, c) for i, c in enumerate(reading.controls)
                   if c["value"] != values[c["name"]]]
        if len(changed) != 1:
            raise Rejected("Change one accessible control at a time.")
        return changed[0]

    def preview(self, reading, values):
        self.change(reading, values)
        return "Set the selected value through AT-SPI. The app may react immediately."

    def commit(self, reading, values):
        i, spec = self.change(reading, values)
        pid, _, targets = reading.identity
        node = targets[i]
        if (node.get_process_id() != pid or node.get_role() not in NUMERIC
                or control(node, i + 1) != spec):
            raise Rejected("The accessible control changed. Refresh and review again.")
        if self.watch is not None:
            self.watch.check()
            self.watch.echo = node
        try:
            if not node.set_current_value(float(values[spec["name"]])):
                raise Rejected("The application declined the value. Check the app and refresh.")
            if self.watch is not None:
                # GTK delivers the write's signal over D-Bus. Consume only the
                # first matching echo, then verify the values via Session.
                dispatch_events()
        finally:
            if self.watch is not None:
                self.watch.echo = None


def main(*, live):
    Atspi.init()
    Atspi.set_timeout(600, 1200)
    provider = AccessibleControls()
    if not live:
        return serve(provider)
    loop = GLib.MainLoop()
    provider.changed = serve_glib_sidecar(GLib, Session(provider, live=True), loop)
    try:
        loop.run()
    finally:
        provider.stop_watching()
