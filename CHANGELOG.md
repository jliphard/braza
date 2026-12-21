# Changelog

All notable changes to Braza are recorded here. Versions below 1.0 make no promise of compatibility: the protocol and the interfaces will change.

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
