# Braza

Hybrid ARQ for adaptive HF data links.

Braza asks one question: how much faster does an adaptive HF data link get if the receiver stops throwing away frames that fail to decode? The answer from simulation is about 50% in the median and about 80% in ordinary slow fading. This repository holds the analysis and the simulator behind those numbers.

The motivating case is VARA, the widely used HF modem by EA5HVK. A braza is an old Spanish unit of length equal to two varas.

![A person with arms outstretched: the full span is one braza, about 1.67 m, and each half is one vara, about 0.84 m](docs/braza.svg)

## Status

Simulation only. There is no modem code here and nothing has been tested on the air.

## The idea

On HF, the ionosphere changes on a timescale of about a second. A data frame lasts about five seconds, and the signal-to-noise report that picks the next speed level arrives after the channel it describes has gone. The sender is always choosing a speed for conditions that have already passed.

A link can protect itself by running slower than the measured channel allows (a safety margin) and by resending any frame that fails. Both cost throughput. Hybrid ARQ replaces them with a cheaper mechanism: the receiver keeps the soft values of a failed frame and combines them with what comes next. That can be a plain resend (Chase combining), or extra parity bits that were computed but not sent the first time (incremental redundancy). With either, a failed frame is no longer wasted, so the link can afford to pick speeds aggressively.

## What the simulation says

The baseline is a link that picks its speed from the last frame's SNR minus a fixed safety margin, with the margin tuned to its best value, and that discards failed frames. Gains are throughput relative to that baseline.

2300 Hz bandwidth, 6 dB mean SNR in 3 kHz:

| Doppler spread (Hz) | 0.01 | 0.02 | 0.05 | 0.1 | 0.2 | 0.5 | 1 | 2 |
|---|---|---|---|---|---|---|---|---|
| Combine resends, same margin | 9% | 9% | 30% | 37% | 30% | 14% | 7% | 4% |
| Combine resends, retuned margin | 9% | 17% | 45% | 58% | 51% | 30% | 18% | 14% |
| Incremental redundancy | 21% | 36% | 70% | 81% | 72% | 50% | 37% | 28% |

2300 Hz bandwidth, 0.1 Hz Doppler spread:

| Mean SNR (dB) | -12 | -6 | 0 | 6 | 12 | 18 |
|---|---|---|---|---|---|---|
| Incremental redundancy | 104% | 136% | 115% | 81% | 57% | 38% |

Across the whole grid (two bandwidths, eight Doppler spreads, six SNRs):

- Incremental redundancy gains a median of 47%, and 77% at Doppler spreads of 0.1 to 0.2 Hz, where the channel's coherence time matches the feedback delay.
- Combining plain resends gains a median of 28% with a retuned margin, and 11% with the margin left alone.
- The gain is largest at low SNR, where every decibel of margin costs the most throughput.
- With combining, the best margin turns negative: choose a level the channel probably can't carry, expect the first transmission to fail, and finish it with the next one.
- The gain disappears when the link is already at its top speed.

## How far to trust it

The simulator is a link-level abstraction of a generic adaptive link, not a model of any particular modem. Treat the shape and ranking of the results as firmer than the percentages.

- The speed ladder is our own construction: levels 2 dB apart, each at a fixed gap from channel capacity.
- Frames decode by a mutual-information rule, calibrated so every level decodes at its threshold on a non-fading channel.
- The channel is two paths 1 ms apart with Gaussian noise only. ACKs never fail. Turnaround is a flat 1 s.
- Every scheme may jump to any speed level in one step, and parity accumulation is idealised. Both make the incremental-redundancy numbers an upper bound.
- Each grid point is one 20,000 s channel realisation, so expect a few percent of noise.

See [docs/report.md](docs/report.md) for the short technical report and [sim/README.md](sim/README.md) for the full model.

## Run it

```
pip install numpy
python3 sim/braza_sim.py
```

This takes about a minute on two cores and writes `sim/results.json`.

## Relationship to VARA

VARA is a product of its author, Jose Alberto Nieto Ros (EA5HVK). Braza is an independent project. It is not affiliated with or endorsed by him.

This repository contains no VARA code and no VARA data files, and it never will. The simulator does not model VARA's internals. Its only ties to VARA are a few headline figures the author has published himself: the frame length, and the top data rates in each bandwidth, which set one calibration constant.

## Sources

- Jose Alberto Nieto Ros (EA5HVK), *VARA HF Modem Specification*, revision 2.0.0, April 2018, and the author's site, <https://rosmodem.wordpress.com/>.
- Recommendation ITU-R F.1487, *Testing of HF modems with bandwidths of up to about 12 kHz using ionospheric channel simulators*.

## License

MIT. See [LICENSE](LICENSE).
