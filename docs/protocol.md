# Ratchet test modem: protocol specification

Version 1, experimental. This document describes what the Ratchet test modem puts on the air, in enough detail to build a second implementation that talks to it. The code in `modem/core` is the reference; where the two disagree, that is a bug in one of them.

The protocol is our own design. It is not compatible with any other modem. Nothing in it is encrypted or scrambled for secrecy; the whitening in section 11 uses a published sequence.

The project was called Braza until December 2026. The rename changed nothing on the air: the seed constants below still begin `0x0B7A`, and a station built to the earlier text interoperates.

This version is for simulation and bench testing. It is not ready for use on the air: it has no station identification, no connection setup, and no tolerance for tuning error. Section 13 lists what is missing.

## 1. Conventions

- Audio is real-valued samples at 8000 per second. Full scale is ±1.0.
- Every transmitted waveform has a root-mean-square level of 0.1.
- Bits are written most significant first. Multi-byte numbers are big-endian.
- "SNR" means signal power over noise power in a 3 kHz bandwidth.
- Frequencies are multiples of 31.25 Hz (8000 / 256). "Bin b" means b × 31.25 Hz.

## 2. Overview

The link is half duplex and stop-and-wait. One station sends data; the other answers.

1. The sender transmits a data transmission: an upward chirp, then OFDM symbols.
2. The receiver decodes it and, 0.2 s after it ends, transmits an acknowledgement: a downward chirp, then eight tones.
3. The sender, 0.2 s after the acknowledgement ends, transmits again: a new packet if the last was accepted, otherwise more of the same packet.

Stations with call signs first open a session, and close it at the end, with control frames that carry both call signs (section 14). Inside a session data flows both ways, one direction at a time (section 14.5).

A packet is a block of user bytes protected by one codeword. A packet may take several transmissions. What a repeat contains depends on the mode (section 9).

## 3. Pseudo-random generator

Pilot values, cell positions, the interleaver, whitening and the acknowledgement sequences all come from one generator, so they need no tables. It is xoshiro256** seeded through SplitMix64. All arithmetic is on unsigned 64-bit integers and wraps.

Seeding from a 64-bit `seed`:

```
z = seed + 0x9E3779B97F4A7C15
for i in 0..3:
    z = z + 0x9E3779B97F4A7C15
    x = z
    x = (x ^ (x >> 30)) * 0xBF58476D1CE4E5B9
    x = (x ^ (x >> 27)) * 0x94D049BB133111EB
    s[i] = x ^ (x >> 31)
```

Each output:

```
r = rotl(s[1] * 5, 7) * 9
t = s[1] << 17
s[2] ^= s[0];  s[3] ^= s[1];  s[1] ^= s[2];  s[0] ^= s[3]
s[2] ^= t
s[3] = rotl(s[3], 45)
return r
```

Derived operations:

- `uniform()` is `(next() >> 11) / 2^53`.
- `below(n)` is `floor(uniform() * n)`, limited to `n - 1`.
- `shuffle(v)`: for `i` from `len - 1` down to 1, swap `v[i]` with `v[below(i + 1)]`.

Check: with seed 1 the first four outputs are `f9d20113ec80c6d5`, `d16e236e5cdc6563`, `68a40f278366062a`, `8fee6a914b3be91c`.

## 4. Chirps

Every transmission starts with a 160 ms (1280-sample) linear sweep:

```
x(t) = 0.1 × √2 × cos(2π (f0 t + (f1 − f0) t² / (2 T))),   T = 0.16 s
```

A data transmission sweeps up, from f0 = 600 Hz to f1 = 2400 Hz. An acknowledgement sweeps down, from 2400 Hz to 600 Hz. The first sample after the chirp is the first sample of the first symbol or tone.

## 5. OFDM symbols

| Parameter | Value |
|---|---|
| Carriers | 61, at bins 18 to 78 (562.5 to 2437.5 Hz) |
| Carrier spacing | 31.25 Hz |
| Symbol body | 256 samples (32 ms) |
| Cyclic prefix | 64 samples (8 ms), a copy of the body's last 64 samples, sent first |
| Symbol | 320 samples (40 ms) |

Carriers are numbered c = 0 to 60 from the lowest. The body of a symbol with carrier values X_c is

```
x[n] = A × Re( Σ_c X_c × exp(2πi (18 + c) n / 256) ),   n = 0..255,   A = 0.1 × √(2 / 61)
```

Carriers with c divisible by 4 are pilots (16 of them). The other 45 are data carriers.

Pilot values. Seed the generator with `0x0B7A2A01`. For symbol s = 0, 1, … and, within it, pilot p = 0 to 15 (carrier 4p), take one output v. The pilot is ((bit 0 of v is 0 ? +1 : −1) + i (bit 1 of v is 0 ? +1 : −1)) / √2. Symbol numbering restarts at 0 in every transmission.

## 6. Cells

A data carrier in one symbol is a cell. In a transmission, cell number = symbol × 45 + j, where j counts the data carriers of that symbol from the lowest.

A transmission has 125, 62 or 31 symbols (section 9).

Header cells. Seed the generator with `0x0B7A2A02`, shuffle the list 0, 1, …, 1394 (the cells of the first 31 symbols), take the first 270 entries and sort them ascending. These 270 cells carry the header in every transmission, whatever its length.

Payload cells are all the other cells, in ascending order. A transmission of S symbols at b bits per cell therefore carries (45 S − 270) × b payload bits: 10710 for a full QPSK frame.

## 7. Modulation

QPSK, 2 bits (b0, b1) per cell: ((b0 = 0 ? +1 : −1) + i (b1 = 0 ? +1 : −1)) / √2.

16-QAM, 4 bits (b0, b1, b2, b3) per cell: (L(b0, b1) + i L(b2, b3)) / √10, where L maps 00 → −3, 01 → −1, 11 → +1, 10 → +3.

Header cells always use QPSK. Payload cells use the level's modulation.

Payload interleaving. For a transmission of S symbols at b bits per cell, with N payload bits: seed the generator with `0x0B7A2B00 + 8 S + b + 0x10000 a` and shuffle the list 0 … N − 1 to get `perm`. The arrangement a is 0, except in Chase mode, where it is the transmission number modulo 4: a Chase repeat carries the same bits as the transmission before it, and this puts them on other cells, so that bits which sat under a narrow interfering signal once do not sit under it every time. Payload bit i goes to interleaved position `perm[i]`. Payload cell m (in ascending cell order) takes interleaved bits m b to m b + b − 1.

## 8. Coding

Mother code. Rate 1/3 convolutional, constraint length 7, generators 133, 171 and 165 (octal). With input bit u and the previous six inputs held in a register, newest in bit 5:

```
reg = (u << 6) | state
output j = parity(reg & generator[j]),   j = 0, 1, 2
state = reg >> 1
```

The encoder starts in state 0. Six zero bits follow the information bits, so it ends in state 0. An information block of k bits gives n = k + 6 steps and 3n coded bits; coded bit 3t + j is output j of step t.

Send order. Coded bits are sent in a fixed order that spreads any leading stretch evenly over the block. Let `step = round(0.6180339887 × n)`, increased by 1 until it shares no factor with n. Then

```
order[j × n + i] = 3 × ((i × step) mod n) + j,   j = 0..2,  i = 0..n−1
```

A transmission that starts at position `start` and carries N payload bits sends coded bits `order[(start + i) mod 3n]` for i = 0 … N − 1. When N exceeds what is left, the order wraps and bits repeat.

Check: for n = 100 the order begins 0, 189, 78, 267, 156, 45, 234, 123.

## 9. Speed levels and repeats

A level fixes the modulation and the code rate of a packet. Its k information bits are `floor(N × num / den) − 6`, where N is the payload bits of a full 125-symbol frame.

| Level | Modulation | Code rate | Information bits | User bytes | Threshold (dB) |
|---|---|---|---|---|---|
| 0 | QPSK | 1/12 | 886 | 100 | −6.0 |
| 1 | QPSK | 1/6 | 1779 | 212 | −3.5 |
| 2 | QPSK | 1/3 | 3564 | 435 | 0.0 |
| 3 | QPSK | 1/2 | 5349 | 658 | 2.0 |
| 4 | QPSK | 2/3 | 7134 | 881 | 4.0 |
| 5 | QPSK | 3/4 | 8026 | 993 | 5.0 |
| 6 | QPSK | 5/6 | 8919 | 1104 | 6.0 |
| 7 | 16-QAM | 1/2 | 10704 | 1328 | 7.5 |
| 8 | 16-QAM | 2/3 | 14274 | 1774 | 10.5 |
| 9 | 16-QAM | 3/4 | 16059 | 1997 | 11.5 |
| 10 | 16-QAM | 5/6 | 17844 | 2220 | 12.5 |

The threshold is the SNR at which the reference implementation loses 10% of frames on a steady channel. It guides level selection and is not part of the signal.

At levels 0 and 1 the 3n coded bits fill less than one frame, so the send order wraps and every bit is sent several times.

Four short levels carry messages of a few bytes. A packet at one of them is sized for 31 symbols, a quarter of a frame: k is `floor(N × num / den) − 6` with N the payload bits of a 31-symbol transmission. Each has the modulation and code rate of an ordinary level, and decodes at that level's threshold.

| Level | Modulation | Code rate | Information bits | User bytes | As robust as level |
|---|---|---|---|---|---|
| 11 | QPSK | 1/6 | 369 | 36 | 1 |
| 12 | QPSK | 1/3 | 744 | 83 | 2 |
| 13 | QPSK | 2/3 | 1494 | 176 | 4 |
| 14 | 16-QAM | 2/3 | 2994 | 364 | 8 |

A receiver never asks for a short level; its acknowledgements name ordinary levels only. In a session, a sender whose whole queue fits one short packet uses the most robust short level that holds it, among those no less robust than the level it was last asked to use. Otherwise, and always outside a session, it uses the ordinary level.

Transmissions of a packet are numbered from 0. The mode decides their length and starting position:

| Mode | Number | Transmission 0 | Transmission 1 | Transmission 2 | Transmissions 3 to 5 |
|---|---|---|---|---|---|
| Discard | 0 | 125 symbols from position 0 | the same | the same | the same |
| Chase | 1 | 125 symbols from position 0 | the same | the same | the same |
| Incremental redundancy | 2 | 125 symbols from position 0 | 31 symbols | 62 symbols | 125 symbols each |

Every transmission of a packet at a short level is 31 symbols. In Discard and Chase each starts at position 0; in incremental redundancy each continues where the previous one ended.

In incremental redundancy each transmission starts where the previous one ended in the send order.

A packet gets at most 6 transmissions. After that the sender abandons the packet number, returns its bytes to the queue, and builds a new packet at a lower level.

What the receiver does with repeats:

- Discard: decode each transmission alone.
- Chase and incremental redundancy: keep one soft value per coded bit of the packet, add every transmission's soft values at the positions it carried, and decode the sum.

## 10. Header

Every transmission carries a 24-bit header:

| Bits | Field |
|---|---|
| 4 | Level: 0 to 10, or 11 to 14 for the short levels (section 9); 15 marks a control frame (section 14) |
| 6 | Packet number, 0 to 63, increasing by 1 (mod 64) for each new packet |
| 3 | Transmission number, 0 to 5 |
| 1 | Last: set on the packet that ends the transfer; in a session, "over" (section 14.5) |
| 2 | Mode: 0 discard, 1 Chase, 2 incremental redundancy, 3 a sounding (section 14.7) |
| 8 | CRC-8 of the 16 bits above |

The CRC-8 has polynomial x⁸ + x² + x + 1 (0x07), starts at 0, takes bits most significant first, and has no final inversion.

The 24 bits are encoded with the mother code (30 steps, 90 coded bits, coded bit 3t + j in natural order, not the send order). Header cell i, in ascending cell order, carries coded bits (2i mod 90) and (2i + 1) mod 90. Each coded bit is therefore sent six times.

A receiver that cannot verify the header's CRC must ignore the transmission and send no acknowledgement.

## 11. Packet

The k information bits of a packet hold floor(k / 8) bytes, followed by zero bits.

| Bytes | Field |
|---|---|
| 2 | Length L of the user data |
| 4 | Offset of the first data byte in the transfer's byte stream, starting at 0 |
| L | User data |
| … | Zero fill |
| 4 | CRC-32 of all preceding bytes |

The CRC-32 is the IEEE 802.3 one (reflected polynomial 0xEDB88320, initial value and final inversion 0xFFFFFFFF). Check: the CRC-32 of the ASCII string `123456789` is `CBF43926`.

Whitening. After the CRC is in place, seed the generator with `0x5C2A0000 + packet number` and XOR each byte, in order, with the low 8 bits of one output.

Delivery. The receiver keeps a count of bytes delivered. It delivers from a decoded packet only the bytes at or beyond that count, and nothing if the packet's offset is beyond it. A packet repeated under a new number therefore never duplicates data.

## 12. Acknowledgement

An acknowledgement is a downward chirp followed by eight tones of 320 samples (40 ms) each. Tone number m, 0 to 15, is at bin 18 + 4m (562.5 + 125 m Hz):

```
x[n] = 0.1 × √2 × cos(2π (18 + 4m) n / 256),   n = 0..319
```

The phase restarts at each tone.

There are 32 messages. Message number = 16 × accepted + level, where `accepted` is 1 if the packet decoded and `level` is the level the receiver asks for next.

Each message has its own sequence of eight tones:

```
 0: 12  0  4 14  5  0 12  3      16:  7  3  6 12 12  6  9  0
 1: 14 13 11 11  9  1  9  4      17: 10  8  7 12  5  6  3 11
 2:  0  5  2  5 11  0  9 12      18: 10  9 10  4 15  3  1 15
 3: 15  5 14  9  3  0  5  7      19: 13  1 15  0 15  7  3 12
 4: 12  5  9  2  8 12 11  2      20:  4  4  6  9  8  2  3  3
 5:  9 13  4  4  5  3 10  5      21: 15  9  7  5  7  4  1  6
 6: 15  6  4 12  0 12  1  3      22: 14  7 11 13 14  5  5  0
 7: 15  2  6  4  5  5  1  2      23:  8  7 11  2  6  6  9  9
 8:  2  7  0  3 14  7  7  2      24:  1  2 12  2  8 13  8 12
 9: 14  7  6  6  6  0  7  3      25:  1  7  1 15  4 15  9  5
10:  9  8  0 15 11  5  9  1      26: 14  5 15  5  4  5  4 11
11: 14  8  4 15  3  2 11  4      27:  4 15  6 11  9  0 13 13
12:  9 15 12 10  9 14  3  4      28:  5  5  2  7  5 10  3  2
13: 11  0  4  3  3 15  4 13      29: 15 11  1  3  3  8  7 11
14:  1  6  6  0  9 11  4  5      30:  8  5  7 13 12 13 10  9
15:  3 14 15 12  9  4  1  2      31: 12 15  1 12 13 14  2 14
```

Any two sequences differ in at least six of the eight places. The table is generated as follows: for seed 0x0ACC0000, 0x0ACC0001, … fill 32 sequences in order with `below(16)`, and keep the first seed whose table has that property. `cargo run --release --example tables` prints it.

## 13. Timing and rules

| Interval | Value |
|---|---|
| End of a data transmission to start of its acknowledgement | 0.2 s (1600 samples) |
| End of an acknowledgement to start of the next data transmission | 0.2 s |
| How long the sender waits for an acknowledgement's chirp to start | 1.5 s after its own transmission ends |

Sender:

- The first packet uses a configured level (2 by default).
- On "accepted": the packet is done. The next packet uses the level in the acknowledgement.
- On "not accepted", an unreadable acknowledgement, or none: send the packet's next transmission. After the sixth, abandon the packet (section 9) and continue at one level lower, or at the level asked for if that is lower still.
- In discard mode, where the receiver keeps nothing from a failed transmission, a reply that asks for a different level ends the packet at once: its bytes are sent again as a new packet at the level asked for.
- The transfer ends when the packet marked "last" is accepted.

Receiver:

- Answer every transmission whose header verifies.
- If the packet number is the one just delivered, answer "accepted" without decoding again. This covers a lost acknowledgement.
- Start afresh, forgetting stored soft values, whenever the packet number or level changes.
- Ask for the highest level whose threshold plus a margin is at or below the SNR measured on the transmission just received. The margin is the receiver's choice. The reference starts from +2 dB for discard, −2 dB for Chase and −3 dB for incremental redundancy. By default it adds to that only when a packet keeps failing: each transmission that fails as the third or later adds 1 dB, up to 10 dB, and each packet accepted within two transmissions takes 0.25 dB back off. As an option it steers the margin instead, between −8 and +12 dB, so that a set share of first transmissions fail: a failed first transmission adds 1 dB and a successful one removes p/(1−p) dB, with p = 0.15 for discard and Chase and 0.35 for incremental redundancy. For Chase, each failed repeat adds 1 dB as well. Results at the lowest level that fail, and at the highest that succeed, are not counted. As a further option it keeps a margin for each level as well: 1 dB is added to a level when a transmission at it fails although the SNR measured on that transmission, plus what earlier transmissions of the packet contribute, is 1.5 dB or more above the level's threshold; 0.2 dB is taken back when one succeeds; and every level's margin fades by 0.02 dB per transmission received, so that a level is tried again. A level may then be passed over for a faster one. This is for interference in part of the band, which the lightly coded levels cannot stand and the heavily coded ones can.

## 14. Sessions and identification

Stations that have call signs open and close a session with control frames. A station without one, as on the bench, skips this section: the sender starts with data and the receiver answers whatever it hears.

A call sign is 3 to 10 characters from A to Z, 0 to 9, `/` and `-`.

### 14.1 Control frames

A control frame is an upward chirp followed by exactly 31 symbols. Its header (section 10) has level 15, the kind in the packet-number field, and zero in the transmission, last and mode fields.

| Kind | Name | `to` | Answered with |
|---|---|---|---|
| 1 | Connect | the station called | Accept |
| 2 | Accept | the caller | nothing |
| 3 | Disconnect | the other station | Disconnect |
| 4 | Id | empty | Id |

The 1125 cells of those symbols that do not carry the header carry 28 bytes: `to` (10 bytes) and `from` (10 bytes), each in upper-case ASCII padded on the right with spaces; `received` (4 bytes, most significant first), the number of bytes the transmitting station has received in this session, in order and without gaps; then the CRC-32 of those 24 bytes, most significant byte first. The 28 bytes are whitened as a packet is (section 11), with the generator seeded `0x5C2A0000 + 128 + kind`. `from` is always the transmitting station.

The 224 bits are encoded with the mother code (230 steps, 690 coded bits). The transmission is QPSK and carries 2250 coded bits: bit i is coded bit `order[i mod 690]`, with `order` the send order of section 8 for 690 bits, so each coded bit goes out three or four times. Interleaving and cell mapping are those of any 31-symbol QPSK transmission (sections 6 and 7).

A control frame is as robust as the slowest data level, and every station can read it without knowing anything about the session. That is deliberate: these frames are how a station identifies itself.

### 14.2 Opening a session

- The caller sends Connect and listens for an answer whose chirp starts within 1.5 s of the end of its own frame. Hearing none, it calls again 0.2 s later. After 10 unanswered calls it stops.
- A listening station answers a Connect whose `to` is its own call sign with Accept, 0.2 s after the frame ends, and is then in a session with the caller. It starts the byte stream at offset 0 and forgets any packet it was holding.
- A station already in a session answers a Connect from the same station with Accept again, since its first answer was lost, and changes nothing else. It stays silent to a Connect from anyone else.
- The caller, on an Accept addressed to it from the station it called, is in the session and has the first turn. It may transmit 0.2 s after the Accept ends.
- A station that has a call sign and is not in a session sends no acknowledgement to data transmissions.

### 14.3 Closing a session

- A station closes the session when its host has no more to send and everything is delivered. It needs the turn to do so (section 14.5). It transmits Disconnect; the other answers with Disconnect and leaves the session, and answers a repeat too, in case its answer was lost. Anything the other station still had to send is dropped.
- A station that hears no answer repeats its Disconnect, three times in all, and then treats the session as closed.
- A station in a session that hears nothing valid from the other for 120 s sends Disconnect once, expects no answer, and leaves.
- A station whose host tells it to leave at once sends Disconnect once, without waiting for the turn, and leaves when it hears the answer or 1.5 s after its frame ends. If it was waiting for an acknowledgement it first lets 1.5 s pass, so as not to transmit over it.
- A station that is not in a session and hears Id from the station it was last in a session with answers with Disconnect. That station missed the goodbye, and is told again so that it need not wait out its 120 s.

### 14.4 Identification and idle links

- Connect, Accept, Disconnect and Id all carry the transmitting station's call sign in plain ASCII, so both stations identify when a session opens and when it closes.
- The station that is sending transmits Id whenever 9 minutes have passed since its last control frame. The other answers with Id. Both stations therefore identify at least every 10 minutes.
- On an idle link the offers of section 14.5 are Id frames, at most 30 s apart, so both stations keep identifying and each knows the link is alive.

### 14.5 Data in both directions

Inside a session either station may send. One of them at a time has the turn, and only that one starts transmissions; the other answers. The caller has the turn when the session opens.

Each direction is its own byte stream, with its own offsets and packet numbers, both starting at zero.

Passing the turn with data:

- In a session the header's last bit means "over": the sender has nothing more to send for now. It is set on a packet that empties the sender's queue, except on the packet that ends its stream, after which the sender keeps the turn to close the session.
- A station that accepts an "over" packet has the turn as soon as its acknowledgement has gone out, and may transmit 0.2 s later.
- The sender has given up the turn when it hears that acknowledgement, or when, in its place or after it, it receives a packet from the other station whose checksum is good. That packet also tells it that its own packet was accepted. A header alone is not enough: the turn changes hands only on a packet that decodes.

Offering the turn:

- A station with the turn and nothing to send listens. After 1.5 s it sends an Id frame, which is also an offer of the turn. The other station answers with Id if it has nothing to send. If it has, it answers with its first data transmission in the place of the Id, and the turn is its own. If it wants to close, it answers with Disconnect.
- Each offer that is not taken doubles the wait before the next, up to 30 s. Any data in either direction sets it back to 1.5 s. An idle session therefore falls quiet quickly but is never silent for more than 30 s.
- An Id sent for identification during a long transfer is an offer too. The other station may take the turn then, and gives it back by saying "over".

When things go wrong:

- A station waiting for an acknowledgement also watches for the other station's frames. If it hears a repeat of a packet it has already accepted, its own acknowledgement was lost: it acknowledges again and then repeats its own transmission.
- A station whose transmission draws no usable answer listens for a further 0.3 to 2.3 s, chosen at random, before repeating. Without this, two stations that each believe they have the turn repeat in step, each transmitting while the other does, and never hear each other.
- A station that has the turn and hears something that looks like the other's data, but does not decode, waits 1.7 s after answering before it transmits.
- A station without the turn that hears nothing for 40 to 60 s takes it. The station with the turn would have offered it within 30 s, so this much silence means both believe the other has it.
- An acknowledgement is eight tones with no checksum, and once in a long while a station hears "accepted" when none was sent. The `received` count in control frames is under a CRC-32 and is the truth. A station that learns from it that the other has fewer of its bytes than it believed sends the bytes in between again. If the count shows the other station has the packet still being repeated, that packet counts as accepted.
- Before it closes a session, a station that has bytes not yet covered by such a count sends Id and waits for the answer, up to three times.
- A station that decodes a packet whose offset is beyond the bytes it has received answers with Id in place of the acknowledgement. The count in it tells the sender what to send again. The host is never handed a stream with a hole in it.
- In a session a station accepts an acknowledgement only if the eight tones of the decoded message hold at least a third of the energy found at all sixteen tone frequencies. Data transmissions have their pilots on those frequencies and would otherwise now and then pass for one.

Limits of this version:

- A station cannot ask for the turn while the other is sending. It waits for "over" or for an offer.
- A message too long for a short packet takes a full five-second frame, however little it exceeds one.

### 14.6 A note on the rules

Whether identification in this form satisfies the rules is for the operator to establish with their own administration. The format is public and the call signs are in clear text, which is what such rules usually ask.

### 14.7 Sounding

A sounding is a fixed sequence sent one way, with no session and no answer, so that any receiver's recording of it shows what the path did to known packets. It is sent only on an operator's command and once per command.

The sequence is: an Id control frame; four packets; an Id control frame. Transmissions are 0.6 s apart, and each is keyed and unkeyed like any other. The packets are at levels 2, 4, 7 and 9, in that order, numbered 0 to 3. Each carries as many user bytes as its level holds, at stream offset 0: the low byte of successive 64-bit outputs of the generator of section 3 seeded with 0x5EED50D0 plus the level. Each packet is sent as four transmissions:

| Part | Symbols | Coded bits | Arrangement on cells |
|---|---|---|---|
| 0, first | 125 | as transmission 0 of any mode | 0 |
| 1, top-up | 31 | as transmission 1 of incremental redundancy | 0 |
| 2, top-up | 62 | as transmission 2 of incremental redundancy | 0 |
| 3, repeat | 125 | as transmission 1 of Chase | 1 |

The header of each has the packet's level, its number in the packet field, the part in the transmission field, the last-packet bit clear and mode 3. A receiver in or out of a session treats a header with mode 3 as unreadable: it sends nothing and keeps nothing. From start to finish the sequence lasts 70.4 s.

A reader of a recording decodes the first transmission alone (what discarding gets from one try), the repeat alone (its second try), the first and the repeat added (Chase), and the first with one and with both top-ups added (incremental redundancy).

### 14.8 The tone

The tone is a fixed sequence sent one way, like a sounding, on an operator's command and once per command. It exists to be found far below where data can be read.

The sequence is: an Id control frame; the tone; an Id control frame, 0.6 s apart, each keyed and unkeyed like any other transmission. The tone is two notes, a sine wave at 1100 Hz for 5 s and then at 1900 Hz for 5 s, with no break in phase between them. It rises over the first 20 ms and falls over the last 20 ms on a raised-cosine curve. Its peak is 0.32 on the scale where a data transmission's root-mean-square level is 0.1, so its power is 7.1 dB above a data transmission's average, and a transmitter adjusted for data sends it at about the most it can.

Sent together with a sounding, the tone's sequence comes first and the sounding's starts 2 s after it ends.

A receiver in or out of a session makes nothing of the notes: there is no preamble before them. The two Id frames are ordinary ones.

Two notes, where one would carry the same power, because steady carriers are common on the bands and most sit near the middle of the audio. A reader should require both notes at the same shift from where they were sent, each absent while the other lasts and both absent before and after.

## 15. Notes for receivers

These describe the reference receiver. Other designs are free to differ.

- Chirp detection correlates the input with the complex chirp and divides by the input's energy. It declares a chirp above 0.04 and takes the strongest value in the next 6 ms as its start.
- Each symbol's FFT starts 24 samples (3 ms) before the body, inside the cyclic prefix, and the resulting phase slope is removed. This tolerates a late timing estimate and a path that arrives earlier than the one detected.
- The channel is estimated at the pilots, averaged over three symbols, and fitted across frequency. The fit is the linear estimate with the least mean squared error for paths spread evenly over a range of delay, made for four ranges: 0.4, 1.2, 2.5 and 4.5 ms either side of the mean delay, which is removed first as a steady turn of phase from pilot to pilot. For each range every pilot is predicted from the other fifteen, and the range that predicts best over the whole transmission is used. Straight lines between pilots, which this replaced, cost 0.5 to 1 dB on a channel with little delay and failed the fast levels at any SNR once two paths were 2 ms apart.
- Noise is measured two ways and the larger value is used: in bins 96 to 120 (3000 to 3750 Hz), above the signal, and from how far each pilot sits from its three-symbol average. The second sees interference inside the band, such as echoes longer than the cyclic prefix.
- Both noise measurements are also taken for each symbol. A symbol whose own noise is more than 2.5 times the frame's usual value is treated as hit by a burst: its cells are weighed by its own noise, so they count for little in decoding and in what is stored for combining, and it is left out of the reported SNR.
- Noise is also judged for each carrier. A pilot whose average distance from its three-symbol mean is more than twice the median pilot's is taken to sit under an interfering signal: it is left out of the channel estimate, which is interpolated across it. Each data carrier's cells are compared with the nearest constellation point, and a carrier more than twice the median is weighed by its own noise.
- SNR is reported as the SNR that would give the same average capacity over all data cells, each at its own carrier's noise, divided by 1.574 to refer it to 3 kHz.
- Acknowledgement tones are detected by energy alone. The message with the largest total energy over its eight tones wins if it has at least 1.5 times the energy of the runner-up.

- Two radios are never tuned exactly alike, so a transmission arrives some hertz from where it was sent, and one direction is high by what the other is low. In a session the reference receiver measures this on the first 31 symbols of every transmission. Each symbol starts with a copy of its own end: the phase between copy and original, summed over the symbols at several trial timings, gives the offset up to a whole number of carrier spacings. The whole number, from −3 to +3, is the one that puts the pilots where pilots belong, or once a session is open, the one nearest the offset already measured. The preamble sweeps 1800 Hz in 160 ms, so an offset also moves where it is found, by 0.711 samples per hertz, early for a data frame that is high and late for an acknowledgement; the start is corrected by that. What is left of the offset after this, a fraction of a hertz, is measured from the turn of the pilots between one symbol and the next and removed as well. Acknowledgements are read with the offset last measured on the same station.

## 16. Not yet specified

- An address in data transmissions. They carry none, so a station in a session acknowledges data from a third station on the same frequency. It cannot be drawn into a session by one, and the byte offsets keep a stranger's data out of its stream only by chance.
- Refusing a call explicitly. A busy station stays silent.
- Asking for the turn while the other station is sending.
- Sample-rate error between the two sound devices. The reference assumes it is zero. Carrier frequency error is dealt with by the receiver alone (section 15) and needs nothing on the air.
- Frequency error outside a session. A station sending without call signs has only acknowledgements to measure it on, and the reference does not try.
- Transmit and receive filtering for a real radio's passband.
- Bandwidths other than 1.9 kHz.
