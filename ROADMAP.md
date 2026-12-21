# Roadmap

Two tracks, in order of how much they ask of the other station.

## Track A: receiver-side combining

No change to anything on the air. The receiver keeps the soft values of a failed frame and combines them with the resend. Where the receiver's acknowledgements steer the sender's speed, it can also ask for faster levels than the measured SNR supports.

Simulated gain: about 55% at Doppler spreads of 0.1 to 0.2 Hz with a retuned margin, and about 25% with the margin left alone.

Open questions, in the order they block progress:

1. Is a resent frame bit-identical to the original? This can be answered by recording both transmissions off the air and comparing them.
2. How fast can the receiver move the sender? The simulation lets the level jump freely. A real protocol limits how far one acknowledgement can move it, which will cost some of the gain.
3. What does a sample-level receiver need to store per frame, and for how long?

## Track B: incremental redundancy

A change to the protocol. On a failed frame the receiver asks for extra parity instead of a full resend.

Simulated gain: a median of 47% across the grid and about 77% in the worst band of fading. This is an upper bound.

It needs:

- One new acknowledgement meaning "send more parity", with a size (quarter, half or whole frame).
- A rule both ends share for which parity bits go out in each increment.
- A way for two stations to discover that both support it, falling back to today's behaviour when one doesn't.

Track B is only possible with the cooperation of a modem's author.

## Simulator

Done: several channel realisations, ladder spacing, capacity gap, code rate (fixed and rising along the ladder), single-step level changes, and the ITU-R F.1487 channels. See the report.

A first sample-level test modem exists (`sim/modem.py`). It gives about two-thirds of the link-level gains.

Still to do:

- Find where the modem's shortfall comes from: the ladder, the channel estimate, the code, or the parity schedule.
- Add timing and frequency synchronisation, and acknowledgements that can be lost.
- Replace the convolutional code with a turbo or LDPC code.
- Add impulse noise and interference.
- Move from complex baseband to real audio, then to two sound cards.

## Before anything goes on the air

- Tell the author of VARA what this project is.
- Test only between stations whose operators have agreed to it.
