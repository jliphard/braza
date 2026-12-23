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
//! with control frames: one station calls, the other accepts, and at the
//! end each tells the other it is leaving. Those frames carry both call
//! signs in plain text, which is also how the stations identify themselves.
//!
//! Inside a session data flows both ways, one direction at a time. Exactly
//! one station has the turn. It sends while it has data, and marks its last
//! packet "over"; once that packet is accepted the turn belongs to the other
//! station. A station with the turn and nothing to send listens, and now and
//! then offers the turn with an identification frame, which the other may
//! answer with data.

use crate::ack::{self, ACK_LEN};
use crate::fec::{encode, send_order, viterbi, TAIL};
use crate::frame::{self, Frame, Header, Kind, Mode, CONTROL_INFO, LEVELS, MAX_TX};
use crate::ofdm::{payload_bits, Ofdm, HDR_INFO, HDR_SYMS, OFFSET_LEAD, SAMPLES_PER_HZ, SYM};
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
/// A station with the turn and nothing to send first offers the turn after
/// this long (1.5 s). The wait doubles after each offer that is not taken.
pub const OFFER_FIRST: u64 = 3 * FS as u64 / 2;
/// The longest wait between offers (30 s). Offers also show the link is alive.
pub const OFFER_MAX: u64 = 30 * FS as u64;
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
/// Samples waited beyond the end of a transmission before reading it: a
/// frequency offset moves where its preamble is found, and the true start
/// may be this much later.
const SLACK: u64 = 128;
/// Per-level learning: dB added to a level for a failure its SNR does not
/// explain, taken back for a success, and faded per transmission received.
const PENALTY_UP: f32 = 1.0;
const PENALTY_DOWN: f32 = 0.2;
const PENALTY_FADE: f32 = 0.02;
const PENALTY_MAX: f32 = 12.0;
/// A failure is unexplained if the SNR was this far above the level's threshold.
const PENALTY_SLACK: f32 = 1.5;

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

/// How a session ended, in bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Bytes from this station that the other confirmed having.
    pub delivered: u64,
    /// Bytes taken from the host that were never confirmed.
    pub lost: u64,
    /// Bytes received from the other station.
    pub received: u64,
}

/// What a station is doing, as a host program sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Calling,
    Connected,
    Closing,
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
    /// User bytes delivered, in both directions together.
    pub bytes: u64,
    /// Of those, bytes this station sent and the other acknowledged.
    pub sent: u64,
    /// Of those, bytes this station received and handed to its host.
    pub received: u64,
}

struct TxPacket {
    data: Vec<u8>,
    level: usize,
    pkt: u8,
    txn: usize,
    /// The header's last bit: the end of the transfer or, in a session, of the turn.
    last: bool,
    /// The packet that ends this station's byte stream.
    fin: bool,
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
    /// In a session, while waiting for an acknowledgement, a frame's preamble
    /// was found where the acknowledgement should be; its symbols begin at `start`.
    Instead { start: u64, deadline: u64, counted: bool },
    Idle { at: u64 },
    Sending { end: u64 },
    /// Listening for the acknowledgement. `counted`: the transmission has
    /// already been written off as unanswered, and this is the extra spell of
    /// listening a station in a session adds before it repeats.
    WaitAck { deadline: u64, counted: bool },
    AckTones { start: u64, counted: bool, deadline: u64 },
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
    /// Extra margin learned for each level, in dB (see `set_level_learning`).
    level_penalty: [f32; LEVELS.len()],
    /// How far above its true frequency the other station was last heard, in
    /// Hz, and how many samples late the transmission being read starts.
    cfo: f32,
    late: i64,
    learn_levels: bool,
    out: Vec<u8>,
    ended: bool,
    // Session.
    /// Which of the two machines is running: sending (true) or listening.
    sending: bool,
    /// This station has the turn.
    turn: bool,
    /// The earliest moment a station that has just gained the turn may transmit.
    free_at: u64,
    /// When a station with the turn and nothing to send next offers it, and
    /// the wait that led there.
    offer_at: u64,
    offer_wait: u64,
    /// The level this station last asked the other to use.
    asked: usize,
    /// The session is over, or the call failed.
    gone: bool,
    both: Option<(u64, u64, f32, bool)>,
    dice: crate::rng::Rng,
    broken: bool,
    /// We said "over" and may have been answered with data instead of an acknowledgement.
    implied: bool,
    /// Bytes acknowledged packet by packet but not yet covered by a count from
    /// the other station, and the stream offset of the first of them.
    unconfirmed: VecDeque<u8>,
    confirmed: u32,
    /// Counts asked for before closing.
    checks: u32,
    // Set while running, by a host program.
    listening: bool,
    id_due: bool,
    call_tries: u32,
    link_timeout: u64,
    key_lead: u64,
    /// Bytes taken from the host in this session.
    pushed: u64,
    /// The other station called us.
    incoming: bool,
    summary: Option<Summary>,
    heard: Vec<(String, String, f32)>,
    link: Option<(f32, usize)>,
    /// How long a station without the turn waits in silence before taking it.
    silence: u64,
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
        let cfg_send = cfg.role == Role::Send;
        // Seeded from the call sign, so that two stations draw different numbers.
        let dice = crate::rng::Rng::new(cfg.calls.as_ref().map_or(0, |c| {
            c.my.bytes().fold(0x5EED_u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64))
        }));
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
            sending: cfg_send,
            turn: false,
            free_at: 0,
            offer_at: 0,
            offer_wait: OFFER_FIRST,
            asked: level,
            gone: false,
            both: None,
            dice,
            broken: false,
            implied: false,
            unconfirmed: VecDeque::new(),
            confirmed: 0,
            checks: 0,
            listening: true,
            id_due: false,
            call_tries: CALL_TRIES,
            link_timeout: LINK_TIMEOUT,
            key_lead: 0,
            pushed: 0,
            incoming: false,
            summary: None,
            heard: Vec::new(),
            link: None,
            silence: OFFER_MAX + 15 * FS as u64,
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
            level_penalty: [0.0; LEVELS.len()],
            cfo: 0.0,
            late: 0,
            learn_levels: false,
            out: Vec::new(),
            ended: false,
            log: Vec::new(),
            stats: Stats::default(),
        }
    }

    /// Queue bytes for delivery to the other station. Without call signs only
    /// the sender may; in a session either station may, at any time.
    pub fn push_data(&mut self, data: &[u8]) {
        self.pushed += data.len() as u64;
        self.queue.extend(data.iter().copied());
    }

    /// No more bytes will be queued. Without call signs the transfer ends once
    /// all are delivered; in a session the station then closes the session.
    pub fn close_input(&mut self) {
        self.eof = true;
    }

    /// Receiver: bytes delivered since the last call, in order, without gaps or repeats.
    pub fn take_data(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    // ---- Control while running, for a host program. A station used this way
    // is created with `Role::Recv` and call signs, and stays alive from one
    // session to the next.

    /// Sets this station's call sign. Returns false, and changes nothing, in
    /// a session or while calling.
    pub fn set_my_call(&mut self, my: &str) -> bool {
        if self.connected || self.calling() {
            return false;
        }
        if let Some(c) = &mut self.cfg.calls {
            c.my = my.to_string();
        }
        true
    }

    /// Receiver: learn an extra margin for each speed level from its own
    /// failures, on top of the margin for all. Off unless asked for.
    pub fn set_level_learning(&mut self, on: bool) {
        self.learn_levels = on;
    }

    /// Whether to answer calls addressed to this station.
    pub fn set_listening(&mut self, on: bool) {
        self.listening = on;
    }

    pub fn listening(&self) -> bool {
        self.listening
    }

    /// Seconds without hearing the other station before a session is given up.
    pub fn set_link_timeout(&mut self, seconds: u32) {
        self.link_timeout = seconds.max(10) as u64 * FS as u64;
    }

    /// Samples between deciding to transmit and the first sample, so that
    /// whoever keys the transmitter can be told in time.
    pub fn set_key_lead(&mut self, samples: u64) {
        self.key_lead = samples;
    }

    /// Calls a station. Returns false if a session is open or being set up.
    pub fn call(&mut self, to: &str, tries: u32) -> bool {
        if self.connected || self.calling() || self.my_call().is_empty() {
            return false;
        }
        if let Some(c) = &mut self.cfg.calls {
            c.to = to.to_string();
        }
        self.queue.clear();
        self.new_session();
        self.peer = to.to_string();
        self.call_tries = if tries == 0 { CALL_TRIES } else { tries };
        self.cand = None;
        self.both = None;
        self.sending = true;
        self.send = SendState::Control { at: self.now, kind: Kind::Connect, attempt: 0 };
        true
    }

    /// Leaves at once: a call in progress is dropped, and a session ends with
    /// one goodbye and whatever was not delivered lost. Returns false if
    /// there was nothing to leave.
    pub fn abort(&mut self) -> bool {
        if self.calling() {
            let to = self.peer.clone();
            self.note(format!("call to {to} dropped"));
            self.events.push(Event::Disconnected(to, "aborted"));
            self.summary = Some(Summary::default());
            self.gone = true;
            self.send = SendState::Idle { at: self.now };
            self.listen();
            return true;
        }
        if !self.connected {
            return false;
        }
        self.queue.clear();
        self.pkt = None;
        self.closing = Some("aborted");
        self.cand = None;
        self.both = None;
        self.sending = true;
        // If the other station is about to acknowledge, let it finish first.
        let at = match self.send {
            SendState::WaitAck { .. } | SendState::AckTones { .. } => self.now + ACK_TIMEOUT,
            _ => self.now,
        };
        // The goodbye goes out once; no answer is waited for beyond the usual.
        self.send = SendState::Control { at, kind: Kind::Disconnect, attempt: DISCONNECT_TRIES - 1 };
        true
    }

    /// Identifies at the next opportunity in the session. Returns false with no session.
    pub fn identify(&mut self) -> bool {
        if !self.connected {
            return false;
        }
        self.id_due = true;
        self.offer_at = self.now;
        true
    }

    pub fn state(&self) -> State {
        if self.connected {
            if self.closing.is_some() || self.eof {
                State::Closing
            } else {
                State::Connected
            }
        } else if self.calling() {
            State::Calling
        } else {
            State::Idle
        }
    }

    /// The other station, while calling or in a session; the last one, otherwise.
    pub fn peer(&self) -> &str {
        &self.peer
    }

    /// In the current or last session, the other station called.
    pub fn incoming(&self) -> bool {
        self.incoming
    }

    /// Bytes waiting to be sent or in flight.
    pub fn queued(&self) -> usize {
        self.queue.len() + self.pkt.as_ref().map_or(0, |p| p.data.len())
    }

    /// In the current session: bytes taken from the host, and bytes of those
    /// the other station has acknowledged.
    pub fn progress(&self) -> (u64, u64) {
        (self.pushed, self.offset as u64)
    }

    /// How the last session ended, once, after its `Disconnected` or `CallFailed` event.
    pub fn take_summary(&mut self) -> Option<Summary> {
        self.summary.take()
    }

    /// Stations heard identifying since the last call: (from, to, SNR in dB).
    pub fn take_heard(&mut self) -> Vec<(String, String, f32)> {
        std::mem::take(&mut self.heard)
    }

    /// SNR and level of the last data transmission received, once.
    pub fn take_link(&mut self) -> Option<(f32, usize)> {
        self.link.take()
    }

    /// The transmission scheduled or under way: its first sample and the one
    /// after its last. Samples are counted as `now` counts them, and the
    /// block `process` has just written begins at sample `now`. `None` once
    /// the last sample has been written.
    pub fn transmission(&self) -> Option<(u64, u64)> {
        let end = self.tx_start + self.tx_wave.len() as u64;
        (!self.tx_wave.is_empty() && self.now < end).then_some((self.tx_start, end))
    }

    /// Samples processed so far.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// For tests: behaves as if an acknowledgement saying "accepted" had just
    /// been heard for the packet in flight, though none was sent. Returns
    /// false if the station is not waiting for an acknowledgement.
    #[doc(hidden)]
    pub fn hear_false_ack(&mut self) -> bool {
        if !(self.sending && self.pkt.is_some() && matches!(self.send, SendState::WaitAck { counted: false, .. })) {
            return false;
        }
        self.answer(Some(ack::message(true, self.level)));
        if self.sending {
            self.send = SendState::Idle { at: self.now + GAP + ACK_LEN as u64 };
        }
        true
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
        if self.cfg.calls.is_some() {
            // Not before the goodbye has gone out.
            return self.gone && self.now >= self.tx_start + self.tx_wave.len() as u64;
        }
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
        if self.cfg.calls.is_some() {
            // Run whichever machine is active, and the other at once if it hands over.
            loop {
                let was = self.sending;
                if was {
                    self.step_send();
                } else {
                    self.step_recv();
                }
                if self.sending == was {
                    break;
                }
            }
        } else {
            match self.cfg.role {
                Role::Send => self.step_send(),
                Role::Recv => self.step_recv(),
            }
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
                (SendState::AckTones { start, .. }, _)
                | (SendState::Reply { start, .. }, _)
                | (SendState::Instead { start, .. }, _)
                    if self.sending || self.cfg.calls.is_none() =>
                {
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

    /// Decodes the header of a transmission whose symbols begin at `start`.
    fn read_header(&mut self, start: u64) -> Option<Frame> {
        self.late = 0;
        self.ofdm.cfo_hz = 0.0;
        self.ofdm.fine = self.cfg.calls.is_some();
        if self.cfg.calls.is_some() {
            // Two radios are never tuned alike. Find by how much this
            // transmission is off, and where it therefore really starts.
            let lead = OFFSET_LEAD as u64;
            if start >= self.rx_base + lead {
                // In a session the other station's offset is already known
                // to within a little.
                let near = self.connected.then_some(self.cfo);
                let (hz, late) = self.ofdm.offset(self.slice(start - lead, HDR_SYMS * SYM + 2 * OFFSET_LEAD), near);
                if (start as i64 + late) as u64 + (HDR_SYMS * SYM) as u64 <= self.now {
                    self.ofdm.cfo_hz = hz;
                    self.late = late;
                }
            }
        }
        let begin = (start as i64 + self.late) as u64;
        let soft = self.ofdm.header(self.slice(begin, HDR_SYMS * SYM));
        // Digital silence decodes to sixteen zero bits, and their checksum is
        // zero too: a valid header for a packet that was never sent. A muted
        // sound device produces exactly this, so it is refused here.
        if soft.iter().all(|v| *v == 0.0) {
            return None;
        }
        let bits = viterbi(&soft, HDR_INFO + TAIL);
        let frame = frame::parse_frame(&bits[..HDR_INFO]);
        // The rest of this transmission is read from what the header settled on.
        self.ofdm.cfo_hz = self.ofdm.cfo_used();
        if frame.is_some() {
            self.cfo = self.ofdm.cfo_hz;
        }
        frame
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

    /// As `find_chirp`, for either kind of chirp at once. Returns (upward, first sample).
    fn find_either(&mut self, limit: u64) -> Option<(bool, u64)> {
        while self.scan + CHIRP_LEN as u64 <= self.now {
            if let Some((first, pos, _, up)) = self.both {
                if self.scan > first + PEAK_SEARCH {
                    self.both = None;
                    return Some((up, pos));
                }
            } else if self.scan > limit {
                return None;
            }
            let x = self.slice(self.scan, CHIRP_LEN);
            let (mut u, mut d) = (self.up.rho(x), self.down.rho(x));
            if u > DETECT || d > DETECT {
                // A chirp fills the window evenly. The first few milliseconds of
                // an upward chirp, alone at the end of an otherwise quiet window,
                // look like the end of a downward one (and the reverse), so a
                // window with nearly all its energy in one half is not a chirp.
                let half = CHIRP_LEN / 2;
                let e = |v: &[f32]| v.iter().map(|a| a * a).sum::<f32>();
                let (a, b) = (e(&x[..half]), e(&x[half..]));
                if a.min(b) < 0.1 * a.max(b) {
                    u = 0.0;
                    d = 0.0;
                }
            }
            match &mut self.both {
                Some((_, pos, best, up)) => {
                    let rho = if *up { u } else { d };
                    if rho > *best {
                        *pos = self.scan;
                        *best = rho;
                    }
                }
                None if d > DETECT && d >= u => self.both = Some((self.scan, self.scan, d, false)),
                None if u > DETECT => self.both = Some((self.scan, self.scan, u, true)),
                None => {}
            }
            self.scan += SCAN_STEP;
        }
        None
    }

    // ----------------------------------------------------------- session

    /// There are bytes to send, or a packet in flight.
    fn has_data(&self) -> bool {
        self.pkt.is_some() || !self.queue.is_empty()
    }

    /// The input is closed and everything has been delivered: time to close the session.
    fn wants_to_close(&self) -> bool {
        self.eof && !self.has_data()
    }

    /// Takes the turn: this station sends next, no earlier than `at`.
    fn take_turn(&mut self, at: u64) {
        self.turn = true;
        self.free_at = at;
        self.offer_wait = OFFER_FIRST;
        self.offer_at = at + OFFER_FIRST;
        // The other station's last request is old news; what we hear of it
        // now is the better guide.
        self.level = self.level.min(self.asked);
    }

    /// Gives up the turn and listens.
    fn yield_turn(&mut self) {
        self.turn = false;
        self.listen();
    }

    /// Hands over to the listening machine, from wherever the search has reached.
    fn listen(&mut self) {
        self.sending = false;
        self.cand = None;
        self.both = None;
        self.recv = RecvState::Listen;
    }

    /// This station's call sign; empty without one.
    pub fn my_call(&self) -> String {
        self.cfg.calls.as_ref().map(|c| c.my.clone()).unwrap_or_default()
    }

    /// The station a control frame of this kind is about: the one being called,
    /// or else the one this station is, or was last, in a session with.
    fn other_call(&self, kind: Kind) -> String {
        match (kind, &self.cfg.calls) {
            (Kind::Connect, Some(c)) => c.to.clone(),
            _ => self.peer.clone(),
        }
    }

    /// The waveform of a control frame: preamble, header, and the call signs
    /// spread over the same 31 symbols.
    fn control_wave(&mut self, kind: Kind, to: &str, from: &str) -> Vec<f32> {
        let code = encode(&frame::build_control(kind, to, from, self.expected));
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
    fn read_control(&mut self, start: u64, kind: Kind) -> Option<(String, String, u32)> {
        let a = (start as i64 + self.late - self.rx_base as i64) as usize;
        let soft = self.ofdm.demodulate(&self.rx[a..a + HDR_SYMS * SYM], HDR_SYMS, 2);
        let order = send_order(CONTROL_INFO + TAIL);
        let mut sum = vec![0f32; order.len()];
        for (i, v) in soft.payload.iter().enumerate() {
            sum[order[i % order.len()] as usize] += v;
        }
        let bits = viterbi(&sum, CONTROL_INFO + TAIL);
        let parsed = frame::parse_control(&bits[..CONTROL_INFO], kind);
        if let Some((to, from, _)) = &parsed {
            self.heard.push((from.clone(), to.clone(), soft.snr_db));
        }
        parsed
    }

    /// Clears everything that belongs to one session.
    fn new_session(&mut self) {
        self.cur = None;
        self.delivered_pkt = None;
        self.expected = 0;
        self.ended = false;
        self.gone = false;
        self.turn = false;
        self.offset = 0;
        self.confirmed = 0;
        self.unconfirmed.clear();
        self.next_pkt = 0;
        self.pkt = None;
        self.closing = None;
        self.eof = false;
        self.implied = false;
        self.incoming = false;
        self.pushed = self.queue.len() as u64;
        self.level = self.cfg.start_level.min(LEVELS.len() - 1);
        self.offer_wait = OFFER_FIRST;
        self.last_heard = self.now;
    }

    /// When a transmission wanted at `at` may start: not before the
    /// transmitter has had time to be keyed.
    fn key_at(&self, at: u64) -> u64 {
        at.max(self.now + self.key_lead)
    }

    fn calling(&self) -> bool {
        self.sending
            && !self.connected
            && matches!(
                self.send,
                SendState::Control { kind: Kind::Connect, .. }
                    | SendState::ControlOut { kind: Kind::Connect, .. }
                    | SendState::WaitReply { kind: Kind::Connect, .. }
                    | SendState::Reply { kind: Kind::Connect, .. }
            )
    }

    /// The other station reports having `count` of our bytes. An
    /// acknowledgement is a few tones with no checksum, and once in a long
    /// while one is heard that was never sent. The count is carried under a
    /// CRC-32, so it is the truth: if it is behind what we believe was
    /// delivered, the bytes in between go out again.
    fn confirm(&mut self, count: u32) {
        if let Some(p) = &self.pkt {
            if count == self.offset + p.data.len() as u32 {
                // It has the packet we are still repeating: our acknowledgement was lost.
                self.answer(Some(ack::message(true, self.level)));
            }
        }
        if count < self.confirmed || count > self.offset {
            return; // older than what we already know, or nonsense
        }
        self.unconfirmed.drain(..(count - self.confirmed) as usize);
        self.confirmed = count;
        self.checks = 0;
        if count == self.offset {
            return;
        }
        self.note(format!(
            "the other station has {count} of our bytes, not {}: sending the rest again",
            self.offset
        ));
        if let Some(p) = self.pkt.take() {
            for b in p.data.iter().rev() {
                self.queue.push_front(*b);
            }
        }
        while let Some(b) = self.unconfirmed.pop_back() {
            self.queue.push_front(b);
        }
        self.offset = count;
        if self.closing == Some("closed") {
            self.closing = None; // not yet: there is data again
        }
    }

    fn hang_up(&mut self, reason: &'static str) {
        if self.connected {
            self.connected = false;
            self.turn = false;
            self.gone = true;
            // The counts with a checksum behind them are the ones to report.
            let delivered = self.confirmed as u64;
            self.summary = Some(Summary {
                delivered,
                lost: self.pushed.saturating_sub(delivered),
                received: self.expected as u64,
            });
            // Whatever was still waiting to be sent belongs to this session only.
            self.pkt = None;
            self.queue.clear();
            self.unconfirmed.clear();
            self.eof = false;
            self.events.push(Event::Disconnected(self.peer.clone(), reason));
            self.note(format!("session with {} over: {}", self.peer, reason));
        }
    }

    /// Sender: what follows a control frame, given the answer if there was one.
    /// `at` is when the next transmission may start.
    fn control_done(&mut self, kind: Kind, attempt: u32, reply: Option<(Kind, String, String, u32)>, at: u64) {
        // Whatever kind of frame the other station answered with, it says how
        // many of our bytes it has.
        if let Some((_, _, rf, count)) = &reply {
            if self.connected && *rf == self.peer {
                if self.closing == Some("aborted") {
                    // Nothing more will be sent, so there is nothing to repair:
                    // the count is only what to report as delivered. It may
                    // include a packet whose acknowledgement we did not wait for.
                    if *count >= self.confirmed && *count as u64 <= self.pushed {
                        self.confirmed = *count;
                    }
                } else {
                    self.confirm(*count);
                }
            }
        }
        let reply = reply.map(|(k, t, f, _)| (k, t, f));
        let my = self.my_call();
        let to = self.other_call(kind);
        let from_peer = |r: &Option<(Kind, String, String)>, k: Kind| {
            matches!(r, Some((rk, _, rf)) if *rk == k && *rf == to)
        };
        match kind {
            Kind::Connect | Kind::Accept => {
                if matches!(&reply, Some((Kind::Accept, rt, rf)) if *rt == my && *rf == to) {
                    self.connected = true;
                    self.peer = to.clone();
                    self.last_heard = self.now;
                    self.gone = false;
                    self.events.push(Event::Connected(to.clone()));
                    self.note(format!("connected to {to}"));
                    // The caller has the first turn.
                    self.take_turn(at);
                    self.send = SendState::Idle { at };
                } else if attempt + 1 < self.call_tries {
                    self.send = SendState::Control { at, kind: Kind::Connect, attempt: attempt + 1 };
                } else {
                    self.events.push(Event::CallFailed(to.clone()));
                    self.note(format!("no answer from {to}"));
                    self.gone = true;
                    self.summary = Some(Summary::default());
                    if self.cfg.role == Role::Send {
                        self.send = SendState::Done;
                    } else {
                        self.send = SendState::Idle { at };
                        self.listen();
                    }
                }
            }
            Kind::Id => {
                if from_peer(&reply, Kind::Disconnect) {
                    // The other station is leaving: answer once and leave too.
                    self.last_heard = self.now;
                    self.closing = Some("closed by the other station");
                    self.send = SendState::Control { at, kind: Kind::Disconnect, attempt: DISCONNECT_TRIES - 1 };
                    return;
                }
                if from_peer(&reply, Kind::Id) {
                    self.last_heard = self.now;
                }
                // The offer was not taken: wait longer before the next.
                self.offer_wait = (self.offer_wait * 2).min(OFFER_MAX);
                self.send = SendState::Idle { at };
            }
            Kind::Disconnect => {
                if from_peer(&reply, Kind::Disconnect) || attempt + 1 >= DISCONNECT_TRIES {
                    let mut reason = self.closing.unwrap_or("closed");
                    if reason == "closed" && self.confirmed < self.offset {
                        // Nothing with a checksum ever said the last bytes arrived.
                        reason = "closed, delivery not confirmed";
                    }
                    self.hang_up(reason);
                    self.closing = None;
                    self.eof = false;
                    if self.cfg.role == Role::Send {
                        self.send = SendState::Done;
                    } else {
                        // A station that was called goes back to listening for calls.
                        self.send = SendState::Idle { at };
                        self.listen();
                    }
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
                    let (my, to) = (self.my_call(), self.other_call(kind));
                    let wave = self.control_wave(kind, if kind == Kind::Id { "" } else { &to }, &my);
                    self.note(match kind {
                        Kind::Connect => format!("call  {to} de {my} (attempt {})", attempt + 1),
                        Kind::Disconnect => format!("bye   {to} de {my}"),
                        _ => format!("id    de {my}"),
                    });
                    self.tx_start = self.key_at(at);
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
                    if self.now < start + len as u64 + SLACK {
                        return;
                    }
                    let parsed = self.read_header(start);
                    if let (Some(Frame::Data(hdr)), Kind::Id, true) = (parsed, kind, self.connected) {
                        // The offer was taken: the other station answers with data.
                        self.turn = false;
                        self.send = SendState::Idle { at: start };
                        self.listen();
                        self.recv = RecvState::Payload { start, hdr };
                        return;
                    }
                    let reply = match parsed {
                        Some(Frame::Control(k)) => self.read_control(start, k).map(|(t, f, c)| (k, t, f, c)),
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
                        if self.closing.is_none() && self.now > self.last_heard + self.link_timeout {
                            self.closing = Some("link timed out");
                        }
                        if self.closing == Some("closed") && self.confirmed < self.offset && self.checks < 3 {
                            // Before leaving, have the other station say how much
                            // it has. Its answer is under a checksum, where the
                            // acknowledgements were not.
                            self.checks += 1;
                            self.send = SendState::Control { at, kind: Kind::Id, attempt: 0 };
                            continue;
                        }
                        if let Some(reason) = self.closing {
                            // After a timeout nobody is expected to answer: say goodbye once.
                            let attempt = if reason == "closed" { 0 } else { DISCONNECT_TRIES - 1 };
                            self.send = SendState::Control { at, kind: Kind::Disconnect, attempt };
                            continue;
                        }
                        if self.wants_to_close() {
                            self.closing = Some("closed");
                            continue;
                        }
                        if self.id_due || self.now > self.last_id + ID_INTERVAL {
                            self.id_due = false;
                            self.send = SendState::Control { at, kind: Kind::Id, attempt: 0 };
                            continue;
                        }
                        if !self.has_data() {
                            // Nothing to send: keep the turn, listen, and offer it in a while.
                            self.offer_at = self.now.max(at) + self.offer_wait;
                            self.free_at = at;
                            self.listen();
                            return;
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
                    let bps = frame::spec(p.level).bps;
                    let nsym = frame::nsym_for(self.cfg.mode, p.txn, p.level);
                    let start = frame::start_for(self.cfg.mode, p.txn, p.level);
                    let bits: Vec<u8> = (0..payload_bits(nsym, bps))
                        .map(|i| p.code[p.order[(start + i) % p.order.len()] as usize])
                        .collect();
                    let mut wave = chirp(true);
                    // A Chase repeat carries the same bits, on other cells.
                    self.ofdm.arrangement = if self.cfg.mode == Mode::Chase { p.txn } else { 0 };
                    wave.extend(
                        self.ofdm
                            .modulate(&encode(&hdr.to_bits()), &bits, nsym, bps),
                    );
                    self.ofdm.arrangement = 0;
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
                    self.tx_start = self.key_at(at);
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
                    self.both = None;
                    self.send = SendState::WaitAck {
                        deadline: end + ACK_TIMEOUT,
                        counted: false,
                    };
                }
                SendState::WaitAck { deadline, counted } if self.cfg.calls.is_some() => {
                    match self.find_either(deadline) {
                        Some((false, c)) => {
                            self.send = SendState::AckTones { start: c + CHIRP_LEN as u64, counted, deadline }
                        }
                        Some((true, c)) => {
                            self.send = SendState::Instead { start: c + CHIRP_LEN as u64, deadline, counted }
                        }
                        None if self.scan > deadline && self.both.is_none() => {
                            if counted {
                                self.send = SendState::Idle { at: self.now };
                            } else {
                                self.stats.missed += 1;
                                self.note("no acknowledgement heard".into());
                                self.unanswered();
                            }
                        }
                        None => return,
                    }
                }
                SendState::Instead { start, deadline, counted } => {
                    let len = HDR_SYMS * SYM;
                    if self.now < start + len as u64 + SLACK {
                        return;
                    }
                    let parsed = self.read_header(start);
                    if parsed.is_none() {
                        self.scan = start - CHIRP_LEN as u64 + RESCAN;
                        self.both = None;
                        self.send = SendState::WaitAck { deadline, counted };
                        continue;
                    }
                    // The other station is transmitting where our answer should be.
                    let said_over = self.pkt.as_ref().is_some_and(|p| p.last);
                    match parsed {
                        Some(Frame::Data(hdr)) if self.delivered_pkt == Some(hdr.pkt) => {
                            // It repeats a packet we accepted: it missed our answer
                            // and has not heard us since. Answer again; ours waits.
                            self.note("the other station repeats: answering again".into());
                            if !counted && self.pkt.is_some() {
                                self.answer(None);
                            }
                        }
                        Some(Frame::Data(_)) if said_over => {
                            // We had said "over", and this looks like its data: if
                            // so, it accepted our packet and took the turn. A header
                            // alone is too little to go on; the packet's own
                            // checksum decides, once it has been received.
                            self.implied = true;
                        }
                        Some(Frame::Data(_)) => {
                            // It seems to believe it has the turn. Receive the
                            // packet; if it is real, the turn is given up then.
                            if !counted && self.pkt.is_some() {
                                self.answer(None);
                            }
                        }
                        _ => {
                            // A control frame: a goodbye, most likely.
                            if !counted && self.pkt.is_some() {
                                self.answer(None);
                            }
                        }
                    }
                    self.send = SendState::Idle { at: start };
                    self.listen();
                    self.recv = match parsed {
                        Some(Frame::Data(hdr)) => RecvState::Payload { start, hdr },
                        _ => RecvState::Header { start },
                    };
                    return;
                }
                SendState::WaitAck { deadline, .. } => match self.find_chirp(false, deadline) {
                    Some(c) => {
                        self.send = SendState::AckTones {
                            start: c + CHIRP_LEN as u64,
                            counted: false,
                            deadline,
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
                SendState::AckTones { start, counted, deadline } => {
                    let len = ack::TONE_SYMS * SYM;
                    if self.now < start + len as u64 + SLACK {
                        return;
                    }
                    let msg = if self.cfg.calls.is_some() {
                        // An acknowledgement's preamble sweeps downward, so an
                        // offset moves it the other way from a data frame's.
                        let late = -(self.cfo * SAMPLES_PER_HZ).round() as i64;
                        ack::decode_strict_at(self.slice((start as i64 + late) as u64, len), self.cfo)
                    } else {
                        ack::decode(self.slice(start, len))
                    };
                    self.scan = start + len as u64;
                    if self.cfg.calls.is_some() && (msg.is_none() || self.pkt.is_none()) {
                        // Perhaps not an acknowledgement at all: search again from
                        // just past this chirp, so a frame that follows is not missed.
                        self.scan = start - CHIRP_LEN as u64 + RESCAN;
                        self.both = None;
                        if counted {
                            // Still within the extra spell of listening: carry on
                            // with it. Transmitting now, on the strength of a
                            // chirp that led nowhere, could land on top of the
                            // very frame whose first milliseconds set it off.
                            self.send = SendState::WaitAck { deadline, counted: true };
                        } else {
                            self.stats.missed += 1;
                            self.note("acknowledgement unreadable".into());
                            self.unanswered();
                        }
                        continue;
                    }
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
                    if !self.sending {
                        return; // the turn has passed
                    }
                }
                SendState::Done => return,
            }
        }
    }

    /// In a session: the transmission drew no usable answer. Before repeating,
    /// listen a little longer, for a time that differs from one station to the
    /// next and from one occasion to the next. Two stations that each believe
    /// they have the turn would otherwise repeat in step for ever, each
    /// transmitting while the other does; this way one soon hears the other.
    fn unanswered(&mut self) {
        self.answer(None);
        let extra = FS as u64 * 3 / 10 + self.dice.next_u64() % (2 * FS as u64);
        self.both = None;
        self.send = SendState::WaitAck { deadline: self.now + extra, counted: true };
    }

    /// Makes sure there is a packet to transmit. Returns false when there is nothing to do yet.
    fn prepare(&mut self) -> bool {
        if self.pkt.is_some() {
            return true;
        }
        if self.queue.is_empty() && !self.eof {
            return false;
        }
        // In a session, a message that fits a quarter-length packet goes in one.
        let level = if self.cfg.calls.is_some() {
            frame::short_for(self.level, self.queue.len()).unwrap_or(self.level)
        } else {
            self.level
        };
        let n = frame::capacity(level).min(self.queue.len());
        let data: Vec<u8> = self.queue.drain(..n).collect();
        let fin = self.eof && self.queue.is_empty();
        // In a session the bit means "over": nothing more to send for now. The
        // packet that ends the stream does not say it, because this station
        // keeps the turn to close the session.
        let last = if self.cfg.calls.is_some() { self.queue.is_empty() && !fin } else { fin };
        let pkt = self.next_pkt;
        self.next_pkt = (self.next_pkt + 1) & 63;
        let code = encode(&frame::build_info(&data, self.offset, level, pkt));
        let order = send_order(frame::info_bits(level) + TAIL);
        self.pkt = Some(TxPacket {
            data,
            level,
            pkt,
            txn: 0,
            last,
            fin,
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
            self.implied = false;
        }
        let p = self.pkt.as_mut().unwrap();
        if accepted {
            self.stats.packets += 1;
            self.stats.bytes += p.data.len() as u64;
            self.stats.sent += p.data.len() as u64;
            self.unconfirmed.extend(p.data.iter().copied());
            self.stats.repeated += (p.txn > 0) as u64;
            self.offset += p.data.len() as u32;
            let (last, fin) = (p.last, p.fin);
            self.level = asked.unwrap();
            self.pkt = None;
            self.offer_wait = OFFER_FIRST;
            if self.cfg.calls.is_some() {
                if fin {
                    self.closing = Some("closed"); // the session is closed from Idle
                } else if last {
                    self.yield_turn(); // "over" was accepted
                }
            } else if fin {
                self.send = SendState::Done;
            }
            return;
        }
        p.txn += 1;
        let robust = frame::equiv(p.level);
        let rebuild = if frame::is_short(p.level) {
            asked.is_some_and(|a| a < robust)
        } else {
            asked.is_some_and(|a| a != p.level)
        };
        if self.cfg.mode == Mode::Discard && rebuild {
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
            self.level = asked.unwrap_or(robust).min(robust.saturating_sub(1));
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
                        if self.connected && self.turn && self.cand.is_none() && self.now >= self.free_at {
                            let due = self.has_data()
                                || self.wants_to_close()
                                || self.closing.is_some()
                                || self.id_due
                                || self.now > self.last_id + ID_INTERVAL;
                            if due {
                                self.sending = true;
                                self.send = SendState::Idle { at: self.now };
                                return;
                            }
                            if self.now >= self.offer_at {
                                // Offer the turn, and show we are still here.
                                self.sending = true;
                                self.send = SendState::Control { at: self.now, kind: Kind::Id, attempt: 0 };
                                return;
                            }
                        }
                        if self.connected
                            && !self.turn
                            && self.cand.is_none()
                            && self.now > self.last_heard.max(self.last_sent) + self.silence
                        {
                            // A station with the turn offers it at least every 30 s.
                            // This long without a word means the turn was lost, by
                            // both stations giving it up at once. Take it, and find out.
                            self.note("nothing heard for too long: taking the turn".into());
                            self.silence = OFFER_MAX + (10 + self.dice.next_u64() % 20) * FS as u64;
                            self.take_turn(self.now);
                            self.offer_at = self.now;
                            continue;
                        }
                        if self.connected && self.now > self.last_heard + self.link_timeout {
                            // Nothing for too long: say goodbye once and stop.
                            let (peer, my) = (self.peer.clone(), self.my_call());
                            self.tx_wave = self.control_wave(Kind::Disconnect, &peer, &my);
                            self.tx_start = self.key_at(self.now);
                            let until = self.now + self.tx_wave.len() as u64;
                            self.hang_up("link timed out");
                            self.closing = None;
                            self.eof = false;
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
                    if self.now < start + len as u64 + SLACK {
                        return;
                    }
                    match self.read_header(start) {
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
                            self.scan = start + len as u64;
                            self.recv = RecvState::Listen;
                            let reply = self.control_heard(kind, heard, start + len as u64 + GAP);
                            if self.sending {
                                return; // an offer of the turn was taken
                            }
                            if let Some(wave) = reply {
                                self.tx_wave = wave;
                                self.tx_start = self.key_at(start + len as u64 + GAP);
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
                    let nsym = frame::nsym_for(hdr.mode, hdr.txn, hdr.level);
                    let len = nsym * SYM;
                    if self.now < start + len as u64 + SLACK {
                        return;
                    }
                    let (accepted, snr, fresh) = self.receive(start, hdr, nsym);
                    if self.broken {
                        // A hole in the stream. Say how much we have, in a frame
                        // with a checksum, in place of the acknowledgement: the
                        // other station then sends the missing bytes again.
                        self.broken = false;
                        let my = self.my_call();
                        self.note("bytes are missing: telling the other station how many we have".into());
                        self.tx_wave = self.control_wave(Kind::Id, "", &my);
                        self.tx_start = self.key_at(start + len as u64 + GAP);
                        let until = self.tx_start + self.tx_wave.len() as u64;
                        self.last_id = until;
                        self.free_at = until + GAP;
                        self.scan = until;
                        self.cand = None;
                        self.recv = RecvState::Answering { until };
                        continue;
                    }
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
                            let robust = frame::equiv(hdr.level);
                            if fresh && hdr.txn == 0 {
                                if !accepted && robust > 0 {
                                    self.margin += MARGIN_UP;
                                } else if accepted && robust < top {
                                    self.margin -= MARGIN_UP * target / (1.0 - target);
                                }
                            } else if fresh && !accepted {
                                self.margin += deep;
                            }
                            self.margin = self.margin.clamp(MARGIN_MIN, MARGIN_MAX);
                        }
                    }
                    let mut level = frame::select(snr, self.margin + self.backoff_db);
                    if self.learn_levels {
                        // A level that fails although the SNR measured on that
                        // very transmission says it should not have is held
                        // against that level alone. Interference in part of the
                        // band does this to the lightly coded levels and leaves
                        // the heavily coded ones alone, which one margin for
                        // all levels cannot express.
                        let l = frame::equiv(hdr.level);
                        if fresh {
                            // What the transmissions so far add up to, roughly.
                            let gain = match hdr.mode {
                                Mode::Discard => 0.0,
                                Mode::Chase => 10.0 * ((hdr.txn + 1) as f32).log10(),
                                Mode::Ir => [0.0, 1.5, 4.0, 6.0, 7.0, 8.0][hdr.txn.min(5)],
                            };
                            if !accepted && snr + gain >= frame::THRESHOLDS[l] + PENALTY_SLACK {
                                self.level_penalty[l] = (self.level_penalty[l] + PENALTY_UP).min(PENALTY_MAX);
                            } else if accepted {
                                self.level_penalty[l] = (self.level_penalty[l] - PENALTY_DOWN).max(0.0);
                            }
                            // Every penalty fades, so that a level is tried again.
                            for p in self.level_penalty.iter_mut() {
                                *p = (*p - PENALTY_FADE).max(0.0);
                            }
                        }
                        let m = self.margin + self.backoff_db;
                        level = (0..LEVELS.len())
                            .rev()
                            .find(|&l| frame::THRESHOLDS[l] + m + self.level_penalty[l] <= snr)
                            .unwrap_or(0);
                    }
                    self.asked = level;
                    self.link = Some((snr, frame::equiv(hdr.level)));
                    self.note(format!(
                        "recv  packet {:2} level {:2} transmission {}  SNR {:5.1} dB  {}  ask level {}",
                        hdr.pkt, hdr.level, hdr.txn, snr, if accepted { "ok    " } else { "failed" }, level
                    ));
                    self.tx_wave = ack::modulate(ack::message(accepted, level));
                    self.tx_start = self.key_at(start + len as u64 + GAP);
                    let until = self.tx_start + ACK_LEN as u64;
                    self.free_at = until + GAP;
                    if self.connected && fresh && accepted {
                        // A packet with a good checksum: the other station is
                        // sending, so the turn is its own, whatever we believed.
                        if self.implied && self.pkt.as_ref().is_some_and(|p| p.last) {
                            // And it follows our "over": our packet was accepted.
                            // Nothing was said about speed, so keep the level we had.
                            self.answer(Some(ack::message(true, self.level)));
                        }
                        self.implied = false;
                        self.turn = false;
                    } else if self.connected && self.turn {
                        // Something that looked like the other station's data, and
                        // we have the turn. If it is real, a repeat follows: give
                        // it time to start before transmitting ourselves.
                        self.free_at = until + ACK_TIMEOUT + GAP;
                    }
                    if accepted && self.connected {
                        self.offer_wait = OFFER_FIRST;
                        if hdr.last && fresh {
                            // "Over": the turn is ours once the answer is out.
                            self.take_turn(until + GAP);
                        }
                    }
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
    /// `at` is when a station taking the turn may start to transmit.
    fn control_heard(&mut self, kind: Kind, heard: Option<(String, String, u32)>, at: u64) -> Option<Vec<f32>> {
        let Some((to, from, count)) = heard else {
            self.note("control frame unreadable".into());
            return None;
        };
        let my = self.my_call();
        if self.cfg.calls.is_none() {
            self.note(format!("heard {kind:?} from {from}"));
            return None;
        }
        if self.connected && from == self.peer && kind != Kind::Connect {
            self.confirm(count);
        }
        match kind {
            Kind::Connect
                if to == my && (self.connected && self.peer == from || !self.connected && self.listening && !self.calling()) =>
            {
                if !self.connected {
                    // A new session: start the byte stream afresh.
                    self.new_session();
                    self.incoming = true;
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
                if self.has_data() || self.wants_to_close() {
                    // An identification is also an offer of the turn. Take it:
                    // the answer is our data, or our goodbye.
                    self.take_turn(at);
                    self.sending = true;
                    self.send = SendState::Idle { at };
                    return None;
                }
                Some(self.control_wave(Kind::Id, "", &my))
            }
            // Also answered after the session is over, in case our goodbye was lost.
            Kind::Disconnect if to == my && from == self.peer => {
                self.hang_up("closed by the other station");
                self.closing = None;
                self.eof = false;
                self.ended = true;
                Some(self.control_wave(Kind::Disconnect, &from, &my))
            }
            // A station that still believes in a session we have left (it missed
            // the goodbye) is told again, rather than left to time out.
            Kind::Id if !self.connected && self.gone && !self.calling() && from == self.peer => {
                self.note(format!("heard Id from {from}, which is no longer connected: saying goodbye again"));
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
        let bps = frame::spec(hdr.level).bps;
        let a = (start as i64 + self.late - self.rx_base as i64) as usize;
        self.ofdm.arrangement = if hdr.mode == Mode::Chase { hdr.txn as usize } else { 0 };
        let soft = self.ofdm.demodulate(&self.rx[a..a + nsym * SYM], nsym, bps);
        self.ofdm.arrangement = 0;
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
        let first = frame::start_for(hdr.mode, hdr.txn, hdr.level);
        for (i, v) in soft.payload.iter().enumerate() {
            cur.soft[cur.order[(first + i) % cur.order.len()] as usize] += v;
        }
        let bits = viterbi(&cur.soft, k + TAIL);
        let Some((offset, data)) = frame::parse_info(&bits[..k], cur.level, cur.pkt) else {
            return (false, soft.snr_db, true);
        };
        if offset > self.expected && self.connected {
            // Bytes are missing: the other station believes we accepted a packet
            // we never had. This packet cannot be placed; the station is told
            // how many bytes we do have, and sends the rest again.
            self.broken = true;
            return (false, soft.snr_db, true);
        }
        // Deliver only bytes not delivered before, so a packet the sender rebuilt
        // after losing our acknowledgement cannot duplicate data.
        if offset <= self.expected && offset as usize + data.len() >= self.expected as usize {
            let fresh = &data[(self.expected - offset) as usize..];
            self.out.extend_from_slice(fresh);
            self.expected += fresh.len() as u32;
            self.stats.bytes += fresh.len() as u64;
            self.stats.received += fresh.len() as u64;
            self.stats.packets += 1;
            self.stats.repeated += (hdr.txn > 0) as u64;
            self.ended |= hdr.last && self.cfg.calls.is_none();
        }
        self.delivered_pkt = Some(hdr.pkt);
        self.cur = None;
        (true, soft.snr_db, true)
    }
}
