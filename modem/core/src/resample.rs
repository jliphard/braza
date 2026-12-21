//! Sample-rate conversion between a sound card's rate and the modem's 8 kHz.
//!
//! Each direction is a low-pass filter at the sound card's rate and a cubic
//! interpolator. Going down, the filter comes first and removes what would
//! alias. Going up, it comes last and removes the images the interpolator leaves.

use std::collections::VecDeque;

/// Everything below this passes; the filter is down about 50 dB by 4 kHz.
const CUTOFF_HZ: f64 = 3850.0;
const TRANSITION_HZ: f64 = 300.0;

struct Lowpass {
    taps: Vec<f32>,
    hist: VecDeque<f32>,
}

impl Lowpass {
    fn new(rate: f64) -> Lowpass {
        // Hamming-windowed sinc; 3.3 * rate / transition taps, made odd.
        let n = ((3.3 * rate / TRANSITION_HZ) as usize) | 1;
        let mid = (n / 2) as f64;
        let fc = CUTOFF_HZ / rate;
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let k = i as f64 - mid;
                let sinc = if k == 0.0 {
                    2.0 * fc
                } else {
                    (2.0 * std::f64::consts::PI * fc * k).sin() / (std::f64::consts::PI * k)
                };
                sinc * (0.54
                    - 0.46 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Lowpass {
            taps: taps.iter().map(|&t| t as f32).collect(),
            hist: VecDeque::from(vec![0.0; n]),
        }
    }

    fn push(&mut self, x: f32) -> f32 {
        self.hist.pop_front();
        self.hist.push_back(x);
        let (a, b) = self.hist.as_slices();
        let mut acc = 0.0f32;
        for (h, t) in a.iter().chain(b).zip(&self.taps) {
            acc += h * t;
        }
        acc
    }
}

/// Streaming cubic (Catmull-Rom) interpolation by an arbitrary ratio.
struct Interp {
    step: f64, // input samples per output sample
    pos: f64,  // the next output lies between buf[floor(pos) + 1] and buf[floor(pos) + 2]
    buf: VecDeque<f32>,
}

impl Interp {
    fn new(in_rate: f64, out_rate: f64) -> Interp {
        Interp {
            step: in_rate / out_rate,
            pos: 0.0,
            buf: VecDeque::from(vec![0.0; 3]),
        }
    }

    fn push(&mut self, x: f32, out: &mut Vec<f32>) {
        self.buf.push_back(x);
        while (self.pos.floor() as usize) + 3 < self.buf.len() {
            let i = self.pos.floor() as usize;
            let t = (self.pos - i as f64) as f32;
            let (p0, p1, p2, p3) = (
                self.buf[i],
                self.buf[i + 1],
                self.buf[i + 2],
                self.buf[i + 3],
            );
            out.push(
                p1 + 0.5
                    * t
                    * (p2 - p0
                        + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3
                            + t * (3.0 * (p1 - p2) + p3 - p0))),
            );
            self.pos += self.step;
        }
        let drop = (self.pos.floor() as usize).min(self.buf.len());
        self.buf.drain(..drop);
        self.pos -= drop as f64;
    }
}

/// Sound-card rate down to 8 kHz.
pub struct Down {
    lp: Lowpass,
    rs: Interp,
}

impl Down {
    pub fn new(device_rate: f64) -> Down {
        Down {
            lp: Lowpass::new(device_rate),
            rs: Interp::new(device_rate, crate::FS as f64),
        }
    }
    pub fn push(&mut self, x: &[f32], out: &mut Vec<f32>) {
        for &v in x {
            let f = self.lp.push(v);
            self.rs.push(f, out);
        }
    }
}

/// 8 kHz up to the sound-card rate.
pub struct Up {
    rs: Interp,
    lp: Lowpass,
    tmp: Vec<f32>,
}

impl Up {
    pub fn new(device_rate: f64) -> Up {
        Up {
            rs: Interp::new(crate::FS as f64, device_rate),
            lp: Lowpass::new(device_rate),
            tmp: Vec::new(),
        }
    }
    pub fn push(&mut self, x: &[f32], out: &mut Vec<f32>) {
        for &v in x {
            self.tmp.clear();
            self.rs.push(v, &mut self.tmp);
            for &u in &self.tmp {
                out.push(self.lp.push(u));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f64, hz: f64, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * hz * i as f64 / rate).sin() as f32)
            .collect()
    }
    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn up_then_down_preserves_the_modem_band() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for hz in [600.0, 1500.0, 2400.0] {
                let x = tone(8000.0, hz, 16_000);
                let (mut up, mut down) = (Up::new(rate), Down::new(rate));
                let (mut mid, mut y) = (Vec::new(), Vec::new());
                up.push(&x, &mut mid);
                down.push(&mid, &mut y);
                assert!((mid.len() as f64 / x.len() as f64 - rate / 8000.0).abs() < 0.01);
                assert!((y.len() as i64 - x.len() as i64).abs() < 400);
                let level = rms(&y[4000..12_000]) / rms(&x[4000..12_000]);
                assert!(
                    (0.7..1.05).contains(&level),
                    "{rate} Hz card, {hz} Hz tone: level {level}"
                );
            }
        }
    }

    #[test]
    fn down_rejects_what_would_alias() {
        let x = tone(48_000.0, 5000.0, 96_000); // would fold to 3 kHz
        let mut y = Vec::new();
        Down::new(48_000.0).push(&x, &mut y);
        assert!(rms(&y[2000..]) < 0.01);
    }
}
