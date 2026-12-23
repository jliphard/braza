#!/usr/bin/env python3
"""An example host program for the Ratchet modem, and a small client to copy from.

It talks to a modem started with --host-port (see docs/host-interface.md).
The message classes are generated from docs/host.proto the first time this
runs, which needs:  pip install grpcio-tools

Listen for a call, save what arrives, and answer with a file:

    ratchet_host.py --port 7301 --mycall K7BBB --recv got.txt --send reply.txt

Call a station, send a file, save what comes back, and close:

    ratchet_host.py --port 7300 --mycall W6AAA --call K7BBB --send hello.txt --recv got.txt
"""
import argparse
import os
import socket
import struct
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def messages():
    """The classes generated from host.proto, generating them if needed."""
    proto = os.path.join(HERE, "..", "..", "docs", "host.proto")
    made = os.path.join(HERE, "host_pb2.py")
    if not os.path.exists(made) or os.path.getmtime(made) < os.path.getmtime(proto):
        from grpc_tools import protoc

        args = ["protoc", "-I" + os.path.dirname(proto), "--python_out=" + HERE, "host.proto"]
        if protoc.main(args) != 0:
            raise SystemExit("could not generate code from " + proto)
    sys.path.insert(0, HERE)
    import host_pb2

    return host_pb2


pb = messages()
MAGIC = b"\xd7\x52"


class Refused(Exception):
    """The modem answered a request with an error."""

    def __init__(self, result):
        super().__init__("%s: %s" % (pb.Result.Error.Name(result.error), result.detail))
        self.error = result.error


class Modem:
    """One connection to a modem's host port.

    Everything arrives on one stream, in order, so the whole client is this:
    send a request, then read messages until its Result turns up. Whatever
    else is read on the way is an event, handed to `on_event` in the order
    the modem sent it.
    """

    def __init__(self, port=7300, host="127.0.0.1", client="ratchet_host.py", on_event=None):
        self.sock = socket.create_connection((host, port))
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buf = b""
        self.next_id = 1
        self.on_event = on_event or (lambda kind, m: None)
        self.welcome = None
        self.request(hello=pb.Hello(version=1, client=client))

    def send(self, **what):
        """Sends one request and returns its id."""
        m = pb.ToModem(id=self.next_id, **what)
        self.next_id += 1
        body = m.SerializeToString()
        self.sock.sendall(MAGIC + struct.pack(">H", len(body)) + body)
        return m.id

    def read(self, timeout=None):
        """The next message from the modem, or None after `timeout` seconds."""
        deadline = None if timeout is None else time.monotonic() + timeout
        while True:
            if len(self.buf) >= 4:
                if self.buf[:2] != MAGIC:
                    raise IOError("not a message from the modem")
                (n,) = struct.unpack(">H", self.buf[2:4])
                if len(self.buf) >= 4 + n:
                    body, self.buf = self.buf[4 : 4 + n], self.buf[4 + n :]
                    return pb.FromModem.FromString(body)
            if deadline is not None:
                left = deadline - time.monotonic()
                if left <= 0:
                    return None
                self.sock.settimeout(left)
            else:
                self.sock.settimeout(None)
            try:
                more = self.sock.recv(65536)
            except socket.timeout:
                return None
            if not more:
                raise ConnectionError("the modem closed the connection")
            self.buf += more

    def request(self, **what):
        """Sends one request and waits for its answer. Raises Refused on an error."""
        want = self.send(**what)
        while True:
            m = self.read()
            kind = m.WhichOneof("msg")
            if kind == "result":
                assert m.result.id == want, "answers come in the order of the requests"
                if m.result.error != pb.Result.OK:
                    raise Refused(m.result)
                return m.result
            if kind == "welcome":
                self.welcome = m.welcome
            else:
                self.on_event(kind, getattr(m, kind))

    def poll(self, timeout):
        """Reads one event, waiting up to `timeout` seconds. True if there was one."""
        m = self.read(timeout)
        if m is None:
            return False
        kind = m.WhichOneof("msg")
        self.on_event(kind, getattr(m, kind))
        return True

    def close(self):
        self.sock.close()


def main():
    ap = argparse.ArgumentParser(description="Example host for the Ratchet modem.")
    ap.add_argument("--port", type=int, default=7300, help="the modem's --host-port")
    ap.add_argument("--mycall", required=True, help="this station's call sign")
    ap.add_argument("--call", help="station to call; without it, wait for a call")
    ap.add_argument("--send", help="file to send once connected")
    ap.add_argument("--recv", help="file to write what arrives to (default: standard output)")
    ap.add_argument("--linger", type=float, default=8.0,
                    help="caller: close this long after everything is delivered and nothing more arrives")
    ap.add_argument("--quiet", action="store_true")
    a = ap.parse_args()

    out = open(a.recv, "wb") if a.recv else sys.stdout.buffer
    to_send = open(a.send, "rb").read() if a.send else b""
    s = {"connected": False, "over": None, "accepted": 0, "delivered": 0, "progress": 0, "last": time.monotonic()}

    def say(text):
        if not a.quiet:
            print("host %s: %s" % (a.mycall, text), file=sys.stderr, flush=True)

    def on_event(kind, m):
        if kind == "connected":
            s["connected"] = True
            say("connected to %s (%s)" % (m.peer, "they called" if m.incoming else "we called"))
        elif kind == "data":
            out.write(m.payload)
            out.flush()
            s["last"] = time.monotonic()
        elif kind == "progress":
            s["accepted"], s["delivered"] = m.accepted, m.delivered
            s["progress"] += 1
            s["last"] = time.monotonic()
        elif kind == "disconnected":
            s["over"] = m
            say("%s: %s, delivered %d, lost %d, received %d"
                % (m.peer, pb.Disconnected.Reason.Name(m.reason), m.delivered, m.lost, m.received))
        elif kind == "link":
            say("link %.1f dB, level %d, sending %.0f and receiving %.0f bytes/s"
                % (m.snr_db, m.level, m.send_rate, m.receive_rate))
        elif kind == "heard":
            say("heard %s%s at %.1f dB" % (getattr(m, "from"), " to " + m.to if m.to else "", m.snr_db))

    modem = Modem(a.port, on_event=on_event)
    say("modem is %s; payloads up to %d bytes, queue of %d"
        % (modem.welcome.modem, modem.welcome.max_payload, modem.welcome.queue_limit))
    modem.request(configure=pb.Configure(my_call=a.mycall))
    if a.call:
        modem.request(connect=pb.Connect(to=a.call))
    else:
        modem.request(listen=pb.Listen(enabled=True))
        say("listening")
    while not s["connected"] and s["over"] is None:
        modem.poll(1.0)
    if s["over"] is not None:
        return 1  # nobody answered

    # Hand over the file a piece at a time. When the modem's queue is full it
    # says so, and the piece is offered again after the next Progress.
    piece = modem.welcome.max_payload
    at = full = 0
    while at < len(to_send) and s["over"] is None:
        try:
            modem.request(data=pb.Data(payload=to_send[at : at + piece]))
            at += piece
        except Refused as e:
            if e.error != pb.Result.QUEUE_FULL:
                raise
            full += 1
            seen = s["progress"]
            while s["progress"] == seen and s["over"] is None:
                modem.poll(1.0)
    if full:
        say("the queue was full %d times" % full)

    # The caller closes: Disconnect delivers whatever is still queued first.
    asked = False
    while s["over"] is None:
        modem.poll(0.5)
        quiet = time.monotonic() - s["last"]
        if a.call and not asked and s["delivered"] >= len(to_send) and quiet > a.linger:
            modem.request(disconnect=pb.Disconnect())
            asked = True
    out.flush()
    return 0 if s["over"].lost == 0 else 1


if __name__ == "__main__":
    sys.exit(main())
