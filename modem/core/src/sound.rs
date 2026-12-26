//! Sounding: a fixed sequence of known frames sent one way, and the reading
//! of a recording of it.
//!
//! A session needs two stations. A sounding needs one station and any
//! receiver that can record: because the receiving end knows what was sent,
//! it can say for each packet whether it would have got through at once,
//! after extra code bits, or after a repeat, and so what each way of
//! repeating would have delivered over that path at that moment.
//!
//! The sequence is an identification, four packets, and an identification
//! again. Each packet goes out as four transmissions, exactly as a session
//! would send them:
//!
//! - `First`: the packet's first transmission, 125 symbols.
//! - `Top1` and `Top2`: the two top-ups incremental redundancy would send
//!   next, 31 and 62 symbols of further code bits.
//! - `Again`: the whole packet once more, as Chase combining arranges a
//!   repeat. Alone, it is also the second try of discard-and-resend.
//!
//! The header of a sounding transmission carries 3 in the two bits that name
//! the way of repeating. A station that is not reading a sounding takes no
//! such header for a packet, so nothing answers.

use crate::fec::{crc8_bits, encode, send_order, viterbi, TAIL};
use crate::frame::{self, Kind, Mode, CONTROL_INFO};
use crate::ofdm::{payload_bits, Ofdm, HDR_INFO, HDR_SYMS, NSYM_FULL, OFFSET_LEAD, SYM};
use crate::rng::Rng;
use crate::sync::{chirp, Detector, CHIRP_LEN, DETECT};
use crate::FS;

/// The speed levels sounded, slowest first. Their thresholds on a steady
/// channel are 0, 4, 7.5 and 11.5 dB.
pub const LEVELS: [usize; 4] = [2, 4, 7, 9];
/// Silence between transmissions, in samples: room to unkey and key again.
pub const GAP: usize = 6 * FS / 10;
/// What the header's two mode bits say in a sounding transmission.
pub const MODE_BITS: u32 = 3;
/// What a session spends between transmissions that a sounding does not: two
/// pauses and an acknowledgement. Counted when working out rates.
pub const TURNAROUND: usize = 2 * crate::link::GAP as usize + crate::ack::ACK_LEN;

/// The four transmissions of each packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    First = 0,
    Top1 = 1,
    Top2 = 2,
    Again = 3,
}

pub const PARTS: [Part; 4] = [Part::First, Part::Top1, Part::Top2, Part::Again];

impl Part {
    /// Symbols in this transmission.
    pub fn nsym(self, level: usize) -> usize {
        match self {
            Part::First | Part::Again => NSYM_FULL,
            Part::Top1 => frame::nsym_for(Mode::Ir, 1, level),
            Part::Top2 => frame::nsym_for(Mode::Ir, 2, level),
        }
    }
    /// Where in the packet's send order its bits begin.
    fn first_bit(self, level: usize) -> usize {
        match self {
            Part::First | Part::Again => 0,
            Part::Top1 => frame::start_for(Mode::Ir, 1, level),
            Part::Top2 => frame::start_for(Mode::Ir, 2, level),
        }
    }
    /// Which arrangement of bits on cells it uses: a repeat uses the second.
    fn arrangement(self) -> usize {
        (self == Part::Again) as usize
    }
    /// Samples on the air, preamble included.
    pub fn samples(self, level: usize) -> usize {
        CHIRP_LEN + self.nsym(level) * SYM
    }
}

/// The user bytes of the packet sounded at `level`: the same at every station.
pub fn payload(level: usize) -> Vec<u8> {
    let mut r = Rng::new(0x5EED_50D0 + level as u64);
    (0..frame::capacity(level)).map(|_| r.next_u64() as u8).collect()
}

/// The 24 header bits of a sounding transmission: level, the packet's place
/// in the sequence, which of its transmissions this is, and the sounding mark.
fn header_bits(slot: usize, part: Part) -> Vec<u8> {
    let v: u32 = ((LEVELS[slot] as u32) << 12) | ((slot as u32) << 6) | ((part as u32) << 3) | MODE_BITS;
    let mut bits: Vec<u8> = (0..16).map(|i| ((v >> (15 - i)) & 1) as u8).collect();
    let c = crc8_bits(&bits);
    bits.extend((0..8).map(|i| (c >> (7 - i)) & 1));
    bits
}

/// Reads 24 header bits as a sounding header: the packet's place and the part.
fn parse_header(bits: &[u8]) -> Option<(usize, Part)> {
    let c = bits[16..].iter().fold(0u8, |a, &b| (a << 1) | b);
    if bits.len() != HDR_INFO || crc8_bits(&bits[..16]) != c {
        return None;
    }
    let v = bits[..16].iter().fold(0u32, |a, &b| (a << 1) | b as u32);
    let (level, slot, part) = ((v >> 12) as usize, ((v >> 6) & 63) as usize, ((v >> 3) & 7) as usize);
    (v & 3 == MODE_BITS && v & 4 == 0 && slot < LEVELS.len() && LEVELS[slot] == level && part < PARTS.len())
        .then(|| (slot, PARTS[part]))
}

/// One transmission of the sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Id,
    Data(usize, Part),
}

/// The sequence: each transmission and the sample at which its preamble begins.
pub fn sequence() -> Vec<(Item, usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    let mut add = |item: Item, len: usize| {
        out.push((item, at, len));
        at += len + GAP;
    };
    let id = CHIRP_LEN + HDR_SYMS * SYM;
    add(Item::Id, id);
    for slot in 0..LEVELS.len() {
        for part in PARTS {
            add(Item::Data(slot, part), part.samples(LEVELS[slot]));
        }
    }
    add(Item::Id, id);
    out
}

/// Samples from the first of the sequence to its last.
pub fn length() -> usize {
    sequence().last().map(|&(_, at, len)| at + len).unwrap_or(0)
}

/// A packet as the sender holds it: coded bits and the order they go out in.
struct Packet {
    level: usize,
    code: Vec<u8>,
    order: Vec<u32>,
}

impl Packet {
    fn new(slot: usize) -> Packet {
        let level = LEVELS[slot];
        Packet {
            level,
            code: encode(&frame::build_info(&payload(level), 0, level, slot as u8)),
            order: send_order(frame::info_bits(level) + TAIL),
        }
    }
}

/// The whole sequence as audio, for the station `my_call`, and the span of
/// samples each transmission occupies.
pub fn transmit(my_call: &str) -> (Vec<f32>, Vec<(usize, usize)>) {
    let mut ofdm = Ofdm::new();
    let mut wave = vec![0f32; length()];
    let mut spans = Vec::new();
    for (item, at, len) in sequence() {
        let mut w = chirp(true);
        match item {
            Item::Id => {
                let code = encode(&frame::build_control(Kind::Id, "", my_call, 0));
                let order = send_order(CONTROL_INFO + TAIL);
                let bits: Vec<u8> = (0..payload_bits(HDR_SYMS, 2)).map(|i| code[order[i % order.len()] as usize]).collect();
                w.extend(ofdm.modulate(&encode(&frame::control_header_bits(Kind::Id)), &bits, HDR_SYMS, 2));
            }
            Item::Data(slot, part) => {
                let p = Packet::new(slot);
                let (nsym, bps) = (part.nsym(p.level), frame::spec(p.level).bps);
                let first = part.first_bit(p.level);
                let bits: Vec<u8> = (0..payload_bits(nsym, bps)).map(|i| p.code[p.order[(first + i) % p.order.len()] as usize]).collect();
                ofdm.arrangement = part.arrangement();
                w.extend(ofdm.modulate(&encode(&header_bits(slot, part)), &bits, nsym, bps));
                ofdm.arrangement = 0;
            }
        }
        debug_assert_eq!(w.len(), len);
        wave[at..at + len].copy_from_slice(&w);
        spans.push((at, at + len));
    }
    (wave, spans)
}

/// What was made of one transmission in a recording.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// The preamble was found and the header read.
    pub found: bool,
    /// Signal-to-noise ratio the receiver measured, dB in 3 kHz.
    pub snr_db: f32,
    soft: Vec<f32>,
}

/// One packet of the sequence, as received.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    pub level: usize,
    /// User bytes the packet carries.
    pub bytes: usize,
    pub parts: [Heard; 4],
    /// Decoded from its first transmission alone.
    pub first: bool,
    /// Decoded from the repeat alone: discard's second try.
    pub again: bool,
    /// Decoded from the first transmission and the repeat added: Chase.
    pub chase: bool,
    /// Decoded from the first transmission and one top-up, and and two.
    pub ir1: bool,
    pub ir2: bool,
}

/// What a way of repeating would have delivered over the four packets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tally {
    pub packets: usize,
    pub bytes: usize,
    /// Air time it would have used, turnarounds included, in seconds.
    pub seconds: f32,
}

impl Tally {
    pub fn bit_rate(&self) -> f32 {
        if self.seconds > 0.0 {
            8.0 * self.bytes as f32 / self.seconds
        } else {
            0.0
        }
    }
}

/// The reading of a recording.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Call signs in the identifications heard.
    pub calls: Vec<String>,
    /// Preambles found in the recording, of any kind.
    pub preambles: usize,
    /// How far the signal sat from where it was sent, Hz; None if nothing was read.
    pub offset_hz: Option<f32>,
    /// How far the recording was moved to read it, Hz; zero if it was not.
    pub moved_hz: f32,
    pub slots: Vec<Slot>,
    pub discard: Tally,
    pub chase: Tally,
    pub ir: Tally,
}

/// Every place in `s` where a rising preamble starts, as the live receiver
/// would find them.
fn preambles(s: &[f32]) -> Vec<usize> {
    const PEAK_SEARCH: usize = 48;
    let det = Detector::new(true);
    let mut out = Vec::new();
    let mut cand: Option<(usize, usize, f32)> = None;
    let mut at = 0;
    while at + CHIRP_LEN <= s.len() {
        if let Some((first, pos, _)) = cand {
            if at > first + PEAK_SEARCH {
                out.push(pos);
                cand = None;
                // Nothing else starts inside this preamble.
                at = pos + CHIRP_LEN;
                continue;
            }
        }
        let rho = det.rho(&s[at..at + CHIRP_LEN]);
        if rho > DETECT {
            match &mut cand {
                Some((_, pos, best)) if rho > *best => {
                    *pos = at;
                    *best = rho;
                }
                None => cand = Some((at, at, rho)),
                _ => {}
            }
        }
        at += 2;
    }
    if let Some((_, pos, _)) = cand {
        out.push(pos);
    }
    out
}

/// What a header at `start` (the first sample after a preamble) turned out to be.
enum Read {
    Nothing,
    Id(String),
    Data(usize, Part, Heard),
}

/// Reads the transmission whose symbols begin at `start`, as a station in a
/// session would: offset first, then header, then the rest.
fn read(ofdm: &mut Ofdm, s: &[f32], start: usize, near: Option<f32>, cfo: &mut Vec<f32>) -> Read {
    let head = HDR_SYMS * SYM;
    if start < OFFSET_LEAD || start + head + OFFSET_LEAD > s.len() {
        return Read::Nothing;
    }
    let (hz, late) = ofdm.offset(&s[start - OFFSET_LEAD..start + head + OFFSET_LEAD], near);
    let begin = start as i64 + late;
    if begin < 0 || begin as usize + head > s.len() {
        return Read::Nothing;
    }
    let begin = begin as usize;
    ofdm.cfo_hz = hz;
    ofdm.fine = true;
    let soft = ofdm.header(&s[begin..begin + head]);
    if soft.iter().all(|v| *v == 0.0) {
        return Read::Nothing;
    }
    let bits = viterbi(&soft, HDR_INFO + TAIL);
    ofdm.cfo_hz = ofdm.cfo_used();
    if let Some(frame::Frame::Control(Kind::Id)) = frame::parse_frame(&bits[..HDR_INFO]) {
        let soft = ofdm.demodulate(&s[begin..begin + head], HDR_SYMS, 2);
        let order = send_order(CONTROL_INFO + TAIL);
        let mut sum = vec![0f32; order.len()];
        for (i, v) in soft.payload.iter().enumerate() {
            sum[order[i % order.len()] as usize] += v;
        }
        let bits = viterbi(&sum, CONTROL_INFO + TAIL);
        return match frame::parse_control(&bits[..CONTROL_INFO], Kind::Id) {
            Some((_, from, _)) => {
                cfo.push(ofdm.cfo_hz);
                Read::Id(from)
            }
            None => Read::Nothing,
        };
    }
    let Some((slot, part)) = parse_header(&bits[..HDR_INFO]) else {
        return Read::Nothing;
    };
    let level = LEVELS[slot];
    let nsym = part.nsym(level);
    if begin + nsym * SYM > s.len() {
        return Read::Nothing;
    }
    ofdm.arrangement = part.arrangement();
    let soft = ofdm.demodulate(&s[begin..begin + nsym * SYM], nsym, frame::spec(level).bps);
    ofdm.arrangement = 0;
    cfo.push(ofdm.cfo_hz);
    Read::Data(slot, part, Heard { found: true, snr_db: soft.snr_db, soft: soft.payload })
}

/// Whether the packet in `slot` decodes from these of its transmissions added together.
fn decodes(slot: usize, parts: &[(Part, &Heard)]) -> bool {
    let level = LEVELS[slot];
    let k = frame::info_bits(level);
    let order = send_order(k + TAIL);
    let mut sum = vec![0f32; 3 * (k + TAIL)];
    let mut any = false;
    for (part, heard) in parts {
        if !heard.found {
            continue;
        }
        any = true;
        let first = part.first_bit(level);
        for (i, v) in heard.soft.iter().enumerate() {
            sum[order[(first + i) % order.len()] as usize] += v;
        }
    }
    if !any {
        return false;
    }
    let bits = viterbi(&sum, k + TAIL);
    matches!(frame::parse_info(&bits[..k], level, slot as u8), Some((0, data)) if data == payload(level))
}

/// How far a recording may be moved before it is read, Hz, in the order tried.
/// With what the reader follows by itself, that reaches about 390 Hz each way.
pub const SHIFTS: [f32; 4] = [150.0, -150.0, 300.0, -300.0];

/// How many control frames in `s` (calls, answers, identifications) can be
/// read whole: header and contents, each with its own check.
fn controls_read(s: &[f32]) -> (usize, usize) {
    let mut ofdm = Ofdm::new();
    let head = HDR_SYMS * SYM;
    let found = preambles(s);
    let mut read = 0;
    for &pos in &found {
        let start = pos + CHIRP_LEN;
        if start < OFFSET_LEAD || start + head + OFFSET_LEAD > s.len() {
            continue;
        }
        let (hz, late) = ofdm.offset(&s[start - OFFSET_LEAD..start + head + OFFSET_LEAD], None);
        let begin = start as i64 + late;
        if begin < 0 || begin as usize + head > s.len() {
            continue;
        }
        let begin = begin as usize;
        ofdm.cfo_hz = hz;
        ofdm.fine = true;
        let soft = ofdm.header(&s[begin..begin + head]);
        if soft.iter().all(|v| *v == 0.0) {
            continue;
        }
        let bits = viterbi(&soft, HDR_INFO + TAIL);
        let Some(frame::Frame::Control(kind)) = frame::parse_frame(&bits[..HDR_INFO]) else {
            continue;
        };
        ofdm.cfo_hz = ofdm.cfo_used();
        let soft = ofdm.demodulate(&s[begin..begin + head], HDR_SYMS, 2);
        let order = send_order(CONTROL_INFO + TAIL);
        let mut sum = vec![0f32; order.len()];
        for (i, v) in soft.payload.iter().enumerate() {
            sum[order[i % order.len()] as usize] += v;
        }
        let bits = viterbi(&sum, CONTROL_INFO + TAIL);
        if frame::parse_control(&bits[..CONTROL_INFO], kind).is_some() {
            read += 1;
        }
    }
    (read, found.len())
}

/// How far to move a recording, in Hz, so that it can be read: zero if it
/// reads as it is, or if it reads nowhere within reach.
///
/// A receiver can be further off frequency than a live station follows. The
/// preambles are still found then, but nothing after them makes sense. So
/// the recording is moved by each of `SHIFTS` in turn, and the first move
/// after which a control frame can be read whole is the one to use. Only a
/// whole frame counts: a header alone can pass its short check by chance,
/// and far enough off frequency the pilots line up with other pilots.
pub fn find_shift(s: &[f32]) -> f32 {
    let (read, found) = controls_read(s);
    if read > 0 || found == 0 {
        return 0.0;
    }
    let mut best = (0usize, 0f32);
    for hz in SHIFTS {
        let (read, _) = controls_read(&crate::shift::shifted(s, hz));
        if read > best.0 {
            best = (read, hz);
        }
    }
    best.1
}

/// Reads a recording of the sequence: one channel at 8 kHz. A recording too
/// far off frequency to read is moved first (see `find_shift`); the report
/// says by how much, and its offset is the recording's own.
pub fn analyse(s: &[f32]) -> Report {
    let moved = find_shift(s);
    if moved == 0.0 {
        return analyse_as_is(s);
    }
    let mut r = analyse_as_is(&crate::shift::shifted(s, moved));
    r.offset_hz = r.offset_hz.map(|hz| hz - moved);
    r.moved_hz = moved;
    r
}

fn analyse_as_is(s: &[f32]) -> Report {
    let mut ofdm = Ofdm::new();
    let found = preambles(s);
    // Once through with nothing known about the offset, as a station hearing
    // another for the first time; then again knowing roughly where the signal
    // sits, as a station in a session does after the first exchange.
    let mut cfo = Vec::new();
    for &pos in &found {
        read(&mut ofdm, s, pos + CHIRP_LEN, None, &mut cfo);
    }
    cfo.sort_by(|a, b| a.total_cmp(b));
    let near = cfo.get(cfo.len() / 2).copied();

    let mut report = Report { preambles: found.len(), offset_hz: near, ..Report::default() };
    report.slots = LEVELS
        .iter()
        .map(|&level| Slot { level, bytes: frame::capacity(level), ..Slot::default() })
        .collect();
    let mut again = Vec::new();
    for &pos in &found {
        match read(&mut ofdm, s, pos + CHIRP_LEN, near, &mut again) {
            Read::Id(call) => {
                if !report.calls.contains(&call) {
                    report.calls.push(call);
                }
            }
            // A sequence heard twice in one recording counts once: the first time.
            Read::Data(slot, part, heard) if !report.slots[slot].parts[part as usize].found => {
                report.slots[slot].parts[part as usize] = heard;
            }
            _ => {}
        }
    }

    for (i, slot) in report.slots.iter_mut().enumerate() {
        let p = slot.parts.clone();
        let (f, t1, t2, a) = (&p[0], &p[1], &p[2], &p[3]);
        slot.first = decodes(i, &[(Part::First, f)]);
        slot.again = decodes(i, &[(Part::Again, a)]);
        slot.chase = slot.first || decodes(i, &[(Part::First, f), (Part::Again, a)]);
        slot.ir1 = slot.first || decodes(i, &[(Part::First, f), (Part::Top1, t1)]);
        slot.ir2 = slot.ir1 || decodes(i, &[(Part::First, f), (Part::Top1, t1), (Part::Top2, t2)]);

        let secs = |part: Part| (part.samples(slot.level) + TURNAROUND) as f32 / FS as f32;
        let full = secs(Part::First);
        // Discard and Chase: the packet, and once more if that failed.
        for (tally, got) in [(&mut report.discard, slot.first || slot.again), (&mut report.chase, slot.chase)] {
            tally.seconds += if slot.first { full } else { 2.0 * full };
            tally.packets += got as usize;
            tally.bytes += if got { slot.bytes } else { 0 };
        }
        // Incremental redundancy: the packet, then top-ups while it fails.
        report.ir.seconds += full + if slot.first { 0.0 } else { secs(Part::Top1) + if slot.ir1 { 0.0 } else { secs(Part::Top2) } };
        report.ir.packets += slot.ir2 as usize;
        report.ir.bytes += if slot.ir2 { slot.bytes } else { 0 };
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_come_back_and_ordinary_receivers_refuse_them() {
        for slot in 0..LEVELS.len() {
            for part in PARTS {
                let bits = header_bits(slot, part);
                assert_eq!(parse_header(&bits), Some((slot, part)));
                assert_eq!(frame::parse_frame(&bits), None, "a station in a session must not take this for a packet");
            }
        }
        // And an ordinary header is not taken for a sounding one.
        let h = frame::Header { level: 4, pkt: 1, txn: 0, last: false, mode: Mode::Ir };
        assert_eq!(parse_header(&h.to_bits()), None);
    }

    #[test]
    fn the_sequence_takes_about_seventy_seconds() {
        let secs = length() as f32 / FS as f32;
        assert!((65.0..75.0).contains(&secs), "{secs} s");
        let longest = sequence().iter().map(|&(_, _, len)| len).max().unwrap();
        assert!(longest < 6 * FS, "no transmission holds the key for long");
    }

    #[test]
    fn a_clean_recording_gives_everything_back() {
        let (wave, _) = transmit("W6AAA");
        let mut s = vec![0f32; 4000];
        s.extend(&wave);
        s.extend(vec![0f32; 4000]);
        let r = analyse(&s);
        assert_eq!(r.calls, vec!["W6AAA".to_string()]);
        assert!(r.preambles >= sequence().len());
        for slot in &r.slots {
            assert!(slot.parts.iter().all(|p| p.found), "level {}", slot.level);
            assert!(slot.first && slot.again && slot.chase && slot.ir1 && slot.ir2, "level {}", slot.level);
        }
        // Nothing needed a repeat, so the three come out the same.
        assert_eq!(r.discard, r.chase);
        assert_eq!(r.discard, r.ir);
        assert_eq!(r.discard.packets, LEVELS.len());
    }

    #[test]
    fn silence_and_noise_give_nothing() {
        assert_eq!(analyse(&vec![0f32; 80_000]).discard.packets, 0);
        let mut r = Rng::new(7);
        let noise: Vec<f32> = (0..160_000).map(|_| 0.1 * r.gauss() as f32).collect();
        let rep = analyse(&noise);
        assert!(rep.calls.is_empty());
        assert_eq!((rep.discard.packets, rep.chase.packets, rep.ir.packets), (0, 0, 0));
    }
}
