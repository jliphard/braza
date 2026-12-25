package ratchet

// The messages of the host interface (docs/host.proto in the Ratchet
// repository), encoded and decoded by hand. There are eighteen small
// messages and the encoding is plain Protocol Buffers, so this is shorter
// than generated code and needs nothing outside the standard library.

import (
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"math"
)

// Every message on the wire is these two bytes, a 16-bit length, and that
// many bytes of Protocol Buffers.
const (
	magic0 = 0xD7
	magic1 = 0x52
)

// ErrorCode is why the modem refused a request.
type ErrorCode uint32

const (
	OK ErrorCode = iota
	WrongState
	BadArgument
	QueueFull
	Unsupported
)

func (e ErrorCode) String() string {
	switch e {
	case OK:
		return "ok"
	case WrongState:
		return "wrong state"
	case BadArgument:
		return "bad argument"
	case QueueFull:
		return "queue full"
	case Unsupported:
		return "unsupported"
	}
	return fmt.Sprintf("error %d", uint32(e))
}

// State is what the modem is doing.
type State uint32

const (
	Idle State = iota
	Calling
	Connected
	Closing
)

// Reason is why a session ended.
type Reason uint32

const (
	ClosedByHost Reason = iota
	ClosedByPeer
	TimedOut
	NoAnswer
	Aborted
)

func (r Reason) String() string {
	switch r {
	case ClosedByHost:
		return "closed by host"
	case ClosedByPeer:
		return "closed by peer"
	case TimedOut:
		return "timed out"
	case NoAnswer:
		return "no answer"
	case Aborted:
		return "aborted"
	}
	return fmt.Sprintf("reason %d", uint32(r))
}

// Welcome is the modem's answer to Hello.
type Welcome struct {
	Version    uint32
	Modem      string
	MaxPayload uint32
	QueueLimit uint32
}

// Status is the modem's state, sent whenever it changes.
type Status struct {
	State     State
	Peer      string
	Listening bool
}

// Link is a measurement of the link, sent from time to time in a session.
type Link struct {
	SNR         float32 // dB in 3 kHz
	Level       uint32
	SendRate    float32 // bytes a second
	ReceiveRate float32
}

// Heard is a station heard on the frequency while idle.
type Heard struct {
	From string
	To   string
	SNR  float32
}

// Ended says how a session finished: byte counts both stations agree on.
type Ended struct {
	Peer      string
	Reason    Reason
	Delivered uint64 // bytes of ours the other station confirmed
	Lost      uint64 // bytes accepted from us and not confirmed
	Received  uint64 // bytes handed to us
}

// Requests: the field number of each in ToModem's oneof.
const (
	reqHello      = 2
	reqConfigure  = 3
	reqListen     = 4
	reqConnect    = 5
	reqData       = 6
	reqDisconnect = 7
	reqAbort      = 8
	reqIdentify   = 9
)

// Events: the field number of each in FromModem's oneof.
const (
	evWelcome      = 1
	evResult       = 2
	evStatus       = 3
	evConnected    = 4
	evData         = 5
	evProgress     = 6
	evDisconnected = 7
	evTransmit     = 8
	evLink         = 9
	evHeard        = 10
)

type result struct {
	id     uint32
	code   ErrorCode
	detail string
}

// event is one decoded FromModem; kind says which of the fields is set.
type event struct {
	kind      int
	welcome   Welcome
	result    result
	status    Status
	peer      string // connected
	incoming  bool   // connected
	data      []byte
	accepted  uint64 // progress
	delivered uint64 // progress
	ended     Ended
	transmit  bool
	link      Link
	heard     Heard
}

// enc builds one Protocol Buffers message. Fields at their zero value are
// left out, as proto3 does.
type enc struct{ b []byte }

func (e *enc) varint(v uint64) {
	e.b = binary.AppendUvarint(e.b, v)
}
func (e *enc) uint(field int, v uint64) {
	if v != 0 {
		e.varint(uint64(field)<<3 | 0)
		e.varint(v)
	}
}
func (e *enc) bool(field int, v bool) {
	if v {
		e.uint(field, 1)
	}
}
func (e *enc) bytes(field int, v []byte) {
	if len(v) != 0 {
		e.sub(field, v)
	}
}

// sub writes a length-delimited field even when it is empty: a message in a
// oneof is present by being there at all.
func (e *enc) sub(field int, v []byte) {
	e.varint(uint64(field)<<3 | 2)
	e.varint(uint64(len(v)))
	e.b = append(e.b, v...)
}

// frame wraps the body of a ToModem carrying request number id.
func frame(id uint32, field int, body []byte) ([]byte, error) {
	var m enc
	m.uint(1, uint64(id))
	m.sub(field, body)
	if len(m.b) > math.MaxUint16 {
		return nil, errors.New("ratchet: message too long")
	}
	out := []byte{magic0, magic1, byte(len(m.b) >> 8), byte(len(m.b))}
	return append(out, m.b...), nil
}

func helloBody(client string) []byte {
	var e enc
	e.uint(1, 1) // version
	e.bytes(2, []byte(client))
	return e.b
}

func configureBody(myCall string) []byte {
	var e enc
	e.bytes(1, []byte(myCall))
	return e.b
}

func listenBody(on bool) []byte {
	var e enc
	e.bool(1, on)
	return e.b
}

func connectBody(to string) []byte {
	var e enc
	e.bytes(1, []byte(to))
	return e.b
}

func dataBody(p []byte) []byte {
	var e enc
	e.bytes(1, p)
	return e.b
}

// dec reads the fields of one message.
type dec struct{ b []byte }

var errShort = errors.New("ratchet: message cut short")

func (d *dec) varint() (uint64, error) {
	v, n := binary.Uvarint(d.b)
	if n <= 0 {
		return 0, errShort
	}
	d.b = d.b[n:]
	return v, nil
}

// next returns the next field: its number, and its value as a number
// (varint and fixed32) or as bytes (length-delimited). ok is false at the end.
func (d *dec) next() (field int, num uint64, raw []byte, ok bool, err error) {
	if len(d.b) == 0 {
		return 0, 0, nil, false, nil
	}
	key, err := d.varint()
	if err != nil {
		return 0, 0, nil, false, err
	}
	field = int(key >> 3)
	switch key & 7 {
	case 0:
		num, err = d.varint()
	case 1:
		if len(d.b) < 8 {
			return 0, 0, nil, false, errShort
		}
		num, d.b = binary.LittleEndian.Uint64(d.b), d.b[8:]
	case 2:
		var n uint64
		if n, err = d.varint(); err == nil {
			if n > uint64(len(d.b)) {
				return 0, 0, nil, false, errShort
			}
			raw, d.b = d.b[:n], d.b[n:]
		}
	case 5:
		if len(d.b) < 4 {
			return 0, 0, nil, false, errShort
		}
		num, d.b = uint64(binary.LittleEndian.Uint32(d.b)), d.b[4:]
	default:
		err = errors.New("ratchet: field of a kind this does not read")
	}
	return field, num, raw, err == nil, err
}

func float(num uint64) float32 { return math.Float32frombits(uint32(num)) }

// decode reads one FromModem. Fields it does not know are passed over, so a
// newer modem can say more than this client understands.
func decode(body []byte) (event, error) {
	var ev event
	outer := dec{body}
	for {
		field, _, raw, ok, err := outer.next()
		if err != nil {
			return ev, err
		}
		if !ok {
			return ev, nil
		}
		if field < evWelcome || field > evHeard {
			continue
		}
		ev.kind = field
		in := dec{raw}
		for {
			f, num, b, ok, err := in.next()
			if err != nil {
				return ev, err
			}
			if !ok {
				break
			}
			switch field*100 + f {
			case evWelcome*100 + 1:
				ev.welcome.Version = uint32(num)
			case evWelcome*100 + 2:
				ev.welcome.Modem = string(b)
			case evWelcome*100 + 3:
				ev.welcome.MaxPayload = uint32(num)
			case evWelcome*100 + 4:
				ev.welcome.QueueLimit = uint32(num)
			case evResult*100 + 1:
				ev.result.id = uint32(num)
			case evResult*100 + 2:
				ev.result.code = ErrorCode(num)
			case evResult*100 + 3:
				ev.result.detail = string(b)
			case evStatus*100 + 1:
				ev.status.State = State(num)
			case evStatus*100 + 2:
				ev.status.Peer = string(b)
			case evStatus*100 + 3:
				ev.status.Listening = num != 0
			case evConnected*100 + 1:
				ev.peer = string(b)
			case evConnected*100 + 2:
				ev.incoming = num != 0
			case evData*100 + 1:
				ev.data = append([]byte(nil), b...)
			case evProgress*100 + 1:
				ev.accepted = num
			case evProgress*100 + 2:
				ev.delivered = num
			case evDisconnected*100 + 1:
				ev.ended.Peer = string(b)
			case evDisconnected*100 + 2:
				ev.ended.Reason = Reason(num)
			case evDisconnected*100 + 3:
				ev.ended.Delivered = num
			case evDisconnected*100 + 4:
				ev.ended.Lost = num
			case evDisconnected*100 + 5:
				ev.ended.Received = num
			case evTransmit*100 + 1:
				ev.transmit = num != 0
			case evLink*100 + 1:
				ev.link.SNR = float(num)
			case evLink*100 + 2:
				ev.link.Level = uint32(num)
			case evLink*100 + 3:
				ev.link.SendRate = float(num)
			case evLink*100 + 4:
				ev.link.ReceiveRate = float(num)
			case evHeard*100 + 1:
				ev.heard.From = string(b)
			case evHeard*100 + 2:
				ev.heard.To = string(b)
			case evHeard*100 + 3:
				ev.heard.SNR = float(num)
			}
		}
	}
}

// readFrame reads one message's body from r.
func readFrame(r io.Reader) ([]byte, error) {
	var head [4]byte
	if _, err := io.ReadFull(r, head[:]); err != nil {
		return nil, err
	}
	if head[0] != magic0 || head[1] != magic1 {
		return nil, errors.New("ratchet: this is not a Ratchet modem's host port")
	}
	body := make([]byte, int(head[2])<<8|int(head[3]))
	if _, err := io.ReadFull(r, body); err != nil {
		return nil, err
	}
	return body, nil
}
