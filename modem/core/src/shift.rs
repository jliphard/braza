//! Moving a recording in frequency.
//!
//! A live receiver follows a signal up to about 94 Hz from where it should
//! be, which is more than a radio's dial is ever wrong by. A recording made
//! on a cheap software receiver can be further out than that: 20 parts in a
//! million at 7 MHz is 140 Hz. A recording is in no hurry, so it can be moved
//! and read again.

use crate::cplx::C;
use crate::FS;

const TAPS: usize = 255;
/// Half the width kept either side of the band's centre, Hz: the signal's own
/// 940 Hz, and room for it to be 400 Hz out.
const KEEP_HZ: f32 = 1450.0;
const CENTRE_HZ: f32 = 1500.0;

/// `s`, at 8 kHz, with everything in it `hz` higher in frequency.
///
/// Only the part of the spectrum within 1450 Hz of 1500 Hz survives, which
/// is where a transmission is, wherever in reach it sits.
pub fn shifted(s: &[f32], hz: f32) -> Vec<f32> {
    let tau = 2.0 * std::f32::consts::PI;
    let half = (TAPS / 2) as isize;
    let fc = KEEP_HZ / FS as f32;
    let lowpass: Vec<f32> = (0..TAPS as isize)
        .map(|k| {
            let n = (k - half) as f32;
            let sinc = if n == 0.0 { 2.0 * fc } else { (tau * fc * n).sin() / (std::f32::consts::PI * n) };
            sinc * (0.54 - 0.46 * (tau * k as f32 / (TAPS - 1) as f32).cos())
        })
        .collect();
    // Phases are kept in double precision and wrapped: a recording is
    // hundreds of thousands of samples long, and single precision would not
    // know where in its turn the last of them is.
    let turn = |hz: f32, n: usize| ((hz as f64 * n as f64 / FS as f64).fract() * std::f64::consts::TAU) as f32;
    let mixed: Vec<C> = s.iter().enumerate().map(|(n, &v)| C::polar(v, -turn(CENTRE_HZ, n))).collect();
    (0..s.len() as isize)
        .map(|n| {
            let mut acc = C::ZERO;
            let from = (n - half).max(0);
            let to = (n + half).min(s.len() as isize - 1);
            for i in from..=to {
                acc += mixed[i as usize].scale(lowpass[(i - n + half) as usize]);
            }
            // Twice the real part: the other half of a real signal's spectrum
            // was thrown away with the image.
            2.0 * (acc * C::polar(1.0, turn(CENTRE_HZ + hz, n as usize))).re
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / FS as f32).sin()).collect()
    }

    /// Power of `s` at `hz`, relative to a full-scale sine.
    fn at(s: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0f32, 0f32);
        for (i, v) in s.iter().enumerate() {
            let p = 2.0 * std::f32::consts::PI * hz * i as f32 / FS as f32;
            re += v * p.cos();
            im += v * p.sin();
        }
        4.0 * (re * re + im * im) / (s.len() as f32 * s.len() as f32)
    }

    #[test]
    fn a_tone_moves_by_what_was_asked_and_keeps_its_size() {
        for (from, by) in [(600.0, 150.0), (1500.0, -146.5), (2400.0, 300.0), (900.0, -300.0)] {
            let out = shifted(&tone(from, 16000), by);
            let mid = &out[2000..14000];
            assert!((at(mid, from + by) - 1.0).abs() < 0.05, "{from} by {by}: {}", at(mid, from + by));
            assert!(at(mid, from) < 0.001, "{from} by {by}: the original is still there");
        }
    }

    #[test]
    fn moving_by_nothing_changes_nothing_in_the_band() {
        let x: Vec<f32> = tone(700.0, 8000).iter().zip(tone(2300.0, 8000)).map(|(a, b)| 0.5 * a + 0.3 * b).collect();
        let y = shifted(&x, 0.0);
        let worst = x[1000..7000].iter().zip(&y[1000..7000]).map(|(a, b)| (a - b).abs()).fold(0f32, f32::max);
        assert!(worst < 0.01, "{worst}");
    }
}
