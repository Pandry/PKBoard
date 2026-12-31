"""A D-Bus session bus with KDE's keyboard layouts, its screen locker and its
clipboard, and, if asked for, KWin's virtual keyboard and Plasma's tray.

Just enough of the protocol for what the keyboard asks them, so the smoke
test needs neither dbus-daemon nor a D-Bus library. Every other service is
missing here, as on the bus address the other checks use.
"""

import os
import queue
import socket
import struct
import threading
import time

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
    # Flag 1: no answer expected. A call wants one.
    start = struct.pack("<cBBBIII", b"l", kind, kind != 1, 1, len(body), serial, len(head))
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


def marshal(sort, value, at=0):
    """`value` as D-Bus writes it at offset `at`, with the padding before it."""
    if sort in ("b", "u", "i"):
        return b"\0" * (-at % 4) + struct.pack("<i", value)
    if sort == "s":
        return b"\0" * (-at % 4) + string(value)
    if sort == "v":
        kind = {bool: "b", int: "i", str: "s", list: "as"}[type(value)]
        head = bytes([len(kind)]) + kind.encode() + b"\0"
        return head + marshal(kind, value, at + len(head))
    if sort[0] != "a":
        raise ValueError(sort)
    # An array: its size, not counting the padding before the first item.
    out = b"\0" * (-at % 4) + b"size"
    entries = sort[1] == "{"
    out += b"\0" * (-(at + len(out)) % (8 if entries else 4))
    first = len(out)
    for item in value.items() if entries else value:
        out += b"\0" * (-(at + len(out)) % 8) if entries else b""
        for kind, part in zip(sort[2:-1], item) if entries else [(sort[1:], item)]:
            out += marshal(kind, part, at + len(out))
    return out.replace(b"size", struct.pack("<I", len(out) - first), 1)


def types(signature):
    """The single types in a signature: "a{sv}i" is "a{sv}" and "i"."""
    out = []
    while signature:
        end = len(signature) - len(signature.lstrip("a"))
        depth = 0
        while True:
            depth += (signature[end] in "({") - (signature[end] in ")}")
            end += 1
            if not depth:
                break
        out.append(signature[:end])
        signature = signature[end:]
    return out


def unmarshal(sort, data, at=0):
    """(the value of this single type at `at`, where it ends)"""
    if sort == "v":
        end = at + 1 + data[at]
        return unmarshal(data[at + 1 : end].decode(), data, end + 1)
    if sort == "y":
        return data[at], at + 1
    at += -at % (8 if sort[0] in "({" else 4)
    if sort[0] in "({":
        items = []
        for part in types(sort[1:-1]):
            item, at = unmarshal(part, data, at)
            items.append(item)
        return tuple(items), at
    size = struct.unpack_from("<i", data, at)[0]
    at += 4
    if sort in ("s", "o"):
        return data[at : at + size].decode(), at + size + 1
    if sort[0] == "a":
        at += -at % (8 if sort[1] in "({" else 4)
        items, end = [], at + size
        while at < end:
            item, at = unmarshal(sort[1:], data, at)
            items.append(item)
        return (dict(items) if sort[1] == "{" else items), end
    return (bool(size) if sort == "b" else size), at


class KdeBus:
    """Listens on `path` until closed. `group` is the layout in use, of
    `count`. Without any, or without `copied` text, that service is missing;
    the screen locker is always there. With `kwin`, so are KWin, which answers
    from that dictionary, and the tray."""

    LOCKER = "org.freedesktop.ScreenSaver"
    KWIN = "org.kde.KWin"
    WATCHER = "org.kde.StatusNotifierWatcher"

    def __init__(self, path, count, copied=None, kwin=False):
        self.group, self.count, self.calls, self.copied = 0, count, [], copied
        self.locked = False
        self.names = [self.LOCKER, *(["org.kde.keyboard"] if count else []), *(["org.kde.klipper"] if copied else [])]
        # `touch`: the last input was a finger's or a pen's.
        self.kwin = {"touch": True, "activeClientSupportsTextInput": True, "activeEffects": [], "tabletMode": False}
        # How many seconds it takes to answer these.
        self.answers_late = {}
        self.names += [self.KWIN, self.WATCHER] if kwin else []
        # The connection whose icon is in the tray, and its answers.
        self.tray, self.answers = None, queue.Queue()
        # What it told the user: (title, text).
        self.notices = []
        # The names of the signals it sent.
        self.signals = []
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

    def tablet_mode(self, on):
        self.kwin["tabletMode"] = on
        self.signal("/org/kde/KWin", "org.kde.KWin.TabletModeManager", "tabletModeChanged", "b", marshal("b", on))

    def ask_tray(self, path, interface, method, signature="", *values):
        """Call the icon's program, and return what it answers."""
        body = b""
        for kind, value in zip(types(signature), values):
            body += marshal(kind, value, len(body))
        fields = [(1, "o", path), (2, "s", interface), (3, "s", method), (7, "s", OWNER)]
        with self.sending:
            self.tray.sendall(message(1, 2000, fields, signature, body))
        fields, body = self.answers.get(timeout=5)
        if 4 in fields:
            raise RuntimeError(f"{method}: {fields[4]}")
        out, at = [], 0
        for kind in types(fields.get(8, "")):
            value, at = unmarshal(kind, body, at)
            out.append(value)
        return out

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
            kind, data = data[1], data[size:]
            if kind == 1:
                self.answer(connection, serial, fields, body)
            elif kind == 4:
                self.signals.append(fields.get(3))
            elif fields.get(5) == 2000:
                self.answers.put((fields, body))

    def answer(self, connection, serial, fields, body):
        ours = fields.get(6) in (*self.names, OWNER)
        method, before = fields.get(3), self.group
        time.sleep(self.answers_late.get(method, 0))
        reply, missing = None, "ServiceUnknown"
        if fields.get(6) == "org.freedesktop.DBus":
            if method == "Hello":
                reply = ("s", string(f":1.{10 + len(self.connections)}"))
            elif method in ("AddMatch", "RemoveMatch"):
                reply = ("", b"")
            elif method == "RequestName":
                reply = ("u", struct.pack("<I", 1))
            elif method == "GetNameOwner":
                missing = "NameHasNoOwner"
                if body in map(string, self.names):
                    reply = ("s", string(OWNER))
        elif method == "Notify":
            _, at = unmarshal("s", body)
            _, at = unmarshal("u", body, at)
            _, at = unmarshal("s", body, at)
            title, at = unmarshal("s", body, at)
            self.notices.append((title, unmarshal("s", body, at)[0]))
            reply = ("u", struct.pack("<I", 1))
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
            elif method == "RegisterStatusNotifierItem":
                self.tray = connection
                reply = ("", b"")
            elif method == "willShowOnActive":
                reply = ("b", marshal("b", self.kwin["touch"]))
            elif method == "Get":
                _, at = unmarshal("s", body)
                name, _ = unmarshal("s", body, at)
                missing = "UnknownProperty"
                if name in self.kwin:
                    reply = ("v", marshal("v", self.kwin[name]))
            elif method == "GetAll":
                reply = ("a{sv}", marshal("a{sv}", self.kwin))
        to = [(5, "u", serial), (7, "s", OWNER if ours else "org.freedesktop.DBus")]
        with self.sending:
            if reply is None:
                error = [(4, "s", "org.freedesktop.DBus.Error." + missing), *to]
                connection.sendall(message(3, 1, error, "s", string("not here")))
            else:
                connection.sendall(message(2, 1, to, *reply))
        if self.group != before:
            self.signal("/Layouts", "org.kde.KeyboardLayouts", "layoutChanged", "u", struct.pack("<I", self.group))
