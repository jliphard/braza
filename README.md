# Ratchet

Ratchet is an experimental data modem for HF radio. When a frame fails to decode, it keeps what it heard and asks for a short top-up, where a conventional link throws the frame away and sends it again.

![A conventional link discards a failed frame and sends it again; Ratchet keeps it and adds a short top-up](docs/ratchet.svg)

It works in simulation, through a laptop's loudspeaker and microphone, and, since 25 December 2026, through one real transmitter: a 10 W radio sent a test sequence from its antenna, and a second receiver in the same house decoded all of it. **No two stations have exchanged data on the air yet, and nothing has been decoded after crossing the ionosphere.** Those are the next experiments, and they need people with radios.

## What's new?

Ratchet combines known, tested ideas from radar, PACTOR and modern mobile phone networks. Each has decades of use behind it in its own field. Radar has swept chirps since the 1950s. PACTOR has kept failed frames to combine with their repeats since the early 1990s. Every LTE and 5G handset asks for a short top-up where older links asked for a repeat.

What we haven't seen before is all of them together in an open HF modem that anyone can read, run and measure. That leaves one question open: how much is each idea worth on a real HF path? Anyone with a radio can help find out.

- From radar, the chirp. Every Ratchet transmission opens with a sweep across the whole band, 600 to 2400 Hz in 0.16 s. A fade or an interfering carrier can take out part of a sweep and leave the rest, the receiver learns where the transmission starts to within a millisecond, and a radio tuned 100 Hz off still finds it. Data sweeps upward and acknowledgements sweep downward, so a station knows which it is hearing before it has decoded anything. LoRa, the radio under Meshtastic, builds its whole signal out of chirps. Ratchet uses one to mark the start and then switches to OFDM, because HF has only a few kilohertz to give and spreading would spend them.
- From PACTOR, memory: a frame that fails to decode is kept, and what arrives next is combined with it. Two damaged copies often decode where neither would alone.
- From mobile phone networks, the top-up. The sender doesn't repeat the frame. It sends a short piece of new error-correction information, a quarter or half the length, which is usually all the receiver was missing. Engineers call this hybrid ARQ with incremental redundancy.
- From Meshtastic, a host interface on one connection with typed messages, at the suggestion of the author of the Winlink client Pat. It has a repository of its own, [Tincan](https://github.com/jliphard/tincan), so that other modems can use it.

## How to help

Pick a friend with a radio, and a frequency. Have them run

```
./ratchet-modem --test --mycall THEIRCALL --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
```

while you run

```
./ratchet-modem --test --mycall YOURCALL --call THEIRCALL --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
```

The two commands need adjusting to your radio and sound interface. [Settings for common radios](docs/testing-on-air.md#settings-for-common-radios) has the menu settings and the exact commands for the Icom IC-7300 and IC-705, the Yaesu FT-991A, the Xiegu G90 and the Lab599 TX-500.

Not sure where to meet? These are places US stations can try, all with the radio's dial on upper sideband. The signal sits 0.6 to 2.4 kHz above the dial frequency.

| Band | Dial frequency | Good for |
|---|---|---|
| 80 m | 3.581 MHz | evenings and nights, up to about 500 km |
| 40 m | 7.110 MHz | evenings, about 500 to 2,500 km; daytime, a few hundred km |
| 20 m | 14.113 MHz | daytime, about 800 to 4,000 km; stations closer than that usually can't hear each other |
| 10 m | 28.110 MHz | two stations in the same town, any time |

They are suggestions, not channels. Check that your licence and your country's band plan allow data there, listen before you transmit, and move a few kilohertz if someone is using the spot.

Each of you gets a folder named `ratchet-test-…`. Zip it and email it to **test.hf.ratchet@proton.me**, or post it under [test results](https://github.com/jliphard/ratchet-hf/discussions/categories/test-results). That's the whole job, and it counts whether the test worked or not.

No friend with a radio? Find one on the [test partners board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners). The program is a download from the [latest release](https://github.com/jliphard/ratchet-hf/releases/latest), and [Getting set up](#getting-set-up) walks through the rest.

## Getting set up

This is the longer version of the section above: from nothing to a working station. Allow half an hour the first time.

**1. Download.** On the [latest release](https://github.com/jliphard/ratchet-hf/releases/latest) page, under Assets, take the zip for your computer and unpack it anywhere. Nothing is installed, and deleting the folder removes everything.

| Your computer | Zip with this in its name |
|---|---|
| Windows | `windows` |
| Mac with an Apple chip (2020 or later) | `macos-arm64` |
| Mac with an Intel chip | `macos-x86_64` |
| Linux | `linux-x86_64` |

**2. Let it run.** The programs aren't signed, so your computer will object once. Open a terminal in the unpacked folder (on Windows, type `cmd` in the folder window's address bar).

- On a Mac, run `xattr -d com.apple.quarantine ratchet-modem ratchet-channel`.
- On Windows, if a SmartScreen warning appears when you first run the program, choose "More info", then "Run anyway".
- On Linux there is nothing to do.

**3. Check it starts.** Run `./ratchet-modem --list-audio` (on Windows, `ratchet-modem --list-audio`, without the `./`, here and everywhere else). It lists your sound devices. Find the one that connects to your radio and note a word from its name, such as `CODEC` or `USB PnP`: that word replaces `USB Audio` in the commands.

**4. Set up the radio.** Put it in its data mode on upper sideband with the widest filter, and decide how it will be keyed. [Settings for common radios](docs/testing-on-air.md#settings-for-common-radios) gives the menu items and the exact commands for five radios; for any other, the [tester's guide](docs/testing-on-air.md) explains what to look for.

**5. Set the transmit level.** Turn the computer's output down until the radio's ALC meter doesn't move while the modem transmits. This matters more than anything else you can adjust.

**6. Rehearse, if you like.** You can check your whole transmit side alone, into a dummy load, before anyone is waiting for you: see [Rehearse alone](docs/testing-on-air.md#rehearse-alone-into-a-dummy-load).

**7. Run the test** with your partner, using the two commands in "How to help", and send in the folder it makes.

A known file goes each way and is checked at both ends, in a minute or two on a good path. The two radios don't need to be tuned exactly alike, both stations identify in plain text, and Ctrl-C stops the modem and unkeys the transmitter at any time. A recording of a failure is the most useful thing we could receive, because we can replay it through the receiver until we understand what went wrong.

Found a fault in the program itself? [Open an issue](https://github.com/jliphard/ratchet-hf/issues). Prefer to build from source? Install Rust from <https://rustup.rs> and run `cargo build --release -p ratchet-modem --features soundcard` in the `modem` folder.

## Try it without a radio

Two minutes, no radio and no licence needed. Unpack the download, turn your speakers to a moderate volume, and open two terminal windows in that folder. In the first:

```
./ratchet-modem --test --mycall TEST1 --audio
```

and in the second:

```
./ratchet-modem --test --mycall TEST2 --call TEST1 --audio
```

You'll hear one modem call the other across the room: a chirp, bursts of hiss, short answering tones. About a minute later both report that every byte arrived. On a Mac, run `xattr -d com.apple.quarantine ratchet-modem ratchet-channel` once first, since the programs aren't signed.

## What we have found so far

Ratchet began with one question: how much faster does an adaptive HF link get if it stops discarding failed frames? In our simulated ionosphere, with every scheme tuned to its best:

| Average signal-to-noise ratio | Discard and resend | Keep and repeat (Chase) | Keep and top up (incremental redundancy) |
|---|---|---|---|
| 0 dB | 204 bit/s | 318 bit/s (+56%) | 322 bit/s (+58%) |
| 6 dB | 559 bit/s | 731 bit/s (+31%) | 778 bit/s (+39%) |
| 12 dB | 1247 bit/s | 1400 bit/s (+12%) | 1560 bit/s (+25%) |

The gain is largest where HF is hardest: weak signals, and fading that changes about as fast as the link can measure it. With bursts of interference it is 27 to 32%. At the top speed, on a channel that never fails a frame, it is nothing.

Some of what we learned on the way surprised us:

- Our first figures were larger. Each time we made the receiver or the baseline better, the baseline gained more than Ratchet's scheme did. An early 67% became 39%, and a 146% on one difficult channel became 48% once the receiver could follow that channel. The numbers above are what survived.
- Repeating the same bits on the same carriers wastes the repeat when a narrow signal is interfering. Moving them on each repeat raised throughput there by up to 85%.
- When part of the band is jammed, the fast lightly protected speeds fail where a slower heavily protected one gets through, and a link that picks its speed from one signal-to-noise figure can't know that.

None of this has met the real ionosphere yet. That's why the tests above matter.

## Going deeper

- [The technical report](docs/report.md): why HF is a hard channel, the timing argument behind the gain, and every table.
- [The protocol](docs/protocol.md): exactly what Ratchet transmits, so that anyone can build a compatible modem or check ours.
- [Running the modem](modem/README.md): simulations, the room test, every option. Every figure here can be reproduced on a laptop with the commands there, and the outputs are in [`modem/results`](modem/results).
- [Connecting a program](docs/host-interface.md): one socket, typed messages, for anyone writing a mail client or a chat program on top. The protocol and a Go client are in [Tincan](https://github.com/jliphard/tincan).
- [Open questions](ROADMAP.md): what we'd like to find out next, and where help is welcome.
- [The changelog](CHANGELOG.md): what changed and what we got wrong, in order.

The modem is about 8,000 lines of Rust, tests included, and depends on nothing but a sound-card library. To build it: install Rust from <https://rustup.rs>, then `cargo build --release -p ratchet-modem --features soundcard` in the `modem` folder.

## What Ratchet is not

- It isn't finished or supported. It's a research project: measurements, and the code that reproduces them. Versions may not talk to each other.
- It isn't VARA and can't talk to VARA. It began as a study of what hybrid ARQ would add to a link like VARA, the widely used modem by Jose Alberto Nieto Ros (EA5HVK), and became a modem of its own design. It contains no VARA code or data, and isn't affiliated with or endorsed by its author.
- It isn't encrypted. "Ratchet" also names a family of encryption schemes; this is not one. Everything it sends is in the clear, as amateur radio requires.

The name: a ratchet turns one way only. Every transmission moves a packet forward, and nothing slips back. The project was called Braza until December 2026.

## Licence

MIT. See [LICENSE](LICENSE).
