package ratchet

import (
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"sync"
	"time"
)

// Conn is one session with another station. It is a net.Conn; Flush,
// TxBufferLen and Ended add what a radio link has and a socket has not.
type Conn struct {
	m    *Modem
	peer string

	mu   sync.Mutex
	cond *sync.Cond
	in   []byte // received and not yet read

	sent      uint64 // bytes the modem has accepted from Write
	delivered uint64 // of those, bytes the other station has confirmed
	moves     uint64 // counts Progress messages, to wait for the next one

	over    bool
	ended   Ended
	err     error // why, when the connection to the modem itself was lost
	closing bool

	rdl, wdl deadline
}

func newConn(m *Modem, peer string) *Conn {
	c := &Conn{m: m, peer: peer}
	c.cond = sync.NewCond(&c.mu)
	c.rdl.c, c.wdl.c = c, c
	return c
}

func (c *Conn) deliver(p []byte) {
	c.mu.Lock()
	c.in = append(c.in, p...)
	c.mu.Unlock()
	c.cond.Broadcast()
}

func (c *Conn) progress(accepted, delivered uint64) {
	c.mu.Lock()
	c.delivered = delivered
	c.moves++
	c.mu.Unlock()
	c.cond.Broadcast()
}

func (c *Conn) finish(e Ended, err error) {
	c.mu.Lock()
	if !c.over {
		c.over, c.ended, c.err = true, e, err
		if err == nil {
			c.delivered = e.Delivered
		}
	}
	c.mu.Unlock()
	c.cond.Broadcast()
}

// Ended reports how the session finished, once it has: ok is false before.
func (c *Conn) Ended() (e Ended, ok bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return c.ended, c.over
}

// why is the error a caller sees for a session that is over. c.mu is held.
func (c *Conn) why() error {
	switch {
	case c.err != nil:
		return c.err
	case c.ended.Reason == ClosedByHost || c.ended.Reason == ClosedByPeer:
		return io.EOF
	}
	return fmt.Errorf("ratchet: session with %s: %s", c.peer, c.ended.Reason)
}

// Read returns what the other station sent. After the session ends and
// everything received has been read, it returns io.EOF for an orderly close
// and an error naming the reason otherwise.
func (c *Conn) Read(p []byte) (int, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	for len(c.in) == 0 {
		if c.over {
			return 0, c.why()
		}
		if c.rdl.passed() {
			return 0, os.ErrDeadlineExceeded
		}
		c.cond.Wait()
	}
	n := copy(p, c.in)
	c.in = c.in[n:]
	return n, nil
}

// Write hands p to the modem. It returns when the modem has accepted all of
// it, waiting while the modem's queue is full. Accepted is not delivered:
// Flush waits for that, and Close reports it.
func (c *Conn) Write(p []byte) (int, error) {
	max := int(c.m.welcome.MaxPayload)
	if max <= 0 {
		max = 1024
	}
	n := 0
	for n < len(p) {
		piece := p[n:min(n+max, len(p))]
		c.mu.Lock()
		if c.over || c.closing {
			err := c.why()
			if !c.over || err == io.EOF {
				err = io.ErrClosedPipe
			}
			c.mu.Unlock()
			return n, err
		}
		seen := c.moves
		c.mu.Unlock()

		err := c.m.request(reqData, dataBody(piece))
		var no *Refused
		switch {
		case err == nil:
			n += len(piece)
			c.mu.Lock()
			c.sent += uint64(len(piece))
			c.mu.Unlock()
		case errors.As(err, &no) && no.Code == QueueFull:
			// The queue drains as the other station confirms; the modem
			// says so with Progress. Wait for the next and try again.
			c.mu.Lock()
			for c.moves == seen && !c.over {
				if c.wdl.passed() {
					c.mu.Unlock()
					return n, os.ErrDeadlineExceeded
				}
				c.cond.Wait()
			}
			c.mu.Unlock()
		case errors.As(err, &no) && no.Code == WrongState:
			return n, io.ErrClosedPipe // the session ended as we wrote
		default:
			return n, err
		}
	}
	return n, nil
}

// Flush waits until the other station has confirmed everything written.
func (c *Conn) Flush() error {
	c.mu.Lock()
	defer c.mu.Unlock()
	for c.delivered < c.sent {
		if c.over {
			return fmt.Errorf("ratchet: %d bytes were not delivered", c.sent-c.delivered)
		}
		if c.wdl.passed() {
			return os.ErrDeadlineExceeded
		}
		c.cond.Wait()
	}
	return nil
}

// TxBufferLen is how many written bytes the other station has yet to confirm.
func (c *Conn) TxBufferLen() int {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.delivered >= c.sent {
		return 0
	}
	return int(c.sent - c.delivered)
}

// Close ends the session in order: what has been written is delivered
// first, the stations say goodbye, and the modem reports the byte counts
// both agree on. It returns an error if any written bytes were lost.
// A write deadline, if set, bounds the wait; the session is then aborted.
func (c *Conn) Close() error {
	c.mu.Lock()
	first := !c.closing
	c.closing = true
	over := c.over
	c.mu.Unlock()
	if first && !over {
		// WrongState here means the session ended on its own meanwhile.
		var no *Refused
		if err := c.m.request(reqDisconnect, nil); err != nil && !errors.As(err, &no) {
			return err
		}
	}
	c.mu.Lock()
	defer c.mu.Unlock()
	for !c.over {
		if c.wdl.passed() {
			c.mu.Unlock()
			_ = c.m.request(reqAbort, nil)
			c.mu.Lock()
			for !c.over {
				c.cond.Wait()
			}
			break
		}
		c.cond.Wait()
	}
	switch {
	case c.err != nil:
		return c.err
	case c.ended.Lost > 0:
		return fmt.Errorf("ratchet: session with %s ended (%s) with %d bytes not delivered", c.peer, c.ended.Reason, c.ended.Lost)
	}
	return nil
}

func (c *Conn) LocalAddr() net.Addr  { return Addr(c.m.myCall) }
func (c *Conn) RemoteAddr() net.Addr { return Addr(c.peer) }

func (c *Conn) SetDeadline(t time.Time) error {
	c.rdl.set(t)
	c.wdl.set(t)
	return nil
}
func (c *Conn) SetReadDeadline(t time.Time) error  { c.rdl.set(t); return nil }
func (c *Conn) SetWriteDeadline(t time.Time) error { c.wdl.set(t); return nil }

// deadline wakes the connection's waiters when its time comes.
type deadline struct {
	c     *Conn
	at    time.Time
	timer *time.Timer
}

func (d *deadline) set(t time.Time) {
	d.c.mu.Lock()
	if d.timer != nil {
		d.timer.Stop()
		d.timer = nil
	}
	d.at = t
	if !t.IsZero() {
		d.timer = time.AfterFunc(time.Until(t), d.c.cond.Broadcast)
	}
	d.c.mu.Unlock()
	d.c.cond.Broadcast()
}

// passed reports whether the deadline has come. The connection's mu is held.
func (d *deadline) passed() bool { return !d.at.IsZero() && !time.Now().Before(d.at) }
