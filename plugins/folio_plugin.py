"""Small reference SDK for Folio interaction providers (Python 3.10+)."""
from dataclasses import dataclass, field
import json
import os
import secrets
import select
import socket
import sys

VERSION = 1
MAX_FRAME = 32768


class Rejected(Exception):
    """A safe, human-readable explanation for the user."""


@dataclass(frozen=True)
class Reading:
    # identity stays inside the plugin. Include document and selection identity.
    identity: object
    title: str
    context: str
    controls: list[dict] = field(default_factory=list)
    facts: list[str] = field(default_factory=list)
    reversible: bool = False
    metrics: list[dict] = field(default_factory=list)

    def values(self):
        return {c["name"]: c["value"] for c in self.controls}


class Session:
    def __init__(self, provider):
        self.provider = provider
        self.pid = None
        self.revision = None
        self.current = None
        self.prepared = None

    def publish(self, reading):
        self.current = reading
        self.revision = secrets.token_hex(16)
        self.prepared = None
        return dict(op="snapshot", revision=self.revision, title=reading.title,
                    context=reading.context, controls=reading.controls,
                    facts=reading.facts, reversible=reading.reversible, metrics=reading.metrics)

    def check(self, revision):
        if (self.current is None or revision != self.revision
                or self.provider.read(self.pid) != self.current):
            self.prepared = None
            raise Rejected("The window or selection changed. Refresh and review again.")

    def handle(self, body):
        op = body["op"]
        # Every new request consumes or cancels the preceding proposal.
        prepared, self.prepared = self.prepared, None
        if op == "inspect":
            pid = body["pid"]
            if type(pid) is not int or pid <= 0 or self.pid not in (None, pid):
                raise Rejected("Invalid application target.")
            self.pid = pid
            return self.publish(self.provider.read(pid))
        self.check(body["revision"])
        if op == "prepare":
            values = body["values"]
            original = self.current.values()
            if not isinstance(values, dict) or values.keys() != original.keys() or values == original:
                raise Rejected("Choose a change to the available controls.")
            for c in self.current.controls:
                v = values[c["name"]]
                if (type(v) is not int or not c["min"] <= v <= c["max"]
                        or (v - c["min"]) % c["step"]):
                    raise Rejected("Value outside the allowed range.")
            note = self.provider.preview(self.current, values)
            token = secrets.token_hex(16)
            self.prepared = (token, values.copy())
            return dict(op="prepared", token=token, revision=self.revision, note=note)
        if op != "apply" or not prepared or prepared[0] != body["token"]:
            raise Rejected("The review expired. Review again.")
        self.provider.commit(self.current, prepared[1])
        updated = self.provider.read(self.pid)
        if updated.values() != prepared[1] or self.current.identity != updated.identity:
            raise Rejected("Could not verify the change. Check the app and refresh.")
        return self.publish(updated)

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
        data = json.dumps(dict(id=request["id"], version=VERSION, body=result),
                          ensure_ascii=False, allow_nan=False).encode() + b"\n"
        if len(data) > MAX_FRAME:
            raise ValueError("Reply too large")
        return data


def serve(provider, process=None):
    """Use a dedicated inherited socket in an app, stdin/stdout in a sidecar."""
    session = Session(provider)
    fd = os.environ.get("FOLIO_INTERACTION_FD")
    if fd is not None:
        channel = socket.socket(fileno=int(fd))
        channel.set_inheritable(False)
        reader, writer = channel.makefile("rb"), channel.makefile("wb")
    else:
        reader, writer = sys.stdin.buffer, sys.stdout.buffer
    while True:
        if process is not None:
            if process.poll() is not None:
                return
            if not select.select([reader], [], [], .1)[0]:
                continue
        line = reader.readline(MAX_FRAME + 1)
        if not line:
            return
        if len(line) > MAX_FRAME or not line.endswith(b"\n"):
            return
        writer.write(session.respond(line))
        writer.flush()


def serve_glib(glib, session):
    """Keep all widget reads and writes on the application's main thread."""
    channel = socket.socket(fileno=int(os.environ.pop("FOLIO_INTERACTION_FD")))
    channel.set_inheritable(False)
    channel.setblocking(False)
    buffer = bytearray()

    def receive(_fd, _condition):
        try:
            data = channel.recv(MAX_FRAME + 1)
            buffer.extend(data)
            if data and len(buffer) <= MAX_FRAME:
                if b"\n" not in buffer:
                    return True
                channel.sendall(session.respond(bytes(buffer)))
                buffer.clear()
                return True
        except (OSError, ValueError, KeyError):
            pass
        channel.close()
        return False

    glib.io_add_watch(channel.fileno(), glib.PRIORITY_DEFAULT,
                      glib.IO_IN | glib.IO_HUP | glib.IO_ERR, receive)
