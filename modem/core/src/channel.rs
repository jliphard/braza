//! A simulated HF channel for real audio samples.
//!
//! Two equal-power paths, the second delayed, each multiplied by its own
//! slowly varying complex gain with a Gaussian Doppler spectrum (the Watterson
//! model), followed by white Gaussian noise. A complex gain can only act on a
//! complex signal, so the input is first turned into its analytic signal with
//! a Hilbert filter.

use crate::rng::Rng;
use crate::{FS, TX_RMS};
use std::collections::VecDeque;

const HILBERT_HALF: usize = 63;
const FADE_TAPS: usize = 129;
/// Fading gains are generated at this many times the Doppler spread.
const FADE_OVERSAMPLE: f64 = 32.0;

/// One path's gain: complex white noise through a Gaussian filter, then
/// linear interpolation up to the audio rate. Mean power 1/2.
struct Fade {
    rng: Rng,
    coef: Vec<f64>,
    hist: VecDeque<(f64, f64)>,
    cur: (f64, f64),
    next: (f64, f64),
    frac: f64,
    step: f64,
}

impl Fade {
    fn new(doppler_hz: f64, seed: u64) -> Fade {
        // Filter shape exp(-pi^2 i^2 / 1024): a Doppler spectrum whose two-sigma
        // width is 1/32 of the tap rate.
        let c = (FADE_TAPS / 2) as f64;
        let mut coef: Vec<f64> = (0..FADE_TAPS)
            .map(|i| {
                (-(std::f64::consts::PI * (i as f64 - c)).powi(2)
                    / (FADE_OVERSAMPLE * FADE_OVERSAMPLE))
                    .exp()
            })
            .collect();
        let norm = (0.25 / coef.iter().map(|v| v * v).sum::<f64>()).sqrt();
        coef.iter_mut().for_each(|v| *v *= norm);
        let mut f = Fade {
            rng: Rng::new(seed),
            coef,
            hist: VecDeque::with_capacity(FADE_TAPS),
            cur: (0.0, 0.0),
            next: (0.0, 0.0),
            frac: 0.0,
            step: FADE_OVERSAMPLE * doppler_hz / FS as f64,
        };
        for _ in 0..FADE_TAPS {
            let w = (f.rng.gauss(), f.rng.gauss());
            f.hist.push_back(w);
        }
        f.cur = f.tap();
        f.next = f.tap();
        f
    }

    fn tap(&mut self) -> (f64, f64) {
        self.hist.pop_front();
        let w = (self.rng.gauss(), self.rng.gauss());
        self.hist.push_back(w);
        let mut acc = (0.0, 0.0);
        for (h, c) in self.hist.iter().zip(&self.coef) {
            acc.0 += h.0 * c;
            acc.1 += h.1 * c;
        }
        acc
    }

    fn sample(&mut self) -> (f32, f32) {
        let v = (
            self.cur.0 + (self.next.0 - self.cur.0) * self.frac,
            self.cur.1 + (self.next.1 - self.cur.1) * self.frac,
        );
        self.frac += self.step;
        while self.frac >= 1.0 {
            self.frac -= 1.0;
            self.cur = self.next;
            self.next = self.tap();
        }
        (v.0 as f32, v.1 as f32)
    }
}

pub struct Watterson {
    hilbert: Vec<f32>,
    input: VecDeque<f32>,
    delayed: VecDeque<(f32, f32)>,
    fades: Option<(Fade, Fade)>,
    noise: Rng,
    sigma: f32,
    /// Frequency offset: radians per sample, and the running phase.
    turn: f32,
    phase: f32,
}

impl Watterson {
    /// `snr_db` is measured in a 3 kHz bandwidth against a signal at `TX_RMS`.
    /// `doppler_hz` is the two-sigma Doppler spread; zero gives a steady single
    /// path. Two channels built with the same `fade_seed` fade identically.
    pub fn new(
        snr_db: f32,
        doppler_hz: f32,
        delay_ms: f32,
        fade_seed: u64,
        noise_seed: u64,
    ) -> Watterson {
        let hilbert = (0..2 * HILBERT_HALF + 1)
            .map(|i| {
                let k = i as i32 - HILBERT_HALF as i32;
                if k % 2 == 0 {
                    0.0
                } else {
                    let w =
                        0.54 + 0.46 * (std::f32::consts::PI * k as f32 / HILBERT_HALF as f32).cos();
                    2.0 / (std::f32::consts::PI * k as f32) * w
                }
            })
            .collect();
        let delay = ((delay_ms / 1000.0 * FS as f32).round() as usize).max(1);
        let power = TX_RMS * TX_RMS;
        Watterson {
            hilbert,
            input: VecDeque::from(vec![0.0; 2 * HILBERT_HALF + 1]),
            delayed: VecDeque::from(vec![(0.0, 0.0); delay]),
            fades: (doppler_hz > 0.0).then(|| {
                (
                    Fade::new(doppler_hz as f64, fade_seed),
                    Fade::new(doppler_hz as f64, fade_seed + 1),
                )
            }),
            noise: Rng::new(noise_seed),
            sigma: (power * (FS as f32 / 6000.0) / 10f32.powf(snr_db / 10.0)).sqrt(),
            turn: 0.0,
            phase: 0.0,
        }
    }

    /// Shifts everything that passes through by `hz`, as two radios tuned
    /// that far apart would. Zero, the default, leaves the signal alone.
    pub fn set_offset(&mut self, hz: f32) {
        self.turn = 2.0 * std::f32::consts::PI * hz / FS as f32;
    }

    pub fn process(&mut self, x: &[f32], y: &mut [f32]) {
        for (xi, yo) in x.iter().zip(y.iter_mut()) {
            self.input.pop_front();
            self.input.push_back(*xi);
            // Newest input is at the back; filter tap k applies to x[n - 63 - k].
            let i = self.input[HILBERT_HALF];
            let mut q = 0.0f32;
            for (k, h) in self.hilbert.iter().enumerate() {
                if *h != 0.0 {
                    q += h * self.input[2 * HILBERT_HALF - k];
                }
            }
            let (i, q) = if self.turn != 0.0 {
                self.phase = (self.phase + self.turn) % (2.0 * std::f32::consts::PI);
                let (sn, cs) = self.phase.sin_cos();
                (i * cs - q * sn, i * sn + q * cs)
            } else {
                (i, q)
            };
            let old = self.delayed.pop_front().unwrap();
            self.delayed.push_back((i, q));
            let s = match &mut self.fades {
                Some((a, b)) => {
                    let (h1, h2) = (a.sample(), b.sample());
                    h1.0 * i - h1.1 * q + h2.0 * old.0 - h2.1 * old.1
                }
                None => i,
            };
            *yo = s + self.sigma * self.noise.gauss() as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fading_paths_have_half_power_each() {
        let mut f = Fade::new(1.0, 3);
        let n = 4_000_000;
        let p: f64 = (0..n)
            .map(|_| {
                let v = f.sample();
                (v.0 * v.0 + v.1 * v.1) as f64
            })
            .sum::<f64>()
            / n as f64;
        assert!((p - 0.5).abs() < 0.1, "power {p}");
    }
    #[test]
    fn faded_tone_keeps_its_average_power() {
        let mut ch = Watterson::new(60.0, 2.0, 1.0, 5, 6);
        let x: Vec<f32> = (0..FS * 400)
            .map(|n| {
                TX_RMS
                    * 1.4142135
                    * (2.0 * std::f32::consts::PI * 1500.0 * n as f32 / FS as f32).cos()
            })
            .collect();
        let mut y = vec![0.0; x.len()];
        ch.process(&x, &mut y);
        let p: f64 =
            y[1000..].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / (y.len() - 1000) as f64;
        let want = (TX_RMS * TX_RMS) as f64;
        assert!((p / want - 1.0).abs() < 0.25, "ratio {}", p / want);
    }
}
