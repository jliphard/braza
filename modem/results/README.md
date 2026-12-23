# Margin measurements

Output of `cargo run --release --example margins`, kept so the figures in the documents can be checked. Each row is the mean over the channel realisations run: throughput in bit/s, and the fraction of packets that needed a repeat.

| File | Command | What it holds |
|---|---|---|
| `margin-grid.tsv` | `margins 900 2 all` | Fixed margins from −4 to +4 dB and that earlier learning rule with five target failure rates, on steady, interrupted and fading channels. Run before discard mode was changed to follow the receiver's request after a failure, so its discard rows show the old behaviour. |
| `discard-readapt.tsv` | `margins 900 2 readapt` | Discard mode with and without that change. |
| `fixed-margins.tsv` | `margins 900 2 fixed` | Fixed margins from −4 to +4 dB, with the receiver that fits the channel across frequency (after 0.4.0). The tuned figures in the documents are the best margin for each mode in this file. |
| `default-and-learned.tsv` | `margins 900 2 final` | Default fixed margins and `--learn-margin`, with the receiver that fits the channel across frequency (after 0.4.0). |
| `burst.txt` | `cargo run --release --example burst` | What one 1 s burst of noise costs, by where in the frame cycle it lands. Rerun with the receiver after 0.4.0; unchanged but for two cells. |
| `interferer.tsv`, `interferer-before.tsv` | `margins 900 2 interferer` | A steady interfering signal inside the band, with the receiver that measures noise per carrier and with the one before that. The first file is rerun after 0.4.0, with Chase repeats on changing carriers. |
| `levels.tsv` | `margins 900 2 levels` | Default margins with and without `--learn-levels`, on six channels with an interfering signal and the fourteen ordinary ones. |
| `profiles.tsv`, `profiles-before.tsv` | `cargo run --release --example profiles -- 1800 4` | The three modes with default margins on white noise, good multipath (0.5 ms, 0.1 Hz) and poor multipath (2 ms, 1 Hz), 0 to 20 dB. Four channel realisations of 30 minutes each. The second file is the receiver that drew straight lines between pilots. |
| `rooms.tsv` | `margins 600 1 room`, then `margins 600 1 finalroom` | A simulated reverberant room shared by both stations. The discard rows of the first run include the change. Its `loop` columns come from an earlier form of the learning rule that also added 1 dB for each third or later failed transmission; the `learned` rows are the released rule. |

The first argument is simulated seconds per run and the second the number of channel realisations. The `readapt`, `tune` and `room` selections were used during development; `readapt` now compares the code with itself, since the change is permanent.
