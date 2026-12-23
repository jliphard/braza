//! Speed levels, the frame header, the packet format and the repeat schedule.

use crate::fec::{crc32, crc8_bits, TAIL};
use crate::ofdm::{payload_bits, HDR_INFO, HDR_SYMS, NSYM_FULL};
use crate::rng::Rng;

/// What the receiver does with a failed frame, and what the sender sends next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Resend the frame; the receiver forgets the failed copy.
    Discard = 0,
    /// Resend the frame; the receiver adds the copies (Chase combining).
    Chase = 1,
    /// Send further coded bits; the receiver adds them (incremental redundancy).
    Ir = 2,
}

impl Mode {
    pub fn from_u8(v: u8) -> Option<Mode> {
        match v {
            0 => Some(Mode::Discard),
            1 => Some(Mode::Chase),
            2 => Some(Mode::Ir),
            _ => None,
        }
    }
    pub fn parse(s: &str) -> Option<Mode> {
        match s {
            "discard" => Some(Mode::Discard),
            "chase" => Some(Mode::Chase),
            "ir" => Some(Mode::Ir),
            _ => None,
        }
    }
}

/// A speed level: bits per carrier and the code rate as a fraction.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub bps: usize,
    pub num: usize,
    pub den: usize,
}

const fn lv(bps: usize, num: usize, den: usize) -> Level {
    Level { bps, num, den }
}

pub const LEVELS: [Level; 11] = [
    lv(2, 1, 12),
    lv(2, 1, 6),
    lv(2, 1, 3),
    lv(2, 1, 2),
    lv(2, 2, 3),
    lv(2, 3, 4),
    lv(2, 5, 6),
    lv(4, 1, 2),
    lv(4, 2, 3),
    lv(4, 3, 4),
    lv(4, 5, 6),
];

/// SNR in dB (in 3 kHz) at which each level loses 10% of its frames on a
/// steady channel. Measured with `cargo run --release --example calibrate`.
pub const THRESHOLDS: [f32; 11] = [-5.0, -3.0, 0.0, 2.5, 4.0, 6.0, 6.5, 8.5, 10.5, 12.0, 13.5];

/// Transmissions allowed for one packet before it is rebuilt at a lower level.
pub const MAX_TX: usize = 6;
/// Bytes of a packet that are not user data: length, stream offset, checksum.
pub const OVERHEAD: usize = 2 + 4 + 4;

/// Short levels, for messages of a few bytes. A packet at one of these is
/// sized for a first transmission of 31 symbols, a quarter of a frame, and
/// every further transmission of it is 31 symbols too. In the header they are
/// levels 11 to 14.
pub const SHORT: [Level; 4] = [lv(2, 1, 6), lv(2, 1, 3), lv(2, 2, 3), lv(4, 2, 3)];
/// The ordinary level with the same modulation and code rate as each short
/// level, and so the same threshold.
pub const SHORT_EQUIV: [usize; 4] = [1, 2, 4, 8];
/// The header's level field for the first short level.
pub const SHORT_BASE: usize = 11;

pub fn is_short(level: usize) -> bool {
    (SHORT_BASE..SHORT_BASE + SHORT.len()).contains(&level)
}

/// Modulation and code rate of a level, ordinary or short.
pub fn spec(level: usize) -> Level {
    if is_short(level) {
        SHORT[level - SHORT_BASE]
    } else {
        LEVELS[level]
    }
}

/// The ordinary level a level's robustness corresponds to.
pub fn equiv(level: usize) -> usize {
    if is_short(level) {
        SHORT_EQUIV[level - SHORT_BASE]
    } else {
        level
    }
}

/// Symbols in the first transmission of a packet at `level`.
pub fn first_nsym(level: usize) -> usize {
    if is_short(level) {
        HDR_SYMS
    } else {
        NSYM_FULL
    }
}

/// Information bits in a packet at `level`.
pub fn info_bits(level: usize) -> usize {
    let l = spec(level);
    payload_bits(first_nsym(level), l.bps) * l.num / l.den - TAIL
}

/// The most robust short level that carries `bytes` in one packet and asks
/// no more of the channel than the ordinary level `level` does.
pub fn short_for(level: usize, bytes: usize) -> Option<usize> {
    (0..SHORT.len())
        .filter(|&i| SHORT_EQUIV[i] <= level)
        .map(|i| SHORT_BASE + i)
        .find(|&l| capacity(l) >= bytes)
}

/// User bytes a packet at `level` can carry.
pub fn capacity(level: usize) -> usize {
    info_bits(level) / 8 - OVERHEAD
}

/// Highest level whose threshold plus `margin_db` is at or below `snr_db`.
pub fn select(snr_db: f32, margin_db: f32) -> usize {
    (0..LEVELS.len())
        .rev()
        .find(|&l| THRESHOLDS[l] + margin_db <= snr_db)
        .unwrap_or(0)
}

/// Symbols in transmission number `txn` of a packet at `level`.
pub fn nsym_for(mode: Mode, txn: usize, level: usize) -> usize {
    if is_short(level) {
        return HDR_SYMS;
    }
    match (mode, txn) {
        (Mode::Ir, 1) => 31,
        (Mode::Ir, 2) => 62,
        _ => NSYM_FULL,
    }
}

/// Where in the packet's send order transmission `txn` starts.
pub fn start_for(mode: Mode, txn: usize, level: usize) -> usize {
    let bps = spec(level).bps;
    match mode {
        Mode::Ir => (0..txn).map(|t| payload_bits(nsym_for(mode, t, level), bps)).sum(),
        _ => 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub level: usize,
    /// Packet number, 0 to 63.
    pub pkt: u8,
    /// Transmission number of this packet, starting at 0.
    pub txn: usize,
    /// Set on the packet that ends the transfer.
    pub last: bool,
    pub mode: Mode,
}

impl Header {
    /// 24 bits: level (4), packet (6), transmission (3), last (1), mode (2), CRC-8.
    pub fn to_bits(&self) -> Vec<u8> {
        let v: u32 = ((self.level as u32) << 12)
            | ((self.pkt as u32 & 63) << 6)
            | ((self.txn as u32 & 7) << 3)
            | ((self.last as u32) << 2)
            | self.mode as u32;
        let mut bits: Vec<u8> = (0..16).map(|i| ((v >> (15 - i)) & 1) as u8).collect();
        let c = crc8_bits(&bits);
        bits.extend((0..8).map(|i| (c >> (7 - i)) & 1));
        debug_assert_eq!(bits.len(), HDR_INFO);
        bits
    }

    pub fn from_bits(bits: &[u8]) -> Option<Header> {
        if bits.len() != HDR_INFO {
            return None;
        }
        let c = bits[16..].iter().fold(0u8, |a, &b| (a << 1) | b);
        if crc8_bits(&bits[..16]) != c {
            return None;
        }
        let v = bits[..16].iter().fold(0u32, |a, &b| (a << 1) | b as u32);
        let h = Header {
            level: (v >> 12) as usize,
            pkt: ((v >> 6) & 63) as u8,
            txn: ((v >> 3) & 7) as usize,
            last: (v >> 2) & 1 == 1,
            mode: Mode::from_u8((v & 3) as u8)?,
        };
        ((h.level < LEVELS.len() || is_short(h.level)) && h.txn < MAX_TX).then_some(h)
    }
}

/// The level field of a header that announces a control frame.
pub const CONTROL_LEVEL: usize = 15;
/// Characters in a call sign field.
pub const CALL_LEN: usize = 10;
/// Information bits in a control frame: two call signs, a byte count and a CRC-32.
pub const CONTROL_INFO: usize = (2 * CALL_LEN + 4 + 4) * 8;

/// What a control frame is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// "`to`, this is `from`: I have data for you."
    Connect = 1,
    /// The answer to Connect.
    Accept = 2,
    /// The session is over. Answered with the same.
    Disconnect = 3,
    /// Station identification, and a sign of life on an idle link. Answered with the same.
    Id = 4,
}

impl Kind {
    pub fn from_u8(v: u8) -> Option<Kind> {
        match v {
            1 => Some(Kind::Connect),
            2 => Some(Kind::Accept),
            3 => Some(Kind::Disconnect),
            4 => Some(Kind::Id),
            _ => None,
        }
    }
}

/// What a header announces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    Data(Header),
    Control(Kind),
}

/// The 24 header bits of a control frame: level 15, the kind in the packet
/// field, the other fields zero, CRC-8.
pub fn control_header_bits(kind: Kind) -> Vec<u8> {
    let v: u32 = ((CONTROL_LEVEL as u32) << 12) | ((kind as u32) << 6);
    let mut bits: Vec<u8> = (0..16).map(|i| ((v >> (15 - i)) & 1) as u8).collect();
    let c = crc8_bits(&bits);
    bits.extend((0..8).map(|i| (c >> (7 - i)) & 1));
    bits
}

/// Reads 24 header bits as a data header or a control header.
pub fn parse_frame(bits: &[u8]) -> Option<Frame> {
    if bits.len() != HDR_INFO {
        return None;
    }
    let c = bits[16..].iter().fold(0u8, |a, &b| (a << 1) | b);
    if crc8_bits(&bits[..16]) != c {
        return None;
    }
    let v = bits[..16].iter().fold(0u32, |a, &b| (a << 1) | b as u32);
    if (v >> 12) as usize == CONTROL_LEVEL {
        if v & 63 != 0 {
            return None;
        }
        return Kind::from_u8(((v >> 6) & 63) as u8).map(Frame::Control);
    }
    Header::from_bits(bits).map(Frame::Data)
}

/// A call sign as this protocol carries it: 3 to 10 characters from A to Z,
/// 0 to 9, `/` and `-`. Lower case is folded to upper.
pub fn normalize_call(s: &str) -> Option<String> {
    let c = s.trim().to_ascii_uppercase();
    let ok = (3..=CALL_LEN).contains(&c.len())
        && c.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'/' || b == b'-');
    ok.then_some(c)
}

/// A control frame's information bits: `to` and `from`, each 10 bytes of
/// ASCII padded with spaces; `received`, the number of bytes the sending
/// station has received in this session, in order and without gaps; then a
/// CRC-32. All are whitened with a sequence that depends on the kind. `to` is
/// empty in an Id frame.
pub fn build_control(kind: Kind, to: &str, from: &str, received: u32) -> Vec<u8> {
    const N: usize = 2 * CALL_LEN + 4;
    let mut buf = [b' '; N + 4];
    buf[..to.len()].copy_from_slice(to.as_bytes());
    buf[CALL_LEN..CALL_LEN + from.len()].copy_from_slice(from.as_bytes());
    buf[2 * CALL_LEN..N].copy_from_slice(&received.to_be_bytes());
    let c = crc32(&buf[..N]);
    buf[N..].copy_from_slice(&c.to_be_bytes());
    whiten(&mut buf, 128 + kind as u8);
    let mut bits = Vec::with_capacity(CONTROL_INFO);
    for b in &buf {
        bits.extend((0..8).map(|i| (b >> (7 - i)) & 1));
    }
    bits
}

/// The inverse of `build_control`: (to, from, received), or None when the
/// checksum fails or `from` is not a call sign.
pub fn parse_control(bits: &[u8], kind: Kind) -> Option<(String, String, u32)> {
    const N: usize = 2 * CALL_LEN + 4;
    let mut buf: Vec<u8> = bits[..CONTROL_INFO]
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b))
        .collect();
    whiten(&mut buf, 128 + kind as u8);
    if crc32(&buf[..N]) != u32::from_be_bytes(buf[N..].try_into().ok()?) {
        return None;
    }
    let received = u32::from_be_bytes(buf[2 * CALL_LEN..N].try_into().ok()?);
    let field = |b: &[u8]| String::from_utf8_lossy(b).trim_end().to_string();
    let (to, from) = (field(&buf[..CALL_LEN]), field(&buf[CALL_LEN..2 * CALL_LEN]));
    let from = normalize_call(&from)?;
    if !to.is_empty() && normalize_call(&to).as_deref() != Some(to.as_str()) {
        return None;
    }
    Some((to, from, received))
}

fn whiten(bytes: &mut [u8], pkt: u8) {
    let mut r = Rng::new(0x5C2A_0000 + pkt as u64);
    for b in bytes.iter_mut() {
        *b ^= r.next_u64() as u8;
    }
}

/// Lays out a packet's information bits: length (2 bytes), offset of the data
/// in the byte stream (4), the data, zero fill, CRC-32 (4). All bytes are then
/// whitened with a sequence that depends on the packet number.
pub fn build_info(data: &[u8], offset: u32, level: usize, pkt: u8) -> Vec<u8> {
    let k = info_bits(level);
    let nb = k / 8;
    assert!(data.len() + OVERHEAD <= nb);
    let mut buf = vec![0u8; nb];
    buf[..2].copy_from_slice(&(data.len() as u16).to_be_bytes());
    buf[2..6].copy_from_slice(&offset.to_be_bytes());
    buf[6..6 + data.len()].copy_from_slice(data);
    let c = crc32(&buf[..nb - 4]);
    buf[nb - 4..].copy_from_slice(&c.to_be_bytes());
    whiten(&mut buf, pkt);
    let mut bits = Vec::with_capacity(k);
    for b in &buf {
        bits.extend((0..8).map(|i| (b >> (7 - i)) & 1));
    }
    bits.resize(k, 0);
    bits
}

/// The inverse of `build_info`. Returns the stream offset and the data, or
/// None when the checksum fails.
pub fn parse_info(bits: &[u8], level: usize, pkt: u8) -> Option<(u32, Vec<u8>)> {
    let nb = info_bits(level) / 8;
    let mut buf: Vec<u8> = bits[..nb * 8]
        .chunks(8)
        .map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b))
        .collect();
    whiten(&mut buf, pkt);
    if crc32(&buf[..nb - 4]) != u32::from_be_bytes(buf[nb - 4..].try_into().ok()?) {
        return None;
    }
    let len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    if len + OVERHEAD > nb {
        return None;
    }
    let offset = u32::from_be_bytes(buf[2..6].try_into().ok()?);
    Some((offset, buf[6..6 + len].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn header_round_trip_and_checksum() {
        let h = Header {
            level: 7,
            pkt: 42,
            txn: 3,
            last: true,
            mode: Mode::Ir,
        };
        let mut bits = h.to_bits();
        assert_eq!(Header::from_bits(&bits), Some(h));
        bits[5] ^= 1;
        assert_eq!(Header::from_bits(&bits), None);
    }
    #[test]
    fn control_frames_round_trip() {
        for kind in [Kind::Connect, Kind::Accept, Kind::Disconnect, Kind::Id] {
            let h = control_header_bits(kind);
            assert_eq!(parse_frame(&h), Some(Frame::Control(kind)));
            let to = if kind == Kind::Id { "" } else { "W6ABC-7" };
            let mut bits = build_control(kind, to, "VE3/DL1XYZ", 123_456);
            assert_eq!(parse_control(&bits, kind), Some((to.to_string(), "VE3/DL1XYZ".to_string(), 123_456)));
            bits[40] ^= 1;
            assert_eq!(parse_control(&bits, kind), None);
        }
        // A data header still reads as data, and a control header is not a data header.
        let d = Header { level: 3, pkt: 5, txn: 1, last: false, mode: Mode::Ir };
        assert_eq!(parse_frame(&d.to_bits()), Some(Frame::Data(d)));
        assert_eq!(Header::from_bits(&control_header_bits(Kind::Id)), None);
    }
    #[test]
    fn short_levels_are_chosen_for_short_messages() {
        assert_eq!([capacity(11), capacity(12), capacity(13), capacity(14)], [36, 83, 176, 364]);
        // The most robust one that fits, within what the channel supports.
        assert_eq!(short_for(10, 20), Some(11));
        assert_eq!(short_for(10, 80), Some(12));
        assert_eq!(short_for(10, 300), Some(14));
        assert_eq!(short_for(10, 400), None);
        assert_eq!(short_for(2, 80), Some(12));
        assert_eq!(short_for(2, 100), None);
        assert_eq!(short_for(0, 10), None);
        for l in 11..15 {
            assert_eq!(nsym_for(Mode::Ir, 0, l), 31);
            assert_eq!(nsym_for(Mode::Chase, 3, l), 31);
            let h = Header { level: l, pkt: 1, txn: 0, last: true, mode: Mode::Ir };
            assert_eq!(parse_frame(&h.to_bits()), Some(Frame::Data(h)));
        }
    }
    #[test]
    fn call_signs_are_checked() {
        assert_eq!(normalize_call(" w6abc "), Some("W6ABC".into()));
        assert_eq!(normalize_call("VE3/W6ABC"), Some("VE3/W6ABC".into()));
        for bad in ["", "AB", "W6ABC-LONGER", "W6 ABC", "W6ÄBC"] {
            assert_eq!(normalize_call(bad), None, "{bad}");
        }
    }
    #[test]
    fn packet_round_trip_at_every_level() {
        for level in (0..LEVELS.len()).chain(SHORT_BASE..SHORT_BASE + SHORT.len()) {
            let data: Vec<u8> = (0..capacity(level))
                .map(|i| (i * 7 + level) as u8)
                .collect();
            let bits = build_info(&data, 123_456, level, 9);
            assert_eq!(parse_info(&bits, level, 9), Some((123_456, data)));
            assert_eq!(parse_info(&bits, level, 10), None);
        }
    }
}
