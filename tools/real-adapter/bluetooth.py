#!/usr/bin/env python3
"""This computer's Bluetooth, as the emulated receiver sees it. No root needed.

* The Linux guest gets the phone's wireless Android Auto channel (first port).
* The controller window gets the paired phones and can pair, connect,
  disconnect and delete them (second port). It also gets the track the phone
  is playing through this computer, and can play, pause and skip it. While that window is open,
  pairing codes are confirmed there instead of in the desktop's settings.

Both ports are loopback only. Deleting a phone in the window removes it from
this computer too."""
import os, select, socket, sys, threading
import dbus, dbus.service, dbus.mainloop.glib
from gi.repository import GLib

AA = "4de17a00-52cb-11e6-bdf4-0800200c9a66"
AUDIO, HANDS_FREE = "0000110a", "0000111f"
HERE = os.path.dirname(os.path.abspath(__file__))
PROPS = "org.freedesktop.DBus.Properties"
guests, lock, busy = [], threading.Lock(), threading.Lock()


def say(*what):
    print(*what, flush=True)


def plain(address):
    return address.replace(":", "")


def carry(phone, guest, intro):
    with busy:
        up = down = 0
        try:
            guest.sendall(intro)
            while True:
                for s in select.select([phone, guest], [], [])[0]:
                    data = s.recv(4096)
                    if not data:
                        return
                    (guest if s is phone else phone).sendall(data)
                    if s is phone:
                        up += len(data)
                    else:
                        down += len(data)
        except OSError as e:
            say("link ended:", e)
        finally:
            say(f"phone channel closed, {up} bytes from phone, {down} to phone")
            phone.close()
            guest.close()


def guest_listener(port):
    s = socket.create_server(("127.0.0.1", port))
    while True:
        conn, _ = s.accept()
        with lock:
            # The guest holds one waiting connection. A newer one replaces it.
            while guests:
                guests.pop().close()
            guests.append(conn)


def get(path, interface, name):
    return bus.get_object("org.bluez", path).Get(interface, name, dbus_interface=PROPS)


class Profile(dbus.service.Object):
    @dbus.service.method("org.bluez.Profile1", in_signature="oha{sv}", out_signature="")
    def NewConnection(self, device, fd, _options):
        phone = socket.socket(fileno=fd.take())
        phone.setblocking(True)
        paired = get(device, "org.bluez.Device1", "Paired")
        with lock:
            guest = guests.pop() if guests else None
        if not paired or guest is None or busy.locked():
            say("phone refused:", "emulator not ready or busy" if paired else "not paired")
            phone.close()
            if guest:
                guest.close()
            return
        say("phone opened the Android Auto channel")
        local = get(get(device, "org.bluez.Device1", "Adapter"), "org.bluez.Adapter1", "Address")
        remote = get(device, "org.bluez.Device1", "Address")
        intro = b"APS1" + bytes([8, 7]) + bytes.fromhex(plain(local)) + bytes.fromhex(plain(remote))
        threading.Thread(target=carry, args=(phone, guest, intro), daemon=True).start()

    @dbus.service.method("org.bluez.Profile1", in_signature="o", out_signature="")
    def RequestDisconnection(self, _device):
        say("phone disconnected")

    @dbus.service.method("org.bluez.Profile1", in_signature="", out_signature="")
    def Release(self):
        loop.quit()


class Rejected(dbus.DBusException):
    _dbus_error_name = "org.bluez.Error.Rejected"


def clean(value, size):
    return " ".join(str(value).split()).encode()[:size].decode(errors="ignore")


def playback(objects, phone):
    """What the connected phone plays: 1 ready, 2 paused, 3 playing."""
    control = objects.get(phone, {}).get("org.bluez.MediaControl1", {})
    players = [p for p, i in sorted(objects.items())
               if "org.bluez.MediaPlayer1" in i and p.startswith(phone + "/")]
    path = control.get("Player")
    path = path if path in players else players[0] if players else None
    info = objects[path]["org.bluez.MediaPlayer1"] if path else {}
    track = info.get("Track", {})
    sounding = any(i["org.bluez.MediaTransport1"].get("State") == "active" for p, i in objects.items()
                   if "org.bluez.MediaTransport1" in i and p.startswith(phone + "/"))
    state = {"playing": 3, "forward-seek": 3, "reverse-seek": 3, "paused": 2}.get(info.get("Status"), 1)
    if not path and sounding:
        state = 3
    # A phone without a position or length reports all ones.
    seconds = lambda ms: int(ms) // 1000 if int(ms) < 0xffffffff else 0
    lines = [f"media {state} {seconds(info.get('Position', 0))} {seconds(track.get('Duration', 0))} "
             f"{int(info.get('Repeat', 'off') != 'off')} {int(info.get('Shuffle', 'off') != 'off')}"]
    lines += [f"{name.lower()} {clean(track[name], 160)}" for name in ("Title", "Artist", "Album") if track.get(name)]
    return path, lines


class Window(dbus.service.Object):
    """Pairing agent and phone list for the controller window."""
    conn = question = player = None
    pending = b""
    automatic = pairing = 0
    last = ""
    was_discoverable = None

    def listen(self, port):
        server = socket.create_server(("127.0.0.1", port))
        GLib.io_add_watch(server, GLib.IO_IN, self.accept)
        GLib.timeout_add(1000, self.refresh)

    def accept(self, server, _why):
        conn, _ = server.accept()
        if self.conn:
            conn.close()
            return True
        self.conn, self.last, self.pending = conn, "", b""
        GLib.io_add_watch(conn, GLib.IO_IN | GLib.IO_HUP, self.receive)
        agents.RegisterAgent(AGENT, "DisplayYesNo")
        agents.RequestDefaultAgent(AGENT)
        say("controller window connected")
        self.refresh()
        return True

    def drop(self):
        if not self.conn:
            return
        self.conn.close()
        self.conn = None
        self.answer(False)
        self.restore()
        try:
            agents.UnregisterAgent(AGENT)
        except dbus.DBusException:
            pass
        say("controller window closed")

    def send(self, text):
        if self.conn:
            try:
                self.conn.sendall((text + "\n").encode())
            except OSError:
                self.drop()

    def refresh(self):
        if not self.conn:
            return True
        objects = manager.GetManagedObjects()
        adapter = next((str(p) for p, i in sorted(objects.items()) if "org.bluez.Adapter1" in i), None)
        if not adapter:
            return True
        self.adapter = adapter
        info = objects[adapter]["org.bluez.Adapter1"]
        phones = []
        for path, interfaces in objects.items():
            d = interfaces.get("org.bluez.Device1")
            if not d or not d["Paired"] or not path.startswith(adapter):
                continue
            services = {str(u)[:8] for u in d.get("UUIDs", [])}
            caps = (0x40 if AUDIO in services else 0) | (0x80 if HANDS_FREE in services else 0)
            if caps or d.get("Icon") == "phone":
                phones.append((str(d["Address"]), str(path), caps, str(d["Alias"]), bool(d["Connected"])))
        phones = sorted(phones)[:5]
        self.phones = phones
        slot = lambda bit: next((i + 1 for i, p in enumerate(phones) if p[4] and p[2] & bit), 0)
        text = ["begin", f"state {int(info['Discoverable'])} {self.pairing} {self.automatic} "
                f"{slot(0x40)} {slot(0x80)} {plain(info['Address'])}"]
        for i, (address, _path, caps, name, _on) in enumerate(phones):
            name = " ".join(name.split()).encode()[:60].decode(errors="ignore") or address
            text.append(f"phone {i + 1} {caps} {plain(address)} {name}")
        playing = slot(0x40)
        self.player = None
        if playing:
            self.player, lines = playback(objects, phones[playing - 1][1])
            text += lines
        text = "\n".join(text + ["end"])
        if text != self.last:
            self.last = text
            self.send(text)
        return True

    def receive(self, conn, _why):
        try:
            data = conn.recv(1024)
        except OSError:
            data = b""
        if not data:
            self.drop()
            return False
        self.pending += data
        *lines, self.pending = self.pending.split(b"\n")
        for line in lines:
            try:
                word, kind, code, arg = line.split()
                self.command(int(kind), int(code), int(arg))
            except (ValueError, dbus.DBusException) as e:
                say("command failed:", e)
        return True

    def discoverable(self, on):
        if self.was_discoverable is None:
            self.was_discoverable = bool(get(self.adapter, "org.bluez.Adapter1", "Discoverable"))
        props = dbus.Interface(bus.get_object("org.bluez", self.adapter), PROPS)
        props.Set("org.bluez.Adapter1", "Discoverable", dbus.Boolean(on))

    def restore(self):
        if self.was_discoverable is not None:
            self.discoverable(self.was_discoverable)
            self.was_discoverable = None

    def command(self, kind, code, arg):
        say(f"window command {kind}/{code}" + (f" phone {arg}" if kind == 9 else ""))
        if (kind, code) in ((8, 33), (9, 36)):
            self.answer(True)
        elif (kind, code) in ((8, 34), (8, 14)):
            self.answer(False)
        elif kind == 38:
            self.transport(code)
            return
        elif (kind, code) == (8, 2):
            self.automatic ^= 1
        elif kind == 8 and code in (24, 25):
            self.discoverable(code == 24)
        elif kind == 9 and 1 <= arg <= len(self.phones):
            path = self.phones[arg - 1][1]
            device = dbus.Interface(bus.get_object("org.bluez", path), "org.bluez.Device1")
            result = dict(reply_handler=lambda *a: self.refresh(), timeout=30,
                          error_handler=lambda e: say("phone request failed:", e.get_dbus_name()))
            if code == 1:
                dbus.Interface(bus.get_object("org.bluez", self.adapter),
                               "org.bluez.Adapter1").RemoveDevice(path, **result)
            elif code == 2:
                device.Connect(**result)
            elif code == 3:
                device.Disconnect(**result)
        self.refresh()

    def transport(self, code):
        """Pioneer's own Bluetooth player commands."""
        if not self.player:
            return
        target = bus.get_object("org.bluez", self.player)
        done = dict(reply_handler=lambda *a: GLib.timeout_add(150, lambda: self.refresh() and False),
                    error_handler=lambda e: say("player request failed:", e.get_dbus_name()))
        method = {0: "Next", 1: "Previous", 2: "Play", 4: "Pause"}.get(code)
        setting = {10: ("Repeat", "alltracks"), 11: ("Repeat", "off"),
                   13: ("Shuffle", "alltracks"), 14: ("Shuffle", "off")}.get(code)
        if method:
            getattr(dbus.Interface(target, "org.bluez.MediaPlayer1"), method)(**done)
        elif setting:
            dbus.Interface(target, PROPS).Set("org.bluez.MediaPlayer1", *setting, **done)

    def answer(self, yes):
        question, self.question = self.question, None
        if not question:
            return
        device, ok, error = question
        if not yes:
            self.pairing = 0
            error(Rejected("Declined in the emulator"))
            return
        ok()
        self.watch(device, 20)

    def watch(self, device, tries):
        """Report the result once BlueZ has stored the new phone."""
        def check():
            nonlocal tries
            tries -= 1
            try:
                done = bool(get(device, "org.bluez.Device1", "Paired"))
            except dbus.DBusException:
                done, tries = False, 0
            if not done and tries > 0:
                return True
            self.pairing = 0
            if done:
                # A car is trusted, so the phone may reconnect unprompted.
                dbus.Interface(bus.get_object("org.bluez", device), PROPS).Set(
                    "org.bluez.Device1", "Trusted", dbus.Boolean(True))
            self.refresh()
            self.send("paired" if done else "failed")
            say("phone paired" if done else "pairing failed")
            return False
        GLib.timeout_add(500, check)

    @dbus.service.method("org.bluez.Agent1", in_signature="ou", out_signature="",
                         async_callbacks=("ok", "error"))
    def RequestConfirmation(self, device, passkey, ok, error):
        self.answer(False)
        self.question, self.pairing = (str(device), ok, error), 1
        self.refresh()
        say("pairing code is on the emulator screen")
        self.send(f"confirm {passkey:06d}")

    @dbus.service.method("org.bluez.Agent1", in_signature="os", out_signature="")
    def AuthorizeService(self, device, _uuid):
        if not get(device, "org.bluez.Device1", "Paired"):
            raise Rejected("Pair the phone first")

    @dbus.service.method("org.bluez.Agent1", in_signature="", out_signature="")
    def Cancel(self):
        self.question, self.pairing = None, 0
        self.refresh()
        self.send("failed")

    @dbus.service.method("org.bluez.Agent1", in_signature="", out_signature="")
    def Release(self):
        pass


if __name__ == "__main__":
    AGENT = "/avh/emulator/agent"
    dbus.mainloop.glib.DBusGMainLoop(set_as_default=True)
    bus = dbus.SystemBus()
    loop = GLib.MainLoop()
    root = bus.get_object("org.bluez", "/org/bluez")
    agents = dbus.Interface(root, "org.bluez.AgentManager1")
    manager = dbus.Interface(bus.get_object("org.bluez", "/"), "org.freedesktop.DBus.ObjectManager")
    profile = Profile(bus, "/avh/emulator/auto")
    window = Window(bus, AGENT)
    dbus.Interface(root, "org.bluez.ProfileManager1").RegisterProfile("/avh/emulator/auto", AA, {
        "Role": "server", "Channel": dbus.UInt16(8),
        "RequireAuthentication": True, "RequireAuthorization": False,
        "ServiceRecord": open(os.path.join(HERE, "AA.xml")).read()})
    threading.Thread(target=guest_listener, args=(int(sys.argv[1]),), daemon=True).start()
    window.listen(int(sys.argv[2]) if len(sys.argv) > 2 else 3243)
    for sig in (2, 15):
        GLib.unix_signal_add(GLib.PRIORITY_HIGH, sig, loop.quit)
    say("Android Auto wireless is offered over Bluetooth")
    try:
        loop.run()
    finally:
        window.drop()
