//! Acknowledgement bursts.
//!
//! An acknowledgement is a downward chirp followed by eight tones of 40 ms.
//! Each tone is one of 16 frequencies 125 Hz apart. The 32 possible messages
//! (accepted or not, and the speed level asked for next) each have their own
//! sequence of eight tones. The receiver measures energy only, so it needs no
//! phase reference and works well below the SNR of any data frame.

use crate::cplx::C;
use crate::fft::Fft;
use crate::ofdm::{BACKOFF, BIN0, NCP, NFFT, SYM};
use crate::rng::Rng;
use crate::sync::{chirp, CHIRP_LEN};
use crate::TX_RMS;
use std::sync::OnceLock;

pub const TONES: usize = 16;
pub const TONE_SYMS: usize = 8;
pub const MESSAGES: usize = 32;
/// Samples in a whole acknowledgement, chirp included.
pub const ACK_LEN: usize = CHIRP_LEN + TONE_SYMS * SYM;

fn tone_bin(tone: u8) -> usize {
    BIN0 + 4 * tone as usize
}

/// The tone sequence of every message. Generated once from a fixed seed, the
/// first seed whose sequences all differ from each other in at least six places.
pub fn codebook() -> &'static [[u8; TONE_SYMS]; MESSAGES] {
    static BOOK: OnceLock<[[u8; TONE_SYMS]; MESSAGES]> = OnceLock::new();
    BOOK.get_or_init(|| {
        for seed in 0u64.. {
            let mut r = Rng::new(0x0ACC_0000 + seed);
            let mut book = [[0u8; TONE_SYMS]; MESSAGES];
            for w in book.iter_mut() {
                for t in w.iter_mut() {
                    *t = r.below(TONES) as u8;
                }
            }
            let ok = (0..MESSAGES).all(|a| {
                (0..a).all(|b| (0..TONE_SYMS).filter(|&i| book[a][i] != book[b][i]).count() >= 6)
            });
            if ok {
                return book;
            }
        }
        unreachable!()
    })
}

/// Message number: bit 4 set means "accepted", bits 0 to 3 are the level asked for.
pub fn message(accepted: bool, level: usize) -> u8 {
    ((accepted as u8) << 4) | (level as u8 & 15)
}

pub fn modulate(msg: u8) -> Vec<f32> {
    let mut out = chirp(false);
    for &tone in &codebook()[msg as usize % MESSAGES] {
        let w = 2.0 * std::f32::consts::PI * tone_bin(tone) as f32 / NFFT as f32;
        out.extend((0..SYM).map(|n| TX_RMS * std::f32::consts::SQRT_2 * (w * n as f32).cos()));
    }
    out
}

/// Decodes the eight tones. `s` starts at the first tone. Returns None when
/// the best message does not stand clear of the runner-up.
pub fn decode(s: &[f32]) -> Option<u8> {
    decode_with(s, 0.0, 0.0)
}

/// As `decode`, and also None unless the message's eight tones hold at least a
/// third of the energy found at all sixteen tone frequencies. An
/// acknowledgement is one tone at a time; anything else that reaches here,
/// such as the other station's data, whose pilots sit on these very
/// frequencies, spreads its energy over all of them. Used in sessions, where
/// a station may hear data while it waits for an acknowledgement, and where a
/// false "accepted" would lose bytes. It costs nothing above about -10 dB SNR.
pub fn decode_strict(s: &[f32]) -> Option<u8> {
    decode_with(s, 1.0 / 3.0, 0.0)
}

/// As `decode_strict`, for an acknowledgement that arrives `cfo` Hz above
/// where it was sent.
pub fn decode_strict_at(s: &[f32], cfo: f32) -> Option<u8> {
    decode_with(s, 1.0 / 3.0, cfo)
}

fn decode_with(s: &[f32], share: f32, cfo: f32) -> Option<u8> {
    let turn = -2.0 * std::f32::consts::PI * cfo / crate::FS as f32;
    let fft = Fft::new(NFFT);
    let mut e = [[0f32; TONES]; TONE_SYMS];
    let mut x = vec![C::ZERO; NFFT];
    for (i, row) in e.iter_mut().enumerate() {
        let w = &s[i * SYM + NCP - BACKOFF..][..NFFT];
        for (j, (a, &b)) in x.iter_mut().zip(w).enumerate() {
            *a = if cfo == 0.0 { C::new(b, 0.0) } else { C::polar(b, turn * j as f32) };
        }
        fft.forward(&mut x);
        for (t, v) in row.iter_mut().enumerate() {
            *v = x[tone_bin(t as u8)].norm_sqr();
        }
    }
    let mut score: Vec<(f32, u8)> = codebook()
        .iter()
        .enumerate()
        .map(|(m, w)| ((0..TONE_SYMS).map(|i| e[i][w[i] as usize]).sum(), m as u8))
        .collect();
    score.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let total: f32 = e.iter().flatten().sum();
    if score[0].0 > 1.5 * score[1].0 && score[0].0 >= share * total {
        Some(score[0].1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_message_survives_heavy_noise() {
        let mut r = Rng::new(9);
        for m in 0..MESSAGES as u8 {
            let mut w = modulate(m);
            for v in w.iter_mut() {
                *v += 0.3 * r.gauss() as f32; // about -8 dB SNR in 3 kHz
            }
            assert_eq!(decode(&w[CHIRP_LEN..]), Some(m));
            assert_eq!(decode_strict(&w[CHIRP_LEN..]), Some(m));
        }
    }
    #[test]
    fn data_is_not_taken_for_an_acknowledgement() {
        // Whatever part of a data transmission lands where the tones should be.
        let mut ofdm = crate::ofdm::Ofdm::new();
        let mut r = Rng::new(5);
        let hdr: Vec<u8> = (0..crate::ofdm::HDR_CODED).map(|_| (r.next_u64() & 1) as u8).collect();
        for bps in [2, 4] {
            let bits: Vec<u8> = (0..crate::ofdm::payload_bits(125, bps)).map(|_| (r.next_u64() & 1) as u8).collect();
            let wave = ofdm.modulate(&hdr, &bits, 125, bps);
            for start in (0..wave.len() - TONE_SYMS * SYM).step_by(37) {
                assert_eq!(decode_strict(&wave[start..start + TONE_SYMS * SYM]), None, "at sample {start}");
            }
        }
    }
}
