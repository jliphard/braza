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

use crate::ack::{self, ACK_LEN};
use crate::fec::{encode, send_order, viterbi, TAIL};
use crate::frame::{self, Header, Mode, LEVELS, MAX_TX};
use crate::ofdm::{payload_bits, Ofdm, HDR_INFO, HDR_SYMS, SYM};
use crate::sync::{chirp, Detector, CHIRP_LEN, DETECT};
use crate::FS;
use std::collections::VecDeque;

/// Silence between hearing the end of a transmission and answering it (0.2 s).
pub const GAP: u64 = 1600;
/// How long the sender waits for an acknowledgement to begin (1.5 s).
pub const ACK_TIMEOUT: u64 = 12_000;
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
    log: Vec<String>,
    pub stats: Stats,
}

impl Station {
    pub fn new(cfg: Config) -> Station {
        let level = cfg.start_level.min(LEVELS.len() - 1);
        let margin = cfg.margin_db;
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
            send: SendState::Idle { at: 0 },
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

    /// Lines describing what happened since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Sender: every byte was delivered and acknowledged. Receiver: the final
    /// packet arrived (the receiver keeps answering in case its reply was lost).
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
                (SendState::AckTones { start }, _) => (*start).min(self.scan),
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

    // ------------------------------------------------------------ sender

    fn step_send(&mut self) {
        loop {
            match self.send {
                SendState::Idle { at } => {
                    if self.now < at || !self.prepare() {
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
                self.send = SendState::Done;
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
                    None => return,
                },
                RecvState::Header { start } => {
                    let len = HDR_SYMS * SYM;
                    if self.now < start + len as u64 {
                        return;
                    }
                    let soft = self.ofdm.header(self.slice(start, len));
                    let bits = viterbi(&soft, HDR_INFO + TAIL);
                    match Header::from_bits(&bits[..HDR_INFO]) {
                        Some(hdr) => self.recv = RecvState::Payload { start, hdr },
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

    /// Demodulates one transmission, adds it to what is already held for the
    /// packet, and tries to decode. Returns (accepted, SNR estimate).
    fn receive(&mut self, start: u64, hdr: Header, nsym: usize) -> (bool, f32, bool) {
        self.stats.transmissions += 1;
        let bps = LEVELS[hdr.level].bps;
        let a = (start - self.rx_base) as usize;
        let soft = self.ofdm.demodulate(&self.rx[a..a + nsym * SYM], nsym, bps);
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
            self.ended |= hdr.last;
        }
        self.delivered_pkt = Some(hdr.pkt);
        self.cur = None;
        (true, soft.snr_db, true)
    }
}
