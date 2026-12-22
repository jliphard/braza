# The simulator

`ratchet_sim.py` compares four ways of running an adaptive HF data link over a fading channel. `results.json` is its output for the default grid.

The model is generic. It does not reproduce any particular modem's waveforms, frame formats or adaptation rule.

## Timescales

Three times set the problem:

- The coherence time of the fading, `T_c = 1 / (pi * f_d)`, where `f_d` is the Doppler spread. Received power decorrelates as `exp(-(t / T_c)^2)`.
- The frame time `T_f`, 5.2 s.
- The loop delay, from the middle of a measured frame to the middle of the frame that uses the measurement: `T_f` plus turnaround, about 6 s.

The loop delay can never be shorter than a frame. So whenever a frame is too short to average out the fading, the SNR feedback is also stale.

## Channel

Two equal-power paths 1 ms apart. Each is a complex Gaussian process with a Gaussian Doppler spectrum of two-sigma spread `f_d` (the Watterson model). The channel is sampled every 50 ms at 8 frequencies across the band, for 20,000 s.

## Speed ladder

Levels are spaced 2 dB apart in threshold SNR, from -14 dB to +16 dB at 2300 Hz and to +10 dB at 500 Hz (SNR measured in 3 kHz). A level with threshold `s` carries

```
R = W * log2(1 + s_cell / G)
```

bit/s, where `W` is the bandwidth, `s_cell = s * 3000 / W` is the SNR in the occupied band, and `G` is a fixed gap to capacity of 8.5 dB. This is the standard gap approximation for a practical coded modem.

Every level is assumed to use a rate-1/2 code punctured from a rate-1/3 mother code. A cell can therefore hold at most twice the level's rate, and half a frame of extra parity exists before bits have to repeat.

## Decoding rule

A frame decodes when the mean over its cells of `log2(1 + snr_cell / G)`, capped at what the constellation holds, reaches the level's rate. By construction every level decodes on a non-fading channel exactly at its threshold.

## Calibration

Two things are taken from figures the modem's author has published:

- The frame length of 5.2 s and a sub-second acknowledgement.
- The gap `G`. At 8.5 dB the top levels carry about 7000 bit/s in 2300 Hz and 1600 bit/s in 500 Hz, close to the 7050 and 1540 bit/s the author quotes.

Everything else is our assumption.

## Schemes

| Name in `results.json` | Level selection | On a failed frame |
|---|---|---|
| `discard` | Last frame's SNR minus the best fixed margin | Resend, discard the failed copy |
| `chase_same` | Same margin as `discard` | Resend, add soft values of the copies |
| `chase` | Last frame's SNR minus the best fixed margin | Resend and combine |
| `ir` | Last frame's SNR minus the best fixed margin | Send a quarter, half or whole frame of extra parity |

"Best fixed margin" means the margin from -14 to +6 dB that maximises throughput for that scheme at that grid point. The chosen value is stored as `<scheme>_M`.

Every transmission costs its air time plus 1 s for turnaround and the acknowledgement. An incremental-redundancy increment also costs 0.1 s of lead-in.

## Assumptions to know about

- Any scheme may move to any level in one step, unless `max_step` is set.
- Acknowledgements are never lost.
- Noise is Gaussian. There is no interference and no impulse noise.
- Parity accumulation is ideal: information from separate transmissions simply adds. Repeated bits add energy instead.
- One channel realisation per grid point, shared by all schemes at that point.
- When the mean SNR is above the top level's threshold, every margin gives the same result and the stored margin is meaningless.

## Sensitivity runs

`sensitivity.py` writes `sensitivity.json`. It reruns part of the 2300 Hz grid (Doppler spreads 0.05 to 1 Hz, SNRs -6 to 12 dB) with one assumption changed at a time: the channel seed, the ladder spacing, the capacity gap, the code rate (fixed, or rising from the slowest level to the fastest), and how many levels one acknowledgement may move. The rising-rate case is also run over the whole main grid. It also runs the ten representative channels of Recommendation ITU-R F.1487.

For Doppler spreads above 2 Hz the channel is sampled faster and for a shorter time, so that there are at least ten samples per fade. The model has no inter-carrier or inter-symbol interference, so those channels are easier here than on the air.

Each entry has the fields below plus `kind` (`variant`, `itu` or `grid`) and `name`. [The report](../docs/report.md) tabulates the results.

## Test modem

`modem.py` is a sample-level OFDM modem of our own design, with `viterbi.c` as its decoder. It writes `modem_results.json`. The docstring at the top of `modem.py` gives the design.

It first measures each level's threshold on a steady channel, then runs the `discard`, `chase` and `ir` schemes through the two-path fading channel with the margin tuned as above. `levels` in the output lists each level's modulation, code rate, information bits per frame and measured threshold. `points` has one entry per Doppler spread and SNR, with the same fields as below plus `*_missed`, the share of frames whose header failed.

The decoder is compiled on first use with `cc`. Without a C compiler the numpy decoder in `modem.py` is used and the run takes hours.

## Output fields

Each entry of `results.json` has the bandwidth `bw` (Hz), Doppler spread `fd` (Hz), mean SNR `snr` (dB in 3 kHz), the throughput of each scheme in bit/s, the chosen margins, and first-transmission loss rates (`*_loss`).
