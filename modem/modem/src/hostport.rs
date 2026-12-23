//! The host port: one host program at a time controls the station over one
//! TCP connection (docs/host-interface.md).
//!
//! Three threads touch a connection. One accepts and reads, handing whole
//! messages to the audio loop. The audio loop decides everything, and hands
//! what it has to say to a third, which writes. The audio loop therefore
//! never waits on the host, and the order in which it says things is the
//! order in which the host reads them.

use crate::host::{self, Cmd, Error, FromModem, Reason, State, ToModem};
use ratchet_core::frame::normalize_call;
use ratchet_core::link::{self, Event, Station};
use ratchet_core::FS;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;

/// Largest `Data` payload accepted from the host, in bytes.
pub const MAX_PAYLOAD: usize = 2048;
/// Bytes held for the other station that it has not yet acknowledged.
pub const QUEUE_LIMIT: usize = 16384;
/// Time between `Transmit{on}` and the first audio unless the host says otherwise.
pub const KEY_LEAD_MS: u32 = 50;
const KEY_LEAD_MAX_MS: u32 = 1000;
/// A host this far behind in reading is taken to have stopped.
const UNREAD_LIMIT: usize = 4 << 20;

enum In {
    Opened(TcpStream),
    Message(Vec<u8>),
    /// The stream ended, or what arrived was not a message.
    Closed(&'static str),
}

struct Conn {
    out: Sender<Vec<u8>>,
    stream: TcpStream,
    unread: Arc<AtomicUsize>,
    greeted: bool,
}

pub struct HostPort {
    events: Receiver<In>,
    busy: Arc<AtomicBool>,
    conn: Option<Conn>,
    name: String,
    verbose: bool,
    // What the host was last told, so that it is told only of changes.
    status: Option<(State, String, bool)>,
    progress: (u64, u64),
    keyed: bool,
    in_session: bool,
    /// The station is still leaving a session of the host before this one.
    stale: bool,
    /// The modem keys the transmitter itself and needs at least this lead.
    pub min_key_lead_ms: u32,
    /// (seconds, bytes sent, bytes received) once a second, for the rates.
    history: VecDeque<(f64, u64, u64)>,
}

fn read_messages(mut stream: TcpStream, to: &Sender<In>) -> &'static str {
    loop {
        let mut prefix = [0u8; 4];
        if stream.read_exact(&mut prefix).is_err() {
            return "the host closed the connection";
        }
        if prefix[..2] != host::MAGIC {
            return "the host sent something that is not a message";
        }
        let len = u16::from_be_bytes([prefix[2], prefix[3]]) as usize;
        if len > host::MAX_MESSAGE {
            return "the host sent a message longer than allowed";
        }
        let mut body = vec![0u8; len];
        if stream.read_exact(&mut body).is_err() {
            return "the host closed the connection";
        }
        if to.send(In::Message(body)).is_err() {
            return "";
        }
    }
}

impl HostPort {
    pub fn open(port: u16, verbose: bool) -> std::io::Result<HostPort> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let (tx, events) = channel();
        let busy = Arc::new(AtomicBool::new(false));
        let taken = busy.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // One host at a time: a second is refused by closing at once.
                if taken.swap(true, Ordering::SeqCst) {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                let _ = stream.set_nodelay(true);
                let (Ok(for_writing), Ok(for_reading)) = (stream.try_clone(), stream.try_clone()) else {
                    taken.store(false, Ordering::SeqCst);
                    continue;
                };
                if tx.send(In::Opened(for_writing)).is_err() {
                    return;
                }
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let why = read_messages(for_reading, &tx);
                    let _ = tx.send(In::Closed(why));
                });
            }
        });
        Ok(HostPort {
            events,
            busy,
            conn: None,
            name: format!("ratchet-modem {}", env!("CARGO_PKG_VERSION")),
            verbose,
            status: None,
            progress: (0, 0),
            keyed: false,
            in_session: false,
            stale: false,
            min_key_lead_ms: 0,
            history: VecDeque::new(),
        })
    }

    fn say(&self, m: FromModem) {
        if let Some(c) = &self.conn {
            let bytes = host::framed(&m.encode());
            c.unread.fetch_add(bytes.len(), Ordering::SeqCst);
            let _ = c.out.send(bytes);
        }
    }

    fn result(&self, id: u32, error: Error, detail: &str) {
        self.say(FromModem::Result { id, error, detail: detail.into() });
    }

    fn note(&self, text: &str) {
        if self.verbose {
            eprintln!("host: {text}");
        }
    }

    /// Ends the connection. The station stops what it was doing for the
    /// host: nobody is left to answer for it.
    fn drop_host(&mut self, st: &mut Station, why: &str) {
        if let Some(c) = self.conn.take() {
            // The writer has been handed everything; let it finish first.
            drop(c.out);
            let _ = c.stream.shutdown(Shutdown::Read);
            self.note(&format!("{why}; host gone"));
            st.abort();
            st.set_listening(false);
        }
        self.status = None;
    }

    /// Before each block of audio: takes what the host has sent and acts on it.
    pub fn before(&mut self, st: &mut Station) {
        loop {
            match self.events.try_recv() {
                Ok(In::Opened(stream)) => {
                    let (out, rx) = channel::<Vec<u8>>();
                    let unread = Arc::new(AtomicUsize::new(0));
                    let (mut w, count, busy) = (stream.try_clone().ok(), unread.clone(), self.busy.clone());
                    std::thread::spawn(move || {
                        for bytes in rx {
                            let ok = w.as_mut().is_some_and(|w| w.write_all(&bytes).is_ok());
                            count.fetch_sub(bytes.len(), Ordering::SeqCst);
                            if !ok {
                                break;
                            }
                        }
                        if let Some(w) = w {
                            let _ = w.shutdown(Shutdown::Both);
                        }
                        // Only now may another host connect.
                        busy.store(false, Ordering::SeqCst);
                    });
                    self.conn = Some(Conn { out, stream, unread, greeted: false });
                    self.note("a host connected");
                }
                Ok(In::Message(bytes)) => self.message(st, &bytes),
                Ok(In::Closed(why)) => self.drop_host(st, why),
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        if self.conn.as_ref().is_some_and(|c| c.unread.load(Ordering::SeqCst) > UNREAD_LIMIT) {
            self.drop_host(st, "the host stopped reading");
        }
    }

    fn message(&mut self, st: &mut Station, bytes: &[u8]) {
        let Some(greeted) = self.conn.as_ref().map(|c| c.greeted) else { return };
        let Some(ToModem { id, cmd }) = ToModem::decode(bytes) else {
            return self.drop_host(st, "the host sent something that is not a message");
        };
        if !greeted {
            // Rule 6: the first message is Hello, or the connection is closed.
            let Cmd::Hello { version, client } = cmd else {
                return self.drop_host(st, "the host's first message was not Hello");
            };
            if version == 0 {
                self.result(id, Error::BadArgument, "Hello must state a version, 1 or more");
                return self.drop_host(st, "the host stated no version");
            }
            self.note(&format!("hello from {client:?}, version {version}"));
            self.say(FromModem::Welcome {
                version: version.min(host::VERSION),
                modem: self.name.clone(),
                max_payload: MAX_PAYLOAD as u32,
                queue_limit: QUEUE_LIMIT as u32,
            });
            self.result(id, Error::Ok, "");
            if let Some(c) = &mut self.conn {
                c.greeted = true;
            }
            st.set_key_lead(KEY_LEAD_MS.max(self.min_key_lead_ms) as u64 * FS as u64 / 1000);
            st.set_link_timeout(120);
            // A host arriving finds an idle station, and is told so.
            self.status = None;
            self.in_session = false;
            self.stale = st.state() != link::State::Idle;
            self.report_status(st);
            return;
        }
        let state = st.state();
        let idle = state == link::State::Idle;
        let (error, detail): (Error, &str) = match cmd {
            Cmd::Hello { .. } => (Error::WrongState, "Hello was already said"),
            Cmd::Configure { my_call, key_lead_ms, link_timeout_s } => {
                let call = if my_call.is_empty() { Some(String::new()) } else { normalize_call(&my_call) };
                if !idle {
                    (Error::WrongState, "settings can be changed only when idle")
                } else if call.is_none() {
                    (Error::BadArgument, "a call sign is 3 to 10 characters from A-Z, 0-9, / and -")
                } else if key_lead_ms > KEY_LEAD_MAX_MS {
                    (Error::BadArgument, "key_lead_ms is at most 1000")
                } else if link_timeout_s != 0 && !(10..=3600).contains(&link_timeout_s) {
                    (Error::BadArgument, "link_timeout_s is 10 to 3600")
                } else {
                    if let Some(call) = call.filter(|c| !c.is_empty()) {
                        st.set_my_call(&call);
                    }
                    if key_lead_ms != 0 {
                        st.set_key_lead(key_lead_ms.max(self.min_key_lead_ms) as u64 * FS as u64 / 1000);
                    }
                    if link_timeout_s != 0 {
                        st.set_link_timeout(link_timeout_s);
                    }
                    (Error::Ok, "")
                }
            }
            Cmd::Listen { enabled } => {
                if enabled && st.my_call().is_empty() {
                    (Error::WrongState, "set my_call with Configure first")
                } else {
                    st.set_listening(enabled);
                    (Error::Ok, "")
                }
            }
            Cmd::Connect { to, tries } => match normalize_call(&to) {
                _ if !idle => (Error::WrongState, "a session is open or being set up"),
                _ if st.my_call().is_empty() => (Error::WrongState, "set my_call with Configure first"),
                None => (Error::BadArgument, "a call sign is 3 to 10 characters from A-Z, 0-9, / and -"),
                Some(to) if to == st.my_call() => (Error::BadArgument, "that is this station"),
                Some(_) if tries > 100 => (Error::BadArgument, "tries is at most 100"),
                Some(to) => {
                    st.call(&to, tries);
                    (Error::Ok, "")
                }
            },
            Cmd::Data(payload) => {
                if state != link::State::Connected {
                    (Error::WrongState, if state == link::State::Closing { "the session is closing" } else { "no session is open" })
                } else if payload.len() > MAX_PAYLOAD {
                    (Error::BadArgument, "the payload is longer than max_payload")
                } else if st.queued() + payload.len() > QUEUE_LIMIT {
                    (Error::QueueFull, "try again after the next Progress")
                } else {
                    st.push_data(&payload);
                    (Error::Ok, "")
                }
            }
            Cmd::Disconnect => match state {
                link::State::Connected => {
                    st.close_input();
                    (Error::Ok, "")
                }
                link::State::Closing => (Error::Ok, "already closing"),
                link::State::Calling => (Error::WrongState, "no session is open yet; Abort cancels a call"),
                link::State::Idle => (Error::WrongState, "no session is open"),
            },
            Cmd::Abort => {
                if st.abort() {
                    (Error::Ok, "")
                } else {
                    (Error::WrongState, "there is nothing to abort")
                }
            }
            Cmd::Identify => {
                if st.identify() {
                    (Error::Ok, "")
                } else {
                    (Error::WrongState, "no session is open")
                }
            }
            Cmd::Unknown => (Error::Unsupported, "this modem does not know that request"),
        };
        // Rule 1: the answer goes out before anything the request causes.
        self.result(id, error, detail);
    }

    fn report_status(&mut self, st: &Station) {
        let state = match st.state() {
            link::State::Idle => State::Idle,
            link::State::Calling => State::Calling,
            link::State::Connected => State::Connected,
            link::State::Closing => State::Closing,
        };
        let peer = if state == State::Idle { String::new() } else { st.peer().to_string() };
        let now = (state, peer, st.listening());
        if self.status.as_ref() != Some(&now) {
            self.say(FromModem::Status { state: now.0, peer: now.1.clone(), listening: now.2 });
            self.status = Some(now);
        }
    }

    fn report_progress(&mut self, st: &Station) {
        let now = st.progress();
        if self.in_session && now != self.progress {
            self.progress = now;
            self.say(FromModem::Progress { accepted: now.0, delivered: now.1 });
        }
    }

    fn report_data(&mut self, st: &mut Station) {
        let data = st.take_data();
        if !self.in_session {
            return; // nobody to give it to: no session this host knows of
        }
        for part in data.chunks(MAX_PAYLOAD) {
            self.say(FromModem::Data(part.to_vec()));
        }
    }

    /// After each block of audio: tells the host what happened in it.
    pub fn after(&mut self, st: &mut Station) {
        let greeted = self.conn.as_ref().is_some_and(|c| c.greeted);
        if !greeted {
            // Nobody to tell. Keep nothing for later.
            st.take_events();
            st.take_data();
            st.take_heard();
            st.take_link();
            st.take_summary();
            return;
        }
        // Keying comes first: it is the one message with a deadline.
        let on = st.transmission().is_some();
        if on != self.keyed {
            self.keyed = on;
            self.say(FromModem::Transmit { on });
        }
        for (from, to, snr_db) in st.take_heard() {
            self.say(FromModem::Heard { from, to, snr_db });
        }
        for event in st.take_events() {
            match event {
                Event::Connected(peer) => {
                    // Rule 2: before any of the session's data.
                    self.in_session = true;
                    self.progress = (0, 0);
                    self.history.clear();
                    self.say(FromModem::Connected { peer, incoming: st.incoming() });
                }
                Event::Disconnected(..) if self.stale => {
                    // The end of a session this host never saw begin: it is
                    // told through Status only.
                    self.stale = false;
                    st.take_summary();
                }
                Event::Disconnected(peer, why) => {
                    // Rule 2: after the last of the session's data.
                    self.report_data(st);
                    self.report_progress(st);
                    let s = st.take_summary().unwrap_or_default();
                    let reason = match why {
                        "closed by the other station" => Reason::ClosedByPeer,
                        "link timed out" => Reason::TimedOut,
                        "aborted" => Reason::Aborted,
                        _ => Reason::ClosedByHost,
                    };
                    self.in_session = false;
                    self.say(FromModem::Disconnected { peer, reason, delivered: s.delivered, lost: s.lost, received: s.received });
                }
                Event::CallFailed(peer) => {
                    st.take_summary();
                    self.say(FromModem::Disconnected { peer, reason: Reason::NoAnswer, delivered: 0, lost: 0, received: 0 });
                }
            }
        }
        self.report_data(st);
        self.report_progress(st);
        if let Some((snr_db, level)) = st.take_link() {
            if self.in_session {
                let (send_rate, receive_rate) = self.rates(st);
                self.say(FromModem::Link { snr_db, level: level as u32, send_rate, receive_rate });
            }
        }
        self.report_status(st);
        let t = st.seconds();
        if self.in_session && self.history.back().map_or(true, |h| t - h.0 >= 1.0) {
            self.history.push_back((t, st.progress().1, st.stats.received));
            while self.history.front().is_some_and(|h| t - h.0 > 60.0) {
                self.history.pop_front();
            }
        }
    }

    /// Bytes per second in each direction over the last minute of the session.
    fn rates(&self, st: &Station) -> (f32, f32) {
        let Some(&(t0, sent0, received0)) = self.history.front() else { return (0.0, 0.0) };
        let dt = st.seconds() - t0;
        if dt < 1.0 {
            return (0.0, 0.0);
        }
        (
            (st.progress().1.saturating_sub(sent0) as f64 / dt) as f32,
            (st.stats.received.saturating_sub(received0) as f64 / dt) as f32,
        )
    }
}
