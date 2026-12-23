# Testing Ratchet on the air

Ratchet is an experimental HF data modem. Nobody had tried it with a radio when this was written, so your test may be the first, and a test that fails is as useful to us as one that works. What we ask for at the end is a folder the program makes: a log and a recording of what your receiver heard.

You need two stations, each with an SSB transceiver, a computer, and a sound interface between them. Agree a time and a frequency with the other operator first.

## Find a partner

You don't need to know another tester. The [test partners board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners) is where people who want to try Ratchet find each other: post your region, your bands and when you can be on the air, or answer a post from someone within reach, and arrange the contact between yourselves. Nobody runs the board; it works if people use it. Posting needs a free GitHub account.

## Before you transmit

- Stay at the radio. This is attended operation: both operators should be present throughout.
- Pick a frequency where your licence allows data about 2 kHz wide, and keep clear of the segments used by automatic mail stations. Listen first.
- Ratchet identifies both stations in plain text when a session opens and closes, and at least every ten minutes. Nothing it sends is encrypted. What it transmits is specified in [protocol.md](protocol.md).
- Use upper sideband, with the radio's speech processing and any audio equalisation off, and the widest SSB filter you have (2.4 kHz or more).
- Set your radio's own transmit time-out timer if it has one. The modem unkeys by itself and never holds the transmitter for more than 30 seconds, but a second guard costs nothing.

## Get the program

Download the zip for your computer from the [releases page](https://github.com/jliphard/ratchet-hf/releases) and unpack it. It holds `ratchet-modem` and nothing needs installing.

- **macOS** will refuse to run a downloaded program it does not know. In Terminal, in the unpacked folder, run `xattr -d com.apple.quarantine ratchet-modem ratchet-channel` once.
- **Windows** may show a SmartScreen warning: choose "More info", then "Run anyway".
- **Linux** needs ALSA, which every desktop distribution has.

Or build it yourself: install Rust from <https://rustup.rs>, then `cargo build --release -p ratchet-modem --features soundcard` in the `modem` folder.

## Find your sound interface

```
./ratchet-modem --list-audio
```

Note a word from the name of the device that connects to your radio, for example `USB Audio` or `CODEC`. You will give it to `--audio-in` and `--audio-out`.

## Decide how the radio is keyed

| Your set-up | Add to the command |
|---|---|
| The radio keys itself on audio (VOX, or a "data VOX" setting) | `--vox-tone 100` |
| Hamlib's `rigctld` is running for your radio | `--rigctld 127.0.0.1:4532` |
| Something else keys it (a SignaLink's own VOX, for instance) | nothing |

## Set levels

Transmit level matters more than anything else you can adjust. Turn the computer's output down until the radio's ALC meter does not move while the modem transmits, then leave it. Driving the ALC distorts the signal, and the faster speeds will not survive it. Receive level is forgiving: the modem prints its input level every five seconds, and anything between −40 and −10 dB is fine.

## Run the test

In the commands below, K7BBB stands for the listening station's call sign and W6AAA for the calling station's: put your own in their place. On Windows, type `ratchet-modem` without the `./`.

The station that listens starts first, with its own call sign:

```
./ratchet-modem --test --mycall K7BBB --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
```

Then the station that calls, with both call signs:

```
./ratchet-modem --test --mycall W6AAA --call K7BBB --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
```

The caller sends 6000 bytes, the listener sends 2000 back, each checks what it received, and the caller closes the session. On a good path that takes a minute or two; on a poor one, several. Each transmission is a short chirp and up to five seconds of hiss, answered by a chirp and eight brief tones. Press Ctrl-C to stop at any time: the modem unkeys the transmitter before it exits.

The two radios do not have to be tuned exactly alike. The modem measures how far apart they are, up to about 100 Hz either way, and allows for it.

If the first test works, these are the comparisons the project is after. Run each as above, adding the option at both stations:

| Add | What it tests |
|---|---|
| nothing | incremental redundancy, the default |
| `--mode chase` | repeating the whole frame and combining |
| `--mode discard` | the conventional way: a failed frame is thrown away |
| `--learn-levels` | whether learning each speed's reliability helps on a real radio |

## Send us the result

Each run makes a folder named `ratchet-test-`, the date and time, and your call sign. It holds:

- `log.txt`: every frame sent and received, with its speed and signal-to-noise ratio.
- `heard.wav`: what your receiver heard, as the modem got it. With this we can decode your session again with any version of the receiver, which is how faults get found.
- `sent.bin` and `received.bin`: the test data.

Zip the folder and email it to **test.hf.ratchet@proton.me**, or post it under [test results](https://github.com/jliphard/ratchet-hf/discussions/categories/test-results) where other testers can see it, with your radio, your sound interface, the band, and roughly how far apart the stations are. Both stations' folders together are worth much more than one.

The recording is of your receiver's audio, so it holds whatever else was on the frequency. We may publish recordings as test data unless you ask us not to.

## If nothing happens

- **The caller transmits and the listener prints nothing.** Check the listener's input level lines. Near −90 dB means no audio is reaching the program: wrong device, or the interface's level is at zero.
- **The radio does not key.** With VOX, raise the output level or the radio's VOX sensitivity a little, or try `--vox-tone 200`. With rigctld, check that `rigctl -m 2 T 1` keys the radio by itself.
- **"frame detected but header unreadable", again and again.** The signal is arriving but damaged. Lower the transmit level at the other end first.
- **Frames decode, but the reply never arrives.** The radio is probably slow to return to receive. Send us the folders: the recordings will show it.

Ratchet is an independent project. It is not VARA, does not interoperate with VARA, and is not affiliated with or endorsed by VARA's author.
