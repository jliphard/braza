# Changelog

All notable changes to Braza are recorded here. Versions below 1.0 make no promise of compatibility: the protocol and the interfaces will change.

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
