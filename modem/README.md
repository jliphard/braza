# The Braza test modem

Two modems and a simulated ionosphere, all running on one computer. One modem sends a file or a stream of bytes; the other receives it after the signal has been through fading, multipath and noise.

This is a test bed for hybrid ARQ, of our own design. It is not compatible with any other modem and is not ready for use on the air. See [../docs/protocol.md](../docs/protocol.md) for what it transmits and [../docs/interface.md](../docs/interface.md) for how to connect to it.

## Layout

| Folder | What it is |
|---|---|
| `core` | Library: the waveform, the code, framing, the station logic, the channel model and sample-rate conversion. No dependencies. |
| `modem` | `braza-modem`, one station. |
| `channel` | `braza-channel`, the simulated channel that connects two stations. |

The three programs exchange audio samples over local network sockets. The channel acts as the clock, so a run is repeatable and ten minutes of radio time take about a second.

## Set up

You need the Rust toolchain. On a Mac:

```
brew install rustup
rustup default stable
```

On Linux or Windows, install it from <https://rustup.rs>.

## Try it

From this folder:

```
./run_link.sh ../README.md --verbose
```

This builds everything, starts the channel and both modems, sends the file, and checks that the copy matches. With `--verbose` each modem prints a line per transmission.

Change the conditions:

```
./run_link.sh ../README.md --snr 6 --doppler 0.2 --mode ir
./run_link.sh ../README.md --snr 6 --doppler 0.2 --mode chase
./run_link.sh ../README.md --snr 6 --doppler 0.2 --mode discard
```

| Option | Meaning | Default |
|---|---|---|
| `--mode` | `discard` (resend, forget the failed copy), `chase` (resend and combine) or `ir` (send extra parity and combine) | `ir` |
| `--snr` | Signal-to-noise ratio in dB, in 3 kHz | 10 |
| `--doppler` | Doppler spread in Hz; 0 for a steady channel | 0.5 |
| `--delay-ms` | Delay of the second path | 1 |
| `--seed` | Selects the fading and noise sequences | 1 |
| `--margin` | Receiver's safety margin in dB | +2, −2 or −3 by mode |

To run the three programs yourself, or to feed data through a local port, see section 7 of the interface specification.

## Through the speaker and microphone

The same two modems can talk through the air in the room, sharing the computer's speaker and microphone:

```
./run_acoustic.sh ../LICENSE
```

This builds the modem with sound-card support, which brings in one outside library (cpal), then plays and listens in real time. Turn the speaker to a moderate volume. You will hear five-second bursts of hiss with a chirp at each end. The first run asks for permission to use the microphone.

Each modem prints the input level every five seconds, so silence in the log means nothing was heard, not that nothing is running. A room does not fade, but it echoes for longer than the modem's guard interval, and voices and music land in the same band. Expect the lower and middle speed levels. Start with a short file.

## Tests

```
cargo test --release
```

The tests include whole transfers between two stations through the fading channel, in every mode.

## What it shows

A 40,000-byte file, two paths 1 ms apart, margins tuned for each mode:

| Mean SNR, Doppler spread | Discard | Chase | Incremental redundancy |
|---|---|---|---|
| 0 dB, 0.2 Hz | 172 bit/s | 290 bit/s (+69%) | 266 bit/s (+55%) |
| 6 dB, 0.2 Hz | 451 bit/s | 671 bit/s (+49%) | 754 bit/s (+67%) |

Every transfer in every test delivered a byte-identical file. The combining modes also tolerate a badly chosen margin far better than the baseline does.

## Limits

- Sound-card audio uses the default input and output devices at whatever rate they run. There is no device selection and no transmit keying for a radio yet.
- Carrier frequency and sample rate are assumed exact.
- One direction of data per session, and no station identification.
- The code is a convolutional code. A turbo or LDPC code would shift every threshold down.
