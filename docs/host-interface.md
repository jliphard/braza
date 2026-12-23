# Ratchet host interface: a draft for comment

**Status: a design, not yet built.** Nothing in this document is implemented. It is published early so that people who write host programs can say what is wrong with it while changing it is still cheap. The schema is [`host.proto`](host.proto). Please open an issue with comments.

A host program is whatever uses the modem: a Winlink client, a chat program, a file transfer tool. This document is about how such a program talks to the modem on the same computer.

## The problem with two sockets

HF modems have long offered hosts two connections: one for commands and status, one for data. Nothing orders what happens on one against what happens on the other, and every host carries workarounds for it.

- A host is told the session has ended on one socket while the last received bytes are still unread on the other.
- A host writes data on one socket and must wait for a buffer count on the other to learn that the modem has it.
- A host that asks to disconnect cannot be sure its queued data will be sent first, so it waits, guesses and falls back on a timeout.
- A status line and the event it describes can arrive in either order.

These are not faults in any one modem. They follow from splitting one conversation across two streams.

## The design

One connection carries one ordered stream of typed messages in each direction. Whatever order the modem sends things in is the order the host reads them in, so a session is always "connected, these bytes, disconnected" and can be nothing else.

The messages are Protocol Buffers, so a host in any language gets a generated client, and fields can be added later without breaking older programs.

- The connection is TCP to 127.0.0.1, port 7300 by default. The modem serves one host at a time and refuses a second.
- The host sends `ToModem` messages. The modem sends `FromModem` messages.
- Each message is preceded by four bytes: `0xD7`, `0x52`, and its length as a 16-bit unsigned integer, most significant byte first. A message is at most 4096 bytes.

A call to K7BBB with id 7 and five tries is 13 bytes of message behind the 4-byte prefix:

```
d7 52 00 0d   08 07 2a 09 0a 05 4b 37 42 42 42 10 05
```

## Rules

These are the promises that make the interface worth having. An implementation that breaks one has a bug.

1. **One answer per request.** Every `ToModem` message carries an id and gets exactly one `Result` with that id. The `Result` is sent before any event the request causes.
2. **A session is bracketed.** `Connected` comes before the first `Data` of a session. `Disconnected` comes after the last. Nothing about a session follows its `Disconnected`.
3. **Disconnect means deliver, then leave.** After `Disconnect` the modem delivers everything it has accepted, then closes the session. The host does not wait or flush first. `Abort` is the other choice: leave now and report what was lost.
4. **The modem says what happened to the bytes.** `Progress` counts the bytes accepted from the host and the bytes the other modem has acknowledged. `Disconnected` repeats the final counts, with the bytes that were lost.
5. **Received bytes are in order, complete and not repeated.** A `Data` message from the modem continues exactly where the previous one ended.
6. **The first message is `Hello`,** answered by `Welcome` with the version both sides will use. A modem that receives anything else first closes the connection.

## Flow control

A single stream has one hazard: if data could pile up in it, an `Abort` sent behind the pile would wait its turn. So data is paced by messages and never by a full socket.

`Welcome` states the modem's queue limit. A `Data` message that would exceed it is refused whole, with `QUEUE_FULL`, and the host offers it again after the next `Progress`. The modem always reads its socket promptly, so a command is never stuck behind data.

A host that wants a progress bar or a "flushed" signal has both in `Progress`: the transfer is complete when `delivered` equals `accepted`.

## A session, message by message

```
host                                 modem
Hello{version 1, "example 1.0"}  ->
                                 <-  Welcome{version 1, "ratchet-modem 0.5", max_payload 2048, queue_limit 16384}
                                 <-  Result{id 1, OK}
                                 <-  Status{IDLE}
Configure{my_call "W6AAA"}       ->
                                 <-  Result{id 2, OK}
Connect{to "K7BBB"}              ->
                                 <-  Result{id 3, OK}
                                 <-  Status{CALLING, peer "K7BBB"}
                                 <-  Transmit{on}  ...  Transmit{off}
                                 <-  Connected{peer "K7BBB"}
                                 <-  Status{CONNECTED, peer "K7BBB"}
Data{1200 bytes}                 ->
                                 <-  Result{id 4, OK}
                                 <-  Progress{accepted 1200, delivered 0}
                                 <-  Progress{accepted 1200, delivered 435}
                                 <-  Link{snr 6.5 dB, level 4, ...}
                                 <-  Data{310 bytes}
                                 <-  Progress{accepted 1200, delivered 1200}
Disconnect{}                     ->
                                 <-  Result{id 5, OK}
                                 <-  Status{CLOSING, peer "K7BBB"}
                                 <-  Disconnected{peer "K7BBB", CLOSED_BY_HOST, delivered 1200, lost 0, received 310}
                                 <-  Status{IDLE}
```

An incoming call looks the same from `Connected` on, with `incoming` set, after the host has sent `Listen{enabled}`.

## What the host does not need to know

- **Whose turn it is.** HF links are half duplex, and older interfaces expose which station is sending. Here the host writes when it has something to say and reads what arrives. The modems arrange the turns.
- **Speed levels, repeats and margins.** They are reported in `Link` for display and can be ignored.
- **Identification.** The modem identifies at the start, at the end and at least every ten minutes without being asked. `Identify` exists for a host that wants one sent now.

## Keying the transmitter

`Transmit{on}` arrives a set time before the first audio, 50 ms unless configured otherwise, and `Transmit{off}` when the last audio has gone to the sound device. A host that controls the radio keys it on these. A later version of the modem may key the radio itself, and will then still send them for display.

## For readers who know ARDOP's interface

| ARDOP host interface | Here |
|---|---|
| `INITIALIZE`, `VERSION` | `Hello`, `Welcome` |
| `MYCALL` | `Configure.my_call` |
| `LISTEN TRUE` | `Listen{enabled}` |
| `ARQCALL call n` | `Connect{to, tries}` |
| `ARQTIMEOUT` | `Configure.link_timeout_s` |
| data socket, host to modem | `Data` |
| `BUFFER n` | `Progress` |
| `DISCONNECT` | `Disconnect` (delivers first) |
| `ABORT` | `Abort` |
| `CONNECTED call bw` | `Connected` |
| `DISCONNECTED` | `Disconnected`, with a reason and counts |
| `NEWSTATE` | `Status` |
| `PTT TRUE`, `PTT FALSE` | `Transmit` |
| `SENDID` | `Identify` |
| `ARQBW`, `FECMODE`, `PROTOCOLMODE` | none: the modem has one bandwidth and no unconnected mode |
| `STATE ISS`, `IRS`, `BREAK` | none: turn-taking is the modem's business |

## Questions we would like answered

1. Is `Progress` enough to replace buffer counts and flush logic in a real host, or is something still missing?
2. Should the host be able to set the radio frequency through the modem, or is that better left entirely to the host?
3. Is a busy-channel indication needed before calling, and in what form?
4. Is TCP on the local machine the right carrier, or would a Unix socket, or the modem's standard input and output, serve hosts better?
5. Should a second, read-only connection be allowed for a monitor or a status display?
6. Is there anything a Winlink session needs that is not here?

## What it depends on

The modems pass the sending role back and forth by themselves (protocol section 14.5), so either host may write at any time. That part exists and is tested. This interface is the next piece of work and will be built on top of it.

A message of up to 364 bytes goes in a quarter-length packet and takes about 2.3 s with its answer on a good channel. Anything longer takes at least one full frame, about 7 s.

Ratchet keeps its rule of no outside dependencies by encoding these few messages by hand. Hosts are expected to use generated code.
