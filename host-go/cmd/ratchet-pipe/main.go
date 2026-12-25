// ratchet-pipe exchanges a file each way over a Ratchet session: a small
// program to try the client against a real modem.
//
//	ratchet-pipe -addr localhost:7301 -mycall K7BBB -send b.txt -recv a.out
//	ratchet-pipe -addr localhost:7300 -mycall W6AAA -call K7BBB -send a.txt -recv b.out
//
// The station that calls sends first; the station that answers replies and
// closes.
package main

import (
	"context"
	"encoding/binary"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"os"
	"time"

	ratchet "github.com/jliphard/ratchet-hf/host-go"
)

func main() {
	addr := flag.String("addr", ratchet.DefaultAddr, "the modem's host port")
	mycall := flag.String("mycall", "", "this station's call sign")
	call := flag.String("call", "", "station to call; without it, wait for a call")
	send := flag.String("send", "", "file to send")
	recv := flag.String("recv", "", "file to write what arrives to")
	flag.Parse()
	log.SetPrefix(*mycall + ": ")
	log.SetFlags(log.Ltime)

	out, err := os.ReadFile(*send)
	if err != nil {
		log.Fatal(err)
	}
	ctx := context.Background()
	m, err := ratchet.Open(ctx, *addr, *mycall)
	if err != nil {
		log.Fatal(err)
	}
	defer m.Close()
	w := m.Welcome()
	log.Printf("modem is %s; payloads up to %d bytes", w.Modem, w.MaxPayload)
	m.OnLink = func(l ratchet.Link) { log.Printf("link %.1f dB, level %d", l.SNR, l.Level) }

	var conn net.Conn
	start := time.Now()
	if *call != "" {
		if conn, err = m.DialContext(ctx, *call); err != nil {
			log.Fatal(err)
		}
	} else {
		l, err := m.Listen()
		if err != nil {
			log.Fatal(err)
		}
		log.Print("listening")
		if conn, err = l.Accept(); err != nil {
			log.Fatal(err)
		}
		start = time.Now()
	}
	log.Printf("connected to %s", conn.RemoteAddr())

	put := func() {
		var n [4]byte
		binary.BigEndian.PutUint32(n[:], uint32(len(out)))
		if _, err := conn.Write(append(n[:], out...)); err != nil {
			log.Fatal("write: ", err)
		}
	}
	get := func() {
		var n [4]byte
		if _, err := io.ReadFull(conn, n[:]); err != nil {
			log.Fatal("read: ", err)
		}
		in := make([]byte, binary.BigEndian.Uint32(n[:]))
		if _, err := io.ReadFull(conn, in); err != nil {
			log.Fatal("read: ", err)
		}
		if err := os.WriteFile(*recv, in, 0o644); err != nil {
			log.Fatal(err)
		}
		log.Printf("received %d bytes", len(in))
	}
	if *call != "" {
		put()
		get()
		// The other station closes; wait to see it.
		if n, err := conn.Read(make([]byte, 1)); n != 0 || err != io.EOF {
			log.Fatalf("expected the other station to close, got %d bytes and %v", n, err)
		}
	} else {
		get()
		put()
	}
	if err := conn.Close(); err != nil {
		log.Fatal("close: ", err)
	}
	e, _ := conn.(*ratchet.Conn).Ended()
	fmt.Fprintf(os.Stderr, "%s: session over (%s): delivered %d, lost %d, received %d, in %.0f s\n",
		*mycall, e.Reason, e.Delivered, e.Lost, e.Received, time.Since(start).Seconds())
}
