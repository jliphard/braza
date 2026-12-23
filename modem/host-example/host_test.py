#!/usr/bin/env python3
"""Tests the modem's host port from the outside, with the standard Protocol
Buffers library: two modems, the simulated ionosphere, and two hosts that
check every promise in docs/host-interface.md as the messages arrive.

    cargo build --release
    python3 host-example/host_test.py            (about three minutes)

With --fast the simulated radio runs as fast as the computer allows and the
test takes a few seconds; --seed N chooses another fading sequence, and
--verbose shows the modems' logs.

Needs:  pip install grpcio-tools
"""
import os
import socket
import struct
import subprocess
import sys
import time

from ratchet_host import MAGIC, Modem, Refused, pb

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
BIN = os.path.join(ROOT, "target", "release")
CHANNEL, PORT_A, PORT_B = 7455, 7310, 7311
E, S, R = pb.Result, pb.Status, pb.Disconnected
checks = 0


def check(ok, what):
    global checks
    checks += 1
    if not ok:
        raise AssertionError(what)


class Host:
    """A host that keeps everything it is told and checks the rules as it goes."""

    def __init__(self, name, port):
        self.name, self.port = name, port
        self.log = []          # (kind, message), in order
        self.in_session = False
        self.keyed = False
        self.received = b""
        self.progress = (0, 0)
        self.status = None
        self.modem = Modem(port, client="host_test", on_event=self.event)

    def event(self, kind, m):
        self.log.append((kind, m))
        if kind == "connected":
            check(not self.in_session, "Connected inside a session")
            self.in_session, self.received, self.progress = True, b"", (0, 0)
        elif kind == "data":
            check(self.in_session, "rule 2: Data outside Connected ... Disconnected")
            check(0 < len(m.payload) <= self.modem.welcome.max_payload, "Data payload size")
            self.received += m.payload
        elif kind == "progress":
            check(self.in_session, "Progress outside a session")
            check(m.accepted >= self.progress[0], "Progress.accepted went down")
            check(m.delivered <= m.accepted, "delivered more than accepted")
            check((m.accepted, m.delivered) != self.progress, "Progress repeated without change")
            self.progress = (m.accepted, m.delivered)
        elif kind == "disconnected":
            if m.reason != R.NO_ANSWER and not (m.reason == R.ABORTED and not self.in_session):
                check(self.in_session, "Disconnected without a session")
                check(m.received == len(self.received), "rule 4: received count %d, got %d bytes" % (m.received, len(self.received)))
                check(m.delivered + m.lost == self.progress[0], "rule 4: delivered + lost is what was accepted")
            self.in_session = False
        elif kind == "transmit":
            check(m.on != self.keyed, "Transmit repeated")
            self.keyed = m.on
        elif kind == "status":
            now = (m.state, m.peer, m.listening)
            check(now != self.status, "Status repeated without change")
            check((m.peer == "") == (m.state == S.IDLE), "Status.peer is set exactly when not idle")
            self.status = now
        elif kind == "link":
            check(self.in_session, "Link outside a session")
            check(0 <= m.level <= 10 and -30 < m.snr_db < 60, "Link values")

    def ask(self, **what):
        return self.modem.request(**what)

    def refused(self, error, **what):
        before = len(self.log)
        try:
            self.modem.request(**what)
        except Refused as e:
            check(e.error == error, "%s: expected %s, got %s" % (what, E.Error.Name(error), e))
            return
        finally:
            del before
        raise AssertionError("%s was accepted" % (what,))

    def wait(self, what, test, seconds=120.0):
        end = time.monotonic() + seconds
        while not test():
            left = end - time.monotonic()
            if left <= 0:
                raise AssertionError("%s: waited %.0f s for %s; last: %s" % (self.name, seconds, what, self.log[-6:]))
            self.modem.poll(min(left, 0.5))

    def kinds(self, since=0):
        return [k for k, _ in self.log[since:]]

    def last(self, kind):
        return next(m for k, m in reversed(self.log) if k == kind)


def both(a, b, what, test, seconds=240.0):
    end = time.monotonic() + seconds
    while not test():
        if time.monotonic() > end:
            raise AssertionError("waited %.0f s for %s\nA: %s\nB: %s" % (seconds, what, a.kinds()[-12:], b.kinds()[-12:]))
        a.modem.poll(0.05)
        b.modem.poll(0.05)


def raw(port):
    return socket.create_connection(("127.0.0.1", port))


def closed(sock, seconds=5.0):
    """True if the modem closes this connection without sending anything more."""
    sock.settimeout(seconds)
    try:
        return sock.recv(1) == b""
    except (socket.timeout, ConnectionError) as e:
        return isinstance(e, ConnectionError)


def frame(body):
    return MAGIC + struct.pack(">H", len(body)) + body


def bytes_for(n, seed):
    return bytes((i * 31 + seed * 17 + (i >> 8)) % 251 for i in range(n))


def main():
    fast = "--fast" in sys.argv
    verbose = "--verbose" in sys.argv
    seed = sys.argv[sys.argv.index("--seed") + 1] if "--seed" in sys.argv else "3"
    quiet = [] if verbose else ["--quiet"]
    procs = [subprocess.Popen([os.path.join(BIN, "ratchet-channel"), "--port", str(CHANNEL), "--snr", "25",
                               "--doppler", "0.1", "--seed", seed, "--quiet"] + ([] if fast else ["--realtime"]))]
    try:
        time.sleep(0.3)
        for station, port in ((0, PORT_A), (1, PORT_B)):
            procs.append(subprocess.Popen([os.path.join(BIN, "ratchet-modem"), "--host-port", str(port), "--station",
                                           str(station), "--channel", "127.0.0.1:%d" % CHANNEL] + quiet))
        time.sleep(0.5)
        run()
        print("host interface: all %d checks passed" % checks)
    finally:
        for p in procs:
            p.kill()


def run():
    t0 = time.monotonic()

    def stage(text):
        print("%6.1f s  %s" % (time.monotonic() - t0, text), flush=True)

    # ---- Rule 6: Hello first, or the connection is closed.
    s = raw(PORT_A)
    s.sendall(frame(pb.ToModem(id=1, listen=pb.Listen(enabled=True)).SerializeToString()))
    check(closed(s), "a first message other than Hello must close the connection")
    s = raw(PORT_A)
    s.sendall(b"GET / HTTP/1.0\r\n\r\n")
    check(closed(s), "bytes that are not a message must close the connection")
    s = raw(PORT_A)
    s.sendall(MAGIC + struct.pack(">H", 5000))
    check(closed(s), "a message longer than 4096 bytes must close the connection")
    time.sleep(0.3)
    stage("bad openings are closed")

    a = Host("A", PORT_A)
    w = a.modem.welcome
    check(w.version == 1 and w.max_payload == 2048 and w.queue_limit == 16384 and w.modem.startswith("ratchet-modem"), "Welcome")
    a.wait("the first Status", lambda: a.status is not None, 5)
    check(a.status == (S.IDLE, "", False), "a new host finds an idle station that is not listening")

    # One host at a time.
    s = raw(PORT_A)
    s.sendall(frame(pb.ToModem(id=1, hello=pb.Hello(version=1)).SerializeToString()))
    check(closed(s), "a second host must be refused")

    # ---- Requests that cannot be done say why, and change nothing.
    a.refused(E.WRONG_STATE, hello=pb.Hello(version=1))
    a.refused(E.WRONG_STATE, listen=pb.Listen(enabled=True))        # no call sign yet
    a.refused(E.WRONG_STATE, connect=pb.Connect(to="K7BBB"))        # likewise
    a.refused(E.BAD_ARGUMENT, configure=pb.Configure(my_call="no"))
    a.refused(E.BAD_ARGUMENT, configure=pb.Configure(my_call="W6 AAA"))
    a.refused(E.BAD_ARGUMENT, configure=pb.Configure(key_lead_ms=5000))
    a.refused(E.BAD_ARGUMENT, configure=pb.Configure(link_timeout_s=3))
    a.ask(configure=pb.Configure(my_call="w6aaa", key_lead_ms=80))
    a.refused(E.BAD_ARGUMENT, connect=pb.Connect(to=""))
    a.refused(E.BAD_ARGUMENT, connect=pb.Connect(to="W6AAA"))      # ourselves
    a.refused(E.BAD_ARGUMENT, connect=pb.Connect(to="K7BBB", tries=1000))
    a.refused(E.WRONG_STATE, data=pb.Data(payload=b"hello"))
    a.refused(E.WRONG_STATE, disconnect=pb.Disconnect())
    a.refused(E.WRONG_STATE, abort=pb.Abort())
    a.refused(E.WRONG_STATE, identify=pb.Identify())
    # A request from a later version of the interface: field 40 does not exist yet.
    body = b"\x08" + bytes([a.modem.next_id]) + b"\xc2\x02\x00"
    a.modem.next_id += 1
    a.modem.sock.sendall(frame(body))
    while True:
        m = a.modem.read(5)
        if m.WhichOneof("msg") == "result":
            break
        a.event(m.WhichOneof("msg"), getattr(m, m.WhichOneof("msg")))
    check(m.result.error == E.UNSUPPORTED and m.result.id == a.modem.next_id - 1, "an unknown request is answered UNSUPPORTED")
    check(not a.modem.poll(0.5), "refused requests cause no events")
    check(a.kinds() == ["status"], "nothing but the first Status so far: %s" % a.kinds())
    stage("refusals are right")

    # ---- A call nobody answers.
    mark = len(a.log)
    a.ask(connect=pb.Connect(to="K7BBB", tries=2))
    a.refused(E.WRONG_STATE, connect=pb.Connect(to="K7BBB"))
    a.refused(E.WRONG_STATE, disconnect=pb.Disconnect())
    a.refused(E.WRONG_STATE, configure=pb.Configure(my_call="W6AAA"))
    a.wait("the call to fail", lambda: "disconnected" in a.kinds(mark), 40)
    a.wait("idle again", lambda: a.status[0] == S.IDLE, 5)
    k = a.kinds(mark)
    d = a.last("disconnected")
    check(d.reason == R.NO_ANSWER and d.peer == "K7BBB" and d.delivered == d.lost == d.received == 0, "NO_ANSWER")
    first = a.log[mark + k.index("status")][1]
    check(k.index("status") <= 1 and first.state == S.CALLING and first.peer == "K7BBB", "Status CALLING at once: %s" % k)
    check(k.count("transmit") == 4 and not a.keyed, "two calls, keyed and unkeyed twice: %s" % k)
    check("connected" not in k and "data" not in k, "no session was opened")
    check(k[-2:] == ["disconnected", "status"], "Disconnected, then Status IDLE: %s" % k)
    stage("an unanswered call ends NO_ANSWER")

    # ---- A cancelled call.
    mark = len(a.log)
    a.ask(connect=pb.Connect(to="K7BBB"))
    a.wait("the transmitter", lambda: a.keyed, 10)
    a.ask(abort=pb.Abort())
    a.wait("idle", lambda: a.status[0] == S.IDLE, 10)
    check(a.last("disconnected").reason == R.ABORTED, "an aborted call ends ABORTED")
    a.wait("the transmitter off", lambda: not a.keyed, 10)
    stage("a call can be cancelled")

    # ---- A session with data both ways, and more than the queue holds.
    b = Host("B", PORT_B)
    b.ask(configure=pb.Configure(my_call="K7BBB"))
    b.ask(listen=pb.Listen(enabled=True))
    b.wait("listening", lambda: b.status == (S.IDLE, "", True), 5)
    ma, mb = len(a.log), len(b.log)
    a.ask(connect=pb.Connect(to="K7BBB"))
    both(a, b, "the session", lambda: a.in_session and b.in_session, 60)
    check(not a.last("connected").incoming and b.last("connected").incoming, "who called whom")
    check(a.last("connected").peer == "K7BBB" and b.last("connected").peer == "W6AAA", "peers")
    both(a, b, "Status CONNECTED", lambda: a.status == (S.CONNECTED, "K7BBB", False) and b.status == (S.CONNECTED, "W6AAA", True), 5)
    for h, mark in ((a, ma), (b, mb)):
        k = h.kinds(mark)
        check(k.index("connected") < k.index("status", k.index("connected")), "Connected before Status CONNECTED")
    stage("connected")

    from_a, from_b = bytes_for(24000, 1), bytes_for(5000, 2)
    a.refused(E.BAD_ARGUMENT, data=pb.Data(payload=from_a[:3000]))  # over max_payload
    sent = full = 0
    b_sent = 0
    while sent < len(from_a) or b_sent < len(from_b) or a.progress[1] < len(from_a) or b.progress[1] < len(from_b) \
            or len(a.received) < len(from_b) or len(b.received) < len(from_a):
        check(time.monotonic() - t0 < 900, "the transfer took too long: A %s B %s" % (a.progress, b.progress))
        if sent < len(from_a):
            try:
                a.ask(data=pb.Data(payload=from_a[sent:sent + 2048]))
                sent += 2048
            except Refused as e:
                check(e.error == E.QUEUE_FULL, "expected QUEUE_FULL, got %s" % e)
                # The Progress we hold may be older than the Results we have had,
                # so count what was accepted from the Results.
                check(a.progress[0] <= sent, "a refused payload must not be accepted, even in part")
                check(sent - a.progress[1] > 16384 - 2048, "QUEUE_FULL with room to spare: %s of %d" % (a.progress, sent))
                full += 1
                seen = a.progress
                both(a, b, "Progress after QUEUE_FULL", lambda: a.progress != seen, 120)
        elif b_sent < len(from_b):
            # B starts late, in the middle of A's transfer.
            b.ask(data=pb.Data(payload=from_b[b_sent:b_sent + 1000]))
            b_sent += 1000
        else:
            a.modem.poll(0.05)
            b.modem.poll(0.05)
    check(full > 0, "the queue never filled: the test did not test flow control")
    check(b.received == from_a and a.received == from_b, "rule 5: bytes in order, complete, not repeated")
    check(a.progress == (24000, 24000) and b.progress == (5000, 5000), "Progress at the end")
    check("link" in a.kinds(ma) and "link" in b.kinds(mb), "Link reports")
    stage("24000 bytes one way and 5000 the other; the queue was full %d times" % full)

    # ---- Disconnect delivers first: queue more, and ask to leave at once.
    tail = bytes_for(3000, 3)
    mark = len(a.log)
    a.ask(data=pb.Data(payload=tail[:2000]))
    a.ask(data=pb.Data(payload=tail[2000:]))
    a.ask(disconnect=pb.Disconnect())
    a.refused(E.WRONG_STATE, data=pb.Data(payload=b"too late"))
    a.ask(disconnect=pb.Disconnect())  # asking twice is harmless
    both(a, b, "the close", lambda: not a.in_session and not b.in_session and a.status[0] == S.IDLE and b.status[0] == S.IDLE, 120)
    da, db = a.last("disconnected"), b.last("disconnected")
    check((da.reason, da.delivered, da.lost, da.received) == (R.CLOSED_BY_HOST, 27000, 0, 5000), "A's Disconnected: %s" % da)
    check((db.reason, db.delivered, db.lost, db.received) == (R.CLOSED_BY_PEER, 5000, 0, 27000), "B's Disconnected: %s" % db)
    check(b.received == from_a + tail, "rule 3: what was queued before Disconnect arrived")
    k = a.kinds(mark)
    check(a.log[mark + k.index("status")][1].state == S.CLOSING, "Status CLOSING after Disconnect")
    check(k[-2:] == ["disconnected", "status"] or k[-3:-1] == ["disconnected", "status"], "Disconnected, then Status IDLE: %s" % k[-5:])
    check(b.status == (S.IDLE, "", True), "the called station listens again")
    quiet_a, quiet_b = len(a.log), len(b.log)
    both(a, b, "the transmitters off", lambda: not a.keyed and not b.keyed, 20)
    stage("Disconnect delivered 3000 queued bytes, then closed")

    # ---- A second session on the same connections, the other way, cut short.
    a.ask(listen=pb.Listen(enabled=True))
    b.ask(connect=pb.Connect(to="W6AAA", tries=5))
    both(a, b, "the second session", lambda: a.in_session and b.in_session, 60)
    for h, q in ((a, quiet_a), (b, quiet_b)):
        between = [k for k in h.kinds(q)[:h.kinds(q).index("connected")] if k in ("data", "progress", "link", "disconnected")]
        check(not between, "rule 2: nothing about a session after its Disconnected: %s" % between)
    check(a.last("connected").incoming and not b.last("connected").incoming, "who called whom, second time")
    big = bytes_for(12000, 4)
    for i in range(0, len(big), 2000):
        b.ask(data=pb.Data(payload=big[i:i + 2000]))
    a.ask(identify=pb.Identify())
    both(a, b, "some of it to arrive", lambda: len(a.received) >= 1500, 120)
    b.ask(abort=pb.Abort())
    both(a, b, "the abort", lambda: not a.in_session and not b.in_session, 60)
    da, db = a.last("disconnected"), b.last("disconnected")
    check(db.reason == R.ABORTED and db.lost > 0 and db.delivered + db.lost == 12000, "B's Disconnected: %s" % db)
    check(da.reason == R.CLOSED_BY_PEER and da.received == len(a.received), "A's Disconnected: %s" % da)
    check(big.startswith(a.received) and db.delivered <= len(a.received), "what arrived is the start of what was sent, and no less than B was told")
    if db.delivered != len(a.received):
        print("         (B was told %d delivered; %d arrived)" % (db.delivered, len(a.received)))
    stage("an abort lost %d of 12000 bytes and said so" % db.lost)

    # ---- A host that vanishes takes its session with it.
    both(a, b, "idle", lambda: a.status[0] == S.IDLE and b.status[0] == S.IDLE and not a.keyed and not b.keyed, 30)
    b.ask(connect=pb.Connect(to="W6AAA"))
    both(a, b, "the third session", lambda: a.in_session and b.in_session, 60)
    b.modem.close()
    a.wait("the other station to leave", lambda: not a.in_session, 150)
    check(a.last("disconnected").reason in (R.CLOSED_BY_PEER, R.TIMED_OUT), "A is told the session ended")
    stage("a vanished host's session ended: %s" % R.Reason.Name(a.last("disconnected").reason))
    time.sleep(0.5)
    b2 = Host("B2", PORT_B)
    b2.wait("the first Status", lambda: b2.status is not None, 5)
    # The station may still be saying goodbye for the host that left.
    check(b2.status in ((S.IDLE, "", False), (S.CLOSING, "W6AAA", False)), "what the next host finds: %s" % (b2.status,))
    b2.refused(E.WRONG_STATE, data=pb.Data(payload=b"not mine to add to"))
    b2.wait("an idle station", lambda: b2.status == (S.IDLE, "", False) and not b2.keyed, 30)
    check(set(b2.kinds()) <= {"status", "transmit", "heard"}, "it hears nothing of the last host's session: %s" % b2.kinds())
    # The call sign is the station's, and stays.
    b2.ask(listen=pb.Listen(enabled=True))
    stage("a new host can take over")


if __name__ == "__main__":
    main()
