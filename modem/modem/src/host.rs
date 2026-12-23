//! The messages of the host interface (docs/host.proto), encoded and decoded
//! by hand so that the modem needs no outside code. Host programs are
//! expected to use code generated from the schema instead.
//!
//! The encoding is the standard Protocol Buffers one, written the way the
//! standard libraries write it: fields in order of number, and fields that
//! are zero or empty left out. Fields this code does not know are skipped
//! when reading, so a newer host can talk to an older modem.

// The modem itself reads requests and writes events. The other two directions
// are for the tests here, and for anyone writing a host in Rust.
#![allow(dead_code)]

/// First two bytes of every message's prefix.
pub const MAGIC: [u8; 2] = [0xD7, 0x52];
/// Longest message, without its prefix.
pub const MAX_MESSAGE: usize = 4096;
/// The interface version this code speaks.
pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct ToModem {
    pub id: u32,
    pub cmd: Cmd,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Hello { version: u32, client: String },
    Configure { my_call: String, key_lead_ms: u32, link_timeout_s: u32 },
    Listen { enabled: bool },
    Connect { to: String, tries: u32 },
    Data(Vec<u8>),
    Disconnect,
    Abort,
    Identify,
    /// A request this version does not know, or a message with none.
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Ok = 0,
    WrongState = 1,
    BadArgument = 2,
    QueueFull = 3,
    Unsupported = 4,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle = 0,
    Calling = 1,
    Connected = 2,
    Closing = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    ClosedByHost = 0,
    ClosedByPeer = 1,
    TimedOut = 2,
    NoAnswer = 3,
    Aborted = 4,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FromModem {
    Welcome { version: u32, modem: String, max_payload: u32, queue_limit: u32 },
    Result { id: u32, error: Error, detail: String },
    Status { state: State, peer: String, listening: bool },
    Connected { peer: String, incoming: bool },
    Data(Vec<u8>),
    Progress { accepted: u64, delivered: u64 },
    Disconnected { peer: String, reason: Reason, delivered: u64, lost: u64, received: u64 },
    Transmit { on: bool },
    Link { snr_db: f32, level: u32, send_rate: f32, receive_rate: f32 },
    Heard { from: String, to: String, snr_db: f32 },
}

// ------------------------------------------------------------------ writing

#[derive(Default)]
struct W(Vec<u8>);

impl W {
    fn varint(&mut self, mut v: u64) {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
    }
    fn num(&mut self, field: u32, v: u64) {
        if v != 0 {
            self.varint((field << 3) as u64);
            self.varint(v);
        }
    }
    fn bytes(&mut self, field: u32, v: &[u8]) {
        if !v.is_empty() {
            self.sub(field, v);
        }
    }
    fn float(&mut self, field: u32, v: f32) {
        if v.to_bits() != 0 {
            self.varint((field << 3 | 5) as u64);
            self.0.extend_from_slice(&v.to_le_bytes());
        }
    }
    /// A message inside a message: written even when empty, since its
    /// presence is what says which kind of message this is.
    fn sub(&mut self, field: u32, v: &[u8]) {
        self.varint((field << 3 | 2) as u64);
        self.varint(v.len() as u64);
        self.0.extend_from_slice(v);
    }
}

impl ToModem {
    pub fn encode(&self) -> Vec<u8> {
        let mut m = W::default();
        m.num(1, self.id as u64);
        let mut s = W::default();
        let field = match &self.cmd {
            Cmd::Hello { version, client } => {
                s.num(1, *version as u64);
                s.bytes(2, client.as_bytes());
                2
            }
            Cmd::Configure { my_call, key_lead_ms, link_timeout_s } => {
                s.bytes(1, my_call.as_bytes());
                s.num(2, *key_lead_ms as u64);
                s.num(3, *link_timeout_s as u64);
                3
            }
            Cmd::Listen { enabled } => {
                s.num(1, *enabled as u64);
                4
            }
            Cmd::Connect { to, tries } => {
                s.bytes(1, to.as_bytes());
                s.num(2, *tries as u64);
                5
            }
            Cmd::Data(payload) => {
                s.bytes(1, payload);
                6
            }
            Cmd::Disconnect => 7,
            Cmd::Abort => 8,
            Cmd::Identify => 9,
            Cmd::Unknown => return m.0,
        };
        m.sub(field, &s.0);
        m.0
    }
}

impl FromModem {
    pub fn encode(&self) -> Vec<u8> {
        let mut s = W::default();
        let field = match self {
            FromModem::Welcome { version, modem, max_payload, queue_limit } => {
                s.num(1, *version as u64);
                s.bytes(2, modem.as_bytes());
                s.num(3, *max_payload as u64);
                s.num(4, *queue_limit as u64);
                1
            }
            FromModem::Result { id, error, detail } => {
                s.num(1, *id as u64);
                s.num(2, *error as u64);
                s.bytes(3, detail.as_bytes());
                2
            }
            FromModem::Status { state, peer, listening } => {
                s.num(1, *state as u64);
                s.bytes(2, peer.as_bytes());
                s.num(3, *listening as u64);
                3
            }
            FromModem::Connected { peer, incoming } => {
                s.bytes(1, peer.as_bytes());
                s.num(2, *incoming as u64);
                4
            }
            FromModem::Data(payload) => {
                s.bytes(1, payload);
                5
            }
            FromModem::Progress { accepted, delivered } => {
                s.num(1, *accepted);
                s.num(2, *delivered);
                6
            }
            FromModem::Disconnected { peer, reason, delivered, lost, received } => {
                s.bytes(1, peer.as_bytes());
                s.num(2, *reason as u64);
                s.num(3, *delivered);
                s.num(4, *lost);
                s.num(5, *received);
                7
            }
            FromModem::Transmit { on } => {
                s.num(1, *on as u64);
                8
            }
            FromModem::Link { snr_db, level, send_rate, receive_rate } => {
                s.float(1, *snr_db);
                s.num(2, *level as u64);
                s.float(3, *send_rate);
                s.float(4, *receive_rate);
                9
            }
            FromModem::Heard { from, to, snr_db } => {
                s.bytes(1, from.as_bytes());
                s.bytes(2, to.as_bytes());
                s.float(3, *snr_db);
                10
            }
        };
        let mut m = W::default();
        m.sub(field, &s.0);
        m.0
    }
}

/// A message with its four-byte prefix, ready for the wire.
pub fn framed(message: &[u8]) -> Vec<u8> {
    assert!(message.len() <= MAX_MESSAGE);
    let mut out = Vec::with_capacity(message.len() + 4);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&(message.len() as u16).to_be_bytes());
    out.extend_from_slice(message);
    out
}

// ------------------------------------------------------------------ reading

#[derive(Clone, Copy)]
enum Value<'a> {
    Num(u64),
    Bytes(&'a [u8]),
    Fixed32(u32),
    Other,
}

impl<'a> Value<'a> {
    fn num(self) -> Option<u64> {
        match self {
            Value::Num(v) => Some(v),
            _ => None,
        }
    }
    fn bytes(self) -> Option<&'a [u8]> {
        match self {
            Value::Bytes(v) => Some(v),
            _ => None,
        }
    }
    fn text(self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
    fn float(self) -> Option<f32> {
        match self {
            Value::Fixed32(v) => Some(f32::from_bits(v)),
            _ => None,
        }
    }
}

struct R<'a>(&'a [u8]);

impl<'a> R<'a> {
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let (&b, rest) = self.0.split_first()?;
            self.0 = rest;
            v |= ((b & 0x7f) as u64) << (7 * i);
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Some(a)
    }
    /// The next field: its number and value. `Some(None)` at the end,
    /// `None` if the bytes are not a message.
    fn field(&mut self) -> Option<Option<(u32, Value<'a>)>> {
        if self.0.is_empty() {
            return Some(None);
        }
        let tag = self.varint()?;
        let field = u32::try_from(tag >> 3).ok().filter(|f| *f != 0)?;
        let value = match tag & 7 {
            0 => Value::Num(self.varint()?),
            1 => {
                self.take(8)?;
                Value::Other
            }
            2 => {
                let n = usize::try_from(self.varint()?).ok()?;
                Value::Bytes(self.take(n)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(self.take(4)?.try_into().ok()?)),
            _ => return None,
        };
        Some(Some((field, value)))
    }
}

/// Calls `f` with each field of a message. `None` if the bytes are not a
/// message, or `f` says a field it knows has the wrong kind of value.
fn fields<'a>(bytes: &'a [u8], mut f: impl FnMut(u32, Value<'a>) -> Option<()>) -> Option<()> {
    let mut r = R(bytes);
    while let Some((field, value)) = r.field()? {
        f(field, value)?;
    }
    Some(())
}

impl ToModem {
    /// `None` if the bytes are not a message at all. A message of a kind
    /// this version does not know decodes as `Cmd::Unknown`, with its id.
    pub fn decode(bytes: &[u8]) -> Option<ToModem> {
        let mut id = 0u32;
        let mut cmd = Cmd::Unknown;
        fields(bytes, |field, v| {
            if field == 1 {
                id = v.num()? as u32;
                return Some(());
            }
            let Value::Bytes(sub) = v else { return Some(()) };
            cmd = match field {
                2 => {
                    let (mut version, mut client) = (0, String::new());
                    fields(sub, |f, v| {
                        match f {
                            1 => version = v.num()? as u32,
                            2 => client = v.text()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    Cmd::Hello { version, client }
                }
                3 => {
                    let (mut my_call, mut key_lead_ms, mut link_timeout_s) = (String::new(), 0, 0);
                    fields(sub, |f, v| {
                        match f {
                            1 => my_call = v.text()?,
                            2 => key_lead_ms = v.num()? as u32,
                            3 => link_timeout_s = v.num()? as u32,
                            _ => {}
                        }
                        Some(())
                    })?;
                    Cmd::Configure { my_call, key_lead_ms, link_timeout_s }
                }
                4 => {
                    let mut enabled = false;
                    fields(sub, |f, v| {
                        if f == 1 {
                            enabled = v.num()? != 0;
                        }
                        Some(())
                    })?;
                    Cmd::Listen { enabled }
                }
                5 => {
                    let (mut to, mut tries) = (String::new(), 0);
                    fields(sub, |f, v| {
                        match f {
                            1 => to = v.text()?,
                            2 => tries = v.num()? as u32,
                            _ => {}
                        }
                        Some(())
                    })?;
                    Cmd::Connect { to, tries }
                }
                6 => {
                    let mut payload = Vec::new();
                    fields(sub, |f, v| {
                        if f == 1 {
                            payload = v.bytes()?.to_vec();
                        }
                        Some(())
                    })?;
                    Cmd::Data(payload)
                }
                7 => fields(sub, |_, _| Some(())).map(|_| Cmd::Disconnect)?,
                8 => fields(sub, |_, _| Some(())).map(|_| Cmd::Abort)?,
                9 => fields(sub, |_, _| Some(())).map(|_| Cmd::Identify)?,
                _ => Cmd::Unknown,
            };
            Some(())
        })?;
        Some(ToModem { id, cmd })
    }
}

impl FromModem {
    /// For hosts written against this code, and for its tests. `None` if the
    /// bytes are not a message this version knows.
    pub fn decode(bytes: &[u8]) -> Option<FromModem> {
        let mut out = None;
        fields(bytes, |field, v| {
            let Value::Bytes(sub) = v else { return Some(()) };
            out = Some(match field {
                1 => {
                    let (mut version, mut modem, mut max_payload, mut queue_limit) = (0, String::new(), 0, 0);
                    fields(sub, |f, v| {
                        match f {
                            1 => version = v.num()? as u32,
                            2 => modem = v.text()?,
                            3 => max_payload = v.num()? as u32,
                            4 => queue_limit = v.num()? as u32,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Welcome { version, modem, max_payload, queue_limit }
                }
                2 => {
                    let (mut id, mut error, mut detail) = (0, Error::Ok, String::new());
                    fields(sub, |f, v| {
                        match f {
                            1 => id = v.num()? as u32,
                            2 => {
                                error = match v.num()? {
                                    0 => Error::Ok,
                                    1 => Error::WrongState,
                                    2 => Error::BadArgument,
                                    3 => Error::QueueFull,
                                    4 => Error::Unsupported,
                                    _ => return None,
                                }
                            }
                            3 => detail = v.text()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Result { id, error, detail }
                }
                3 => {
                    let (mut state, mut peer, mut listening) = (State::Idle, String::new(), false);
                    fields(sub, |f, v| {
                        match f {
                            1 => {
                                state = match v.num()? {
                                    0 => State::Idle,
                                    1 => State::Calling,
                                    2 => State::Connected,
                                    3 => State::Closing,
                                    _ => return None,
                                }
                            }
                            2 => peer = v.text()?,
                            3 => listening = v.num()? != 0,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Status { state, peer, listening }
                }
                4 => {
                    let (mut peer, mut incoming) = (String::new(), false);
                    fields(sub, |f, v| {
                        match f {
                            1 => peer = v.text()?,
                            2 => incoming = v.num()? != 0,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Connected { peer, incoming }
                }
                5 => {
                    let mut payload = Vec::new();
                    fields(sub, |f, v| {
                        if f == 1 {
                            payload = v.bytes()?.to_vec();
                        }
                        Some(())
                    })?;
                    FromModem::Data(payload)
                }
                6 => {
                    let (mut accepted, mut delivered) = (0, 0);
                    fields(sub, |f, v| {
                        match f {
                            1 => accepted = v.num()?,
                            2 => delivered = v.num()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Progress { accepted, delivered }
                }
                7 => {
                    let (mut peer, mut reason) = (String::new(), Reason::ClosedByHost);
                    let (mut delivered, mut lost, mut received) = (0, 0, 0);
                    fields(sub, |f, v| {
                        match f {
                            1 => peer = v.text()?,
                            2 => {
                                reason = match v.num()? {
                                    0 => Reason::ClosedByHost,
                                    1 => Reason::ClosedByPeer,
                                    2 => Reason::TimedOut,
                                    3 => Reason::NoAnswer,
                                    4 => Reason::Aborted,
                                    _ => return None,
                                }
                            }
                            3 => delivered = v.num()?,
                            4 => lost = v.num()?,
                            5 => received = v.num()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Disconnected { peer, reason, delivered, lost, received }
                }
                8 => {
                    let mut on = false;
                    fields(sub, |f, v| {
                        if f == 1 {
                            on = v.num()? != 0;
                        }
                        Some(())
                    })?;
                    FromModem::Transmit { on }
                }
                9 => {
                    let (mut snr_db, mut level, mut send_rate, mut receive_rate) = (0.0, 0, 0.0, 0.0);
                    fields(sub, |f, v| {
                        match f {
                            1 => snr_db = v.float()?,
                            2 => level = v.num()? as u32,
                            3 => send_rate = v.float()?,
                            4 => receive_rate = v.float()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Link { snr_db, level, send_rate, receive_rate }
                }
                10 => {
                    let (mut from, mut to, mut snr_db) = (String::new(), String::new(), 0.0);
                    fields(sub, |f, v| {
                        match f {
                            1 => from = v.text()?,
                            2 => to = v.text()?,
                            3 => snr_db = v.float()?,
                            _ => {}
                        }
                        Some(())
                    })?;
                    FromModem::Heard { from, to, snr_db }
                }
                _ => return None,
            });
            Some(())
        })?;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("host_vectors.rs");

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    /// Every message, written by the standard Protocol Buffers library for
    /// Python (see host-example/vectors.py): this code must write the same
    /// bytes and read them back to the same message.
    #[test]
    fn agrees_with_the_standard_library_byte_for_byte() {
        let to = to_modem_vectors();
        assert!(to.len() >= 20);
        for (want, msg) in &to {
            assert_eq!(&msg.encode(), &hex(want), "writing {msg:?}");
            assert_eq!(ToModem::decode(&hex(want)).as_ref(), Some(msg), "reading {want}");
        }
        let from = from_modem_vectors();
        assert!(from.len() >= 25);
        for (want, msg) in &from {
            assert_eq!(&msg.encode(), &hex(want), "writing {msg:?}");
            assert_eq!(FromModem::decode(&hex(want)).as_ref(), Some(msg), "reading {want}");
        }
    }

    #[test]
    fn the_example_in_the_document() {
        let m = ToModem { id: 7, cmd: Cmd::Connect { to: "K7BBB".into(), tries: 5 } };
        assert_eq!(framed(&m.encode()), hex("d752000d08072a090a054b3742424210 05".replace(' ', "").as_str()));
    }

    #[test]
    fn what_a_newer_host_might_send_is_skipped() {
        // Connect with an added field 15 (a number), an added field 16 (text)
        // inside, and an added top-level field 30: written by the Python library.
        let m = ToModem::decode(&hex(NEWER_CONNECT)).unwrap();
        assert_eq!(m, ToModem { id: 9, cmd: Cmd::Connect { to: "K7BBB".into(), tries: 2 } });
        // A request of a kind not yet invented keeps its id, so it can be refused.
        let m = ToModem::decode(&hex(NEWER_KIND)).unwrap();
        assert_eq!(m, ToModem { id: 10, cmd: Cmd::Unknown });
    }

    #[test]
    fn rubbish_is_refused_not_misread() {
        for bad in ["ff", "0a", "2a05", "2a030a054b", "08ffffffffffffffffffff01", "0b", "2a020aff", "1205120380ff41"] {
            assert_eq!(ToModem::decode(&hex(bad)), None, "{bad}");
        }
        // Cut short anywhere, a message is refused or is a shorter valid
        // message; it never panics.
        for (want, _) in to_modem_vectors() {
            let b = hex(want);
            for n in 0..b.len() {
                let _ = ToModem::decode(&b[..n]);
            }
        }
    }
}
