# host-go

A Go client for the Ratchet modem's [host interface](../docs/host-interface.md):
one TCP connection, protobuf messages, no second socket to keep in step.

It has no dependencies outside the standard library. The handful of messages
in [`host.proto`](../docs/host.proto) are encoded by hand in `wire.go`, and the
tests check that encoding against bytes written by the standard Protocol
Buffers library.

```go
m, err := ratchet.Open(ctx, "localhost:7300", "W6AAA")
if err != nil { ... }
defer m.Close()

conn, err := m.DialContext(ctx, "K7BBB")   // a net.Conn
if err != nil { ... }
conn.Write(message)
err = conn.Close()   // waits for the modem's account; an error if bytes were lost
```

To answer calls instead, `m.Listen()` returns a `net.Listener`.

What the session gives you beyond `net.Conn`:

- `Close` returns only once the modem has said how the session ended, and
  returns an error if any bytes written were not delivered. There is no need
  to flush first.
- `Flush` waits until the other station has confirmed everything written.
- `TxBufferLen` is the number of bytes written and not yet confirmed.
- `Ended` gives the modem's own account: why it ended, bytes delivered, lost
  and received.
- Cancelling the context given to `DialContext` takes the call back.

## Try it

Two modems through the simulated ionosphere, from the repository's `modem`
folder:

```sh
cargo build --release
target/release/ratchet-channel --port 7355 --snr 14 --realtime --quiet &
target/release/ratchet-modem --host-port 7300 --station 0 --channel 127.0.0.1:7355 --quiet &
target/release/ratchet-modem --host-port 7301 --station 1 --channel 127.0.0.1:7355 --quiet &
```

Then, from this folder, with any two files:

```sh
go run ./cmd/ratchet-pipe -addr localhost:7301 -mycall K7BBB -send b.txt -recv a.out &
go run ./cmd/ratchet-pipe -addr localhost:7300 -mycall W6AAA -call K7BBB -send a.txt -recv b.out
cmp a.txt a.out && cmp b.txt b.out && echo both files arrived intact
```

## Tests

```sh
go test -race ./...
```

The tests run against a scripted modem, so they need no radio and no modem
binary.

## Status

Experimental, like the modem. Written against `ratchet-modem` 0.5.2. The
interface is versioned (`Welcome.version`), and a client passes over fields
and messages it does not know, so a newer modem does not break an older
client.
