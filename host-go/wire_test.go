package ratchet

import (
	"encoding/hex"
	"testing"
)

// The bytes here were written by the standard Protocol Buffers library from
// docs/host.proto (the Ratchet repository's host-example/vectors.py), so a
// match means this hand-written codec agrees with the real one.

func TestRequestsMatchTheStandardEncoding(t *testing.T) {
	for _, v := range []struct {
		want  string
		id    uint32
		field int
		body  []byte
	}{
		{"08041a070a055736414141", 4, reqConfigure, configureBody("W6AAA")},
		{"080822020801", 8, reqListen, listenBody(true)},
		{"08092200", 9, reqListen, listenBody(false)},
		{"080a2a070a054b37424242", 10, reqConnect, connectBody("K7BBB")},
		{"080c32070a0568656c6c6f", 12, reqData, dataBody([]byte("hello"))},
		{"080f32070a0500ff800a00", 15, reqData, dataBody([]byte{0, 255, 128, 10, 0})},
		{"08103a00", 16, reqDisconnect, nil},
		{"08114200", 17, reqAbort, nil},
		{"08124a00", 18, reqIdentify, nil},
		{"0880013a00", 128, reqDisconnect, nil},
	} {
		got, err := frame(v.id, v.field, v.body)
		if err != nil {
			t.Fatal(err)
		}
		if got[0] != 0xD7 || got[1] != 0x52 || int(got[2])<<8|int(got[3]) != len(got)-4 {
			t.Errorf("request %d: bad framing % x", v.id, got[:4])
		}
		if h := hex.EncodeToString(got[4:]); h != v.want {
			t.Errorf("request %d: got %s, want %s", v.id, h, v.want)
		}
	}
	// Hello with this client's own name.
	got, _ := frame(1, reqHello, helloBody("example 1.0"))
	if h := hex.EncodeToString(got[4:]); h != "0801120f0801120b6578616d706c6520312e30" {
		t.Errorf("hello: got %s", h)
	}
}

func TestEventsAreReadAsTheStandardLibraryWroteThem(t *testing.T) {
	read := func(h string) event {
		t.Helper()
		b, err := hex.DecodeString(h)
		if err != nil {
			t.Fatal(err)
		}
		ev, err := decode(b)
		if err != nil {
			t.Fatalf("%s: %v", h, err)
		}
		return ev
	}
	if ev := read("0a1e08011213726174636865742d6d6f64656d20302e352e3018801020808001"); ev.kind != evWelcome ||
		ev.welcome != (Welcome{1, "ratchet-modem 0.5.0", 2048, 16384}) {
		t.Errorf("welcome: %+v", ev.welcome)
	}
	if ev := read("1218084d10011a126e6f2073657373696f6e206973206f70656e"); ev.kind != evResult ||
		ev.result != (result{77, WrongState, "no session is open"}) {
		t.Errorf("result: %+v", ev.result)
	}
	if ev := read("120408041003"); ev.result != (result{4, QueueFull, ""}) {
		t.Errorf("queue full: %+v", ev.result)
	}
	if ev := read("12020801"); ev.result != (result{1, OK, ""}) {
		t.Errorf("ok: %+v", ev.result)
	}
	if ev := read("1a0b080312054b374242421801"); ev.kind != evStatus || ev.status != (Status{Closing, "K7BBB", true}) {
		t.Errorf("status: %+v", ev.status)
	}
	if ev := read("22090a0557364141411001"); ev.kind != evConnected || ev.peer != "W6AAA" || !ev.incoming {
		t.Errorf("connected: %+v", ev)
	}
	if ev := read("22070a054b37424242"); ev.peer != "K7BBB" || ev.incoming {
		t.Errorf("connected: %+v", ev)
	}
	if ev := read("2a030a0178"); ev.kind != evData || string(ev.data) != "x" {
		t.Errorf("data: %+v", ev)
	}
	if ev := read("2a00"); ev.kind != evData || len(ev.data) != 0 {
		t.Errorf("empty data: %+v", ev)
	}
	if ev := read("320608b00910b303"); ev.kind != evProgress || ev.accepted != 1200 || ev.delivered != 435 {
		t.Errorf("progress: %+v", ev)
	}
	if ev := read("321208ffffffffffffffffff0110808080808020"); ev.accepted != 1<<64-1 || ev.delivered != 1<<40 {
		t.Errorf("large progress: %+v", ev)
	}
	if ev := read("3a110a054b37424242100118b009200728b702"); ev.kind != evDisconnected ||
		ev.ended != (Ended{"K7BBB", ClosedByPeer, 1200, 7, 311}) {
		t.Errorf("disconnected: %+v", ev.ended)
	}
	if ev := read("3a0f0a054b37424242100418c02528ba02"); ev.ended != (Ended{"K7BBB", Aborted, 4800, 0, 314}) {
		t.Errorf("aborted: %+v", ev.ended)
	}
	if ev := read("3a00"); ev.kind != evDisconnected || ev.ended != (Ended{}) {
		t.Errorf("empty disconnected: %+v", ev.ended)
	}
	if ev := read("42020801"); ev.kind != evTransmit || !ev.transmit {
		t.Errorf("transmit: %+v", ev)
	}
	if ev := read("4a0c0d0000d04010041d00007542"); ev.kind != evLink || ev.link != (Link{6.5, 4, 61.25, 0}) {
		t.Errorf("link: %+v", ev.link)
	}
	if ev := read("4a0a0d000070c02500800f43"); ev.link != (Link{-3.75, 0, 0, 143.5}) {
		t.Errorf("link: %+v", ev.link)
	}
	if ev := read("52130a05573641414112054b374242421d00004441"); ev.kind != evHeard || ev.heard != (Heard{"W6AAA", "K7BBB", 12.25}) {
		t.Errorf("heard: %+v", ev.heard)
	}
}

func TestWhatANewerModemAddsIsPassedOver(t *testing.T) {
	// A Connected with fields this client has never heard of, of every wire
	// type, and then an event kind it has never heard of.
	b, _ := hex.DecodeString("22220a054b374242427807820103616263f00101fd0100000000e9010000000000000000")
	ev, err := decode(b)
	if err != nil || ev.kind != evConnected || ev.peer != "K7BBB" {
		t.Errorf("newer fields: %+v, %v", ev, err)
	}
	b, _ = hex.DecodeString("c202020801")
	if ev, err := decode(b); err != nil || ev.kind != 0 {
		t.Errorf("newer kind: %+v, %v", ev, err)
	}
	// And a message cut short is an error, not a guess.
	b, _ = hex.DecodeString("22090a0557")
	if _, err := decode(b); err == nil {
		t.Error("a message cut short was accepted")
	}
}
