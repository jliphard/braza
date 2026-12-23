# Open questions

Ratchet is a research project, so this is a list of things we don't know yet, roughly in the order we'd like to know them. If one interests you, open an issue and say so; several need nothing but a radio or a laptop.

## Does it work on the air?

Everything so far is simulation, or sound across a room. The first on-air contact hasn't happened. [The tester's guide](docs/testing-on-air.md) says how to try. Things we expect to learn at once:

- Whether the modem copes with a real radio's filters, level control and switching time between transmit and receive. Stations answer each other 200 ms after a transmission ends, which some radios may find short.
- Whether measuring and correcting the tuning difference between two radios works as it does in simulation, where it handles up to about 100 Hz.
- Whether keying by a tone, or through Hamlib, is reliable across radios.

## Do the gains survive a real ionosphere?

The headline figures come from a standard model of HF fading. A real path has more than one kind of trouble at once. Sending the same file in the three modes (`--mode ir`, `chase`, `discard`) over the same path, a few minutes apart, is the comparison this project exists to make. Recordings from such tests let us rerun the comparison offline on identical audio.

## Why does the top speed need more signal in a real room than in simulation?

Through a loudspeaker and microphone the fastest level needed about 15 dB where the simulator says 12.5 dB, and results changed with the heating fan running. We think moving air shifts the acoustic path during a frame, as the ionosphere does to a radio path, but haven't measured it. A recording with the fan on would settle it.

## Can the receiver choose its speed better under interference?

When part of the band is jammed, speeds stop failing in order: lightly protected ones fail where a heavily protected, denser one gets through. `--learn-levels` learns this from experience and helps by 2 to 29%, at a small cost when there is no interference. A rule that predicts it from the measured spectrum would be better.

## Would a stronger code change the picture?

The modem uses a 1970s convolutional code because it is simple. A modern code (LDPC or turbo) would raise every speed's efficiency, and the link-level model says it would raise the gain from incremental redundancy too. Nobody has tried it here.

## Smaller things

- Data frames carry no address, so a station in a session can be confused by a third station on the frequency.
- A station can't interrupt the other while it is sending.
- A message slightly too long for a short packet costs a full five-second frame.
- Keying through a serial port's RTS or DTR line, which many simple interfaces use.
- The sample-level modem gets about two-thirds of what the link-level model predicts, and the gap has never been broken down.

## Not planned

Ratchet isn't trying to become a supported product or to be adopted by mail gateways. Anyone building a modem for daily use is welcome to the findings and the code.
