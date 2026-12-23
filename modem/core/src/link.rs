//! One station of the link.
//!
//! A `Station` is driven by audio alone: give it the samples it heard and it
//! returns the samples to transmit. All timing is counted in samples, so the
//! same code runs against a sound card or, faster than real time, against the
//! channel simulator.
//!
//! The link is half duplex and stop-and-wait. The sending station transmits a
//! data frame and listens for an acknowledgement. The receiving station
//! listens for a data frame, decodes it, and answers.
//!
//! When the stations are given call signs, a session is opened and closed
//! with control frames: the sender calls, the receiver accepts, and at the
//! end each tells the other it is leaving. Those frames carry both call
//! signs in plain text, which is also how the stations identify themselves.

use crate::ack::{self, ACK_LEN};
use crate::fec::{encode, send_order, viterbi, TAIL};
use crate::frame::{self, Frame, Header, Kind, Mode, CONTROL_INFO, LEVELS, MAX_TX};
use crate::ofdm::{payload_bits, Ofdm, HDR_INFO, HDR_SYMS, SYM};
use crate::sync::{chirp, Detector, CHIRP_LEN, DETECT};
use crate::FS;
use std::collections::VecDeque;

/// Silence between hearing the end of a transmission and answering it (0.2 s).
pub const GAP: u64 = 1600;
/// How long the sender waits for an acknowledgement to begin (1.5 s).
pub const ACK_TIMEOUT: u64 = 12_000;
/// A calling station gives up after this many unanswered calls (about 30 s).
pub const CALL_TRIES: u32 = 10;
/// A station sends its goodbye at most this many times.
pub const DISCONNECT_TRIES: u32 = 3;
/// A connected station that hears nothing from the other for this long gives up (120 s).
pub const LINK_TIMEOUT: u64 = 120 * FS as u64;
/// A connected sender with nothing to send shows it is alive this often (30 s).
pub const KEEPALIVE: u64 = 30 * FS as u64;
/// A connected sender identifies at least this often (9 minutes).
pub const ID_INTERVAL: u64 = 540 * FS as u64;
/// After the first sample over threshold, the detector takes the strongest
/// correlation within this many samples as the start of the chirp.
const PEAK_SEARCH: u64 = 48;
const SCAN_STEP: u64 = 2;
/// After a preamble that led to no readable header, the search resumes this far
/// past where that preamble seemed to start (20 ms).
const RESCAN: u64 = 160;
/// Receiver's learned margin: the step up after a failure, in dB, and its limits.
const MARGIN_UP: f32 = 1.0;
const MARGIN_MIN: f32 = -8.0;
const MARGIN_MAX: f32 = 12.0;
/// Old rule (Policy::Fixed): the step down after a quick success.
const BACKOFF_DOWN: f32 = 0.25;

/// How the receiver sets its safety margin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Policy {
    /// The configured margin, raised only by packets that fail three times.
    Fixed,
    /// Start at the configured margin and steer it so that a set fraction of
    /// first transmissions fail: 15% in discard mode and with Chase combining,
    /// 35% with incremental redundancy. For channels where the measured SNR
    /// misleads, such as a reverberant room. On fading channels a well-chosen
    /// fixed margin does better.
    Auto,
    /// As `Auto` with a chosen `target`; each failed repeat adds `deep` dB.
    Loop { target: f32, deep: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Send,
    Recv,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub role: Role,
    /// Sender only: how repeats are sent. The receiver follows the frame header.
    pub mode: Mode,
    /// Receiver only: dB added to a level's threshold when choosing the next level.
    pub margin_db: f32,
    /// Sender only: level of the first packet.
    pub start_level: usize,
    /// Receiver only: how the margin is adjusted.
    pub policy: Policy,
    /// Call signs. None: no session is set up, the sender simply starts, and
    /// the receiver answers anything it hears (bench and simulation).
    pub calls: Option<Calls>,
}

/// The call signs of a session, as `frame::normalize_call` returns them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calls {
    /// This station.
    pub my: String,
    /// Sender: the station to call. Receiver: unused.
    pub to: String,
}

/// Something that happened to the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A session with this station is open.
    Connected(String),
    /// The session with this station is over, and why.
    Disconnected(String, &'static str),
    /// Nobody answered the call to this station.
    CallFailed(String),
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    /// Data transmissions sent (sender) or identified (receiver).
    pub transmissions: u64,
    /// Packets delivered.
    pub packets: u64,
    /// Packets that needed more than one transmission.
    pub repeated: u64,
    /// Sender: acknowledgements that never arrived. Receiver: headers that failed.
    pub missed: u64,
    /// User bytes delivered.
    pub bytes: u64,
}

struct TxPacket {
    data: Vec<u8>,
    level: usize,
    pkt: u8,
    txn: usize,
    last: bool,
    code: Vec<u8>,
    order: Vec<u32>,
}

struct RxPacket {
    level: usize,
    pkt: u8,
    soft: Vec<f32>,
    order: Vec<u32>,
}

enum SendState {
    /// Transmit a control frame at `at`.
    Control { at: u64, kind: Kind, attempt: u32 },
    /// A control frame is on the air until `end`.
    ControlOut { end: u64, kind: Kind, attempt: u32 },
    /// Listening for the answer to a control frame.
    WaitReply { deadline: u64, kind: Kind, attempt: u32 },
    /// An answer's preamble was found; its symbols begin at `start`.
    Reply { start: u64, deadline: u64, kind: Kind, attempt: u32 },
    Idle { at: u64 },
    Sending { end: u64 },
    WaitAck { deadline: u64 },
    AckTones { start: u64 },
    Done,
}

enum RecvState {
    Listen,
    Header { start: u64 },
    Payload { start: u64, hdr: Header },
    Answering { until: u64 },
}

pub struct Station {
    cfg: Config,
    ofdm: Ofdm,
    up: Detector,
    down: Detector,
    // Received audio: rx[i] is absolute sample rx_base + i; `now` is one past the newest.
    rx: Vec<f32>,
    rx_base: u64,
    now: u64,
    // The one waveform waiting to be, or being, transmitted.
    tx_wave: Vec<f32>,
    tx_start: u64,
    // Chirp search position and the best candidate so far (first hit, best position, best value).
    scan: u64,
    cand: Option<(u64, u64, f32)>,
    // Sender.
    send: SendState,
    queue: VecDeque<u8>,
    eof: bool,
    offset: u32,
    pkt: Option<TxPacket>,
    next_pkt: u8,
    level: usize,
    // Receiver.
    recv: RecvState,
    cur: Option<RxPacket>,
    delivered_pkt: Option<u8>,
    expected: u32,
    margin: f32,
    backoff_db: f32,
    out: Vec<u8>,
    ended: bool,
    // Session.
    connected: bool,
    peer: String,
    closing: Option<&'static str>,
    last_heard: u64,
    last_sent: u64,
    last_id: u64,
    events: Vec<Event>,
    log: Vec<String>,
    pub stats: Stats,
}

impl Station {
    pub fn new(cfg: Config) -> Station {
        let level = cfg.start_level.min(LEVELS.len() - 1);
        let margin = cfg.margin_db;
        let cfg_calls = cfg.calls.is_some();
        Station {
            margin,
            cfg,
            ofdm: Ofdm::new(),
            up: Detector::new(true),
            down: Detector::new(false),
            rx: Vec::new(),
            rx_base: 0,
            now: 0,
            tx_wave: Vec::new(),
            tx_start: 0,
            scan: 0,
            cand: None,
            send: if cfg_calls {
                SendState::Control { at: 0, kind: Kind::Connect, attempt: 0 }
            } else {
                SendState::Idle { at: 0 }
            },
            connected: false,
            peer: String::new(),
            closing: None,
            last_heard: 0,
            last_sent: 0,
            last_id: 0,
            events: Vec::new(),
            queue: VecDeque::new(),
            eof: false,
            offset: 0,
            pkt: None,
            next_pkt: 0,
            level,
            recv: RecvState::Listen,
            cur: None,
            delivered_pkt: None,
            expected: 0,
            backoff_db: 0.0,
            out: Vec::new(),
            ended: false,
            log: Vec::new(),
            stats: Stats::default(),
        }
    }

    /// Sender: queue bytes for delivery to the other station.
    pub fn push_data(&mut self, data: &[u8]) {
        self.queue.extend(data.iter().copied());
    }

    /// Sender: no more bytes will be queued. The transfer ends once all are delivered.
    pub fn close_input(&mut self) {
        self.eof = true;
    }

    /// Receiver: bytes delivered since the last call, in order, without gaps or repeats.
    pub fn take_data(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    /// Session events since the last call.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// A session is open.
    pub fn connected(&self) -> bool {
        self.connected
    }

    /// Lines describing what happened since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Sender: every byte was delivered and acknowledged, and with call signs
    /// the session is closed (or the call failed). Receiver: the final packet
    /// arrived, or with call signs the session is closed (the receiver keeps
    /// answering in case its reply was lost).
    pub fn finished(&self) -> bool {
        match self.cfg.role {
            Role::Send => matches!(self.send, SendState::Done),
            Role::Recv => self.ended,
        }
    }

    /// Seconds of audio processed so far.
    pub fn seconds(&self) -> f64 {
        self.now as f64 / FS as f64
    }

    /// Feeds received samples and fills `tx` with the samples to transmit next.
    /// Both slices must have the same length.
    pub fn process(&mut self, rx: &[f32], tx: &mut [f32]) {
        self.rx.extend_from_slice(rx);
        self.now += rx.len() as u64;
        match self.cfg.role {
            Role::Send => self.step_send(),
            Role::Recv => self.step_recv(),
        }
        for (i, v) in tx.iter_mut().enumerate() {
            let t = self.now + i as u64;
            *v = if t >= self.tx_start && ((t - self.tx_start) as usize) < self.tx_wave.len() {
                self.tx_wave[(t - self.tx_start) as usize]
            } else {
                0.0
            };
        }
        // Forget audio nothing will look at again.
        if self.rx.len() > 20 * FS && self.scan > self.rx_base + (10 * FS) as u64 {
            let keep_from = match (&self.send, &self.recv) {
                (SendState::AckTones { start }, _) | (SendState::Reply { start, .. }, _) => {
                    (*start).min(self.scan)
                }
                (_, RecvState::Header { start }) | (_, RecvState::Payload { start, .. }) => {
                    (*start).min(self.scan)
                }
                _ => self.scan,
            }
            .min(self.now); // the search may be parked in the future, after our own reply
            let cut = (keep_from - self.rx_base) as usize;
            self.rx.drain(..cut);
            self.rx_base = keep_from;
        }
    }

    fn slice(&self, start: u64, len: usize) -> &[f32] {
        let a = (start - self.rx_base) as usize;
        &self.rx[a..a + len]
    }

    fn note(&mut self, text: String) {
        self.log.push(format!("{:8.2}s  {}", self.seconds(), text));
    }

    /// Looks for a chirp starting no later than `limit`. Returns its first sample.
    /// Returns None while undecided; `self.scan` shows how far the search has come.
    fn find_chirp(&mut self, up: bool, limit: u64) -> Option<u64> {
        while self.scan + CHIRP_LEN as u64 <= self.now {
            if let Some((first, pos, _)) = self.cand {
                if self.scan > first + PEAK_SEARCH {
                    self.cand = None;
                    return Some(pos);
                }
            } else if self.scan > limit {
                return None;
            }
            let x = self.slice(self.scan, CHIRP_LEN);
            let rho = if up { self.up.rho(x) } else { self.down.rho(x) };
            if rho > DETECT {
                match &mut self.cand {
                    Some((_, pos, best)) if rho > *best => {
                        *pos = self.scan;
                        *best = rho;
                    }
                    None => self.cand = Some((self.scan, self.scan, rho)),
                    _ => {}
                }
            }
            self.scan += SCAN_STEP;
        }
        None
    }

    // ----------------------------------------------------------- session

    fn my_call(&self) -> String {
        self.cfg.calls.as_ref().map(|c| c.my.clone()).unwrap_or_default()
    }

    /// The waveform of a control frame: preamble, header, and the call signs
    /// spread over the same 31 symbols.
    fn control_wave(&mut self, kind: Kind, to: &str, from: &str) -> Vec<f32> {
        let code = encode(&frame::build_control(kind, to, from));
        let order = send_order(CONTROL_INFO + TAIL);
        let bits: Vec<u8> = (0..payload_bits(HDR_SYMS, 2))
            .map(|i| code[order[i % order.len()] as usize])
            .collect();
        let mut wave = chirp(true);
        wave.extend(self.ofdm.modulate(
            &encode(&frame::control_header_bits(kind)),
            &bits,
            HDR_SYMS,
            2,
        ));
        wave
    }

    /// Decodes the call signs of a control frame whose symbols begin at `start`.
    fn read_control(&mut self, start: u64, kind: Kind) -> Option<(String, String)> {
        let a = (start - self.rx_base) as usize;
        let soft = self.ofdm.demodulate(&self.rx[a..a + HDR_SYMS * SYM], HDR_SYMS, 2);
        let order = send_order(CONTROL_INFO + TAIL);
        let mut sum = vec![0f32; order.len()];
        for (i, v) in soft.payload.iter().enumerate() {
            sum[order[i % order.len()] as usize] += v;
        }
        let bits = viterbi(&sum, CONTROL_INFO + TAIL);
        frame::parse_control(&bits[..CONTROL_INFO], kind)
    }

    fn hang_up(&mut self, reason: &'static str) {
        if self.connected {
            self.connected = false;
            self.events.push(Event::Disconnected(self.peer.clone(), reason));
            self.note(format!("session with {} over: {}", self.peer, reason));
        }
    }

    /// Sender: what follows a control frame, given the answer if there was one.
    /// `at` is when the next transmission may start.
    fn control_done(&mut self, kind: Kind, attempt: u32, reply: Option<(Kind, String, String)>, at: u64) {
        let my = self.my_call();
        let to = self.cfg.calls.as_ref().map(|c| c.to.clone()).unwrap_or_default();
        let from_peer = |r: &Option<(Kind, String, String)>, k: Kind| {
            matches!(r, Some((rk, _, rf)) if *rk == k && *rf == to)
        };
        match kind {
            Kind::Connect | Kind::Accept => {
                if matches!(&reply, Some((Kind::Accept, rt, rf)) if *rt == my && *rf == to) {
                    self.connected = true;
                    self.peer = to.clone();
                    self.last_heard = self.now;
                    self.events.push(Event::Connected(to.clone()));
                    self.note(format!("connected to {to}"));
                    self.send = SendState::Idle { at };
                } else if attempt + 1 < CALL_TRIES {
                    self.send = SendState::Control { at, kind: Kind::Connect, attempt: attempt + 1 };
                } else {
                    self.events.push(Event::CallFailed(to.clone()));
                    self.note(format!("no answer from {to}"));
                    self.send = SendState::Done;
                }
            }
            Kind::Id => {
                if from_peer(&reply, Kind::Id) {
                    self.last_heard = self.now;
                }
                self.send = SendState::Idle { at };
            }
            Kind::Disconnect => {
                if from_peer(&reply, Kind::Disconnect) || attempt + 1 >= DISCONNECT_TRIES {
                    let reason = self.closing.unwrap_or("closed");
                    self.hang_up(reason);
                    self.send = SendState::Done;
                } else {
                    self.send = SendState::Control { at, kind, attempt: attempt + 1 };
                }
            }
        }
    }

    // ------------------------------------------------------------ sender

    fn step_send(&mut self) {
        loop {
            match self.send {
                SendState::Control { at, kind, attempt } => {
                    if self.now < at {
                        return;
                    }
                    let (my, to) = {
                        let c = self.cfg.calls.as_ref().unwrap();
                        (c.my.clone(), c.to.clone())
                    };
                    let wave = self.control_wave(kind, if kind == Kind::Id { "" } else { &to }, &my);
                    self.note(match kind {
                        Kind::Connect => format!("call  {to} de {my} (attempt {})", attempt + 1),
                        Kind::Disconnect => format!("bye   {to} de {my}"),
                        _ => format!("id    de {my}"),
                    });
                    self.tx_start = self.now.max(at);
                    let end = self.tx_start + wave.len() as u64;
                    self.tx_wave = wave;
                    self.last_sent = end;
                    self.last_id = end;
                    self.send = SendState::ControlOut { end, kind, attempt };
                }
                SendState::ControlOut { end, kind, attempt } => {
                    if self.now < end {
                        return;
                    }
                    self.scan = end;
                    self.cand = None;
                    self.send = SendState::WaitReply { deadline: end + ACK_TIMEOUT, kind, attempt };
                }
                SendState::WaitReply { deadline, kind, attempt } => {
                    match self.find_chirp(true, deadline) {
                        Some(c) => {
                            self.send = SendState::Reply {
                                start: c + CHIRP_LEN as u64,
                                deadline,
                                kind,
                                attempt,
                            }
                        }
                        None if self.scan > deadline && self.cand.is_none() => {
                            let at = self.now + GAP;
                            self.control_done(kind, attempt, None, at);
                        }
                        None => return,
                    }
                }
                SendState::Reply { start, deadline, kind, attempt } => {
                    let len = HDR_SYMS * SYM;
                    if self.now < start + len as u64 {
                        return;
                    }
                    let soft = self.ofdm.header(self.slice(start, len));
                    let bits = viterbi(&soft, HDR_INFO + TAIL);
                    let reply = match frame::parse_frame(&bits[..HDR_INFO]) {
                        Some(Frame::Control(k)) => self.read_control(start, k).map(|(t, f)| (k, t, f)),
                        _ => None,
                    };
                    match reply {
                        Some(r) => {
                            let at = start + len as u64 + GAP;
                            self.scan = start + len as u64;
                            self.control_done(kind, attempt, Some(r), at);
                        }
                        None => {
                            // Not an answer: look again from just past this preamble.
                            self.scan = start - CHIRP_LEN as u64 + RESCAN;
                            self.cand = None;
                            self.send = SendState::WaitReply { deadline, kind, attempt };
                        }
                    }
                }
                SendState::Idle { at } => {
                    if self.now < at {
                        return;
                    }
                    if self.cfg.calls.is_some() {
                        if self.closing.is_none() && self.now > self.last_heard + LINK_TIMEOUT {
                            self.closing = Some("link timed out");
                        }
                        if let Some(reason) = self.closing {
                            // After a timeout nobody is expected to answer: say goodbye once.
                            let attempt = if reason == "closed" { 0 } else { DISCONNECT_TRIES - 1 };
                            self.send = SendState::Control { at, kind: Kind::Disconnect, attempt };
                            continue;
                        }
                        let idle = self.pkt.is_none() && self.queue.is_empty() && !self.eof;
                        if self.now > self.last_id + ID_INTERVAL
                            || (idle && self.now > self.last_sent + KEEPALIVE)
                        {
                            self.send = SendState::Control { at, kind: Kind::Id, attempt: 0 };
                            continue;
                        }
                    }
                    if !self.prepare() {
                        return;
                    }
                    let p = self.pkt.as_ref().unwrap();
                    let hdr = Header {
                        level: p.level,
                        pkt: p.pkt,
                        txn: p.txn,
                        last: p.last,
                        mode: self.cfg.mode,
                    };
                    let bps = LEVELS[p.level].bps;
                    let nsym = frame::nsym_for(self.cfg.mode, p.txn);
                    let start = frame::start_for(self.cfg.mode, p.txn, bps);
                    let bits: Vec<u8> = (0..payload_bits(nsym, bps))
                        .map(|i| p.code[p.order[(start + i) % p.order.len()] as usize])
                        .collect();
                    let mut wave = chirp(true);
                    wave.extend(
                        self.ofdm
                            .modulate(&encode(&hdr.to_bits()), &bits, nsym, bps),
                    );
                    self.note(format!(
                        "send  packet {:2} level {:2} transmission {} ({} symbols, {} bytes{})",
                        hdr.pkt,
                        hdr.level,
                        hdr.txn,
                        nsym,
                        p.data.len(),
                        if hdr.last { ", last" } else { "" }
                    ));
                    self.stats.transmissions += 1;
                    self.tx_start = self.now.max(at);
                    let end = self.tx_start + wave.len() as u64;
                    self.tx_wave = wave;
                    self.last_sent = end;
                    self.send = SendState::Sending { end };
                }
                SendState::Sending { end } => {
                    if self.now < end {
                        return;
                    }
                    self.scan = end;
                    self.cand = None;
                    self.send = SendState::WaitAck {
                        deadline: end + ACK_TIMEOUT,
                    };
                }
                SendState::WaitAck { deadline } => match self.find_chirp(false, deadline) {
                    Some(c) => {
                        self.send = SendState::AckTones {
                            start: c + CHIRP_LEN as u64,
                        }
                    }
                    None if self.scan > deadline && self.cand.is_none() => {
                        self.stats.missed += 1;
                        self.note("no acknowledgement heard".into());
                        self.answer(None);
                        if !matches!(self.send, SendState::Done) {
                            self.send = SendState::Idle { at: self.now + GAP };
                        }
                    }
                    None => return,
                },
                SendState::AckTones { start } => {
                    let len = ack::TONE_SYMS * SYM;
                    if self.now < start + len as u64 {
                        return;
                    }
                    let msg = ack::decode(self.slice(start, len));
                    if msg.is_none() {
                        self.stats.missed += 1;
                        self.note("acknowledgement unreadable".into());
                    }
                    self.answer(msg);
                    if !matches!(self.send, SendState::Done) {
                        self.send = SendState::Idle {
                            at: start + len as u64 + GAP,
                        };
                    }
                }
                SendState::Done => return,
            }
        }
    }

    /// Makes sure there is a packet to transmit. Returns false when there is nothing to do yet.
    fn prepare(&mut self) -> bool {
        if self.pkt.is_some() {
            return true;
        }
        if self.queue.is_empty() && !self.eof {
            return false;
        }
        let n = frame::capacity(self.level).min(self.queue.len());
        let data: Vec<u8> = self.queue.drain(..n).collect();
        let last = self.eof && self.queue.is_empty();
        let pkt = self.next_pkt;
        self.next_pkt = (self.next_pkt + 1) & 63;
        let code = encode(&frame::build_info(&data, self.offset, self.level, pkt));
        let order = send_order(frame::info_bits(self.level) + TAIL);
        self.pkt = Some(TxPacket {
            data,
            level: self.level,
            pkt,
            txn: 0,
            last,
            code,
            order,
        });
        true
    }

    /// Acts on the acknowledgement for the packet in flight (None: nothing usable heard).
    fn answer(&mut self, msg: Option<u8>) {
        let accepted = msg.is_some_and(|m| m & 16 != 0);
        let asked = msg.map(|m| ((m & 15) as usize).min(LEVELS.len() - 1));
        if msg.is_some() {
            self.last_heard = self.now;
        }
        let p = self.pkt.as_mut().unwrap();
        if accepted {
            self.stats.packets += 1;
            self.stats.bytes += p.data.len() as u64;
            self.stats.repeated += (p.txn > 0) as u64;
            self.offset += p.data.len() as u32;
            let last = p.last;
            self.level = asked.unwrap();
            self.pkt = None;
            if last {
                if self.cfg.calls.is_some() {
                    self.closing = Some("closed"); // the session is closed from Idle
                } else {
                    self.send = SendState::Done;
                }
            }
            return;
        }
        p.txn += 1;
        if self.cfg.mode == Mode::Discard && asked.is_some_and(|a| a != p.level) {
            // Nothing is kept from a failed frame in this mode, so nothing ties
            // the repeat to the old level: send the bytes again as a new packet
            // at the level the receiver now asks for.
            let p = self.pkt.take().unwrap();
            for b in p.data.iter().rev() {
                self.queue.push_front(*b);
            }
            self.level = asked.unwrap();
            return;
        }
        if p.txn >= MAX_TX {
            // Give up on this packet: put its bytes back and start again lower down.
            let p = self.pkt.take().unwrap();
            for b in p.data.iter().rev() {
                self.queue.push_front(*b);
            }
            self.level = asked.unwrap_or(p.level).min(p.level.saturating_sub(1));
            self.note(format!(
                "packet {} abandoned after {} transmissions",
                p.pkt, MAX_TX
            ));
        }
    }

    // ---------------------------------------------------------- receiver

    fn step_recv(&mut self) {
        loop {
            match self.recv {
                RecvState::Listen => match self.find_chirp(true, u64::MAX) {
                    Some(c) => {
                        self.recv = RecvState::Header {
                            start: c + CHIRP_LEN as u64,
                        }
                    }
                    None => {
                        if self.connected && self.now > self.last_heard + LINK_TIMEOUT {
                            // Nothing for too long: say goodbye once and stop.
                            let (peer, my) = (self.peer.clone(), self.my_call());
                            self.tx_wave = self.control_wave(Kind::Disconnect, &peer, &my);
                            self.tx_start = self.now;
                            let until = self.now + self.tx_wave.len() as u64;
                            self.hang_up("link timed out");
                            self.ended = true;
                            self.scan = until;
                            self.cand = None;
                            self.recv = RecvState::Answering { until };
                            continue;
                        }
                        return;
                    }
                },
                RecvState::Header { start } => {
                    let len = HDR_SYMS * SYM;
                    if self.now < start + len as u64 {
                        return;
                    }
                    let soft = self.ofdm.header(self.slice(start, len));
                    let bits = viterbi(&soft, HDR_INFO + TAIL);
                    match frame::parse_frame(&bits[..HDR_INFO]) {
                        Some(Frame::Data(hdr)) => {
                            if self.cfg.calls.is_some() && !self.connected {
                                // Not ours to answer.
                                self.note("data frame heard while not connected".into());
                                self.scan = start + len as u64;
                                self.recv = RecvState::Listen;
                            } else {
                                self.recv = RecvState::Payload { start, hdr };
                            }
                        }
                        Some(Frame::Control(kind)) => {
                            let heard = self.read_control(start, kind);
                            let reply = self.control_heard(kind, heard);
                            self.scan = start + len as u64;
                            self.recv = RecvState::Listen;
                            if let Some(wave) = reply {
                                self.tx_wave = wave;
                                self.tx_start = (start + len as u64 + GAP).max(self.now);
                                let until = self.tx_start + self.tx_wave.len() as u64;
                                self.scan = until;
                                self.cand = None;
                                self.recv = RecvState::Answering { until };
                            }
                        }
                        None => {
                            self.stats.missed += 1;
                            self.note("frame detected but header unreadable".into());
                            // Most likely a false alarm, and the real frame may
                            // start within the stretch just examined (a station
                            // sharing its loudspeaker and microphone with the
                            // other one hears the end of its own reply this
                            // way). So look again from just past the false start.
                            self.scan = start - CHIRP_LEN as u64 + RESCAN;
                            self.recv = RecvState::Listen;
                        }
                    }
                }
                RecvState::Payload { start, hdr } => {
                    let nsym = frame::nsym_for(hdr.mode, hdr.txn);
                    let len = nsym * SYM;
                    if self.now < start + len as u64 {
                        return;
                    }
                    let (accepted, snr, fresh) = self.receive(start, hdr, nsym);
                    let top = LEVELS.len() - 1;
                    let policy = match self.cfg.policy {
                        Policy::Auto => match hdr.mode {
                            Mode::Discard => Policy::Loop { target: 0.15, deep: 0.0 },
                            // A Chase repeat that fails is the sign of an echo, which
                            // repeats cannot cure, so it counts as well.
                            Mode::Chase => Policy::Loop { target: 0.15, deep: 1.0 },
                            Mode::Ir => Policy::Loop { target: 0.35, deep: 0.0 },
                        },
                        p => p,
                    };
                    match policy {
                        Policy::Auto => unreachable!(),
                        Policy::Fixed => {
                            if !accepted && hdr.txn >= 2 {
                                self.backoff_db = (self.backoff_db + MARGIN_UP).min(10.0);
                            } else if accepted && hdr.txn <= 1 {
                                self.backoff_db = (self.backoff_db - BACKOFF_DOWN).max(0.0);
                            }
                        }
                        Policy::Loop { target, deep } => {
                            if fresh && hdr.txn == 0 {
                                if !accepted && hdr.level > 0 {
                                    self.margin += MARGIN_UP;
                                } else if accepted && hdr.level < top {
                                    self.margin -= MARGIN_UP * target / (1.0 - target);
                                }
                            } else if fresh && !accepted {
                                self.margin += deep;
                            }
                            self.margin = self.margin.clamp(MARGIN_MIN, MARGIN_MAX);
                        }
                    }
                    let level = frame::select(snr, self.margin + self.backoff_db);
                    self.note(format!(
                        "recv  packet {:2} level {:2} transmission {}  SNR {:5.1} dB  {}  ask level {}",
                        hdr.pkt, hdr.level, hdr.txn, snr, if accepted { "ok    " } else { "failed" }, level
                    ));
                    self.tx_wave = ack::modulate(ack::message(accepted, level));
                    self.tx_start = (start + len as u64 + GAP).max(self.now);
                    let until = self.tx_start + ACK_LEN as u64;
                    self.scan = until;
                    self.cand = None;
                    self.recv = RecvState::Answering { until };
                }
                RecvState::Answering { until } => {
                    if self.now < until {
                        return;
                    }
                    self.recv = RecvState::Listen;
                }
            }
        }
    }

    /// Receiver: acts on a control frame and returns the answer to transmit, if any.
    fn control_heard(&mut self, kind: Kind, heard: Option<(String, String)>) -> Option<Vec<f32>> {
        let Some((to, from)) = heard else {
            self.note("control frame unreadable".into());
            return None;
        };
        let my = self.my_call();
        if self.cfg.calls.is_none() {
            self.note(format!("heard {kind:?} from {from}"));
            return None;
        }
        match kind {
            Kind::Connect if to == my && (!self.connected || self.peer == from) => {
                if !self.connected {
                    // A new session: start the byte stream afresh.
                    self.cur = None;
                    self.delivered_pkt = None;
                    self.expected = 0;
                    self.ended = false;
                    self.connected = true;
                    self.peer = from.clone();
                    self.events.push(Event::Connected(from.clone()));
                    self.note(format!("connected to {from}"));
                }
                self.last_heard = self.now;
                Some(self.control_wave(Kind::Accept, &from, &my))
            }
            Kind::Id if self.connected && from == self.peer => {
                self.last_heard = self.now;
                Some(self.control_wave(Kind::Id, "", &my))
            }
            // Also answered after the session is over, in case our goodbye was lost.
            Kind::Disconnect if to == my && from == self.peer => {
                self.hang_up("closed by the other station");
                self.ended = true;
                Some(self.control_wave(Kind::Disconnect, &from, &my))
            }
            _ => {
                self.note(format!("heard {kind:?} from {from}{}", if to.is_empty() { String::new() } else { format!(" to {to}") }));
                None
            }
        }
    }

    /// Demodulates one transmission, adds it to what is already held for the
    /// packet, and tries to decode. Returns (accepted, SNR estimate).
    fn receive(&mut self, start: u64, hdr: Header, nsym: usize) -> (bool, f32, bool) {
        self.stats.transmissions += 1;
        let bps = LEVELS[hdr.level].bps;
        let a = (start - self.rx_base) as usize;
        let soft = self.ofdm.demodulate(&self.rx[a..a + nsym * SYM], nsym, bps);
        self.last_heard = self.now;
        if self.delivered_pkt == Some(hdr.pkt) {
            return (true, soft.snr_db, false); // our earlier acknowledgement was lost
        }
        let k = frame::info_bits(hdr.level);
        if !matches!(&self.cur, Some(c) if c.pkt == hdr.pkt && c.level == hdr.level) {
            self.cur = Some(RxPacket {
                level: hdr.level,
                pkt: hdr.pkt,
                soft: vec![0.0; 3 * (k + TAIL)],
                order: send_order(k + TAIL),
            });
        }
        let cur = self.cur.as_mut().unwrap();
        if hdr.mode == Mode::Discard {
            cur.soft.iter_mut().for_each(|v| *v = 0.0);
        }
        let first = frame::start_for(hdr.mode, hdr.txn, bps);
        for (i, v) in soft.payload.iter().enumerate() {
            cur.soft[cur.order[(first + i) % cur.order.len()] as usize] += v;
        }
        let bits = viterbi(&cur.soft, k + TAIL);
        let Some((offset, data)) = frame::parse_info(&bits[..k], cur.level, cur.pkt) else {
            return (false, soft.snr_db, true);
        };
        // Deliver only bytes not delivered before, so a packet the sender rebuilt
        // after losing our acknowledgement cannot duplicate data.
        if offset <= self.expected && offset as usize + data.len() >= self.expected as usize {
            let fresh = &data[(self.expected - offset) as usize..];
            self.out.extend_from_slice(fresh);
            self.expected += fresh.len() as u32;
            self.stats.bytes += fresh.len() as u64;
            self.stats.packets += 1;
            self.stats.repeated += (hdr.txn > 0) as u64;
            self.ended |= hdr.last && self.cfg.calls.is_none();
        }
        self.delivered_pkt = Some(hdr.pkt);
        self.cur = None;
        (true, soft.snr_db, true)
    }
}
