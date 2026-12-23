# Ratchet: stale feedback and hybrid ARQ on HF data links

The project was called Braza until December 2026.

Jan Liphardt, 20 December 2026

## Summary

An adaptive HF data link chooses its speed from feedback that is older than the channel it describes. To survive that, it runs slower than the channel allows and resends any frame that fails.

Keeping failed frames and combining them with the next transmission recovers most of that cost. In simulation, incremental redundancy raises throughput by a median of 47%, and by 77% at Doppler spreads of 0.1 to 0.2 Hz. Combining plain resends gains 28%, or 11% with no change to how speeds are chosen.

These figures come from a link-level model of a generic adaptive link. They are an upper bound, not measurements of any modem. A first sample-level test modem of our own design shows the same pattern at about two-thirds the size: 51%, 38% and 18% at the ten points tested. A complete modem, two programs exchanging audio through a simulated ionosphere, gives 25 to 58% for incremental redundancy against a baseline that adapts as fast as it can. The combining figures hold across the assumptions tested. The incremental-redundancy figure depends on the code rate: with a rate that rises along the speed ladder, as in real modems, its median is 55%.

## The ionosphere as a radio channel

HF radio reaches beyond the horizon because the upper atmosphere is a plasma that bends radio waves back to the ground. Every property of the channel in this report follows from how that plasma forms, moves and decays.

### Layers

Solar extreme-ultraviolet and X-ray radiation ionises the thin air above 60 km. Free electrons then recombine at a rate set by the local gas density. Production peaks where the radiation is still strong and the gas is dense enough to absorb it, which gives distinct layers.

| Layer | Height (km) | Electron density (per m³) | Plasma frequency | Behaviour |
| --- | --- | --- | --- | --- |
| D | 60 to 90 | 10⁸ to 10¹⁰ | Below 1 MHz | Daytime only. Absorbs; does not reflect HF. |
| E | 90 to 150 | About 10¹¹ by day | About 3 MHz | Follows the sun closely. Nearly gone at night. |
| F1 | 150 to 220 | 2 to 5 × 10¹¹ | 4 to 6 MHz | Daytime only. Merges into F2 at night. |
| F2 | 220 to 400 and above | 10¹¹ at night to 2 × 10¹² by day | 3 to 13 MHz | Persists all night. Carries most long-distance HF. |

The lower layers vanish after sunset because recombination is fast where the air is dense. The F2 layer survives because the gas at 300 km is thin enough that electrons last for hours.

### Refraction and the usable band

A plasma has a natural oscillation frequency set by its electron density N:

    f_p = (1 / 2π) √(N e² / ε₀ m) ≈ 9 √N Hz, with N per m³.

Ignoring the magnetic field and collisions, the refractive index for a wave of frequency f is n² = 1 − (f_p / f)². A wave sent straight up slows as the density rises and reflects at the height where f_p equals f. The highest frequency a layer returns at vertical incidence is its critical frequency. For the F2 layer it is called foF2 and is typically 3 to 12 MHz.

A wave that meets the layer obliquely needs less bending to come back down. The secant law gives the limit: a path that strikes the layer at angle φ from the vertical supports frequencies up to foF2 / cos φ. This is the maximum usable frequency, or MUF. For a 3000 km path it is about three times foF2.

The lower limit comes from the D layer. Electrons there are set moving by the wave and collide with neutral molecules before they can re-radiate, which turns signal into heat. This absorption falls roughly as 1 / f², so low frequencies suffer most and only by day. An HF link works in the window between the absorption limit and the MUF, and both edges move through the day.

### Why there are several paths

A signal rarely arrives by one route. The usual routes are:

- One hop and two hops off the F2 layer, which have different lengths.
- Reflection from the E layer alongside reflection from the F2 layer.
- A low ray and a high ray from the same layer, the second penetrating deeper before it turns.
- Two magneto-ionic components. The Earth's magnetic field makes the plasma birefringent, so each ray splits into an ordinary and an extraordinary wave with slightly different paths.

The delays follow from geometry. Over 2000 km with reflection at 300 km, one hop travels about 2090 km and two hops about 2330 km. The 240 km difference is 0.8 ms. At near-vertical incidence each extra hop adds twice the layer height, about 600 km or 2 ms. The magneto-ionic pair differ by far less, usually tens to hundreds of microseconds.

Two paths with delay difference τ_d interfere constructively at some frequencies and destructively at others. The nulls are spaced 1 / τ_d apart, so a 1 ms spread puts a notch every 1 kHz across the passband. That is selective fading.

### Why the channel moves

The reflecting plasma is never still. Three motions matter:

- The layers rise and fall with the sun, fastest at dawn and dusk.
- Atmospheric gravity waves, launched by weather and auroral heating, ripple through the F layer with periods of 10 to 60 minutes. These are travelling ionospheric disturbances.
- Small irregularities drift with winds and electric fields. They are weak at mid latitudes and strong near the aurora and, after sunset, near the magnetic equator.

A path whose length changes at v metres per second shifts the carrier by v / λ. At 10 MHz the wavelength is 30 m, so 3 m/s of path change gives 0.1 Hz. Each path has its own shift, and irregularities smear each path into many slightly different ones. The result is a Doppler spread: about 0.1 Hz on a quiet mid-latitude path, about 1 Hz when disturbed, and 10 Hz or more through the auroral zone.

Doppler spread and fading rate are the same thing seen two ways. Paths whose frequencies differ by f_d drift in and out of phase over a time of order 1 / f_d. The notches of selective fading therefore sweep across the passband on that timescale. Rotation of the wave's polarisation by the magnetic field adds slower fades of its own, with periods of seconds to minutes.

The standard description is the Watterson model. It treats each path as a tap with its own delay, a Rayleigh-distributed amplitude and a Gaussian Doppler spectrum. Measurements showed it holds for bandwidths up to about 10 kHz over spans of roughly ten minutes. Its two parameters, delay spread and Doppler spread, are the two numbers in the ITU channel table used later in this report.

### Slower changes

Conditions also change on scales the link cannot average over:

- Day and night. The MUF follows the sun, and D-layer absorption switches on at dawn and off at dusk.
- Season and the 11-year solar cycle. More solar extreme-ultraviolet means a denser F2 layer and a higher MUF.
- Solar flares. A burst of X-rays thickens the D layer within minutes and can black out the sunlit hemisphere's lower HF bands for an hour.
- Geomagnetic storms. They often deplete the mid-latitude F2 layer for a day or more and raise the Doppler spread.
- Sporadic E. Thin, dense patches near 100 km appear without warning, mostly on summer days, and add a strong extra path.

### Noise

Below about 10 MHz the receiver is not the main source of noise. Lightning from distant storms propagates through the same ionosphere, and man-made noise adds to it. Both are impulsive, arriving as bursts, where the model in this report assumes steady Gaussian noise.

### What this means for a data link

Signal strength at the receiver swings by tens of decibels as paths interfere. The swings are frequency-selective across a 3 kHz channel and change over a time between a tenth of a second and tens of seconds. On an ordinary mid-latitude path that time is a few seconds, which is also the length of a data frame.

## Automatic repeat request

[Automatic repeat request](https://en.wikipedia.org/wiki/Automatic_repeat_request), or ARQ, is how a data link delivers error-free data over a channel that corrupts it. The sender attaches a checksum to every frame. The receiver recomputes the checksum and answers with an acknowledgement if it matches, or a negative acknowledgement if it does not. The sender repeats any frame that was not acknowledged.

Reliability therefore does not depend on frames surviving the channel. It comes from detecting every failure and repeating until the frame gets through. The channel decides only how long that takes.

An HF link through one transceiver cannot send and listen at once. It uses the simplest form, stop-and-wait: send a frame, switch to receive, wait for the answer, then send the next. Every frame costs its own air time plus a turnaround.

Forward error correction is the complementary tool. The sender adds redundant parity bits so the receiver can repair a damaged frame without asking again. The cost is fixed: the parity is sent whether or not it was needed.

Hybrid ARQ uses both, and comes in three strengths:

| Scheme | What the receiver does with a failed frame | What the sender transmits next |
| --- | --- | --- |
| Plain hybrid ARQ | Discards it | The same coded frame again |
| Chase combining | Keeps its soft values and adds the resend to them | The same coded frame again |
| Incremental redundancy | Keeps its soft values and decodes with the new bits | Parity bits it had computed but not sent |

A soft value is the receiver's confidence in each bit, before any decision is forced. Adding the soft values of two copies adds their signal-to-noise ratios, so two frames that each failed can succeed together. Incremental redundancy goes further. The first transmission carries a lightly protected frame, and each failure buys more protection only when the channel turned out to need it.

A conventional adaptive HF link uses the first row. Modern cellular networks use the third. This report measures what the second and third rows would add on HF.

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

## Sensitivity

The result is stable to most of the model's assumptions and sensitive to one, the code rate. These runs use 2300 Hz, Doppler spreads of 0.05 to 1 Hz and mean SNRs of −6 to 12 dB. That is the 20-point part of the grid where the gain is largest, so its medians sit above the whole-grid figures.

Median throughput gain over the baseline:

| Variant | Combine, same margin | Combine, retuned | Incremental redundancy |
| --- | --- | --- | --- |
| Base case | 25% | 55% | 76% |
| Four other channel realisations | 22 to 26% | 49 to 51% | 73 to 74% |
| Ladder spacing 1, 3 or 4 dB | 21 to 25% | 54 to 55% | 74 to 76% |
| Capacity gap 6 dB | 21% | 41% | 65% |
| Capacity gap 11 dB | 29% | 68% | 88% |
| Code rate 1/3 | 23% | 46% | 54% |
| Code rate 3/4 | 30% | 109% | 177% |
| Code rate rising from 1/3 to 3/4 along the ladder | 22% | 58% | 85% |
| Code rate rising from 1/3 to 5/6 along the ladder | 25% | 60% | 98% |
| One level per acknowledgement | 22% | 47% | 70% |
| Two levels per acknowledgement | 24% | 51% | 74% |

The base case is a 2 dB ladder, an 8.5 dB gap, a rate-1/2 code and free level changes.

The code rate matters because it sets how much a frame can lean on its good cells. A rate-3/4 frame has little spare capacity, so a faded stretch sinks it and extra parity rescues it. A rate-1/3 frame has no unsent parity at all, and incremental redundancy reduces to repetition. Real modems use low rates at slow levels and high rates at fast ones. With the rate rising from 1/3 at the slowest level to 5/6 at the fastest, combining is unchanged and incremental redundancy gains 98%. Over the whole grid that case gives 12%, 29% and 55% for the three schemes, against 11%, 28% and 47% in the main results.

Limiting the speed to one level per acknowledgement costs about 6 points. Free level changes are a minor source of optimism.

The ten representative channels of Recommendation ITU-R F.1487, median over the four SNRs:

| Condition | Delay (ms) | Doppler spread (Hz) | Combine, same margin | Combine, retuned | Incremental redundancy |
| --- | --- | --- | --- | --- | --- |
| Mid latitude, quiet | 0.5 | 0.1 | 41% | 71% | 94% |
| Mid latitude, moderate | 1 | 0.5 | 13% | 46% | 65% |
| Mid latitude, disturbed | 2 | 1 | 9% | 32% | 49% |
| Mid latitude, disturbed, near vertical incidence | 7 | 1 | 9% | 32% | 48% |
| Low latitude, quiet | 0.5 | 0.5 | 14% | 49% | 68% |
| Low latitude, moderate | 2 | 1.5 | 6% | 25% | 40% |
| Low latitude, disturbed | 6 | 10 | 0% | 9% | 12% |
| High latitude, quiet | 1 | 0.5 | 13% | 46% | 65% |
| High latitude, moderate | 3 | 10 | 0% | 9% | 12% |
| High latitude, disturbed | 7 | 30 | 0% | 9% | 12% |

The gain follows the Doppler spread and barely depends on the delay. At 10 Hz and above a frame spans hundreds of fades and the timing mismatch disappears. The model also leaves out the inter-carrier and inter-symbol interference a real modem suffers on those channels, so the last three rows of each latitude show only that the mismatch is gone.

## A first modem

A sample-level modem of our own design reproduces the shape of the link-level results and about two-thirds of their size. It is not compatible with any existing modem. Its job is to replace the decoding rule with a real waveform, a real channel estimate and a real decoder.

| Part | Choice |
| --- | --- |
| Waveform | OFDM at complex baseband, 61 carriers 31.25 Hz apart (1.9 kHz), 32 ms symbols, 8 ms cyclic prefix |
| Pilots | Every fourth carrier, averaged over three symbols and fitted across frequency |
| Frame | 125 symbols (5 s), with a 24-bit header at very low rate scattered through it |
| Code | Rate-1/3 convolutional code, constraint length 7, soft-decision Viterbi decoder |
| Speed levels | QPSK at rates 1/12 to 5/6 and 16-QAM at rates 1/2 to 5/6: 11 levels |
| Hybrid ARQ | One stored soft value per bit of the rate-1/3 code; every transmission adds into it |

Each level's threshold was measured on a steady channel as the SNR giving 10% frame loss. The thresholds run from −5.0 dB for the slowest level to 13.0 dB for the fastest.

Throughput gain over the baseline, with two paths 1 ms apart. Each cell gives combine at the same margin, combine retuned, and incremental redundancy:

| Doppler spread (Hz) | Mean SNR 0 dB | Mean SNR 6 dB |
| --- | --- | --- |
| 0.05 | 33% / 46% / 53% | 18% / 32% / 59% |
| 0.1 | 43% / 67% / 75% | 24% / 44% / 65% |
| 0.2 | 32% / 56% / 63% | 14% / 30% / 48% |
| 0.5 | 18% / 44% / 44% | 4% / 19% / 31% |
| 1 | 9% / 28% / 28% | 5% / 6% / 17% |

Median over these ten points, against the link-level model at the same Doppler spreads and SNRs:

| Scheme | Test modem | Link-level model |
| --- | --- | --- |
| Combine, same margin | 18% | 30% |
| Combine, retuned | 38% | 55% |
| Incremental redundancy | 51% | 76% |

The pattern matches: the gain peaks near 0.1 Hz, falls as the fading speeds up, and is larger at the lower SNR. The best margin again turns negative with combining, by 3 to 6 dB at the peak. The header was lost in under 1% of frames, so failing to identify a frame was not a limit.

The shortfall has not been broken down. Likely causes are the modem's uneven ladder, noise in the channel estimate, a convolutional code that combines less efficiently than the ideal the model assumes, and a fixed schedule for how much parity to send.

Symbol timing, carrier frequency, the noise level and the acknowledgements are still ideal. Each point is one 4,000 s channel realisation.

## Two modems on one computer

The test modem now exists as two separate programs that talk through a third, a simulated channel. It is written in Rust, in the `modem` folder, and it removes most of what the Python test modem idealised.

Each station finds frames by itself with a chirp preamble. Acknowledgements are real tone bursts that can be lost. The receiver measures the noise level instead of being told it. The sender and receiver share no state except what crosses the channel as audio.

Thirty simulated minutes per figure, over two realisations of the channel, two paths 1 ms apart, 0.2 Hz Doppler spread, with the safety margin tuned for each mode:

| Mean SNR | Discard | Chase | Incremental redundancy |
| --- | --- | --- | --- |
| 0 dB | 204 bit/s | 318 bit/s (+56%) | 322 bit/s (+58%) |
| 6 dB | 559 bit/s | 731 bit/s (+31%) | 778 bit/s (+39%) |
| 12 dB | 1247 bit/s | 1400 bit/s (+12%) | 1560 bit/s (+25%) |

The receiver's channel estimate was improved in December 2026, which helped the baseline more than it helped hybrid ARQ: the same table read +59%, +47% and +38% for incremental redundancy before. On a channel with a long delay between paths (2 ms, 1 Hz Doppler spread) the old receiver could not use its fast levels at any signal strength, and hybrid ARQ's gain there fell from 146% to 48% at 20 dB once it could. The measurements before and after are in `modem/results/profiles-before.tsv` and `profiles.tsv`.

The Python test modem gave 56% and 63% at 0 dB and 30% and 48% at 6 dB for Chase and incremental redundancy, so the two agree.

An earlier version of this table showed 55% and 67% for incremental redundancy. Those figures came from single file transfers, and from a baseline that repeated a failed frame at the same speed level even when the receiver asked for a lower one. A classical link has no reason to do that, since it keeps nothing from the failed frame. With the baseline following the receiver's request it is 10 to 20% faster at 6 and 12 dB, and the gain at 6 dB falls from 67% to 47%. The measurements are in `modem/results`. Every transfer delivered a byte-identical file, across Doppler spreads of 0.1 to 1 Hz and several channel realisations.

Two things showed up that the earlier models could not show. At 0 dB, 2 to 4% of transmissions drew no acknowledgement, because a deep fade hid the frame or the reply; the link recovered each time. And the combining modes are far less sensitive to the margin. Chase stays within about 10% of its best across a 3 dB range of margins, while the baseline at 6 dB loses about 20% of its throughput when its margin is 2 dB too small.

[The protocol specification](protocol.md) defines what the modem transmits and [the interface specification](interface.md) how programs connect to it. The modem can also run through a computer's loudspeaker and microphone. A room is a different channel from HF and is used here only as a bench. In a first test through a real room, with a television playing and default margins, the baseline was twice as fast as either combining mode. With the television off, the same room gave a steady 21 dB and every frame decoded first time at the top level: 2307 bit/s for incremental redundancy and 2321 for discard, the same within one run's noise. So the losses came with the interference and not from the room alone. A frame-by-frame log found the main cause, and it was a fault of the bench and not of the scheme. Stations that share a loudspeaker and microphone hear their own replies a little late, and the last 15 ms of one "not accepted" reply passed for a frame preamble. The receiver spent 1.24 s reading a header that was not there and missed the real repeat that began meanwhile, six times in eight. Every failed frame therefore cost a timeout and a second repeat, which hurt the modes that run closest to failure. The receiver now resumes its search at once after a false start, and in a simulated room with default margins incremental redundancy rises from 1930 to 2490 bit/s and the baseline from 1380 to 1860. Two radios do not hear themselves, so the fading results are untouched. The receiver can also steer its margin from results, as an option; on fading channels that costs incremental redundancy up to 9% against a well-chosen fixed margin. Carrier frequency and sample rate are still assumed exact.

## Interference in bursts

A receiver that uses one noise figure for a whole frame loses twice as much to a short burst of interference as it needs to. The channel model above holds only steady noise, and HF also carries interference lasting a second or two, such as static crashes and passing signals.

The test puts one second of noise, 10 dB stronger than the signal, onto a steady 20 dB channel, at each point of the 6.5 s frame cycle.

| Mode | Cost of one burst, one noise figure per frame | Cost with noise measured per symbol |
| --- | --- | --- |
| Discard | 12 s | 6 s |
| Chase | 6 s | 6 s |
| Incremental redundancy | 12 s | 2 to 6 s |

Two things went wrong with a single noise figure. The spoiled second was trusted as much as the four clean ones, and in the combining modes its wrong values were stored and added to every later transmission, so incremental redundancy needed three more transmissions to recover. And the frame's reported SNR fell from 20 dB to −5 dB, so the receiver asked for the slowest speed level and the baseline spent a whole frame carrying 100 bytes.

The receiver now measures noise for each symbol. A symbol with more than 2.5 times the frame's usual noise is weighed by its own noise, so it counts for little in decoding and in what is stored, and it is left out of the reported SNR. A burst then acts as an erasure, which is what a code is for.

With bursts that keep arriving (3 s long on average, 8 s apart on average), default margins:

| Channel | Discard | Chase | Incremental redundancy |
| --- | --- | --- | --- |
| 20 dB, falling to 8 dB in bursts | 1673 bit/s | 2040 bit/s (+22%) | 2251 bit/s (+35%) |
| 12 dB, falling to 2 dB in bursts | 1123 bit/s | 1301 bit/s (+16%) | 1547 bit/s (+38%) |

Measuring per symbol raised these figures by 7 to 50% and left steady and fading channels unchanged within 2%. The gain of incremental redundancy here has the same root as on a fading channel: the sender cannot know in advance which part of a frame will be lost, and sending a little more is cheaper than sending it all again.

The bursts are Gaussian noise, the same at both stations. A burst that covers a frame's preamble or most of its header still loses the frame. None of this has been tested against real interference. `cargo run --release --example burst` repeats the single-burst test, and `modem/results` holds both sets of figures.

### A narrow interfering signal

The same fault existed along the other axis. The receiver used one noise figure for all 61 carriers, so a signal that spoiled three or four of them was trusted like the rest. HF bands are full of such signals: carriers, Morse, teletype.

A steady 20 dB channel with an interfering signal as strong as the whole wanted signal, default margins:

| Interfering signal | Mode | One noise figure for all carriers | Noise measured per carrier |
| --- | --- | --- | --- |
| 100 Hz wide at 1000 Hz | Discard | 60 bit/s | 1633 bit/s |
| | Chase | 118 bit/s | 811 bit/s |
| | Incremental redundancy | 122 bit/s | 1441 bit/s |
| 10 Hz wide at 1203 Hz | Discard | 4 bit/s | 1390 bit/s |
| | Chase | 18 bit/s | 769 bit/s |
| | Incremental redundancy | 42 bit/s | 1446 bit/s |

Without interference this channel carries 2900 bit/s, so a signal covering a twentieth of the band had cost 95% of the throughput and now costs about half. The receiver measures each carrier's noise two ways. A pilot sitting far from its own average marks interference at that pilot, and such a pilot is left out of the channel estimate. And each data carrier's cells are compared with the nearest constellation point, which catches a signal too narrow to touch a pilot. A carrier with more than twice the usual noise is weighed down by that much, and the reported SNR counts it at its true worth.

On a fading channel at 12 dB the same interfering signal used to leave 59 to 92 bit/s and now leaves 381, 398 and 747 for discard, Chase and incremental redundancy. Fading, steady and burst channels without such a signal are unchanged, and the simulated room, whose echoes also load some carriers more than others, gains 8 to 43%.

The modes no longer rank as they do elsewhere: discard beats Chase under a strong steady interferer, and that is not yet understood. The interfering signal is filtered noise, the same at both stations, and none of this has been tested on the air.

## Limits

The percentages are an upper bound, and the shape and ranking of the results are firmer than the numbers.

- The main results are link-level. The test modem checks them at ten points only.
- Speed levels may jump freely in the main grid. Limiting them to one level per acknowledgement lowers the gain only slightly.
- Parity accumulation is ideal: information from separate transmissions simply adds.
- Acknowledgements are never lost, and noise is Gaussian with no interference or impulses.
- The main grid uses two paths 1 ms apart. The ITU conditions cover other delays.
- Each grid point is one channel realisation. Across five realisations the median gains move by about 2 points.
- The main grid assumes a rate-1/2 code at every level. A rate that rises along the ladder leaves combining unchanged and raises the incremental-redundancy gain.

## Next steps

The modem of the last sections has since gained sessions with call signs, data in both directions, a host interface, correction for two radios tuned apart, and a one-command test for use with a radio. The changelog records each step, and the smaller gains that better receivers left.

Nothing has been tested on the air. That is the next experiment: the same file sent in the three modes over the same real path, with both stations recording what they hear, so that the comparison can be run again offline. [testing-on-air.md](testing-on-air.md) describes how, and [the open questions](../ROADMAP.md) list what else is not known, among them what a stronger code would add and why the sample-level modem reaches only about two-thirds of the link-level figures.

## Sources

- Jose Alberto Nieto Ros (EA5HVK), *VARA HF Modem Specification*, revision 2.0.0, April 2018, and the author's site, <https://rosmodem.wordpress.com/>.
- Recommendation ITU-R F.1487, *Testing of HF modems with bandwidths of up to about 12 kHz using ionospheric channel simulators*.
- K. Davies, *Ionospheric Radio*, Peter Peregrinus, 1990. Background for the section on the ionosphere.
- C. C. Watterson, J. R. Juroshek and W. D. Bensema, "Experimental confirmation of an HF channel model", *IEEE Transactions on Communication Technology*, vol. 18, no. 6, 1970.
- Simulator and results: the [`sim`](../sim) folder of this repository. `ratchet_sim.py` produces the main grid, `sensitivity.py` the sensitivity runs, and `modem.py` the test modem. The two-program modem is in the [`modem`](../modem) folder.
