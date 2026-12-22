"""A minimal OFDM modem with hybrid ARQ, simulated at sample level.

This is a test modem of our own design. It is not compatible with any existing
modem and is not meant to be: its job is to check the link-level results of
ratchet_sim.py with a real waveform, a real channel estimate and a real decoder.

Waveform   complex baseband at 4 kHz; 128-point FFT (31.25 Hz spacing, 32 ms
           symbol) with an 8 ms cyclic prefix; 61 carriers (1.9 kHz); every
           fourth carrier is a pilot.
Frame      125 symbols (5 s). 270 cells, scattered through the frame, carry a
           24-bit header at very low rate; the rest carry payload.
Code       rate-1/3 convolutional code, constraint length 7 (133, 171, 165),
           soft-decision Viterbi decoding. Coded bits sit in a circular buffer
           ordered so any prefix is evenly spread; a transmission sends the
           next stretch of the buffer.
Levels     QPSK at rates 1/12 to 5/6 and 16-QAM at rates 1/2 to 5/6. Rates
           below 1/3 wrap the buffer, which repeats bits.
Hybrid ARQ the receiver keeps one soft value per bit of the rate-1/3 code and
           adds every transmission into it. Chase combining resends the same
           stretch; incremental redundancy sends the next stretch.

Still ideal in this stage: symbol timing and carrier frequency, the noise
level (assumed known to the receiver), and the acknowledgements.

Usage: python3 modem.py [processes]   (writes modem_results.json beside this file)
"""
import ctypes
import json
import os
import subprocess
import sys
import tempfile
from multiprocessing import Pool

import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))

FS, NFFT, NCP = 4000, 128, 32
SYM = NFFT + NCP                       # 160 samples = 40 ms
NUSED, PILOT_STEP = 61, 4
BINS = np.arange(-30, 31)
PIL = np.arange(0, NUSED, PILOT_STEP)
DAT = np.setdiff1d(np.arange(NUSED), PIL)
NSYM = 125                             # symbols in a full frame (5 s)
HDR_BITS, HDR_REP = 24, 6
HDR_CELLS = 3 * (HDR_BITS + 6) * HDR_REP // 2
T_PRE, T_O = 0.1, 1.0                  # preamble; turnaround + ACK (s)
TAU_D, DT_TAP = 1e-3, 0.02
SCALE = NFFT / np.sqrt(NUSED)          # unit mean power in the time domain
G = (0o133, 0o171, 0o165)
LEVELS = [("QPSK", 1 / 12), ("QPSK", 1 / 6), ("QPSK", 1 / 3), ("QPSK", 1 / 2), ("QPSK", 2 / 3),
          ("QPSK", 3 / 4), ("QPSK", 5 / 6), ("16QAM", 1 / 2), ("16QAM", 2 / 3), ("16QAM", 3 / 4),
          ("16QAM", 5 / 6)]
BPS = {"QPSK": 2, "16QAM": 4}
MARGINS = [-6, -4, -3, -2, -1, 0, 1, 2, 3, 4]


# ---------------------------------------------------------------- decoder
def _load_c():
    src = os.path.join(HERE, "viterbi.c")
    lib = os.path.join(tempfile.gettempdir(), "ratchet_viterbi_%d.so" % os.getuid())
    try:
        if not os.path.exists(lib) or os.path.getmtime(lib) < os.path.getmtime(src):
            subprocess.run(["cc", "-O3", "-shared", "-fPIC", src, "-o", lib], check=True,
                           capture_output=True)
        f = ctypes.CDLL(lib).viterbi
        f.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
        return f
    except Exception:
        return None


_C = _load_c()
_NS = np.arange(64)
_PREV = [((_NS << 1) | b) & 63 for b in (0, 1)]
_SIGN = [np.array([[1.0 - 2.0 * (bin(((((ns >> 5) & 1) << 6) | p[ns]) & g).count("1") & 1)
                    for g in G] for ns in range(64)]) for p in _PREV]


def viterbi_py(llr, n):
    """Same algorithm as viterbi.c, in numpy. Slow; used when no C compiler is found."""
    pm = np.full(64, -1e30)
    pm[0] = 0.0
    dec = np.empty((n, 64), np.uint8)
    L = np.asarray(llr, np.float64).reshape(n, 3)
    for t in range(n):
        m0 = pm[_PREV[0]] + _SIGN[0] @ L[t]
        m1 = pm[_PREV[1]] + _SIGN[1] @ L[t]
        dec[t] = m1 > m0
        pm = np.maximum(m0, m1)
    out = np.empty(n, np.uint8)
    s = 0
    for t in range(n - 1, -1, -1):
        out[t] = (s >> 5) & 1
        s = ((s << 1) | dec[t, s]) & 63
    return out


def viterbi(llr, n):
    if _C is None:
        return viterbi_py(llr, n)
    llr = np.ascontiguousarray(llr, np.float32)
    out = np.empty(n, np.uint8)
    _C(llr.ctypes.data, n, out.ctypes.data)
    return out


def encode(info):
    """Rate-1/3 mother codeword, laid out as [bit0 of each step, bit1, bit2] interleaved by step."""
    u = np.concatenate([info, np.zeros(6, np.uint8)]).astype(np.int64)
    v = [np.convolve(u, [(g >> (6 - i)) & 1 for i in range(7)])[:len(u)] & 1 for g in G]
    return np.stack(v, axis=1).reshape(-1).astype(np.uint8)


def buffer_order(n):
    """Positions in the mother codeword, in sending order: stream 0, then 1, then 2,
    each stepped by the golden ratio so that any prefix is spread evenly."""
    step = int(round(n * 0.6180339887))
    while np.gcd(step, n) != 1:
        step += 1
    t = (np.arange(n) * step) % n
    return np.concatenate([3 * t + j for j in range(3)])


# ---------------------------------------------------------------- waveform
QPSK_L = np.array([1.0, -1.0]) / np.sqrt(2)             # bit 0 -> +, bit 1 -> -
QAM_L = np.array([-3.0, -1.0, 3.0, 1.0]) / np.sqrt(10)  # bits 00, 01, 10, 11 (Gray)


def map_bits(bits, bps):
    if bps == 2:
        b = bits.reshape(-1, 2)
        return QPSK_L[b[:, 0]] + 1j * QPSK_L[b[:, 1]]
    b = bits.reshape(-1, 4)
    return QAM_L[2 * b[:, 0] + b[:, 1]] + 1j * QAM_L[2 * b[:, 2] + b[:, 3]]


def demap(z, w, bps):
    """Max-log soft values. z: equalised cells; w: |H|^2 / noise variance per cell."""
    if bps == 2:
        a = 4 / np.sqrt(2)
        return np.stack([a * z.real * w, a * z.imag * w], axis=1).reshape(-1)
    out = []
    for x in (z.real, z.imag):
        d = (x[:, None] - QAM_L[None, :]) ** 2            # distance to levels 00, 01, 10, 11
        out.append((np.minimum(d[:, 2], d[:, 3]) - np.minimum(d[:, 0], d[:, 1])) * w)
        out.append((np.minimum(d[:, 1], d[:, 3]) - np.minimum(d[:, 0], d[:, 2])) * w)
    return np.stack(out, axis=1).reshape(-1)


_W = np.zeros((NUSED, len(PIL)))                         # linear interpolation across carriers
for c in range(NUSED):
    i = min(c // PILOT_STEP, len(PIL) - 2)
    f = (c - PIL[i]) / PILOT_STEP
    _W[c, i], _W[c, i + 1] = 1 - f, f
_LAYOUT = {}


def layout(nsym, bps):
    """Which data cells carry the header, and the bit interleaver, for a transmission."""
    key = (nsym, bps)
    if key not in _LAYOUT:
        rng = np.random.default_rng(1000 * nsym + bps)
        cells = nsym * len(DAT)
        hdr = np.sort(rng.choice(cells, HDR_CELLS, replace=False))
        pay = np.setdiff1d(np.arange(cells), hdr)
        pil = (1 - 2 * rng.integers(0, 2, (nsym, len(PIL))) + 1j * (1 - 2 * rng.integers(0, 2, (nsym, len(PIL))))) / np.sqrt(2)
        _LAYOUT[key] = (hdr, pay, rng.permutation(len(pay) * bps), pil)
    return _LAYOUT[key]


def payload_bits(nsym, bps):
    return (nsym * len(DAT) - HDR_CELLS) * bps


def transmit(hdr_code, bits, nsym, bps):
    hdr, pay, perm, pil = layout(nsym, bps)
    grid = np.zeros((nsym, NUSED), complex)
    grid[:, PIL] = pil
    cells = np.zeros(nsym * len(DAT), complex)
    cells[hdr] = map_bits(np.tile(hdr_code, HDR_REP), 2)
    il = np.empty_like(bits)
    il[perm] = bits
    cells[pay] = map_bits(il, bps)
    grid[:, DAT] = cells.reshape(nsym, len(DAT))
    X = np.zeros((nsym, NFFT), complex)
    X[:, BINS % NFFT] = grid
    x = np.fft.ifft(X, axis=1) * SCALE
    return np.concatenate([x[:, -NCP:], x], axis=1).reshape(-1)


def receive(y, nsym, bps, noise_bin):
    """Returns (header soft values, payload soft values, SNR estimate in dB in 3 kHz)."""
    hdr, pay, perm, pil = layout(nsym, bps)
    Y = np.fft.fft(y.reshape(nsym, SYM)[:, NCP:], axis=1)[:, BINS % NFFT] / SCALE
    Hp = Y[:, PIL] / pil
    pad = np.concatenate([Hp[:1], Hp, Hp[-1:]])           # average each pilot over 3 symbols
    H = ((pad[:-2] + pad[1:-1] + pad[2:]) / 3) @ _W.T
    g = np.abs(H[:, DAT]) ** 2
    z = (np.conj(H[:, DAT]) * Y[:, DAT] / np.maximum(g, 1e-12)).reshape(-1)
    w = (g / noise_bin).reshape(-1)
    hl = demap(z[hdr], w[hdr], 2).reshape(HDR_REP, -1).sum(axis=0)
    pl = demap(z[pay], w[pay], bps)[perm]
    gamma = np.maximum(g - noise_bin / 3, 0) / noise_bin  # remove the estimate's own noise
    snr = 10 * np.log10(max(2 ** np.mean(np.log2(1 + gamma)) - 1, 1e-9) / 1.5)
    return hl, pl, snr


# ---------------------------------------------------------------- channel
class Channel:
    """Two equal-power Rayleigh paths TAU_D apart with Gaussian Doppler spread fd.
    fd = 0 gives a steady single path, used to calibrate the levels."""

    def __init__(self, fd, snr_db, dur, seed=1):
        self.rng = np.random.default_rng(seed + 7919)
        self.sigma2 = 10 ** (-snr_db / 10) * FS / 3000.0   # noise variance per sample
        self.noise_bin = self.sigma2 / 2                    # per carrier after the receiver FFT
        self.d = int(round(TAU_D * FS))
        self.h = None
        if fd > 0:
            n = int(dur / DT_TAP) + 2
            rng = np.random.default_rng(seed)
            f = np.fft.fftfreq(n, DT_TAP)
            S = np.exp(-f ** 2 / (2 * (fd / 2) ** 2))
            self.h = []
            for _ in range(2):
                w = rng.standard_normal(n) + 1j * rng.standard_normal(n)
                h = np.fft.ifft(np.sqrt(S) * w)
                self.h.append(h / np.sqrt(2 * np.mean(np.abs(h) ** 2)))

    def apply(self, x, t0):
        if self.h is None:
            y = x.copy()
        else:
            ts = (t0 + np.arange(len(x)) / FS) / DT_TAP
            i = np.arange(int(ts[0]), int(ts[-1]) + 2)
            taps = [np.interp(ts, i, h[i].real) + 1j * np.interp(ts, i, h[i].imag) for h in self.h]
            y = taps[0] * x
            y[self.d:] += taps[1][self.d:] * x[:-self.d]
        n = self.rng.standard_normal(len(x)) + 1j * self.rng.standard_normal(len(x))
        return y + n * np.sqrt(self.sigma2 / 2)


# ---------------------------------------------------------------- link
class Packet:
    def __init__(self, level, rng):
        self.level = level
        mod, rate = LEVELS[level]
        self.bps = BPS[mod]
        self.k = int(rate * payload_bits(NSYM, self.bps)) - 6
        self.info = rng.integers(0, 2, self.k, dtype=np.uint8)
        self.code = encode(self.info)
        self.order = buffer_order(self.k + 6)
        self.soft = np.zeros(len(self.code), np.float32)
        self.sent = 0                                       # position in the circular buffer


def send(ch, pkt, t, nsym, start, rng, combine):
    """One transmission. Returns (decoded ok, header ok, SNR estimate)."""
    nb = payload_bits(nsym, pkt.bps)
    pos = pkt.order[(start + np.arange(nb)) % len(pkt.order)]
    hdr_info = rng.integers(0, 2, HDR_BITS, dtype=np.uint8)
    y = ch.apply(transmit(encode(hdr_info), pkt.code[pos], nsym, pkt.bps), t)
    hl, pl, snr = receive(y, nsym, pkt.bps, ch.noise_bin)
    if not np.array_equal(viterbi(hl, HDR_BITS + 6)[:HDR_BITS], hdr_info):
        return False, False, snr                            # frame not identified: nothing to combine
    if not combine:
        pkt.soft[:] = 0
    np.add.at(pkt.soft, pos, pl.astype(np.float32))
    ok = np.array_equal(viterbi(pkt.soft, pkt.k + 6)[:pkt.k], pkt.info)
    return ok, True, snr


def airtime(nsym):
    return nsym * SYM / FS + T_PRE + T_O


def select(thr, snr, M):
    ok = np.nonzero(np.asarray(thr) + M <= snr)[0]
    return int(ok[-1]) if len(ok) else 0


def simulate(fd, snr_db, mode, M, thr, dur=4000.0, seed=1):
    """mode: discard | chase | ir. Returns throughput (bit/s) and first-transmission loss."""
    ch = Channel(fd, snr_db, dur + 60, seed)
    rng = np.random.default_rng(seed + 1)
    t, bits, sent, lost, missed = 0.0, 0, 0, 0, 0
    level = select(thr, snr_db, M)
    while t < dur:
        pkt = Packet(level, rng)
        ok, hdr, snr = send(ch, pkt, t, NSYM, 0, rng, True)
        t += airtime(NSYM)
        sent += 1
        missed += not hdr
        if not ok:
            lost += 1
            start = payload_bits(NSYM, pkt.bps)
            for attempt in range(5):
                if mode == "discard":
                    ok, _, snr = send(ch, pkt, t, NSYM, 0, rng, False)
                    nsym = NSYM
                elif mode == "chase":
                    ok, _, snr = send(ch, pkt, t, NSYM, 0, rng, True)
                    nsym = NSYM
                else:                                       # a quarter, then a half, then whole frames
                    nsym = (31, 62, 125, 125, 125)[attempt]
                    ok, _, snr = send(ch, pkt, t, nsym, start, rng, True)
                    start += payload_bits(nsym, pkt.bps)
                t += airtime(nsym)
                if ok or mode == "discard":
                    break
        if ok:
            bits += pkt.k
        level = select(thr, snr, M)
    return bits / t, lost / sent, missed / sent


def calibrate(frames=40):
    """Threshold of each level on a steady channel: lowest SNR (0.5 dB steps) with at most
    10% frame loss here and at the next step up."""
    thr = []
    for level in range(len(LEVELS)):
        snr = (thr[-1] - 1.0) if thr else -14.0
        good = 0
        while True:
            ch, rng, fail = Channel(0, snr, 0, seed=level), np.random.default_rng(level), 0
            for _ in range(frames):
                ok, _, _ = send(ch, Packet(level, rng), 0.0, NSYM, 0, rng, True)
                fail += not ok
            good = good + 1 if fail <= 0.1 * frames else 0
            if good == 2:
                thr.append(snr - 0.5)
                break
            snr += 0.5
    return thr


def _job(a):
    fd, snr, mode, M, thr = a
    return (fd, snr, mode, M) + simulate(fd, snr, mode, M, thr)


if __name__ == "__main__":
    thr = calibrate()
    k = [Packet(l, np.random.default_rng(0)).k for l in range(len(LEVELS))]
    fds, snrs = [0.05, 0.1, 0.2, 0.5, 1.0], [0, 6]
    jobs = [(fd, s, mode, M, thr) for fd in fds for s in snrs
            for mode in ("discard", "chase", "ir") for M in MARGINS]
    with Pool(int(sys.argv[1]) if len(sys.argv) > 1 else 2) as p:
        runs = p.map(_job, jobs, chunksize=1)
    points = []
    for fd in fds:
        for s in snrs:
            pt = {"fd": fd, "snr": s}
            for mode in ("discard", "chase", "ir"):
                r = max((r for r in runs if r[:3] == (fd, s, mode)), key=lambda r: r[4])
                pt[mode], pt[mode + "_M"], pt[mode + "_loss"], pt[mode + "_missed"] = r[4], r[3], r[5], r[6]
            pt["chase_same"] = next(r[4] for r in runs if r[:4] == (fd, s, "chase", pt["discard_M"]))
            points.append(pt)
    out = {"levels": [{"modulation": m, "rate": r, "info_bits": kk, "threshold_db": t}
                      for (m, r), kk, t in zip(LEVELS, k, thr)],
           "c_decoder": _C is not None, "points": points}
    json.dump(out, open(os.path.join(HERE, "modem_results.json"), "w"), indent=1)
    print("done", len(points))
