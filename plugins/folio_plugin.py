"""Small reference SDK for Folio interaction providers (Python 3.10+)."""
from copy import deepcopy
from dataclasses import dataclass, field, replace
import json
import os
import secrets
import select
import socket
import sys
import unicodedata

VERSION = 1
MAX_FRAME = 32768


class Rejected(Exception):
    """A safe, human-readable explanation for the user."""


def valid_property(spec, value):
    kind = spec.get("type", "integer")
    if kind == "integer":
        return (type(value) is int and spec["min"] <= value <= spec["max"]
                and spec["step"] > 0 and (value - spec["min"]) % spec["step"] == 0)
    if kind == "boolean":
        return type(value) is bool
    if kind == "choice":
        return type(value) is str and any(row["id"] == value for row in spec["options"])
    if kind == "text":
        return (type(value) is str and len(value) <= spec["max_length"] <= 160
                and (not value or bool(value.strip()))
                and all(unicodedata.category(c) != "Cc" and c not in "\u202a\u202b\u202c\u202d\u202e\u2066\u2067\u2068\u2069"
                        for c in value))
    return False


def valid_selection(spec, ids):
    mode = spec["selection"]["mode"]
    return (type(ids) is list and (mode == "multiple" or (mode == "single" and len(ids) == 1))
            and len(ids) <= len(spec["items"])
            and ids == [row["id"] for row in spec["items"] if row["id"] in ids])


@dataclass(frozen=True)
class Reading:
    # Identity stays local. Use stable references to the document and selection.
    identity: object
    title: str
    context: str
    controls: list[dict] = field(default_factory=list)
    facts: list[str] = field(default_factory=list)
    reversible: bool = False
    metrics: list[dict] = field(default_factory=list)
    properties: list[dict] = field(default_factory=list)
    collections: list[dict] = field(default_factory=list)
    actions: list[dict] = field(default_factory=list)

    def frozen(self):
        # App-owned arrays may mutate in place. Preserve the exact reading
        # while retaining native handles in identity by reference.
        return replace(self, **{k: deepcopy(v) for k, v in vars(self).items() if k != "identity"})

    def fields(self):
        if self.properties and self.controls:
            raise Rejected("Use either properties or legacy controls.")
        return self.properties or self.controls

    def values(self):
        values = {p["name"]: p["value"] for p in self.fields() if not p.get("readonly")}
        values.update({c["name"]: c["selection"]["selected"] for c in self.collections
                       if c.get("selection") is not None})
        return values

    def validate(self, values, action=None):
        current = self.values()
        required = current.keys()
        if action is not None:
            spec = next((a for a in self.actions if a["name"] == action), None)
            if not spec or not set(spec["inputs"]) <= required:
                raise Rejected("Unknown action or input.")
            required = set(spec["inputs"])
        if type(values) is not dict or values.keys() != required:
            raise Rejected("Unexpected or missing inputs.")
        for p in self.fields():
            if p["name"] in required and not valid_property(p, values[p["name"]]):
                raise Rejected("Invalid property value.")
        for c in self.collections:
            if c["name"] in required and not valid_selection(c, values[c["name"]]):
                raise Rejected("Invalid selection.")
        if action is None and current == values:
            raise Rejected("Choose a change to the available controls.")


@dataclass(frozen=True)
class Prepared:
    token: str
    action: str | None
    values: dict


class Session:
    def __init__(self, provider, *, live=False):
        self.live = live
        self.dirty = False
        self.provider = provider
        self.pid = None
        self.revision = None
        self.current = None
        self.prepared = None

    @property
    def subscribed(self):
        # A provider may fall back to manual snapshots on a particular app.
        return self.live and getattr(self.provider, "subscribed", True)

    def invalidate(self):
        """Revoke reviews immediately, emitting at most one notice per revision."""
        if not self.subscribed or self.current is None or self.dirty:
            return None
        self.dirty = True
        self.prepared = None
        return encode(0, dict(op="changed", revision=self.revision))

    def publish(self, reading):
        self.current = reading.frozen()
        self.dirty = False
        self.revision = secrets.token_hex(16)
        self.prepared = None
        snapshot = dict(op="snapshot", revision=self.revision, title=reading.title,
                        context=reading.context, facts=reading.facts,
                        reversible=reading.reversible, metrics=reading.metrics)
        if self.subscribed:
            snapshot["live"] = True
        if reading.properties or reading.collections or reading.actions:
            snapshot.update(properties=reading.fields(), collections=reading.collections,
                            actions=reading.actions)
        else:
            snapshot["controls"] = reading.controls
        return snapshot

    def check(self, revision):
        # An edit followed by a revert can arrive while read() dispatches
        # native events. Check the invalidation flag after that call.
        if (self.current is None or revision != self.revision
                or self.provider.read(self.pid) != self.current or self.dirty):
            raise Rejected("The window or selection changed. Refresh and review again.")

    def handle(self, body):
        prepared, self.prepared = self.prepared, None
        op = body.get("op")
        if op == "inspect":
            pid = body.get("pid")
            if type(pid) is not int or pid <= 0 or self.pid not in (None, pid):
                raise Rejected("Invalid application target.")
            self.pid = pid
            # A failed reinspection must not leave the previous target usable
            # after its native subscription has been removed.
            self.current = self.revision = None
            self.dirty = False
            read = self.provider.read
            if self.live:
                read = getattr(self.provider, "inspect_live", read)
            return self.publish(read(pid))
        if op == "refresh":
            if not self.subscribed or not self.dirty or body.get("revision") != self.revision:
                raise Rejected("No matching live update.")
            refresh = getattr(self.provider, "refresh", self.provider.read)
            updated = refresh(self.pid)
            if updated.identity != self.current.identity:
                raise Rejected("The target changed. Inspect the app again.")
            return self.publish(updated)
        if self.dirty:
            raise Rejected("The app changed. Review the new values.")
        self.check(body.get("revision"))
        action = None
        if op in ("prepare_action", "apply_action"):
            action = body.get("action")
            if type(action) is not str:
                raise Rejected("Missing action.")
        if op in ("prepare", "prepare_action"):
            values = body.get("arguments" if action is not None else "values")
            self.current.validate(values, action)
            if action is None:
                note = self.provider.preview(self.current, deepcopy(values))
            else:
                note = self.provider.preview_action(self.current, action, deepcopy(values))
            token = secrets.token_hex(16)
            self.prepared = Prepared(token, action, deepcopy(values))
            return dict(op="prepared", token=token, revision=self.revision, note=note)
        if (op not in ("apply", "apply_action") or not prepared
                or prepared.action != action or prepared.token != body.get("token")):
            raise Rejected("The review expired. Review again.")
        if action is None:
            self.provider.commit(self.current, deepcopy(prepared.values))
        else:
            self.provider.commit_action(self.current, action, deepcopy(prepared.values))
        updated = self.provider.read(self.pid)
        if (self.current.identity != updated.identity
                or (action is None and updated.values() != prepared.values)):
            raise Rejected("Could not verify the change. Check the app and refresh.")
        snapshot = self.publish(updated)
        if action is None:
            return snapshot
        del snapshot["op"]
        return dict(op="executed", token=prepared.token, action=action, snapshot=snapshot)

    def respond(self, line):
        request = json.loads(line)
        if request["version"] != VERSION:
            raise ValueError("Unsupported protocol")
        try:
            result = self.handle(request["body"])
        except Rejected as error:
            result = dict(op="error", message=str(error))
        except Exception:
            # Never echo document contents, tracebacks or arbitrary D-Bus errors.
            result = dict(op="error", message="Provider unavailable. Check the app and refresh.")
        return encode(request["id"], result)


def encode(request_id, body):
    data = json.dumps(dict(id=request_id, version=VERSION, body=body),
                      ensure_ascii=False, allow_nan=False).encode() + b"\n"
    if len(data) > MAX_FRAME:
        raise ValueError("Reply too large")
    return data


def serve(provider, process=None, *, live=False):
    """Use a dedicated inherited socket in an app, stdin/stdout in a sidecar."""
    session = Session(provider, live=live)
    fd = os.environ.get("FOLIO_INTERACTION_FD")
    if fd is None:
        return serve_stream(session, sys.stdin.buffer, sys.stdout.buffer, process)
    with socket.socket(fileno=int(fd)) as channel:
        channel.set_inheritable(False)
        with channel.makefile("rb") as reader, channel.makefile("wb") as writer:
            serve_stream(session, reader, writer, process)


def serve_stream(session, reader, writer, process=None):
    """Serialize native wakeups and requests on the provider thread."""
    buffer = bytearray()
    while True:
        if process is not None and process.poll() is not None:
            return
        changes = session.provider.changes if session.live else None
        if process is not None or changes is not None:
            inputs = [reader] if changes is None else [reader, changes]
            ready, _, _ = select.select(inputs, [], [], .1 if process is not None else None)
            # Invalidate before handling a simultaneously queued confirmation.
            if changes in ready:
                changes.drain()
                notice = session.invalidate()
                if notice is not None:
                    writer.write(notice)
                    writer.flush()
            if reader not in ready:
                continue
        # A partial request must not block later native changes or process exit.
        chunk = reader.read1(MAX_FRAME - len(buffer))
        if not chunk:
            return
        buffer.extend(chunk)
        while (end := buffer.find(b"\n")) >= 0:
            writer.write(session.respond(buffer[:end]))
            writer.flush()
            del buffer[:end + 1]
        if len(buffer) == MAX_FRAME:
            return


def serve_glib(glib, session):
    """Return a main-thread callback for native changes on a live session."""
    channel = socket.socket(fileno=int(os.environ.pop("FOLIO_INTERACTION_FD")))
    channel.set_inheritable(False)
    channel.setblocking(False)
    return _watch_glib(glib, session, channel.fileno(), channel.sendall, channel.close,
                       synchronous=True)


def serve_glib_sidecar(glib, session, loop):
    """Return the change callback for a stdio provider with its own GLib loop."""
    def send(frame):
        sys.stdout.buffer.write(frame)
        sys.stdout.buffer.flush()

    return _watch_glib(glib, session, sys.stdin.fileno(), send, loop.quit, synchronous=False)


def _watch_glib(glib, session, fd, send, close, *, synchronous):
    buffer = bytearray()
    responding = closed = False

    def stop():
        nonlocal closed
        closed = True
        close()

    def changed(*_):
        # Direct GTK signals are synchronous with a provider write. A sidecar
        # can also receive an independent native event during a request.
        if closed or (synchronous and responding):
            return
        notice = session.invalidate()
        if notice is not None:
            try:
                send(notice)
            except OSError:
                glib.source_remove(watch)
                stop()

    def receive(_fd, _condition):
        nonlocal responding
        try:
            data = os.read(fd, MAX_FRAME + 1 - len(buffer))
            buffer.extend(data)
            if data and len(buffer) <= MAX_FRAME:
                if b"\n" not in buffer:
                    return True
                responding = True
                reply = session.respond(bytes(buffer))
                if not closed:
                    send(reply)
                    buffer.clear()
                    return True
        except (OSError, ValueError, KeyError):
            pass
        finally:
            responding = False
        if not closed:
            stop()
        return False

    watch = glib.io_add_watch(fd, glib.PRIORITY_DEFAULT, glib.IO_IN | glib.IO_HUP | glib.IO_ERR,
                              receive)
    return changed
