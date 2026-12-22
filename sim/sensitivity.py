"""Sensitivity runs for the Ratchet link simulator.

Varies, one at a time, the assumptions the main grid holds fixed:
  - the channel realisation (five seeds), to size the noise on every figure
  - ladder spacing, capacity gap and code rate, including a code rate that rises
    from the slowest level to the fastest (also run over the whole main grid)
  - how far one acknowledgement may move the speed level
and runs the ten representative channels of Recommendation ITU-R F.1487
(differential delay and two-sigma Doppler spread; two equal-power paths).

Usage: python3 sensitivity.py [processes]   (writes sensitivity.json beside this file)
"""
import json
import math
import os
import sys
from multiprocessing import Pool

import ratchet_sim as b

BW = 2300
FDS = [0.05, 0.1, 0.2, 0.5, 1.0]
SNRS = [-6, 0, 6, 12]

VARIANTS = {
    "base": {},
    "seed 2": {"seed": 2}, "seed 3": {"seed": 3}, "seed 4": {"seed": 4}, "seed 5": {"seed": 5},
    "ladder 1 dB": {"step_db": 1.0}, "ladder 3 dB": {"step_db": 3.0}, "ladder 4 dB": {"step_db": 4.0},
    "gap 6 dB": {"gap_db": 6.0}, "gap 11 dB": {"gap_db": 11.0},
    "code rate 1/3": {"code_rate": 1.0 / 3.0}, "code rate 3/4": {"code_rate": 0.75},
    "code rate 1/3 to 3/4": {"code_rate": (1.0 / 3.0, 0.75)},
    "code rate 1/3 to 5/6": {"code_rate": (1.0 / 3.0, 5.0 / 6.0)},
    "one level per ACK": {"max_step": 1}, "two levels per ACK": {"max_step": 2},
}

# ITU-R F.1487, Annex 3: (name, differential delay ms, frequency spread Hz)
ITU = [
    ("low latitude, quiet", 0.5, 0.5), ("low latitude, moderate", 2, 1.5),
    ("low latitude, disturbed", 6, 10),
    ("mid latitude, quiet", 0.5, 0.1), ("mid latitude, moderate", 1, 0.5),
    ("mid latitude, disturbed", 2, 1), ("mid latitude, disturbed NVIS", 7, 1),
    ("high latitude, quiet", 1, 0.5), ("high latitude, moderate", 3, 10),
    ("high latitude, disturbed", 7, 30),
]


def one(job):
    kind, name, fd, snr, kw = job
    kw = dict(kw)
    out = b.run((kw.pop("bw", BW), fd, snr), **kw)
    out.update({"kind": kind, "name": name})
    return out


def itu_kwargs(delay_ms, fd):
    dt = min(b.DT, 0.1 / fd)                 # at least ten samples per 1/fd
    dur = min(b.DUR, 800000 * dt)            # cap the array size
    nf = max(b.NF, int(math.ceil(4 * BW * delay_ms * 1e-3)))
    return {"tau_d": delay_ms * 1e-3, "dt": dt, "dur": dur, "nf": nf}


if __name__ == "__main__":
    jobs = [("variant", name, fd, snr, kw)
            for name, kw in VARIANTS.items() for fd in FDS for snr in SNRS]
    jobs += [("itu", name, fd, snr, itu_kwargs(delay, fd))
             for name, delay, fd in ITU for snr in SNRS]
    ramp = {"code_rate": (1.0 / 3.0, 5.0 / 6.0)}
    jobs += [("grid", "whole grid, code rate 1/3 to 5/6", fd, snr, dict(ramp, bw=bw))
             for bw in (500, 2300) for fd in [0.01, 0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0]
             for snr in [-12, -6, 0, 6, 12, 18]]
    with Pool(int(sys.argv[1]) if len(sys.argv) > 1 else 2) as p:
        res = p.map(one, jobs, chunksize=1)
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "sensitivity.json")
    json.dump(res, open(out, "w"), indent=1)
    print("done", len(res))
