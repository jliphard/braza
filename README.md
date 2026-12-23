# Ratchet

Ratchet is an open modem for HF radio data links that builds on failed transmissions instead of discarding them.

In hybrid automatic repeat request (hybrid ARQ, or HARQ), the receiver first tries to correct errors with the code the sender added. If that fails, it keeps the noisy signal and combines it with what the sender transmits next, which may be a repeat or further parity. HARQ does not guarantee higher throughput. What it gains depends on how well the modem is matched to the channel, which here is the ionosphere. It is also an open question how much HARQ adds to a link that already adapts its speed to recent measurements of the channel. On a channel that never changes, such a link picks a speed that always works, nothing fails, and HARQ has nothing to do.

Ratchet asks one question: how much faster does an adaptive HF data link get when HARQ is added? A link-level simulation says about 50% in the median and about 80% in ordinary slow fading. A sample-level test modem shows the same pattern at about two-thirds the size, and a working modem, run through a simulated ionosphere, carries 38 to 59% more than a fair baseline. This repository holds the analysis, the simulators and the modem.

## The name

A ratchet turns one way only. When a frame fails to decode, a conventional link throws it away and sends it again. This modem keeps it and asks for a little more, so every transmission moves the packet forward and nothing slips back.

Nothing is encrypted. The word has another meaning in cryptography that does not apply here: everything Ratchet transmits is in the clear, as amateur radio rules require.

The project was called Braza until December 2026, and releases 0.1.0 to 0.3.0 carry that name. It began as a study of how much hybrid ARQ would add to a link like VARA, the widely used HF modem by EA5HVK, and has since become a modem of its own design.

## Status

Simulation and bench only. The repository holds a link-level simulator, a Python test modem, and a working modem in Rust: two stations that exchange files through a simulated ionosphere on one computer, or through its speaker and microphone. Nothing has been tested on the air.

This is a research project. Its purpose is to measure what hybrid ARQ and related ideas are worth on HF, and to publish the measurements with code that reproduces them. It is not a product: there is no support, no promise of compatibility between versions, and no plan to seek adoption by mail gateways. Anyone building a modem for daily use is welcome to the findings and the code.

## Try it yourself

Every figure in this repository can be reproduced on a laptop, and we would like people to try. If you get a different result, or break something, please open an issue with the command and its output.

You need the Rust toolchain for the modem (<https://rustup.rs>, or `brew install rustup && rustup default stable` on a Mac) and Python 3 with numpy for the simulators. Nothing else is downloaded unless you build the sound-card option.

```
git clone https://github.com/jliphard/ratchet-hf
cd ratchet-hf/modem
```

| What | Command | Takes | You should see |
|---|---|---|---|
| The modem's own tests | `cargo test --release` | 2 min, mostly compiling | every `test result` line says `ok` |
| Two modems through a simulated ionosphere | `./run_link.sh ../README.md --snr 6 --doppler 0.2 --verbose` | seconds | each frame's SNR and level, then `received file is identical to the original` |
| The same link in the other modes | add `--mode discard` or `--mode chase` | seconds | the same, at a different speed |
| The modem's throughput table below | `cargo run --release --example margins -- 900 2 fixed` | 10 min | bit/s for each mode, channel and margin, to compare with [`modem/results/fixed-margins.tsv`](modem/results/fixed-margins.tsv) |
| Two modems through the air in your room | `./run_acoustic.sh ../LICENSE` | 1 min | bursts of hiss from the speaker, then the same closing line |
| Two modems, each run by a host program | `pip install grpcio-tools && ./run_host.sh ../README.md ../LICENSE` | 2 min | a file crossing each way, then `both files arrived identical to the originals` |
| A strong interfering signal inside the band | `cargo run --release --example margins -- 900 2 interferer` | 2 min | bit/s per mode, as in [`modem/results/interferer.tsv`](modem/results/interferer.tsv) |
| What one burst of interference costs | `cargo run --release --example burst` | 20 s | seconds lost per mode, as in [`modem/results/burst.txt`](modem/results/burst.txt) |
| Three standard channel profiles, 0 to 20 dB | `cargo run --release --example profiles` | 10 min | bit/s per mode, as in [`modem/results/profiles.tsv`](modem/results/profiles.tsv) |
| The link-level simulation | `pip install numpy && python3 ../sim/ratchet_sim.py` | 1 min | the median gains quoted below |

Things worth changing: `--snr` from −5 to 20 dB, `--doppler` from 0.1 to 2 Hz, `--delay-ms` up to 4, `--seed` for a different fading pattern, and `--margin` on any mode. The room test uses the default speaker and microphone, asks for microphone permission the first time, and wants a moderate volume and no other sounds from the computer. A notification beep costs it several frames.

The simulated runs are repeatable: the same command gives the same numbers every time on one machine. Between machines, small differences in floating-point libraries can change individual runs, so expect close agreement and not identical digits. [modem/README.md](modem/README.md) has every option, and `python3 sim/sensitivity.py` (4 min) and `python3 sim/modem.py` (6 min, compiles `sim/viterbi.c` if you have a C compiler) rerun the sensitivity cases and the Python test modem.

## Why HF is a hard channel

HF radio reaches beyond the horizon because the upper atmosphere is a plasma that bends radio waves back to the ground. That plasma gives the channel three properties a data link has to live with.

- A signal arrives by several paths: one hop and two, different layers, and two components split by the Earth's magnetic field. Their travel times differ by 0.5 to several milliseconds. They cancel at some frequencies and add at others, which puts moving notches about 1 kHz apart across the passband.
- The reflecting layers rise, fall and ripple, so each path carries its own small Doppler shift. Paths drift in and out of phase over a time of about one over the Doppler spread: roughly 10 s on a quiet mid-latitude path, 1 s on a disturbed one, and a tenth of a second through the auroral zone.
- The usable band follows the sun, the season and the 11-year solar cycle, and flares and geomagnetic storms can shut it for hours.

The received signal therefore swings by tens of decibels, differently at each frequency, over a few seconds. A data frame also lasts a few seconds.

## Automatic repeat request

[Automatic repeat request](https://en.wikipedia.org/wiki/Automatic_repeat_request), or ARQ, is how a link delivers error-free data over such a channel. The sender attaches a checksum to every frame. The receiver checks it, acknowledges a good frame, and the sender repeats any frame that was not acknowledged. Reliability comes from detecting every failure and repeating, so the channel decides only how long delivery takes.

Forward error correction is the complementary tool: the sender adds parity bits so the receiver can repair a damaged frame without asking again. Hybrid ARQ uses both, in three strengths:

| Scheme | What the receiver does with a failed frame | What the sender transmits next |
|---|---|---|
| Plain hybrid ARQ | Discards it | The same coded frame again |
| Chase combining | Keeps its soft values and adds the resend to them | The same coded frame again |
| Incremental redundancy | Keeps its soft values and decodes with the new bits | Parity bits it had computed but not sent |

A soft value is the receiver's confidence in each bit. Adding the soft values of two copies adds their signal-to-noise ratios, so two frames that each failed can succeed together. A conventional adaptive HF link uses the first row. Modern cellular networks use the third. Ratchet measures what the second and third would add on HF.

## The timing mismatch

An adaptive link measures the signal-to-noise ratio (SNR) of each frame and uses it to pick the speed of the next. Three timescales decide whether that works:

- The coherence time of the fading, `T_c = 1 / (pi * f_d)`, where `f_d` is the Doppler spread.
- The frame time `T_f`, about 5 s.
- The loop delay, from the middle of a measured frame to the middle of the frame that uses the measurement. It is `T_f` plus turnaround, about 6 s.

The loop delay can never be shorter than a frame. A frame short enough to sit inside one fade is therefore measured too late to predict the next. The part of the next frame's SNR the sender cannot predict peaks at 2 to 3 dB, near a Doppler spread of 0.05 Hz, where the coherence time equals the loop delay.

A link without combining has to cover that error with a safety margin, up to 4 dB for 10% frame loss, and it wastes every frame that fails anyway. At low SNR a 3 dB margin halves throughput. With combining, a failed frame still contributes, so the link can drop the margin and pick speeds aggressively.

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

At 2300 Hz, 6 dB and 0.1 Hz, the baseline delivers 540 bit/s, combining with a retuned margin 853 bit/s, and incremental redundancy 979 bit/s. The best margin is about +1 dB without combining and about -3 dB with it: first-transmission loss rises from about 20% to over 80%, and the second transmission completes the frame.

## How stable the result is

Each assumption was varied in turn over the part of the grid where the gain is largest (2300 Hz, Doppler spread 0.05 to 1 Hz, SNR -6 to 12 dB). Median gains:

| Variant | Combine, same margin | Combine, retuned | Incremental redundancy |
|---|---|---|---|
| Base case | 25% | 55% | 76% |
| Four other channel realisations | 22 to 26% | 49 to 51% | 73 to 74% |
| Ladder spacing 1, 3 or 4 dB | 21 to 25% | 54 to 55% | 74 to 76% |
| Capacity gap 6 dB / 11 dB | 21% / 29% | 41% / 68% | 65% / 88% |
| Code rate 1/3 / 3/4 | 23% / 30% | 46% / 109% | 54% / 177% |
| Code rate rising from 1/3 to 5/6 along the ladder | 25% | 60% | 98% |
| One level per acknowledgement | 22% | 47% | 70% |

The combining gains hold across everything tested. The incremental-redundancy gain depends on the code rate. With a rate that rises along the ladder, as in real modems, its whole-grid median is 55% against 47% for the main case.

On the standard ITU-R F.1487 test channels the gain follows the Doppler spread and barely depends on the delay:

| Channel | Delay (ms) | Doppler spread (Hz) | Combine, same margin | Combine, retuned | Incremental redundancy |
|---|---|---|---|---|---|
| Mid latitude, quiet | 0.5 | 0.1 | 41% | 71% | 94% |
| Mid latitude, moderate | 1 | 0.5 | 13% | 46% | 65% |
| Mid latitude, disturbed | 2 | 1 | 9% | 32% | 49% |
| Low latitude, moderate | 2 | 1.5 | 6% | 25% | 40% |
| High latitude, disturbed | 7 | 30 | 0% | 9% | 12% |

At 10 Hz and above a frame spans hundreds of fades and the timing mismatch disappears.

## A first modem

`sim/modem.py` is a small OFDM modem of our own design, simulated sample by sample: 61 carriers in 1.9 kHz, 5 s frames, pilots for channel estimation, a rate-1/3 convolutional code with a soft-decision Viterbi decoder, and 11 speed levels from QPSK rate 1/12 to 16-QAM rate 5/6. It is not compatible with any existing modem. It replaces the link-level decoding rule with a real waveform and a real decoder.

Median gain over ten points (Doppler spread 0.05 to 1 Hz, mean SNR 0 and 6 dB):

| Scheme | Test modem | Link-level model, same points |
|---|---|---|
| Combine, same margin | 18% | 30% |
| Combine, retuned | 38% | 55% |
| Incremental redundancy | 51% | 76% |

The pattern matches the model: the gain peaks near 0.1 Hz and is larger at low SNR. The size is about two-thirds. The shortfall has not been broken down yet. Symbol timing, carrier frequency and the acknowledgements are still ideal.

## Two modems on one computer

The [`modem`](modem) folder holds the same design as three Rust programs: two stations and a simulated channel between them, exchanging audio over local sockets. Each station finds frames with a chirp preamble, acknowledges with tone bursts, measures the noise itself, and shares nothing with the other except what crosses the channel. The two can also talk through the room, using the computer's speaker and microphone (`./run_acoustic.sh`).

```
cd modem
./run_link.sh ../README.md --snr 6 --doppler 0.2 --mode ir --verbose
```

Thirty simulated minutes per figure, over two realisations of the channel, at 0.2 Hz Doppler spread, with the margin tuned for each mode:

| Mean SNR | Discard | Chase | Incremental redundancy |
|---|---|---|---|
| 0 dB | 204 bit/s | 318 bit/s (+56%) | 322 bit/s (+58%) |
| 6 dB | 559 bit/s | 731 bit/s (+31%) | 778 bit/s (+39%) |
| 12 dB | 1247 bit/s | 1400 bit/s (+12%) | 1560 bit/s (+25%) |

The receiver's channel estimate was improved in December 2026, which helped the baseline more than it helped hybrid ARQ: the same table read +59%, +47% and +38% for incremental redundancy before. On a channel with a long delay between paths (2 ms, 1 Hz Doppler spread) the old receiver could not use its fast levels at any signal strength, and hybrid ARQ's gain there fell from 146% to 48% at 20 dB once it could. The measurements before and after are in [`modem/results`](modem/results).

The baseline here adapts as fast as it can: after a failed frame it resends at whatever level the receiver now asks for. Earlier figures (55% and 67%) came from a baseline that repeated at the old level, which flattered hybrid ARQ at 6 dB. Every transfer delivered a byte-identical file. A first test through a real room, with a television playing, went the other way: the cautious scheme was twice as fast. In the same room when quiet, all modes ran at the top level without a single failure. The room is a bench for the sound-card path and says nothing about fading ([modem/README.md](modem/README.md)).

Interference that comes in bursts is a separate case, and one HF has plenty of. With noise bursts a few seconds long arriving every ten seconds or so, incremental redundancy carries 27 to 32% more than the baseline. Getting there took a receiver that measures noise for each symbol, so that one spoiled second no longer spoils the frame. The same goes for a narrow interfering signal, such as a carrier or a Morse station inside the passband: with noise measured for each carrier, one that had cut throughput by 95% now cuts it by about half ([docs/report.md](docs/report.md#interference-in-bursts)). [docs/protocol.md](docs/protocol.md) specifies what the modem transmits, and [docs/interface.md](docs/interface.md) how to connect to it. If you write host programs, such as Winlink clients, we would like your view of the [host interface](docs/host-interface.md): it is built and tested against the simulated radio, and still cheap to change.

## How far to trust it

The simulator is a link-level abstraction of a generic adaptive link, not a model of any particular modem. Treat the shape and ranking of the results as firmer than the percentages.

- The speed ladder is our own construction: levels 2 dB apart, each at a fixed gap from channel capacity.
- Frames decode by a mutual-information rule, calibrated so every level decodes at its threshold on a non-fading channel.
- The channel is two paths 1 ms apart with Gaussian noise only. ACKs never fail. Turnaround is a flat 1 s.
- Parity accumulation is idealised, which makes the incremental-redundancy numbers an upper bound.
- Every level is assumed to use a rate-1/2 code. The incremental-redundancy figure depends on this more than on anything else.
- Each grid point is one 20,000 s channel realisation. Across five realisations the median gains move by about 2 points.

[docs/report.md](docs/report.md) is the technical report, with the ionospheric physics, the timing argument and every table in full. [sim/README.md](sim/README.md) describes the model.

## Relationship to VARA

VARA is a product of its author, Jose Alberto Nieto Ros (EA5HVK). Ratchet is an independent project. It is not affiliated with or endorsed by him.

This repository contains no VARA code and no VARA data files, and it never will. The simulator does not model VARA's internals. Its only ties to VARA are a few headline figures the author has published himself: the frame length, and the top data rates in each bandwidth, which set one calibration constant.

## Sources

- K. Davies, *Ionospheric Radio*, Peter Peregrinus, 1990.
- C. C. Watterson, J. R. Juroshek and W. D. Bensema, "Experimental confirmation of an HF channel model", *IEEE Transactions on Communication Technology*, vol. 18, no. 6, 1970.
- Jose Alberto Nieto Ros (EA5HVK), *VARA HF Modem Specification*, revision 2.0.0, April 2018, and the author's site, <https://rosmodem.wordpress.com/>.
- Recommendation ITU-R F.1487, *Testing of HF modems with bandwidths of up to about 12 kHz using ionospheric channel simulators*.

## License

MIT. See [LICENSE](LICENSE).
