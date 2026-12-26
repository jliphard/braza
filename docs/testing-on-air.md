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

If you have not set your radio up for a data mode before, [settings for common radios](#settings-for-common-radios) at the end of this guide covers the Icom IC-7300 and IC-705, the Yaesu FT-991A, the Xiegu G90 and the Lab599 TX-500.

## Set levels

Transmit level matters more than anything else you can adjust. On most radios, turn the computer's output down until the ALC meter does not move while the modem transmits, then leave it. On some, the Lab599 TX-500 among them, the ALC meter shows something else: see your radio's entry at the end of this guide. Driving the ALC distorts the signal, and the faster speeds will not survive it. Receive level is forgiving: the modem prints its input level every five seconds, and anything between −40 and −10 dB is fine.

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

## Rehearse alone, into a dummy load

Before you have a partner you can check your whole transmit side: keying, levels and timing. Put a dummy load on the radio, start `rigctld` if you use it, and call a station that does not exist:

```
./ratchet-modem --test --mycall W6AAA --call TEST9 --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
```

The modem calls ten times, about three seconds apart, and gives up. Watch the radio: it should go to transmit for each call and come straight back, and the ALC meter should stay still.

If you have a second receiver of any kind, you can also decode what you sent. A software-defined receiver works well, because it shows the signal too. Never connect it to the transmitter by cable: what leaks from the dummy load and the coax is plenty at a metre or two, with a few centimetres of wire for an antenna and the receiver's gain low.

1. Tune the receiver to the same frequency, upper sideband, with a filter 3 kHz wide. The transmission should fill 0.6 to 2.4 kHz above the dial frequency as a flat block with clean edges. Shoulders spreading beyond it mean the transmit level is too high: turn it down until they go.
2. Send the receiver's audio to a second copy of the modem. On one computer that takes a virtual audio device: BlackHole on macOS, VB-Cable on Windows, a PulseAudio or PipeWire loopback on Linux. Choose it as the receiver program's audio output.
3. In another window, start that second copy as a listener with a call sign that is neither yours nor the one being called, then run the calling command above again:

```
./ratchet-modem --test --mycall TEST2 --audio-in "BlackHole" --audio-out "Speakers"
```

For every call that arrives intact the listener prints a line such as `heard Connect from W6AAA to TEST9`. It never answers, because the call is not for it, so nothing is transmitted back. Its output device is therefore never used, but the modem has to be given one: name the computer's own speakers, not the interface to your radio and not the virtual device, so that if it ever did send something you would hear it and nothing else would happen. Ten lines from ten calls means your signal leaves the antenna socket in a state a Ratchet receiver can read. Its input level lines should sit between −40 and −10 dB, as for any receiver.

An inexpensive software-defined receiver can be tuned wrong by more than the 94 Hz a live modem follows, and the error grows with frequency: one that is 20 parts in a million out is 70 Hz off at 3.5 MHz, 140 Hz at 7 MHz and 560 Hz at 28 MHz. Ours was 145 Hz out at 7.110 MHz. For the live check in step 2, rehearse on a low band, or move the receiver's tuning until the block sits where step 1 says. A recording is more forgiving: `--replay` and `--sound-read` read one that is up to about 390 Hz off, and `--sound-read` tells you how far off it was, which is the correction your receiver needs.

### Listening from far away

The same check works with a receiver hundreds of kilometres off, which tells you whether your signal gets anywhere. Many amateurs run KiwiSDR receivers that anyone can tune from a web browser. Pick one in the region you hope to reach, tune it to your frequency on upper sideband, and send its audio to the listening modem through the virtual audio device, exactly as in step 2. Then call a station that does not exist, on the air this time, on a clear frequency and with your own call sign as always. Each `heard Connect` line is a call that crossed that path.

You can also record the receiver's audio as a WAV file and decode it afterwards:

```
./ratchet-modem --role recv --mycall TEST2 --replay recording.wav
```

Turn off any audio compression the receiver offers, and widen its filter to pass 500 to 2,500 Hz at least. This tests calls only, which are short and sent at the slowest speed. It does not test data, which needs a second station answering. Nobody has decoded a call from a real remote receiver yet; in simulation of what such a receiver does to the audio, every call came through.

## Sound the path alone

A sounding is a test of a path that needs no second station. Your station sends a fixed sequence of known packets, one way, and any receiver that can record it tells you how they fared: your own second receiver on the bench, or one of the public KiwiSDR receivers hundreds of kilometres away.

```
./ratchet-modem --sound --mycall W6AAA --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
```

It identifies, sends four packets at four speeds, and identifies again. Each packet goes out as a session would send it, followed by the extra code bits and the repeat a session would send if it failed. The whole thing takes 70 seconds in eighteen short transmissions, and nothing answers. Start the receiver recording first, stop it afterwards, and read the file:

```
./ratchet-modem --sound-read recording.wav
```

The answer is a table: how strong each transmission arrived, which packets decoded at once, which needed the extra bits or the repeat, and what discarding, Chase combining and incremental redundancy would each have delivered over that path in those 70 seconds. One recording of a fading path is one sample, so run it several times, and at different hours.

On the bench, into a dummy load or with a second receiver near your antenna, the signal is strong and all four packets should decode from their first transmission. Ours did, at about 30 dB, recorded by a HackRF running SDR++ in upper sideband with its filter widened to 3 kHz. If the faster ones do not, the transmit level is too high or something in the chain is distorting: this is a stricter check than counting calls, because the fastest packet uses the modulation least tolerant of distortion.

### Send a tone first

A sounding is 70 seconds, and a low-power station's is heard by few receivers. Fifteen seconds tell you beforehand which, if any:

```
./ratchet-modem --tone --mycall W6AAA --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
./ratchet-modem --tone-read recording.wav
```

The tone is two notes, five seconds low and five high, between two identifications. All of the transmitter's power is in one frequency at a time, where a data transmission spreads a fifth of it over 1.9 kHz, so a receiver finds the tone some 30 dB below where it could read data. `--tone-read` says whether it was heard, how strong, how far off frequency your transmitter and that receiver are from each other, how fast the path was fading, and which of a sounding's four packets could be read at that strength. If no receiver hears the tone, a sounding will not get through either: change band, or wait an hour.

`--tone --sound` sends both, tone first, in 86 seconds, and one recording can be given to `--tone-read` and `--sound-read` together.

Watch the radio's power meter during the tone. A tone has no peaks to leave room for, so it should drive the radio to nearly its full power. If it reads a third of that, your drive is low and everything else you send is weaker than it need be. That is how we found ours 5 dB low.

Our own 10 W station's tone, at midday on 40 m, was heard by two of eight receivers every time, at 430 and 1,220 km, at -4 and -12 dB in 3 kHz once the drive was right. Data would have arrived 7 dB below that: short of the slowest mode by about 5 dB on the better path. In nineteen real recordings that held no tone, the reader claimed none.

### Recording on several receivers at once

`tools/sound-listen` does the recording for you, on several receivers at once. It needs Python and the KiwiSDR project's recording program (`git clone https://github.com/jks-prv/kiwiclient` next to this repository) and numpy. The easy way is [uv](https://docs.astral.sh/uv/), which fetches numpy by itself. Give the script your dial frequency in kHz:

```
uv run --script tools/sound-listen 7110
```

Without uv, install numpy into your Python and run `tools/sound-listen 7110`. Add `--tone` to record and read the tone in place of a sounding, or `--both` for the two together.

It connects to the receivers listed in [receivers.md](receivers.md), says which are recording, tells you when to transmit, and afterwards prints for each one whether your sounding was heard and what each way of repeating would have delivered. One transmission then gives you several paths. Adding `--survey`, with 4999 or 9999 as the frequency, records WWV instead and reports each receiver's tuning error and filter, which is how to check a new receiver before relying on it.

Many public receivers do not answer or are full. [Receivers that have worked](receivers.md) lists ones we have recorded from, with what each recording showed.

Expect a low-power station to be heard by few of them, or none. A 10 W radio sends this signal at about 2 W on average, spread over 1.9 kHz, and the slowest packet in a sounding needs the signal about as strong as the noise. Our own first three soundings, at 10 W on 40 m in the early evening, were heard by none of seven receivers from 220 to 4,160 km away. "No sounding heard" from every receiver is a measurement of the path, and worth sending in with the time and band.

For a recording that reads well:

- Upper sideband, within about 390 Hz of your frequency, with the filter passing 500 to 2,500 Hz at least. Closer is better: a receiver far off frequency also cuts into the signal with the edge of its filter.
- No audio compression, and a fixed gain in place of automatic gain control if the receiver offers it. In simulation, automatic gain control cost one or two packets in fifty.
- A WAV file at 8 kHz or any faster rate.

This is a one-way transmission. Stay at the radio, choose a clear frequency, listen first, and run it once at a time. Whether your licence allows a brief one-way transmission for an experiment of this kind is for you to judge; in the United States, read §97.111(b) on one-way transmissions and the definition of a beacon in §97.3 for yourself.

We would like these recordings: email the WAV file to **test.hf.ratchet@proton.me** with the frequency, the time, and where the receiver was.

## Settings for common radios

Nobody on the project has run Ratchet through any of these radios yet. The settings below come from the makers' manuals and from Hamlib's list of radios, so treat them as a starting point, and tell us what you had to change: a correction to this section is a useful test result.

Every radio needs the same four things. It must be in its data mode on upper sideband, take its transmit audio from the computer and not the microphone, pass 560 to 2,440 Hz in both directions, and key when the modem asks. In the commands, `PORT` is the radio's or interface's serial port: something like `/dev/cu.usbserial-1420` on macOS, `/dev/ttyUSB0` on Linux, `COM5` on Windows. Start `rigctld` in a window of its own, leave it running, and check it before you start the modem: `rigctl -m 2 T 1` should put the radio into transmit and `rigctl -m 2 T 0` should bring it back. Do that into a dummy load.

### Icom IC-7300 and IC-705

One USB cable carries audio and control. Under MENU, SET, Connectors:

| Setting | Value |
|---|---|
| DATA MOD | USB (the IC-7300 ships set to ACC) |
| USB MOD Level | start at 50% |
| USB SEND | OFF |
| CI-V USB Port | Unlink from [REMOTE] |
| CI-V USB Baud Rate | 19200 |

Select USB, then DATA, so the display reads USB-D. In that mode the receive filters are narrow as shipped: hold FILTER and widen FIL1 to 3.0 kHz, or the modem will hear only the middle of the signal.

```
rigctld -m 3073 -r PORT -s 19200
./ratchet-modem --test --mycall W6AAA --call K7BBB --audio-in "CODEC" --audio-out "CODEC" --rigctld 127.0.0.1:4532
```

For the IC-705 use `-m 3085`. It shows the computer two serial ports; the first is the one that takes commands.

Keyed this way in plain USB, without DATA, the radio transmits its microphone and none of the modem's audio. If the far station hears nothing although your radio shows transmit, look at the mode first. Set the level with USB MOD Level and the computer's output together until the ALC meter stays still.

### Yaesu FT-991A

One USB cable here too. Press MODE and choose DATA-USB, so the display shows D-U, and set WIDTH to 3000. In the menu:

| Menu | Value |
|---|---|
| 031 CAT RATE | 38400 |
| 062 DATA MODE | OTHERS (ships as PSK) |
| 066 DATA LCUT FREQ | OFF |
| 068 DATA HCUT FREQ | OFF |
| 070 DATA IN SELECT | REAR |
| 071 DATA PTT SELECT | DAKY, as shipped |
| 072 DATA PORT SELECT | USB (ships as DATA, the round socket) |

```
rigctld -m 1035 -r PORT -s 38400
./ratchet-modem --test --mycall W6AAA --call K7BBB --audio-in "CODEC" --audio-out "CODEC" --rigctld 127.0.0.1:4532
```

The radio shows the computer two serial ports. If `rigctl -m 2 T 1` gets no answer, stop `rigctld` and start it on the other one. Set the transmit level with DT GAIN and the computer's output until the ALC meter stays still.

The FT-710 and FTDX10 keep the same choices under RADIO SETTING, MODE PSK/DATA, with different names; their Hamlib numbers are 1049 and 1042. We have not checked their menus item by item.

### Xiegu G90 with a Digirig

The Digirig's audio cable goes to the ACC socket on the back of the radio. Press MODE until the display shows U-D, which also switches the transmit audio to the ACC socket; firmware too old to offer U-D needs updating. In the system menu (hold FUNC), set AUX IN VOLUME and AUX OUT VOLUME near the middle to begin with.

The Digirig keys the radio with a control line of its serial port, so no radio model is needed:

```
rigctld -m 1 -p PORT -P RTS
./ratchet-modem --test --mycall W6AAA --call K7BBB --audio-in "USB PnP" --audio-out "USB PnP" --rigctld 127.0.0.1:4532
```

If the radio goes to transmit the moment some program opens the serial port and stays there, that program has raised the same control line. Close it; only `rigctld` should hold the port.

The G90 levels audio from the ACC socket by itself, so its ALC meter will not tell you when you are overdriving it. Keep the computer's output and AUX IN VOLUME moderate, and if the other station reports "frame detected but header unreadable", turn both down before anything else.

### Lab599 TX-500 and TX-500MP with a Digirig

This is the project's own station, a TX-500MP, and the only entry here that comes from use: on 25 December 2026 it sent soundings on 7.110 MHz that a second receiver in the same house decoded in full. The Digirig must be the one configured for the TX-500. Select DIG mode, which is upper sideband with the speech processing bypassed. Key it through the Digirig's control line, exactly as for the G90:

```
rigctld -m 1 -p PORT -P RTS -T 127.0.0.1
./ratchet-modem --test --mycall W6AAA --call K7BBB --audio-in "USB Audio" --audio-out "USB Audio" --rigctld 127.0.0.1:4532
```

PORT is the Digirig's serial port, which `ls /dev/cu.usbserial*` shows on a Mac. `-T 127.0.0.1` makes `rigctld` listen where the modem looks for it; without it, on a Mac, the modem may report that it cannot reach `rigctld`. The radio's relay clicks once as `rigctld` opens the port, and the display stays on RX: that is normal. Nothing else may hold the serial port while `rigctld` has it, Lab599's own utility included.

Three things decide whether any power comes out:

- **The radio's DIG gain.** At 20 of 100, which is the maker's suggested starting point, with the computer at half volume, the radio keyed, showed an SWR of 1.0 and put out nothing measurable. At 50 it was right. It is menu item 03, GAIN, DIG, and the `MA` command over the serial port. Gain here and volume at the computer do the same job, so more of one needs less of the other.
- **The computer's volume for the Digirig, not for its speakers.** On a Mac the volume keys and the Sound settings act on whichever output is selected, which is usually the speakers, and show no numbers. `swift tools/mac-audio.swift "USB Audio"` shows the Digirig's own levels in decibels, and `--out -5` sets its output. Ours is right at -5 dB, with the input at +8 dB.
- **The power setting**, which the radio takes from the computer as well as from its menu: `PC010;` is 1 W and `PC100;` is 10 W, on the TX-500MP as on the TX-500.

With those, the tone (see "Send a tone first") reads about 7 W on its first note and 3 W on its second, and data reads a watt or two, flickering higher. That is right for a 10 W radio: a data transmission's peaks are more than ten times its average, so the average has to sit well below the radio's rating. Set the drive by the tone, not by trying to see a bigger number on data.

`tools/preflight` does all of this in one command, and starts `rigctld` as well: `uv run --script tools/preflight 7113` checks the sound card, sets the computer's levels, asks the radio how it is set, puts right its mode, frequency, power and DIG gain, and transmits nothing.

Do not go by the ALC indication on this radio. It is protection against a bad antenna match, cutting power when the SWR reaches 3, and says nothing about how hard the audio is driving the transmitter. The radio's DIG level meter shows the drive. The proof that the drive is clean is a decode: our second receiver read the fastest packet of a sounding at about 30 dB with the settings above.

The radio's settings can be read and set from a terminal with Hamlib, while `rigctld` is stopped:

```
rigctl -m 2050 -r PORT -s 9600 w "MA;"
rigctl -m 2050 -r PORT -s 9600 w "MA050;"
rigctl -m 2050 -r PORT -s 9600 w "PC100;"
```

Keying by command also works in principle, with `rigctld -m 2050 -r PORT -s 9600`, but we have not used it, and if the radio then sticks in transmit, the control line is the cause: go back to the first form.

On macOS 27 the Digirig's sound card sometimes fails to appear when it is plugged in, though its serial port does. `ratchet-modem --list-audio` shows whether it is there. Unplugging and plugging in again usually brings it back.

### Any other radio

If your radio is not here, the tables above still say what to look for: a data mode, the source of transmit audio, the filter width, and the keying method. `rigctl -l` lists the radios Hamlib knows, with their numbers. When you have it working, send the settings with your test result and we will add them.

Ratchet is an independent project. It is not VARA, does not interoperate with VARA, and is not affiliated with or endorsed by VARA's author.
