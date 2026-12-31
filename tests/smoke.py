#!/usr/bin/env python3
"""Runs the PKBoard program against a small simulated Wayland display.

Usage: python3 tests/smoke.py [target/release/pkboard] [--data DIR]

It clicks, touches and taps keys with a pen, plays the part of text fields (also ones that
report late or in steps, as Firefox does), and checks the text, key presses
and learned words that come out. It needs no desktop, installs nothing and
uses a temporary home folder for every case: Linux, Python 3.9+, libxkbcommon
and XKB data are enough. Exit code 1 means that a check failed.

It models only the parts of the protocols PKBoard uses, so it can't replace
trying a real desktop. Click positions assume the default US layout, and slot
numbers the shipped dictionary: update them when either changes.
"""

import argparse
import array
import ctypes as ct
import hashlib
import os
import re
import select
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import fakebus


def encode(*args):
    data = bytearray()
    for value in args:
        if isinstance(value, str):
            raw = value.encode() + b"\0"
            data += struct.pack("=I", len(raw)) + raw + b"\0" * (-len(raw) % 4)
        else:
            data += struct.pack("=I", int(value) & 0xFFFFFFFF)
    return data


def keymap(layout):
    x = ct.CDLL("libxkbcommon.so.0")
    ptr = ct.c_void_p

    def bind(name, ret, *params):
        fn = getattr(x, name)
        fn.restype, fn.argtypes = ret, params
        return fn

    context = bind("xkb_context_new", ptr, ct.c_int)(0)
    if not context:
        raise RuntimeError("Could not initialize libxkbcommon")
    names = (ct.c_char_p * 5)(None, None, layout.encode(), None, None)
    key = bind("xkb_keymap_new_from_names", ptr, ptr, ptr, ct.c_int)(context, names, 0)
    if not key:
        raise ValueError(f"No XKB layout {layout}")
    data = bind("xkb_keymap_get_as_string", ptr, ptr, ct.c_int)(key, 1)
    if not data:
        raise RuntimeError("Could not serialize XKB map")
    result = ct.string_at(data) + b"\0"
    ct.CDLL(None).free(ct.c_void_p(data))
    bind("xkb_keymap_unref", None, ptr)(key)
    bind("xkb_context_unref", None, ptr)(context)
    return result


class Display:
    """One private Wayland display per test. Supports only PKBoard's required requests."""

    def __init__(self, exe, data, layout="us", config="", screen=None, env=None, dictionaries=None, plasma=None, layouts=0, panel=False, copied=None, files=None, before=None, kwin=False, alone=False, hidden=False, scale=None):
        self.tmp = tempfile.TemporaryDirectory(prefix="pk-test-")
        self.home = Path(self.tmp.name)
        self.out = self.home / ".local/share/pkboard"
        self.out.mkdir(parents=True)
        # The tests press keys, not the tour: mark it already seen.
        (self.out / "tutorial-seen").touch()
        for name in ["words.txt", "next.bin", "words.it.txt", "next.it.bin"]:
            shutil.copyfile(Path(data) / name, self.out / name)
        # What an earlier run left, readable by all.
        for name, text in (files or {}).items():
            if text is None:
                (self.out / name).mkdir()
                continue
            (self.out / name).write_text(text, encoding="utf-8")
            (self.out / name).chmod(0o644)
        # Dictionaries of the computer the tests run on stay out of them.
        (self.home / "hunspell").mkdir()
        for name, text in (dictionaries or {}).items():
            (self.home / "hunspell" / name).write_text(text, encoding="utf-8")
        cfg = self.home / ".config/pkboard/config"
        cfg.parent.mkdir(parents=True)
        # auto_caps is a text feature on top of what these checks verify —
        # pinned off so a sentence start can't arm Shift mid-test. A test's
        # own config line still wins: later assignments override.
        cfg.write_text("auto_caps = false\n" + config)
        # A bus with KDE's layout switcher, screen locker, clipboard, KWin and
        # tray, or none.
        bus = layouts or panel or copied or kwin
        self.bus = fakebus.KdeBus(self.home / "no-bus", layouts, copied, kwin) if bus else None
        # KDE's own on-screen keyboard's settings, or none.
        if plasma is not None:
            self.choose_in_kde(plasma)
        self.socket, child = socket.socketpair()
        self.env = {
            "PATH": f"{self.home}/bin:/usr/bin:/bin",
            "LANG": "C.UTF-8",
            "HOME": str(self.home),
            "XDG_CONFIG_DIRS": str(self.home / "etc"),
            "XDG_RUNTIME_DIR": str(self.home),
            "WAYLAND_SOCKET": str(child.fileno()),
            "DBUS_SESSION_BUS_ADDRESS": "unix:path=" + str(self.home / "no-bus"),
            "PKBOARD_HIT_DUMP": str(self.home / "hits"),
            "PKBOARD_HUNSPELL": str(self.home / "hunspell"),
            **(env or {}),
        }
        # Stand-ins for programs the keyboard starts: they only note it.
        (self.home / "bin").mkdir()
        for name in ["systemsettings", "kcmshell6", "notify-send", "pw-play"]:
            shim = self.home / "bin" / name
            shim.write_text(f'#!/bin/sh\necho "{name} $*" >> "$HOME/ran"\n')
            shim.chmod(0o755)
        # What a test wants done in the home folder before the start.
        if before:
            before(self.home)
        self.hits_file = self.home / "hits"
        self._hits = {}
        self._hits_mtime = None
        self.log = (self.home / "status").open("w+")
        with child:
            self.process = subprocess.Popen(
                [str(Path(exe).resolve(strict=True))],
                env=self.env,
                cwd=self.home,
                pass_fds=(child.fileno(),),
                stderr=self.log,
                stdout=self.log,
            )
        self.globals = {
            "wl_compositor": 4,
            "wl_shm": 1,
            "zwlr_layer_shell_v1": 4,
            "zwp_relative_pointer_manager_v1": 1,
            "wl_seat": 7,
            "zwp_tablet_manager_v2": 2,
            "wp_cursor_shape_manager_v1": 1,
            "org_kde_kwin_fake_input": 4,
        }
        # Not for one that KWin doesn't run as its keyboard.
        if not alone:
            self.globals["zwp_input_method_v1"] = 1
        self.globals["wl_subcompositor"] = 1
        self.globals["wp_viewporter"] = 1
        # A fractional scale such as 1.25, as KWin offers it.
        if scale:
            self.globals["wp_fractional_scale_manager_v1"] = 1
        self.scale = scale
        # KWin's panel at the bottom: the docked and the lock screen's keyboard.
        if panel:
            self.globals["zwp_input_panel_v1"] = 1
        self.screen = screen
        if screen:
            self.globals["wl_output"] = 2
            self.globals["zxdg_output_manager_v1"] = 3
        self.map = keymap(layout)
        self.pending = b""
        self.fds = []
        self.objects = {1: "wl_display"}
        self.ids = {}
        self.events = []
        self.pools = {}
        self.buffers = {}
        self.attached = None
        self.frames = []
        self.configured = False
        self.entered = False
        self.image = None
        self.commits = 0
        self.shots = []
        self.margin = None
        self.regions = {}
        self.region = None
        self.surfaces = set()
        # Those with a picture, and those that are KWin's input panel. KWin
        # shows that one only while a text field has focus, and only once a
        # finger or a pen was the last input, or somebody forced it.
        self.painted, self.panels = set(), set()
        self.field_active = self.panel_allowed = False
        self.surfaces_made = self.most_surfaces = 0
        self.zone = self.interactivity = self.layer_output = self.level = None
        # The keyboard's subsurfaces: id -> place, size, buffer and source.
        self.pieces = {}
        self.viewports = {}
        self.stretched = {}
        # What the layer surface asked for since its last commit.
        self.layer = {}
        # The keyboard's buffer on the screen; and all that are, by content.
        self.board = None
        self.in_use = {}
        # Frames with a new picture, and pieces that went, in order.
        self.order = []
        # What KWin takes as the panel's size, each time that it changed.
        self.geometries = []
        self.damage = []
        # Frames that wait for `end_frame`, and the keyboard's commits.
        self.slow = False
        self.waiting = []
        self.steps = 0
        self.last_id = 0xFEFFFFFF
        self.ctx = 0
        self.pen_over = None
        self.pen_shapes = []
        self.pad_parts_gone = []
        try:
            # One that starts hidden shows nothing to wait for.
            self.run(1 if hidden else 8, start=not hidden)
            if (
                (self.image is None) != hidden
                or "wl_keyboard" not in self.ids
                or "org_kde_kwin_fake_input" not in self.ids
            ):
                raise RuntimeError(
                    "No display frame, keymap or virtual key target. "
                    + (self.home / "status").read_text()
                )
        except BaseException:
            self.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *unused):
        self.close()

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=2)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        for fd in [*self.fds, *self.pools.values(), *[b[0] for b in self.buffers.values()]]:
            os.close(fd)
        self.socket.close()
        if self.bus:
            self.bus.close()
        self.log.close()
        self.tmp.cleanup()

    def name(self, obj, kind):
        self.objects[obj] = kind
        self.ids[kind] = obj

    def new_object(self, kind):
        """The id of an object that an event is about to announce."""
        self.last_id += 1
        self.name(self.last_id, kind)
        return self.last_id

    def send(self, obj, opcode, *args, fd=None):
        if isinstance(obj, str):
            if obj == "zwp_input_method_v1":
                self.field_active = opcode == 0
            if (obj, opcode) in (("wl_touch", 0), ("wl_pointer", 0), ("pen", 6)) and not self.shown():
                raise RuntimeError("Nobody can touch a keyboard that KWin doesn't show.")
            obj = self.ids[obj]
        self.allow_panel()
        payload = encode(*args)
        data = encode(obj, (len(payload) + 8) * 65536 + opcode) + payload
        if fd is None:
            self.socket.sendall(data)
        else:
            self.socket.sendmsg(
                [data], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", [fd]))]
            )

    def run(self, seconds=0.04, start=False):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            if not select.select([self.socket], [], [], max(0, end - time.monotonic()))[0]:
                break
            data, ctrl, _, _ = self.socket.recvmsg(131072, 512)
            if not data:
                raise RuntimeError("Client closed early. " + (self.home / "status").read_text())
            for level, kind, block in ctrl:
                if kind == socket.SCM_RIGHTS:
                    self.fds.extend(array.array("i", block))
            self.pending += data
            while len(self.pending) >= 8:
                obj, op, size = struct.unpack_from("=IHH", self.pending)
                if size < 8 or size % 4:
                    raise RuntimeError("Malformed Wayland event")
                if len(self.pending) < size:
                    break
                msg = self.pending[8:size]
                self.pending = self.pending[size:]
                self.handle(
                    self.objects.get(obj), obj, op, struct.unpack("=" + "I" * (len(msg) // 4), msg), msg
                )
            if start and self.image and "wl_keyboard" in self.ids:
                end = min(end, time.monotonic() + 0.15)

    # Wayland opcodes are relative to each interface. Supply registry, seat,
    # keymap, layer configuration and frame callbacks. Only edit requests,
    # commits and outgoing key events are relevant to these tests.
    def handle(self, kind, obj, op, args, body):
        if kind == "wl_display":
            if op == 1:
                self.name(args[0], "wl_registry")
                for n, (interface, v) in enumerate(self.globals.items()):
                    self.send(args[0], 0, n + 1, interface, v)
            if op == 0:
                self.send(args[0], 0, 1)
                self.send(1, 1, args[0])
        elif kind == "wl_registry":
            interface = body[8 : 8 + args[1] - 1].decode()
            self.name(args[-1], interface)
            if interface == "wl_seat":
                self.send(args[-1], 1, "test")
                self.send(args[-1], 0, 7)
            if interface == "wl_shm":
                for fmt in (0, 1):
                    self.send(args[-1], 0, fmt)
        elif kind == "wl_seat" and op < 3:
            self.name(args[0], ("wl_pointer", "wl_keyboard", "wl_touch")[op])
            if op == 1:
                self.send_map()
                self.send(args[0], 5, 25, 400)
        elif kind == "wl_compositor" and op == 0:
            # In case it turns out to be a piece.
            self.before_piece = (self.ids.get("wl_surface"), self.entered, self.configured, self.pen_over)
            self.name(args[0], "wl_surface")
            self.surfaces.add(args[0])
            self.surfaces_made += 1
            self.most_surfaces = max(self.most_surfaces, len(self.surfaces))
            self.entered = self.configured = False
            self.pen_over = None
        elif kind == "wl_subcompositor" and op == 1:
            _, surface, parent = args
            self.surfaces.discard(surface)
            assert parent == self.before_piece[0], "a piece of something else than the keyboard"
            self.objects[args[0]] = ("subsurface", surface)
            self.objects[surface] = ("piece", surface)
            self.ids["wl_surface"], self.entered, self.configured, self.pen_over = self.before_piece
            self.pieces[surface] = {"buffer": None, "region": None, "source": None, "size": None}
        elif kind == "wp_viewporter" and op == 1:
            self.name(args[0], "viewport")
            self.viewports[args[0]] = args[1]
        elif kind == "viewport":
            self.viewport(obj, op, body)
        elif kind == "wp_fractional_scale_manager_v1" and op == 1:
            self.name(args[0], "fractional_scale")
            self.send(args[0], 0, int(self.scale * 120))
        elif isinstance(kind, tuple):
            self.handle_piece(*kind, obj, op, args, body)
        elif kind == "wl_compositor" and op == 1:
            self.name(args[0], "wl_region")
            self.regions[args[0]] = []
        elif kind == "wl_region":
            if op == 0:
                self.send(1, 1, obj)
            if op == 1:
                self.regions[obj].append(args)
        elif kind == "zwp_relative_pointer_manager_v1" and op == 1:
            self.name(args[0], "relative_pointer")
        elif kind == "zwp_tablet_manager_v2" and op == 0:
            self.name(args[0], "tablet_seat")
            self.plug_in_tablet()
        elif kind == "wp_cursor_shape_manager_v1" and op in (1, 2):
            self.name(args[0], ("mouse_shape", "pen_shape")[op - 1])
        elif kind == "pen_shape" and op == 1:
            self.pen_shapes.append(args)
        elif (kind, op) in (("pad", 1), ("pad_group", 0), ("pad_ring", 1), ("pad_strip", 1)):
            self.pad_parts_gone.append(kind)
        elif kind == "zxdg_output_manager_v1" and op == 1:
            self.name(args[0], "xdg_output")
            self.resize_screen(*self.screen)
        elif kind == "zwlr_layer_shell_v1" and op == 0:
            self.name(args[0], "layer")
            self.layer_output, self.level = args[2], args[3]
        elif kind == "zwp_input_panel_v1" and op == 0:
            self.name(args[0], "input_panel_surface")
            self.panels.add(args[1])
            self.panel_allowed = False
            self.allow_panel()
            self.configured = True  # it gets no configure
        elif kind == "layer":
            # These count from the surface's next commit on.
            if op == 0:
                self.layer["size"] = args
            if op == 1:
                self.layer["anchor"] = args[0]
            if op == 2:
                self.layer["zone"] = struct.unpack("=i", body)[0]
            if op == 3:
                self.layer["margin"] = struct.unpack("=4i", body)
            if op == 4:
                self.layer["interactivity"] = args[0]
            if op == 8:
                self.layer["level"] = args[0]
            if op == 7:
                self.send(1, 1, obj)
        elif kind == "wl_shm":
            self.pools[args[0]] = self.fds.pop(0)
            self.name(args[0], "pool")
        elif kind == "pool":
            if op == 0:
                self.name(args[0], "buffer")
                self.buffers[args[0]] = (os.dup(self.pools[obj]), *args[1:5])
            if op == 1:
                os.close(self.pools.pop(obj))
                self.send(1, 1, obj)
        elif kind == "buffer" and op == 0:
            os.close(self.buffers.pop(obj)[0])
            self.send(1, 1, obj)
        elif kind == "wl_surface":
            if op == 0:
                self.surfaces.discard(obj)
                self.painted.discard(obj)
                self.panels.discard(obj)
                self.send(1, 1, obj)
                if obj == self.ids.get("wl_surface"):
                    self.board = None
                    self.release_buffers()
            if op == 1:
                self.attached = args[0]
            if op == 3:
                self.frames.append(args[0])
            if op == 5:
                self.region = self.regions.get(args[0])
            if op == 9:
                self.damage.append(args)
            if op == 6:
                self.steps += 1
                vars(self).update(self.layer)
                self.layer.clear()
                if not self.configured:
                    self.configured = True
                    # 0: as wide as the screen, for one held by both sides.
                    self.send("layer", 0, 1, self.size[0] or self.screen[0], self.size[1])
                if self.attached:
                    self.painted.add(obj)
                    self.commits += 1
                    fd, off, w, h, stride = self.buffers[self.attached]
                    self.image = (w, h, stride, os.pread(fd, h * stride, off))
                    # The frames in order, without repeats.
                    shot = hashlib.sha256(self.image[3]).hexdigest()
                    if self.shots[-1:] != [shot]:
                        self.shots.append(shot)
                    size = self.surface_size(obj, w, h)
                    if self.geometries[-1:] != [size]:
                        self.geometries.append(size)
                    self.board, self.attached = self.attached, None
                    self.order.append(("frame", size))
                for piece in self.pieces.values():
                    self.show_piece(piece)
                self.release_buffers()
                self.waiting += self.frames
                self.frames.clear()
                if not self.slow:
                    self.end_frame()
        elif kind == "context":
            if op == 1:
                self.events.append(("text", body[8 : 8 + args[1] - 1].decode()))
            if op == 5:
                self.events.append(("delete", struct.unpack_from("=i", body)[0], args[1]))
        elif kind == "org_kde_kwin_fake_input" and op == 10:
            self.events.append(("key", args[0], args[1]))

    def end_piece_frames(self):
        for piece in self.pieces.values():
            for callback in piece.pop("frames", []):
                self.send(callback, 0, 200)
                self.send(1, 1, callback)

    def end_frame(self):
        self.end_piece_frames()
        for callback in self.waiting:
            self.send(callback, 0, 200)
            self.send(1, 1, callback)
        self.waiting.clear()

    def surface_size(self, surface, w, h):
        """A surface's size in logical pixels: its viewport's, if that has one."""
        return next((v for k, v in self.stretched.items() if self.viewports.get(k) == surface), (w, h))

    def viewport(self, obj, op, body):
        piece = self.pieces.get(self.viewports[obj])
        if op == 0:
            self.stretched.pop(obj, None)
            self.viewports.pop(obj)
            self.send(1, 1, obj)
        elif op == 1:
            piece["source"] = tuple(v / 256 for v in struct.unpack("=4i", body))
        elif op == 2:
            size = struct.unpack("=2i", body)
            assert min(size) > 0, "an empty viewport ends the connection"
            if piece:
                piece["size"] = size
            else:
                self.stretched[obj] = size

    def handle_piece(self, kind, surface, obj, op, args, body):
        piece = self.pieces.get(surface)
        if op == 0:
            # Either object's end takes the piece off the screen.
            if self.pieces.pop(surface, None):
                self.order.append("piece gone")
                self.release_buffers()
            self.send(1, 1, obj)
        elif kind == "subsurface" and op == 1:
            piece["next"] = struct.unpack("=2i", body)
        elif kind == "subsurface" and op == 3:
            piece["below"] = True
        elif kind == "subsurface" and op == 5:
            piece["alone"] = True
        elif kind == "piece" and op == 1:
            # On its own it changes with its own commit, else with the
            # keyboard's.
            piece["coming" if piece.get("alone") else "buffer"] = args[0]
        elif kind == "piece" and op == 3:
            piece.setdefault("frames", []).append(args[0])
        elif kind == "piece" and op == 6 and piece.get("alone"):
            if "coming" in piece:
                piece["buffer"] = piece.pop("coming")
                piece["shown"] = piece.get("shown", 0) + 1
                self.release_buffers()
            if not self.slow:
                self.end_piece_frames()
        elif kind == "piece" and op == 5:
            piece["region"] = self.regions.get(args[0])

    def release_buffers(self):
        """Give back what nothing shows any more, as KWin does. Until then the
        keyboard must leave a buffer alone."""
        used = {self.board, *(p["buffer"] for p in self.pieces.values() if "at" in p)} - {None}
        for buffer in self.in_use.keys() - used:
            if self.in_use.pop(buffer) and buffer in self.buffers:
                self.send(buffer, 0)
        for buffer in used:
            assert buffer in self.buffers, "a buffer went while it was shown"
            fd, off, _, h, stride = self.buffers[buffer]
            now = hashlib.sha256(os.pread(fd, h * stride, off)).digest()
            assert self.in_use.setdefault(buffer, now) == now, "a buffer changed while it was shown"

    def show_piece(self, piece):
        """Its place counts from the keyboard's commit on."""
        piece["at"] = piece.pop("next", piece.get("at"))
        _, _, w, h, _ = self.buffers[piece["buffer"]]
        if piece["source"]:
            x, y, sw, sh = piece["source"]
            assert x >= 0 and y >= 0 and x + sw <= w and y + sh <= h, "a source past the buffer ends the connection"

    def boxes(self):
        """Where the pieces are, the lowest first: x, y, width, height."""
        return [(*p["at"], *p["size"]) for p in self.pieces.values()]

    def covered(self):
        """The box around all pieces on the screen."""
        boxes = self.boxes()
        if not boxes:
            return None
        x, y = min(b[0] for b in boxes), min(b[1] for b in boxes)
        return x, y, max(b[0] + b[2] for b in boxes) - x, max(b[1] + b[3] for b in boxes) - y

    def send_map(self, layout=None):
        if layout:
            self.map = keymap(layout)
        with tempfile.TemporaryFile(dir=self.home) as stream:
            stream.write(self.map)
            stream.seek(0)
            self.send("wl_keyboard", 0, 1, len(self.map), fd=stream.fileno())

    def resize_screen(self, width, height):
        self.send("wl_output", 0, 0, 0, 0, 0, 0, "test", "test", 0)
        self.send("wl_output", 1, 3, width, height, 60000)
        self.send("xdg_output", 0, 0, 0)
        self.send("xdg_output", 1, width, height)
        self.send("wl_output", 2)

    def lock(self, locked=True):
        """Lock or unlock the screen, and wait for the keyboard to follow."""
        surface = self.ids["wl_surface"]
        commits = self.commits
        self.bus.lock(locked)
        end = time.monotonic() + 5
        while self.commits == commits or self.ids["wl_surface"] == surface:
            if time.monotonic() > end:
                raise RuntimeError("The keyboard didn't follow the screen lock.")
            self.run(0.05)
        self.run(0.2)

    def shown(self):
        """Whether somebody at the screen sees it."""
        return any(s not in self.panels or self.field_active and self.panel_allowed for s in self.painted)

    def exists(self):
        """Whether it has a surface, which KWin may not show."""
        return bool(self.surfaces)

    def allow_panel(self):
        kwin = self.bus and self.bus.kwin
        self.panel_allowed |= not kwin or kwin["touch"] or not kwin["activeClientSupportsTextInput"]

    def shows(self, wanted=True):
        """Whether it shows, once it has had time to: soon if it is as `wanted`,
        and for one that must not open, long after it would have."""
        if wanted != self.shown():
            self.until(lambda: self.shown() == wanted)
        self.run(0.6)
        return self.shown()

    def focus(self, text="", pos=None, purpose=0, anchor=None, hint=0):
        self.ctx = self.new_object("context")
        self.send("zwp_input_method_v1", 0, self.ctx)
        self.send(self.ctx, 2, hint, purpose)
        self.report(text, pos, anchor)

    def report(self, text, pos=None, anchor=None):
        pos = len(text.encode()) if pos is None else pos
        self.send(self.ctx, 0, text, pos, pos if anchor is None else anchor)
        self.send(self.ctx, 4, 9)
        self.run(0.045)

    # Click positions come from the daemon's own hit map: it writes
    # `name cx cy` per live target to $PKBOARD_HIT_DUMP on every relayout, so
    # this follows layout changes instead of a hardcoded grid.
    def hits(self):
        try:
            stat = self.hits_file.stat()
            mtime = (stat.st_mtime_ns, stat.st_size)
        except OSError:
            return {}
        if mtime != self._hits_mtime:
            self._hits_mtime = mtime
            self._hits = {
                p[0]: (int(p[1]), int(p[2]))
                for line in self.hits_file.read_text().splitlines()
                if len(p := line.split()) == 3
            }
        return self._hits

    def pos(self, key):
        name = f"sugg:{key}" if isinstance(key, int) else {" ": "space", "grip": "move"}.get(key, key)
        for _ in range(100):
            # Read once: the file may be changing.
            if at := self.hits().get(name):
                x, y = at
                return x * 256, y * 256
            time.sleep(0.05)
        raise ValueError(key)

    def plug_in_tablet(self):
        """A tablet with a pen, and buttons, a ring and a strip of its own."""
        if "tablet_seat" not in self.ids:
            return
        self.send("tablet_seat", 0, self.new_object("tablet"))
        self.send("tablet", 0, "Test tablet")
        self.send("tablet", 3)
        self.send("tablet_seat", 2, self.new_object("pad"))
        self.send("pad", 0, self.new_object("pad_group"))
        self.send("pad_group", 1, self.new_object("pad_ring"))
        self.send("pad_group", 2, self.new_object("pad_strip"))
        self.send("pad_group", 4)
        self.send("pad", 3)
        self.new_pen()

    def new_pen(self, kind=0x140):
        if "tablet_seat" not in self.ids:
            return
        self.pen_over = None
        self.send("tablet_seat", 1, self.new_object("pen"))
        self.pen_event(0, kind)
        self.pen_event(4)

    def pen_event(self, *event):
        """As on KWin, a program that didn't ask for pens hears nothing."""
        if "pen" in self.ids:
            self.send("pen", *event)

    # In the order KWin sends them. Positions are in 1/256 pixels.
    def pen_frame(self):
        self.pen_event(18, 90)

    def pen_move(self, x, y):
        """The pen moves, from out of reach if it wasn't over the keyboard."""
        if self.pen_over != self.ids["wl_surface"]:
            self.pen_over = self.ids["wl_surface"]
            self.pen_event(6, 81, self.ids.get("tablet", 0), self.pen_over)
        self.pen_event(10, x, y)
        self.pen_event(11, 0)
        self.pen_frame()

    def pen_down(self, x, y):
        self.pen_event(10, x, y)
        self.pen_event(8, 82)
        self.pen_event(11, 30000)
        self.pen_frame()

    def pen_up(self):
        self.pen_event(9)
        self.pen_frame()

    def pen_away(self):
        self.pen_over = None
        self.pen_event(7)
        self.pen_frame()

    def pen_button(self, down, button=0x14B):
        """KWin sends no frame after this one."""
        self.pen_event(17, 83, button, int(down))

    def click(self, key, right=False, hold=0, touch=False):
        x, y = self.pos(key)
        commits = self.commits
        if touch == "pen":
            self.pen_move(x, y)
            if right:
                self.pen_button(True)
            self.pen_down(x, y)
            if hold:
                self.run(hold)
            self.pen_up()
            if right:
                self.pen_button(False)
            self.pen_away()
        elif touch:
            self.send("wl_touch", 0, 51, 53, self.ids["wl_surface"], 2, x, y)
            self.send("wl_touch", 3)
            if hold:
                self.run(hold)
            self.send("wl_touch", 1, 52, 70, 2)
            self.send("wl_touch", 3)
        else:
            self.point(x, y)
            for state in (1, 0):
                self.send("wl_pointer", 3, 30, 30, 273 if right else 272, state)
                self.send("wl_pointer", 5)
                if state and hold:
                    self.run(hold)
        self.settle(commits)

    def point(self, x, y):
        if not self.entered:
            self.send("wl_pointer", 0, 12, self.ids["wl_surface"], x, y)
            self.entered = True
        self.send("wl_pointer", 2, 25, x, y)
        self.send("wl_pointer", 5)

    def press_again(self, each_frame=False):
        """Press and release with no movement: a button event has no position.
        `each_frame`: wait for the pressed frame, which else may be skipped."""
        commits = self.commits
        for state in (1, 0):
            self.send("wl_pointer", 3, 31, 31, 272, state)
            self.send("wl_pointer", 5)
            if each_frame:
                self.settle(commits)
                commits = self.commits
        if not each_frame:
            self.settle(commits)

    def until(self, done, seconds=8):
        """Wait until `done()`, or for so long at most: a busy machine takes its
        time to read handwriting. Then see what else comes with it."""
        end = time.monotonic() + seconds
        while not done() and time.monotonic() < end:
            self.run(0.02)
        self.run(0.05)

    def settle(self, commits):
        """Every click redraws the keyboard, and requests arrive in order: once
        a new frame is here, so is what the click sent. On a busy machine that
        can take a while."""
        self.run(0.12)
        end = time.monotonic() + 3
        while self.commits == commits and time.monotonic() < end:
            self.run(0.05)

    def type(self, txt, pre="", echo=True):
        for x in txt:
            self.click(x)
            pre += x
            if echo:
                self.report(pre)

    def type_late(self, txt, pre=""):
        """Type into a field that reports one key behind, as Firefox on Fedora
        does: each key brings the report of the text before it."""
        for x in txt:
            self.click(x)
            self.report(pre)
            pre += x

    def save(self):
        """Hide the keyboard, which saves the learned words, and read them."""
        config = self.home / ".config/pkboard/config"
        self.point(*self.pos("hide"))
        for state in (1, 0):
            self.send("wl_pointer", 3, 41, 41, 272, state)
            self.send("wl_pointer", 5)
        end = time.monotonic() + 3
        while "start_visible = false" not in config.read_text():
            if time.monotonic() > end:
                raise RuntimeError("The panel did not hide. Check the key coordinates.")
            self.run(0.05)
        self.run(0.1)
        return {p.name: p.read_text().strip().splitlines() for p in self.out.glob("learned*.txt")}


    def choose_in_kde(self, text):
        """Change KDE's On-Screen Keyboard page, which tells who listens."""
        (self.home / ".config/plasmakeyboardrc").write_text(text, encoding="utf-8")
        if self.bus:
            self.bus.signal("/plasmakeyboardrc", "org.kde.kconfig.notify", "ConfigChanged", "a{saay}", bytes(8))

    def ran(self):
        """What the stand-in programs were started with."""
        path = self.home / "ran"
        return path.read_text().splitlines() if path.exists() else []

    def command(self, option):
        """Run `pkboard option` next to this one."""
        env = {k: v for k, v in self.env.items() if k != "WAYLAND_SOCKET"}
        exe = self.process.args[0]
        return subprocess.run([exe, option], env=env, capture_output=True, timeout=5, check=False).returncode

    def exited(self):
        """The exit code, or None if it is still running after a second."""
        try:
            return self.process.wait(timeout=1)
        except subprocess.TimeoutExpired:
            return None

    def zombies(self):
        """How many exited child processes nobody has waited for."""
        count = 0
        for stat in Path("/proc").glob("[0-9]*/stat"):
            try:
                state, parent = stat.read_text().rsplit(")", 1)[1].split()[:2]
            except OSError:
                continue
            count += state == "Z" and int(parent) == self.process.pid
        return count


# What presses the keys: the mouse, a finger, or a pen.
SOURCES = [False, True, "pen"]


def source_of(touch):
    return {False: "mouse", True: "touch"}.get(touch, touch)


def move_to(t, touch, x, y):
    """Move what is pressing."""
    if touch == "pen":
        t.pen_move(x, y)
    elif touch:
        t.send("wl_touch", 2, 60, 2, x, y)
        t.send("wl_touch", 3)
    else:
        t.point(x, y)


def hold(t, key, touch=False):
    """Press a key, or a position in 1/256 pixels."""
    x, y = key if isinstance(key, tuple) else t.pos(key)
    if touch == "pen":
        t.pen_move(x, y)
        t.pen_down(x, y)
    elif touch:
        t.send("wl_touch", 0, 51, 53, t.ids["wl_surface"], 2, x, y)
        t.send("wl_touch", 3)
    else:
        t.send("wl_pointer", 0, 12, t.ids["wl_surface"], x, y)
        t.entered = True
        t.send("wl_pointer", 2, 25, x, y)
        t.send("wl_pointer", 5)
        t.send("wl_pointer", 3, 30, 30, 272, 1)
        t.send("wl_pointer", 5)
    t.run(0.13)


def swipe(t, word, touch=False, end=None):
    """Slide from letter to letter, cutting the corners a little."""
    keys = [t.pos(c) for i, c in enumerate(word) if word[i - 1 : i] != c]
    path = [
        (int(a[0] + (b[0] - a[0]) * i / 8), int(a[1] + (b[1] - a[1]) * i / 8))
        for a, b in zip(keys, keys[1:])
        for i in range(1, 9)
        if i not in (1, 7)
    ]
    hold(t, word[0], touch)
    for x, y in path + ([end] if end else []):
        move_to(t, touch, x, y)
        t.run(0.005)
    release(t, touch)
    t.run(0.1)


INK = Path(__file__).with_name("ink.txt")
# "casa", but it could be "cosa" as well.
UNCLEAR = Path(__file__).with_name("unclear.txt")


def write(t, word, touch=False, left=None, pause=None, during=lambda: None, ink=INK, slope=0, size=1):
    """Write a word of tests/ink.txt, or another such file, on the handwriting
    pane. `left` is where it starts, in pixels right of the middle, on a line
    that goes down by `slope` for each pixel, `size` times as large. `during` is called in the middle
    of each stroke. A pen stays near. Then wait until it is typed, or for
    `pause` seconds."""
    lines = [line for line in ink.read_text().splitlines() if not line.startswith("#")]
    start = lines.index(f"word {word}") + 1
    strokes = []
    for line in lines[start:]:
        if line.startswith("word "):
            break
        strokes.append([tuple(map(int, point.split(","))) for point in line.split()])
    middle_x, middle_y = t.pos("write")
    if left is None:
        left = -max(x for stroke in strokes for x, _ in stroke) // 2
    for stroke in strokes:
        places = [(left + x * size, (y - 65) * size) for x, y in stroke]
        path = [(middle_x + int(x) * 256, middle_y + int(y + slope * x) * 256) for x, y in places]
        if touch == "pen":
            t.pen_move(*path[0])
            t.pen_down(*path[0])
        elif touch:
            t.send("wl_touch", 0, 51, 53, t.ids["wl_surface"], 2, *path[0])
            t.send("wl_touch", 3)
        else:
            t.point(*path[0])
            t.send("wl_pointer", 3, 30, 30, 272, 1)
            t.send("wl_pointer", 5)
        for i, (x, y) in enumerate(path[1:]):
            move_to(t, touch, x, y)
            if i == len(path) // 2:
                during()
        t.run(0.005)
        if touch == "pen":
            # It stays near between two strokes.
            t.pen_up()
            t.run(0.05)
        else:
            release(t, touch)
    if pause is None:
        before = len(t.events)
        t.until(lambda: len(t.events) > before)
    else:
        t.run(pause)


def draw(t, *strokes, wait=1.6):
    """Draw strokes on the handwriting pane, in pixels as in tests/ink.txt, its
    "hello" being from -174 to 175 and its small letters about from 60 to 115.
    Return what is typed for them."""
    x, y = t.pos("write")
    before = len(t.events)
    for stroke in strokes:
        for i, (dx, dy) in enumerate(stroke):
            t.point(x + dx * 256, y + (dy - 65) * 256)
            if i == 0:
                t.send("wl_pointer", 3, 30, 30, 272, 1)
                t.send("wl_pointer", 5)
        t.run(0.005)
        release(t)
    t.run(wait)
    return t.events[before:]


def half_swipe(t):
    """Swipe over some letters, and stay there."""
    hold(t, "h")
    for key in "ello":
        t.point(*t.pos(key))
        t.run(0.03)


def release(t, touch=False):
    if touch == "pen":
        t.pen_up()
        t.pen_away()
    elif touch:
        t.send("wl_touch", 1, 52, 70, 2)
        t.send("wl_touch", 3)
    else:
        t.send("wl_pointer", 3, 30, 630, 272, 0)
        t.send("wl_pointer", 5)
    t.run(0.05)


def fingers(t, *steps):
    """Several fingers: ("down" or "move", finger, key or position) or ("up", finger)."""
    for step in steps:
        if step[0] == "down":
            x, y = t.pos(step[2]) if isinstance(step[2], str) else step[2]
            t.send("wl_touch", 0, 51, 53, t.ids["wl_surface"], step[1], x, y)
        elif step[0] == "move":
            t.send("wl_touch", 2, 54, step[1], *step[2])
        else:
            t.send("wl_touch", 1, 52, 70, step[1])
        t.send("wl_touch", 3)
        t.run(0.03)


def drag_grip(t, how, *steps):
    """Drag the move grip by (right, down) steps on the screen, counted from
    where the drag starts: just past the deadzone. "mouse" sends relative
    motion too, as KWin does; "stylus" is a pointer that only sends positions,
    and "pen" a real one."""
    touch = {"touch": True, "pen": "pen"}.get(how, False)

    def origin():
        """The surface's top-left corner on the screen."""
        top, _, bottom, left = t.margin
        return left, t.screen[1] - bottom - t.size[1] if t.anchor & 2 else top

    def go(x, y, relative=None):
        left, top = origin()
        x, y = (x - left) * 256, (y - top) * 256
        if relative:
            dx, dy = (int(v * 256) for v in relative)
            t.send("relative_pointer", 0, 0, 0, dx, dy, dx, dy)
        move_to(t, touch, x, y)
        t.run(0.03)

    left, top = origin()
    x, y = (v // 256 for v in t.pos("grip"))
    x, y = x + left, y + top
    hold(t, "grip", touch)
    # Across the deadzone, straight up.
    y -= 14
    go(x, y, (0, -14) if how == "mouse" else None)
    at = (0, 0)
    for step in steps:
        go(x + step[0], y + step[1], (step[0] - at[0], step[1] - at[1]) if how == "mouse" else None)
        at = step
    release(t, touch)
    t.run(0.15)


def shots(t, key, touch=False, seconds=0.0, away=None):
    """Every frame drawn from before `key` is pressed until after it is let go,
    starting with the mouse on ×, or at `away`."""
    t.point(*([n * 256 for n in away] if away else t.pos("hide")))
    t.run(0.1)
    t.shots = t.shots[-1:]
    if touch is not True:
        # Apart from the press, or the two may share a frame.
        move_to(t, touch, *t.pos(key))
        t.run(0.1)
    for step in (hold, lambda t, _, touch: release(t, touch)):
        commits = t.commits
        step(t, key, touch)
        t.settle(commits)
        t.run(seconds)
    return list(t.shots)


def refocus(t):
    t.send("zwp_input_method_v1", 1, t.ctx)
    t.focus("keep")


def run_checks(binary, data):
    total = 0
    failures = []

    def app(**kw):
        return Display(binary, data, **kw)

    def check(title, actual, expected):
        nonlocal total
        total += 1
        if actual != expected:
            failures.append(title)
            print(f"FAIL  {title}\n      expected {expected!r}\n      received {actual!r}", flush=True)
        else:
            print(f"PASS  {title}", flush=True)

    def history(t):
        return t.save().get("learned.txt", [])

    # Linux key numbers: Ctrl 29, C 46, Backspace 14.
    shortcut = [("key", 29, 1), ("key", 46, 1), ("key", 46, 0), ("key", 29, 0)]
    for touch in SOURCES:
        with app() as t:
            t.focus("hello", 5, anchor=0)
            # A tap arms a one-shot modifier (right-click no longer arms:
            # it's the shifted-character gesture); a long hold latches it.
            t.click("ctrl", hold=0.65 if touch else 0, touch=touch)
            t.click("c", hold=0.62, touch=touch)
            check(
                "Hold C after arming Ctrl with " + source_of(touch), t.events, shortcut
            )

    # Slot numbers are zero based. The dictionary puts "I'll" in slot 0 and "don't" in
    # slot 1 after typing letter by letter.
    with app() as t:
        t.focus()
        t.type("don")
        t.click("t")
        t.events.clear()
        t.click(1)
        check(
            "Correct dont with the final t still pending",
            t.events,
            [("delete", -4, 4), ("text", "don't ")],
        )

    corrected = [("delete", -3, 3), ("text", "I'll ")]
    for batch in (False, True):
        with app() as t:
            t.focus()
            t.type("i")
            t.type("ll", pre="i", echo=not batch)
            if batch:
                t.report("ill")
            t.events.clear()
            t.click(0)
            check(
                "Correct ill with " + ("one report for both Ls" if batch else "separate reports"),
                t.events,
                corrected,
            )

    for case in ("normal", "move after report", "move in report", "move in split report"):
        with app() as t:
            t.focus("keep ")
            t.type("ill", pre="keep ")
            t.events.clear()
            t.click(0)
            if t.events != corrected:
                raise RuntimeError(f"Expected a correction in slot 0. Received {t.events!r}")
            t.events.clear()
            if case in ("normal", "move after report"):
                t.report("keep I'll ")
            if case == "move in split report":
                t.report("keep ")
            if case != "normal":
                t.report("keep I'll ", 4)
            t.click(".")
            expected = [("text", ".")]
            if case == "normal":
                expected.insert(0, ("delete", -1, 1))
            check("Period after correction, " + case, t.events, expected)

    for case in ("selection", "matching suffix at old word", "normal completion"):
        with app() as t:
            t.focus("local ")
            t.type("he", pre="local ")
            t.click("l")
            if case == "selection":
                t.report("local hel", 9, 6)
            elif case == "matching suffix at old word":
                t.report("local hel", 5)
            else:
                t.report("local hel")
            t.events.clear()
            t.click(0)
            check(
                "Completion, " + case,
                t.events,
                [("text", "lo ")] if case == "normal completion" else [],
            )

    for name, reported, purpose, enabled, expected in [
        ("No field text", 0, 0, True, []),
        ("Only the first letter reported", 1, 0, True, []),
        ("Entire word reported", 6, 0, True, ["hello 1"]),
        ("Password purpose with dummy text", 6, 8, True, []),
        ("Learning switched off in config", 6, 0, False, []),
    ]:
        with app(config="learning = " + str(enabled).lower() + "\n") as t:
            t.focus(purpose=purpose)
            t.type("hello "[:reported])
            t.type("hello "[reported:], echo=False)
            check(name, history(t), expected)

    with app() as t:
        t.focus()
        t.type("h")
        t.type("ello ", echo=False)
        t.report("hello ")
        check("A late full report learns once", history(t), ["hello 1"])

    # A Backspace, a new character and a click can all reach us in one report.
    # The earlier word "still" also ends in "ill". A stale click would replace it.
    for scenario in ("combined move", "separate move", "no move"):
        with app() as t:
            t.focus("still ")
            t.type("ilx", pre="still ")
            t.click("bk")
            if scenario == "separate move":
                t.report("still il")
            t.click("l")
            t.report("still ill", 9 if scenario == "no move" else 5)
            t.events.clear()
            t.click(0)
            check(
                "Correction after Backspace, " + scenario,
                t.events,
                corrected if scenario == "no move" else [],
            )

    # A shortcut does not always produce a surrounding-text report.
    for moved in [True, False]:
        with app() as t:
            t.focus("local ")
            t.click("ctrl")
            t.click("c")
            t.click("l")
            t.report("local l", 5 if moved else 7)
            t.events.clear()
            t.click(0)
            check(
                "After Ctrl+C, " + ("cursor moved" if moved else "same cursor"),
                t.events,
                [] if moved else [("text", "ike ")],
            )

    # Keep the pointer or finger down past the 400 ms repeat delay. A new
    # input-method context belongs to a different field. Backspace emits
    # key pairs and plain text is committed through the synthetic context.
    with app() as t:
        t.focus("test")
        hold(t, "bk")
        t.run(0.9)
        release(t)
        check("Backspace repeats in the original field", t.events.count(("key", 14, 1)) > 1, True)

    # A held arrow keeps moving, also while the field reports each move, and
    # stops on release. `arrow_nav = true` is what older versions saved.
    for touch in [False, True]:
        for name, code in [("left", 105), ("right", 106), ("up", 103), ("down", 108)]:
            with app(config="arrow_nav = true\n") as t:
                t.focus("some text", 5)
                hold(t, name, touch)
                first = t.events[:]
                for pos in (4, 3, 2):
                    t.run(0.25)
                    t.report("some text", pos)
                release(t, touch)
                moves = t.events.count(("key", code, 1))
                t.run(0.3)
                check(
                    f"Holding {name} keeps moving, " + source_of(touch),
                    (first, moves > 3, set(t.events), t.events.count(("key", code, 1)) - moves),
                    ([("key", code, 1), ("key", code, 0)], True, {("key", code, 1), ("key", code, 0)}, 0),
                )
    with app() as t:
        t.focus("test")
        t.click("fn")
        t.click("left")
        check("Fn and left is Home", t.events, [("key", 102, 1), ("key", 102, 0)])
    # Shift 42, Ctrl 29, Alt 56, each tapped once.
    for name, code, repeats in [("shift", 42, True), ("ctrl", 29, True), ("alt", 56, False)]:
        with app() as t:
            t.focus("some text", 9)
            t.click(name)
            hold(t, "left")
            t.run(0.9)
            release(t)
            chord = [("key", code, 1), ("key", 105, 1), ("key", 105, 0), ("key", code, 0)]
            times = len(t.events) // 4
            check(f"Holding left after {name}", (t.events, times > 3), (chord * times, repeats))
            t.events.clear()
            t.click("left")
            check(f"{name} is off after holding left", t.events, [("key", 105, 1), ("key", 105, 0)])
    with app(config="arrow_hold_nav = true\n") as t:
        t.focus("test")
        x, y = t.pos("left")
        hold(t, "left")
        t.run(0.9)
        t.point(x, y - 45 * 256)
        t.run(0.1)
        release(t)
        check("arrow_hold_nav: holding left offers Home", t.events, [("key", 102, 1), ("key", 102, 0)])

    # A letter's press is deferred for its alternates popup now, and a
    # field change drops the pending press — nothing lands anywhere.
    for key, expected in [
        ("bk", [("key", 14, 1), ("key", 14, 0)]),
        ("enter", [("key", 28, 1), ("key", 28, 0)]),
        ("x", []),
    ]:
        for touch in SOURCES:
            with app() as t:
                t.focus("test")
                hold(t, key, touch)
                first = t.events[:]
                t.events.clear()
                refocus(t)
                t.run(0.46)
                release(t, touch)
                source = source_of(touch)
                check(f"Held {key} across fields, {source}", (first, t.events), (expected, []))

    # Tab used to repeat like Backspace; it doesn't any more — a held Tab
    # fires once, in the field it started in, and nothing crosses over.
    for touch in SOURCES:
        with app() as t:
            t.focus("test")
            hold(t, "tab", touch)
            went_on = []
            for _ in range(2):
                t.events.clear()
                refocus(t)
                t.run(0.8)
                went_on.append(("key", 15, 1) in t.events)
            release(t, touch)
            t.events.clear()
            t.run(0.6)
            source = source_of(touch)
            check(f"Held tab stays in its field, {source}", (went_on, t.events), ([False, False], []))

    # Firefox on Fedora, as recorded there: one key behind, and halfway
    # through a replacement the same text with the cursor before the part
    # that goes. The word after the period must not lose its first letter.
    with app() as t:
        t.focus()
        t.type_late("hel")
        t.click(0)
        t.report("hel")
        t.events.clear()
        t.click(".")
        check("Late reports: period after a suggestion", t.events, [("delete", -1, 1), ("text", ".")])
        t.report("hello ")
        t.click(" ")
        t.report("hello ", 5)
        t.type_late("kno", pre="hello. ")
        t.events.clear()
        t.click(0)
        check("Late reports: suggestion for the word after the period", t.events, [("text", "w ")])

    with app() as t:
        t.focus()
        t.type_late("still ilx")
        t.click("bk")
        t.click("l")
        t.report("still ilx")
        t.events.clear()
        t.click(0)
        check("Late reports: correction after a Backspace", t.events, corrected)

    # Firefox 162, as recorded: the text from before the last letter, and the
    # cursor from after it. At the end of a text that only looks late, but with
    # text behind the cursor it looks like a click one letter further on. A
    # real click brings the text up to date.
    for right in (" cd ef", "\n", "é cd", "\n" + "An example sentence. " * 300):
        for clicked in (False, True):
            with app() as t:
                left = "ab "
                t.focus((left + right)[:3900], 3)
                for key, new in [*zip("hel", "hel"), (0, "lo "), *zip("kno", "kno")]:
                    old = left + right
                    t.click(key)
                    left += new
                    t.report(old[:3900], len(old[: len(left)].encode()))
                if clicked:
                    t.report((left + right)[:3900], 5)
                t.events.clear()
                t.click(0)
                check(
                    f"Cursor ahead of the text, before {right[:8]!r}" + (", then a click" if clicked else ""),
                    t.events,
                    [] if clicked else [("text", "w ")],
                )

    # A report from a different line can be temporary. During that gap,
    # the old slots must not type at the new position or delete there.
    def delayed(t, keys):
        left, right = "ab ", " next"
        t.focus(left + right, len(left))
        for key in keys:
            t.click(key)
            t.report(left + right, len(left) + 1)
            left += key
        return left, right

    for prefix, result in (("il", corrected), ("he", [("text", "lo ")])):
        for mode in ("different line", "repeat", "caught up", "normal"):
            with app() as t:
                left, right = delayed(t, prefix)
                t.click("l")
                if mode != "normal":
                    t.report("Please send today", 11)
                    if mode == "repeat":
                        t.report("Please send today", 11)
                confirmed = mode in ("caught up", "normal")
                if confirmed:
                    t.report(left + "l" + right, len(left) + 1)
                t.events.clear()
                t.click(0)
                check(f"Delayed {prefix}l, {mode}", t.events, result if confirmed else [])

    for key in (0, "."):
        for confirmed in (False, True):
            with app() as t:
                left, right = delayed(t, "hel")
                t.click(0)
                t.report("Please send today", 11)
                if confirmed:
                    t.report(left + "lo " + right, len(left) + 3)
                t.events.clear()
                t.click(key)
                if key == ".":
                    expected = ([("delete", -1, 1)] if confirmed else []) + [("text", ".")]
                else:
                    expected = [("text", "to ")] if confirmed else []
                check(f"After hello, key {key}, line confirmed {confirmed}", t.events, expected)

    # Both edges move and each of the first two reports is a character
    # behind. The last one may combine the last edit with a real click.
    for moved in (False, True):
        with app() as t:
            left = "An example sentence. " * 110 + "still "
            right = " Another sentence follows." * 100
            t.focus(left[-2000:] + right[:2000], 2000)
            for i, letter in enumerate("ill"):
                t.click(letter)
                if not moved or i < 2:
                    t.report((left + "ill"[:i])[-1999:] + right[:2001], 2000)
            if moved:
                text = left + "ill" + right
                pos = len(left) - 1
                t.report(text[pos - 2000 : pos + 2000], 2000)
            t.events.clear()
            t.click(0)
            check(f"Delayed text in a moving window, clicked {moved}", t.events, [] if moved else corrected)

    # LibreOffice Writer leaves out the spaces at the end of a paragraph. The
    # word typed after them must not lose its first letter ("bk" is Backspace).
    for keys in [["k", "n", "o"], ["w", "bk", "k", "n", "o"]]:
        with app() as t:
            t.focus()
            t.type("hel")
            t.click(0)
            t.report("hello")
            text = "hello "
            for key in keys:
                t.click(key)
                text = text[:-1] if key == "bk" else text + key
                t.report(text.rstrip(" "))
            t.events.clear()
            t.click(0)
            check("Spaces left out of the reports, then " + " ".join(keys), t.events, [("text", "w ")])

    # A text field in Firefox 162, as recorded. After each edit it reports the
    # old text, only the cursor's line, with the cursor behind the new text. It
    # encodes each side of its UTF-16 cursor separately, so a cursor inside an
    # emoji turns both halves into U+FFFD. A cursor past the end of the old
    # text gets us the last report again, and GTK the new text.
    class Firefox:
        def __init__(self, t, left, right):
            self.t, self.left, self.right = t, left, right
            self.gtk = self.line(left + right)
            t.focus(*self.gtk)

        def line(self, text):
            units = text.encode("utf-16-le")
            n = len(self.left.encode("utf-16-le"))
            if n > len(units):
                return None
            pre, post = (part.decode("utf-16-le", "replace") for part in (units[:n], units[n:]))
            pre = pre[pre.rfind("\n", 0, max(len(pre) - 1, 0)) + 1 :]
            return pre + post.split("\n")[0], len(pre.encode())

        def click(self, key, text):
            old = self.left + self.right
            self.t.click(key)
            self.left += text
            line = self.line(old)
            self.t.report(*(line or self.gtk))
            self.gtk = line or self.line(self.left + self.right)

        def type(self, word):
            for letter in word:
                self.click(letter, letter)

        # What a click on `key` does, with the number of characters that GTK
        # makes of the bytes to delete. It counts each byte of a half one.
        def result(self, key):
            self.t.events.clear()
            self.t.click(key)
            text, pos = self.gtk
            before = text.encode()[:pos]
            return [
                ("delete", len(before[e[1] :].decode(errors="surrogateescape"))) if e[0] == "delete" else e
                for e in self.t.events
            ]

    for right in ("🙂", "🧑‍💻 next", "𐐀 next"):
        for word in ("ill", "hel"):
            for moved in (False, True):
                with app() as t:
                    firefox = Firefox(t, "ab ", right)
                    firefox.type(word)
                    if moved:
                        t.report(firefox.left + right, 2)
                    expected = [("delete", 3), ("text", "I'll ")] if word == "ill" else [("text", "lo ")]
                    check(f"{word} before {right!r}, click {moved}", firefox.result(0), [] if moved else expected)

    for left, right in (("ab ", "”"), ("ab ", "é cd"), ("ab ", "”\nnext"), ("ab “", ""), ("ab é", "\nnext")):
        with app() as t:
            firefox = Firefox(t, left, right)
            firefox.type("ill")
            check(f"Correction between {left!r} and {right!r}", firefox.result(0), [("delete", 3), ("text", "I'll ")])

    # A suggestion above other text takes the cursor past the line end in the
    # old text, so Firefox reports the next line. That is no reason to hide
    # the suggestions, or to keep the space before a period. Nor is a report
    # that comes again, with half an emoji in it.
    for right in ("\nnext", "\n\nnext", ")\nnext", "”\nnext", "🙂", "🙂 next"):
        for key, expected in ((".", [("delete", 1), ("text", ".")]), (0, [("text", "to ")])):
            with app() as t:
                firefox = Firefox(t, "ab ", right)
                firefox.type("hel")
                firefox.click(0, "lo ")
                check(f"After a suggestion before {right!r}, {key}", firefox.result(key), expected)

    # A client can trim the start of the surrounding text it sends.
    # The two cursor positions both end in "ill" in the new window.
    for backspace in [False, True]:
        for pos in [5, 9]:
            with app() as t:
                t.focus("prefix still ")
                t.type("ilx" if backspace else "il", pre="prefix still ")
                if backspace:
                    t.click("bk")
                t.click("l")
                t.report("still ill", pos)
                t.events.clear()
                t.click(0)
                how = "Backspace and L" if backspace else "L"
                check(f"Clipped report: {how}, cursor {pos}", t.events, [] if pos == 5 else corrected)

    # A client can also remove or add text on the other side.
    for tail in ["", " later on"]:
        for pos in [5, 9]:
            with app() as t:
                t.focus("still  later", 6)
                t.click("i")
                t.report("still i later", 7)
                t.click("l")
                t.report("still il later", 8)
                t.click("l")
                t.report("still ill" + tail, pos)
                t.events.clear()
                t.click(0)
                change = "expanded" if tail else "clipped"
                check(f"Right edge {change}, cursor {pos}", t.events, [] if pos == 5 else corrected)

    # Some clients retain the input-method object across resets. Signal a
    # change to a different field purpose on that same object (dummy data).
    for key in ("bk", "x", "enter", "shift", "tab"):
        with app() as t:
            t.focus("test")
            hold(t, key)
            t.events.clear()
            t.send(t.ctx, 1)  # reset
            t.send(t.ctx, 2, 0, 8)  # content type
            t.report("")
            t.run(0.6)
            release(t)
            if key == "tab":
                check("A held Tab does not repeat after a reset", ("key", 15, 1) in t.events, False)
            elif key == "shift":
                t.click("a")
                check("Reset cancels a pending Shift hold", t.events, [("text", "a")])
            else:
                check(f"Reset and new field purpose while holding {key}", t.events, [])

    # A cursor report in the same field must not break Backspace repeat.
    with app() as t:
        t.focus("test")
        hold(t, "bk")
        t.events.clear()
        t.report("tes")
        t.run(0.6)
        release(t)
        check("Same field after a deletion", ("key", 14, 1) in t.events, True)

    # Typing with two thumbs: each lands before the other lifts.
    with app() as t:
        t.focus()
        fingers(t, ("down", 1, "w"), ("down", 2, "o"), ("up", 1), ("down", 1, "r"), ("up", 2), ("down", 2, "l"))
        fingers(t, ("down", 3, "d"), ("up", 1), ("up", 3), ("up", 2))
        check("Overlapping fingers", t.events, [("text", c) for c in "world"])

    # A finger rests on a modifier while another types: on until it lifts,
    # whether or not the long press that arms it came first.
    for wait in (0, 0.8):
        with app() as t:
            t.focus()
            fingers(t, ("down", 1, "shift"))
            t.run(wait)
            fingers(t, ("down", 2, "a"), ("up", 2), ("down", 2, "b"), ("up", 2), ("up", 1), ("down", 1, "c"), ("up", 1))
            check(f"Letters while a finger holds Shift, after {wait} s", t.events, [("text", c) for c in "ABc"])

    with app() as t:
        t.focus("test")
        fingers(t, ("down", 1, "ctrl"), ("down", 2, "c"), ("up", 1))
        t.events.clear()
        t.run(0.6)
        fingers(t, ("up", 2))
        check("Ctrl lifts first: no stream of plain letters", t.events, [])

    # Shift locked by a double tap (caps) is still on after more keys typed.
    with app() as t:
        t.focus()
        t.click("shift")
        t.click("shift")
        t.click("a")
        t.click("b")
        check("A locked Shift stays locked", t.events, [("text", "A"), ("text", "B")])

    # A lone tap on a modifier arms it as a one-shot: it sends no key
    # events itself and shifts the next letter.
    with app() as t:
        t.focus()
        fingers(t, ("down", 1, "shift"), ("up", 1), ("down", 1, "a"), ("up", 1))
        check("A finger taps Shift", t.events, [("text", "A")])

    with app() as t:
        t.focus("test")
        hold(t, "bk", touch=True)
        fingers(t, ("down", 3, "x"), ("up", 3))
        t.events.clear()
        t.run(0.6)
        release(t, touch=True)
        check("Another finger stops a held Backspace", t.events, [])

    # A thumb that slips onto ×, the border or a gap must not hide or move the
    # keyboard while another one types. The first finger's key goes on.
    for name, place_at in [("x", "hide"), ("border", (512, 512))]:
        with app() as t:
            t.focus()
            margin = t.margin
            hold(t, "e", touch=True)
            fingers(t, ("down", 3, place_at))
            t.send("wl_touch", 2, 60, 3, 512, 512 + 50 * 256)
            t.send("wl_touch", 3)
            t.events.clear()
            t.run(0.6)
            release(t, touch=True)
            fingers(t, ("up", 3), ("down", 1, "a"), ("up", 1))
            check(f"A second finger on the {name}", (t.margin, t.events[:1], t.events[-1:]), (margin, [("text", "e")], [("text", "a")]))

    # A finger that drags the keyboard has it to itself. Only the grip
    # moves the keyboard — border presses are just misses now. The first
    # motion past the deadzone starts the drag and becomes its grab point.
    with app(config="x = 400\ny = 400\nwidth = 800\nheight = 300\n", screen=(1280, 800)) as t:
        t.focus()
        gx, gy = t.pos("grip")
        fingers(t, ("down", 1, (gx, gy)))
        t.send("wl_touch", 2, 60, 1, gx, gy - 13 * 256)
        t.send("wl_touch", 3)
        fingers(t, ("down", 2, "a"), ("up", 2))
        t.send("wl_touch", 2, 60, 1, gx, gy - 63 * 256)
        t.send("wl_touch", 3)
        fingers(t, ("up", 1))
        t.run(0.2)
        check("A second finger during a drag", (t.margin, t.events), ((350, 0, 0, 400), []))

    # The last finger to press a key can lift first. The older finger
    # is still on the screen, even if it no longer repeats a key.
    def hidden(t):
        return "start_visible = false" in (t.home / ".config/pkboard/config").read_text()

    place = "x = 400\ny = 400\nwidth = 800\nheight = 300\n"
    for first in ("shift", "x"):
        for target in ("hide", "border", "grip", "resize"):
            with app(config=place, screen=(1280, 800)) as t:
                t.focus()
                initial = (t.margin, t.size, False)
                fingers(t, ("down", 1, first), ("down", 2, "a"), ("up", 2))
                x, y = (512, 512) if target == "border" else t.pos(target)
                fingers(t, ("down", 2, (x, y)))
                t.send("wl_touch", 2, 80, 2, x + 40 * 256, y + 35 * 256)
                t.send("wl_touch", 3)
                fingers(t, ("up", 2), ("up", 1))
                t.run(0.2)
                check(f"{target} protected after handoff from {first}", (t.margin, t.size, hidden(t)), initial)

    with app() as t:
        t.focus()
        fingers(t, ("down", 1, "x"), ("down", 2, "y"), ("up", 2), ("up", 1))
        fingers(t, ("down", 1, "hide"), ("up", 1))
        t.run(0.2)
        check("Hide works after both fingers lift", hidden(t), True)

    # A compositor can cancel a gesture instead of sending touch.up.
    # Test both sides of the long-press timer and a pre-existing lock.
    for wait in (0, 0.7):
        with app() as t:
            t.focus()
            fingers(t, ("down", 1, "ctrl"))
            t.run(wait)
            t.send("wl_touch", 4)
            t.run(0.1)
            t.click("v", touch=True)
            check(f"Canceled Ctrl after {wait} s", t.events, [("text", "v")])

    with app() as t:
        t.focus()
        t.click("shift", touch=True)
        t.click("shift", touch=True)
        fingers(t, ("down", 1, "shift"))
        t.run(0.7)
        t.send("wl_touch", 4)
        t.run(0.1)
        t.click("a", touch=True)
        t.click("b", touch=True)
        check("Canceled unlock preserves locked Shift", t.events, [("text", "A"), ("text", "B")])

    with app() as t:
        t.focus()
        fingers(t, ("down", 1, "ctrl"), ("down", 2, "a"), ("up", 2))
        t.send("wl_touch", 4)
        t.run(0.1)
        t.events.clear()
        t.click("v", touch=True)
        check("Cancel releases a held Ctrl after a chord", t.events, [("text", "v")])
        t.click("hide", touch=True)
        check("Cancel clears contact protection", hidden(t), True)

    # If the modifier was already armed, holding it with a finger must
    # still affect the second key. Releasing it must end the shortcut.
    for armed in (False, True):
        with app() as t:
            t.focus()
            if armed:
                t.click("ctrl", touch=True, hold=0.7)
            fingers(t, ("down", 1, "ctrl"), ("down", 2, "a"), ("up", 2))
            fingers(t, ("down", 2, "c"), ("up", 2), ("up", 1))
            t.click("b", touch=True)
            select = [("key", 29, 1), ("key", 30, 1), ("key", 30, 0), ("key", 29, 0)]
            check(f"Ctrl+A then Ctrl+C, pre-armed {armed}", t.events, select + shortcut + [("text", "b")])

    # The switch on the tray icon.
    sni, menu = "org.kde.StatusNotifierItem", "com.canonical.dbusmenu"

    def desktop(config="", **kw):
        return app(config=config, **{"kwin": True, "screen": (1280, 800), **kw})

    def tap_tray(t):
        t.bus.ask_tray("/StatusNotifierItem", sni, "Activate", "ii", 0, 0)

    def tray_menu(t):
        """Its entries that show, by their label."""
        _, (_, _, items) = t.bus.ask_tray("/MenuBar", menu, "GetLayout", "iias", 0, -1, [])
        return {p["label"]: (i, p) for i, p, _ in items if "label" in p and p.get("visible", True)}

    def pick(t, label):
        t.bus.ask_tray("/MenuBar", menu, "Event", "isvu", tray_menu(t)[label][0], "clicked", 0, 0)

    def icon(t):
        """The icon's drawing, and its title, tooltip and tick in the menu."""
        get = lambda name: t.bus.ask_tray("/StatusNotifierItem", "org.freedesktop.DBus.Properties", "Get", "ss", sni, name)[0]
        own = tray_menu(t).get("Open by itself at text fields")
        return Path(get("IconName")).name.split("-")[1], get("Title"), get("ToolTip")[3], own and own[1].get("toggle-state")

    def switch(t, wanted):
        """Tap the icon, and wait until it says so."""
        tap_tray(t)
        t.until(lambda: icon(t)[0] == ("on" if wanted else "off"))

    def switch_saved(t):
        lines = (t.home / ".config/pkboard/config").read_text().splitlines()
        return [line for line in lines if line.startswith("switched_on")]

    def leave(t):
        t.send("zwp_input_method_v1", 1, t.ctx)

    def dialog(home):
        """The program that draws the About box, until `close` is there."""
        (home / "bin").mkdir(exist_ok=True)
        (home / "bin/kdialog").write_text('#!/bin/sh\nuntil [ -e "$HOME/close" ]; do sleep 0.05; done\nexit 1\n')
        (home / "bin/kdialog").chmod(0o755)

    on = ("on", "PKBoard", "Opens when you touch a text field. Tap to turn that off.", 1)
    off = ("off", "PKBoard (off)", "Doesn't open by itself. Tap to turn that on again.", 0)
    is_off = "switched_on = false\nstart_visible = false\n"

    with desktop() as t:
        t.until(lambda: t.bus.tray)
        check("The tray icon while the keyboard opens by itself", icon(t), on)
        t.focus()
        tap_tray(t)
        t.until(lambda: not t.shown(), 2)
        check("A tap on the tray icon hides the keyboard", t.shown(), False)
        t.until(lambda: icon(t) == off)
        check("... marks the icon and is saved", (icon(t), switch_saved(t)), (off, ["switched_on = false"]))
        check("... for which Plasma looks at the icon again", "NewIcon" in t.bus.signals, True)
        files = [t.bus.ask_tray("/StatusNotifierItem", "org.freedesktop.DBus.Properties", "Get", "ss", sni, "IconName")[0]]
        first = next(iter(tray_menu(t)))
        switch(t, True)
        files += t.bus.ask_tray("/StatusNotifierItem", "org.freedesktop.DBus.Properties", "Get", "ss", sni, "IconName")
        drawings = [Path(file).read_text() for file in files]
        check("... with another drawing", (all('id="current-color-scheme"' in d for d in drawings), drawings[0] != drawings[1]), (True, True))
        check("The menu says it in words", (first, next(iter(tray_menu(t)))), ("Off: doesn't open by itself", "On: opens at text fields"))
        t.until(t.shown)
        switch(t, False)
        t.report("")
        check("Off: touching the same field again leaves it hidden", t.shows(False), False)
        refocus(t)
        check("Off: so does touching another", t.shows(False), False)
        for title, purpose in (("number", 2), ("date", 9), ("password", 8)):
            leave(t)
            t.focus(purpose=purpose)
            check(f"Off: so does a {title} field", t.shows(False), False)
        leave(t)
        t.focus()
        t.run(0.5)
        switch(t, True)
        check("On again: it opens at once for the field with focus", t.shows(), True)
        check("... and the icon is as before", (icon(t), switch_saved(t)), (on, ["switched_on = true"]))
        leave(t)
        check("... and it closes with the field", t.shows(False), False)
        switch(t, False)
        switch(t, True)
        check("On again without a field: nothing opens", t.shows(False), False)
        t.focus()
        check("... until the next one", t.shows(), True)
        leave(t)
        t.shows(False)
        # A mouse, and KWin shows no keyboard for those.
        t.bus.kwin["touch"] = False
        switch(t, False)
        t.focus()
        t.run(0.5)
        switch(t, True)
        check("On again, with a field it wouldn't open for", t.shows(False), False)

    # Somebody who opens it on purpose gets it.
    with desktop(is_off, hidden=True) as t:
        t.until(lambda: t.bus.tray)
        for title, opens in [
            ("--show", lambda: t.command("--show")),
            ("--toggle", lambda: t.command("--toggle")),
            ("Show in the menu", lambda: pick(t, "Show")),
        ]:
            opens()
            check(f"Off: {title} opens it", (t.shows(), icon(t)), (True, off))
            t.focus()
            t.run(0.3)
            leave(t)
            t.run(0.5)
            check("... to stay", t.shown(), True)
            if title == "--show":
                t.command("--hide")
            else:
                pick(t, "Hide")
            check("... until it is hidden", (t.shows(False), icon(t)), (False, off))
        t.command("--show")
        t.shows()
        switch(t, True)
        check("A tap while it is off but open: on, and still open", (t.shows(), icon(t)), (True, on))
        switch(t, False)
        check("... and the next: off, and hidden", (t.shows(False), icon(t)), (False, off))

    # KWin says of these that the program in front takes no text.
    for title, hint, effects, opens in [
        ("Plasma's Input Method button", 0x100, ["blur"], True),
        ("A field of a program that asked for text input late", 0, ["blur"], False),
        ("The search field in KWin's Overview", 0x100, ["blur", "overview"], False),
    ]:
        for state, config in (("On", "switched_on = true\nstart_visible = false\nauto_show = false\n"), ("Off", is_off)):
            with desktop(config, hidden=True) as t:
                t.until(lambda: t.bus.tray)
                t.bus.kwin.update(activeClientSupportsTextInput=False, activeEffects=effects)
                before = switch_saved(t)
                t.focus(hint=hint)
                wanted = opens or state == "On"
                check(f"{state}: {title} opens it: {wanted}", t.shows(wanted), wanted)
                leave(t)
                check("... and it closes, with nothing switched", (t.shows(False), switch_saved(t)), (False, before))

    # Switched on before KWin said whether it would show a keyboard.
    for touch in (False, True):
        with desktop(is_off, hidden=True) as t:
            t.until(lambda: t.bus.tray)
            t.bus.kwin.update(touch=touch)
            t.bus.answers_late["willShowOnActive"] = 0.5
            t.focus()
            made = t.surfaces_made
            switch(t, True)
            t.run(1)
            check(f"On while KWin decides, with a finger: {touch}", (t.shown(), t.surfaces_made - made), (touch, int(touch)))
            # The answer that was under way when it was switched off is lost.
            leave(t)
            t.shows(False)
            t.focus()
            made = t.surfaces_made
            switch(t, False)
            switch(t, True)
            t.run(1)
            check("... and off and on meanwhile", (t.shown(), t.surfaces_made - made), (touch, int(touch)))

    # Its surface was just closed, as when a monitor goes, and it would be back.
    for turned in (False, True):
        with desktop("start_visible = true\n") as t:
            t.until(lambda: t.bus.tray)
            made = t.surfaces_made
            t.send("layer", 1)
            if turned:
                tap_tray(t)
            t.run(1)
            check(f"Its surface was closed, then switched off: {turned}", t.surfaces_made - made, int(not turned))

    # Locked without a monitor: the panel comes with the next one.
    for state, config in (("On", "start_visible = false\n"), ("Off", is_off)):
        for mode in ("floating", "docked"):
            with desktop(config + f"mode = {mode}\n", hidden=True, panel=True) as t:
                t.until(lambda: t.bus.tray)
                output = list(t.globals).index("wl_output") + 1
                t.send("wl_registry", 1, output)
                t.run(0.3)
                t.bus.lock(True)
                t.run(0.5)
                t.send("wl_registry", 0, output, "wl_output", 2)
                t.until(t.shown)
                t.focus(purpose=8)
                t.click("a")
                check(f"{state}: a keyboard for a lock without a monitor, {mode}", (t.shown(), t.events), (True, [("text", "a")]))
                leave(t)
                t.bus.lock(False)
                check("... which goes with it", t.shows(False), False)

    # Without auto-show a finger still opens it, but a tap shows and hides.
    by_touch = ("on", "PKBoard", "Tap to show or hide the keyboard.", 1)
    with desktop("auto_show = false\n") as t:
        t.until(lambda: t.bus.tray)
        check("The tray icon without auto-show", icon(t), by_touch)
        for wanted in (False, True, False):
            tap_tray(t)
            check(f"... a tap, and it shows: {wanted}", (t.shows(wanted), icon(t)), (wanted, by_touch))
        t.focus()
        check("... a touched field opens it", t.shows(), True)
        leave(t)
        t.shows(False)
        pick(t, "Open by itself at text fields")
        t.until(lambda: icon(t)[1] == off[1])
        t.focus()
        t.shows(False)
        check("... not once the menu switched it off", (t.shown(), *icon(t)[:2], icon(t)[3]), (False, *off[:2], 0))
        pick(t, "Open by itself at text fields")
        check("... and the menu's switch opens it again", (t.shows(), icon(t)), (True, by_touch))

    # Only in tablet mode: the tap follows the mode.
    with desktop("auto_show_tablet_only = true\nstart_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        check("Not a tablet now: a tap shows and hides", icon(t), by_touch)
        t.bus.tablet_mode(True)
        t.until(lambda: icon(t) == on)
        check("... a tablet: a tap switches", icon(t), on)
        t.focus()
        t.bus.tablet_mode(False)
        check("No longer one, just before it opens", (t.shows(False), icon(t)), (False, by_touch))

    # Not KWin's keyboard: there is nothing to switch, also if it once was off.
    with desktop("switched_on = false\n", alone=True) as t:
        t.until(lambda: t.bus.tray)
        alone = (*by_touch[:3], None)
        check("The tray icon without KWin", icon(t), alone)
        for wanted in (False, True):
            tap_tray(t)
            check(f"... a tap, and it shows: {wanted}", (t.shows(wanted), icon(t)), (wanted, alone))

    # The lock screen has its keyboard in any case.
    with desktop(is_off, hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        commits = t.commits
        t.bus.lock(True)
        t.until(lambda: t.shown() and t.commits > commits)
        t.focus(purpose=8)
        t.click("a")
        check("Off: the lock screen has a keyboard", t.events, [("text", "a")])
        leave(t)
        t.focus()
        t.bus.lock(False)
        check("... which goes with it, though a field has focus", (t.shows(False), icon(t)), (False, off))
        switch(t, True)
        check("... and opens once it is on again", t.shows(), True)
        t.lock()
        t.bus.lock(False)
        check("On: it is back after the lock screen", t.shows(), True)

    with tempfile.NamedTemporaryFile("w", suffix=".config") as file:
        file.write("switched_on = false\n")
        file.flush()
        with app(env={"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": file.name}) as t:
            check("The login screen has a keyboard, whatever its config says", t.shown(), True)

    # What the first run saves is what the next one starts with, also if it
    # was open, on purpose, when it ended.
    with desktop() as t:
        t.until(lambda: t.bus.tray)
        switch(t, False)
        t.command("--show")
        t.shows()
        t.command("--quit")
        ended = t.exited()
        saved = (t.home / ".config/pkboard/config").read_text()
    check("Off is saved when it ends", (ended, "switched_on = false" in saved, "start_visible = true" in saved), (0, True, True))
    config = "switched_on = false\nstart_visible = true\nkey_sound = false\n"
    with desktop(config, hidden=True) as t:
        t.until(lambda: t.bus.tray)
        check("... and it starts off, and hidden", (t.shown(), icon(t)), (False, off))
        t.focus()
        check("... also at a text field", t.shows(False), False)
        # The settings page writes back what it read before the switch.
        path = t.home / ".config/pkboard/config"
        path.write_text(config.replace("switched_on = false", "switched_on = true").replace("key_sound = false", "key_sound = true"))
        t.command("--reload")
        t.until(lambda: switch_saved(t) == ["switched_on = false"])
        check("The settings page doesn't switch it", (icon(t), switch_saved(t), "key_sound = true" in path.read_text()), (off, ["switched_on = false"], True))

    # The About box hides the keyboard while it is open.
    for turned, wanted in ((True, False), (False, True)):
        with desktop(before=dialog) as t:
            t.until(lambda: t.bus.tray)
            pick(t, "About")
            t.shows(False)
            if turned:
                switch(t, False)
            (t.home / "close").touch()
            check(f"After the About box it shows: {wanted}", t.shows(wanted), wanted)

    # Opened on purpose it stays, also where there is no text field: for
    # shortcuts.
    def kept(t):
        return "start_visible = true" in (t.home / ".config/pkboard/config").read_text()

    def show(t):
        pick(t, "Show")
        t.until(lambda: kept(t) and t.shown())

    def pin(t):
        """Hold the grip, and tap the last cell of its menu."""
        t.until(lambda: t.shown() and "move" in t.hits())
        hold(t, "grip", touch=True)
        t.run(0.7)
        release(t, touch=True)
        t.click("mode:4", touch=True)
        t.run(0.3)

    def typed(t, *keys):
        t.events.clear()
        for key in keys:
            t.click(key, touch=True)
        t.run(0.1)
        return t.events[:]

    def chord(*codes):
        return [("key", c, 1) for c in codes] + [("key", c, 0) for c in reversed(codes)]

    shapes = [
        ("floating", ""),
        ("floating split", "split = true\n"),
        ("docked", "mode = docked\n"),
        ("docked split", "mode = docked\nsplit = true\n"),
    ]
    for title, config in shapes:
        docked = title.startswith("docked")
        with desktop(config + "start_visible = false\n", hidden=True, panel=True) as t:
            t.until(lambda: t.bus.tray)
            pick(t, "Show")
            check(f"Show, {title}: it opens without a field", (t.shows(), kept(t)), (True, True))
            check("... and never takes the focus", t.interactivity, 0)
            if docked:
                check("... at the bottom, and windows make room", (t.anchor, t.size, t.zone), (14, (0, t.size[1]), t.size[1]))
            check("... Ctrl+C goes out as keys", typed(t, "ctrl", "c"), chord(29, 46))
            check("... and Alt+Tab", typed(t, "alt", "tab"), chord(56, 15))
            check("... and Esc, an arrow and a letter", typed(t, "esc", "right", "a"), chord(1) + chord(106) + chord(30))
            check("... and Tab", typed(t, "tab"), chord(15))
            t.events.clear()
            hold(t, "super", touch=True)
            t.run(0.7)
            release(t, touch=True)
            t.click("e", touch=True)
            t.run(0.1)
            check("... and Super+E", t.events, chord(125, 18))
            made = t.surfaces_made
            for _ in range(2):
                t.focus()
                t.run(0.4)
                t.bus.kwin["touch"] = False
                t.report("a")
                t.run(0.4)
                leave(t)
                t.run(0.6)
                t.bus.kwin["touch"] = True
            check("... fields come and go, and it stays as it is", (t.shown(), t.surfaces_made - made, t.most_surfaces), (True, 0, 1))
            pin(t)
            check("... and it closes when the pin is taken out", (t.shows(False), kept(t)), (False, False))

    with desktop("function_row = true\nfunction_row_mode = fkeys\nstart_visible = false\n", hidden=True) as t:
        t.until(lambda: t.bus.tray)
        show(t)
        t.click("alt", touch=True)
        # F1 to F12 are the first the hit map calls "key".
        f4 = [line.split()[1:] for line in t.hits_file.read_text().splitlines() if line.startswith("key ")][3]
        t.events.clear()
        fingers(t, ("down", 1, tuple(int(at) * 256 for at in f4)), ("up", 1))
        t.run(0.1)
        check("Opened by Show: Alt+F4", t.events, chord(56, 62))

    # From the keyboard itself, on one that a field opened.
    for title, config in shapes:
        with desktop(config + "start_visible = false\n", hidden=True, panel=True) as t:
            t.until(lambda: t.bus.tray)
            t.focus()
            t.shows()
            pin(t)
            check(f"The pin, {title}: on", (t.shown(), kept(t)), (True, True))
            leave(t)
            check("... it stays when the field goes", t.shows(), True)
            pin(t)
            check("... and closes when it is off again", (t.shows(False), kept(t)), (False, False))
            t.focus()
            t.shows()
            pin(t)
            pin(t)
            check("... in a field it only stops being pinned", (t.shows(), kept(t)), (True, False))
            leave(t)
            check("... and closes with that", t.shows(False), False)

    # What opens it on purpose, what closes it then, and what doesn't.
    for mode in ("floating", "docked"):
        with desktop(f"mode = {mode}\nstart_visible = false\n", hidden=True, panel=True) as t:
            t.until(lambda: t.bus.tray)
            for title, opens, closes in [
                ("Show and Hide in the menu", lambda: pick(t, "Show"), lambda: pick(t, "Hide")),
                ("--show and --hide", lambda: t.command("--show"), lambda: t.command("--hide")),
                ("--toggle", lambda: t.command("--toggle"), lambda: t.command("--toggle")),
                ("Show and \u00d7", lambda: pick(t, "Show"), lambda: t.click("hide", touch=True)),
                ("Show and switching it off", lambda: pick(t, "Show"), lambda: switch(t, False)),
            ]:
                opens()
                opened = t.shows(), kept(t)
                closes()
                check(f"{title}, {mode}", (opened, (t.shows(False), kept(t))), ((True, True), (False, False)))
            show(t)
            check("Off: Show opens it, and switches nothing", (t.shows(), icon(t)), (True, off))
            switch(t, True)
            check("... a tap switches it on, and it stays", (t.shows(), kept(t)), (True, True))
            t.command("--hide")
            t.shows(False)
            t.focus()
            t.shows()
            t.command("--show")
            t.until(lambda: kept(t))
            leave(t)
            check("--show keeps one that a field opened", (t.shows(), t.exists()), (True, True))

    # A tap shows it where fields don't open it.
    with desktop("mode = docked\nauto_show = false\nstart_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        for wanted in (True, False):
            tap_tray(t)
            check(f"Docked without auto-show, a tap, and it shows: {wanted}", t.shows(wanted), wanted)

    # Another mode, and the lock screen, on the way.
    with desktop("mode = docked\nstart_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        show(t)
        for cell, zone in (("mode:0", -1), ("mode:1", -1), ("mode:3", None), ("mode:2", None)):
            hold(t, "grip", touch=True)
            t.run(0.7)
            release(t, touch=True)
            t.click(cell, touch=True)
            t.run(0.4)
            check(f"It stays through {cell}", (t.shown(), kept(t), t.zone, t.most_surfaces), (True, True, zone or t.size[1], 1))
        t.lock()
        t.focus(purpose=8)
        check("The lock screen has its own keyboard", ("hide" in t.hits(), "move" in t.hits()), (False, False))
        leave(t)
        t.lock(False)
        check("... and it is back afterwards", (t.shows(), kept(t)), (True, True))
    # At login the docked one would take a part of the screen.
    for mode, wanted in (("docked", False), ("floating", True)):
        with desktop(f"mode = {mode}\nstart_visible = true\n", hidden=not wanted, panel=True) as t:
            t.until(lambda: t.bus.tray)
            check(f"Open at logout, {mode}: open at login: {wanted}", (t.shows(wanted), t.exists()), (wanted, wanted))

    # One that a field opened stays that in another mode.
    with desktop("start_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        t.focus()
        t.shows()
        hold(t, "grip", touch=True)
        t.run(0.7)
        release(t, touch=True)
        t.click("mode:2", touch=True)
        check("Opened by a field, then docked", (t.shows(), kept(t), len(t.panels & t.painted)), (True, False, 1))
        leave(t)
        t.run(0.6)
        check("... it closes with the field", (t.shown(), t.exists()), (False, False))

    # Its height: a drag moves the windows once, when it ends.
    with desktop("mode = docked\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        show(t)
        height = t.size[1]
        # The dock's resize grip is in the strip, between these two.
        (left, y), (right, _) = t.pos("gear"), t.pos("hide")
        x = (left + right) // 2
        t.send("wl_touch", 0, 51, 53, t.ids["wl_surface"], 2, x, y)
        t.send("wl_touch", 3)
        t.run(0.1)
        t.send("wl_touch", 2, 54, 2, x, y - 40 * 256)
        t.send("wl_touch", 3)
        t.run(0.2)
        check("Opened by Show, its height is dragged: windows wait", t.zone, height)
        release(t, touch=True)
        t.run(0.2)
        check("... and make room at the end", (t.size[1], t.zone), (height + 40, height + 40))

    with desktop("mode = docked\nstart_visible = false\n", hidden=True, panel=True, before=dialog) as t:
        t.until(lambda: t.bus.tray)
        show(t)
        pick(t, "About")
        t.shows(False)
        (t.home / "close").touch()
        check("Docked, it is back after the About box", (t.shows(), kept(t)), (True, True))

    def second_output(t, width, height):
        """Plug in another monitor: the two."""
        first = t.ids["wl_output"]
        t.screen = (width, height)
        t.send("wl_registry", 0, 90, "wl_output", 2)
        t.run(0.3)
        return first, t.ids["wl_output"]

    # Two monitors.
    with desktop("mode = docked\nstart_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        _, other = second_output(t, 1920, 1080)
        t.geometries.clear()
        show(t)
        check("Docked with two monitors, Show: KWin chooses, and it is as wide at once", (t.layer_output, {w for w, _ in t.geometries}), (0, {1920}))
        t.command("--hide")
        t.shows(False)
        t.focus()
        t.shows()
        t.send("wl_surface", 0, other)
        t.run(0.2)
        t.geometries.clear()
        pin(t)
        check("The pin leaves it on its monitor", (t.layer_output, {w for w, _ in t.geometries}), (other, {1920}))
        t.send("wl_surface", 0, other)
        t.run(0.1)
        hold(t, "grip", touch=True)
        t.run(0.7)
        release(t, touch=True)
        t.click("mode:0", touch=True)
        t.run(0.3)
        check("... and so does another mode", (t.shown(), t.zone, t.layer_output), (True, -1, other))

    # A height from a taller screen: the grip and × are at the top.
    def saved_height(t):
        lines = (t.home / ".config/pkboard/config").read_text().splitlines()
        return [line for line in lines if line.startswith("height")]

    for kept_open in (True, False):
        with desktop("mode = docked\nstart_visible = false\nheight = 1500\n", hidden=True, panel=True, screen=(1280, 2048)) as t:
            t.until(lambda: t.bus.tray)
            if kept_open:
                show(t)
            else:
                t.focus()
                t.shows()
            tall = t.image[1]
            t.screen = (2048, 1280)
            t.resize_screen(2048, 1280)
            t.run(0.6)
            check(f"A tall dock on a screen that was turned, kept: {kept_open}", (tall, t.image[:2]), (1500, (2048, 960)))
            if kept_open:
                check("... it takes no more of the screen than that", (t.size, t.zone), ((0, 960), 960))
                t.command("--hide")
                t.shows(False)
                show(t)
                check("... its height stays saved", (t.image[1], saved_height(t)), (960, ["height = 1500"]))
                t.screen = (1280, 2048)
                t.resize_screen(1280, 2048)
                t.run(0.6)
                check("... and is back when the screen is", (t.image[1], t.zone), (1500, 1500))

    # Only the surface changes: what is armed, and the pane, stay.
    for mode in ("floating", "docked"):
        for how, keep in (("the pin", pin), ("--show", lambda t: t.command("--show"))):
            with desktop(f"mode = {mode}\nstart_visible = false\n", hidden=True, panel=True) as t:
                t.until(lambda: t.bus.tray)
                t.focus()
                t.shows()
                t.click("ctrl", touch=True)
                keep(t)
                t.until(lambda: kept(t))
                t.run(0.3)
                check(f"An armed Ctrl after {how}, {mode}", typed(t, "c"), chord(29, 46))
                t.click("emoji", touch=True)
                t.run(0.2)
                pin(t)
                check(f"The emoji after the pin is taken out, {mode}", (t.shows(), kept(t), "q" in t.hits()), (True, False, False))
                keep(t)
                t.until(lambda: kept(t))
                t.run(0.3)
                check(f"... and after {how}", (t.shown(), "q" in t.hits()), (True, False))

    # With the mouse as the last input KWin doesn't show its panel.
    with desktop("mode = docked\nstart_visible = false\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        t.focus()
        t.shows()
        pin(t)
        t.bus.kwin["touch"] = False
        pin(t)
        t.run(0.4)
        check("The pin taken out with a mouse: it closes", (t.exists(), "Show" in tray_menu(t)), (False, True))

    # The number pad goes with its field, unless somebody chose it.
    for mode in ("floating", "docked"):
        with desktop(f"mode = {mode}\nstart_visible = false\nadaptive_layouts = true\n", hidden=True, panel=True) as t:
            t.until(lambda: t.bus.tray)
            show(t)
            t.focus(purpose=2)
            t.run(0.5)
            pad = "q" in t.hits()
            leave(t)
            t.run(0.1)
            t.focus(purpose=2)
            t.run(0.6)
            between = "q" in t.hits()
            leave(t)
            t.run(0.6)
            check(f"Letters again after a number field, {mode}", (pad, between, "q" in t.hits()), (False, False, True))
            t.click("numpad", touch=True)
            t.focus(purpose=2)
            t.run(0.3)
            leave(t)
            t.run(0.6)
            check(f"... but not if the pad was chosen, {mode}", "q" in t.hits(), False)
            t.click("numpad", touch=True)
            t.command("--hide")
            t.shows(False)
            t.bus.kwin["touch"] = False
            switch(t, False)
            t.focus(purpose=2)
            t.run(0.3)
            leave(t)
            t.run(0.1)
            show(t)
            check(f"... nor after one that came and went meanwhile, {mode}", "q" in t.hits(), True)

    # The only monitor goes, for longer than a moment.
    for mode in ("floating", "docked"):
        for hidden_meanwhile in (False, True):
            with desktop(f"mode = {mode}\nstart_visible = false\n", hidden=True, panel=True) as t:
                t.until(lambda: t.bus.tray)
                show(t)
                output = list(t.globals).index("wl_output") + 1
                t.send("layer", 1)
                t.send("wl_registry", 1, output)
                t.run(1)
                check(f"Without a monitor, {mode}", (t.exists(), "Show" in tray_menu(t)), (False, True))
                if hidden_meanwhile:
                    t.command("--hide")
                    t.run(0.2)
                t.send("wl_registry", 0, output, "wl_output", 2)
                back = not hidden_meanwhile
                check(f"... it is back with the next one: {back}", (t.shows(back), "Hide" in tray_menu(t)), (back, back))

    # The tray's menu: a floating keyboard would cover it.
    for mode, level in (("floating", 2), ("docked", 3)):
        with desktop(f"mode = {mode}\nstart_visible = false\n", hidden=True, panel=True) as t:
            t.until(lambda: t.bus.tray)
            show(t)
            t.bus.ask_tray("/MenuBar", menu, "AboutToShow", "i", 0)
            t.run(0.2)
            check(f"Its layer while the tray's menu is open, {mode}", t.level, level)

    # The double tap that resets the size.
    with desktop("mode = docked\nheight = 450\n", hidden=True, panel=True) as t:
        t.until(lambda: t.bus.tray)
        show(t)
        before = t.size, t.zone
        (left, y), (right, _) = t.pos("gear"), t.pos("hide")
        for _ in range(2):
            fingers(t, ("down", 2, ((left + right) // 2, y)), ("up", 2))
        t.run(0.4)
        check("Two taps on the dock's grip reset its height", (before, (t.size, t.zone)), (((0, 450), 450), ((0, 343), 343)))

    # The grip has a small pin while it stays open, and the menu's pin is lit.
    def around(t, name, wide=12, tall=10):
        x, y = (at // 256 for at in t.pos(name))
        _, _, stride, picture = t.image
        return b"".join(picture[row * stride + (x - wide) * 4 : row * stride + (x + wide) * 4] for row in range(y - tall, y + tall))

    with desktop("start_visible = false\n", hidden=True) as t:
        t.until(lambda: t.bus.tray)
        t.focus()
        t.shows()
        looks = []
        for _ in range(3):
            t.point(*t.pos("hide"))
            t.run(0.1)
            grip = around(t, "move", 27, 18)  # The whole key: the mark is in its corner.
            hold(t, "grip", touch=True)
            t.run(0.7)
            release(t, touch=True)
            t.run(0.1)
            looks.append((grip, around(t, "mode:4")))
            t.click("mode:4", touch=True)
            t.run(0.3)
        for what, (free, kept, again) in zip(("The grip has a pin", "The menu's pin is lit"), zip(*looks)):
            check(f"{what} while it stays open", (free != kept, free == again), (True, True))

    with desktop(alone=True) as t:
        t.until(lambda: t.bus.tray)
        hold(t, "grip", touch=True)
        t.run(0.7)
        release(t, touch=True)
        t.run(0.2)
        check("Without KWin it never closes by itself: no pin", [name for name in t.hits() if name.startswith("mode:")], [f"mode:{i}" for i in range(4)])

    # Package a new key down and the previous key up in one touch frame.
    with app() as t:
        t.focus()
        word = "hello world"
        for i, letter in enumerate(word):
            finger = i % 2 + 1
            x, y = t.pos(letter)
            t.send("wl_touch", 0, 51, 100 + i * 80, t.ids["wl_surface"], finger, x, y)
            if i:
                t.send("wl_touch", 1, 52, 120 + i * 80, 3 - finger)
            t.send("wl_touch", 3)
            t.run(0.04)
        fingers(t, ("up", finger))
        t.run(0.2)
        check("Thumbs overlap within one frame", t.events, [("text", c) for c in word])

    # A pen. It stays near the keyboard from one key to the next, so it hovers
    # over the next key before it taps that.
    def tap(t, *keys):
        for key in keys:
            t.pen_move(*t.pos(key))
            t.pen_down(*t.pos(key))
            t.run(0.03)
            t.pen_up()
            t.run(0.06)

    for title, config, kw in [
        ("floating keyboard", "", {}),
        ("split keyboard", "split = true\n", {"screen": (1920, 1080)}),
        ("docked keyboard", "mode = docked\n", {"screen": (1280, 800), "panel": True, "hidden": True, "kwin": True}),
        ("lock screen", "", {"screen": (1280, 800), "panel": True}),
    ]:
        with app(config=config, **kw) as t:
            if title == "lock screen":
                t.lock()
            t.focus()
            t.until(t.shown)
            tap(t, "a", "p", "bk", " ", "shift", "q")
            keys = [("text", "a"), ("text", "p"), ("key", 14, 1), ("key", 14, 0), ("text", " "), ("text", "Q")]
            t.until(lambda: len(t.events) >= len(keys))
            check(f"A pen taps keys on the {title}", t.events, keys)

    with app() as t:
        t.focus()
        before = t.image[3]
        t.pen_move(*t.pos("a"))
        t.run(0.1)
        check("A key lights up under the pen", t.image[3] != before, True)
        t.pen_away()
        t.run(0.1)
        check("It goes out when the pen leaves", t.image[3] == before, True)
        t.pen_move(*t.pos("grip"))
        t.run(0.1)
        check("The pen's cursor changes over the grip", t.pen_shapes[-1:], [(81, 13)])
        # The frame ends what belongs together: until then nothing happens,
        # and then at the last position.
        t.pen_move(*t.pos("a"))
        t.pen_event(8, 82)
        t.run(0.7)
        t.pen_event(10, *t.pos("bk"))
        t.run(0.1)
        before = t.events[:]
        t.pen_frame()
        t.run(0.1)
        check("The pen acts on a whole frame", (before, t.events), ([], [("key", 14, 1), ("key", 14, 0)]))
        t.pen_up()

    # Either button on its barrel makes a tap a right click.
    with app() as t:
        t.focus()
        t.pen_move(*t.pos("a"))
        for button in (0x14B, 0x14C):
            t.pen_button(True, button)
            t.run(0.1)
            tap(t, "a")
            t.pen_button(False, button)
        t.pen_button(True)
        t.pen_button(False)
        t.run(0.1)
        tap(t, "a")
        check("Tapping with the pen's button held", t.events, [("text", "A"), ("text", "A"), ("text", "a")])

    # The hand that holds the pen rests on the screen.
    with app() as t:
        t.focus()
        hold(t, "bk", touch=True)
        t.events.clear()
        t.pen_move(*t.pos("a"))
        t.run(0.7)
        check("A pen that comes near stops a held finger", t.events, [])
        fingers(t, ("down", 4, "z"), ("up", 4), ("down", 5, "x"))
        t.pen_down(*t.pos("a"))
        fingers(t, ("down", 6, "y"), ("up", 6), ("up", 5), ("up", 2))
        t.pen_up()
        t.run(0.1)
        check("Fingers do nothing around a pen", t.events, [("text", "a")])
        t.pen_away()
        t.click("b", touch=True)
        check("Fingers type again without the pen", t.events, [("text", "a"), ("text", "b")])

    # KWin doesn't tell when a pen goes from the keyboard to a title bar, or it
    # may be left lying there. Once it is still for a while it is forgotten.
    with app() as t:
        t.focus()
        dark = t.image[3]
        t.pen_move(*t.pos("a"))
        fingers(t, ("down", 5, "bk"))
        t.run(0.8)
        check("A pen held still keeps its light on", t.image[3] != dark, True)
        t.run(1.2)
        check("A pen that is still for long lights nothing", t.image[3] == dark, True)
        # The hand that rested there all along still doesn't type.
        t.run(0.6)
        fingers(t, ("up", 5))
        check("A hand that came with the pen types nothing", t.events, [])
        t.click("b", touch=True)
        t.click("c")
        check("Fingers and the mouse work around a still pen", t.events, [("text", "b"), ("text", "c")])
        hold(t, "bk", touch=True)
        t.events.clear()
        t.pen_event(10, *t.pos("d"))
        t.pen_frame()
        t.run(0.7)
        check("A pen that moves again is near again", t.events, [])
        hold(t, "bk", "pen")
        t.run(2)
        t.events.clear()
        t.run(0.4)
        check("A pen that presses is never forgotten", ("key", 14, 1) in t.events, True)

    # A press must not outlast its release because a pen came near.
    def mouse_button(t, down):
        t.send("wl_pointer", 3, 31, 31, 272, int(down))
        t.send("wl_pointer", 5)

    def set_config(t, change):
        config = t.home / ".config/pkboard/config"
        config.write_text(change(config.read_text()))
        t.command("--reload")
        t.run(0.3)

    for setting in ("true", "false"):
        with app(config=f"pen_typing = {setting}\n" + place, screen=(1280, 800)) as t:
            t.focus("hello")
            hold(t, "bk")
            t.pen_move(*t.pos("a"))
            t.run(0.6)
            going = ("key", 14, 1) in t.events[2:]
            mouse_button(t, False)
            t.run(0.1)
            t.events.clear()
            t.run(0.6)
            check(f"A mouse press ends under a pen, pen_typing = {setting}", (going, t.events), (setting == "false", []))
            t.pen_away()
            x, y = t.pos("grip")
            hold(t, "grip")
            for _ in range(2):
                t.send("relative_pointer", 0, 0, 0, 0, -20 * 256, 0, -20 * 256)
                t.point(x, y - 20 * 256)
                t.run(0.05)
            t.pen_move(*t.pos("a"))
            mouse_button(t, False)
            t.pen_away()
            t.run(0.1)
            before = t.margin
            t.send("relative_pointer", 0, 0, 0, 0, -50 * 256, 0, -50 * 256)
            t.run(0.1)
            check(f"A mouse drag ends under a pen, pen_typing = {setting}", (before[0] < 400, t.margin), (True, before))
    with app(config="pen_typing = false\n") as t:
        t.focus()
        t.pen_move(*t.pos("a"))
        t.click("b")
        check("The mouse types under a pen that may not", t.events, [("text", "b")])
        hold(t, "bk")
        t.pen_move(*t.pos("a"))
        set_config(t, lambda text: text.replace("pen_typing = false", "pen_typing = true"))
        mouse_button(t, False)
        t.run(0.1)
        t.events.clear()
        t.run(0.6)
        check("A mouse press ends when the setting changes", t.events, [])

    # A cell the mouse has armed doesn't act on the pen's account.
    with app() as t:
        t.focus()
        t.click("globe", hold=0.65)
        hold(t, "lang:2")
        t.pen_move(*t.pos("a"))
        mouse_button(t, False)
        t.run(0.2)
        check("A pen disarms a menu", "it_IT" in (t.home / ".config/pkboard/config").read_text(), False)

    # The keyboard changes under a pen that is pressing.
    with app() as t:
        t.focus("hello")
        t.click("?123")
        t.run(0.2)
        hold(t, "bk", "pen")
        t.run(0.6)
        set_config(t, lambda text: text.replace("key_repeat_interval = 100", "key_repeat_interval = 90"))
        t.events.clear()
        t.run(0.6)
        check("Reloading a pane ends the pen's press", t.events, [])
    with app() as t:
        t.focus()
        hold(t, "super", "pen")
        t.run(0.7)
        t.send_map("de")
        t.run(0.3)
        t.pen_up()
        t.pen_away()
        t.click("v")
        check("Another layout undoes the pen's long press", t.events, [("text", "v")])
    with app() as t:
        t.focus()
        hold(t, "super", "pen")
        t.run(0.7)
        t.send("wl_touch", 4)
        t.run(0.1)
        t.pen_up()
        t.pen_away()
        t.click("v")
        check("Cancelled touches leave the pen's press alone", ("key", 125, 1) in t.events, True)
    # KWin closes the surface, and the keyboard opens a new one.
    with app() as t:
        t.focus()
        t.pen_move(*t.pos("a"))
        t.send("layer", 1)
        t.run(0.7)
        t.click("b", touch=True)
        check("A closed surface takes its pen along", t.events, [("text", "b")])
    with app() as t:
        t.focus("hello")
        hold(t, "bk", "pen")
        t.run(0.6)
        t.send("wl_registry", 1, list(t.globals).index("wl_seat") + 1)
        t.run(0.1)
        t.events.clear()
        t.run(0.6)
        check("A seat that goes takes its pen along", t.events, [])

    with app() as t:
        check("The tablet's own controls are let go", sorted(t.pad_parts_gone), ["pad", "pad_group", "pad_ring", "pad_strip"])

    # Some compositors make mouse events of a pen too.
    with app() as t:
        t.focus()
        x, y = t.pos("bk")
        t.pen_move(x, y)
        t.point(x, y)
        t.pen_down(x, y)
        t.press_again()
        t.pen_up()
        t.press_again()
        check("A pen that is also a mouse presses once", t.events, [("key", 14, 1), ("key", 14, 0)])

    # The pen can go away in the middle of a press, without lifting.
    def unplug_pen(t):
        t.pen_over = None
        t.pen_event(5)

    def unplug_tablet(t):
        t.pen_over = None
        if "tablet" in t.ids:
            t.send("tablet", 4)
            t.send("pad", 7)

    for title, lose, back in [
        ("out of reach", Display.pen_away, lambda t: None),
        ("removed", unplug_pen, Display.new_pen),
        ("off its tablet", unplug_tablet, Display.plug_in_tablet),
    ]:
        for key, first in [("bk", 2), ("a", 0)]:
            with app(config="swipe_typing = true\n") as t:
                t.focus()
                hold(t, key, "pen")
                lose(t)
                t.run(0.05)
                sent = len(t.events)
                t.run(0.7)
                check(f"A pen that is {title} holds nothing: {key}", (sent, len(t.events)), (first, first))
                t.events.clear()
                back(t)
                tap(t, "b")
                check(f"A pen that was {title} types again: {key}", t.events, [("text", "b")])
        with app() as t:
            t.focus()
            hold(t, "super", "pen")
            t.run(0.7)
            lose(t)
            t.run(0.1)
            t.click("v")
            check(f"A pen that is {title} leaves no Super on", t.events, [("text", "v")])
        with app(config=place, screen=(1280, 800)) as t:
            t.focus()
            x, y = t.pos("grip")
            hold(t, "grip", "pen")
            t.pen_move(x, y - 20 * 256)
            t.pen_move(x, y - 30 * 256)
            t.run(0.1)
            lose(t)
            moved = t.margin
            t.point(x, y - 60 * 256)
            t.run(0.1)
            t.point(x, y - 90 * 256)
            t.run(0.1)
            check(f"A pen that is {title} drops the keyboard", (moved != (400, 0, 0, 400), t.margin), (True, moved))

    # The keyboard goes from under the pen, and comes back as a new surface.
    with app() as t:
        t.focus()
        tap(t, "hide")
        t.run(0.3)
        check("The pen hides the keyboard", hidden(t), True)
        t.command("--show")
        t.run(0.5)
        tap(t, "a")
        check("The pen types on the new surface", t.events, [("text", "a")])
        # Nobody tells that the pen left a surface that is gone.
        t.pen_down(*t.pos("x"))
        t.command("--hide")
        t.run(0.3)
        t.command("--show")
        t.run(0.7)
        t.click("b", touch=True)
        check("A pen that was over the old surface is forgotten", t.events, [("text", "a"), ("text", "b")])

    # A mouse moved a moment ago; the pen still drags by its own positions.
    with app(config=place, screen=(1280, 800)) as t:
        t.focus()
        t.send("relative_pointer", 0, 0, 0, 256, 256, 256, 256)
        drag_grip(t, "pen", (50, 30))
        check("A pen drags right after the mouse moved", t.margin, (430, 0, 0, 450))

    with app(config="swipe_typing = true\n") as t:
        t.focus()
        t.click("emoji", touch="pen")
        t.run(0.2)
        x, y = t.pos("key")
        t.pen_move(x, y)
        t.run(0.1)
        before = t.image[3]
        t.pen_down(x, y)
        for step in range(1, 5):
            t.pen_move(x, y - step * 20 * 256)
        t.run(0.1)
        t.pen_up()
        t.pen_away()
        t.run(0.1)
        check("A pen scrolls the emoji", (t.image[3] != before, t.events), (True, []))

    # The setting for the normal keys. The strip, the grips, × and the menus
    # take the pen either way.
    def pen_setting(t):
        lines = (t.home / ".config/pkboard/config").read_text().splitlines()
        return [line for line in lines if line.startswith("pen_typing")]

    with app() as t:
        t.focus()
        tap(t, "a")
        t.pen_away()
        t.save()
        check("Pens type unless told otherwise", (t.events, pen_setting(t)), ([("text", "a")], ["pen_typing = true"]))
    off = "pen_typing = false\n"
    with app(config=off + place, screen=(1280, 800)) as t:
        t.focus()
        before = t.image[3]
        t.pen_move(*t.pos("a"))
        t.run(0.1)
        lit = t.image[3] != before
        tap(t, "a", "bk", "shift", "enter")
        hold(t, "bk", "pen")
        t.run(0.6)
        release(t, "pen")
        check("With the setting off a pen presses no key", (lit, t.events), (False, []))
        t.pen_move(*t.pos("a"))
        t.click("b", touch=True)
        check("Fingers type under such a pen", t.events, [("text", "b")])
        # What a finger holds down is not the hovering pen's to move.
        hold(t, "x", touch=True)
        t.pen_move(*t.pos("p"))
        release(t, touch=True)
        check("Such a pen moves no finger", t.events, [("text", "b"), ("text", "x")])
        t.pen_away()
        t.focus()
        for key in "don":
            t.click(key, touch=True)
        t.events.clear()
        tap(t, 1)
        check("Such a pen picks a suggestion", [kind for kind, *_ in t.events], ["text"])
        drag_grip(t, "pen", (50, 30))
        check("Such a pen moves the keyboard", t.margin, (430, 0, 0, 450))
        tap(t, "emoji")
        t.run(0.2)
        t.events.clear()
        x, y = t.pos("key")
        t.pen_move(x - 20 * 256, y - 20 * 256)
        t.pen_down(x - 20 * 256, y - 20 * 256)
        t.pen_up()
        t.run(0.1)
        check("Such a pen types no emoji", t.events, [])
        tap(t, "emoji", "hide")
        t.run(0.3)
        check("Such a pen hides the keyboard", (hidden(t), pen_setting(t)), (True, ["pen_typing = false"]))
    with app(config=off) as t:
        t.focus()
        t.click("globe", hold=0.65)
        tap(t, "lang:2")
        t.run(0.2)
        check("Such a pen ticks a language", "it_IT" in (t.home / ".config/pkboard/config").read_text(), True)
        tap(t, "esc")
        t.events.clear()
        for setting, typed in [("true", [("text", "a")]), ("false", [])]:
            set_config(t, lambda text: re.sub("pen_typing = .*", f"pen_typing = {setting}", text))
            t.events.clear()
            tap(t, "a")
            check(f"Reloading the setting: {setting}", t.events, typed)

    # Both edges of the reported text can change. Keep the cursor at
    # byte 2000 in each 4000-byte window, even when it moves in the document.
    for move in (False, True):
        for backspace in (False, True):
            with app() as t:
                left = "An example sentence. " * 110 + "still "
                right = " Another sentence follows." * 100
                t.focus(left[-2000:] + right[:2000], 2000)
                typed = "ilx" if backspace else "il"
                for i, ch in enumerate(typed, 1):
                    t.click(ch)
                    t.report((left + typed[:i])[-2000:] + right[:2000], 2000)
                if backspace:
                    t.click("bk")
                t.click("l")
                text = left + "ill" + right
                p = len(left) + (-1 if move else 3)
                t.report(text[p - 2000:p + 2000], 2000)
                t.events.clear()
                t.click(0)
                check(f"Sliding text, moved {move}, Backspace {backspace}", t.events, [] if move else corrected)

    # A smaller screen pushes the keyboard up by 50 pixels, one row of keys.
    # The mouse rests, so no new position comes, but "s" is under it now.
    place = "x = 400\ny = 400\nwidth = 800\nheight = 300\n"
    with app(config=place, screen=(1280, 800)) as t:
        t.focus()
        t.click("w")
        t.report("w")
        t.events.clear()
        t.resize_screen(1280, 650)
        t.run(0.3)
        moved_to = t.margin
        t.press_again()
        check("Keyboard moves under a resting mouse", (moved_to, t.events), ((350, 0, 0, 400), [("text", "s")]))

    place_of_plain = place + "split_inset = 70\nsplit_lift = 90\n"

    # A drag can also change which key lies under a stationary mouse.
    # Exercise both sources of absolute motion, with and without a fresh
    # pointer position before the click.
    for finger in [True, False]:
        for motion in [False, True]:
            with app(config=place, screen=(1280, 800)) as t:
                t.focus()
                t.click("w")
                t.report("w")
                t.events.clear()
                x, y = t.pos("w")
                gx, gy = t.pos("grip")
                if finger:
                    # Grab the move grip and drag it up a row: the motion
                    # that crosses the deadzone is the drag's grab point.
                    t.send("wl_touch", 0, 51, 53, t.ids["wl_surface"], 2, gx, gy)
                    t.send("wl_touch", 3)
                    t.send("wl_touch", 2, 60, 2, gx, gy - 13 * 256)
                    t.send("wl_touch", 3)
                    t.send("wl_touch", 2, 60, 2, gx, gy - 63 * 256)
                    t.send("wl_touch", 3)
                    t.send("wl_touch", 1, 52, 70, 2)
                    t.send("wl_touch", 3)
                    y += 50 * 256
                    source, top, letter = "Finger", 350, "s"
                else:
                    # A left-drag on the grip moves W down with the pointer.
                    t.point(gx, gy)
                    t.send("wl_pointer", 3, 31, 31, 272, 1)
                    t.send("wl_pointer", 5)
                    t.point(gx, gy + 13 * 256)
                    t.point(gx, gy + 63 * 256)
                    t.send("wl_pointer", 3, 32, 36, 272, 0)
                    t.send("wl_pointer", 5)
                    t.point(x, y)
                    source, top, letter = "Left-button", 450, "w"
                t.run(0.2)
                if motion:
                    t.point(x + 256, y)
                t.press_again()
                check(
                    f"{source} drag, new mouse position {motion}",
                    (t.margin, t.events),
                    ((top, 0, 0, 400), [("text", letter)]),
                )

    # The floating split's halves move as mirror images.
    split = "mode = floating\nsplit = true\nx = 45\ny = 45\n"
    saved = ("x", "y", "split_inset", "split_lift")

    def config_of(t):
        text = (t.home / ".config/pkboard/config").read_text()
        return text, {k: v for k, v in (line.split(" = ", 1) for line in text.splitlines()) if k in saved}

    def shift(t, before):
        """How far the halves' keys moved: the left's right, the right's left."""
        keys = ("esc", "tab", "1", "q", "a", "z", "6", "7", "p", "m", "enter", "right", "hide", "move")
        # On a busy machine a keyboard that was just shown takes a while.
        end = time.monotonic() + 5
        while not all(k in t.hits() for k in keys) and time.monotonic() < end:
            t.run(0.05)
            time.sleep(0.01)
        now = t.hits()
        moved = {(now[k][0] - before[k][0]) * (1 if k in "esc tab 1 q a z 6" else -1) for k in keys}
        return moved.pop() if len(moved) == 1 else moved

    def edges(t):
        """The input region's outer edges, from the screen's, and its gap."""
        (x, _, w, _), (x2, _, w2, _) = t.region
        return x, t.screen[0] - x2 - w2, x2 - x - w

    for how in ("mouse", "stylus", "touch", "pen"):
        touch = {"touch": True, "pen": "pen"}.get(how, False)
        with app(config=split, screen=(1920, 1080)) as t:
            t.focus()
            before = dict(t.hits())
            check(f"Split starts at the edges, {how}", (t.size, t.margin, edges(t)[:2]), ((1920, 343), (0, 0, 0, 0), (0, 0)))
            surface = t.ids["wl_surface"]
            # The timer that looks for an off-screen keyboard saves too.
            t.run(0.7)
            drag_grip(t, how, (-60, -40), (-200, -300))
            check(
                f"Split drag inwards and up, {how}",
                (shift(t, before), t.margin, edges(t)[:2], t.ids["wl_surface"] == surface),
                (200, (0, 0, 300, 0), (200, 200), True),
            )
            for key in ("q", "p"):
                t.click(key, touch=touch)
            check(f"Split keys type after the move, {how}", t.events, [("text", "q"), ("text", "p")])
            text, place = config_of(t)
            check(f"Split place is saved, {how}", place, {"x": "45", "y": "45", "split_inset": "200", "split_lift": "300"})
            # Hidden and shown again, and after a restart.
            t.save()
            t.command("--show")
            t.run(0.5)
            check(f"Split place after hide and show, {how}", (shift(t, before), t.margin), (200, (0, 0, 300, 0)))
            # Past every limit and part of the way back: the grip is under
            # the pointer again.
            drag_grip(t, how, (-900, -900), (30, 20))
            check(f"Split drag past the limits and back, {how}", (shift(t, before), t.margin), (170, (0, 0, 280, 0)))
            drag_grip(t, how, (-900, -900))
            check(
                f"Split halves stop short of each other, {how}",
                (edges(t)[:2], 15 < edges(t)[2] < 25, t.margin),
                ((449, 449), True, (0, 0, 1080 - 343, 0)),
            )
            t.events.clear()
            for key in ("6", "7", "h", "j"):
                t.click(key, touch=touch)
            check(f"Split keys type at the closest gap, {how}", t.events, [("text", c) for c in "67hj"])
            drag_grip(t, how, (900, 900))
            check(f"Split drag back to the edges, {how}", (shift(t, before), t.margin), (0, (0, 0, 0, 0)))
        with app(config=text, screen=(1920, 1080)) as t:
            check(f"Split place after a restart, {how}", (shift(t, before), t.margin), (200, (0, 0, 300, 0)))

        with app(config=place_of_plain, screen=(1280, 800)) as t:
            t.focus()
            drag_grip(t, how, (-100, -50))
            check(
                f"Plain floating drag, {how}",
                (t.margin, config_of(t)[1]),
                ((350, 0, 0, 300), {"x": "300", "y": "350", "split_inset": "70", "split_lift": "90"}),
            )

    # The grip's hold, a popup and a pane on halves that were moved.
    moved = split + "split_inset = 300\nsplit_lift = 400\n"
    with app(config=moved, screen=(1920, 1080)) as t:
        t.focus()
        before = dict(t.hits())
        hold(t, "grip", touch=True)
        t.run(0.7)
        release(t, touch=True)
        check("Holding the moved grip opens the mode menu", (len(t.region), t.margin), (3, (0, 0, 400, 0)))
        t.click("a", touch=True)
        check("The mode menu closes again", len(t.region), 2)
        t.events.clear()
        hold(t, "e", touch=True)
        t.run(0.7)
        check("A popup on the moved split takes touches", len(t.region), 3)
        release(t, touch=True)
        t.events.clear()
        t.click("?123", touch=True)
        t.run(0.2)
        # Whole, in line with the left half, so its abc key is where ?123 was.
        check(
            "The symbols open where the left half is",
            (t.size, t.margin, t.hits()["abc"][0] + 300, t.hits()["abc"][1], t.region),
            ((936, 343), (1080 - 400 - 343, 0, 0, 300), *before["?123"], None),
        )
        drag_grip(t, "touch", (50, 30))
        check("Dragging the symbols", t.margin, (1080 - 370 - 343, 0, 0, 350))
        t.click("abc", touch=True)
        t.run(0.2)
        check("The letters are back in halves", (shift(t, before), t.size, t.margin), (50, (1920, 343), (0, 0, 370, 0)))
        # A smaller screen, and the first one again.
        t.resize_screen(1280, 800)
        t.screen = (1280, 800)
        t.run(0.3)
        small = (edges(t)[0] == edges(t)[1] < 140, 15 < edges(t)[2] < 25, t.margin)
        t.resize_screen(1920, 1080)
        t.screen = (1920, 1080)
        t.run(0.3)
        check("Split fits a smaller screen", small, (True, True, (0, 0, 370, 0)))
        check("Split goes back on the larger one", (edges(t)[:2], t.margin), ((350, 350), (0, 0, 370, 0)))

    # Off the left edge of the left half, in several steps.
    with app(config=moved, screen=(1920, 1080)) as t:
        t.focus()
        t.click("?123", touch=True)
        t.run(0.2)
        drag_grip(t, "touch", (20, 0), (40, 10), (60, 30), (50, 30))
        check("Dragging the symbols in steps", t.margin, (1080 - 370 - 343, 0, 0, 350))

    # A finger moves the split up a row under a mouse that rests on Q.
    with app(config=moved, screen=(1920, 1080)) as t:
        t.focus()
        t.point(*t.pos("q"))
        t.run(0.1)
        drag_grip(t, "touch", (0, t.hits()["q"][1] - t.hits()["a"][1]))
        t.press_again()
        check("Moved split under a resting mouse", t.events, [("text", "a")])

    def slide(t, x, y):
        t.send("wl_touch", 2, 60, 2, int(x * 256), int(y * 256))
        t.send("wl_touch", 3)
        t.run(0.05)

    # A field of another kind takes the focus during a drag. The drag ends:
    # the number pad and the halves each have a place of their own.
    for first, then in [(3, 0), (0, 3)]:
        with app(config=moved, screen=(1920, 1080)) as t:
            t.focus(purpose=first)
            t.run(0.2)
            x, y = (v / 256 for v in t.pos("grip"))
            hold(t, "grip", touch=True)
            slide(t, x, y - 14)
            slide(t, x - 50, y - 64)
            t.focus(purpose=then)
            t.run(0.2)
            for i in range(4):
                slide(t, x - 60 - 5 * i, y - 70 - 5 * i)
            release(t, touch=True)
            if then:
                t.focus()
                t.run(0.2)
            lift, inset = (450, 350) if then else (400, 300)
            check(
                "Dragging the " + ("halves" if then else "number pad") + " while the field changes",
                (t.size, t.margin, edges(t)[:2]),
                ((1920, 343), (0, 0, lift, 0), (inset, inset)),
            )

    # The screen shrinks during a drag: fitted once the finger lifts.
    for name, config in [("split", split), ("plain", place_of_plain)]:
        with app(config=config, screen=(1920, 1080)) as t:
            t.focus()
            x, y = (v / 256 for v in t.pos("grip"))
            hold(t, "grip", touch=True)
            slide(t, x, y - 14)
            slide(t, x, y + (-714 if name == "split" else 286))
            t.resize_screen(1280, 800)
            t.screen = (1280, 800)
            t.run(0.2)
            release(t, touch=True)
            t.run(0.2)
            check(
                f"Screen shrinks during a drag, {name}",
                (t.size, t.margin),
                ((1280, 343), (0, 0, 800 - 343, 0)) if name == "split" else ((800, 300), (500, 0, 0, 400)),
            )

    def resize_grip(t):
        """The strip's, the first `resize` in the dump: the tail row has a dead one."""
        lines = t.hits_file.read_text().splitlines()
        return next(tuple(map(int, line.split()[1:])) for line in lines if line.startswith("resize "))

    # Up: the region grows along, but not past the top of the screen.
    for up, height in [(60, 403), (500, 1080 - 400)]:
        with app(config=moved, screen=(1920, 1080)) as t:
            t.focus()
            x, y = resize_grip(t)
            fingers(t, ("down", 2, (x * 256, y * 256)))
            slide(t, x, y - up)
            fingers(t, ("up", 2))
            t.until(lambda: t.size[1] == height, 3)
            check(
                f"Resizing the split up by {up}",
                (t.size, t.margin, [(top, h) for _, top, _, h in t.region]),
                ((1920, height), (0, 0, 400, 0), [(0, height)] * 2),
            )

    # A lift from a taller screen: the height follows the finger, 20 down,
    # and stays there while the finger does.
    with app(config=split + "split_lift = 700\n", screen=(1920, 800)) as t:
        t.focus()
        x, y = resize_grip(t)
        fingers(t, ("down", 2, (x * 256, y * 256)))
        heights = []
        top = 800 - t.margin[2] - t.size[1]
        for i in range(5):
            slide(t, x + i % 2, y + 20 - top)
            heights.append(t.covered()[3])
        fingers(t, ("up", 2))
        t.run(0.2)
        check(
            "Resizing the split under a still finger",
            (heights, t.size[1], t.margin, t.covered()),
            ([323] * 5, 323, (0, 0, 800 - 343, 0), None),
        )

    with app(config=moved, screen=(1920, 1080)) as t:
        t.focus()
        gap = edges(t)[2]
        x, y = resize_grip(t)
        fingers(t, ("down", 2, (x * 256, y * 256)))
        slide(t, x - 100, y)
        fingers(t, ("up", 2))
        t.run(0.2)
        check("Resizing the moved split", (edges(t)[:2], 60 < gap - edges(t)[2] < 110, t.margin), ((300, 300), True, (0, 0, 400, 0)))

    # Dragging what is as wide as the screen. The keyboard itself stays as it
    # is until the end, so KWin sees one new size at most, and has nothing to
    # upload: only small pieces over it move, once a frame.
    docked, halves = "mode = docked\n", "mode = floating\nsplit = true\n"

    def wide(config, scale=1.25):
        dock = docked in config
        t = app(config=config, screen=(2048, 1280), panel=True, scale=scale, hidden=dock, kwin=dock)
        if dock:
            # It doesn't show at login.
            t.focus()
            t.until(t.shown)
        return t

    def saved_size(t):
        """What the config file has of the size and place of the keys."""
        lines = (t.home / ".config/pkboard/config").read_text().splitlines()
        found = dict(line.split(" = ", 1) for line in lines if " = " in line)
        # Not there until something changed.
        usual = {"width": 936, "dock_width": 936, "height": 343}
        return tuple(int(found.get(k, usual.get(k, 0))) for k in ("width", "dock_width", "height", "dock_x", "split_inset", "split_lift"))

    def grab(t, how, grip):
        """Press a grip, and return how to drag it to somewhere from there."""
        touch = {"touch": True, "pen": "pen"}.get(how, False)
        t.run(0.2)
        x, y = resize_grip(t) if grip == "resize" else t.hits()["move"]
        drawn = t.commits
        hold(t, (x * 256, y * 256), touch)
        # The lit grip is a frame of its own.
        t.until(lambda: t.slow or t.commits > drawn, 2)
        t.geometries, t.damage, t.steps = t.geometries[-1:], [], 0

        def drag(right, down, wait=0.02):
            move_to(t, touch, int((x + right) * 256), int((y + down) * 256))
            t.run(wait)

        return drag, lambda: (release(t, touch), t.run(0.25))

    # Resizing stretches the keys' picture from where they were to where they
    # will be. A dock's own background is a piece below them.
    centred, left, right = (556, 0, 936, 343), (0, 0, 503, 343), (1545, 0, 503, 343)
    for name, config, by, was, will, size, saved in [
        ("dock", docked, (-60, -120), [centred], [(616, -120, 816, 463)], (2048, 463), (936, 816, 463, 0, 0, 0)),
        ("smaller dock", docked, (50, 90), [centred], [(506, 90, 1036, 253)], (2048, 253), (936, 1036, 253, 0, 0, 0)),
        ("full dock", docked + "dock_layout = full\n", (-60, -120), [(0, 0, 2048, 343)], [(0, -120, 2048, 463)], (2048, 463), (936, 936, 463, 0, 0, 0)),
        ("split dock", docked + "split = true\n", (-60, -120), [left, right], [(0, -120, 535, 463), (1513, -120, 535, 463)], (2048, 463), (936, 996, 463, 0, 0, 0)),
        ("floating split", halves + "split_inset = 70\n", (-60, -120), [(70, 0, 503, 343), (1475, 0, 503, 343)], [(70, -120, 535, 463), (1443, -120, 535, 463)], (2048, 463), (996, 936, 463, 0, 70, 0)),
    ]:
        behind = [(0, 343 - size[1], *size)] if docked in config else []
        for how in ("mouse", "touch", "pen"):
            with wide(config) as t:
                before = saved_size(t)
                drag, let_go = grab(t, how, "resize")
                drawn = t.board
                for i in range(1, 11):
                    drag(by[0] * i / 10, by[1] * i / 10)
                t.run(0.1)
                pieces = list(t.pieces.values())
                keys = pieces[len(behind) :]
                off = [max(abs(a - b * 1.25) for a, b in zip(p["source"], box)) for p, box in zip(keys, was)]
                check(
                    f"Resizing the {name} stretches the picture of its keys, {how}",
                    (t.boxes(), [p["buffer"] == drawn for p in pieces], max(off) < 1, all(p["region"] == [] for p in pieces)),
                    (behind + will, [False] * len(behind) + [True] * len(will), True, True),
                )
                # Nothing is drawn meanwhile: only the empty board, once.
                check(
                    f"Resizing the {name} leaves the keyboard as large, and empty, {how}",
                    (t.geometries, t.image[:2], set(t.image[3]), len(t.damage), t.steps <= 10, saved_size(t) == before),
                    ([(2048, 343)], (1, 1), {0}, 1, True, True),
                )
                t.order.clear()
                let_go()
                check(
                    f"The picture of the {name} goes with the first new frame, {how}",
                    t.order[: 1 + len(pieces)],
                    [("frame", size)] + ["piece gone"] * len(pieces),
                )
                check(
                    f"Resizing the {name} ends in one new size, {how}",
                    (t.covered(), t.geometries, t.image[:2], saved_size(t)),
                    (None, [(2048, 343), size], (2560, int(size[1] * 1.25 + 0.5)), saved),
                )

    # A key let go just before is still lit in the last frame, if the next is
    # late. The picture, which stays for the whole drag, is of a newer one.
    for grip, config in [("resize", docked), ("move", docked), ("resize", halves), ("move", halves)]:
        with wide(config) as t:
            t.run(0.6)  # Past the check that follows the start.
            x, y = (v * 5 // 1024 for v in t.pos("q"))

            def key(buffer):
                """A line of the picture through the key."""
                fd, off, _, _, stride = t.buffers[buffer]
                return os.pread(fd, 100, off + (y - 15) * stride + (x - 12) * 4)

            unlit = key(t.board)
            t.slow = True
            hold(t, "q", touch=True)
            lit = key(t.board) != unlit
            release(t, touch=True)
            late = key(t.board) != unlit
            drag, let_go = grab(t, "touch", grip)
            drag(0, -14)
            drag(-20, -60)
            t.slow = False
            t.end_frame()
            t.run(0.1)
            shown = [p["buffer"] for p in t.pieces.values() if p["source"]]
            check(f"No key stays lit in the picture, {grip}, {config.split()[2]}", (lit, late, {key(b) == unlit for b in shown}), (True, True, {True}))
            let_go()

    # The keys themselves move, all of them along.
    for name, config, by, at, saved in [
        ("dock's keys", docked, (-250, 40), [(306, 0)], (936, 936, 343, -250, 0, 0)),
        ("halves", halves, (-250, -200), [(250, -200), (1296, -200)], (936, 936, 343, 0, 250, 200)),
    ]:
        for how in ("touch", "pen"):
            with wide(config) as t:
                hits = dict(t.hits())
                drag, let_go = grab(t, how, "move")
                # The drag counts from where it leaves the deadzone.
                drag(0, -14)
                for i in range(1, 11):
                    drag(by[0] * i / 10, by[1] * i / 10 - 14)
                t.run(0.1)
                places = sorted(p["at"] for p in t.pieces.values())
                if name == "halves":
                    # The right one's edge is the screen's, less the inset.
                    right = next(p for p in t.pieces.values() if p["at"] == places[1])
                    places[1] = (places[1][0] + right["size"][0] - 502, places[1][1])
                check(
                    f"Moving the {name} slides a picture of them, {how}",
                    (places, t.geometries, len(t.damage), t.steps <= 11, t.margin in (None, (0, 0, 0, 0))),
                    (at, [(2048, 343)], 1, True, True),
                )
                t.order.clear()
                let_go()
                check(
                    f"The picture of the {name} goes with the first new frame, {how}",
                    t.order[: 1 + len(at)],
                    [("frame", (2048, 343))] + ["piece gone"] * len(at),
                )
                now = t.hits()
                check(
                    f"Moving the {name} ends with them there, {how}",
                    (t.covered(), t.geometries, now["esc"][0] - hits["esc"][0], saved_size(t)),
                    (None, [(2048, 343)], by[0] if config == docked else -by[0], saved),
                )

    # A password field takes the focus during a drag: the words from before
    # leave the strip at once. It is one new picture, in the same places.
    for grip, config in [("resize", docked), ("move", docked), ("resize", halves), ("move", halves)]:
        with wide(config) as t:
            t.focus()
            t.type("he")
            t.run(0.6)
            drag, let_go = grab(t, "touch", grip)
            drag(0, -14)
            drag(-20, -60)
            t.run(0.1)
            before, places = {p["buffer"] for p in t.pieces.values() if p["source"]}, t.boxes()
            x, y = (v * 5 // 1024 for v in t.pos(0))

            def word(buffers):
                """Whether the pictures have a word in the first suggestion's place."""
                pixels = set()
                for fd, off, _, _, stride in (t.buffers[b] for b in buffers):
                    for row in range(y - 6, y + 6):
                        pixels |= set(struct.unpack("=40I", os.pread(fd, 160, off + row * stride + (x - 20) * 4)))
                return len(pixels) > 1

            had_word = word(before)
            t.order.clear()
            t.focus(purpose=8)
            t.run(0.2)
            after = {p["buffer"] for p in t.pieces.values() if p["source"]}
            gone = t.order[:1] == ["piece gone"]  # Before the new ones showed.
            check(
                f"A new field during a drag, {grip}, {config.split()[2]}",
                (had_word, word(after), len(after), before & after, t.boxes() == places, gone, len(t.geometries)),
                (True, False, 1, set(), True, False, 1),
            )
            drag(-30, -70)
            t.run(0.1)
            check(f"... and the drag goes on, {grip}, {config.split()[2]}", (t.boxes() != places, {p["buffer"] for p in t.pieces.values() if p["source"]} == after), (True, True))
            let_go()
            check(f"... to its end, {grip}, {config.split()[2]}", (t.covered(), t.exited()), (None, None))

    # Several at once: none is drawn over a picture that still shows, which the
    # display here would stop at.
    for grip, config in [("resize", docked), ("move", halves)]:
        with wide(config) as t:
            t.focus()
            t.type("he")
            t.run(0.4)
            drag, let_go = grab(t, "touch", grip)
            drag(-20, -40)
            for purpose in [8, 0] * 4:
                t.focus(purpose=purpose)
                t.run(0.05)
            let_go()
            check(f"Fields that change quickly during a drag, {grip}, {config.split()[2]}", (t.covered(), t.exited()), (None, None))

    # So does another scale: the picture is sharp again, and as large.
    for grip, config in [("resize", docked), ("move", halves)]:
        with wide(config) as t:
            t.run(0.6)
            drag, let_go = grab(t, "touch", grip)
            drag(0, -14)
            drag(-20, -60)
            t.run(0.1)
            places = t.boxes()
            t.send("fractional_scale", 0, 240)
            t.until(lambda: any(t.buffers[p["buffer"]][2] == 4096 for p in t.pieces.values()))
            sizes = {t.buffers[p["buffer"]][2:4] for p in t.pieces.values() if p["source"]}
            check(f"Another scale during a drag, {grip}", (sizes, t.boxes() == places, t.image[:2], len(t.geometries)), ({(4096, 686)}, True, (1, 1), 1))
            let_go()

    # The picture shows the halves as they will be: up to the keys next to the
    # gap, whose edge is what the input region of the floating split has.
    for by in [(0, -50), (-100, -50), (200, 60)]:
        with wide(halves + "split_inset = 70\n") as t:
            drag, let_go = grab(t, "touch", "resize")
            drag(*by)
            coming = t.boxes()
            let_go()
            close = [max(abs(a - b) for a, b in zip((x, w), (rx, rw))) <= 2 for (x, _, w, _), (rx, _, rw, _) in zip(coming, t.region)]
            check(f"The picture fits the new halves, {by}", (len(coming), close), (2, [True, True]))

    # KWin sends no motion as the keyboard's top edge moves under a resting
    # mouse: the next press is where that is now, not where it was.
    for name, config in [("dock", docked), ("split dock", docked + "split = true\n"), ("floating split", halves)]:
        for down in (90, 60, -120):
            with wide(config) as t:
                t.focus()
                drag, let_go = grab(t, "mouse", "resize")
                x, y = resize_grip(t)
                drag(0, down)
                let_go()
                t.events.clear()
                t.press_again()
                pressed = t.events[:]
                t.events.clear()
                # On the screen it is `down` lower, and so is the top edge.
                t.point(x * 256, y * 256)
                t.press_again()
                check(f"Resting mouse after resizing the {name} by {down}", pressed, t.events)

    # A second move begins while the frame that ends the first is late.
    for how in ("touch", "pen"):
        for steps in (1, 3):
            with wide(halves) as t:
                touch = {"touch": True, "pen": "pen"}[how]
                x, y = t.hits()["move"]

                def at(right, down):
                    """A place on the screen, from the surface as it is now."""
                    return (x + right) * 256, (y + down + t.margin[2]) * 256

                def go(right, down):
                    move_to(t, touch, *at(right, down))
                    t.run(0.03)

                hold(t, at(0, 0), touch)
                go(0, -14)
                t.slow = True
                go(-50, -114)
                release(t, touch)
                hold(t, at(-50, -100), touch)
                go(-50, -114)
                for i in range(1, steps + 1):
                    go(-50, -114 - 10 * i)
                t.slow = False
                t.end_frame()

                def reached():
                    """How far down the halves are from where they began."""
                    return {p["at"][1] - t.margin[2] for p in t.pieces.values() if "at" in p}

                t.until(lambda: t.margin[2] and reached() == {-100 - 10 * steps})
                caught_up = reached()
                go(-50, -164)
                release(t, touch)
                t.run(0.2)
                check(
                    f"A second move before the first one's last frame, {how}, {steps}",
                    (caught_up, t.margin[2], saved_size(t)[4:]),
                    ({-100 - 10 * steps}, 150, (50, 150)),
                )

    # Something else that places the keyboard, like news of the screen, doesn't
    # bring the new size and place without the keys.
    for grip, by in [("move", (-50, -100)), ("resize", (-60, -60))]:
        with wide(halves) as t:
            t.run(0.6)  # Past the check that follows the start.
            drag, let_go = grab(t, "touch", grip)
            drag(-20, -20)  # Out of the deadzone.
            t.slow = True
            drag(*by)
            t.order.clear()
            before, layer = t.steps, (t.size, t.margin)
            let_go()
            t.resize_screen(2048, 1280)
            t.run(0.1)
            early = (t.steps - before, (t.size, t.margin) == layer, t.order[:])
            t.slow = False
            t.end_frame()
            t.until(lambda: t.order and (t.size, t.margin) != layer)
            check(f"Size, place and keys change together, {grip}", (early, (t.size, t.margin) != layer, t.order[0][0]), ((0, True, []), True, "frame"))

    # However many steps come while a frame is on its way, the next one shows
    # the last of them.
    for grip, config in [("resize", docked), ("move", docked), ("resize", halves), ("move", halves)]:
        with wide(config, scale=None) as t:
            drag, let_go = grab(t, "touch", grip)
            drag(-20, -20)  # Out of the deadzone.
            t.slow = True
            drag(-25, -25)
            first, t.steps = t.covered(), 0
            for i in range(30):
                drag(-30 - i, -30 - i, wait=0.002)
            t.run(0.1)
            waited, same = t.steps, t.covered() == first
            t.end_frame()
            t.run(0.1)
            check(
                f"One frame for many steps, {grip}, {config.split()[2]}",
                (waited, same, t.steps, t.covered() != first),
                (0, True, 1, True),
            )
            t.slow = False
            t.end_frame()
            let_go()
            check(f"... and the drag ends as usual, {grip}, {config.split()[2]}", (t.covered(), len(t.waiting)), (None, 0))

    # Whatever cuts a resize short: the picture goes, and the size stays.
    def screen_gone(t):
        t.send("wl_registry", 1, list(t.globals).index("wl_output") + 1)

    cuts = [
        ("a cancelled touch", "touch", lambda t: t.send("wl_touch", 4)),
        ("a pen that is gone", "pen", lambda t: t.pen_event(5)),
        ("the screen locking", "touch", lambda t: t.lock()),
        ("the screen locking", "mouse", lambda t: t.lock()),
        ("the screen going", "mouse", screen_gone),
        ("hiding it", "mouse", lambda t: t.command("--hide")),
        ("another field", "touch", lambda t: t.focus(purpose=3)),
    ]
    for config in (docked, halves):
        for what, how, cut in cuts:
            if what == "the screen going" and config == halves:
                continue  # KWin closes that surface itself.
            with wide(config) as t:
                before = saved_size(t)
                drag, let_go = grab(t, how, "resize")
                drag(-40, -80)
                shown = len(t.pieces) > 0
                cut(t)
                t.run(0.3)
                check(
                    f"Resizing cut short by {what}, {how}, {config.split()[2]}",
                    (shown, t.pieces, saved_size(t), t.exited()),
                    (True, {}, before, None),
                )

    # And a move: the keys are back on the keyboard, where they got to.
    for config, saved in [(docked, (936, 936, 343, -80, 0, 0)), (halves, (936, 936, 343, 0, 80, 46))]:
        with wide(config) as t:
            drag, let_go = grab(t, "touch", "move")
            drag(0, -14)
            drag(-80, -60)
            shown, empty = len(t.pieces), t.image[3]
            t.send("wl_touch", 4)
            t.run(0.3)
            check(
                f"Moving cut short, {config.split()[2]}",
                (shown, t.pieces, saved_size(t), len(set(empty)) <= 4 < len(set(t.image[3]))),
                (1 if config == docked else 2, {}, saved, True),
            )

    with app() as t:
        t.click("gear")
        t.run(0.5)
        check("The gear opens the settings", len(t.ran()), 1)
    with app(env={"PKBOARD_GREETER": "1"}) as t:
        shown = "gear" in t.hits()
        t.focus()
        t.click("a")
        t.run(0.3)
        check("The login screen has no gear", (shown, t.ran(), t.events), (False, [], [("text", "a")]))

    for wide in [False, True]:
        with app(config="width = 1600\n" if wide else "") as t:
            t.focus()
            t.click("numpad")
            t.run(0.1)
            try:
                hold(t, ".")
                t.run(0.7)
                release(t)
            except (OSError, RuntimeError):
                pass  # It crashed: `exited` says so.
            check(f"Holding . on the number pad, wide {wide}", t.exited(), None)

    with app(config="key_sound = true\n") as t:
        t.focus()
        for _ in range(4):
            t.click("a")
            t.run(0.1)
        t.run(0.3)
        check("Click sounds leave no zombies", (len(t.ran()) > 1, t.zombies()), (True, 0))

    with app(config="function_row = true\nfunction_row_keys = cmd:notify-send one\\,two three\n") as t:
        t.click("key")
        t.run(0.3)
        check("A comma in a command", t.ran(), ["notify-send one,two three"])

    with app(config="backspace_swipe_distance = 0\n") as t:
        t.focus("hello")
        x, y = t.pos("bk")
        hold(t, "bk")
        t.point(x - 60 * 256, y)
        time.sleep(0.2)
        pages = int(Path(f"/proc/{t.process.pid}/statm").read_text().split()[1])
        if pages > 100_000:
            t.process.kill()  # Before it eats all the memory.
        check("A swipe distance of 0", pages < 100_000, True)

    # Settings that change while a pane is open reach that pane too, and
    # leave it open.
    for pane in ["emoji", "?123"]:
        with app(config="function_row = true\n") as t:
            t.click(pane)
            t.run(0.2)
            want = t.hits_file.read_text()
        with app() as t:
            t.click(pane)
            t.run(0.2)
            before = t.hits_file.read_text()
            config = t.home / ".config/pkboard/config"
            config.write_text(config.read_text().replace("function_row = false", "") + "\nfunction_row = true\n")
            t.command("--reload")
            t.run(0.4)
            check(
                f"The function row reaches an open {pane} pane",
                (before != want, t.hits_file.read_text() == want),
                (True, True),
            )

    # Themes and the accent colour.
    def pixel(t, x, y):
        _, _, stride, pixels = t.image
        at = y * stride + x * 4
        return "#" + pixels[at : at + 3][::-1].hex()

    def colour(t, key):
        """The key's fill, above its label."""
        x, y = (v // 256 for v in t.pos(key))
        return pixel(t, x, y - 14)

    def ink(t, key):
        """The key's label colour: the pixel around its middle least like the fill."""
        x, y = (v // 256 for v in t.pos(key))
        fill = bytes.fromhex(colour(t, key)[1:])
        around = {pixel(t, x + dx, y + dy) for dx in range(-14, 15) for dy in range(-6, 7)}
        return max(around, key=lambda c: sum(abs(a - b) for a, b in zip(bytes.fromhex(c[1:]), fill)))

    def set_config(t, **values):
        config = t.home / ".config/pkboard/config"
        kept = [l for l in config.read_text().splitlines() if l.split(" = ")[0] not in values]
        config.write_text("\n".join(kept + [f"{k} = {v}" for k, v in values.items()]) + "\n")
        t.command("--reload")
        t.run(0.4)

    with app() as t:
        t.focus()
        t.click("shift")
        t.point(*t.pos("space"))
        t.run(0.2)
        check("The default theme's colours", (colour(t, "shift"), colour(t, "a")), ("#3d7bd9", "#2e3644"))
        set_config(t, accent="#008855")
        check("An accent applies on reload", (colour(t, "shift"), colour(t, "a")), ("#008855", "#2e3644"))
        set_config(t, theme="sand")
        check("It stays on another theme", (colour(t, "shift"), colour(t, "a")), ("#008855", "#fdf7eb"))
        set_config(t, accent="theme")
        check("The theme's own accent comes back", colour(t, "shift"), "#a8481e")
        set_config(t, theme="no-such-theme", accent="#12")
        check("Bad values mean the defaults", (colour(t, "shift"), colour(t, "a")), ("#3d7bd9", "#2e3644"))
        set_config(t, theme="dusk", accent="#00FF88")
        t.save()
        saved = (t.home / ".config/pkboard/config").read_text().splitlines()
        check("Theme and accent are saved", [l for l in saved if l.startswith(("theme", "accent"))], ["theme = dusk", "accent = #00ff88"])

    # Themes of the user's own, in files.
    def theme_file(t, name, text):
        folder = t.home / ".config/pkboard/themes"
        folder.mkdir(exist_ok=True)
        (folder / f"{name}.theme").write_text(text)

    def until(t, key, want):
        """The key's colour once it is `want`, or after five seconds."""
        end = time.monotonic() + 5
        while colour(t, key) != want and time.monotonic() < end:
            t.run(0.1)
            time.sleep(0.05)
        return colour(t, key)

    def saved_theme(t):
        t.save()
        lines = (t.home / ".config/pkboard/config").read_text().splitlines()
        return [l for l in lines if l.startswith("theme")]

    with app(config="theme = my ocean\n") as t:
        t.focus()
        t.click("shift")
        t.point(*t.pos("space"))
        t.run(0.2)
        check("A theme without its file looks like dark", colour(t, "a"), "#2e3644")
        theme_file(t, "my ocean", "name = Ocean\nbase = light\nkey = #99ccff\naccent = #ffff00\n")
        check("Its file is noticed", until(t, "a", "#99ccff"), "#99ccff")
        check("... with the base's colours for the rest, and readable text", (colour(t, "ctrl"), colour(t, "shift"), ink(t, "shift")), ("#ecf0f5", "#ffff00", "#000000"))
        theme_file(t, "my ocean", "base = nonsense\nkey = blue\n\x01\nkey = #336699\n= =\n")
        check("A broken file: the good lines count", until(t, "a", "#336699"), "#336699")
        log = (t.home / "status").read_text()
        check("... and the log names the bad ones", [f"my ocean.theme:{n}:" in log for n in range(1, 6)], [True, True, True, False, True])
        theme_file(t, "my ocean", "key = #ff0000\n" + "# too long\n" * 10000)
        check("A huge file is no theme", until(t, "a", "#2e3644"), "#2e3644")
        theme_file(t, "my ocean", "key = #112233\n")
        check("A good one works again", until(t, "a", "#112233"), "#112233")
        (t.home / ".config/pkboard/themes/my ocean.theme").unlink()
        check("A removed file means dark", until(t, "a", "#2e3644"), "#2e3644")
        check("... but the config keeps the name", saved_theme(t), ["theme = my ocean"])
    with app() as t:
        t.focus()
        t.point(*t.pos("space"))
        theme_file(t, "mine", "key = #445566\n")
        theme_file(t, "light", "key = #ddeeff\n")
        (t.home / "config.theme").write_text("key = #ff0000\n")
        set_config(t, theme="mine")
        check("A theme file can be chosen", colour(t, "a"), "#445566")
        set_config(t, theme="light")
        check("A file named as a built-in theme adjusts it", (colour(t, "a"), colour(t, "ctrl")), ("#ddeeff", "#ecf0f5"))
        set_config(t, theme="../../../config")
        check("A path is no theme", colour(t, "a"), "#2e3644")
        env = {k: v for k, v in t.env.items() if k != "WAYLAND_SOCKET"}

        def output(option):
            done = subprocess.run([t.process.args[0], option], env=env, capture_output=True, text=True, timeout=5, check=False)
            return done.stdout.splitlines()

        check("--themes lists the files last", (output("--themes")[0], output("--themes")[-2:]), ("dark\tDark", ["system-colors\tMatch system theme", "mine\tmine"]))
        folder = t.home / ".config/pkboard/themes"
        check("--themes-folder leaves a folder in use alone", (output("--themes-folder"), len(list(folder.iterdir()))), ([str(folder)], 2))
        shutil.rmtree(folder)
        output("--themes-folder")
        check("... and starts a new one with an example", [p.name for p in folder.iterdir()], ["example.theme"])
        check("... which is listed", output("--themes")[-1], "example\tExample")

    with app(config="theme = mine\n") as t:
        file = t.home / ".config/pkboard/themes/mine.theme"
        theme_file(t, "mine", "key = #112233\n")
        t.focus()
        t.point(*t.pos("space"))
        until(t, "a", "#112233")
        theme_file(t, "mine", "key = #332211\n")
        check("An edit of the same length is noticed", until(t, "a", "#332211"), "#332211")
        # As an editor does it: emptied, then written. The last check was just
        # now, so the next one, two seconds later, finds it empty.
        t.run(1.4)
        theme_file(t, "mine", "")
        seen = set()
        for _ in range(12):
            t.run(0.1)
            seen.add(colour(t, "a"))
        theme_file(t, "mine", "key = #112233\n")
        check("A file emptied for a moment doesn't flash dark", (seen, until(t, "a", "#112233")), ({"#332211"}, "#112233"))
        file.unlink()
        os.mkfifo(file)
        check("A pipe is no theme", until(t, "a", "#2e3644"), "#2e3644")
        t.events.clear()
        t.click("a")
        t.run(0.2)
        check("... and the keyboard doesn't wait for it", t.events, [("text", "a")])
        t.point(*t.pos("space"))
        file.unlink()
        theme_file(t, "mine", "key = #112233\n")
        until(t, "a", "#112233")

        # Hidden, the keyboard doesn't look at the file, and showing it does.
        def loads():
            return (t.home / "status").read_text().count("mine.theme:1:")

        t.command("--hide")
        t.run(2.5)
        theme_file(t, "mine", "?\nkey = #445566\n")
        t.run(4.5)
        check("The file isn't watched while hidden", loads(), 0)
        t.command("--show")
        t.run(0.8)
        t.point(*t.pos("space"))
        t.run(0.2)
        check("Showing the keyboard reads it at once", (loads(), colour(t, "a")), (1, "#445566"))

    with app(config="theme = mine\n", panel=True, screen=(1280, 800)) as t:
        theme_file(t, "mine", "key = #112233\n")
        t.focus()
        until(t, "a", "#112233")
        t.command("--hide")
        t.run(2.5)
        theme_file(t, "mine", "key = #445566\n")
        # Not t.lock(), which needs a keyboard that is showing.
        commits = t.commits
        t.bus.lock(True)
        end = time.monotonic() + 5
        while t.commits == commits and time.monotonic() < end:
            t.run(0.1)
        t.run(0.2)
        check("The lock screen's keyboard has the theme as it is now", (t.commits > commits, colour(t, "a")), (True, "#445566"))

    with tempfile.NamedTemporaryFile("w", encoding="utf-8") as file:
        file.write("theme = mine\n")
        file.flush()
        with app(config="theme = mine\n", env={"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": file.name}) as t:
            theme_file(t, "mine", "key = #ff0000\n")
            t.focus()
            t.point(*t.pos("space"))
            t.run(2.6)
            named = 'no usable theme called "mine"' in (t.home / "status").read_text()
            check("The login screen has no user's themes", (named, colour(t, "a")), (True, "#2e3644"))

    with app(config="theme =\n") as t:
        t.focus()
        t.run(0.2)
        quiet = "no usable theme" not in (t.home / "status").read_text()
        check("No theme name means dark, and is saved as that", (quiet, colour(t, "a"), saved_theme(t)), (True, "#2e3644", ["theme = dark"]))

    # A theme that changes one modifier keeps the white text it reads well with.
    with app(config="theme = blue\n") as t:
        theme_file(t, "blue", "ctrl = #1040c0\n")
        t.focus()
        t.click("ctrl")
        t.point(*t.pos("space"))
        check("A dark Ctrl keeps its white label", (until(t, "ctrl", "#1040c0"), ink(t, "ctrl")), ("#1040c0", "#ffffff"))

    # Handwriting takes its colours from the theme too: the ink is its text,
    # and the pen is drawn like the other buttons of the strip.
    def ink_drawn(t):
        """What the middle of the writing area looks like while a word is written."""
        found = set()
        x, y = (v // 256 for v in t.pos("write"))

        def look():
            t.run(0.1)
            found.update(pixel(t, x + dx, y + dy) for dx in range(-60, 61) for dy in range(-40, 41))

        write(t, "hello", during=look)
        return found

    paper = "name = Paper\nkey = #fff8e0\nspecial_key = #ffe0c0\nstrip = #ffe8d0\naccent = #ffee00\n"
    for title, more, text, pen in [
        ("set", "text = #7a1fa2\ndim_text = #0b6e4f\n", "#7a1fa2", "#0b6e4f"),
        ("left out", "", "#000000", "#000000"),
    ]:
        with app(config="handwriting = true\ntheme = paper\n") as t:
            theme_file(t, "paper", paper + more)
            t.focus()
            t.point(*t.pos("space"))
            until(t, "a", "#fff8e0")
            resting = ink(t, "handwriting")
            t.click("handwriting")
            t.run(0.2)
            t.point(*t.pos("space"))
            t.run(0.2)
            check(f"The pen follows a user's theme, its text {title}", (resting, colour(t, "handwriting"), ink(t, "handwriting")), (pen, "#ffee00", "#000000"))
            drawn = ink_drawn(t)
            check(f"The ink follows it, its text {title}", (text in drawn, "#fff8e0" in drawn, "#ecf0f6" in drawn), (True, True, False))

    # So does the line to write on, which every theme must show.
    def brightness(color):
        parts = [int(color[i : i + 2], 16) / 255 for i in (1, 3, 5)]
        parts = [part / 12.92 if part <= 0.04045 else ((part + 0.055) / 1.055) ** 2.4 for part in parts]
        return sum(part * weight for part, weight in zip(parts, (0.2126, 0.7152, 0.0722)))

    faint = []
    for theme in ["dark", "light", "black", "high-contrast", "sand", "rose", "forest", "dusk"]:
        with app(config=f"handwriting = true\ntheme = {theme}\n") as t:
            t.focus()
            t.click("handwriting")
            t.point(*t.pos("space"))
            t.run(0.1)
            x, y = (v // 256 for v in t.pos("write"))
            area, *shades = [brightness(pixel(t, x - 300, y + down)) for down in range(60)]
            if max((max(shade, area) + 0.05) / (min(shade, area) + 0.05) for shade in shades) < 3:
                faint.append(theme)
    check("The line to write on shows in every theme", faint, [])

    # A lit key keeps its colour under the pointer and the finger: its label
    # is only readable on that. A number field lights 123 by itself, and the
    # press that pins the pad there leaves it lit.
    lit = ("#ffff00", "#000000")
    with app(config="accent = #ffff00\n") as t:
        t.focus(purpose=3)
        t.run(0.2)
        t.point(*t.pos("numpad"))
        t.run(0.2)
        check("A lit 123 key keeps the accent under the pointer", (colour(t, "numpad"), ink(t, "numpad")), lit)
        hold(t, "numpad")
        check("... and while pressed", (colour(t, "numpad"), ink(t, "numpad")), lit)
        release(t)
        # The pad's symbols page has a lit key back to the pad. It shares the
        # strip key's name, and comes last. A right press doesn't leave the page.
        t.click("numpad-symbols")
        t.point(*t.pos("numpad"))
        t.run(0.2)
        check("The open pane's key keeps the accent under the pointer", (colour(t, "numpad"), ink(t, "numpad")), lit)
        t.send("wl_pointer", 3, 30, 30, 273, 1)
        t.send("wl_pointer", 5)
        t.run(0.2)
        check("... and while pressed too", (colour(t, "numpad"), ink(t, "numpad")), lit)
    with app(config="accent = #ffff00\n") as t:
        t.focus()
        t.click("shift")
        t.click("ctrl")
        t.point(*t.pos("space"))
        t.run(0.2)
        check("A bright accent changes Shift's label, not Ctrl's", (ink(t, "shift"), colour(t, "ctrl"), ink(t, "ctrl")), ("#000000", "#c22828", "#ffffff"))

    # Swipe typing: off unless asked for.
    with app() as t:
        t.focus()
        swipe(t, "hello")
        check("No swipe typing by default", t.events, [])
    for touch in SOURCES:
        source = source_of(touch)
        with app(config="swipe_typing = true\n") as t:
            t.focus()
            swipe(t, "hello", touch)
            t.report("hello ")
            swipe(t, "world", touch)
            t.report("hello world ")
            check(f"Swiping two words, {source}", t.events, [("text", "hello "), ("text", "world ")])
            t.events.clear()
            t.click("bk", touch=touch)
            check(f"Backspace deletes a swiped word, {source}", t.events, [("key", 14, 1), ("key", 14, 0)] * 6)
            t.report("hello ")
            t.events.clear()
            t.click("a", touch=touch)
            check(f"Tapping still types letters, {source}", t.events, [("text", "a")])
            t.report("hello a")
            t.events.clear()
            swipe(t, "world", touch)
            t.until(lambda: t.events)
            check(f"A swipe after a tapped word, {source}", t.events, [("text", " world ")])

    # The desktop's icons on the media row: one of a single colour gets the
    # theme's text colour, one with colours of its own keeps them.
    with tempfile.TemporaryDirectory(prefix="pk-test-") as share:
        icons = Path(share) / "icons/breeze"
        (icons / "actions/22").mkdir(parents=True)
        (icons / "index.theme").write_text("[Icon Theme]\nName=Breeze\nDirectories=actions/22\n\n[actions/22]\nSize=22\nType=Scalable\nMinSize=8\nMaxSize=256\n")
        for name, left, right in [
            ("audio-volume-muted-symbolic", "#232629", "#232629"),
            ("media-playback-start", "#232629", "#232629"),
            ("media-skip-forward", "#da4453", "#27ae60"),
        ]:
            halves = f'<rect width="11" height="22" fill="{left}"/><rect x="11" width="11" height="22" fill="{right}"/>'
            (icons / f"actions/22/{name}.svg").write_text(f'<svg xmlns="http://www.w3.org/2000/svg" width="22" height="22">{halves}</svg>')
        row = "function_row = true\nfunction_row_keys = mute playpause nextsong\n"
        for theme, text in [("high-contrast", "#ffffff"), ("light", "#1c2129")]:
            with app(config=f"theme = {theme}\n" + row, env={"XDG_DATA_DIRS": share}) as t:
                t.pos("a")
                # The row's keys have no names of their own.
                keys = [line.split()[1:] for line in t.hits_file.read_text().splitlines() if line.startswith("key ")]
                got = [pixel(t, int(x) - 5, int(y)) for x, y in keys]
                check(f"Media icons fit the {theme} theme", got, [text, text, "#da4453"])

    swiping = "swipe_typing = true\n"

    def texts(t):
        return [e[1] for e in t.events if e[0] == "text"]

    with app(config=swiping) as t:
        t.focus()
        swipe(t, "hello")
        t.report("hello ")
        t.click(".")
        t.report("hello.")
        check("Punctuation after a swipe", t.events[-1], ("text", "."))
        learned = history(t)
        check("A kept swipe is learned", learned, ["hello 1"])
    with app(config=swiping) as t:
        t.focus()
        swipe(t, "hello")
        t.report("hello ")
        t.events.clear()
        t.click(0)
        replaced = [e for e in t.events if e[0] == "text"]
        check("A pick replaces the swiped word", (len(replaced), replaced != [("text", "hello ")], len(t.events) > 1), (1, True, True))
    with app(config=swiping) as t:
        t.focus(purpose=8)
        swipe(t, "hello")
        check("No swiping in a password field", t.events, [])

    # Wrong swipes. "third" is what the strip offers first instead.
    for touch in [False, True]:
        by = "touch" if touch else "mouse"
        with app(config=swiping) as t:
            t.focus("so ")
            swipe(t, "hello", touch)
            t.report("so hello ")
            t.click("bk", touch=touch)
            t.report("so ")
            t.events.clear()
            swipe(t, "hello", touch)
            second = texts(t)[-1]
            check(f"Another try gives another word, {by}", second != "hello ", True)
            t.report("so " + second)
            t.click("bk", touch=touch)
            t.report("so ")
            swipe(t, "hello", touch)
            third = texts(t)[-1]
            check(f"A third one neither, {by}", third not in ("hello ", second), True)
            t.report("so " + third)
            swipe(t, "hello", touch)
            check(f"Elsewhere it is the word it was, {by}", texts(t)[-1], "hello ")
            t.report("so " + third + "hello ")
            t.click(".", touch=touch)
            t.report("so " + third + "hello.")
            learned = t.save()
            check(f"One deletion is noted, and taken back by keeping the word, {by}", learned["learned_swipes.txt"], [f"{second.strip().lower()} 1"])
            check(f"A deleted swipe isn't learned, {by}", any(second.strip() in line.split() for line in learned["learned.txt"] + learned["learned_next.txt"]), False)
        with app(config=swiping) as t:
            t.focus("so ")
            picked = None
            text = "so "
            for go in range(5):
                t.events.clear()
                swipe(t, "hello", touch)
                word = texts(t)[-1]
                if word != "hello ":
                    break
                t.report(text + word)
                t.events.clear()
                t.click(0, touch=touch)
                picked = texts(t)[-1]
                text += picked
                t.report(text)
            check(f"The word picked instead comes first after some picks, {by}", (go in (2, 3, 4), word), (True, picked))
            t.report(text + word)
            t.click(".", touch=touch)
            t.report(text + word.strip() + ".")
            saved = t.save()
            check(f"Remembered as one over the other, {by}", saved["learned_swipes.txt"][0].split()[:2], ["hello", picked.strip().lower()])
            check(f"Only the picked word is learned, {by}", [l.split()[0] for l in saved["learned.txt"]], [picked.strip()])
            mode = (t.out / "learned_swipes.txt").stat().st_mode & 0o777
            t.command("--forget")
            t.run(0.2)
            check(f"Private, and forgotten with the rest, {by}", (mode, (t.out / "learned_swipes.txt").exists()), (0o600, False))
    with app(config=swiping + "learning = false\n") as t:
        t.focus("so ")
        swipe(t, "hello")
        t.report("so hello ")
        t.click(2)
        t.report("so " + texts(t)[-1])
        t.click("bk")
        t.report("so ")
        check("With learning off, wrong swipes aren't kept", t.save(), {})
    # What a swipe gives where "to" was often wrong.
    firsts = []
    for learning in ["true", "false"]:
        with app(config=swiping + f"learning = {learning}\n", files={"learned_swipes.txt": "to 4\nto too 2\n"}) as t:
            t.focus("so ")
            swipe(t, "to")
            firsts.append(texts(t)[-1])
    check("With learning off, earlier ones don't count", firsts, ["too ", "to "])
    with app(config=swiping) as t:
        t.focus("so ")
        swipe(t, "hello")
        t.report("so hello ")
        t.click(1)
        # The field never shows the picked word.
        t.click(".")
        check("A pick the field doesn't show isn't kept", (len(texts(t)), t.save().get("learned_swipes.txt")), (3, None))
    for touch in [False, True]:
        by = "touch" if touch else "mouse"
        with app(config=swiping) as t:
            t.focus("so ")
            swipe(t, "hello", touch)
            t.report("so hello ")
            x, y = t.pos("bk")
            hold(t, "bk", touch)
            move_to(t, touch, x - 90 * 256, y)
            t.run(0.1)
            release(t, touch)
            t.report("")
            t.click("shift", touch=touch)
            t.events.clear()
            swipe(t, "hello", touch)
            check(f"Sliding on Backspace, then Shift, still means another word, {by}", texts(t)[-1].lower() != "hello ", True)
            check(f"... and the wrong one is noted, {by}", t.save()["learned_swipes.txt"], ["hello 1"])

    # What follows two words, once a field has shown them.
    def phrases(t):
        return t.save().get("learned_phrases.txt", [])

    def say(t, *lines):
        for line in lines:
            t.focus()
            t.type(line)

    for config, best in [("", "things "), ("learning = false\n", None)]:
        with app(config=config) as t:
            say(t, *["how are things "] * 4, *["who are they "] * 5, "how are ")
            t.events.clear()
            t.click(0)
            first = t.events[-1][1]
            check(f"Two words tell what comes next, {config or 'learning on'}", first == "things ", bool(best))
            if best:
                t.report("how are things ")
                say(t, "who are t")
                t.events.clear()
                t.click(0)
                check("... and which completion is meant", t.events, [("text", "hey ")])
                t.report("who are they ")
            learned = phrases(t)
            check("Phrases are saved, the latest last", learned, ["how are things 5", "who are they 6"] if best else [])
            if best:
                mode = (t.out / "learned_phrases.txt").stat().st_mode & 0o777
                t.command("--forget")
                t.run(0.2)
                check("Phrases are private, and forgotten with the rest", (mode, (t.out / "learned_phrases.txt").exists()), (0o600, False))
    kept = {"learned_phrases.txt": "how are things 9\n", "learned_next.txt": "are things 9\n"}
    with app(files=kept) as t:
        say(t, "how are ")
        t.events.clear()
        t.click(0)
        t.report("how are things ")
        check("Phrases of last time count", (t.events, phrases(t)), ([("text", "things ")], ["how are things 10"]))
    with app() as t:
        # A new line, a full stop, another field and a moved cursor.
        say(t, "how are. things ", "how are ")
        t.focus()
        t.type("things ")
        t.focus("how are")
        t.report("how are", pos=0)
        t.type("so ", "")
        t.focus(purpose=8)
        t.type("how are things ")
        t.focus()
        for letter in "how are things ":
            t.click(letter)  # The field never shows it.
        check("No phrase across these, nor of a password", phrases(t), [])
    with app(files={"personal.txt": "zorpone\n", "learned_phrases.txt": "how is zorpone 2\nhow are things 1\n"}) as t:
        t.focus("ask ")
        t.type("zorp", "ask ")
        t.click(0, right=True)
        t.click("word:1")
        t.run(0.1)
        check("Removing a word takes its phrases", (t.out / "learned_phrases.txt").read_text(), "how are things 1\n")
    with app(config="languages = en it\n") as t:
        t.run(0.5)
        say(t, "ho un meeting domani ")
        check("A phrase can mix two languages", phrases(t), ["ho un meeting 1", "un meeting domani 1"])
    # "chose" and "choose" are the same swipe. "chose" was typed after these two.
    learned = {"learned_phrases.txt": "say me chose 200\n"}
    swiped = []
    for text in ["say me ", "ask me "]:
        with app(config=swiping, files=learned) as t:
            t.focus()
            t.type(text)
            t.events.clear()
            swipe(t, "chose")
            swiped += texts(t)
    check("A swipe looks at both words before it", swiped, ["chose ", "choose "])
    # The login screen neither reads nor writes them.
    with tempfile.NamedTemporaryFile("w", suffix=".conf") as file:
        file.write("suggestions = true\nlearning = true\n")
        file.flush()
        with app(files=kept, env={"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": file.name}) as t:
            say(t, *["who are they "] * 5, "how are ")
            t.events.clear()
            t.click(0)
            t.command("--quit")
            t.exited()
            check(
                "The login screen has nothing to do with phrases",
                (("text", "things ") in t.events, (t.out / "learned_phrases.txt").read_text()),
                (False, kept["learned_phrases.txt"]),
            )

    # The built-in lists: two words say more than one, and a sentence's start
    # has its own.
    with app() as t:
        t.focus()
        t.type("thank you ")
        t.events.clear()
        t.click(0)
        check("The lists know what follows two words", t.events, [("text", "for ")])
        t.focus()
        t.type("so you ")
        t.events.clear()
        t.click(0)
        check("... and something else after others", len(t.events) == 1 and t.events != [("text", "for ")], True)
        firsts = []
        for text in ["", "zzz "]:
            t.focus(text)
            t.click("m")
            t.events.clear()
            t.click(0)
            firsts += t.events
        check("A sentence starts with other words", firsts, [("text", "y "), ("text", "e ")])
        t.focus()
        t.type("so it is. ")
        t.events.clear()
        t.click(0)
        check("After a full stop the strip has words to start with", t.events, [("text", "I ")])
        t.focus()
        t.events.clear()
        t.click(0)
        check("An empty field that showed no text has none", t.events, [])
    with app(config="auto_caps = true\n") as t:
        t.focus()
        t.type("so it is. ")
        t.events.clear()
        t.click(1)
        check("They get a capital where Shift is set for one", [text[:1].isupper() for _, text in t.events], [True])
        capitals = []
        for text in ["ask dr.", "ask her."]:
            t.focus(text)
            t.type(" ", text)
            t.events.clear()
            t.click("h")
            capitals += texts(t)
        check("But not after an abbreviation", capitals, ["h", "H"])
    with app(copied="something") as t:
        t.focus()
        t.run(0.3)
        t.type("so it is. ")
        t.events.clear()
        t.click(0)
        check("What was just copied stays in the strip instead", ("text", "I ") in t.events, False)
    with app(files={"next.bin": "damaged", "next.txt": "how zebra:9\n"}) as t:
        t.focus()
        t.type("how ")
        t.events.clear()
        t.click(0)
        check("A damaged or old list is ignored", t.events, [])
        t.type("hel", "how ")
        t.click(0)
        check("... and words are still suggested", len(t.events), 4)
    with app(config=swiping) as t:
        t.focus()
        t.type("so are ")
        swipe(t, "hello")
        shown = texts(t)[-1]
        t.report("so are " + shown)
        t.events.clear()
        t.click(0)
        picked = texts(t)[-1]
        t.report("so are " + picked)
        t.click(".")
        t.report("so are " + picked.strip() + ".")
        check("Only the picked word is in a phrase", phrases(t), [f"so are {picked.strip().lower()} 1"])

    # Typed passwords can be kept off the screen: no frame may tell one key
    # from another, while it is hovered, tapped or let go, or held if it has
    # no choices to open. Space is one of those.
    hiding = "hide_password_keys = true\n"
    showing = "hide_password_keys = false\n"
    for touch in SOURCES:
        source = source_of(touch)
        for title, config, purpose, hidden_keys in [
            ("hidden in a password field", hiding, 8, True),
            ("shown in a normal field", hiding, 0, False),
            ("shown with the option off", showing, 8, False),
        ]:
            with app(config=config) as t:
                t.focus(purpose=purpose)
                a, p = shots(t, "a", touch), shots(t, "p", touch)
                check(f"Letters are {title}, {source}", a == p, hidden_keys)
                if hidden_keys:
                    if touch is not True:
                        move_to(t, touch, *t.pos("a"))
                    t.run(0.2)
                    before = t.image[3]
                    hold(t, "a", touch)
                    during = t.image[3]
                    release(t, touch)
                    check(f"A hidden press still shows that it registered, {source}", before != during, True)
                    for key in ["k", "space"]:
                        check(f"Holding {key} is {title}, {source}", shots(t, key, touch, 0.6), a)
                    shifted = []
                    for key in ["a", "space"]:
                        t.click("shift", touch=touch)
                        shifted.append(shots(t, key, touch))
                    check(f"Shift and {key} is {title}, {source}", shifted[0], shifted[1])
                    # The held space was a cursor slide that went nowhere.
                    typed = [("text", text) for text in "apakA "]
                    check(f"Hidden keys type as before, {source}", t.events, typed)
                t.click("numpad", touch=touch)
                one, five = shots(t, "1", touch), shots(t, "5", touch)
                check(f"The number pad is {title}, {source}", one == five, hidden_keys)
    with app(config=hiding + "auto_caps = true\n") as t:
        t.focus(purpose=8)
        spaces = [t.type(text, echo=False) or shots(t, "space") for text in ("a", ".")]
        check("Capitals don't tell what a hidden key typed", spaces[0], spaces[1])
        t.focus()
        t.click("b")
        check("The next field gets its capital", t.events.pop(), ("text", "B"))
        t.focus(purpose=8)
        t.click("?123")
        at, space = shots(t, "@"), shots(t, "space")
        check("Space on the symbols is hidden", at, space)
        t.click("emoji")
        x, y = t.pos("key")
        cells = []
        for dx in (20, 120):
            t.point(*t.pos("hide"))
            t.run(0.1)
            t.shots = t.shots[-1:]
            t.point(x - dx * 256, y - 20 * 256)
            t.run(0.1)
            t.press_again(each_frame=True)
            t.point(*t.pos("hide"))
            t.run(0.1)
            cells.append(list(t.shots))
        check("Emoji are hidden", (cells[0], len(cells[0]), len(t.events)), (cells[1], 5, 8))
    # Hiding is the default: a config without the line, or none at all.
    login = {"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": "/dev/null"}
    for title, purpose, place, hidden_keys in [
        ("a password field", 8, {}, True),
        ("the login screen", 0, {"env": login}, True),
        ("the lock screen", 0, {"panel": True, "screen": (1280, 800)}, True),
        ("a normal field", 0, {}, False),
    ]:
        with app(**place) as t:
            if t.bus:
                t.lock()
            t.focus(purpose=purpose)
            for touch in SOURCES:
                a, p = (shots(t, key, touch, away=(3, 3)) for key in ["a", "p"])
                by = source_of(touch)
                check(f"A fresh config hides keys in {title}: {hidden_keys}, {by}", a == p, hidden_keys)
    # Holding Space still slides the cursor, and nobody sees that it was Space.
    with app(config=hiding) as t:
        t.focus(purpose=8)
        frames = []
        for key in ["k", "space"]:
            x, y = t.pos(key)
            t.point(x, y)
            t.run(0.1)
            t.shots = t.shots[-1:]
            hold(t, key)
            t.run(0.6)
            for step in (20, 60, 100):
                t.point(x + step * 256, y)
                t.run(0.05)
            release(t)
            t.run(0.1)
            frames.append(list(t.shots))
        check("A hidden Space slides the cursor", (frames[0] == frames[1], {e[:2] for e in t.events}), (True, {("key", 106)}))
    # The outline goes around each half, wherever they were moved.
    with app(config=hiding + "split = true\nsplit_inset = 300\nsplit_lift = 200\n", screen=(1920, 1080)) as t:
        t.focus(purpose=8)
        t.point(*t.pos("a"))
        t.run(0.1)
        rows = []
        for step in (lambda: None, lambda: hold(t, "a")):
            step()
            t.run(0.1)
            _, _, stride, pixels = t.image
            rows.append(pixels[2 * stride : 3 * stride])
        release(t)
        lit = [x for x in range(1920) if rows[0][x * 4 : x * 4 + 4] != rows[1][x * 4 : x * 4 + 4]]
        left, right = [x for x in lit if x < 960], [x for x in lit if x >= 960]
        ends = [abs(left[0] - 300) < 15, abs(right[-1] - 1620) < 15, right[0] - left[-1] > 24] if left and right else lit
        check("A hidden press outlines both moved halves", ends, [True, True, True])
    # The screens that ask for a password, in a field that doesn't say so.
    # Without the option they show the keys, which proves that it is read.
    for title, place in [("login", {}), ("lock", {"panel": True, "screen": (1280, 800)})]:
        for config, hidden_keys in [(hiding, True), (showing, False)]:
            with tempfile.NamedTemporaryFile("w") as file:
                file.write("auto_caps = false\n" + config)
                file.flush()
                env = {"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": file.name} if title == "login" else {}
                with app(config=config, env=env, **place) as t:
                    if t.bus:
                        t.lock()
                    t.focus()
                    for touch in SOURCES:
                        frames = [shots(t, key, touch, 0.6, away=(3, 3)) for key in ["k", "p", "space"]]
                        check(
                            f"The {title} screen, keys hidden: {hidden_keys}, {source_of(touch)}",
                            all(shot == frames[0] for shot in frames),
                            hidden_keys,
                        )
    with app(env={"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": "/dev/null"}) as t:
        t.focus()
        # Without its pictures the pane is blank.
        (t.out / "emoji").symlink_to(Path(__file__).resolve().parent.parent / "assets/emoji")
        panes = []
        for _ in range(2):
            t.click("emoji")
            t.run(0.1)
            panes.append(t.image[3])
            x, y = t.pos("key")
            t.point(x - 20 * 256, y - 20 * 256)
            t.press_again()
            t.click("emoji")
        check("No emoji recents on the login screen", (panes[0] == panes[1], len(t.events)), (True, 2))
    # Holding a key that has choices opens them, hidden or not: whoever holds
    # it asks to see them. Closed again, they leave nothing behind.
    for title, purpose, greeter, place in [
        ("a password field", 8, False, {}),
        ("the login screen", 0, True, {}),
        ("the lock screen", 0, False, {"panel": True, "screen": (1280, 800)}),
    ]:
        for touch in SOURCES:
            with tempfile.NamedTemporaryFile("w") as file:
                file.write("auto_caps = false\n" + hiding)
                file.flush()
                env = {"PKBOARD_GREETER": "1", "PKBOARD_GREETER_CONFIG": file.name} if greeter else {}
                with app(config=hiding, env=env, **place) as t:
                    if t.bus:
                        t.lock()
                    t.focus(purpose=purpose)
                    results = []
                    for end in ["pick", "key"] + ["cancel"] * bool(touch):
                        t.point(3 * 256, 3 * 256)
                        t.run(0.1)
                        rest = t.image[3]
                        x, y = t.pos("e")
                        hold(t, "e", touch)
                        tapped = t.image[3]
                        t.run(0.6)
                        opened = t.image[3] != tapped
                        if end == "cancel" and touch == "pen":
                            t.pen_away()
                        elif end == "cancel":
                            t.send("wl_touch", 4)
                        elif end == "pick":
                            move_to(t, touch, x, y - 45 * 256)
                        if end != "cancel":
                            t.run(0.1)
                            release(t, touch)
                        t.run(0.2)
                        results.append((opened, t.image[3] == rest))
                    typed = [text for _, text in t.events]
                    by = source_of(touch)
                    check(f"A long press opens the choices in {title}, {by}", results, [(True, True)] * len(results))
                    check(
                        f"Choices picked or not in {title}, {by}",
                        (len(typed), typed[:1] != ["e"], typed[1:]),
                        (2, True, ["e"]),
                    )
    # Each hidden key clicks once, when pressed: a dead key, and a space, too.
    with app(layout="de", config=hiding + "key_sound = true\n") as t:
        t.focus(purpose=8)
        clicks = []
        for key in ["a", "´", "e", "space"]:
            before = len(t.ran())
            hold(t, key)
            t.run(0.3)
            pressed = len(t.ran())
            release(t)
            t.run(0.3)
            clicks.append((pressed - before, len(t.ran()) - pressed))
        check("Hidden keys all click alike", clicks, [(1, 0)] * 4)
        # A letter waits for its release, a dead key doesn't. Nobody may see it.
        for touch in SOURCES:
            letter, dead = shots(t, "k", touch, 0.6), shots(t, "´", touch, 0.6)
            check(f"A dead key looks like a letter, {source_of(touch)}", letter, dead)
    # Turning the option on takes effect at once, even for a held key.
    held = []
    for key in ["k", "p"]:
        with app(config=showing) as t:
            t.focus(purpose=8)
            hold(t, key)
            t.run(0.6)
            config = t.home / ".config/pkboard/config"
            config.write_text("auto_caps = false\n" + hiding)
            t.command("--reload")
            t.run(0.4)
            held.append(t.image[3])
            release(t)
            t.run(0.1)
            check(f"Hidden after a reload, {key}", shots(t, "a"), shots(t, "p"))
    check("Turning the option on hides a held key", held[0] == held[1], True)
    # Alt + digits: the strip previews the code, unless it is hidden.
    for config, same in [(hiding, True), (showing, False)]:
        with app(config=config) as t:
            t.focus(purpose=8)
            t.click("alt")
            t.click("6")
            before = shots(t, "5")
            after = shots(t, "9")
            check(f"An altcode is hidden: {same}", before == after, same)
    # Focus moves while a key is held: the preview goes, and nothing of a
    # password's last key shows up in the next field.
    for touch in SOURCES:
        source = source_of(touch)
        for title, purposes in [("into", (0, 8)), ("out of", (8, 0)), ("between", (8, 8))]:
            left = []
            for key in ["a", "p"]:
                with app(config=hiding) as t:
                    t.focus(purpose=purposes[0])
                    hold(t, key, touch)
                    t.shots = []
                    t.focus(purpose=purposes[1])
                    t.run(0.2)
                    held = t.shots[-1:] if purposes[0] == 0 else list(t.shots)
                    release(t, touch)
                    t.run(0.1)
                    left.append((held, t.shots[-1], t.events))
            check(f"Moving {title} a password field with a key held, {source}", (left[0], left[0][2]), (left[1], []))

    with app(config=swiping) as t:
        t.focus()
        x, y = t.pos("numpad")
        swipe(t, "hu", end=(x, y))
        t.click("a")
        t.click(0)
        check("A swipe that leaves the letters types nothing", (t.events[0], len(t.events)), (("text", "a"), 2))
    with app(config=swiping) as t:
        t.focus()
        hold(t, "e")
        t.run(0.6)
        x, y = t.pos("e")
        t.point(x, y - 45 * 256)
        release(t)
        check("Holding a letter still offers accents", [len(text) for _, text in t.events], [1])

    # The bubble above a tapped key would show a password. The popup of a long
    # press is asked for, and only keys with something to choose have one.
    def above(t, key):
        """The picture just above a key, where its bubble goes."""
        x, y = (n // 256 for n in t.pos(key))
        _, _, stride, pixels = t.image
        return [pixels[row * stride + (x - 25) * 4 : row * stride + (x + 25) * 4] for row in range(y - 70, y - 36)]

    for title, purpose, kw, bubble in [
        ("a normal field", 0, {}, True),
        ("a password field", 8, {}, False),
        ("the lock screen", 0, {"panel": True, "screen": (1280, 800)}, False),
    ]:
        for touch in SOURCES:
            with app(**kw) as t:
                if t.bus:
                    t.lock()
                t.focus(purpose=purpose)
                shown = []
                for key in ["e", "k"]:
                    t.point(*t.pos(key))
                    t.run(0.1)
                    before = above(t, key)
                    hold(t, key, touch)
                    tapped = above(t, key)
                    t.run(0.6)
                    shown.append((tapped != before, above(t, key) != tapped))
                    release(t, touch)
                by = source_of(touch)
                check(f"Bubble on a tap, choices on a long press, in {title}, {by}", shown, [(bubble, True), (bubble, False)])

    # What a password is made of goes out as tapped, with the settings at their
    # defaults: no capital at its start or after ". ", no period for two spaces.
    # The login and lock screens' fields may not say that they are passwords.
    defaults = "auto_caps = true\n"
    greeter = {"PKBOARD_GREETER": "1"}
    for title, purpose, kw in [
        ("A password", 8, {}),
        ("The login screen", 0, {"env": greeter}),
        ("The lock screen", 0, {"panel": True, "screen": (1280, 800)}),
    ]:
        with app(config=defaults, **kw) as t:
            if t.bus:
                t.lock()
            t.focus(purpose=purpose)
            for key in ["a", "space", "space", "b", ".", "space", "c"]:
                t.click(key)
            typed = "".join(e[1] if e[0] == "text" else "<" for e in t.events)
            check(f"{title}, typed as tapped", typed, "a  b. c")
    with app(config=defaults) as t:
        t.focus()
        for key, text in [("a", "A"), ("space", "A "), ("space", "A. "), ("b", "A. B")]:
            t.click(key)
            t.report(text)
        check(
            "A normal field gets capitals and periods",
            t.events,
            [("text", "A"), ("text", " "), ("delete", -1, 1), ("text", ". "), ("text", "B")],
        )
    # A field may report its text before it says what it is.
    for text_first in [False, True]:
        for tapped in [False, True]:
            with app(config=defaults) as t:
                if tapped:
                    t.click("shift")
                t.ctx = t.new_object("context")
                t.send("zwp_input_method_v1", 0, t.ctx)
                for text in [text_first, not text_first]:
                    if text:
                        t.send(t.ctx, 0, "", 0, 0)
                    else:
                        t.send(t.ctx, 2, 0, 8)
                t.send(t.ctx, 4, 9)
                t.run(0.1)
                t.click("a")
                check(
                    f"A password's first letter, text reported first: {text_first}, Shift tapped: {tapped}",
                    t.events,
                    [("text", "A" if tapped else "a")],
                )

    # Handwriting: off unless asked for.
    with app() as t:
        t.focus()
        check("No handwriting key by default", "handwriting" in t.hits(), False)
    by_hand = "handwriting = true\n"

    def pixels(t):
        """The picture, a row of pixels each."""
        t.run(0.1)
        width, height, stride, image = t.image
        return [image[y * stride : y * stride + width * 4] for y in range(height)]

    for touch in SOURCES:
        source = source_of(touch)
        with app(config=by_hand) as t:
            t.focus()
            t.click("handwriting", touch=touch)
            write(t, "hello", touch)
            check(f"Writing a word, {source}", t.events, [("text", "hello ")])
            t.report("hello ")
            write(t, "world", touch)
            check(f"Writing another, {source}", t.events[1:], [("text", "world ")])
            t.report("hello world ")
            t.events.clear()
            t.click("bk", touch=touch)
            check(f"Backspace deletes a written word, {source}", t.events, [("key", 14, 1), ("key", 14, 0)] * 6)
            t.report("hello ")
            t.events.clear()
            t.click(".", touch=touch)
            t.click("abc", touch=touch)
            t.click("a", touch=touch)
            check(f"Back to the letters, {source}", t.events[-1], ("text", "a"))
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        for word in ["excellent", "keyboard"]:
            write(t, word)
            t.report("".join(e[1] for e in t.events))
        check("Joined-up words are read", t.events, [("text", "excellent "), ("text", "keyboard ")])
    # Punctuation: with its word, on its own after it, and around it.
    with app(config=by_hand + "auto_caps = true\n") as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "world,")
        check("A comma is read with its word", t.events, [("text", "world, ")])
        t.report("oh world, ")
        t.events.clear()
        write(t, "(casa)", left=-440, pause=0)
        write(t, "hello.", left=60)
        check("Brackets and a full stop are read among words", t.events, [("text", "(casa) hello. ")])
        t.report("oh world, (casa) hello. ")
        write(t, "the")
        check("The word after a full stop gets a capital", t.events[1:], [("text", "The ")])
        t.report("oh world, (casa) hello. The ")
        t.events.clear()
        write(t, "?")
        check("A sign on its own goes to the word before", t.events, [("delete", -1, 1), ("text", "? ")])
        t.report("oh world, (casa) hello. The? ")
        learned = t.save()
        check("Words are learned without their punctuation, and none as the next after it", (learned["learned.txt"], learned["learned_next.txt"]), (["casa 1", "hello 1", "the 1", "world 1"], []))
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "hello.")
        t.report("oh hello. ")
        t.events.clear()
        t.click(0)
        check("The strip offers a word with other punctuation", texts(t)[0].strip(" .,?!:;") == "hello" and texts(t) != ["hello. "], True)
    for touch in SOURCES:
        source = source_of(touch)
        with app(config=by_hand) as t:
            t.focus()
            t.click("handwriting", touch=touch)
            write(t, "hello", touch, left=-440, pause=0)
            check(f"A word waits for the pen to rest, {source}", t.events, [])
            write(t, "the", touch, left=30, pause=0)
            check(f"Another one further along waits with it, {source}", t.events, [])
            t.until(lambda: t.events)
            check(f"They are typed together, {source}", t.events, [("text", "hello the ")])
            t.report("hello the ")
            t.events.clear()
            t.click("bk", touch=touch)
            check(f"Backspace deletes them all, {source}", t.events, [("key", 14, 1), ("key", 14, 0)] * 10)
            t.report("")
            t.events.clear()
            write(t, "the", touch, left=-440, pause=0)
            write(t, "world", touch, left=-50, pause=0)
            t.click("space", touch=touch)
            t.until(lambda: t.events, 0.7)
            t.report("the world ")
            check(f"Space types them at once, with one space, {source}", t.events, [("text", "the world ")])
            t.events.clear()
            t.click(0, touch=touch)
            typed = [e[1] for e in t.events if e[0] == "text"]
            check(f"A pick replaces one of them, {source}", (len(typed), typed != ["world "], len(t.events) > 1), (1, True, True))
        with app(config=by_hand) as t:
            t.focus()
            t.click("handwriting", touch=touch)
            write(t, "the", touch, left=-440, pause=0)
            write(t, "hello", touch, left=-50, pause=0)
            write(t, "the", touch, left=-440, pause=0)
            t.until(lambda: t.events, 0.7)
            check(f"Going back to the left types the line, {source}", t.events, [("text", "the hello ")])
            t.report("the hello ")
            t.until(lambda: len(t.events) > 1)
            check(f"What was written over it is next, {source}", t.events[1:], [("text", "the ")])

    # Nobody writes on a level line without one to write on.
    with app(config=by_hand) as t:
        t.focus("")
        t.click("handwriting")
        write(t, "hello", left=-282, pause=0, slope=0.3, size=0.5)
        write(t, "the", left=-68, pause=0, slope=0.3, size=0.5)
        write(t, "world", left=69, slope=0.3, size=0.5)
        check("A sloping line is read", t.events, [("text", "hello the world ")])

    # The words are read in the background. What is pressed meanwhile comes
    # after them.
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("shift")
        t.click("handwriting")
        write(t, "hello", left=-440, pause=0)
        write(t, "the", left=30, pause=0)
        for key in [".", "abc"]:
            t.point(*t.pos(key))
            for state in (1, 0):
                t.send("wl_pointer", 3, 31, 31, 272, state)
                t.send("wl_pointer", 5)
        t.run(0.02)
        t.click("a")
        t.until(lambda: ("text", "a") in t.events)
        check("Keys pressed right after writing come after it", t.events, [("text", "Hello the "), ("delete", -1, 1), ("text", "."), ("text", "a")])

    # What is written and not typed yet, in all its stages, never goes to
    # another field, nor to a password: the lock screen's either, which gets
    # plain key presses without KWin's input panel.
    def becomes(t, purpose):
        t.send(t.ctx, 2, 0, purpose)
        t.send(t.ctx, 4, 9)
        t.run(0.1)

    def press_now(t, key):
        """Press a key without waiting for the keyboard."""
        t.point(*t.pos(key))
        for state in (1, 0):
            t.send("wl_pointer", 3, 31, 31, 272, state)
            t.send("wl_pointer", 5)

    def locks(t):
        if "zwp_input_panel_v1" in t.globals:
            t.lock()
        else:
            t.bus.lock(True)
            t.run(0.3)

    def shows_and_hides_password(t):
        becomes(t, 8)
        becomes(t, 0)

    def turned_off(t):
        t.click("emoji")
        (t.home / ".config/pkboard/config").write_text("handwriting = false\n")
        t.command("--reload")
        t.run(0.1)

    changes = [
        ("another field", refocus, True),
        ("a field that goes", lambda t: t.send("zwp_input_method_v1", 1, t.ctx), True),
        ("a field that becomes a password", lambda t: becomes(t, 8), True),
        ("one that is a password for a moment", shows_and_hides_password, True),
        ("a field after handwriting is turned off", turned_off, True),
        ("a locked screen", locks, True),
        ("a locked screen, without a field", locks, False),
    ]
    for panel in (False, True):
        for title, change, field in changes:
            title += ", with KWin's panel" if panel else ""
            places = {"layouts": 2, "panel": panel, "screen": (1280, 800)}
            with tempfile.TemporaryDirectory(prefix="pk-hold-") as folder:
                gate = Path(folder) / "hold"
                gate.touch()
                with app(config=by_hand, env={"PKBOARD_READ_HOLD": str(gate)}, **places) as t:
                    if field:
                        t.focus("oh ")
                    t.click("handwriting")
                    write(t, "hello", pause=0)
                    press_now(t, "space")
                    press_now(t, ".")
                    write(t, "the", pause=0)
                    t.run(0.05)
                    waited = t.events == []
                    change(t)
                    t.events.clear()
                    gate.unlink()
                    t.run(1.5)
                    check(f"Nothing written comes out in {title}", (waited, t.events), (True, []))
    with tempfile.TemporaryDirectory(prefix="pk-hold-") as folder:
        gate = Path(folder) / "hold"
        gate.touch()
        with app(config=by_hand, env={"PKBOARD_READ_HOLD": str(gate)}) as t:
            t.focus("oh ")
            t.click("handwriting")
            write(t, "hello", pause=0)
            press_now(t, "space")
            write(t, "the", pause=0)
            t.click("hide")
            waited = t.events == []
            gate.unlink()
            t.until(lambda: len(t.events) > 1)
            check("Hiding the keyboard types what is written", (waited, t.events), (True, [("text", "hello "), ("text", "the ")]))
    # Other things that are only half done when the screen locks.
    for panel in (False, True):
        for title, start in [
            ("a key held down", lambda t: hold(t, "bk")),
            ("a letter held for its accents", lambda t: hold(t, "e")),
            ("a swipe", half_swipe),
        ]:
            with app(config="swipe_typing = true\n", layouts=2, panel=panel, screen=(1280, 800)) as t:
                start(t)
                locks(t)
                t.events.clear()
                t.run(0.8)
                if not panel:
                    release(t)
                    t.run(0.3)
                check(f"The lock screen ends {title}{', with the panel' if panel else ''}", t.events, [])

    # What was read wrong.
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "hello")
        t.report("oh hello ")
        t.click("bk")
        t.report("oh ")
        t.events.clear()
        write(t, "hello")
        again = t.events[-1][1]
        check("Another try means another word", again != "hello ", True)
        t.report("oh " + again)
        t.click(".")
        t.report("oh " + again.strip() + ".")
        learned = t.save()
        check("It is noted, but not for swipes", (learned.get("learned_writing.txt"), learned.get("learned_swipes.txt")), (["hello 1"], []))
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "hello")
        t.report("oh hello ")
        t.events.clear()
        # The second is the same word with a full stop.
        t.click(2)
        picked = next(e[1] for e in t.events if e[0] == "text")
        t.report("oh " + picked)
        write(t, "world")
        t.report(f"oh {picked}world ")
        known = t.save()["learned_writing.txt"]
        check("A pick is noted as one word over the other", known, [f"hello {picked.strip().lower()} 1"])
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "hello", left=-440, pause=0)
        write(t, "the", left=30)
        t.report("oh hello the ")
        write(t, "world")
        t.report("oh hello the world ")
        learned = t.save()
        check("Words written together are all learned", (learned["learned.txt"], learned["learned_next.txt"]), (["hello 1", "the 1"], ["hello the 1"]))
    # What comes after a word was typed: too late for it, or a sign.
    for title, stroke, want in [
        ("The dot of an i that comes late", [(60, 10), (61, 12)], []),
        ("The bar of a t that comes late", [(-40, 45), (10, 43)], []),
        ("A hand below the line", [(100, 220), (101, 221)], []),
        ("A full stop", [(200, 112), (201, 113)], [("text", ". ")]),
        ("A comma", [(200, 105), (201, 112), (196, 126)], [("text", ", ")]),
    ]:
        with app(config=by_hand) as t:
            t.focus("oh ")
            t.click("handwriting")
            write(t, "hello")
            t.report("oh hello ")
            typed = [("text", event[1].lstrip()) if event[0] == "text" else event for event in draw(t, stroke)]
            check(f"{title} after a written word", [event for event in typed if event[0] == "text"], want)
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "hello")
        t.report("oh hello ")
        t.run(3)
        check("Much later, a dot is one again", [event[1].strip() for event in draw(t, [(60, 10), (61, 12)]) if event[0] == "text"], ["."])
    # Phrases with written words: those that stay, but none that is deleted,
    # picked over, or never shows.
    for title, want in [("stays", ["say oh hello 1"]), ("is deleted", []), ("is picked over", []), ("never shows", [])]:
        with app(config=by_hand) as t:
            t.focus()
            t.type("say oh ")
            t.click("handwriting")
            write(t, "hello")
            if title != "never shows":
                t.report("say oh hello ")
            if title == "is deleted":
                t.click("bk")
                t.report("say oh ")
            if title == "is picked over":
                t.events.clear()
                t.click(2)
                t.report("say oh " + next(e[1] for e in t.events if e[0] == "text"))
            write(t, "world")
            if title == "stays":
                t.report("say oh hello world ")
            phrases = t.save().get("learned_phrases.txt", [])
            check(f"Phrases when a written word {title}", [phrase for phrase in phrases if "hello" in phrase], want)
    # None goes over a written sign.
    for written, want in [("hello.", ["say oh hello 1"]), ("(casa)", [])]:
        with app(config=by_hand) as t:
            t.focus()
            t.type("say oh ")
            t.click("handwriting")
            write(t, written)
            t.report(f"say oh {written} ")
            write(t, "the")
            t.report(f"say oh {written} the ")
            write(t, "world")
            t.report(f"say oh {written} the world ")
            word = written.strip("().")
            phrases = t.save().get("learned_phrases.txt", [])
            check(f'Phrases with the word in "{written}"', [phrase for phrase in phrases if word in phrase], want)
    # A word that no dictionary has, however it is read, before another.
    with app(config=by_hand) as t:
        t.focus("oh ")
        t.click("handwriting")
        write(t, "quando", left=-440, pause=0)
        write(t, "hello", left=0)
        text = "".join(texts(t))
        t.report("oh " + text)
        t.events.clear()
        t.click("add")
        check("A tap adds an unknown written word", (text.split()[1:], t.events, (t.out / "personal.txt").read_text().split()), (["hello"], [], text.split()[:1]))
        write(t, "quando")
        check("It is known from then on", texts(t), [text.split()[0] + " "])

    # The pen has the pane, and the hand that holds it none of it.
    for setting in ("true", "false"):
        with app(config=by_hand + f"pen_typing = {setting}\nhandwriting_pause_ms = 3000\n") as t:
            title = f"pen_typing = {setting}"
            t.focus()
            t.click("handwriting", touch="pen")
            palm, back = t.pos("write"), t.pos("bk")
            palm = (palm[0] + 60000, palm[1] + 9000)
            fingers(t, ("down", 7, palm))
            write(t, "hello", "pen", left=-440, pause=0, during=lambda: fingers(t, ("down", 8, back), ("up", 8)))
            fingers(t, ("up", 7))
            check(f"A hand does nothing while the pen writes, {title}", t.events, [])
            t.run(2)
            fingers(t, ("down", 7, palm), ("up", 7), ("down", 8, back), ("up", 8))
            t.run(0.3)
            check(f"Nor while the pen is held still, {title}", t.events, [])
            write(t, "the", "pen", left=30)
            check(f"The words wait for a pen that pauses, {title}", t.events, [("text", "hello the ")])
            t.report("hello the ")
            t.pen_away()
            empty = pixels(t)
            fingers(t, ("down", 7, palm), ("up", 7), ("down", 7, palm))
            # A finger that is ignored is told why.
            told = pixels(t) != empty
            t.run(3.3)
            fingers(t, ("up", 7))
            check(f"The hand leaves no ink without the pen either, {title}", t.events[1:], [])
            t.click(".", touch="pen")
            check(f"The area says that only the pen writes, {title}", told, True)
            check(f"The pen works the pane's keys, {title}", t.events[-1], ("text", "."))
            t.click("abc", touch="pen")
            t.events.clear()
            t.click("a", touch="pen")
            check(f"The letters are up to the setting, {title}", t.events, [("text", "a")] if setting == "true" else [])
            t.click("handwriting", touch=True)
            write(t, "the", touch=True)
            check(f"A finger writes once the pane is opened again, {title}", t.events[-1:], [("text", " the ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", "pen")
        t.report("hello ")
        palm = (t.pos("write")[0] + 60000, t.pos("write")[1] + 9000)
        fingers(t, ("down", 7, palm))
        t.pen_away()
        t.run(10.5)
        # One hand is down all the time, one lands later: neither is a pen.
        fingers(t, ("move", 7, (palm[0] - 9000, palm[1])), ("down", 8, palm), ("up", 8), ("up", 7))
        t.run(1.5)
        check("A hand that rests leaves nothing however long the pen is away", t.events[1:], [])
        write(t, "the", touch=True)
        check("Then a finger writes again", t.events[1:], [("text", "the ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", touch=True, during=lambda: t.point(*t.pos("bk")))
        check("The mouse doesn't draw with a finger's stroke", t.events, [("text", "hello ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        x, y = t.pos("write")
        fingers(t, ("down", 7, (x + 60000, y + 9000)), ("up", 7))
        write(t, "hello", "pen")
        check("A hand that lands before the pen leaves nothing", t.events, [("text", "hello ")])

    # Its other end rubs out; the button on its barrel changes nothing.
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", "pen", left=-440, pause=0)
        write(t, "the", "pen", left=30, pause=0)
        x, y = t.pos("write")
        t.pen_away()
        t.new_pen(0x141)
        t.pen_move(x + 256 * 10, y)
        t.pen_down(x + 256 * 10, y)
        for dy in (0, -20, 20):
            t.pen_move(x + 256 * 300, y + 256 * dy)
            t.pen_move(x + 256 * 10, y + 256 * dy)
        t.pen_up()
        t.pen_away()
        t.until(lambda: t.events)
        check("The eraser takes out what it touches", t.events, [("text", "hello ")])
        t.new_pen()
        t.pen_button(True)
        write(t, "world", "pen")
        check("The pen writes with its button held", t.events[1:], [("text", "world ")])

    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", pause=0)
        t.click("bk")
        t.run(1.0)
        check("Backspace rubs out what isn't typed yet", t.events, [])
        write(t, "the", pause=0)
        for _ in range(8):
            t.click("undo")
        t.run(1.0)
        check("Undo takes strokes back", t.events, [])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        x, y = t.pos("write")
        fingers(t, ("down", 2, (x, y)))
        t.send("wl_touch", 4)
        for step in range(1, 9):
            t.point(x + step * 5000, y)
        t.run(1.0)
        t.events.clear()
        write(t, "hello")
        check("A stroke KWin cancels ends there", t.events[-1:], [("text", "hello ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", pause=0)
        refocus(t)
        t.run(1.0)
        check("Another field doesn't get the word", t.events, [])
    with app(config=by_hand) as t:
        t.focus(purpose=8)
        check("No handwriting in a password field", "handwriting" in t.hits(), False)
        refocus(t)
        t.click("handwriting")
        t.pos("write")
        t.focus(purpose=8)
        t.run(0.1)
        check("The pane closes for a password", ("write" in t.hits(), "a" in t.hits()), (False, True))
        t.events.clear()
        t.click("a")
        check("Letters type letters after that", t.events, [("text", "a")])

    # A hand on the screen is not a pen.
    for spot in ["write", ",", "bk"]:
        with app(config=by_hand) as t:
            t.focus()
            t.click("handwriting")
            hand = t.pos(spot)
            write(t, "hello", touch=True, during=lambda: fingers(t, ("down", 3, hand), ("up", 3)))
            check(f"A hand that lands on {spot} while writing is ignored", t.events, [("text", "hello ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        x, y = t.pos("write")
        fingers(t, ("down", 3, (x + 90000, y + 12000)))
        t.run(0.3)
        write(t, "hello", touch=True)
        check("A resting hand gives way to the pen", t.events, [("text", "hello ")])
        fingers(t, ("up", 3))
        t.report("hello ")
        write(t, "the", touch=True)
        check("It lifts without a trace", t.events[1:], [("text", "the ")])

    with app(config=by_hand + "auto_caps = true\n") as t:
        t.focus("Hi. ")
        t.click("handwriting")
        write(t, "hello")
        t.report("Hi. Hello ")
        write(t, "world")
        t.report("Hi. Hello world ")
        t.click(".")
        t.report("Hi. Hello world.")
        write(t, "the")
        t.report("")
        write(t, "world")
        written = [e[1] for e in t.events if e[0] == "text"]
        check("Sentences start with a capital", [w for w in written if w != "."], ["Hello ", "world ", " The ", "World "])
    with app(config=by_hand) as t:
        t.focus("a ")
        t.click("shift")
        t.click("handwriting")
        write(t, "hello")
        check("Shift before the pen makes a capital", t.events[-1:], [("text", "Hello ")])

    with app(config=by_hand + "double_space_period = true\n") as t:
        t.focus()
        t.click("handwriting")
        stays = []
        for key in ["space", "space", "enter"]:
            t.click(key)
            stays.append("write" in t.hits())
        check("Space, two of them and Enter keep the pane", stays, [True] * 3)
        write(t, "hello", pause=0)
        t.click("enter")
        word_first = [("text", "hello "), ("key", 28, 1), ("key", 28, 0)]
        t.until(lambda: t.events[-3:] == word_first)
        check("Enter types the word first", (t.events[-3:], "write" in t.hits()), (word_first, True))
        t.click("handwriting")
        check("The pen goes back to the letters", "a" in t.hits(), True)

    with app(config=by_hand + "handwriting_pause_ms = 2000\n") as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", pause=1.4)
        check("The pause can be longer", t.events, [])
        t.until(lambda: t.events)
        check("It still ends", t.events, [("text", "hello ")])
        t.save()
        saved = (t.home / ".config/pkboard/config").read_text().splitlines()
        kept = {"handwriting = true", "handwriting_pause_ms = 2000"} - set(saved)
        check("The handwriting settings are saved", kept, set())
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", during=lambda: t.run(1.1))
        check("A pen that stays down is still writing", t.events, [("text", "hello ")])
    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", pause=0)
        t.click("esc")
        t.run(1.0)
        check("Esc rubs out the word", [e for e in t.events if e[0] == "text"], [])

    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        x, y = t.pos("write")
        t.point(x, y)
        before = pixels(t)
        t.send("wl_pointer", 3, 30, 30, 272, 1)
        t.send("wl_pointer", 5)
        t.point(x + 10000, y)
        inside = pixels(t)
        low = t.pos("bk")[1]
        for dx in range(10):
            t.point(x + 10000 + dx * 1000, low)
        outside = pixels(t)
        row = len(before) * (low // 256) // (len(before) * 256 // 256) if before else 0
        check("Ink shows, but not over the keys", (inside != before, outside != inside, outside[row] == before[row]), (True, True, True))

    with app(config=by_hand) as t:
        t.focus()
        t.click("handwriting")
        x, y = t.pos("write")
        t.point(x, y)
        t.send("wl_pointer", 3, 30, 30, 272, 1)
        t.send("wl_pointer", 5)
        for i in range(9000):
            t.point(x + i % 2 * 5000, y + i % 7 * 500)
        release(t)
        for i in range(203):
            t.point(x + i % 20 * 700, y + i % 9 * 700)
            t.send("wl_pointer", 3, 30, 30, 272, 1)
            t.send("wl_pointer", 3, 30, 30, 272, 0)
            t.send("wl_pointer", 5)
        t.until(lambda: any(e[0] == "text" for e in t.events))
        check("Endless scribble still ends", len([e for e in t.events if e[0] == "text"]) > 0, True)

    # What a reload does to a word that isn't typed yet.
    for title, change, typed, open_after in [
        ("A reload leaves the word alone", "", ["hello "], True),
        ("Turning handwriting off drops the word", "handwriting = false\n", [], False),
        ("A pane that goes takes its ink along", "symbols_enabled = false\n", [], False),
        ("A reload applies a new pause", "handwriting_pause_ms = 3000\n", [], True),
    ]:
        with app(config=by_hand) as t:
            t.focus()
            t.click("handwriting")
            if "pause" not in change:
                write(t, "hello", pause=0)
            (t.home / ".config/pkboard/config").write_text(by_hand + change)
            t.command("--reload")
            t.run(0.1)
            if "pause" in change:
                write(t, "hello", pause=0)
            if typed:
                t.until(lambda: t.events)
            else:
                t.run(1.5)
            check(title, ([e[1] for e in t.events if e[0] == "text"], "write" in t.hits()), (typed, open_after))

    russian = {"ru_RU.aff": "SET UTF-8\n", "ru_RU.dic": "1\nпривет\n"}
    with app(config=by_hand, layout="ru", dictionaries=russian) as t:
        t.focus()
        t.run(0.3)
        check("No pen for letters it can't read", ("handwriting" in t.hits(), "emoji" in t.hits()), (False, True))
        t.send_map("us")
        t.run(0.6)
        t.click("handwriting")
        check("But with a Latin layout", "write" in t.hits(), True)
        t.send_map("ru")
        t.run(0.6)
        check("The pane goes with the layout", "write" in t.hits(), False)

    # The sample is a little nearer to "casa". Having typed "cosa" after "gut"
    # once is enough to read that there, but nowhere else.
    similar = {"de_DE.aff": "SET UTF-8\nSFX A Y 1\nSFX A 0 a .\n", "de_DE.dic": "4\ncasa\ngut\nnun\ncos/A\n"}
    read = []
    for typed, before in [("", "gut "), ("gut cosa ", "gut "), ("gut cosa ", "nun ")]:
        with app(config=by_hand, layout="de", dictionaries=similar) as t:
            t.focus()
            t.run(0.5)
            t.type(typed + before)
            t.click("handwriting")
            write(t, "casa", ink=UNCLEAR)
            read.append(t.events[-1][1])
    check("Learned words and the word before help", read, ["casa ", "cosa ", "casa "])

    with app(config=by_hand, env={"PKBOARD_GREETER": "1"}) as t:
        t.focus()
        check("No handwriting on the login screen", ("handwriting" in t.hits(), "emoji" in t.hits()), (False, True))
    with app(config=by_hand, panel=True, screen=(1280, 800)) as t:
        t.focus()
        t.click("handwriting")
        write(t, "hello", pause=0)
        t.lock()
        t.run(1.2)
        check("No handwriting on the lock screen", (t.events, {"handwriting", "write", "a"} & set(t.hits())), ([], {"a"}))
        t.lock(False)
        t.focus()
        t.click("handwriting")
        write(t, "hello")
        check("It's back after that", t.events, [("text", "hello ")])

    # The practice that teaches it a handwriting. What is written here never
    # looks like the line that is asked for, so it is asked about.
    ink_file = INK.read_text().split("word ", 1)[1].split("word ")
    earlier = "# PKBoard handwriting practice 1\n" + "".join("word " + ink for ink in ink_file)
    many = len(ink_file) + 1
    practice, learned = "handwriting-practice.txt", "handwriting-learned.bin"

    def lines(t, name=practice):
        """The lines in the practice file, or None without one."""
        file = t.out / name
        return [line[5:] for line in file.read_text().splitlines() if line.startswith("word ")] if file.exists() else None

    def practise(t, touch=False):
        """Start it, and write a line that has to be kept to count."""
        t.command("--practise")
        t.until(lambda: t.shown() and "next" in t.hits())
        write(t, "hello", touch=touch, pause=0)
        before = lines(t)
        t.click("next", touch=touch)
        t.run(0.6)
        asked = lines(t) == before
        t.click("next", touch=touch)
        t.until(lambda: lines(t) != before)
        return asked

    for touch in (False, True, "pen"):
        with app(config=by_hand + "start_visible = false\n", kwin=True, screen=(1280, 800), hidden=True) as t:
            t.until(lambda: t.bus.tray)
            asked = practise(t, touch)
            mode = (t.out / practice).stat().st_mode & 0o777
            kind = source_of(touch)
            check(f"A line that looks wrong is asked about, then kept, {kind}", (asked, lines(t), mode), (True, ["the quick brown fox jumps"], 0o600))
            off = {"esc", "clipboard", "write", "undo", "stop", "skip", "again"} & set(t.hits())
            check(f"Nothing there types anything, {kind}", (off, t.events), ({"write", "undo", "stop", "skip", "again"}, []))
            t.click("skip", touch=touch)
            write(t, "hello", touch=touch, pause=0)
            t.click("stop", touch=touch)
            t.until(lambda: not t.shown())
            check(f"It closes as it opened, {kind}", (t.shown(), lines(t), t.events), (False, ["the quick brown fox jumps"], []))
            check(f"It says when it will learn, {kind}", [title for title, _ in t.bus.notices], ["Your practice is saved"])

    with app(config=by_hand, kwin=True, screen=(1280, 800), files={practice: earlier}) as t:
        t.focus()
        practise(t)
        t.click("stop")
        t.until(lambda: (t.out / learned).exists() and (t.out / learned).stat().st_size, 60)
        check("It learns once there is enough", (len(lines(t)), (t.out / learned).stat().st_mode & 0o777), (many, 0o600))
        done = lambda: (t.out / learned).read_bytes()[24:25] == b"\xff"
        t.until(done, 120)
        t.run(0.3)
        check("The pane says what came of it", (done(), "stop" in t.hits(), t.bus.notices), (True, True, []))
        t.click("stop")
        t.run(0.2)
        check("Then the letters are back", ("a" in t.hits(), t.shown()), (True, True))
        t.click("handwriting")
        write(t, "hello")
        check("It still reads", t.events[-1:], [("text", "hello ")])
        t.command("--forget")
        t.run(0.3)
        check("Forgetting words leaves the practice", len(lines(t)), many)
        t.command("--delete-practice")
        t.run(0.3)
        check("Its own command deletes it", sorted(file.name for file in t.out.glob("handwriting-*")), [])
        write(t, "hello")
        check("It reads as at first", t.events[-1:], [("text", "hello ")])
    # What a restart interrupted, or a new network needs again.
    for use in ("true", "false"):
        with app(config=by_hand + f"handwriting_learned = {use}\n", files={practice: earlier}) as t:
            t.focus()
            t.click("handwriting")
            t.until(lambda: (t.out / learned).exists(), 10 if use == "true" else 1)
            check(f"What is left to learn is learned, handwriting_learned = {use}", (t.out / learned).exists(), use == "true")
            write(t, "hello")
            check(f"Writing doesn't wait for that, handwriting_learned = {use}", t.events[-1:], [("text", "hello ")])
    with tempfile.TemporaryDirectory(prefix="pk-hold-") as folder:
        gate = Path(folder) / "hold"
        with app(config=by_hand, kwin=True, screen=(1280, 800), files={practice: earlier}, env={"PKBOARD_READ_HOLD": str(gate)}) as t:
            t.focus()
            practise(t)
            gate.touch()
            t.click("stop")
            t.command("--delete-practice")
            t.run(0.2)
            gone = "next" not in t.hits()
            gate.unlink()
            t.run(1.0)
            check("Deleting stops learning too", (gone, sorted(file.name for file in t.out.glob("handwriting-*")), t.bus.notices), (True, [], []))
    with app(config=by_hand, files={practice: earlier}) as t:
        t.command("--quit")
        check("It ends", t.exited(), 0)
        t.command("--delete-practice")
        check("Deleting works without the keyboard", lines(t), None)

    # Where it stops, and that no line is lost or goes where it shouldn't.
    for title, change in [
        ("a password", lambda t: becomes(t, 8)),
        ("the lock screen", lambda t: t.lock()),
        ("the letters", lambda t: t.click("handwriting")),
        ("a hidden keyboard", lambda t: t.command("--hide")),
        ("handwriting turned off", turned_off),
    ]:
        with app(config=by_hand, kwin=True, panel=True, screen=(1280, 800)) as t:
            t.focus()
            practise(t)
            write(t, "the", pause=0)
            change(t)
            t.run(1.2)
            check(f"The practice ends with {title}", ("next" in t.hits() and t.shown(), len(lines(t)), t.events), (False, 1, []))
    for title, change in [
        ("another field", refocus),
        ("a field that goes", lambda t: t.send("zwp_input_method_v1", 1, t.ctx)),
        ("a reload", lambda t: t.command("--reload")),
        ("a mode change", lambda t: ((t.home / ".config/pkboard/config").write_text(by_hand + "mode = docked\n"), t.command("--reload"))),
    ]:
        with app(config=by_hand, kwin=True, panel=True, screen=(1280, 800)) as t:
            t.focus()
            practise(t)
            change(t)
            t.run(1.2)
            write(t, "hello", pause=0)
            t.click("next")
            t.run(0.6)
            t.click("next")
            t.until(lambda: len(lines(t)) == 2)
            check(f"The practice goes on after {title}", ("next" in t.hits(), len(lines(t)), t.events), (True, 2, []))
    for title, config, purpose, env in [
        ("in a password field", by_hand, 8, {}),
        ("while handwriting is off", "", 0, {}),
        ("on the login screen", by_hand, 0, {"PKBOARD_GREETER": "1"}),
    ]:
        with app(config=config, kwin=True, screen=(1280, 800), env=env) as t:
            t.focus(purpose=purpose)
            t.command("--practise")
            t.run(0.5)
            check(f"No practice {title}", ("next" in t.hits(), len(t.bus.notices)), (False, 0 if env else 1))
    # Taking ink back, and a resize in the middle of a line.
    with wide(by_hand) as t:
        t.focus()
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        for key in ("undo", "again"):
            draw(t, [(-100, 65), (60, 85)])
            t.click(key)
            t.click("next")
            t.run(0.6)
            check(f"No line is left after {key}", (lines(t), t.events), (None, []))
        write(t, "hello", pause=0)
        drag, let_go = grab(t, "mouse", "resize")
        for i in range(1, 6):
            drag(-10 * i, -10 * i)
        let_go()
        t.click("next")
        t.run(0.6)
        t.click("next")
        t.run(0.6)
        check("A resize drops the line, which would be of two sizes", (lines(t), t.events), (None, []))
        write(t, "hello", pause=0)
        t.click("next")
        t.run(0.6)
        t.click("next")
        t.until(lambda: lines(t))
        check("The practice goes on after a resize", (len(lines(t) or []), "next" in t.hits(), t.events), (1, True, []))
    # More ink than fits is not taken, and what is there stays.
    with app(config=by_hand, kwin=True, screen=(1280, 800)) as t:
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        x, y = t.pos("write")
        for _ in range(9):
            t.point(x, y)
            t.send("wl_pointer", 3, 30, 30, 272, 1)
            for i in range(1000):
                t.point(x + (i % 100) * 512, y + (i % 7) * 1024)
            release(t)
            t.run(0.1)
        t.click("next")
        t.run(1.0)
        t.click("next")
        t.until(lambda: lines(t))
        points = len((t.out / practice).read_text().split()) if lines(t) else 0
        check("A line that is full keeps its ink", (len(lines(t) or []), points >= 8000), (1, True))

    # A folder in the way is as good as a full disk.
    with app(config=by_hand, kwin=True, screen=(1280, 800), files={"handwriting-practice.tmp": None}) as t:
        t.focus()
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        write(t, "hello", pause=0)
        t.click("next")
        t.run(0.6)
        t.click("next")
        t.until(lambda: t.bus.notices)
        check("It says so if it can't save", ([title for title, _ in t.bus.notices], "a" in t.hits()), (["PKBoard couldn't save your practice"], True))

    # Every language in use at once, on a split that was moved, with the globe.
    place = "split = true\nsplit_inset = 300\nsplit_lift = 200\n"
    for title, config in [("whole", ""), ("split", place)]:
        with app(config=by_hand + config + "languages = en_US,it_IT\n", layouts=2, screen=(1920, 1080)) as t:
            t.focus()
            t.run(0.8)
            globe = "globe" in t.hits()
            t.click("handwriting")
            words = ["hello", "grazie", "world", "perché", "l'acqua", "the", "quando"]
            for word in words:
                write(t, word)
                t.report("".join(e[1] for e in t.events))
            written = "".join(e[1] for e in t.events)
            check(f"Writing English and Italian, {title}", (globe, written), (True, " ".join(words) + " "))
            t.click("abc")
            check(f"Back to the letters, {title}", "a" in t.hits(), True)

    # The layout chooses the language. Its words load in the background.
    with app(layout="it", config=swiping) as t:
        t.focus()
        t.run(0.5)
        for word in ["perche", "acqua", "buongiorno"]:
            swipe(t, word)
            t.report("".join(texts(t)))
        check("Swiping Italian on an Italian layout", texts(t), ["perché ", "acqua ", "buongiorno "])
        t.click(".")
        t.report("perché acqua buongiorno.")
        t.save()
        learned = {name: (t.out / name).exists() for name in ["learned.it.txt", "learned.txt"]}
        check("Italian words are learned apart", learned, {"learned.it.txt": True, "learned.txt": False})
        check("--forget clears Italian too", (t.command("--quit"), t.exited(), t.command("--forget")), (0, 0, 0))
        check("Nothing learned is left", sorted(p.name for p in t.out.glob("learned*")), [])
    with app(layout="it", config=swiping) as t:
        t.focus()
        t.run(0.5)
        t.type("l'")
        t.report("l'")
        t.events.clear()
        swipe(t, "acqua")
        check("A swipe joins an elided article", texts(t), ["acqua "])
    with app(layout="it", config=by_hand) as t:
        t.focus()
        t.run(0.5)
        t.click("handwriting")
        for word in ["perché", "grazie", "l'acqua", "è"]:
            write(t, word)
            t.report("".join(texts(t)))
        check("Writing Italian on an Italian layout", texts(t), ["perché ", "grazie ", "l'acqua ", "è "])
    with app(layout="us", config=swiping) as t:
        t.focus()
        swipe(t, "world")
        t.report("world ")
        t.send_map("it")
        t.run(0.6)
        swipe(t, "grazie")
        t.report("world grazie ")
        t.send_map("us")
        t.run(0.6)
        swipe(t, "world")
        check("Switching layouts switches the words", texts(t), ["world ", "grazie ", "world "])
    german = {
        "de_DE.aff": "SET UTF-8\nSFX A Y 1\nSFX A 0 en .\n",
        "de_DE.dic": "2\nschön/A\nstraße\n",
    }
    with app(layout="de", config=swiping, dictionaries=german) as t:
        t.focus()
        t.run(0.5)
        for word in ["schon", "schön", "strase"]:
            swipe(t, word)
            t.report("".join(texts(t)))
        check("Other languages use the installed dictionary", texts(t), ["schön ", "schön ", "straße "])
    with app(layout="de", config=swiping) as t:
        t.focus()
        t.run(0.6)
        swipe(t, "world")
        check("Without a dictionary there is still English", texts(t), ["world "])

    # Two languages at once, on one US layout.
    def both(t, touch=False):
        """Swipes English and Italian words."""
        t.run(0.6)
        t.events.clear()
        for word in ["world", "perche", "thanks", "buongiorno"]:
            swipe(t, word, touch)
            t.report("".join(texts(t)))
        return texts(t)

    mixed = ["world ", "perché ", "thanks ", "buongiorno "]
    ids = [f"org.kde.plasma.keyboard.{name}/mobile-qwerty" for name in ("en_US", "it_IT")]
    for title, chosen in [
        ("KDE's older setting", "[General]\nenabledLocales=en_US,it_IT\n"),
        ("KDE's newer setting", "[General]\nenabledLocales=de_DE\nenabledKeyboardLayoutIds=" + ",".join(ids) + "\n"),
    ]:
        with app(config=swiping, plasma=chosen) as t:
            t.focus()
            check(f"{title} swipes both languages", both(t), mixed)
            t.type("buongior", "".join(mixed))
            t.click(0)
            check(f"{title} suggests both languages", texts(t)[-1], "no ")
            t.report("".join(texts(t)))
            t.save()
            learned = [(t.out / name).read_text().split()[::2] for name in ("learned.txt", "learned.it.txt")]
            apart = ["world" in learned[0], "perché" in learned[0], "world" in learned[1], "perché" in learned[1]]
            check(f"{title}: words are learned in their language", apart, [True, False, False, True])
    with app(config=swiping, plasma="[General]\nenabledLocales=it_IT\n") as t:
        t.focus()
        got = both(t)
        check("English left out in KDE stays out on a US layout", [word in got for word in mixed], [False, True, False, True])
        t.choose_in_kde("[General]\nenabledLocales=\n")
        t.save()
        t.command("--show")
        t.run(0.6)
        t.events.clear()
        t.entered = False
        swipe(t, "perche")
        check("Showing the keyboard reads KDE's choice again", texts(t) != ["perché "], True)
    with app(layout="us,it", config=swiping) as t:
        t.focus()
        check("Every layout's language counts", both(t), mixed)

    # The keyboard's own menu. By name: Automatic, English, Italian.
    for touch in SOURCES:
        by = source_of(touch)
        with app(config=swiping) as t:
            t.focus()
            t.click("globe", touch=touch)
            t.click("lang:2", touch=touch)
            t.click("esc", touch=touch)
            check(f"Ticking Italian by {by}", both(t, touch), mixed)
            saved = (t.home / ".config/pkboard/config").read_text()
            check(f"The choice is saved, {by}", "languages = en_US,it_IT\n" in saved, True)
        with app(config=saved) as t:
            t.focus()
            check(f"The choice survives a restart, {by}", both(t, touch), mixed)
            t.click("globe", hold=0.65, touch=touch)
            t.click("lang:0", touch=touch)
            t.click("esc", touch=touch)
            t.report("")
            t.events.clear()
            swipe(t, "perche", touch)
            saved = "languages = auto\n" in (t.home / ".config/pkboard/config").read_text()
            check(f"Automatic goes back, {by}", (saved, texts(t) != ["perché "]), (True, True))
    with app() as t:
        t.focus()
        t.click("globe")
        t.click("a")
        t.click("a")
        check("A press outside only closes the language menu", t.events, [("text", "a")])
    with app(env={"PKBOARD_GREETER": "1"}) as t:
        t.focus()
        t.pos("space")
        check("No globe on the login screen", "globe" in t.hits(), False)

    with app(screen=(1280, 800), panel=True) as t:
        t.focus()
        t.pos("globe")
        t.click("globe")
        t.lock()
        locked = t.hits()
        check("No globe or menu on the lock screen", [name in locked for name in ("space", "globe", "lang:0")], [True, False, False])
        t.click("a")
        check("The lock screen's first key counts", t.events, [("text", "a")])
        t.lock(False)
        check("The globe is back after unlocking", "globe" in t.hits(), True)

    # The menu shows what is chosen, whatever changes it.
    german = {f"de_{region}.{end}": text for region in ("DE", "AT") for end, text in [("aff", "SET UTF-8\n"), ("dic", "2\nschön\nstraße\n")]}

    def languages_of(t):
        text = (t.home / ".config/pkboard/config").read_text()
        return next((line.split(" = ")[1] for line in text.splitlines() if line.startswith("languages")), "auto")

    def ticked(t, *cells):
        """Whether each cell of the menu is filled as the active Automatic was."""

        def pixel(name):
            x, y = (v // 256 for v in t.pos(name))
            _, _, stride, data = t.image
            at = y * stride + (x - 55) * 4
            return data[at : at + 4]

        return [pixel(cell) == accent for cell in cells]

    with app(plasma="[General]\nenabledLocales=en_US,it_IT\n") as t:
        t.focus()
        t.run(0.4)
        t.click("globe")
        t.point(5 * 256, 5 * 256)
        t.run(0.2)
        x, y = (v // 256 for v in t.pos("lang:0"))
        accent = t.image[3][y * t.image[2] + (x - 55) * 4 :][:4]
        check("Automatic is ticked, not what it found", ticked(t, "lang:0", "lang:1", "lang:2"), [True, False, False])
        t.click("lang:2")
        t.run(0.3)
        chosen = [languages_of(t)]
        check("A tap on a language in use ticks all of them", ticked(t, "lang:0", "lang:1", "lang:2"), [False, True, True])
        for cell in ("lang:2", "lang:1"):
            t.click(cell)
            t.run(0.3)
            chosen.append(languages_of(t))
        check("Then taps untick, the last one to Automatic", chosen, ["en_US,it_IT", "en_US", "auto"])
        check("Automatic is ticked again", ticked(t, "lang:0", "lang:1", "lang:2"), [True, False, False])

    with app() as t:
        t.focus()
        t.click("globe")
        t.focus(purpose=3)
        t.run(0.2)
        t.click("5")
        check("A number field closes the menu", t.events, [("text", "5")])

    # By name: Automatic, English, German, Italian.
    with app(layouts=1, dictionaries=german) as t:
        t.focus()
        t.click("globe")
        t.choose_in_kde("[General]\nenabledLocales=it_IT\n")
        t.run(0.5)
        t.click("lang:2")
        t.run(0.3)
        check("An open menu follows KDE's page", languages_of(t), "it_IT,de_DE")

    with app(layout="de", config=swiping, layouts=1, dictionaries=german, plasma="[General]\nenabledLocales=de_DE\n") as t:
        t.focus()
        t.run(0.6)
        swipe(t, "schon")
        t.report("schön ")
        t.click(".")
        t.report("schön.")
        t.choose_in_kde("[General]\nenabledLocales=de_AT\n")
        t.run(0.6)
        swipe(t, "strase")
        t.report("schön.straße ")
        t.click(".")
        t.report("schön.straße.")
        check("Both regions' words are swiped", [text.strip() for text in texts(t) if len(text) > 2], ["schön", "straße"])
        check("Another region keeps what was learned", t.save().get("learned.de.txt"), ["schön 1", "straße 1"])

    # A dictionary without words.
    with app(config="languages = de_DE,it_IT\n", dictionaries={"de_DE.aff": "", "de_DE.dic": ""}) as t:
        t.focus()
        t.run(0.4)
        log = (t.home / "status").read_text()
        check("The log names a language without words", "no words for German" in log, True)
        t.click("globe")
        t.run(0.1)
        check("The menu leaves it out", "lang:2" in t.hits() and "lang:3" not in t.hits(), True)

    # The menu on a split, as wide as the screen and mostly see-through.
    def inside(cells, x, y, w, h):
        return all(x < cx < x + w and y < cy < y + h for cx, cy in cells)

    for inset, lift in [(0, 0), (300, 400), (449, 737)]:
        place = f"split_inset = {inset}\nsplit_lift = {lift}\n"
        for touch in SOURCES:
            by = f"{inset} in and {lift} up, " + source_of(touch)
            with app(config=split + place, screen=(1920, 1080)) as t:
                t.focus()
                t.pos("globe")
                halves = [*t.region]
                t.click("globe", hold=0.65, touch=touch)
                cells = [at for name, at in t.hits().items() if name.startswith("lang:")]
                opened = (len(cells), t.region[:2] == halves, len(t.region))
                check(f"The language menu on the split, {by}", opened, (3, True, 3))
                x, y, w, h = t.region[-1]
                check(f"All of it takes presses, {by}", inside(cells, x, y, w, h), True)
                check(f"It is on the screen, {by}", x >= 0 and y >= 0 and x + w <= 1920 and y + h <= 343, True)
                t.click("lang:2", touch=touch)
                t.run(0.3)
                check(f"It ticks, {by}", (languages_of(t), len(t.region)), ("en_US,it_IT", 3))
                t.focus(purpose=3)
                t.run(0.3)
                check(f"A number field closes it, {by}", "lang:0" in t.hits(), False)
                t.click("5", touch=touch)
                t.focus()
                t.run(0.3)
                check(f"The halves are back without it, {by}", (t.events, t.region, t.margin), ([("text", "5")], halves, (0, 0, lift, 0)))
    with app(config="mode = docked\nsplit = true\n", screen=(1920, 1080), panel=True, hidden=True, kwin=True) as t:
        t.focus()
        t.until(t.shown)
        t.click("globe", hold=0.65, touch=True)
        cells = [at for name, at in t.hits().items() if name.startswith("lang:")]
        check("The language menu on the docked split", (len(cells), inside(cells, 0, 0, *t.image[:2]), t.region), (3, True, None))
        t.click("lang:2", touch=True)
        t.run(0.3)
        check("It ticks on the docked split", languages_of(t), "en_US,it_IT")
        t.click("?123", touch=True)
        t.click("?123", touch=True)
        t.run(0.3)
        check("The first press outside closes it, the second counts", ("lang:0" in t.hits(), "abc" in t.hits()), (False, True))

    # KDE switches the layout; the letters follow.
    with app(layout="us,de", layouts=2) as t:
        t.focus()
        t.run(0.3)
        before = "y" in t.hits() and t.pos("y")
        for touch in [False, True]:
            t.click("globe", touch=touch)
            t.run(0.3)
        t.click("globe")
        t.run(0.3)
        check("A tap on the globe asks KDE for the next layout", t.bus.calls.count("switchToNextLayout"), 3)
        check("The letters follow the layout", (t.pos("z"), t.events), (before, []))
        # KDE's list of layouts changed: its first one is in use again.
        t.bus.group = 0
        t.bus.signal("/Layouts", "org.kde.KeyboardLayouts", "layoutListChanged")
        t.run(0.3)
        check("The letters follow a new list of layouts", t.pos("y"), before)
        t.click("globe", hold=0.65)
        check("Holding the globe opens the menu", "lang:0" in t.hits(), True)
    with app(config=swiping, layouts=1) as t:
        t.focus()
        t.choose_in_kde("[General]\nenabledLocales=en_US,it_IT\n")
        check("A change on KDE's page counts at once", both(t), mixed)

    # Words the user adds from the strip. "add" is the slot that offers it.
    def personal(t):
        path = t.out / "personal.txt"
        return path.read_text() if path.exists() else None

    def offered(t):
        return "add" in t.hits()

    for touch in SOURCES:
        by = source_of(touch)
        with app() as t:
            t.focus("ask ")
            for typed in ["Z", "Zo", "Zor", "Zorp", "Zorpi"]:
                t.click(typed[-1].lower(), right=typed == "Z")
                t.report("ask " + typed)
            check(f"An unknown word is offered, and nothing kept yet, {by}", (offered(t), personal(t)), (True, None))
            t.events.clear()
            t.click("add", touch=touch)
            t.report("ask Zorpi ")
            check(f"A tap keeps the word and adds it, {by}", (t.events, personal(t)), ([("text", " ")], "Zorpi\n"))
            check(f"The list is private, {by}", (t.out / "personal.txt").stat().st_mode & 0o777, 0o600)
            t.events.clear()
            t.type("zorpi", "ask Zorpi ")
            check(f"It is no longer offered, {by}", offered(t), False)
            t.events.clear()
            for left in ["zorp", "zor"]:
                t.click("bk")
                t.report("ask Zorpi " + left)
            t.click(0, touch=touch)
            check(f"It completes like any word, {by}", t.events[-1], ("text", "Zorpi "))
            t.report("ask Zorpi Zorpi ")
            t.type("yes ", "ask Zorpi Zorpi ")
            # Hold it in the strip to take it out again. Letting go, or a
            # press where it was held, removes nothing.
            t.type("zor", "ask Zorpi Zorpi yes ")
            t.events.clear()
            t.click(0, hold=0.65, touch=touch)
            check(f"Holding it asks, and types nothing, {by}", ("word:1" in t.hits(), t.events), (True, []))
            t.click(0, touch=touch)
            t.run(0.1)
            check(f"Elsewhere is no, {by}", ("word:1" in t.hits(), t.events, personal(t)), (False, [], "Zorpi\n"))
            t.click(0, hold=0.65, touch=touch)
            t.click("word:0", touch=touch)
            check(f"Keep keeps it, {by}", ("word:1" in t.hits(), personal(t)), (False, "Zorpi\n"))
            if touch:
                t.click(0, hold=0.65, touch=True)
            else:
                t.click(0, right=True)
            t.click("word:1", touch=touch)
            t.run(0.1)
            check(f"Remove removes it, {by}", ("word:1" in t.hits(), personal(t)), (False, ""))
            learned = t.save()
            check(f"And what was learned of it, {by}", "Zorpi" in str(learned), False)

    with app(config=swiping) as t:
        t.focus("ask ")
        t.type("zorpi", "ask ")
        t.click("add")
        t.report("ask zorpi ")
        t.events.clear()
        swipe(t, "zorpi")
        check("An added word can be swiped", texts(t), ["zorpi "])
        t.report("ask zorpi zorpi ")
        t.click(".")
        t.report("ask zorpi zorpi.")
        check("Its use is learned", "zorpi 2" in t.save().get("learned.txt", []), True)
        # Edited by hand while the keyboard was hidden.
        (t.out / "personal.txt").write_text("# mine\nzorpi\nquuxy")
        t.command("--forget")
        t.command("--show")
        t.run(0.4)
        t.entered = False
        t.events.clear()
        t.focus()
        t.type("quu")
        t.click(0)
        check("A word added by hand counts", t.events[-1], ("text", "xy "))
        t.run(0.1)
        check("Forgetting what was learned keeps your words", personal(t), "# mine\nzorpi\nquuxy")

    # Where a language's word counts, and where a password could be.
    with app() as t:
        t.focus()
        t.type("zorp")
        check("A field that shows its text gets the offer", offered(t), True)
        t.click("numpad")
        check("Not the number pad's only slot", offered(t), False)
        t.click("numpad")
        t.click("add")
        check("At a sentence start the capital isn't kept", personal(t), "zorp\n")
    for title, setup in [("a password field", {"purpose": 8}), ("a field that never shows its text", {"purpose": 0})]:
        with app() as t:
            t.focus(**setup)
            for i, letter in enumerate("zorp"):
                t.click(letter)
                if setup["purpose"]:
                    t.report("zorp"[: i + 1])
            check(f"Nothing is offered in {title}", offered(t), False)
    for off in ["suggestions", "learning"]:
        with app(config=f"{off} = false\n") as t:
            t.focus()
            t.type("zorp")
            check(f"Nothing is offered with {off} off", offered(t), False)
    with app(env={"PKBOARD_GREETER": "1"}) as t:
        t.focus()
        t.type("zorp")
        check("Nothing is offered on the login screen", (offered(t), personal(t)), (False, None))
    # A folder can't be read as a file, and trying is logged.
    tried = []
    for env in [{}, {"PKBOARD_GREETER": "1"}]:
        with app(env=env, files={"personal.txt": None}) as t:
            t.focus()
            tried.append("could not read your own words" in (t.home / "status").read_text())
    check("The login screen doesn't read the user's words", tried, [True, False])
    with app() as t:
        t.focus()
        t.type_late("zorpi")
        check("A field that reports a key late gets the offer", offered(t), True)
    # A terminal may report what is on its prompt, but not a password: sudo
    # doesn't show it.
    with app() as t:
        t.focus("password: ")
        for letter in "zorp":
            t.click(letter)
            t.report("password: ")
        check("Nor what the field doesn't show", offered(t), False)
    # Ordinary words are unknown too, until their last letter.
    with app() as t:
        t.focus()
        shown, text = [], ""
        for word in "i think we should probably meet tomorrow because the weather looks better".split():
            for typed in [word[: i + 1] for i in range(len(word))] + [word + " "]:
                t.click(typed[-1])
                t.report(text + typed)
                if offered(t):
                    shown.append(typed)
            text += word + " "
        check("Nothing is offered while writing what is known", shown, [])
    # "tomo" can still become "tomorrow", until a space ends it.
    for touch in [False, True]:
        by = "touch" if touch else "mouse"
        with app() as t:
            t.focus("ask ")
            t.type("tomo", "ask ")
            begun = offered(t)
            t.type(" ", "ask tomo")
            t.events.clear()
            check(f"A word that begins another is offered once it is finished, {by}", (begun, offered(t)), (False, True))
            t.click("add", touch=touch)
            check(f"... and added without typing more, {by}", (t.events, personal(t), offered(t)), ([], "tomo\n", False))
    # The best completion's place stays its own, and a typo's is another.
    with app() as t:
        t.focus("ask ")
        t.type("weath", "ask ")
        best = t.pos(0)
        t.type("w", "ask weath")
        t.point(*best)
        t.press_again()
        left, _ = t.pos("add")
        check("The offer is far from the best completion", (offered(t), personal(t), left - best[0] > 100 * 256), (True, None, True))
    places = []
    for learning in ["true", "false"]:
        with app(config=f"learning = {learning}\n", files={"personal.txt": "zorpone\nzorpo\n"}) as t:
            private = (t.out / "personal.txt").stat().st_mode & 0o777
            t.focus("ask ")
            t.click("z", right=True)
            t.report("ask Z")
            t.type("orpo", "ask Z")
            places.append((offered(t), t.pos(0)))
    check("The list is private from the start", private, 0o600)
    check("An offer moves no other word", (places[0][0], places[1][0], places[0][1] == places[1][1]), (True, False, True))
    with app(copied="something") as t:
        t.focus("ask ")
        t.type("zorp", "ask ")
        t.run(0.3)
        t.click("add")
        check("A word can be added next to the paste chip", personal(t), "zorp\n")
    with app() as t:
        t.focus("ask world", pos=4)
        for typed in ["z", "zo", "zor", "zorp"]:
            t.click(typed[-1])
            t.report(f"ask {typed}world", pos=4 + len(typed))
        check("Nothing is offered right before other letters", offered(t), False)
        t.focus("ask  world", pos=4)
        for typed in ["z", "zo", "zor", "zorp"]:
            t.click(typed[-1])
            t.report(f"ask {typed} world", pos=4 + len(typed))
        check("But before a space", offered(t), True)
    # A line that can't be read costs neither itself nor the others.
    with app() as t:
        path = t.out / "personal.txt"
        path.write_bytes(b"zanziba\nNicol\xf2\n")
        t.save()
        t.command("--show")
        t.run(0.4)
        t.entered = False
        t.focus("ask ")
        t.type("zanzib", "ask ")
        t.click(0)
        completed = t.events[-1]
        t.report("ask zanziba ")
        t.type("zorp", "ask zanziba ")
        t.click("add")
        check("A line in another encoding is kept", (completed, path.read_bytes()), (("text", "a "), b"zanziba\nNicol\xf2\nzorp\n"))
    # Taken out of what was learned in every language, in use or not. Only by
    # a press and release on Remove, and not if the question was gone.
    old = {"personal.txt": "zorpone\n", "learned.de.txt": "zorpone 4\nhaus 2\n", "learned_next.de.txt": "zorpone haus 2\n"}
    with app(files=old) as t:
        t.focus("ask ")
        t.type("zorp", "ask ")
        t.events.clear()
        hold(t, 0)
        t.point(*t.pos("space"))
        release(t)
        check("Letting go elsewhere takes no word", t.events, [])
        t.click(0, hold=0.65)
        asked = "word:1" in t.hits()
        t.command("--hide")
        t.command("--show")
        t.run(0.4)
        check("The question doesn't outlast the keyboard", (asked, "word:1" in t.hits()), (True, False))
        t.entered = False
        t.focus("ask ")
        t.type("zorp", "ask ")
        t.click(0, right=True)
        # What the mouse has pressed there isn't let go by a pen.
        hold(t, "word:1")
        t.pen_move(*t.pos("a"))
        release(t)
        t.pen_away()
        t.run(0.1)
        check("A pen nearby removes no word", personal(t), old["personal.txt"])
        if "word:1" not in t.hits():
            t.click(0, right=True)
        t.click("word:1")
        t.run(0.1)
        left = [(t.out / name).read_text() for name in old]
        check("Removing a word forgets it in every language", left, ["", "haus 2\n", ""])
    with app() as t:
        t.focus("see pkboard.")
        t.type("zorp", "see pkboard.")
        check("Nor the end of an address", offered(t), False)

    # Purpose 8 is a password.
    for purpose, kept in [(8, False), (0, True)]:
        with app() as t:
            t.focus(purpose=purpose)
            t.click("emoji")
            # The grid is one hit; its middle can fall between two cells.
            x, y = t.pos("key")
            t.point(x - 20 * 256, y - 20 * 256)
            t.press_again()
            t.save()
            recent = t.out / "emoji-recent.txt"
            check(
                f"Emoji in the recents, purpose {purpose}",
                ([kind for kind, *_ in t.events], recent.exists() and recent.read_text() != ""),
                (["text"], kept),
            )

    # KWin starts the keyboard again after a crash only: that is what a
    # rejected one has to look like. An ordinary end is none.
    for title, last, ended in [
        ("a protocol error", lambda t: t.send(1, 0, 1, 0, "invalid"), -signal.SIGABRT),
        ("a protocol error and a closed connection", lambda t: (t.send(1, 0, 1, 0, "invalid"), t.socket.shutdown(socket.SHUT_RDWR)), -signal.SIGABRT),
        ("a closed connection", lambda t: t.socket.shutdown(socket.SHUT_RDWR), 0),
    ]:
        with app() as t:
            t.focus()
            t.type("hello ")
            t.report("hello ")
            last(t)
            check(f"The keyboard ends after {title}", t.exited(), ended)
            check(f"... with its words saved, {title}", (t.out / "learned.txt").exists() and "hello 1" in (t.out / "learned.txt").read_text(), True)
            check(f"... and its socket gone, {title}", (t.home / "pkboard.sock").exists(), False)

    with app() as t:
        t.focus()
        t.type("hello ")
        t.save()
        learned = t.out / "learned.txt"
        check("Learned words are private", learned.stat().st_mode & 0o777, 0o600)
        with socket.socket(socket.AF_UNIX) as idle:
            idle.connect(str(t.home / "pkboard.sock"))
            quit_status = t.command("--quit")
            check("An idle client doesn't block --quit", (quit_status, t.exited()), (0, 0))
        check("Quitting removes the socket", (t.home / "pkboard.sock").exists(), False)
        check("--forget when not running", (t.command("--forget"), learned.exists()), (0, False))

    with app() as t:
        t.focus()
        t.type("hello ")
        t.save()
        t.command("--forget")
        t.run(0.3)
        learned = t.out / "learned.txt"
        check("--forget while running", learned.exists() and learned.read_text().strip() != "", False)

    # NebulaKeys, as the program was called before, is running and has saved
    # things. The new name takes over when it starts.
    for title, obeys, env in [("running", True, {}), ("stuck", False, {}), ("on the login screen", True, {"PKBOARD_GREETER": "1"})]:
        told = []
        listener = socket.socket(socket.AF_UNIX)

        def answer():
            """The old program: it ends when it is told to, or goes on."""
            while True:
                try:
                    client, _ = listener.accept()
                except OSError:
                    return
                with client:
                    told.append(client.recv(32))
                if obeys and told[-1]:
                    listener.close()

        def leave(home):
            """Its settings, themes and words, where it kept them."""
            for place in [".config", ".local/share"]:
                (home / place / "pkboard").rename(home / place / "nebulakeys")
            # The installer has put the word lists there already.
            (home / ".local/share/pkboard").mkdir()
            for name in ["words.txt", "next.bin"]:
                shutil.copyfile(Path(data) / name, home / ".local/share/pkboard" / name)
            listener.bind(str(home / "nebulakeys.sock"))
            listener.listen()
            threading.Thread(target=answer, daemon=True).start()

        with app(config="theme = light\n", files={"learned.txt": "hello 3\n", "personal.txt": "zorp\n"}, env=env, before=leave) as t:
            old, new = t.home / ".local/share/nebulakeys", t.out
            settings = [t.home / f".config/{name}/config" for name in ["nebulakeys", "pkboard"]]
            if obeys and not env:
                check("The old program is told to quit", told[0], b"quit\n")
                check("Its folders are gone", (old.exists(), settings[0].parent.exists()), (False, False))
                check("Its settings are the new one's", "theme = light\n" in settings[1].read_text(), True)
                check("... and its words", (new / "personal.txt").read_text(), "zorp\n")
                t.focus()
                t.type("hello ")
                t.report("hello ")
                t.save()
                check("... which are in use", "hello 4" in (new / "learned.txt").read_text(), True)
                t.command("--quit")
                old.mkdir()
                (old / "learned.txt").write_text("hello 9\n")
                check("--forget leaves no old copy", (t.command("--forget"), (old / "learned.txt").exists(), (new / "learned.txt").exists()), (0, False, False))
            else:
                check(f"Nothing is moved, {title}", (settings[0].exists(), (old / "learned.txt").read_text()), (True, "hello 3\n"))
                check(f"... and the old program is told, {title}", any(told), not env)
        listener.close()

    # Voice typing: off unless asked for. The engine of these tests takes lines
    # of text for sound, a letter per sample, and a stand-in for the recorder
    # plays what the test puts in a file.
    aloud = "voice = true\nvoice_engine = scripted\nlanguages = en it\n"
    packed = bytes.fromhex("1f8b0800000000000203f3cb2f51282e484d4dced0e30200f565215f0c000000")
    recorder = f"""#!{sys.executable}
import math, os, struct, sys, time
from pathlib import Path
if "--help" in sys.argv:
    print("--raw")
    sys.exit()
home = Path(os.environ["HOME"])
how = (home / "microphone").read_text() if (home / "microphone").exists() else ""
with open(home / "recorders", "a") as log:
    log.write(f"{{os.getpid()}}\\n")
if how == "none":
    sys.exit(1)
while how == "hangs":
    time.sleep(0.05)
(home / "said").touch()
(home / "loud").touch()
(home / "pitch").touch()
at = 0
done = len((home / "said").read_text())
while True:
    said = (home / "said").read_text()
    letters = said[done:].encode("utf-16-le")
    done = len(said)
    # Letters are positive: the recogniser skips the rest.
    loud = 0 if how == "muted" else int((home / "loud").read_text() or 6000)
    turn = 2 * math.pi * int((home / "pitch").read_text() or 440) / 16000
    tone = [-round(loud * (0.5 + 0.5 * math.sin(turn * (at + i)))) for i in range(640)]
    at += 640
    sys.stdout.buffer.write(letters + struct.pack("<640h", *tone))
    sys.stdout.buffer.flush()
    time.sleep(0.04)
"""
    curl = f"""#!{sys.executable}
import os, sys, time
from pathlib import Path
home = Path(os.environ["HOME"])
with open(home / "downloads", "a") as log:
    log.write(" ".join(sys.argv[1:]) + "\\n")
with open(home / "curls", "a") as log:
    log.write(f"{{os.getpid()}}\\n")
net = (home / "net").read_text() if (home / "net").exists() else ""
data = bytes.fromhex("{packed.hex()}")
start = int(sys.argv[sys.argv.index("--continue-at") + 1])
if net == "offline":
    sys.exit(6)
if net == "wrong":
    data = bytes(len(data))
if net == "breaks":
    data = data[:start + 10]
sys.stdout.buffer.write(data[start:])
sys.stdout.buffer.flush()
while net == "slow" and (home / "net").read_text() == "slow":
    time.sleep(0.05)
sys.exit(56 if net == "breaks" else 0)
"""

    ready = "Voice typing is ready: tap the microphone"

    def speaker(net="", microphone="", there=True):
        """What a home needs to speak in: is the engine's file `there`?"""

        def prepare(home):
            for name, script in [("pw-record", recorder), ("curl", curl)]:
                (home / "bin" / name).write_text(script)
                (home / "bin" / name).chmod(0o755)
            (home / "net").write_text(net)
            (home / "microphone").write_text(microphone)
            if there:
                folder = home / ".local/share/pkboard/voice/scripted"
                folder.mkdir(parents=True)
                (folder / "scripted.txt").write_text("Not speech.\n")

        return prepare

    def spoken(config="", prepare=None, **kw):
        return app(config=aloud + config, env={"PKBOARD_TEST_VOICE": "1"}, before=prepare or speaker(), **kw)

    def speak(t, *lines):
        with open(t.home / "said", "a") as said:
            said.write("".join(line + "\n" for line in lines))

    def strip(t):
        """What the strip says about it."""
        found = [name[6:].replace("_", " ") for name in t.hits() if name.startswith("strip:")]
        return found[0] if found else None

    def strip_says(t, text):
        t.until(lambda: strip(t) == text)
        return strip(t)

    def lines_of(t, name):
        path = t.home / name
        return path.read_text().splitlines() if path.exists() else []

    def runs(pid):
        try:
            return Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[0] != "Z"
        except OSError:
            return False

    def recording(t):
        """Whether a recorder that was started still runs."""
        return any(runs(pid) for pid in lines_of(t, "recorders"))

    def worker(t):
        """The process that listens."""
        children = Path(f"/proc/{t.process.pid}/task/{t.process.pid}/children").read_text().split()
        return next(int(pid) for pid in children if "--voice-worker" in Path(f"/proc/{pid}/cmdline").read_text())

    def listen(t, text="oh "):
        """Focus a field and wait until the keyboard listens."""
        t.focus(text)
        t.click("voice")
        strip_says(t, "Speak now")

    def silent(t):
        t.until(lambda: not recording(t))
        return not recording(t)

    with app(before=speaker(there=False), env={"PKBOARD_TEST_VOICE": "1"}) as t:
        t.focus()
        t.command("--voice")
        t.run(0.5)
        check("No voice typing by default: no key, no download, no microphone", ("voice" in t.hits(), lines_of(t, "downloads"), lines_of(t, "recorders")), (False, [], []))

    for touch in SOURCES:
        source = source_of(touch)
        with spoken() as t:
            t.focus("oh ")
            t.run(0.2)
            check(f"The microphone is off until it is tapped, {source}", lines_of(t, "recorders"), [])
            t.click("voice", touch=touch)
            check(f"A tap on the microphone listens, {source}", strip_says(t, "Speak now"), "Speak now")
            speak(t, "soon hello wor")
            check(f"The strip shows what is being said, {source}", strip_says(t, "hello wor"), "hello wor")
            check(f"... which isn't typed yet, {source}", t.events, [])
            speak(t, "final Hello world.")
            t.until(lambda: t.events)
            check(f"What was said is typed, {source}", t.events, [("text", "hello world. ")])
            t.report("oh hello world. ")
            speak(t, "later How are you?")
            t.run(0.3)
            t.click("voice", touch=touch)
            t.until(lambda: len(t.events) > 1)
            check(f"Another tap types the rest, {source}", t.events[1:], [("text", "How are you? ")])
            check(f"... and turns the microphone off, {source}", (silent(t), strip_says(t, None)), (True, None))
            t.report("oh hello world. How are you? ")
            t.events.clear()
            t.click("bk", touch=touch)
            check(f"Backspace takes back what was said last, {source}", t.events, [("key", 14, 1), ("key", 14, 0)] * 13)
            learned = t.save()
            check(f"Nothing is learned from speech, {source}", [name for name in ["learned.txt", "learned_next.txt", "learned_phrases.txt"] if learned.get(name)], [])
            check(f"Its helpers are gone, {source}", t.zombies(), 0)

    # The rows change while a key is down: what it does later must not look for
    # it in the new ones.
    def tapped_meanwhile(key):
        def tap(t):
            """With another finger."""
            t.send("wl_touch", 0, 53, 54, t.ids["wl_surface"], 3, *t.pos(key))
            t.send("wl_touch", 3)
            t.send("wl_touch", 1, 54, 71, 3)
            t.send("wl_touch", 3)

        return tap

    def reloads(config):
        def reload(t):
            (t.home / ".config/pkboard/config").write_text(by_hand + config)
            t.command("--reload")

        return reload

    rows_change = [
        ("the practice opens", lambda t: t.command("--practise"), SOURCES),
        ("the field becomes a password", lambda t: becomes(t, 8), SOURCES),
        ("the field becomes a number", lambda t: becomes(t, 2), SOURCES),
        ("the settings change", reloads("function_row = false\nmode = docked\n"), SOURCES),
        ("another finger opens the number pad", tapped_meanwhile("numpad"), [True]),
        ("another finger opens the emoji", tapped_meanwhile("emoji"), [True]),
        ("another finger opens the writing area", tapped_meanwhile("handwriting"), [True]),
    ]
    for shape in ("", "split = true\n"):
        for title, change, sources in rows_change:
            with app(config=by_hand + shape, kwin=True, screen=(1280, 800)) as t:
                went = []
                for touch in sources:
                    for key in ("space", "shift", "bk"):
                        reloads(shape)(t)
                        t.focus("some words ")
                        t.until(lambda: key in t.hits() and "next" not in t.hits())
                        hold(t, key, touch)
                        change(t)
                        # For a long press, and for some repeats.
                        t.run(0.9)
                        t.events.clear()
                        opened = "next" in t.hits()
                        t.run(0.2)
                        if opened and t.events:
                            went.append((key, touch, t.events[:]))
                        release(t, touch)
                        if opened:
                            if t.events:
                                went.append((key, touch, t.events[:]))
                            t.click("stop")
                        if t.process.poll() is not None:
                            went.append((key, touch, "crashed"))
                        for pane in ("numpad", "abc", "handwriting"):
                            if "a" not in t.hits() and pane in t.hits():
                                t.click(pane)
                check(f"A key is held while {title}{', split' if shape else ''}", went, [])

    for touch in SOURCES:
        with app(config=by_hand, kwin=True, screen=(1280, 800)) as t:
            t.focus()
            t.command("--practise")
            t.until(lambda: "next" in t.hits())
            hold(t, "write", touch)
            reloads("handwriting = false\n")(t)
            t.run(0.9)
            release(t, touch)
            t.events.clear()
            t.click("a")
            check(f"The practice closes under a held {source_of(touch)}", t.events, [("text", "a")])

    # The practice of a handwriting and the microphone keep out of each other's way.
    with spoken("handwriting = true\n", screen=(1280, 800)) as t:
        listen(t)
        t.until(lambda: t.pieces)
        speak(t, "soon secret", "later secret")
        strip_says(t, "secret")
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        speak(t, "final More secrets.")
        quiet = silent(t)
        t.run(0.5)
        check("Practising ends listening, and nothing that was said comes out", (quiet, t.events, lines(t)), (True, [], None))
        check("... nor are there waves or a message behind it", (list(t.pieces), strip(t), "voice" in t.hits()), ([], None, False))
        started = len(lines_of(t, "recorders"))
        t.command("--voice")
        t.run(0.5)
        t.click("stop")
        t.until(lambda: "voice" in t.hits())
        check("Closing it at once doesn't blame the text field", strip(t), None)
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        t.command("--voice")
        t.run(0.5)
        check("--voice does nothing in the practice", ("next" in t.hits(), len(lines_of(t, "recorders")), strip(t)), (True, started, None))
        write(t, "hello", pause=0)
        t.click("next")
        t.run(0.6)
        t.click("next")
        t.until(lambda: lines(t))
        check("The practice itself goes on", (lines(t), t.events), (["the quick brown fox jumps"], []))
        t.click("stop")
        t.until(lambda: "voice" in t.hits())
        t.click("voice")
        check("Afterwards the microphone listens again", strip_says(t, "Speak now"), "Speak now")
        speak(t, "final Hello.")
        t.until(lambda: t.events)
        check("... and types", t.events, [("text", "hello. ")])
    with spoken("handwriting = true\n", prepare=speaker("slow", there=False)) as t:
        t.focus("oh ")
        t.command("--practise")
        t.until(lambda: "next" in t.hits() and lines_of(t, "downloads"))
        during = (strip(t), "prompt" in t.hits())
        (t.home / "net").write_text("")
        t.until(lambda: (t.out / "voice/scripted/scripted.txt").exists())
        t.run(0.3)
        check("A download goes on behind the practice, without a word", (during, strip(t), "next" in t.hits()), ((None, True), None, True))
        t.click("stop")
        check("... and says that it is done afterwards", strip_says(t, ready), ready)
    with spoken("handwriting = true\n", layouts=2, screen=(1280, 800)) as t:
        t.focus("oh ")
        t.command("--practise")
        t.until(lambda: "next" in t.hits())
        t.bus.lock(True)
        t.until(lambda: "next" not in t.hits())
        t.command("--practise")
        t.run(0.5)
        check("No practice on a locked screen that KWin shows no keyboard on", "next" in t.hits(), False)
        t.bus.lock(False)
        t.run(0.3)
        t.command("--practise")
        check("It opens again after that", t.until(lambda: "next" in t.hits()) or "next" in t.hits(), True)

    def emoji(home):
        speaker()(home)
        (home / ".local/share/pkboard/emoji").symlink_to(Path(__file__).resolve().parent.parent / "assets/emoji")

    # Keys come after what was said before them, and typing never stops it.
    with spoken() as t:
        listen(t)
        t.type("ab", pre="oh ")
        check("Keys are typed at once while nothing is being said", [e[1] for e in t.events], ["a", "b"])
        t.click("space")
        t.report("oh ab ")
        t.events.clear()
        speak(t, "soon one two", "later one two three")
        strip_says(t, "one two")
        for key in [".", "enter"]:
            t.click(key)
        t.until(lambda: len(t.events) > 3)
        check("Keys wait for what was said before them", t.events, [("text", "one two three "), ("delete", -1, 1), ("text", "."), ("key", 28, 1), ("key", 28, 0)])
        t.events.clear()
        check("... and it goes on listening", strip_says(t, "Speak now"), "Speak now")
        t.report("")
        speak(t, "soon and")
        strip_says(t, "and")
        speak(t, "panic secret words")
        t.until(lambda: strip(t) and "stopped" in strip(t))
        check("A crash of the recogniser is told", strip(t), "Voice typing stopped by itself. Tap to try again.")
        check("... and what the strip showed is typed", t.events, [("text", "and ")])
        log = (t.home / "status").read_text()
        check("Nothing that was said is in the log", ("crashed at" in log, "secret" in log, "one two" in log), (True, False, False))
        t.report("and ")
        t.events.clear()
        t.click("c")
        check("The keyboard goes on", (t.events, strip(t)), ([("text", "c")], None))
        listen(t, "")
        speak(t, "final Again.")
        t.until(lambda: t.events[1:])
        check("... and so does voice typing", t.events[1:], [("text", "Again. ")])

    # Where nobody may listen, and what was said for a field that is gone.
    with spoken(layouts=2, panel=True, screen=(1280, 800)) as t:
        t.focus("oh ")
        offered = "voice" in t.hits()
        t.focus("", purpose=8)
        hidden = "voice" not in t.hits()
        t.command("--voice")
        t.run(0.3)
        check("No voice typing in a password field", (offered, hidden, lines_of(t, "recorders")), (True, True, []))
        t.focus("oh ")
        t.lock()
        check("... nor on the lock screen", ("voice" in t.hits(), t.command("--voice"), lines_of(t, "recorders")), (False, 0, []))

    stopped = "Voice typing stopped: the text field changed"
    gone = [
        ("another field", refocus, True, stopped),
        ("a field that goes", lambda t: t.send("zwp_input_method_v1", 1, t.ctx), True, stopped),
        ("a field that its app resets", lambda t: t.send(t.ctx, 1), True, stopped),
        ("a field that becomes a password", lambda t: becomes(t, 8), True, None),
        ("one that is a password for a moment", shows_and_hides_password, True, stopped),
        ("a locked screen", locks, True, None),
        ("a locked screen, without a field", locks, False, None),
    ]
    for title, change, field, told in gone:
        with spoken(layouts=2, screen=(1280, 800)) as t:
            if field:
                t.focus("oh ")
            t.click("voice")
            strip_says(t, "Speak now")
            speak(t, "soon secret", "later secret")
            strip_says(t, "secret")
            press_now(t, "a")
            change(t)
            t.events.clear()
            t.run(1)
            check(f"Nothing that was said comes out in {title}", (t.events, strip(t), silent(t)), ([], told, True))
    with spoken() as t:
        listen(t)
        t.send(t.ctx, 1)
        strip_says(t, stopped)
        t.click("a")
        check("The message about it goes with the next key", (t.events, strip(t)), ([("text", "a")], None))
    # KWin shows no keyboard there, so the program can't tell by that.
    with spoken(layouts=2, alone=True, screen=(1280, 800)) as t:
        t.bus.lock(True)
        t.run(0.4)
        t.command("--voice")
        t.run(0.5)
        check("Without KWin's keyboard slot, nobody listens on the lock screen", lines_of(t, "recorders"), [])
        t.bus.lock(False)
        t.run(0.4)
        t.command("--voice")
        check("... but afterwards", strip_says(t, "Speak now"), "Speak now")
    with spoken() as t:
        listen(t)
        speak(t, "soon secret", "later secret")
        strip_says(t, "secret")
        os.kill(worker(t), signal.SIGSTOP)
        for key in "ab":
            t.click(key)
        (t.home / ".config/pkboard/config").write_text("auto_caps = false\nvoice = false\n")
        t.command("--reload")
        t.until(lambda: len(t.events) > 1)
        check("Keys that waited are typed when voice typing is turned off", (t.events, strip(t), silent(t)), ([("text", "a"), ("text", "b")], None, True))

    # What nobody can stop with a tap any more.
    for name, config, kw, goes in [
        ("floating keyboard", "", {}, lambda t: t.send("layer", 1)),
        ("dock", "mode = docked\n", dict(hidden=True, kwin=True, panel=True), screen_gone),
    ]:
        with spoken(config, screen=(1280, 800), **kw) as t:
            t.focus("oh ")
            t.until(t.shown)
            t.click("voice")
            strip_says(t, "Speak now")
            goes(t)
            check(f"Nobody listens once the surface is gone: {name}", silent(t), True)
    for title, asks in [("a tap", lambda t: t.click("voice")), ("another field", refocus)]:
        with spoken() as t:
            listen(t)
            os.kill(worker(t), signal.SIGSTOP)
            asks(t)
            check(f"The microphone goes off at once even if the recogniser hangs: {title}", (t.until(lambda: not recording(t), 1), recording(t))[1], False)

    # Everything after what was said comes after it.
    with spoken() as t:
        (t.home / "loud").write_text("60")
        listen(t)
        t.run(0.5)
        speak(t, "later Yes")
        (t.home / "loud").write_text("9000")
        t.run(0.35)
        (t.home / "loud").write_text("60")
        t.run(0.15)
        t.click("enter")
        t.until(lambda: len(t.events) > 2)
        check("Enter right after a word waits until it is known", t.events, [("text", "yes "), ("key", 28, 1), ("key", 28, 0)])
    with spoken("swipe_typing = true\nspacebar_cursor = true\n") as t:
        listen(t)
        speak(t, "soon one", "later One.")
        strip_says(t, "one")
        swipe(t, "hello")
        t.until(lambda: len(t.events) > 1)
        check("A swipe begun before the speech is typed comes after it, whole", t.events, [("text", "one. "), ("text", "hello ")])
        t.report("oh one. hello ")
        t.events.clear()
        speak(t, "soon two", "later two")
        strip_says(t, "two")
        x, y = t.pos("space")
        hold(t, "space")
        t.run(0.5)
        for left in (30, 90):
            t.point(x - left * 256, y)
            t.run(0.1)
        release(t)
        check("... and so does moving the cursor with Space", (t.events[0], t.events[1:3]), (("text", "two "), [("key", 105, 1), ("key", 105, 0)]))

    def alternate(t):
        """Hold a key and slide up to one of its alternates."""
        x, y = t.pos("e")
        hold(t, "e")
        t.run(0.5)
        t.point(x, y - 45 * 256)
        t.run(0.1)
        release(t)

    with spoken() as t:
        listen(t)
        alternate(t)
        picked = t.events[:]
        t.report("oh " + picked[0][1])
        t.events.clear()
        speak(t, "soon one", "later one")
        strip_says(t, "one")
        alternate(t)
        t.until(lambda: len(t.events) > 1)
        check("Holding a key then still offers its alternates", (picked != [("text", "e")], t.events), (True, [("text", " one "), *picked]))
        t.events.clear()
        t.report("")
        speak(t, "soon two", "later two")
        strip_says(t, "two")
        t.click("bk", hold=1)
        t.until(lambda: len(t.events) > 6)
        check("... and holding Backspace repeats it", (t.events[0], t.events.count(("key", 14, 1)) > 3), (("text", "two "), True))
    with spoken() as t:
        listen(t)
        for _ in range(2):
            t.click("shift")
        speak(t, "final hello there")
        t.until(lambda: t.events)
        check("Caps Lock is for speech, too", t.events, [("text", "HELLO THERE ")])
        t.report("oh HELLO THERE ")
        t.events.clear()
        speak(t, "soon one", "later one")
        strip_says(t, "one")
        t.click("shift")
        t.click("a")
        t.until(lambda: len(t.events) > 1)
        check("... but turned off after a word, only for what comes next", t.events, [("text", "ONE "), ("text", "a")])

    with spoken() as t:
        listen(t)
        speak(t, "soon so long", "later so long")
        strip_says(t, "so long")
        t.click("hide")
        t.until(lambda: t.events)
        check("Closing the keyboard types what was said, and stops listening", (t.events, silent(t)), ([("text", "so long ")], True))
    with spoken(config="voice_silence_s = 3\n") as t:
        listen(t)
        check("Silence turns the microphone off", (recording(t), silent(t), strip_says(t, None)), (True, True, None))
    with spoken() as t:
        listen(t)
        t.process.kill()
        end = time.monotonic() + 5
        while recording(t) and time.monotonic() < end:
            time.sleep(0.05)
        check("The microphone goes off when the keyboard is killed", recording(t), False)

    # The waves behind the keys: small pictures below the keyboard, which move
    # without it being drawn again.
    def waves(t):
        """Their pictures now, without what they show of the panel."""
        shown = []
        for piece in t.pieces.values():
            fd, off, w, h, stride = t.buffers[piece["buffer"]]
            image = os.pread(fd, h * stride, off)
            panel = image[:4]
            shown.append([i // 4 for i in range(0, len(image), 4) if image[i : i + 4] != panel])
        return shown

    def count(t):
        return [piece.get("shown", 0) for piece in t.pieces.values()]

    screen = dict(screen=(2048, 1280), panel=True, scale=1.25)
    dock = dict(hidden=True, kwin=True, **screen)
    for name, config, kw, boxes in [
        ("dock", "mode = docked\n", dock, [(0, 0, 2048, 343)]),
        ("floating keyboard", "", {}, [(4, 4, 928, 335)]),
        ("floating split", "split = true\n", screen, [(4, 4, 492, 335), (1552, 4, 492, 335)]),
    ]:
        with spoken(config, **kw) as t:
            t.focus("oh ")
            t.until(t.shown)
            before = waves(t)
            t.click("voice")
            strip_says(t, "Speak now")
            t.until(lambda: t.pieces and min(count(t)) > 3)
            check(f"Waves show that the {name} listens", (before, t.boxes()), ([], boxes))
            check(
                f"... below it, and they let every press through: {name}",
                {(piece.get("below"), str(piece["region"])) for piece in t.pieces.values()},
                {(True, "[]")},
            )
            t.run(0.6)
            drawn, frames, start = t.commits, count(t), time.monotonic()
            t.run(1)
            took = time.monotonic() - start
            moved = min(b - a for a, b in zip(frames, count(t))) / took
            check(f"They move about thirty times a second, and the keyboard isn't drawn for it: {name}", (15 < moved < 32, t.commits - drawn), (True, 0))
            t.click("voice")
            t.until(lambda: not t.pieces)
            check(f"They go when it stops listening: {name}", t.boxes(), [])

    with spoken(prepare=speaker(microphone="muted")) as t:
        t.focus("oh ")
        t.click("voice")
        strip_says(t, "Nothing to hear. Is the microphone muted?")
        rows = {i // (t.buffers[p["buffer"]][2]) for p, wave in zip(t.pieces.values(), waves(t)) for i in wave}
        check("A muted microphone leaves a flat line", 0 < len(rows) <= 6, True)
        t.run(1)
        frames = count(t)
        t.run(1.5)
        rested = count(t)[0] - frames[0]
        check("It is hardly ever drawn again while nothing changes", rested <= 5, True)
        t.slow = True
        t.run(0.8)
        frames = count(t)
        t.run(1)
        check("Waves that nobody sees aren't drawn", count(t), frames)
        t.slow = False
        t.end_frame()
        t.until(lambda: count(t) != frames)
        check("... until somebody does again", count(t) != frames, True)
        t.focus("", purpose=8)
        t.until(lambda: not t.pieces, 1)
        check("They are gone in a password field", t.boxes(), [])

    with spoken() as t:
        (t.home / "loud").write_text("0")
        listen(t)
        t.until(lambda: t.pieces)
        t.run(2)
        flat, frames = len(waves(t)[0]), count(t)[0]
        (t.home / "loud").write_text("9000")
        t.run(0.5)
        check("Waves that rest are back as soon as there is a sound", (len(waves(t)[0]) > 5 * flat, count(t)[0] - frames > 5), (True, True))

    # Where they rise is the pitch, from left to right. On a split keyboard it
    # goes on from one half to the other.
    def risen(t):
        """How far from the left the waves' pictures are most covered, 0 to 1, all of them side by side."""
        columns = []
        for piece, wave in sorted(zip(t.pieces.values(), waves(t)), key=lambda one: one[0]["at"]):
            width = t.buffers[piece["buffer"]][4] // 4
            columns += [sum(1 for i in wave if i % width == x) for x in range(width)]
        heavy = [x for x, count in enumerate(columns) if count >= max(columns) * 0.9]
        return sum(heavy) / len(heavy) / len(columns)

    for name, config, kw in [("one keyboard", "", {}), ("a split one", "split = true\n", screen)]:
        found = []
        for pitch in (150, 1000, 5000):
            with spoken(config, **kw) as t:
                (t.home / "loud").write_text("0")
                listen(t)
                t.until(lambda: t.pieces)
                (t.home / "pitch").write_text(str(pitch))
                (t.home / "loud").write_text("6000")
                t.run(0.8)
                found.append(risen(t))
        low, middle, high = found
        check(f"Low and high sounds lift the waves in different places: {name}", (low < 0.25, 0.35 < middle < 0.65, high > 0.75), (True, True, True))

    def alphas(t, x, y, w, h):
        """How solid the keyboard's own picture is there, in parts of its size."""
        fw, fh, stride, image = t.image
        rows = range(int(y * fh), int((y + h) * fh))
        return [a for row in rows for a in image[row * stride + int(x * fw) * 4 + 3 : row * stride + int((x + w) * fw) * 4 + 3 : 4]]

    # Only the keys between the strip and the bottom row let the waves through.
    wide = "width = 1000\nheight = 343\nopacity = 1\n"
    for title, key in [("the alternates of a key", "e"), ("the layouts", "move"), ("the languages", "globe")]:
        with spoken(wide, layouts=2) as t:
            listen(t)
            t.until(lambda: t.pieces)
            hold(t, key)
            before = t.image[3]
            t.run(0.8)
            after = t.image[3]
            opened = [after[i + 3] for i in range(0, len(after), 4) if after[i : i + 4] != before[i : i + 4]]
            # All but the soft edges of its corners, and the key that was pressed.
            solid = opened.count(255) / max(len(opened), 1)
            check(f"Nothing shows through what opens above them: {title}", (len(opened) > 3000, solid > 0.8), (True, True))
    with spoken(wide + "handwriting = true\n", prepare=emoji) as t:
        t.focus("oh ")
        t.click("emoji")
        t.click("voice")
        strip_says(t, "Speak now")
        t.until(lambda: t.pieces)
        ground = alphas(t, 0.2, 0.3, 0.5, 0.5)
        check("Emoji and their titles have a ground there", 150 < min(ground) < 255, True)
        t.click("handwriting")
        t.run(0.3)
        area = alphas(t, 0.3, 0.3, 0.4, 0.2)
        check("Waves show behind the writing area, too", (min(area) > 150, min(area) < 255), (True, True))

    # What the waves hardly ever reach looks as it always does.
    def looks(t, targets):
        """The middles of these keys."""
        w, h, stride, image = t.image
        scale = w / 1000
        rows = lambda x, y: [image[row * stride + int((x - 10) * scale) * 4 : row * stride + int((x + 10) * scale) * 4] for row in range(int((y - 10) * scale), int((y + 10) * scale))]
        return {name: rows(*t.hits()[name]) for name in targets}

    for theme in ("dark", "light"):
        with spoken(wide + f"theme = {theme}\nhandwriting = true\n") as t:
            t.focus("oh ")
            strip_says(t, ready)
            outside = ["move", "handwriting", "emoji", "numpad", "clipboard", "gear", "hide", "esc", "space", "globe"]
            t.point(0, 0)
            t.run(0.3)
            before = looks(t, [*outside, "g"])
            listen(t)
            t.until(lambda: t.pieces)
            t.run(0.3)
            after = looks(t, before)
            check(f"Only the keys the waves pass change while it listens: {theme}", [name for name in before if before[name] != after[name]], ["g"])

    # Waves at rest are seldom drawn, but never in colours that are gone.
    with spoken("") as t:
        (t.home / "loud").write_text("0")
        listen(t)
        t.until(lambda: t.pieces)
        t.run(2)
        for what, change in [("theme", "theme = light\n"), ("opacity", "theme = light\nopacity = 0.4\n")]:
            corner = lambda: next(os.pread(fd, 4, off) for piece in t.pieces.values() for fd, off, *_ in [t.buffers[piece["buffer"]]])
            old, drawn = corner(), t.commits
            (t.home / ".config/pkboard/config").write_text("auto_caps = false\n" + change + aloud)
            t.command("--reload")
            t.until(lambda: t.commits > drawn)
            at_once = corner()
            t.run(0.8)
            check(f"Resting waves change along with the keyboard: {what}", (at_once != old, at_once == corner()), (True, True))

    # They follow the keys to wherever those go.
    with spoken("mode = floating\nsplit = true\n", **screen) as t:
        listen(t)
        t.until(lambda: t.pieces)
        # Long enough that nothing else has it drawn again.
        t.run(0.9)
        t.resize_screen(1500, 900)
        t.run(0.3)
        wide_now = t.geometries[-1][0]
        check("Both halves keep their waves on another screen", ([x + w for x, _, w, _ in t.boxes()][1:], wide_now < 2048), ([wide_now - 4], True))
    with spoken("mode = floating\n", **screen) as t:
        listen(t)
        t.until(lambda: t.pieces)
        t.run(0.9)
        (t.home / ".config/pkboard/config").write_text("auto_caps = false\nmode = floating\nsplit = true\n" + aloud)
        t.command("--reload")
        t.run(0.15)
        check("... and get them when it is split", len(t.boxes()), 2)
    with spoken("mode = floating\nwidth = 936\nheight = 343\n", **screen) as t:
        listen(t)
        t.until(lambda: t.pieces)
        there = set(t.pieces)
        drag, let_go = grab(t, "mouse", "resize")
        sizes = []
        for step in range(1, 6):
            drag(20 * step, 10 * step)
            t.send("layer", 0, step + 1, *t.size)
            t.run(0.05)
            w, h = t.image[:2]
            sizes.append((t.boxes(), (round(w / 1.25), round(h / 1.25))))
        let_go()
        fits = all(boxes == [(4, 4, w - 8, h - 8)] for boxes, (w, h) in sizes)
        check("Resizing the keyboard only resizes them", (fits, set(t.pieces) == there, len({str(size) for _, size in sizes}) > 1), (True, True, True))

    def unanimated(home):
        speaker()(home)
        (home / ".config").mkdir(exist_ok=True)
        (home / ".config/kdeglobals").write_text("[KDE]\nAnimationDurationFactor=0\n")

    with spoken(prepare=unanimated) as t:
        listen(t)
        t.until(lambda: t.pieces and min(count(t)) > 6)
        # The recorder makes the same noise all the time.
        t.run(1)
        frames, place = count(t), risen(t)
        t.run(1)
        check("Without KDE's animations they stay in place, and only show how much is heard there", (abs(risen(t) - place) < 0.01, 3 < count(t)[0] - frames[0] < 10), (True, True))

    with spoken("mode = docked\n", **dock) as t:
        t.focus("oh ")
        t.until(t.shown)
        t.click("voice")
        strip_says(t, "Speak now")
        t.until(lambda: t.pieces)
        drag, let_go = grab(t, "touch", "resize")
        drag(-30, -60)
        drag(-60, -120)
        t.run(0.1)
        whole = t.buffers[t.board][2:4]
        check("Dragging takes the keys along, not the waves", ([bool(p.get("below")) for p in t.pieces.values()], whole), ([False, False], (1, 1)))
        let_go()
        t.until(lambda: any(p.get("below") for p in t.pieces.values()))
        check("... which come back at the new size, still listening", (t.boxes(), strip(t)), ([(0, 0, 2048, 463)], "Speak now"))

    with spoken(prepare=emoji) as t:
        listen(t)
        t.click("emoji")
        t.run(0.3)
        x, y = t.pos("key")
        speak(t, "soon one", "later one")
        strip_says(t, "one")
        t.point(x - 20 * 256, y - 20 * 256)
        t.press_again()
        t.until(lambda: len(t.events) > 1)
        typed = "".join(event[1] for event in t.events)
        check("An emoji comes after what was said, too", (t.events[0], len(t.events), typed.isascii()), (("text", "one "), 2, False))
        t.report("oh " + typed)
        t.events.clear()
        t.click("bk")
        check("... and Backspace takes only that back", t.events, [("key", 14, 1), ("key", 14, 0)])

    # What can go wrong with the microphone.
    for how, message in [
        ("none", "No microphone found. Tap to try again."),
        ("hangs", "No microphone found. Tap to try again."),
        ("muted", "Nothing to hear. Is the microphone muted?"),
    ]:
        with spoken(prepare=speaker(microphone=how)) as t:
            t.focus("oh ")
            t.click("voice")
            check(f"A microphone that is like this: {how}", strip_says(t, message), message)
            t.click("a")
            check(f"... keeps nobody from typing: {how}", t.events, [("text", "a")])

    # The files it needs come by themselves, but only once it is turned on.
    with app(config="languages = en it\n", env={"PKBOARD_TEST_VOICE": "1"}, before=speaker("slow", there=False)) as t:
        t.focus("oh ")
        (t.home / ".config/pkboard/config").write_text("auto_caps = false\n" + aloud)
        t.command("--reload")
        wait = "Downloading the speech files: 0 of 1 MB"
        check("Turning it on fetches the files", strip_says(t, wait), wait)
        t.click("a")
        check("Typing goes on meanwhile", (t.events, strip(t)), ([("text", "a")], None))
        t.click("voice")
        check("A tap on the microphone shows how far it is", strip_says(t, wait), wait)
        (t.home / "net").write_text("")
        check("... until they are there", strip_says(t, ready), ready)
        check("... and doesn't listen on its own", lines_of(t, "recorders"), [])
        asked = lines_of(t, "downloads")
        check("The request says nothing about the user", (len(asked), "--proto =https" in asked[0], "--user-agent curl" in asked[0], str(t.home) in asked[0]), (1, True, True, False))
        t.click("voice")
        check("Then it listens", strip_says(t, "Speak now"), "Speak now")
        t.click("voice")
        silent(t)
        t.command("--reload")
        t.run(0.3)
        check("They are fetched once", len(lines_of(t, "downloads")), 1)
        folder, saved = t.out / "voice", t.home / ".config/pkboard/config"
        check("--delete-voice-files deletes them", (t.command("--delete-voice-files"), folder.exists()), (0, False))
        t.until(lambda: "voice" not in t.hits())
        check("... and turns voice typing off", ("voice = false\n" in saved.read_text(), "voice" in t.hits()), (True, False))
        saved.write_text(saved.read_text() + "key_preview = false\n")
        t.command("--reload")
        t.run(0.5)
        check("... so they don't come back with another setting", (len(lines_of(t, "downloads")), folder.exists()), (1, False))
        saved.write_text("auto_caps = false\n" + aloud)
        t.command("--reload")
        check("... but when it is turned on again", (strip_says(t, ready), len(lines_of(t, "downloads"))), (ready, 2))
    for title, end in [
        ("turning it off", lambda t: ((t.home / ".config/pkboard/config").write_text("voice = false\n"), t.command("--reload"))),
        ("deleting the files", lambda t: t.command("--delete-voice-files")),
        ("killing the keyboard", lambda t: t.process.kill()),
    ]:
        with spoken(prepare=speaker("slow", there=False)) as t:
            t.focus("oh ")
            t.until(lambda: lines_of(t, "curls"))
            running = [runs(pid) for pid in lines_of(t, "curls")]
            end(t)
            t_end = time.monotonic() + 3
            while any(runs(pid) for pid in lines_of(t, "curls")) and time.monotonic() < t_end:
                time.sleep(0.05)
            check(f"A download that has stalled ends with {title}", (running, [runs(pid) for pid in lines_of(t, "curls")]), ([True], [False]))
            if title == "deleting the files":
                t.run(0.5)
                check("... and leaves nothing", (t.out / "voice").exists(), False)
    # Two keyboards, as for a moment when one takes over from another.
    with spoken(prepare=speaker("slow", there=False)) as one:
        one.focus("oh ")
        one.until(lambda: lines_of(one, "curls"))

        def beside(home):
            speaker("", there=False)(home)
            (home / ".local/share/pkboard").mkdir(parents=True, exist_ok=True)
            (home / ".local/share/pkboard/voice").symlink_to(one.out / "voice")

        with spoken(prepare=beside) as other:
            other.focus("oh ")
            other.run(0.5)
            check("A second keyboard waits for the first one's download", lines_of(other, "downloads"), [])
            (one.home / "net").write_text("")
            both = (strip_says(one, ready), strip_says(other, ready))
            check("... and uses its files", (both, len(lines_of(one, "downloads")), lines_of(other, "downloads")), ((ready, ready), 1, []))
    for net, message in [
        ("offline", "No connection to get the speech files. Tap to try again."),
        ("breaks", "The download broke off. Tap to try again."),
        ("wrong", "The wrong speech files came. Tap to try again."),
    ]:
        with spoken(prepare=speaker(net, there=False)) as t:
            t.focus("oh ")
            check(f"A download that fails: {net}", strip_says(t, message), message)
            t.command("--reload")
            t.run(0.3)
            check(f"... isn't tried again on its own: {net}", len(lines_of(t, "downloads")), 1)
            (t.home / "net").write_text("")
            t.click("voice")
            check(f"... but with a tap: {net}", strip_says(t, ready), ready)
            again = lines_of(t, "downloads")[-1]
            check(f"... from where it broke off: {net}", "--continue-at 10 " in again, net == "breaks")
    with spoken() as t:
        t.focus("oh ")
        (t.out / "voice/scripted/scripted.txt").write_text("Not sPeech.\n")
        t.click("voice")
        damaged = "The speech files were damaged. Tap to try again."
        check("Damaged files are noticed", strip_says(t, damaged), damaged)
        t.click("voice")
        check("... and replaced", strip_says(t, ready), ready)

    version = subprocess.run([str(binary), "--version"], capture_output=True, text=True, timeout=10, check=False)
    check("--version", (version.returncode, version.stdout[:8]), (0, "pkboard "))

    print(f"\n{total - len(failures)} passed, {len(failures)} failed")
    return int(bool(failures))


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    repo = Path(__file__).resolve().parent.parent
    parser.add_argument("binary", type=Path, nargs="?", default=repo / "target/release/pkboard")
    parser.add_argument("--data", type=Path, default=repo / "data", help="folder with the word lists")
    args = parser.parse_args()
    if sys.platform != "linux" or sys.byteorder != "little":
        parser.error("This needs little-endian Linux.")
    binary = args.binary.expanduser().resolve()
    if not os.access(binary, os.X_OK) or not binary.is_file():
        parser.error(f"{binary} is not a program. Build it first: cargo build --release")
    print("Testing", binary, flush=True)
    return run_checks(binary, args.data.expanduser())


if __name__ == "__main__":
    sys.exit(main())
