//! Chirp preambles and their detector.
//!
//! Every transmission starts with a 160 ms linear sweep between 600 and
//! 2400 Hz. Data frames sweep upward and acknowledgements sweep downward, so
//! a station never mistakes one for the other.

use crate::{FS, TX_RMS};

pub const CHIRP_LEN: usize = 1280;
pub const F_LO: f32 = 600.0;
pub const F_HI: f32 = 2400.0;
/// A chirp is declared when the normalised correlation exceeds this.
pub const DETECT: f32 = 0.04;

fn phase(n: usize, up: bool) -> f32 {
    let t = n as f32 / FS as f32;
    let dur = CHIRP_LEN as f32 / FS as f32;
    let (f0, f1) = if up { (F_LO, F_HI) } else { (F_HI, F_LO) };
    2.0 * std::f32::consts::PI * (f0 * t + 0.5 * (f1 - f0) / dur * t * t)
}

/// The preamble waveform.
pub fn chirp(up: bool) -> Vec<f32> {
    (0..CHIRP_LEN)
        .map(|n| TX_RMS * std::f32::consts::SQRT_2 * phase(n, up).cos())
        .collect()
}

pub struct Detector {
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Detector {
    pub fn new(up: bool) -> Detector {
        Detector {
            cos: (0..CHIRP_LEN).map(|n| phase(n, up).cos()).collect(),
            sin: (0..CHIRP_LEN).map(|n| phase(n, up).sin()).collect(),
        }
    }

    /// Correlation of `x` (CHIRP_LEN samples) with the chirp, normalised by the
    /// energy of `x`: 1.0 for a clean chirp of any level and phase, near 0 for noise.
    pub fn rho(&self, x: &[f32]) -> f32 {
        let (mut c, mut s, mut e) = (0f32, 0f32, 0f32);
        for i in 0..CHIRP_LEN {
            c += x[i] * self.cos[i];
            s += x[i] * self.sin[i];
            e += x[i] * x[i];
        }
        (c * c + s * s) / (e * CHIRP_LEN as f32 / 2.0 + 1e-20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detector_tells_the_two_chirps_apart() {
        let up = Detector::new(true);
        assert!(up.rho(&chirp(true)) > 0.98);
        assert!(up.rho(&chirp(false)) < 0.02);
    }
}
