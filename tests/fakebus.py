"""A D-Bus session bus with three services: KDE's keyboard layouts, its
screen locker and its clipboard.

Just enough of the protocol for what the keyboard asks them, so the smoke
test needs neither dbus-daemon nor a D-Bus library. Every other service is
missing here, as on the bus address the other checks use.
"""

import os
import socket
import struct
import threading

OWNER = ":1.1"


def align(data, n):
    return data + b"\0" * (-len(data) % n)


def string(text):
    raw = text.encode()
    return struct.pack("<I", len(raw)) + raw + b"\0"


def message(kind, serial, fields, signature="", body=b""):
    """`fields` are (code, type, value). Strings and object paths look alike."""
    if signature:
        fields = [*fields, (8, "g", signature)]
    head = b""
    for code, sort, value in fields:
        head = align(head, 8) + bytes([code, 1]) + sort.encode() + b"\0"
        if sort == "g":
            head += bytes([len(value)]) + value.encode() + b"\0"
        else:
            head = align(head, 4) + (struct.pack("<I", value) if sort == "u" else string(value))
    start = struct.pack("<cBBBIII", b"l", kind, 1, 1, len(body), serial, len(head))
    return align(start + head, 8) + body


def parse(data):
    """(length, serial, {field code: value}, body) of the first message, or None."""
    if len(data) < 16:
        return None
    body, serial, head = struct.unpack_from("<III", data, 4)
    end = 16 + head + -head % 8
    if len(data) < end + body:
        return None
    fields, at = {}, 16
    while at < 16 + head:
        at += -at % 8
        code, sort = data[at], chr(data[at + 2])
        at += 4
        if sort == "g":
            fields[code] = data[at + 1 : at + 1 + data[at]].decode()
            at += data[at] + 2
        else:
            at += -at % 4
            size = struct.unpack_from("<I", data, at)[0]
            fields[code] = size if sort == "u" else data[at + 4 : at + 4 + size].decode()
            at += 4 if sort == "u" else size + 5
    return end + body, serial, fields, data[end : end + body]


class KdeBus:
    """Listens on `path` until closed. `group` is the layout in use, of
    `count`. Without any, or without `copied` text, that service is missing;
    the screen locker is always there."""

    LOCKER = "org.freedesktop.ScreenSaver"

    def __init__(self, path, count, copied=None):
        self.group, self.count, self.calls, self.copied = 0, count, [], copied
        self.locked = False
        self.names = [self.LOCKER, *(["org.kde.keyboard"] if count else []), *(["org.kde.klipper"] if copied else [])]
        self.connections, self.sending = [], threading.Lock()
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(str(path))
        self.listener.listen()
        threading.Thread(target=self.accept, daemon=True).start()

    def close(self):
        self.listener.close()
        for connection in self.connections:
            connection.close()

    def accept(self):
        while True:
            try:
                connection, _ = self.listener.accept()
            except OSError:
                return
            self.connections.append(connection)
            threading.Thread(target=self.serve, args=(connection,), daemon=True).start()

    def signal(self, path, interface, name, signature="", body=b""):
        fields = [(1, "o", path), (2, "s", interface), (3, "s", name), (7, "s", OWNER)]
        with self.sending:
            for connection in self.connections:
                try:
                    connection.sendall(message(4, 1000, fields, signature, body))
                except OSError:
                    pass  # it only connected for one call

    def lock(self, locked):
        self.locked = locked
        self.signal("/ScreenSaver", self.LOCKER, "ActiveChanged", "b", struct.pack("<I", locked))

    def serve(self, connection):
        try:
            self.talk(connection)
        except OSError:
            pass

    def talk(self, connection):
        data = b""
        while b"BEGIN\r\n" not in data:
            more = connection.recv(4096)
            if not more:
                return
            data += more
            while b"\r\n" in data and not data.lstrip(b"\0").startswith(b"BEGIN"):
                line, data = data.split(b"\r\n", 1)
                line = line.lstrip(b"\0")
                if line.startswith(b"AUTH"):
                    connection.sendall(b"OK " + b"0" * 32 + b"\r\n")
                elif line.startswith(b"NEGOTIATE"):
                    connection.sendall(b"ERROR\r\n")
        data = data.split(b"BEGIN\r\n", 1)[1]
        while True:
            while (parsed := parse(data)) is None:
                more = connection.recv(4096)
                if not more:
                    return
                data += more
            size, serial, fields, body = parsed
            data = data[size:]
            self.answer(connection, serial, fields, body)

    def answer(self, connection, serial, fields, body):
        ours = fields.get(6) in (*self.names, OWNER)
        method, before = fields.get(3), self.group
        reply, missing = None, "ServiceUnknown"
        if fields.get(6) == "org.freedesktop.DBus":
            if method == "Hello":
                reply = ("s", string(f":1.{10 + len(self.connections)}"))
            elif method in ("AddMatch", "RemoveMatch"):
                reply = ("", b"")
            elif method == "GetNameOwner":
                missing = "NameHasNoOwner"
                if body in map(string, self.names):
                    reply = ("s", string(OWNER))
        elif ours:
            self.calls.append(method)
            if method == "getLayout":
                reply = ("u", struct.pack("<I", self.group))
            elif method == "switchToNextLayout":
                self.group = (self.group + 1) % self.count
                reply = ("", b"")
            elif method == "getClipboardContents":
                reply = ("s", string(self.copied))
            elif method == "GetActive":
                reply = ("b", struct.pack("<I", self.locked))
        to = [(5, "u", serial), (7, "s", OWNER if ours else "org.freedesktop.DBus")]
        with self.sending:
            if reply is None:
                error = [(4, "s", "org.freedesktop.DBus.Error." + missing), *to]
                connection.sendall(message(3, 1, error, "s", string("not here")))
            else:
                connection.sendall(message(2, 1, to, *reply))
        if self.group != before:
            self.signal("/Layouts", "org.kde.KeyboardLayouts", "layoutChanged", "u", struct.pack("<I", self.group))
