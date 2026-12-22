"""Ratchet link simulator: rate adaptation vs hybrid ARQ on a fading HF channel.

A link-level abstraction of a generic adaptive HF data link. Everything in the
model is either a textbook construction or our own assumption; the only
figures tied to a real modem are a handful of headline numbers its author has
published (see "Calibration"). It is not a model of any particular program's
internals.

Channel
    Two equal-power paths TAU_D apart, each Rayleigh with a Gaussian Doppler
    spectrum of two-sigma spread fd (the Watterson model, as in ITU-R F.1487).
    Sampled every DT seconds on NF frequencies across the band.

Speed ladder
    Levels are spaced STEP_DB apart in threshold SNR. Each level carries
    W * log2(1 + snr_cell / GAP) bit/s, the usual "gap to capacity" model of a
    practical coded modem. Every level uses a rate-CODE_RATE code punctured
    from a rate-MOTHER_RATE mother code, so a cell can hold at most
    1 / CODE_RATE times the level's rate.

Decoding
    A frame decodes iff the mean over its cells of log2(1 + snr_cell / GAP),
    capped at what the constellation holds, reaches the level's rate. On a
    non-fading channel every level decodes exactly at its threshold.

Calibration (published by the modem's author)
    Frame length 5.2 s and a sub-second acknowledgement: "VARA HF Modem
    Specification", revision 2.0.0, EA5HVK, April 2018. GAP_DB = 8.5 puts the
    top levels at about 7000 bit/s in 2300 Hz and 1600 bit/s in 500 Hz, close
    to the 7050 and 1540 bit/s the author quotes for those bandwidths.

Schemes
    discard     level = last frame's SNR minus the best fixed margin; a failed
                frame is resent and the failed copy thrown away
    chase_same  as discard (same margin), but the receiver adds the soft values
                of the resend to the failed copy
    chase       combining, with the margin retuned for it
    ir          incremental redundancy: on failure send a quarter, half or
                whole frame of extra parity; margin retuned

Usage: python3 ratchet_sim.py [processes]   (writes results.json beside this file)
"""
import json
import os
import sys
from multiprocessing import Pool

import numpy as np

DT, DUR, NF, TAU_D = 0.05, 20000.0, 8, 1e-3
T_F, T_O, LEAD = 5.2, 1.0, 0.1          # frame, turnaround + ACK, increment lead-in (s)
GAP_DB, STEP_DB = 8.5, 2.0
CODE_RATE, MOTHER_RATE = 0.5, 1.0 / 3.0
# bandwidth (Hz): lowest and highest threshold SNR (dB in 3 kHz)
LADDERS = {2300: (-14.0, 16.0), 500: (-14.0, 10.0)}
MARGINS = [-14, -12, -10, -8, -6, -4, -3, -2, -1, 0, 1, 2, 3, 4, 6]


def channel(fd, W, seed, tau_d=TAU_D, dur=DUR, dt=DT, nf=NF):
    """Power gain |H(t, f)|^2 with unit mean, shape (time, frequency)."""
    n = int(dur / dt)
    rng = np.random.default_rng(seed)
    f = np.fft.fftfreq(n, dt)
    S = np.exp(-f ** 2 / (2 * (fd / 2) ** 2))
    hs = []
    for _ in range(2):
        w = rng.standard_normal(n) + 1j * rng.standard_normal(n)
        h = np.fft.ifft(np.sqrt(S) * w)
        hs.append(h / np.sqrt(2 * np.mean(np.abs(h) ** 2)))
    fr = np.linspace(-W / 2, W / 2, nf)
    H = hs[0][:, None] + hs[1][:, None] * np.exp(-2j * np.pi * fr[None, :] * tau_d)
    return np.abs(H) ** 2


class Link:
    def __init__(self, bw, fd, snr_db, seed=1, tau_d=TAU_D, step_db=STEP_DB, gap_db=GAP_DB,
                 code_rate=CODE_RATE, max_step=None, dur=DUR, dt=DT, nf=NF):
        lo, hi = LADDERS[bw]
        gap = 10 ** (gap_db / 10)
        self.W = float(bw)
        self.dur, self.dt = dur, dt
        self.max_step = max_step                       # levels one ACK can move; None = any
        self.thr = np.arange(lo, hi + 0.01, step_db)
        self.snr_db = snr_db
        self.c = 3000.0 / self.W                       # SNR in 3 kHz -> SNR per cell
        self.k = gap / self.c
        self.ireq = np.log2(1 + self.c * 10 ** (self.thr / 10) / gap)   # bit/s/Hz
        self.top = len(self.thr) - 1
        if isinstance(code_rate, (tuple, list)):       # (bottom, top): rises along the ladder
            rate = np.linspace(code_rate[0], code_rate[1], self.top + 1)
        else:
            rate = np.full(self.top + 1, float(code_rate))
        self.cap = self.ireq / rate
        self.pay = self.ireq * self.W * T_F            # bits per frame
        self.ucap = rate / MOTHER_RATE                 # frames of distinct coded bits, per level
        self.n = int(round(T_F / dt))
        self.g = channel(fd, self.W, seed, tau_d, dur, dt, nf)
        self.x = self.c * 10 ** (snr_db / 10) / gap    # cell SNR / gap at unit gain
        info = np.log2(1 + self.x * self.g)
        self.cu = np.concatenate([[0.0], np.cumsum(info.mean(axis=1))])
        self.cs = [np.concatenate([[0.0], np.cumsum(np.minimum(info, cap).mean(axis=1))])
                   for cap in self.cap]

    def tx(self, l, t, frac=1.0):
        """Returns (decodable information, receiver's SNR estimate in dB, i0, n)."""
        i0 = int(t / self.dt)
        n = max(1, int(round(frac * self.n)))
        I = (self.cs[l][i0 + n] - self.cs[l][i0]) / n
        iu = (self.cu[i0 + n] - self.cu[i0]) / n
        snr = 10 * np.log10(max(2 ** iu - 1, 1e-12) * self.k)
        return I, snr, i0, n

    def select(self, snr, M, prev=None):
        ok = np.nonzero(self.thr + M <= snr)[0]
        l = int(ok[-1]) if len(ok) else 0
        if prev is not None and self.max_step is not None:
            l = min(max(l, prev - self.max_step), prev + self.max_step)
        return l

    def comb(self, l, acc):
        return np.minimum(np.log2(1 + self.x * acc), self.cap[l]).mean()

    def sim(self, mode, M):
        t, bits, sent, lost = 0.0, 0.0, 0, 0
        l = self.select(self.snr_db, M)
        while t < self.dur - 70:
            I, snr, i0, n = self.tx(l, t)
            t += T_F + T_O
            sent += 1
            if I >= self.ireq[l]:
                bits += self.pay[l]
            else:
                lost += 1
                if mode == "chase":
                    acc = self.g[i0:i0 + n].copy()
                    for _ in range(5):
                        _, snr, j0, _ = self.tx(l, t)
                        t += T_F + T_O
                        acc += self.g[j0:j0 + n]
                        if self.comb(l, acc) >= self.ireq[l]:
                            bits += self.pay[l]
                            break
                elif mode == "ir":
                    acc, units, last = I, 1.0, I
                    for _ in range(8):
                        need = self.ireq[l] - acc
                        q = next((q for q in (0.25, 0.5, 1.0) if q * max(last, 1e-6) >= need), 1.0)
                        I2, snr, _, _ = self.tx(l, t, q)
                        t += q * T_F + LEAD + T_O
                        fresh = min(q, max(self.ucap[l] - units, 0.0))
                        rep = q - fresh                 # repeated bits: energy adds
                        iavg = acc / min(units, self.ucap[l])
                        both = min(np.log2(2 ** iavg + 2 ** I2 - 1), self.cap[l])
                        acc += fresh * I2 + rep * max(both - iavg, 0.0)
                        units += q
                        last = I2
                        if acc >= self.ireq[l]:
                            bits += self.pay[l]
                            break
            l = self.select(snr, M, l)
        return bits / t, lost / sent


def run(args, **kw):
    bw, fd, snr = args
    L = Link(bw, fd, snr, **kw)
    out = {"bw": bw, "fd": fd, "snr": snr}
    for mode in ("discard", "chase", "ir"):
        res = [(L.sim(mode, M), M) for M in MARGINS]
        (thr, loss), M = max(res, key=lambda r: r[0][0])
        out[mode], out[mode + "_M"], out[mode + "_loss"] = thr, M, loss
    out["chase_same"], _ = L.sim("chase", out["discard_M"])
    return out


if __name__ == "__main__":
    fds = [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0]
    snrs = [-12, -6, 0, 6, 12, 18]
    jobs = [(bw, fd, s) for bw in (500, 2300) for fd in fds for s in snrs]
    with Pool(int(sys.argv[1]) if len(sys.argv) > 1 else 2) as p:
        res = p.map(run, jobs, chunksize=1)
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "results.json")
    json.dump(res, open(out, "w"), indent=1)
    print("done", len(res))
