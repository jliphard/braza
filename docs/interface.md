# Ratchet test modem: interface specification

Version 1, experimental. This document describes how other programs connect to the Ratchet test modem. What the modem puts on the air is in [protocol.md](protocol.md).

The modem has three interfaces:

1. An audio stream, which carries the signal to and from a radio. There are two implementations: a network stream to the channel simulator, and the computer's sound devices.
2. A data port, which carries user bytes to and from a client program.
3. A command line.

All network interfaces listen on or connect to the loopback address 127.0.0.1 only. None has authentication or encryption. Do not expose them beyond the local machine.

## 1. Programs

| Program | Role |
|---|---|
| `ratchet-modem` | One station. Run two of them, one with `--role send` and one with `--role recv`. |
| `ratchet-channel` | The simulated ionosphere between two modems. Also the clock that paces them. |

## 2. Audio stream

The audio stream connects a modem to `ratchet-channel` over TCP. The channel listens (port 7355 by default); each modem connects.

### 2.1 Format

Audio is real samples at 8000 per second, as 32-bit IEEE 754 floating point, little-endian. Full scale is ±1.0. The modem transmits at a root-mean-square level of 0.1, and the channel's noise level assumes that.

Samples travel in blocks of 160 (20 ms, 640 bytes).

### 2.2 Opening

On connecting, a modem sends 8 bytes:

| Bytes | Value |
|---|---|
| 5 | ASCII `RATCH` |
| 1 | Interface version: 2 |
| 1 | Station number: 0 or 1 |
| 1 | Block size in samples: 160 |

Version 1 of this opening began with ASCII `BRAZA`, the project's earlier name. Nothing else differs, and the two versions do not mix: use programs from the same release.

The channel sends nothing in reply. It drops a connection whose opening is malformed, whose block size is not 160, or whose station number is already taken, and keeps waiting. It starts when it has one modem at each station number.

By default the sending modem is station 0 and the receiving modem is station 1. The numbers only decide which noise sequence each station hears, so that a run is repeatable whichever modem connects first.

### 2.3 Exchange

After the opening, the stream is a strict alternation driven by the channel:

1. The channel sends each modem one block: what that station hears now.
2. Each modem replies with one block: what that station transmits next. A modem that has nothing to transmit sends zeros.
3. The channel reads both replies, then goes back to step 1.

A modem must send exactly one block for each block it receives, and must not send before receiving. What a modem sends in reply to block n is heard by the other station from block n + 1, plus the channel's own delay of 63 samples and its path delay.

Either side ends the session by closing the connection. The channel stops when either modem disconnects, which closes the other modem's stream.

### 2.4 Pacing

The channel is the clock. By default it runs as fast as the modems can keep up, so several minutes of radio time pass in a second. With `--realtime` it sends one block every 20 ms.

Because both modems count time in samples received, results are identical at any speed.

### 2.5 Channel model

What station A transmits reaches station B as the sum of two paths, the second delayed by `--delay-ms`. Each path is multiplied by its own complex gain that varies with a Gaussian Doppler spectrum of two-sigma width `--doppler`, with mean power one half. White Gaussian noise is then added at the level set by `--snr`. Both directions fade identically and have independent noise. `--doppler 0` gives a single steady path.

## 3. Sound card

With `--audio` a modem uses the computer's default input and output devices in place of the channel simulator. `--audio-in NAME` and `--audio-out NAME` choose others: the device whose name contains NAME, ignoring case. `--list-audio` prints the names. This needs a build with sound-card support:

```
cargo build --release -p ratchet-modem --features soundcard
```

The feature adds one outside library, cpal. The default build has none.

- The modem opens each device at the device's own default rate and format, and converts to and from 8000 samples per second itself. The two devices may run at different rates.
- It takes the first channel of the input and plays the same signal on every channel of the output.
- Output level is the modem's usual 0.1 root-mean-square of full scale; set the loudness with the system volume.
- About 150 ms of audio is kept queued for output so that a late block leaves no gap inside a frame.
- Time is paced by the input device. When the output queue grows past 400 ms, silent blocks are dropped; this absorbs a difference between the two devices' clocks.

Two modems on one computer may share the same speaker and microphone. Each hears everything, including itself. That is safe because the sender reacts only to downward chirps and the receiver only to upward ones.

A receiving modem cannot tell when the other station has gone, so with `--audio` it exits `--linger` seconds after the final packet arrives (8 by default), answering any repeat of it in the meantime.

Unless `--quiet` is given, a modem using `--audio` prints its input level every 5 seconds, in dB relative to full scale.

### 3.1 Keying a transmitter

Neither method below has been tried with a real radio. Both are tested against stand-ins: `python3 modem/ptt_test.py`.

- `--rigctld HOST:PORT` keys through Hamlib's `rigctld`, which knows most radios. The modem sends `T 1` a set time before the first sample of each transmission (`--ptt-lead-ms`, 100 by default) and `T 0` a set time after the last sample has been handed to the sound device (`--ptt-tail-ms`, 100 by default). It unkeys when it starts and when it stops, whether it finishes, fails or is interrupted with Ctrl-C, and it refuses to start if `rigctld` cannot be reached. A transmitter keyed for 30 s without a break is unkeyed whatever the modem wants. A modem that is killed outright cannot unkey: use the radio's own time-out timer as well.
- `--vox-tone MS` is for a radio keyed by its voice-operated switch. The modem plays a 1500 Hz tone for MS milliseconds before each transmission, at the level of the signal, so that the radio is transmitting by the time the preamble starts. Try 100.
- Stations answer each other 200 ms after a transmission ends. Keep the lead and the tail together at or under 200 ms, or one station will still be keyed when the other's answer begins. A lead over 200 ms also delays every answer by the difference.
- With `--host-port`, the lead a host asks for is raised to the one the modem needs for its own keying, and `Transmit` messages are sent as before.

## 4. Data port

The data port is the older and simpler of two ways for a program to exchange bytes with the modem. The host port of section 5 does everything it does and more, and will replace it.

With `--data-port PORT` a modem listens on 127.0.0.1:PORT for client connections. The port carries raw user bytes with no framing, in one direction only.

Sending modem:

- Bytes a client writes are queued for delivery to the other station, in the order written.
- When a client closes its connection, the modem treats the input as complete. It delivers what is queued, marks the final packet "last", and exits when that packet is acknowledged.
- The modem writes nothing to the client.

Receiving modem:

- Delivered bytes are written to every connected client, in order, with no gaps and no repeats.
- Bytes that arrive while no client is connected are held and written to the first client that connects.
- Anything a client writes is ignored.

Without `--data-port`, a sending modem takes its data from `--send FILE` or `--text STRING` and a receiving modem writes to `--recv FILE` or to standard output.

## 5. Host port

With `--host-port PORT` the modem does nothing until a host program connects to 127.0.0.1:PORT and tells it what to do: set the call sign, listen, call a station, send bytes, close. Everything travels on that one connection as Protocol Buffers messages, in an order the host can rely on. [host-interface.md](host-interface.md) is the specification and [host.proto](host.proto) the schema.

- The modem serves one host at a time, and any number one after another.
- The station always works in sessions (protocol section 14). It has no call sign until the host sets one, unless `--mycall` gave it one, and answers no calls until the host says to listen.
- `--role`, `--call`, `--send`, `--text`, `--recv` and `--data-port` do not apply and are refused. `--mode`, `--margin`, `--learn-margin`, `--start-level`, `--audio`, `--channel` and `--station` work as usual; `--station` defaults to 0.
- The modem runs until its audio stream closes or `--max-seconds` is reached.
- With the channel simulator, start `ratchet-channel` with `--realtime`. Otherwise simulated time runs far ahead of the host program: sessions still work, but seconds mean nothing.

`modem/host-example/ratchet_host.py` is an example host, and `modem/run_host.sh` runs two of them against two modems.

## 6. Command line

### 6.1 ratchet-modem

```
ratchet-modem --role send|recv [options]
ratchet-modem --host-port PORT [options]
```

Call signs must already be in the form `frame::normalize_call` returns when given to the library; the command line does that for you.

| Option | Applies to | Meaning | Default |
|---|---|---|---|
| `--role send\|recv` | both | Which end of the link this station is. Required unless `--host-port` is given. | |
| `--host-port PORT` | | Be run by a host program (section 5). | off |
| `--channel HOST:PORT` | both | Channel simulator to connect to. | 127.0.0.1:7355 |
| `--station N` | both | Station number for the audio stream, 0 or 1. | 0 for send or a host port, 1 for recv |
| `--mode discard\|chase\|ir` | both | Sender: how repeats are sent. Receiver: only selects the default margin; it follows the mode in each frame header. | ir |
| `--margin DB` | recv | Safety margin when choosing the next speed level. | +2, −2 or −3 by mode |
| `--learn-margin` | recv | Start at the margin and adjust it from results (protocol section 13). Meant for channels where measured SNR misleads, such as a room. | off |
| `--mycall CALL` | both | This station's call sign. Turns on sessions (protocol section 14): the sender calls, the receiver answers only calls to this call sign, and both identify. | none |
| `--call CALL` | send | With `--mycall`: the station to call. Required for a sender that has a call sign. | |
| `--start-level N` | send | Level of the first packet, 0 to 10. | 2 |
| `--send FILE` | send; either in a session | File to send. | |
| `--text STRING` | send; either in a session | Text to send. | |
| `--recv FILE` | recv; either in a session | Where to write received bytes. | standard output |
| `--audio` | both | Use the default sound devices instead of the channel simulator (section 3). | off |
| `--linger S` | both | Receiver with `--audio`: seconds to keep answering after the final packet. Caller in a session: close once its own data is delivered and nothing has arrived for this long. | 8 |
| `--data-port PORT` | both | Use the data port of section 4. | off |
| `--learn-levels` | recv | Also learn a margin for each speed level from its own failures. Helps when part of the band is jammed. | off |
| `--audio-in NAME`, `--audio-out NAME` | both | Sound devices by name (section 3). Either implies `--audio`. | the defaults |
| `--list-audio` | | Print the sound devices and exit. | |
| `--test` | both | An on-air test: with `--mycall`, and `--call` at the station that calls, and no `--role`. Sends a known file each way (6000 bytes from the caller, 2000 back), checks what arrives, and keeps `log.txt`, `heard.wav`, `sent.bin` and `received.bin` in a new folder named for the time and the call sign. See [testing-on-air.md](testing-on-air.md). | off |
| `--record FILE` | both | Write the audio this station hears to FILE: a WAV file, one channel of 32-bit floats at 8 kHz. A recording made through a microphone holds whatever else was audible. | off |
| `--replay FILE` | both | Hear a WAV file in place of a channel or a sound card: a recording made with `--record`, or one from any receiver or program. It may hold 8, 16, 24 or 32-bit whole numbers or 32-bit floating point, in one channel or several (the first is used), at 8 kHz or any higher rate. What the station transmits goes nowhere, so this suits a receiver: it decodes the recorded session again, with whatever receiver the program now has. A recording made up to about 390 Hz off frequency is moved to where it can be read, if a call, an answer or an identification in it reads whole once moved, and the modem says so. | off |
| `--sound` | neither | Send a sounding (protocol, section 14.7) and stop: an identification, four known packets at four levels with the top-ups and the repeat each way of repeating would send, and an identification again. One way, 70 seconds; nothing answers. Needs `--mycall`, takes the audio and keying options, and nothing else. | off |
| `--sound-read FILE` | neither | Read a recording of a sounding, a WAV file as `--replay` accepts, and print what was heard of each transmission, which packets decoded from which combinations, and what each way of repeating would have delivered. A recording up to about 390 Hz off frequency is read as `--replay` reads one, and the report says how far off it was. Takes no other option. | off |
| `--tone` | neither | Send the tone: an identification, a steady tone for ten seconds (five at 1100 Hz, five at 1900 Hz), an identification. With `--mycall` and the audio and keying options, like `--sound`. A distant receiver can find it some 30 dB below where data can be read. With `--sound` as well, the tone goes first and the sounding follows: 86 seconds. | off |
| `--tone-read FILE` | neither | Read a recording of the tone, a WAV file as `--replay` accepts: whether it was heard, its strength against the noise, how far off frequency it sat, how much the path spread it, and which of a sounding's packets could be read at that strength. With `--sound-read` as well, both are read from the one recording. | off |
| `--rigctld HOST:PORT` | both | Key the transmitter through rigctld (section 3.1). | off |
| `--ptt-lead-ms MS`, `--ptt-tail-ms MS` | both | Keying ahead of the audio and holding after it, up to 1000 each. | 100, 100 |
| `--vox-tone MS` | both | Tone before each transmission for a VOX-keyed radio, up to 500. | off |
| `--max-seconds S` | both | Stop after this much audio. | no limit |
| `--quiet` | both | Print only the summary. | off |

The sending modem exits when the transfer is complete. The receiving modem exits when its audio stream closes or, with `--audio`, after the linger time.

### 6.2 ratchet-channel

```
ratchet-channel [options]
```

| Option | Meaning | Default |
|---|---|---|
| `--port N` | TCP port to listen on. | 7355 |
| `--snr DB` | Signal-to-noise ratio in 3 kHz. | 10 |
| `--doppler HZ` | Doppler spread; 0 for a steady single path. | 0.5 |
| `--delay-ms MS` | Delay of the second path. | 1 |
| `--offset HZ` | How far apart the two radios are tuned. One station hears the other this much too high, the other hears it this much too low. | 0 |
| `--seed N` | Selects the fading and noise sequences. | 1 |
| `--realtime` | Run at the speed of real audio. | off |
| `--quiet` | Print nothing. | off |

### 6.3 Output

Both programs write messages to standard error. Standard output carries only received data.

Progress lines start with the station's role and the time in seconds of audio:

```
send:     6.08s  send  packet  1 level  5 transmission 0 (125 symbols, 993 bytes)
recv:    11.26s  recv  packet  1 level  5 transmission 0  SNR   1.8 dB  failed  ask level 4
```

Each modem ends with one summary line:

```
send: 40000 bytes in 450.7 s = 710 bit/s; 36 packets (30 needed a repeat), 103 transmissions, 0 missed
```

"Missed" counts acknowledgements the sender did not hear, or frames whose header the receiver could not read.

Exit status is 0 on normal exit, 2 for a bad command line, and non-zero if a file or connection could not be opened.

## 7. Library

`ratchet-core` exposes the station as a library for programs that supply their own audio, such as a sound-card front end.

```rust
use ratchet_core::link::{Calls, Config, Policy, Role, Station};
use ratchet_core::frame::Mode;

let mut station = Station::new(Config {
    role: Role::Send, mode: Mode::Ir, margin_db: -3.0, start_level: 2, policy: Policy::Fixed,
    // None for no session; a receiver leaves `to` empty.
    calls: Some(Calls { my: "W6AAA".into(), to: "K7BBB".into() }),
});
station.push_data(b"hello");
station.close_input();

// For every block of audio heard, get the block to transmit:
station.process(&heard, &mut to_transmit);
```

| Call | Meaning |
|---|---|
| `process(rx, tx)` | Feed received samples; fills `tx`, of the same length, with samples to transmit. Any block length works. |
| `push_data(bytes)` | Queue bytes for the other station. Without call signs, the sender only; in a session, either station at any time. |
| `close_input()` | No more bytes will come. In a session the station then closes the session once everything is delivered. |
| `take_data()` | Bytes received since the last call, in order. |
| `finished()` | Sender: all bytes acknowledged and, with call signs, the session closed or the call failed. Receiver: the final packet has arrived or, with call signs, the session is closed. |
| `take_events()` | Session events since the last call: `Connected(call)`, `Disconnected(call, reason)`, `CallFailed(call)`. |
| `connected()` | Whether a session is open. |
| `call(to, tries)`, `abort()`, `identify()` | Call a station, leave at once, identify now. Each returns false if the station's state does not allow it. |
| `set_my_call(call)`, `set_listening(on)`, `set_link_timeout(s)`, `set_key_lead(samples)` | Settings a host may change while the station runs. |
| `state()`, `peer()`, `incoming()` | Idle, calling, connected or closing; the other station; whether it called. |
| `queued()`, `progress()` | Bytes waiting or in flight; bytes taken and bytes acknowledged in this session. |
| `take_summary()` | Once after a session: bytes confirmed delivered, lost, and received. |
| `take_heard()`, `take_link()` | Control frames decoded, and the SNR and level of the last data transmission. |
| `transmission()` | The first and one-past-last sample of the transmission scheduled or under way, for keying a transmitter. |
| `take_log()` | Progress lines since the last call. |
| `stats` | Counters: transmissions, packets, repeats, missed, bytes, and bytes `sent` and `received` separately. |

The station keeps all its timing in samples processed. The caller only has to keep the two audio directions in step: `tx` from one call is transmitted while the `rx` for the next call is being heard.

## 8. Examples

A session between two stations with call signs:

```
cargo run --release -p ratchet-channel -- --snr 6 --doppler 0.5
cargo run --release -p ratchet-modem   -- --role recv --mycall K7BBB --recv out.txt
cargo run --release -p ratchet-modem   -- --role send --mycall W6AAA --call K7BBB --send myfile.txt
```

Both stations may send in a session. Here each sends a file to the other, and the caller closes when its own has arrived and nothing more has come for a few seconds:

```
cargo run --release -p ratchet-modem -- --role recv --mycall K7BBB --send theirs.txt --recv got-from-w6.txt
cargo run --release -p ratchet-modem -- --role send --mycall W6AAA --call K7BBB --send mine.txt --recv got-from-k7.txt
```

With `--data-port`, bytes written to the port are sent and bytes received are read from it, on either station.

Without call signs, as in the examples below, the sender simply starts and data flows one way.

Send a file through a fading channel and check it arrived:

```
cd modem
./run_link.sh myfile.txt --snr 6 --doppler 0.2 --mode ir --verbose
```

The same by hand, in three terminals:

```
cargo run --release -p ratchet-channel -- --snr 6 --doppler 0.2
cargo run --release -p ratchet-modem   -- --role recv --recv out.txt
cargo run --release -p ratchet-modem   -- --role send --send myfile.txt
```

Through the speaker and microphone of one computer:

```
./run_acoustic.sh ../LICENSE
```

Through the data ports, with `nc` as the client:

```
cargo run --release -p ratchet-channel -- --realtime
cargo run --release -p ratchet-modem   -- --role recv --data-port 7401
cargo run --release -p ratchet-modem   -- --role send --data-port 7400
nc 127.0.0.1 7401                      # prints what arrives
echo "hello over HF" | nc 127.0.0.1 7400
```

Two stations run by host programs:

```
cargo run --release -p ratchet-channel -- --snr 10 --doppler 0.5 --realtime
cargo run --release -p ratchet-modem   -- --host-port 7300 --station 0
cargo run --release -p ratchet-modem   -- --host-port 7301 --station 1
python3 host-example/ratchet_host.py --port 7301 --mycall K7BBB --recv got.txt
python3 host-example/ratchet_host.py --port 7300 --mycall W6AAA --call K7BBB --send myfile.txt
```

## 9. Planned

- Removing the data port of section 4, once the host port has been used by a real host program.
- Keying by a serial port's RTS or DTR line, which many simple interfaces use. Today that needs rigctld in between.
- Frequency offset between two radios is allowed for in sessions only. Without call signs the sender has nothing to measure it on.
- A control port for status and settings while running.
