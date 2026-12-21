# Braza: stale feedback and hybrid ARQ on HF data links

Jan Liphardt, 20 December 2026

## Summary

An adaptive HF data link chooses its speed from feedback that is older than the channel it describes. To survive that, it runs slower than the channel allows and resends any frame that fails.

Keeping failed frames and combining them with the next transmission recovers most of that cost. In simulation, incremental redundancy raises throughput by a median of 47%, and by 77% at Doppler spreads of 0.1 to 0.2 Hz. Combining plain resends gains 28%, or 11% with no change to how speeds are chosen.

These figures come from a link-level model of a generic adaptive link. They are an upper bound, not measurements of any modem.

## The timing mismatch

The speed-selection loop is slower than the fading whenever a frame is too short to average the fading out. Three timescales set this:

- The coherence time of the fading, T_c = 1 / (π f_d), where f_d is the Doppler spread. Received power decorrelates as ρ(t) = exp(−(t / T_c)²).
- The frame time T_f, about 5 s.
- The loop delay τ, from the middle of a measured frame to the middle of the frame that uses the measurement. It equals T_f plus turnaround, about 6 s.

The loop delay can never be shorter than a frame. A frame short enough to sit inside one fade is therefore measured too late to predict the next.

A frame averages over roughly D = (1 + T_f / T_c)(1 + W τ_d) independent fades, where W is bandwidth and τ_d is multipath delay spread. Rayleigh power has a 5.6 dB standard deviation, so frame SNR varies by about 5.6 / √D dB. The part the sender cannot predict is

    σ = (5.6 / √D) × √(1 − ρ(τ)²) dB.

| Doppler spread (Hz) | T_c (s) | ρ(τ) | σ at 500 Hz (dB) | σ at 2300 Hz (dB) |
| --- | --- | --- | --- | --- |
| 0.02 | 15.9 | 0.86 | 2.0 | 1.4 |
| 0.05 | 6.4 | 0.39 | 3.1 | 2.1 |
| 0.1 | 3.2 | 0.02 | 2.8 | 1.9 |
| 0.2 | 1.6 | 0.00 | 2.2 | 1.5 |
| 0.5 | 0.6 | 0.00 | 1.5 | 1.0 |
| 1 | 0.3 | 0.00 | 1.1 | 0.7 |

Values use T_f = 5.2 s, τ = 6.2 s and τ_d = 1 ms. The error peaks near 0.05 Hz, where T_c equals the loop delay. That is an ordinary quiet mid-latitude path.

Holding frame loss to 10% takes a safety margin of about 1.3 σ, so up to 4 dB. At low SNR, data rate is proportional to SNR, and a 3 dB margin halves throughput.

## Method

The simulator is a link-level model of a generic adaptive link. It reproduces no particular modem's waveforms, frame formats or adaptation rule.

The channel has two equal-power paths 1 ms apart. Each is Rayleigh with a Gaussian Doppler spectrum (the Watterson model). It is sampled every 50 ms at 8 frequencies for 20,000 s.

The speed ladder has levels 2 dB apart in threshold SNR. Each level carries W log2(1 + SNR / G) bit/s, with a fixed gap G of 8.5 dB to channel capacity. Every level uses a rate-1/2 code punctured from a rate-1/3 mother code.

A frame decodes when the mean information over its cells reaches the level's rate. On a non-fading channel every level decodes exactly at its threshold.

Two inputs come from figures the author of VARA has published: the 5.2 s frame, and the top data rates of about 7,050 bit/s in 2300 Hz and 1,540 bit/s in 500 Hz. The gap G was set to match those rates. Everything else is our assumption.

| Scheme | Speed selection | On a failed frame |
| --- | --- | --- |
| Baseline | Last frame's SNR minus the best fixed margin | Resend, discard the failed copy |
| Combine, same margin | Same margin as the baseline | Resend, add soft values of both copies |
| Combine, retuned | Last frame's SNR minus its own best margin | Resend and combine |
| Incremental redundancy | Last frame's SNR minus its own best margin | Send a quarter, half or whole frame of extra parity |

Each transmission costs its air time plus 1 s of turnaround. The grid covers two bandwidths, eight Doppler spreads from 0.01 to 2 Hz, and six mean SNRs from −12 to 18 dB.

## Results

Combining raises throughput at every grid point below the ladder's top speed, and most where coherence time matches the loop delay. Gains are relative to the baseline.

Throughput gain at 2300 Hz and 6 dB mean SNR:

| Doppler spread (Hz) | 0.01 | 0.02 | 0.05 | 0.1 | 0.2 | 0.5 | 1 | 2 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Combine, same margin | 9% | 9% | 30% | 37% | 30% | 14% | 7% | 4% |
| Combine, retuned | 9% | 17% | 45% | 58% | 51% | 30% | 18% | 14% |
| Incremental redundancy | 21% | 36% | 70% | 81% | 72% | 50% | 37% | 28% |

Incremental-redundancy gain at 2300 Hz and 0.1 Hz Doppler spread:

| Mean SNR (dB) | −12 | −6 | 0 | 6 | 12 | 18 |
| --- | --- | --- | --- | --- | --- | --- |
| Gain | 104% | 136% | 115% | 81% | 57% | 38% |

Median gain over all 96 grid points:

| Scheme | Whole grid | 0.1 to 0.2 Hz Doppler |
| --- | --- | --- |
| Combine, same margin | 11% | 24% |
| Combine, retuned | 28% | 55% |
| Incremental redundancy | 47% | 77% |

At 2300 Hz, 6 dB and 0.1 Hz, the baseline delivers 540 bit/s. Combining with a retuned margin delivers 853 bit/s and incremental redundancy 979 bit/s.

Four findings matter for design:

- The gain peaks at 0.1 to 0.2 Hz. The scaling argument put the peak near 0.05 Hz, so it holds to within a factor of two to four.
- The gain is largest at low SNR, where each decibel of margin costs the most.
- The gain comes from choosing speeds aggressively. The best margin is about +1 dB without combining and about −3 dB with it. First-transmission loss rises from about 20% to over 80%, and the second transmission completes the frame.
- Fast fading still gains. At 2 Hz the incremental-redundancy gain is 28%, more than the scaling argument suggests. The ladder is discrete and a two-path channel offers limited diversity.

## Limits

The percentages are an upper bound, and the shape and ranking of the results are firmer than the numbers.

- The model is link-level. No waveform is modulated or decoded.
- Every scheme may jump to any speed level in one step. A real protocol moves a few levels per acknowledgement.
- Parity accumulation is ideal: information from separate transmissions simply adds.
- Acknowledgements are never lost, and noise is Gaussian with no interference or impulses.
- The channel is two paths 1 ms apart. Other delay spreads were not run.
- Each grid point is one channel realisation, so results carry a few percent of noise.
- The ladder spacing, the capacity gap and the code rate are assumptions. Their sensitivity has not been tested.

## Next steps

Two tracks follow, in order of how much they ask of the other station.

1. Receiver-side combining needs no change on the air. The receiver keeps a failed frame's soft values, combines them with the resend, and asks for faster levels. It depends on resent frames being bit-identical, which can be checked by recording both off the air.
2. Incremental redundancy changes the protocol. It needs a new acknowledgement meaning "send more parity", a shared rule for which parity bits go out, and a way for two stations to discover support. It is only possible with the cooperation of a modem's author.

The simulator needs a sample-level modem of our own design, acknowledgement loss, the ITU-R F.1487 channel conditions, and single-step level changes.

Nothing has been tested on the air. Before that happens, the author of VARA should hear what the project is, and tests should run only between consenting stations.

## Sources

- Jose Alberto Nieto Ros (EA5HVK), *VARA HF Modem Specification*, revision 2.0.0, April 2018, and the author's site, <https://rosmodem.wordpress.com/>.
- Recommendation ITU-R F.1487, *Testing of HF modems with bandwidths of up to about 12 kHz using ionospheric channel simulators*.
- Simulator and results: the [`sim`](../sim) folder of this repository.
