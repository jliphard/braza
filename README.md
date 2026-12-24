# Ratchet

Ratchet is an experimental data modem for HF radio. When a frame fails to decode, it keeps what it heard and asks for a short top-up, where a conventional link throws the frame away and sends it again.

![A conventional link discards a failed frame and sends it again; Ratchet keeps it and adds a short top-up](docs/ratchet.svg)

It works in simulation and through a laptop's loudspeaker and microphone. **It has never been tried with a radio.** That is the next experiment, and it needs people with radios.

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

No friend with a radio? Find one on the [test partners board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners). The program is a download from the [latest release](https://github.com/jliphard/ratchet-hf/releases/latest), and the next section fills in the rest.

## Help test it on the air

If you have an SSB transceiver and a sound interface, you can run the first on-air tests. You need a second station, and you don't need to know one: the [test partners board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners) is where testers find each other. Say where you are and when you can be on the air, or answer someone who has. Nothing needs installing:

1. Download the zip for your computer from the [latest release](https://github.com/jliphard/ratchet-hf/releases/latest): Windows, Linux, or Mac.
2. Agree a time and frequency with the other station, your own or one from the [board](https://github.com/jliphard/ratchet-hf/discussions/categories/test-partners).
3. Run one command each. At the station that listens:

   ```
   ./ratchet-modem --test --mycall THEIRCALL --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
   ```

   and at the station that calls:

   ```
   ./ratchet-modem --test --mycall YOURCALL --call THEIRCALL --audio-in "USB Audio" --audio-out "USB Audio" --vox-tone 100
   ```

On Windows, type `ratchet-modem` without the `./`. A known file goes each way and is checked at both ends, in a minute or two on a good path. The two radios don't need to be tuned exactly alike, and both stations identify in plain text.

Each run leaves a folder with a log of every frame and a recording of what your receiver heard. Zip that folder, email it to **test.hf.ratchet@proton.me**, and you have contributed real data, **whether the test worked or not**. A recording of a failure is the most useful thing we could receive, because we can replay it through the receiver until we understand what went wrong.

[**The tester's guide**](docs/testing-on-air.md) has the details: finding your sound device, keying the radio, setting levels, and what to check if nothing happens. Prefer to report in public? Post under [test results](https://github.com/jliphard/ratchet-hf/discussions/categories/test-results), where others can see what has been tried. Found a fault in the program? [Open an issue](https://github.com/jliphard/ratchet-hf/issues).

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
- [Connecting a program](docs/host-interface.md): one socket, typed messages, for anyone writing a mail client or a chat program on top.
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
