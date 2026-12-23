# The Ratchet test modem

Two modems and a simulated ionosphere, all running on one computer. One modem sends a file or a stream of bytes; the other receives it after the signal has been through fading, multipath and noise.

This is a test bed for hybrid ARQ, of our own design. It is not compatible with any other modem and is not ready for use on the air. See [../docs/protocol.md](../docs/protocol.md) for what it transmits and [../docs/interface.md](../docs/interface.md) for how to connect to it.

## Layout

| Folder | What it is |
|---|---|
| `core` | Library: the waveform, the code, framing, the station logic, the channel model and sample-rate conversion. No dependencies. |
| `modem` | `ratchet-modem`, one station. |
| `channel` | `ratchet-channel`, the simulated channel that connects two stations. |
| `host-example` | An example host program in Python, and a test of the host port from outside. |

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
| `--learn-margin` | Receiver adjusts the margin from results | off |

To run the three programs yourself, or to feed data through a local port, see section 7 of the interface specification.

## Through the speaker and microphone

The same two modems can talk through the air in the room, sharing the computer's speaker and microphone:

```
./run_acoustic.sh ../LICENSE
```

This builds the modem with sound-card support, which brings in one outside library (cpal), then plays and listens in real time. Turn the speaker to a moderate volume. You will hear five-second bursts of hiss with a chirp at each end. The first run asks for permission to use the microphone.

Each modem prints the input level every five seconds, so silence in the log means nothing was heard, not that nothing is running. A room does not fade, but it echoes for longer than the modem's guard interval, and voices and music land in the same band. Expect the lower and middle speed levels. Start with a short file.

## With a radio

[../docs/testing-on-air.md](../docs/testing-on-air.md) is the guide for testers, with programs to download and one command to run. What follows is the longer way round.

Nobody has done this yet. If you have two stations, or a friend with one, this is the measurement the project most lacks, and we would like your logs. Ratchet is an experiment: stay at the radio at both ends, keep to frequencies where your licence allows attended data under 2 kHz wide, and keep clear of the sub-bands used by automatic mail stations.

```
cargo build --release -p ratchet-modem --features soundcard
target/release/ratchet-modem --list-audio
```

Then, at the station that listens and at the one that calls:

```
target/release/ratchet-modem --role recv --mycall K7BBB --recv got.txt --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
target/release/ratchet-modem --role send --mycall W6AAA --call K7BBB --send hello.txt --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
```

`--rigctld` keys the transmitter through Hamlib's `rigctld`, which you start yourself for your radio. If your radio keys on VOX, leave it out and add `--vox-tone 100`. Both stations identify in plain text when the session opens and closes and at least every ten minutes. Add `--mode discard` or `--mode chase` at the sender to compare the three ways of repeating on the same path, which is the comparison we are after.

The two radios need not be tuned exactly alike: in a session the modem measures how far apart they are, up to about 100 Hz, and allows for it. The transmit level needs setting by hand so that the radio's ALC stays idle. Set the radio's own time-out timer as a second guard on the transmitter. Please open an issue with both stations' output, whatever happens.

Keying is tested against a stand-in for `rigctld` (`python3 ptt_test.py`) and not against a radio.

## Tests

```
cargo test --release
```

The tests include whole transfers between two stations through the fading channel, in every mode, and sessions that open, close, time out and identify.

## Sessions and call signs

Give each station a call sign and they open and close a session as two radio stations would. The sender calls, the receiver answers only a call addressed to it, each says goodbye at the end, and both identify in plain text at the start, at the end and at least every ten minutes.

```
cargo run --release -p ratchet-channel -- --snr 6 --doppler 0.5 &
cargo run --release -p ratchet-modem -- --role recv --mycall K7BBB --recv out.txt &
cargo run --release -p ratchet-modem -- --role send --mycall W6AAA --call K7BBB --send ../README.md
```

```
send:     0.02s  call  K7BBB de W6AAA (attempt 1)
send:     3.04s  connected to K7BBB
...
send:    41.46s  bye   K7BBB de W6AAA
send:    44.48s  session with K7BBB over: closed
```

Inside a session either station can send. One has the turn at a time; it passes with the last packet of a message, and a station with nothing to say offers it every so often. Give both stations `--send` and `--recv` to see two files cross. A message of up to 364 bytes travels in a quarter-length packet, so short exchanges take about 2.3 s each on a good channel.

Setting up and closing cost about 3 s each. Without call signs the modem behaves as before, which is what `run_link.sh` and every figure in this repository use. Section 14 of the protocol specification has the details.

## Run by a host program

A program such as a Winlink client does not want to start a modem per transfer. With `--host-port` the modem waits for a host program to connect and tell it what to do, over one connection of Protocol Buffers messages. [../docs/host-interface.md](../docs/host-interface.md) is the specification.

```
pip install grpcio-tools
./run_host.sh ../README.md ../LICENSE --verbose
```

That starts the simulated ionosphere in real time, two modems, and two copies of the example host in [`host-example/ratchet_host.py`](host-example/ratchet_host.py). W6AAA calls K7BBB, each sends the other a file, and W6AAA closes. It takes a minute or two, since host programs live in real time and the radio has to as well.

```
host W6AAA: connected to K7BBB (we called)
host W6AAA: link 9.6 dB, level 2, sending 92 and receiving 10 bytes/s
...
host W6AAA: K7BBB: CLOSED_BY_HOST, delivered 4053, lost 0, received 1622
both files arrived identical to the originals
```

`python3 host-example/host_test.py` checks the interface's promises from outside, in about three minutes, or in seconds with `--fast`.

## What it shows

Thirty simulated minutes per figure, over two realisations of the channel, two paths 1 ms apart, margins tuned for each mode:

| Mean SNR, Doppler spread | Discard | Chase | Incremental redundancy |
|---|---|---|---|
| 0 dB, 0.2 Hz | 204 bit/s | 318 bit/s (+56%) | 322 bit/s (+58%) |
| 6 dB, 0.2 Hz | 559 bit/s | 731 bit/s (+31%) | 778 bit/s (+39%) |
| 12 dB, 0.2 Hz | 1247 bit/s | 1400 bit/s (+12%) | 1560 bit/s (+25%) |

Every transfer in every test delivered a byte-identical file. The combining modes also tolerate a badly chosen margin far better than the baseline does. `cargo run --release --example margins -- 900 2 fixed` repeats the measurement in about ten minutes, and [`results`](results) holds the output.

### Margins in a room

The default margins are chosen for fading channels. In a first test through a MacBook's speaker and microphone, with a television playing, discard mode with its +2 dB margin carried 2207 bit/s, and incremental redundancy and Chase with their negative margins carried 1090 and 794 bit/s. Two of Chase's packets failed six times each and were abandoned. With the television off, the same room gave a steady 21 dB and every frame decoded first time at the top level: 2307 bit/s for incremental redundancy and 2321 for discard, the same within one run's noise. A log of a later run with the television on showed the main cause. Stations that share a loudspeaker and microphone hear their own replies a little late, and the end of one particular "not accepted" reply passed for a frame preamble. The receiver spent 1.24 s on a header that was not there and missed the real repeat that followed, six times in eight. The receiver now resumes its search at once after such a false start. This cannot happen between two radios.

With `--learn-margin` the receiver adjusts its margin from results: up 1 dB after a failed first transmission, down a little after each success, so that a set share of first transmissions fail (15% for discard and Chase, 35% for incremental redundancy; for Chase a failed repeat adds 1 dB as well). `run_acoustic.sh` turns it on.

| Simulated channel | Mode | Default margin | Learned margin |
|---|---|---|---|
| Room, both stations sharing it | Discard | 2223 bit/s | 2468 bit/s |
| | Chase | 2368 bit/s | 2358 bit/s |
| | Incremental redundancy | 2699 bit/s | 2679 bit/s |
| Fading, 6 dB, 0.2 Hz | Discard | 519 bit/s | 515 bit/s |
| | Chase | 671 bit/s | 611 bit/s |
| | Incremental redundancy | 745 bit/s | 692 bit/s |

With the receiver as it now stands, learning adds little in the simulated room and costs something on fading channels, so it is off by default. In the quiet room nothing failed, so the learned margin had nothing to do; it has not yet been tested against real interference.

## Limits

- Nothing has been tried with a radio. Keying and device selection exist but have only met stand-ins.
- Two radios tuned apart are allowed for in sessions, up to about 100 Hz, in simulation only. The two sound devices' sample rates are assumed to agree.
- The code is a convolutional code. A turbo or LDPC code would shift every threshold down.
