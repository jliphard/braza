#!/usr/bin/env python3
"""Tests transmitter keying without a transmitter: two modems hold a session
through the simulated ionosphere in real time, each keying a stand-in for
Hamlib's rigctld that writes down when it was keyed.

    cargo build --release
    python3 ptt_test.py          (about a minute; no packages needed)
"""
import os
import signal
import socket
import subprocess
import sys
import threading
import time

ROOT = os.path.dirname(os.path.abspath(__file__))
BIN = os.path.join(ROOT, "target", "release")
CHANNEL = 7465


class Rig:
    """Answers `T 1` and `T 0` as rigctld does, and keeps the times."""

    def __init__(self):
        self.server = socket.socket()
        self.server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.server.bind(("127.0.0.1", 0))
        self.server.listen(4)
        self.port = self.server.getsockname()[1]
        self.log = []  # (time, keyed)
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        while True:
            conn, _ = self.server.accept()
            threading.Thread(target=self.talk, args=(conn,), daemon=True).start()

    def talk(self, conn):
        for line in conn.makefile("r"):
            if line.strip() in ("T 1", "T 0"):
                self.log.append((time.monotonic(), line.strip() == "T 1"))
                conn.sendall(b"RPRT 0\n")
            else:
                conn.sendall(b"RPRT -1\n")

    def keyed(self):
        return bool(self.log) and self.log[-1][1]

    def spans(self):
        """(start, end) of each time the transmitter was keyed."""
        out, start = [], None
        for t, on in self.log:
            if on and start is None:
                start = t
            elif not on and start is not None:
                out.append((start, t))
                start = None
        return out


def modem(*args):
    return subprocess.Popen([os.path.join(BIN, "ratchet-modem"), "--channel", "127.0.0.1:%d" % CHANNEL, "--quiet", *args],
                            stderr=subprocess.DEVNULL)


def main():
    global CHANNEL
    sent, got = "/tmp/ratchet_ptt_sent", "/tmp/ratchet_ptt_got"
    with open(sent, "wb") as f:
        f.write(bytes((i * 37 + (i >> 7)) % 256 for i in range(2500)))
    a, b = Rig(), Rig()
    chan = subprocess.Popen([os.path.join(BIN, "ratchet-channel"), "--port", str(CHANNEL), "--snr", "20", "--doppler", "0.2",
                             "--realtime", "--quiet"])
    procs = [chan]
    try:
        time.sleep(0.3)
        procs.append(modem("--role", "recv", "--mycall", "K7BBB", "--recv", got, "--rigctld", "127.0.0.1:%d" % b.port))
        time.sleep(0.2)
        caller = modem("--role", "send", "--mycall", "W6AAA", "--call", "K7BBB", "--send", sent, "--linger", "2",
                       "--rigctld", "127.0.0.1:%d" % a.port, "--ptt-lead-ms", "120", "--ptt-tail-ms", "80")
        procs.append(caller)
        assert caller.wait(timeout=120) == 0, "the calling modem failed"
        time.sleep(1.0)
        assert open(got, "rb").read() == open(sent, "rb").read(), "the file did not arrive intact"
        for name, rig in (("caller", a), ("listener", b)):
            assert rig.log and not rig.log[0][1], "%s: the first command must unkey" % name
            flips = [on for _, on in rig.log[1:]]
            # Unkeying twice is harmless, and the modem does it when it stops.
            assert not any(x and y for x, y in zip(flips, flips[1:])), "%s: keyed twice in a row" % name
            assert not rig.keyed(), "%s: left keyed at the end" % name
            assert len(rig.spans()) >= 4, "%s: keyed only %d times" % (name, len(rig.spans()))
            longest = max(e - s for s, e in rig.spans())
            assert longest < 7.0, "%s: keyed for %.1f s at a stretch" % (name, longest)
        # Each station has to be receiving again before the other's audio
        # starts. With a 120 ms lead on one side and 100 ms on the other, the
        # keyed periods may touch, but one must never sit inside the other.
        overlap = 0.0
        for s1, e1 in a.spans():
            for s2, e2 in b.spans():
                overlap = max(overlap, min(e1, e2) - max(s1, s2))
        assert overlap < 0.15, "both transmitters keyed together for %.0f ms" % (overlap * 1000)
        print("session: %d and %d transmissions keyed and unkeyed, longest %.1f s, largest overlap %.0f ms"
              % (len(a.spans()), len(b.spans()), longest, max(overlap, 0) * 1000))

        # Interrupting a modem in mid-transmission must unkey its transmitter.
        # A fresh pair: this caller calls a station that is not there.
        for p in procs:
            p.kill()
        CHANNEL += 1
        procs.append(subprocess.Popen([os.path.join(BIN, "ratchet-channel"), "--port", str(CHANNEL), "--snr", "20",
                                       "--realtime", "--quiet"]))
        time.sleep(0.3)
        procs.append(modem("--role", "recv", "--mycall", "K7BBB"))
        c = Rig()
        lone = modem("--role", "send", "--mycall", "W6AAA", "--call", "N0ONE", "--text", "anyone",
                     "--rigctld", "127.0.0.1:%d" % c.port)
        procs.append(lone)
        end = time.monotonic() + 15
        while not c.keyed():
            assert time.monotonic() < end, "the lone caller never keyed"
            time.sleep(0.01)
        time.sleep(0.3)
        interrupted = time.monotonic()
        lone.send_signal(signal.SIGINT)
        lone.wait(timeout=5)
        time.sleep(0.2)
        assert not c.keyed(), "an interrupted modem left its transmitter keyed"
        unkeyed = next(t for t, on in c.log if not on and t >= interrupted)
        print("interrupt: the transmitter was unkeyed %.0f ms after Ctrl-C" % ((unkeyed - interrupted) * 1000))

        # A rigctld that is not there is reported at once, before any audio.
        gone = subprocess.run([os.path.join(BIN, "ratchet-modem"), "--role", "recv", "--channel", "127.0.0.1:%d" % CHANNEL,
                               "--rigctld", "127.0.0.1:1"], capture_output=True, timeout=10)
        assert gone.returncode != 0 and b"rigctld" in gone.stderr, "a missing rigctld was not reported"
        print("a missing rigctld is refused at start-up")
        print("keying: all checks passed")
    finally:
        for p in procs:
            p.kill()


if __name__ == "__main__":
    sys.exit(main())
