# Ratchet host interface

**Status: version 1, built and tested against a simulated radio; still open to change.** The modem serves this interface with `--host-port`. It has been run by host programs through the simulated ionosphere only, never through a sound card. One of those host programs is the Winlink client [Pat](https://github.com/la5nta/pat), on a working branch that uses the Go client in [`host-go`](../host-go), delivering a message between two stations. It is published so that people who write host programs can say what is wrong with it while changing it is still cheap. The schema is [`host.proto`](host.proto). Please open an issue with comments.

To try it, see [Running it](#running-it) below.

The idea is not ours. Martin Hebnes Pedersen (LA5NTA), who wrote Pat, [asked](https://github.com/la5nta/pat/pull/589) for a host interface that carries protobuf messages over a single connection, with Meshtastic's as the example, so that the races between a command socket and a data socket go away. This document is an attempt at what he described.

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

1. **One answer per request.** Every `ToModem` message carries an id and gets exactly one `Result` with that id, in the order the requests were sent. The `Result` is sent before any event the request causes.
2. **A session is bracketed.** `Connected` comes before the first `Data` of a session. `Disconnected` comes after the last. Nothing about a session follows its `Disconnected`.
3. **Disconnect means deliver, then leave.** After `Disconnect` the modem delivers everything it has accepted, then closes the session. The host does not wait or flush first. `Abort` is the other choice: leave now and report what was lost.
4. **The modem says what happened to the bytes.** `Progress` counts the bytes accepted from the host and the bytes the other modem has acknowledged. `Disconnected` gives the final counts, with the bytes that were lost, and its counts are the ones to keep: they rest on a checksum, where an acknowledgement is eight tones that can now and then be misheard. When the modems find that an acknowledgement was false they send the bytes again, and `Progress.delivered` steps back until they are through.
5. **Received bytes are in order, complete and not repeated.** A `Data` message from the modem continues exactly where the previous one ended.
6. **The first message is `Hello`,** answered by `Welcome` with the version both sides will use. A modem that receives anything else first closes the connection. It also closes the connection on bytes that are not a message, or a message longer than 4096 bytes.

## Flow control

A single stream has one hazard: if data could pile up in it, an `Abort` sent behind the pile would wait its turn. So data is paced by messages and never by a full socket.

`Welcome` states the modem's queue limit, 16384 bytes not yet acknowledged, and the largest payload, 2048 bytes. A `Data` message that would exceed the limit is refused whole, with `QUEUE_FULL`, and the host offers it again after the next `Progress`. The modem always reads its socket promptly, so a command is never stuck behind data.

A host that wants a progress bar or a "flushed" signal has both in `Progress`: the transfer is complete when `delivered` equals `accepted`.

Writing the example host showed how this is to program against. The sending loop is ten lines: offer a piece, and on `QUEUE_FULL` read events until a `Progress` arrives, then offer it again. One thing is easy to get wrong. The `Result` for a `Data` message comes before the `Progress` that counts it, as rule 1 requires, so at the moment a host reads a `Result` the last `Progress` it holds can be one message behind. A host that needs to know how much the modem has accepted should add up its own `OK` results and not read it from `Progress`. Our own test made this mistake first.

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
                                 <-  Transmit{on}
                                 <-  Status{CALLING, peer "K7BBB"}
                                 <-  Transmit{off}
                                 <-  Heard{from "K7BBB", to "W6AAA", 6.5 dB}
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

An incoming call looks the same from `Connected` on, with `incoming` set, after the host has sent `Listen{enabled}`. `Transmit` messages come with every transmission and are left out above after the first pair.

## What else the modem does

- A request that cannot be done is answered with an error and changes nothing. `WRONG_STATE` covers `Data` with no session or after `Disconnect`, `Connect` during a session or a call, `Configure` outside the idle state, and `Listen` or `Connect` before a call sign is set. `BAD_ARGUMENT` covers a malformed call sign, a payload over the limit, and settings out of range. A request this version does not know gets `UNSUPPORTED`.
- `Disconnect` during a call is refused: there is no session yet. `Abort` cancels the call, and the host is told `Disconnected` with reason `ABORTED`.
- `Abort` in a session sends one goodbye and leaves. If the other station answers, its answer says how many bytes it has, and `Disconnected.delivered` is that figure. If the answer is lost, `delivered` is the last figure the other station confirmed, which can be less than what arrived.
- After a session the station is idle and still listening, if it was. The same connection can carry any number of sessions.
- When the host's connection closes, the modem aborts whatever session or call is open and stops listening. The call sign and settings stay. A host that connects while the station is still saying that goodbye sees `Status{CLOSING}` and then `Status{IDLE}`, and nothing else about the session.
- `Heard` reports every control frame the modem decodes, whoever it is addressed to. `Link` follows each data transmission received in a session, and its rates are bytes per second over the last minute of the session.
- `Status` is sent when the state, the other station or the listening flag changes, and never twice the same.

## What the host does not need to know

- **Whose turn it is.** HF links are half duplex, and older interfaces expose which station is sending. Here the host writes when it has something to say and reads what arrives. The modems arrange the turns.
- **Speed levels, repeats and margins.** They are reported in `Link` for display and can be ignored.
- **Identification.** The modem identifies at the start, at the end and at least every ten minutes without being asked. `Identify` exists for a host that wants one sent now.

## Keying the transmitter

`Transmit{on}` arrives a set time before the first audio, 50 ms unless configured otherwise, and `Transmit{off}` when the last audio has gone to the sound device. A host that controls the radio keys it on these. A later version of the modem may key the radio itself, and will then still send them for display.

The lead can be set up to 1000 ms. The modems answer each other 200 ms after a transmission ends, so a lead of up to about 200 ms costs nothing and a longer one delays every answer by the difference. Leads of 50 and 300 ms are tested: the first sample of every transmission comes at least that long after the modem decides to send. What is measured there is the modem's own sample count. The time a message takes to cross the socket and reach a radio is not, and nothing has keyed a real transmitter yet.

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

## Running it

```
cd modem
cargo build --release
target/release/ratchet-channel --snr 10 --doppler 0.5 --realtime &
target/release/ratchet-modem --host-port 7300 --station 0 &
target/release/ratchet-modem --host-port 7301 --station 1 &
```

That is two stations and a simulated ionosphere between them, each modem waiting for a host program. `--realtime` matters here: host programs live in real time, so the simulated radio has to as well.

[`modem/host-example/ratchet_host.py`](../modem/host-example/ratchet_host.py) is a host in about 220 lines of Python, of which the client itself is 80. It needs `pip install grpcio-tools` and generates its message classes from `host.proto` when first run.

```
python3 host-example/ratchet_host.py --port 7301 --mycall K7BBB --send theirs.txt --recv got-from-w6.txt &
python3 host-example/ratchet_host.py --port 7300 --mycall W6AAA --call K7BBB --send mine.txt --recv got-from-k7.txt
```

`./run_host.sh mine.txt theirs.txt` does all of the above and compares the files.

## How it is tested

- The modem encodes and decodes these messages with its own code, to stay free of outside dependencies. `cargo test` checks that code against 60 messages written by the standard Protocol Buffers library for Python: it must write the same bytes and read them back. It also checks that fields and requests from a later version are skipped, and that damaged input is refused.
- [`modem/host-example/host_test.py`](../modem/host-example/host_test.py) drives two modems from outside with the standard library and checks each rule above on every message as it arrives: bad openings, a second host, every refusal, a call nobody answers, a cancelled call, 24000 bytes one way against a full queue with 5000 the other, `Disconnect` with 3000 bytes still queued, a second session cut short by `Abort`, and a host that vanishes in mid-session. It takes about three minutes in real time. With `--fast` the simulated radio runs ahead of the clock and it takes a few seconds; run that way it passed on 30 different fading sequences.
- It is not part of `cargo test` or of the automatic checks on GitHub, because it needs Python and a package.

## What it depends on

Ratchet keeps its rule of no outside dependencies by encoding these few messages by hand. Hosts are expected to use generated code.
