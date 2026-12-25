package ratchet

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"io"
	"net"
	"os"
	"testing"
	"time"
)

// fake is a scripted modem: the test reads the client's requests from it and
// writes the modem's side by hand, so every ordering can be played out.
type fake struct {
	t    *testing.T
	l    net.Listener
	conn net.Conn
}

func newFake(t *testing.T) *fake {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	f := &fake{t: t, l: l}
	t.Cleanup(func() {
		l.Close()
		if f.conn != nil {
			f.conn.Close()
		}
	})
	return f
}

// request reads the client's next request: its id, which it is, and its body.
func (f *fake) request() (id uint32, field int, body []byte) {
	f.t.Helper()
	f.conn.SetReadDeadline(time.Now().Add(5 * time.Second))
	msg, err := readFrame(f.conn)
	if err != nil {
		f.t.Fatalf("fake modem: %v", err)
	}
	d := dec{msg}
	for {
		n, num, raw, ok, err := d.next()
		if err != nil || !ok {
			return
		}
		if n == 1 {
			id = uint32(num)
		} else {
			field, body = n, raw
		}
	}
}

// expect reads the next request, checks which it is, and returns its id.
func (f *fake) expect(field int) uint32 {
	f.t.Helper()
	id, got, _ := f.request()
	if got != field {
		f.t.Fatalf("fake modem: request %d where %d was expected", got, field)
	}
	return id
}

func (f *fake) send(field int, body []byte) {
	var m enc
	m.sub(field, body)
	head := []byte{magic0, magic1, 0, 0}
	binary.BigEndian.PutUint16(head[2:], uint16(len(m.b)))
	if _, err := f.conn.Write(append(head, m.b...)); err != nil {
		f.t.Errorf("fake modem: %v", err)
	}
}

func (f *fake) result(id uint32, code ErrorCode) {
	var e enc
	e.uint(1, uint64(id))
	e.uint(2, uint64(code))
	f.send(evResult, e.b)
}

func (f *fake) ok(field int) { f.t.Helper(); f.result(f.expect(field), OK) }

func (f *fake) connected(peer string, incoming bool) {
	var e enc
	e.bytes(1, []byte(peer))
	e.bool(2, incoming)
	f.send(evConnected, e.b)
}

func (f *fake) progress(accepted, delivered uint64) {
	var e enc
	e.uint(1, accepted)
	e.uint(2, delivered)
	f.send(evProgress, e.b)
}

func (f *fake) disconnected(e Ended) {
	var b enc
	b.bytes(1, []byte(e.Peer))
	b.uint(2, uint64(e.Reason))
	b.uint(3, e.Delivered)
	b.uint(4, e.Lost)
	b.uint(5, e.Received)
	f.send(evDisconnected, b.b)
}

// open brings a client up against the fake and returns it.
func (f *fake) open(maxPayload uint64) *Modem {
	f.t.Helper()
	got := make(chan *Modem, 1)
	go func() {
		m, err := Open(context.Background(), f.l.Addr().String(), "W6AAA")
		if err != nil {
			f.t.Errorf("open: %v", err)
		}
		got <- m
	}()
	var err error
	if f.conn, err = f.l.Accept(); err != nil {
		f.t.Fatal(err)
	}
	id := f.expect(reqHello)
	var w enc
	w.uint(1, 1)
	w.bytes(2, []byte("fake 1.0"))
	w.uint(3, maxPayload)
	w.uint(4, 4096)
	f.send(evWelcome, w.b)
	f.result(id, OK)
	if _, field, body := f.request(); field != reqConfigure || !bytes.Contains(body, []byte("W6AAA")) {
		f.t.Fatalf("configure: request %d, %q", field, body)
	} else {
		f.result(2, OK)
	}
	m := <-got
	if m == nil {
		f.t.FailNow()
	}
	f.t.Cleanup(func() { m.Close() })
	return m
}

// dial starts a call on m and plays the modem's side up to the answer.
func (f *fake) dial(m *Modem) *Conn {
	f.t.Helper()
	got := make(chan net.Conn, 1)
	go func() {
		c, err := m.DialContext(context.Background(), "K7BBB")
		if err != nil {
			f.t.Errorf("dial: %v", err)
		}
		got <- c
	}()
	f.ok(reqConnect)
	f.connected("K7BBB", false)
	c := <-got
	if c == nil {
		f.t.FailNow()
	}
	return c.(*Conn)
}

func TestOpenLearnsWhatTheModemIs(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	if w := m.Welcome(); w != (Welcome{1, "fake 1.0", 2048, 4096}) {
		t.Errorf("welcome: %+v", w)
	}
	done := make(chan error, 1)
	go func() { done <- m.Ping() }()
	f.ok(reqListen)
	if err := <-done; err != nil {
		t.Errorf("ping: %v", err)
	}
}

func TestSomethingElseOnThePortIsRefused(t *testing.T) {
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	go func() {
		c, _ := l.Accept()
		c.Write([]byte("HTTP/1.1 400 Bad Request\r\n\r\n"))
		time.Sleep(time.Second)
		c.Close()
	}()
	if _, err := Open(context.Background(), l.Addr().String(), "W6AAA"); err == nil {
		t.Error("opened something that is not a modem")
	}
}

func TestACallNobodyAnswersSaysSo(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	got := make(chan error, 1)
	go func() {
		_, err := m.DialContext(context.Background(), "K7BBB")
		got <- err
	}()
	f.ok(reqConnect)
	f.disconnected(Ended{Peer: "K7BBB", Reason: NoAnswer})
	var ce *CallError
	if err := <-got; !errors.As(err, &ce) || ce.Reason != NoAnswer || ce.Peer != "K7BBB" {
		t.Errorf("got %v", err)
	}
	// And the modem is free for the next call.
	f.dial(m)
}

func TestACallTheModemRefusesIsNotWaitedFor(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	got := make(chan error, 1)
	go func() {
		_, err := m.DialContext(context.Background(), "not a call sign")
		got <- err
	}()
	f.result(f.expect(reqConnect), BadArgument)
	var no *Refused
	if err := <-got; !errors.As(err, &no) || no.Code != BadArgument {
		t.Errorf("got %v", err)
	}
}

func TestCancellingACallTakesItBack(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	ctx, cancel := context.WithCancel(context.Background())
	got := make(chan error, 1)
	go func() {
		_, err := m.DialContext(ctx, "K7BBB")
		got <- err
	}()
	f.ok(reqConnect)
	cancel()
	f.ok(reqAbort)
	select {
	case err := <-got:
		t.Fatalf("returned before the modem said how the call ended: %v", err)
	case <-time.After(50 * time.Millisecond):
	}
	f.disconnected(Ended{Peer: "K7BBB", Reason: Aborted})
	if err := <-got; !errors.Is(err, context.Canceled) {
		t.Errorf("got %v", err)
	}
}

func TestOnlyOneCallAtATime(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	f.dial(m)
	if _, err := m.DialContext(context.Background(), "N0CCC"); !errors.Is(err, ErrBusy) {
		t.Errorf("got %v", err)
	}
}

func TestWritesAreCutToWhatTheModemTakesAndWaitWhenItIsFull(t *testing.T) {
	f := newFake(t)
	m := f.open(4)
	c := f.dial(m)
	wrote := make(chan error, 1)
	go func() {
		_, err := c.Write([]byte("abcdefghij"))
		wrote <- err
	}()
	var got []byte
	take := func() {
		id, field, body := f.request()
		if field != reqData {
			t.Fatalf("request %d where data was expected", field)
		}
		d := dec{body}
		_, _, raw, _, _ := d.next()
		got = append(got, raw...)
		f.result(id, OK)
	}
	take() // abcd
	take() // efgh
	// The queue is full: the last piece is refused until something is confirmed.
	id, _, _ := f.request()
	f.result(id, QueueFull)
	select {
	case err := <-wrote:
		t.Fatalf("write returned with the queue full: %v", err)
	case <-time.After(50 * time.Millisecond):
	}
	if n := c.TxBufferLen(); n != 8 {
		t.Errorf("unconfirmed: %d, want 8", n)
	}
	f.progress(8, 4)
	take() // ij, tried again
	if err := <-wrote; err != nil {
		t.Fatal(err)
	}
	if string(got) != "abcdefghij" {
		t.Errorf("the modem was given %q", got)
	}

	flushed := make(chan error, 1)
	go func() { flushed <- c.Flush() }()
	select {
	case err := <-flushed:
		t.Fatalf("flush returned with bytes unconfirmed: %v", err)
	case <-time.After(50 * time.Millisecond):
	}
	f.progress(10, 10)
	if err := <-flushed; err != nil {
		t.Errorf("flush: %v", err)
	}
	if n := c.TxBufferLen(); n != 0 {
		t.Errorf("unconfirmed after flush: %d", n)
	}
}

func TestCloseWaitsForTheModemsAccountAndReportsLoss(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)

	c := f.dial(m)
	closed := make(chan error, 1)
	go func() { closed <- c.Close() }()
	f.ok(reqDisconnect)
	select {
	case err := <-closed:
		t.Fatalf("close returned before the modem said the session was over: %v", err)
	case <-time.After(50 * time.Millisecond):
	}
	f.disconnected(Ended{Peer: "K7BBB", Reason: ClosedByHost, Delivered: 300, Received: 20})
	if err := <-closed; err != nil {
		t.Errorf("clean close: %v", err)
	}
	if e, ok := c.Ended(); !ok || e.Delivered != 300 || e.Received != 20 {
		t.Errorf("ended: %+v %v", e, ok)
	}
	if err := c.Close(); err != nil {
		t.Errorf("second close: %v", err)
	}
	if _, err := c.Write([]byte("x")); !errors.Is(err, io.ErrClosedPipe) {
		t.Errorf("write after close: %v", err)
	}

	c = f.dial(m)
	go func() { closed <- c.Close() }()
	f.ok(reqDisconnect)
	f.disconnected(Ended{Peer: "K7BBB", Reason: TimedOut, Delivered: 100, Lost: 57})
	if err := <-closed; err == nil {
		t.Error("57 bytes were lost and close said nothing")
	}
}

func TestReadGivesEverythingThenSaysHowItEnded(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)

	c := f.dial(m)
	f.send(evData, dataBody([]byte("hello ")))
	f.send(evData, dataBody([]byte("there")))
	f.disconnected(Ended{Peer: "K7BBB", Reason: ClosedByPeer, Received: 11})
	got, err := io.ReadAll(c)
	if err != nil || string(got) != "hello there" {
		t.Errorf("read %q, %v", got, err)
	}
	if err := c.Close(); err != nil {
		t.Errorf("close after the other station closed: %v", err)
	}

	c = f.dial(m)
	f.send(evData, dataBody([]byte("partial")))
	f.disconnected(Ended{Peer: "K7BBB", Reason: TimedOut, Received: 7})
	got, err = io.ReadAll(c)
	if string(got) != "partial" || err == nil {
		t.Errorf("a link that timed out read as %q, %v", got, err)
	}
}

func TestReadDeadline(t *testing.T) {
	f := newFake(t)
	c := f.dial(f.open(2048))
	c.SetReadDeadline(time.Now().Add(30 * time.Millisecond))
	if _, err := c.Read(make([]byte, 8)); !errors.Is(err, os.ErrDeadlineExceeded) {
		t.Errorf("got %v", err)
	}
	c.SetReadDeadline(time.Time{})
	f.send(evData, dataBody([]byte("late")))
	b := make([]byte, 8)
	if n, err := c.Read(b); err != nil || string(b[:n]) != "late" {
		t.Errorf("read %q, %v", b[:n], err)
	}
}

func TestListenHandsOverEachCall(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	got := make(chan net.Listener, 1)
	go func() {
		l, err := m.Listen()
		if err != nil {
			t.Errorf("listen: %v", err)
		}
		got <- l
	}()
	f.ok(reqListen)
	l := <-got
	f.connected("N0CCC", true)
	c, err := l.Accept()
	if err != nil {
		t.Fatal(err)
	}
	if c.RemoteAddr().String() != "N0CCC" || c.LocalAddr().String() != "W6AAA" || c.RemoteAddr().Network() != "ratchet" {
		t.Errorf("addresses: %v %v", c.LocalAddr(), c.RemoteAddr())
	}
	f.disconnected(Ended{Peer: "N0CCC", Reason: ClosedByPeer})

	closed := make(chan error, 1)
	go func() { closed <- l.Close() }()
	f.ok(reqListen)
	if err := <-closed; err != nil {
		t.Errorf("close: %v", err)
	}
	if _, err := l.Accept(); !errors.Is(err, net.ErrClosed) {
		t.Errorf("accept after close: %v", err)
	}
}

func TestLosingTheModemEndsEverything(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	c := f.dial(m)
	read := make(chan error, 1)
	go func() {
		_, err := c.Read(make([]byte, 8))
		read <- err
	}()
	f.conn.Close()
	if err := <-read; err == nil || err == io.EOF {
		t.Errorf("read after the modem went away: %v", err)
	}
	if err := m.Ping(); err == nil {
		t.Error("ping after the modem went away succeeded")
	}
	if err := c.Close(); err == nil {
		t.Error("close after the modem went away reported a clean end")
	}
}

func TestAbortEndsASessionAtOnce(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	if !m.Idle() {
		t.Error("a modem with nothing under way is not idle")
	}
	c := f.dial(m)
	if m.Idle() {
		t.Error("a modem with a session open is idle")
	}
	done := make(chan error, 1)
	go func() { done <- m.Abort() }()
	f.ok(reqAbort)
	if err := <-done; err != nil {
		t.Fatal(err)
	}
	f.disconnected(Ended{Peer: "K7BBB", Reason: Aborted, Lost: 12})
	if _, err := c.Read(make([]byte, 8)); err == nil || err == io.EOF {
		t.Errorf("read after abort: %v", err)
	}
	for i := 0; !m.Idle(); i++ {
		if i > 100 {
			t.Fatal("never idle after abort")
		}
		time.Sleep(5 * time.Millisecond)
	}
}

func TestLosingTheModemEndsACallInProgress(t *testing.T) {
	f := newFake(t)
	m := f.open(2048)
	got := make(chan error, 1)
	go func() {
		_, err := m.DialContext(context.Background(), "K7BBB")
		got <- err
	}()
	f.ok(reqConnect)
	f.conn.Close()
	select {
	case err := <-got:
		if err == nil {
			t.Error("a call was answered by a modem that had gone")
		}
	case <-time.After(3 * time.Second):
		t.Fatal("the call never returned")
	}
}
