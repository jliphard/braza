# Ratchet host interface

The interface a host program uses to run the modem now has a name and a home of its own: **[Tincan](https://github.com/jliphard/tincan)**. Its [specification](https://github.com/jliphard/tincan/blob/main/SPEC.md) is the one to read and to comment on, and the same repository has a Go client. This page keeps what is particular to Ratchet: how to start the modem as a Tincan modem, the Python example, and how it is tested.

**Status: version 1, built and tested against a simulated radio; still open to change.** The modem serves the interface with `--host-port`. It has been run by host programs through the simulated ionosphere only, never through a sound card. One of those host programs is the Winlink client [Pat](https://github.com/la5nta/pat), on a working branch that uses Tincan's Go client, delivering messages between two stations.

The idea is not ours. Martin Hebnes Pedersen (LA5NTA), who wrote Pat, [asked](https://github.com/la5nta/pat/pull/589) for a host interface that carries protobuf messages over a single connection, with Meshtastic's as the example, so that the races between a command socket and a data socket go away. Tincan is an attempt at what he described.

In one paragraph: one TCP connection to 127.0.0.1, port 7300 by default, carries Protocol Buffers messages in a single ordered stream each way. The host says `Hello`, sets a call sign, then listens or calls. Bytes for the other station go in `Data` messages, and the modem reports how many it has accepted and how many the other station has confirmed. `Disconnect` delivers everything queued and then leaves; `Abort` leaves now and says what was lost. [`host.proto`](host.proto) in this folder is the modem's copy of the messages. Tincan's `tincan.proto` has the same messages under another package name, which changes nothing on the wire.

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

Ratchet keeps its rule of no outside dependencies by encoding these few messages by hand. Hosts are expected to use generated code, as Tincan's Go client does.
