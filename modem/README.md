# The Braza test modem

Two modems and a simulated ionosphere, all running on one computer. One modem sends a file or a stream of bytes; the other receives it after the signal has been through fading, multipath and noise.

This is a test bed for hybrid ARQ, of our own design. It is not compatible with any other modem and is not ready for use on the air. See [../docs/protocol.md](../docs/protocol.md) for what it transmits and [../docs/interface.md](../docs/interface.md) for how to connect to it.

## Layout

| Folder | What it is |
|---|---|
| `core` | Library: the waveform, the code, framing, the station logic and the channel model. No dependencies. |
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

To run the three programs yourself, or to feed data through a local port, see section 6 of the interface specification.

## Tests

```
cargo test --release
```

The tests include whole transfers between two stations through the fading channel, in every mode.

## What it shows

A 40,000-byte file, two paths 1 ms apart, margins tuned for each mode:

| Mean SNR, Doppler spread | Discard | Chase | Incremental redundancy |
|---|---|---|---|
| 0 dB, 0.2 Hz | 186 bit/s | 293 bit/s (+58%) | 291 bit/s (+56%) |
| 6 dB, 0.2 Hz | 493 bit/s | 671 bit/s (+36%) | 727 bit/s (+47%) |

Every transfer in every test delivered a byte-identical file. The combining modes also tolerate a badly chosen margin far better than the baseline does.

## Limits

- The audio stream is a socket to the simulator. A sound-card backend comes next.
- Carrier frequency and sample rate are assumed exact.
- One direction of data per session, and no station identification.
- The code is a convolutional code. A turbo or LDPC code would shift every threshold down.
