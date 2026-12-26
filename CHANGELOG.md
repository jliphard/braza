# Changelog

All notable changes to Ratchet are recorded here. The project was called Braza up to release 0.3.0, and entries from that time keep the names then in use. Versions below 1.0 make no promise of compatibility: the protocol and the interfaces will change.

## Unreleased

### A tone, to find out whether a path exists

- `--tone` sends an identification, ten seconds of steady tone and an identification. `--tone-read FILE` reads any receiver's recording of it: whether it was heard, how strong against the noise, how far off frequency, how much the path spread it, and which of a sounding's packets could be read at that strength. `--tone --sound` sends both in 86 seconds, and one recording can be read for both. `tools/sound-listen` takes `--tone` and `--both`.
- The reason is the first evening on the air: seven receivers answered "no sounding heard", which does not tell a dead path from one 10 dB short. The tone carries all of the transmitter's power at one frequency, 7 dB above a data transmission's average, and is looked for in a slice 1 Hz wide. In simulation it is found, steady or fading, with data at -28 dB, which is 22 dB below the slowest packet a sounding sends; its strength reads within about 1 dB and its frequency within 0.1 Hz.
- It is two notes, 1100 Hz and then 1900 Hz. A single tone at 1500 Hz, tried first, was "found" in 13 of 19 real recordings that held none: the bands are full of steady carriers. Two notes in turn, and a rule that a weak pair must sit within 25 Hz of where it was sent, brought that to 0 of 19. A pair further out, up to 450 Hz, is accepted only when strong, which is the case of an uncalibrated receiver beside its transmitter.
- Nineteen recordings is few.

### The tone on the air, and what it said

- On 26 December 2026, at midday on 7.113 MHz, the project's 10 W station sent the tone three times with eight public receivers recording. Two heard it every time, Mojave at 430 km and western Montana at 1,220 km, and a third, Lake Chelan at 1,180 km, heard it once at the edge of what the reader will claim. Each time the receivers that heard it agreed on when it started and on its frequency to a few tenths of a hertz. This is the first Ratchet transmission received over the ionosphere.
- It measured the transmitter: 0.8 to 1.1 Hz high at 7.113 MHz by three GPS-referenced receivers, which is 0.15 parts in a million. The 145 Hz of the evening before was all the HackRF's.
- It found a fault no decode could have. The radio's power meter read 3 W on the first note where a tone should drive a 10 W radio to nearly 10 W: the drive was 5 dB low, and everything sent the evening before had gone out averaging about 0.6 W. With the computer's output raised 5 dB the notes read 7 W and 3 W, and the tone at Mojave rose from about -10 dB to -4 dB in 3 kHz.
- The two notes differ by more than 3 dB at the radio's meter, so the transmit audio path loses that much between 1100 and 1900 Hz. Not yet measured properly.
- It says where data stands. Properly driven, data from this station would arrive at Mojave near -11 dB, and the modem's slowest mode needs about -6 dB. So at 10 W, at midday, on its best path, this station is about 5 dB short of the modem working at all and 11 dB short of the slowest packet in a sounding. That is the first measurement of how far a low-power station is from being able to use Ratchet, and an argument for a slower mode.

### A station made ready by one command

- `tools/preflight` gets a Lab599 TX-500 on a Digirig, on a Mac, ready to transmit: it checks that the sound card is there, sets the computer's levels for it in decibels, asks the radio how it is set and puts right its mode, frequency, power and DIG gain, and starts `rigctld`. It transmits nothing. Each of those was got wrong by hand on the first evening.
- `tools/mac-audio.swift` reads and sets one sound device's level on a Mac, by name, in decibels. macOS's own controls act on the selected output, which is usually the speakers, and show no numbers.
- `tools/sound-listen --transmit` starts the transmission itself once the receivers are recording, so one command records, sends and reads.
- The preflight script's radio commands were tried against a stand-in for the radio, not yet the radio.
- The protocol gains section 14.8.

### Corrections

- The guide said to judge transmit drive on the Lab599 TX-500 by its ALC meter. On that radio the ALC is protection against a bad antenna match and says nothing about drive. The entry now says so, and what to go by.

## 0.5.3 (2026-12-25)

### The first time through a radio

- A sounding went from the modem through a Digirig, a Lab599 TX-500MP at 10 W and an antenna on 7.110 MHz, and was recorded by a HackRF in the same house. Read back, it gave the station's call sign from both identifications, all sixteen data transmissions at about 30 dB, and all four packets from their first transmission, the fastest included. That is the first Ratchet signal to pass through a real transmitter and a different receiver. It is a path of a few metres with no ionosphere in it, so it says the signal survives the radio and says nothing about fading.
- The same evening seven public receivers 220 to 4,160 km away recorded three soundings from that station and heard none of them. The first two went out with almost no power because the radio's own input gain for data was set low; the third was at full drive. A 10 W radio sends this signal at about 2 W on average, because the signal's peaks are about ten times its average, and that was not enough on those paths at that hour. Nothing has yet been decoded after crossing the ionosphere.
- The HackRF was 145 Hz off frequency, and the modem as it stood could not read the recording: it found all eighteen preambles and no headers. Hence the next change.

### Recordings from receivers that are off frequency

- `--sound-read` and `--replay` now read a recording whose receiver was up to about 390 Hz off frequency. A live station follows a signal up to about 94 Hz either way, which covers any radio's dial; an inexpensive software receiver can be 150 Hz out at 7 MHz. A recording that cannot be read as it is, is moved by 150 or 300 Hz either way until a call, an answer or an identification in it reads whole, then read from there. `--sound-read` says how far the recording was off and that it was moved.
- This needs one control frame in the recording to be readable. A recording too weak for that is read only where it was sent.
- Checked on the recording above, which now reads without help, and in simulation at offsets of -330 to +360 Hz. Over six fading paths, reading 150 Hz away delivered the same packets as reading in place.

### The project's own station

- The Lab599 TX-500 entry in the tester's guide is now from experience: keying through the Digirig's control line, the radio's data input gain, where macOS keeps the volume that matters, and setting power from the computer. The other radios' entries are still from manuals.

### The host interface becomes Tincan

- The host interface has moved to a repository of its own, [Tincan](https://github.com/jliphard/tincan), with its specification and a Go client whose message types are generated from the schema. Nothing on the wire changed: a 0.5.2 modem is a Tincan modem.
- The Winlink client Pat, on a working branch, has delivered messages between two Ratchet modems through the simulated ionosphere at 14 and 6 dB. A call nobody answers, a transfer aborted halfway and sent again, and a modem restarted under a listening Pat all behaved. Nothing has been on the air.
- The suggestion for a single-connection, protobuf host interface came from Martin Hebnes Pedersen (LA5NTA), Pat's author.

### Sounding: a test that needs one station

- `--sound` sends a fixed sequence, one way, in 70 seconds: an identification, four known packets at levels 2, 4, 7 and 9, and an identification again. Each packet goes out as its first transmission, the two top-ups incremental redundancy would send, and the repeat Chase would send. Nothing answers: the header carries a mark that every station in or out of a session takes for unreadable.
- `--sound-read FILE` reads any receiver's recording of that sequence and says what was heard of each transmission, which packets decoded from which combinations, and what discarding, Chase and incremental redundancy would each have delivered over that path. One station and a public receiver can now compare the three on a real path.
- In simulation over twelve fading paths at 4 to 13 dB, 30 of 48 packets decoded by discard and resend, 42 by Chase and 42 by incremental redundancy. Through what a KiwiSDR does to the audio the same recordings gave 29, 41 and 41, and with automatic gain control 29, 40 and 40. Nothing has been tried on the air.
- It compares the ways of repeating on packets at fixed speeds. A session also chooses its speed, which a sounding does not, so these are not session throughputs.
- The protocol gains section 14.7 and the meaning of mode 3 in the header. Nothing else about it changes: 0.5.2 stations work with this one, and log a sounding as frames with unreadable headers.

### Hearing your own signal somewhere else

- `tools/sound-listen` records a sounding on several public KiwiSDR receivers at once, through the KiwiSDR project's own recording program, and reads each recording: one transmission, several paths. With `--survey` it records WWV instead and reports each receiver's tuning error and filter. `docs/receivers.md` lists receivers that have worked.
- Two real KiwiSDR recordings, of WWV, have been read by the modem without trouble: 16-bit, 12,000 samples a second. One receiver was 0.02 Hz off frequency and the other 0.44 Hz. Neither held a sounding, so reading a real one is still untried.

- `--replay` reads any ordinary WAV file, not only the modem's own recordings: 8, 16, 24 or 32-bit whole numbers or 32-bit floating point, one channel or several (the first is used), at 8 kHz or any higher rate. A recording made by another receiver, such as one of the public KiwiSDR receivers, can be decoded directly.
- Checked in simulation: a recording of ten calls, put through what such a receiver does to audio (12 kHz, 300 to 2,700 Hz, 16 bits, with and without automatic gain control), gave all ten calls back. So did the same audio with the receiver's clock 100 parts in a million fast and slow, which is the first check that a sound card running slightly off speed does no harm. No file from a real receiver has been tried.
- The tester's guide says how to listen for your own transmission on a distant receiver.

## 0.5.2 (2026-12-23)

No change to the modem or the protocol: a station running 0.5.2 works with one running 0.5.1. This release brings the downloads up to date with the documents.

### Programs

- When a `--test` run ends, the program now says to email the folder to test.hf.ratchet@proton.me or attach it to an issue. The programs of 0.5.1 named only the issues page.
- The tester's guide packed with each download is the current one.

### Documents

- The README is now a front door: what Ratchet is, how to help test it, how to try it without a radio, and what has been found. The explanation it used to carry is in `docs/report.md`, where it already was.
- `ROADMAP.md` is rewritten as a list of open questions. The old one described work finished weeks ago.
- `CONTRIBUTING.md` says how to send test results and changes. Its rules about VARA material are unchanged.
- Out-of-date statements about tuning error removed from the report, the protocol and the modem's README.
- Testers can find each other without anyone in between: a test partners board and a test results board in the repository's Discussions, each with a form, and the README and the guide point to them.
- The tester's guide has settings for common radios: Icom IC-7300 and IC-705, Yaesu FT-991A, Xiegu G90 and Lab599 TX-500 with a Digirig. They are taken from the makers' manuals and Hamlib's list of radios and none has been tried on the air.
- The README opens with a short "How to help": two commands, example frequencies for US stations, and where to send the result.
- The tester's guide says how to rehearse alone into a dummy load, and how to decode your own transmission with a second receiver. The decoding part was checked in simulation: a listener with a different call sign logs each call it hears and stays silent.
- Test results can be sent by email, to test.hf.ratchet@proton.me. The README and the tester's guide say so.

## 0.5.1 (2026-12-23)

### For a first test on the air

- Radios tuned apart. Two radios are never on exactly the same frequency, and until now the modem assumed they were: 3 Hz of offset made a 30 dB signal read as 7 dB, and 8 Hz left nothing. In a session the receiver now measures the offset of every transmission, up to about 100 Hz either way, and takes it out, along with the shift in timing that an offset gives the preamble. Eighty simulated sessions at random offsets up to 80 Hz took the same time as the same sessions with none. Without call signs nothing changes.
- `--test`: one command per station for an on-air test. It sends a known file each way, checks what arrives, and leaves a folder with a log of every frame and a recording of what the receiver heard.
- Programs to download. A workflow builds `ratchet-modem` and `ratchet-channel` for Linux, macOS and Windows when a version is tagged. It has not run yet: this release is its first trial.
- `docs/testing-on-air.md`, a guide for testers: what to connect, how to set levels, what to run, what to send back.
- `ratchet-channel --offset HZ` simulates two radios tuned apart.
- Still true: nothing has been tried with a radio.

### The room, after 0.5.0

- One run through a laptop's loudspeaker and microphone had the receiver of 0.5.0 slower than the one before it (1,521 against 1,814 bit/s, minutes apart, both losing most first transmissions at the top level). The next run of the same code went through without a single repeat, at 2,309 bit/s. The room varies from run to run by more than the receivers differ.
- That clean run was recorded and decoded again with noise added, by both receivers, on identical audio: the new one decoded 71 of 144 top-level frames across four noise levels and the earlier one 63. On this evidence the new receiver is no worse in a real room, and the slow run is not explained.
- The recording shows why the room is touchy. The microphone's own noise is 37 dB below the signal, yet the receiver reports 20 dB: what limits the link is distortion and reverberation, not noise. The top level needed about 15 dB there, against 12.5 dB on a clean simulated channel, which leaves little to spare.
- `--record` writes what a station hears to a WAV file and `--replay` decodes it again, so that a transfer over a real path can be studied afterwards. `run_acoustic.sh` takes `--record` for its receiver. Recordings are kept out of the repository by `.gitignore`: one made through a microphone holds whatever else was audible.

## 0.5.0 (2026-12-23)

### Receiver

- The channel estimate is fitted across frequency by least squares, for a spread of path delay the receiver picks for each transmission, where it used to draw straight lines between pilots. Nothing on the air changes.
- The thresholds of eight of the eleven levels fall by 0.5 to 1 dB.
- With two paths 2 ms apart, the old receiver could not use its fast levels at any SNR. On the poor-multipath profile at 20 dB the baseline rises from 675 to 1,657 bit/s and incremental redundancy from 1,664 to 2,446.
- Every published figure is rerun. The better receiver helps the baseline most, so hybrid ARQ's gain is smaller than reported before: 58%, 39% and 25% at 0, 6 and 12 dB for incremental redundancy, where it was 59%, 47% and 38%; 27 to 32% with bursts, where it was 35 to 38%.
- The room measurements (`rooms.tsv`) are not rerun.

### Chase repeats

- A Chase repeat now puts its bits on other carriers than the transmission before it. It used to put the same bits on the same carriers, so those under a narrow interfering signal stayed under it and combining gained nothing there. This changes what Chase mode transmits from the second transmission of a packet on; discard and incremental redundancy are untouched, and their figures are identical.
- With an interfering signal in the band Chase carries 20 to 85% more than before (729 to 1,259 bit/s in the case that prompted it). Without one it is unchanged within 3%.
- It had looked as if plain discard beat Chase under interference. Most of that was the margins: discard's default is 4 dB more cautious, and with the same margin the three modes were level.
- With part of the band jammed, the levels no longer fail in order: the lightly coded ones (rates 3/4 and 5/6) fail at an SNR where 16-QAM at rate 1/2 gets through, and one margin for all levels cannot say so.
- `--learn-levels`, off by default: the receiver also keeps a margin for each level, raised when that level fails although the SNR measured on the failed transmission says it should have worked. With an interfering signal in the band this adds 29% for discard, 10% for Chase and 2% for incremental redundancy over six cases. Without one it is within 2% for discard and Chase and costs incremental redundancy 0.5% on average, 4% at worst. Measured by `margins 900 2 levels`, in `modem/results/levels.tsv`. With the option off, all 60 cases are identical to before.

### For on-air tests

- Sound devices can be chosen by name: `--audio-in`, `--audio-out`, and `--list-audio` to see them.
- Keying a transmitter through Hamlib's `rigctld` (`--rigctld`, with `--ptt-lead-ms` and `--ptt-tail-ms`). The modem unkeys when it starts, when it stops and when it is interrupted, and never holds the transmitter keyed for more than 30 s.
- A tone before each transmission for radios keyed by VOX (`--vox-tone`).
- `modem/ptt_test.py` checks keying against a stand-in for rigctld. None of this has met a radio.
- `profiles` takes a Doppler spread and a delay, to measure a channel of your choosing.

### Direction

- Ratchet is a research project and says so in the README: measurements and code that reproduces them, with no support and no plan to seek gateway adoption.
- A new measurement, `cargo run --release --example profiles`: the three repeat modes on white noise, good multipath (0.5 ms, 0.1 Hz) and poor multipath (2 ms, 1 Hz) from 0 to 20 dB. Results in `modem/results/profiles.tsv`.

### Host interface

- The host interface is built. `ratchet-modem --host-port 7300` waits for a host program, which sets the call sign, listens or calls, sends and receives, and closes, all over one connection of Protocol Buffers messages (`docs/host-interface.md`, `docs/host.proto`).
- The modem encodes and decodes the messages with its own code and still has no dependencies. That code is tested byte for byte against 60 messages written by the standard Protocol Buffers library.
- An example host in Python, `modem/host-example/ratchet_host.py`, and `modem/run_host.sh`, which runs two of them against two modems and the simulated ionosphere.
- `modem/host-example/host_test.py` checks the interface's rules from outside on every message: refusals, a full queue, data both ways, `Disconnect` with data still queued, `Abort`, an unanswered call, a host that vanishes. It needs Python and is not part of `cargo test`.
- A running station takes commands: call, listen or not, abort, identify now, and settings. A station is no longer a caller or a listener for life: the same one can take a call, then make one.
- A station told to leave at once sends one goodbye, and reports what the other station confirmed.
- A station that missed the goodbye is told again when it next identifies. In 400 stress exchanges with deaf spells none ended with a station timing out, where ten of 2,200 had before.
- The key lead: a set time between deciding to transmit and the first sample, 50 ms for a host unless it asks otherwise, so that the host can key a transmitter. Tested at 50 and 300 ms.
- Changes to the draft: `Progress.delivered` may step back when a false acknowledgement is repaired; `CLOSED_BY_HOST` no longer promises that nothing was lost, the counts say; `Heard` reports every control frame decoded.
- Not yet tested: the host port with a sound card, any real host program, and keying a real transmitter.
- The one-way regression grid is still identical in all 84 cases.

### Short messages and verified delivery

- Short packets. In a session a message of up to 364 bytes goes in a packet a quarter of a frame long. A short exchange takes about 2.3 s per message at 20 and 6 dB and 3.8 s at 0 dB, where it took about 7 s.
- A count of bytes received, under a checksum, in every control frame. A station that learns the other has fewer of its bytes than the acknowledgements led it to believe sends them again, and a station checks the count before it closes a session. A stream with a hole in it is now repaired where it used to end the session.
- Acknowledgements are checked more strictly in a session, so that the other station's data is not mistaken for one. A stress run had shown exactly that: a falsely heard "accepted" lost 62 bytes without any sign.
- A session that closes without the last bytes being confirmed says so: "closed, delivery not confirmed".
- A false preamble heard while a station waits before repeating no longer makes it transmit at once, which had put two stations in step for good in one stress case.
- Sixteen tests of sessions and two-way data. One-off stress runs of 2,200 exchanges, with both stations deaf at random for up to 20 s on channels down to 0 dB, lost no byte and stalled nowhere; ten ended with one station timing out, having been deaf through the other's goodbye.
- The one-way regression grid is still identical in all 84 cases.

### Modem

- Sessions. Stations given call signs (`--mycall`, and `--call` for the sender) open a session with a call and an answer, and close it with a goodbye from each. A listener answers only calls addressed to it.
- Station identification. The frames that open and close a session carry both call signs in plain text, and both stations identify at least every ten minutes.
- An idle session is kept alive, and a station that hears nothing for two minutes says goodbye and leaves.
- Control frames, the new frame type that carries all of this, are as robust as the slowest data level.
- Data in both directions. Inside a session either station may send. One has the turn at a time: it passes with the last packet of a message, and a station with nothing to send offers it, at intervals that grow from 1.5 to 30 s. Either station may close the session.
- Recovery when the handover goes wrong: a lost acknowledgement, two stations that each believe they have the turn, or neither. The turn changes hands only on a packet whose checksum is good.
- A session ends, and says why, if a station finds a hole in the byte stream. It never hands its host one.
- Digital silence, as from a muted sound device, is no longer read as a valid header.
- Without call signs nothing changes, on the air or in any figure: the 84 cases of the regression grid are identical.
- Fourteen tests of sessions and two-way data, among them 60 exchanges with each station deaf at a random moment. One-off runs of 900 such exchanges on steady and fading channels, with deaf spells of up to 20 s, lost no byte and stalled nowhere.

### Known limits

- Nothing has been tried with a radio: keying, device selection and the whole modem have met only simulations, stand-ins and a loudspeaker.
- Two radios some hertz apart in frequency are not allowed for.
- The room measurements are from before the new channel estimate.
- Data transmissions carry no address, so a station in a session acknowledges data from a third station on the same frequency.
- A station cannot ask for the turn while the other is sending.
- A message just too long for a short packet costs a full frame, about 7 s.

## 0.4.0 (2026-12-22)

The project is renamed Ratchet, and the receiver learns to cope with interference. Simulation and bench use only; not for use on the air.

### Renamed

- The project is now Ratchet, and the repository is `jliphard/ratchet-hf`. A ratchet turns one way only: a failed transmission is kept and built on. The earlier name leaned on another modem's; this one describes what the modem does. Nothing is encrypted.
- The programs are `ratchet-modem` and `ratchet-channel`, and the library is `ratchet-core`. `sim/braza_sim.py` is `sim/ratchet_sim.py`.
- The audio socket's opening bytes are `RATCH` and interface version 2, where they were `BRAZA` and version 1. Programs from before and after this release do not connect to each other.
- Nothing transmitted has changed. The waveform, framing and seed constants are as in 0.3.0.

### Modem

- The receiver weighs each symbol by its own noise. Until now one noise figure covered a whole frame, so the symbols hit by a short burst of interference were trusted as much as the clean ones. Their wrong values spoiled the frame, and in the combining modes they spoiled the stored copy that later transmissions were added to. A symbol with more than 2.5 times the frame's usual noise is now given its own, larger, noise figure.
- The SNR the receiver reports leaves out symbols hit by a burst. A frame that lost one second to a burst used to report about −5 dB on a 20 dB channel, and the receiver then asked for the slowest level.
- After a preamble that leads to no readable header, the receiver resumes its search 20 ms past the false start. It used to skip the whole header length, 1.24 s, and so missed a real frame starting inside that stretch.
- Tests that fail if one burst costs more than about one frame, or if a station that hears its own reply late leaves the next frame unanswered.
- `examples/burst.rs` measures what one burst costs at each point of the frame cycle. Its output is in `modem/results/burst.txt`.

### Narrow interfering signals

- The receiver measures noise for each carrier as well as for each symbol. It used one figure for all 61 carriers, so a signal spoiling three or four of them was trusted like the rest. A steady signal 100 Hz wide and as strong as the wanted signal cut a 20 dB channel from 2900 bit/s to between 60 and 122; it now leaves 811 to 1633. A carrier 10 Hz wide left 4 to 42 bit/s and now leaves 769 to 1446.
- A pilot under an interfering signal is left out of the channel estimate, and the reported SNR counts each carrier at its own noise.
- Fading, steady and burst channels without such a signal are unchanged. The simulated room gains 8 to 43%.
- `margins ... interferer` runs these cases; results are in `modem/results/interferer.tsv`, with the earlier receiver's in `interferer-before.tsv`. A test fails if a strong tone in the band stops the link.
- Open: under a strong steady interferer discard beats Chase, which is not yet understood.

### What went wrong in the room

- Two stations sharing a loudspeaker and microphone hear their own transmissions a little late. The last 15 ms of a "not accepted" reply asking for level 10 passes for a frame preamble. The receiver then spent 1.24 s reading a header that was not there, and the sender's real repeat, which began inside that stretch, went unanswered. In a run with a television playing, six of eight "not accepted" replies were followed by exactly this: 22 transmissions for 8 packets.
- This cost the modes that repeat most. It explains much of the room result reported in 0.2.0 and 0.3.0, and most of what the simulated room was showing, which 0.3.0 put down to echo. In the simulated room, with default margins, discard goes from 1376 to 1863 bit/s, Chase from 1406 to 1653 and incremental redundancy from 1930 to 2492.
- Measured in the same room with the television on, before and after: 1067 bit/s with 22 transmissions for 8 packets, then 1957 bit/s with 12. The false starts still happen, four in the second run, but each real frame was read 0.4 s later and none went unanswered.
- It does not arise between two radios, where a station does not hear itself. Fading, steady and burst channels are unchanged to the last digit.

### Measured

- One 1 s burst on a steady 20 dB channel used to cost about 12 s in discard mode (a failed frame, then a frame at the slowest level) and about 12 s with incremental redundancy (three further transmissions). It now costs one frame, 6 s, in discard mode, and 2 to 6 s with incremental redundancy. Chase is unchanged at 6 s.
- On channels with repeated bursts, throughput rises by 7 to 50%. On steady and fading channels it is unchanged within 2%. `modem/results/default-and-learned.tsv` is updated; the 0.3.0 values are in that release.
- With repeated bursts, incremental redundancy carries 35 to 38% more than discard (2251 against 1673 bit/s, and 1547 against 1123).

## 0.3.0 (2026-12-21)

A fairer baseline, corrected figures, and corrections to what 0.2.0 said about the room. Simulation and bench use only; not for use on the air.

### Modem

- Discard mode follows the receiver after a failure. It used to repeat a failed frame at the same speed level; it now resends the bytes at the level the receiver asks for. This makes the baseline 10 to 20% faster at 6 and 12 dB on fading channels.
- `--learn-margin`: the receiver steers its safety margin so that a set share of first transmissions fail. Off by default; `run_acoustic.sh` turns it on.
- `examples/margins.rs` measures throughput for every mode and margin on steady, interrupted, fading and reverberant channels. Its output is in `modem/results`.

### Changed figures

- Because the baseline improved, and because figures are now averaged over thirty simulated minutes instead of one file transfer, the tuned results at 0.2 Hz Doppler spread are 195, 311 and 311 bit/s at 0 dB (Chase +59%, incremental redundancy +59%), 519, 671 and 763 bit/s at 6 dB (+29%, +47%), and 1091, 1321 and 1509 bit/s at 12 dB (+21%, +38%). Release 0.2.0 reported +55% at 0 dB and +67% at 6 dB for incremental redundancy.

### Corrections

- The 0.2.0 notes put the room result down to the channel being steady. Simulation does not support that: on steady noise, with or without bursts of interference, the negative margins still win. A simulated room with strong echo reproduces it, but the real room, once quiet, ran every mode at the top level without a failure (2307 and 2321 bit/s for incremental redundancy and discard). The losses came with the television on and their cause is not pinned down.
- A later run was reported as "RECEIVED FILE DIFFERS". The transfer was correct: the file being sent was edited on disk while the test ran.
- The 0.2.0 notes called Chase's extra transmissions in the room unexplained. The counts show two packets abandoned after six failed transmissions each.

### Measured in a room

- With no other sound in the room, SNR held at 21 dB and every frame decoded first time at the top level in all three modes: 2307 to 2321 bit/s for a 13 kB file.
- One notification beep from the same computer cost four extra transmissions, about 27 s, two of them frames whose header could not be read. Lost headers appear in every run that went badly and are the next thing to examine.
- The learned margin has not yet met real interference.

## 0.2.0 (2026-12-21)

The modem leaves the simulator for the first time: two stations can talk through a room. Simulation and bench use only; not for use on the air.

### Modem

- Sound-card audio, behind the `soundcard` build feature: with `--audio` a modem uses the default speaker and microphone, and two modems on one computer can talk through the room (`modem/run_acoustic.sh`).
- Sample-rate conversion between a sound card's rate and the modem's 8 kHz.
- The receiver measures noise inside the band as well as above it, so that echoes and interference lower its SNR estimate.
- The receiver learns its safety margin from results: repeated failures of a packet raise it, quick successes lower it. Plain repeats no longer stall against a steady echo.
- Results no longer depend on which modem connects to the channel simulator first.
- A test that runs two stations sharing one speaker and microphone in a simulated reverberant room.

### Changed figures

- With the receiver changes above, the tuned results at 0.2 Hz Doppler spread are 172, 290 and 266 bit/s at 0 dB and 451, 671 and 754 bit/s at 6 dB, for discard, Chase and incremental redundancy. Release 0.1.0 reported 186, 293, 291 and 493, 671, 727.

### Measured in a room

A first test on real hardware: a MacBook Pro's built-in speaker and microphone, with a television playing in the room. A 12 kB file was sent once in each mode, with default margins. All three arrived intact.

| Mode | Throughput | Transmissions for 7 packets | Frames or acknowledgements lost |
|---|---|---|---|
| Discard | 2207 bit/s | 7 | 0 |
| Incremental redundancy | 1090 bit/s | 18 | 2 |
| Chase | 794 bit/s | 19 | 5 |

The classical scheme was twice as fast as either form of hybrid ARQ. One run per mode with changing interference is too little to rank them, but the direction has a plain explanation. The room is a steady channel at about 20 dB with no fading, so nothing the sender is told goes stale. A cautious margin then picks a level that works every time, and the negative margins that pay on a fading channel pick levels that fail on the first try whenever interference lowers the SNR. This result says nothing for or against the HF case, which rests on fading. It does show two faults in this version:

- The default margins for Chase and incremental redundancy are wrong for a steady channel.
- The receiver's learned margin backs off only after a packet fails twice, so it learned nothing from packets that needed one repeat.

Chase also lost five frame headers where discard lost none. That is unexplained.

### Known limits

- Sound-card audio uses the default devices only, with no device selection and no transmit keying. Its only test on real hardware is the one described above: one computer, one room, five transfers.
- Carrier frequency and sample rate are assumed exact.
- Data flows one way per session.
- No station identification and no connection setup.

## 0.1.0 (2026-12-21)

First release. Simulation and bench use only; not for use on the air.

### Analysis and simulation

- Technical report: the ionospheric channel, automatic repeat request, the timing mismatch between fading and speed selection, and results (`docs/report.md`).
- Link-level simulator of a generic adaptive HF link, comparing discard, Chase combining and incremental redundancy (`sim/braza_sim.py`).
- Sensitivity runs over channel realisations, ladder spacing, capacity gap, code rate and level-change limits, and the ten ITU-R F.1487 test channels (`sim/sensitivity.py`).
- Sample-level test modem in Python (`sim/modem.py`).

### Modem

- Three Rust programs with no outside dependencies (`modem/`): two stations and a simulated two-path fading channel, exchanging 8 kHz audio over local sockets.
- OFDM waveform: 61 carriers in 1.9 kHz, 5 s frames, pilot-based channel estimation.
- Rate-1/3 convolutional code with soft-decision Viterbi decoding; 11 speed levels from QPSK rate 1/12 to 16-QAM rate 5/6.
- Chirp preambles for frame detection; tone-burst acknowledgements.
- Stop-and-wait repeat in three modes: discard, Chase combining, incremental redundancy.
- Speed adaptation from the receiver's measured SNR.
- File transfer from the command line and a local data port for byte streams.
- Protocol specification (`docs/protocol.md`) and interface specification (`docs/interface.md`).

### Known limits

- The audio path is a socket to the simulator; there is no sound-card support yet.
- Carrier frequency and sample rate are assumed exact.
- Data flows one way per session.
- No station identification and no connection setup.
