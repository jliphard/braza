//! Radix-2 fast Fourier transform for one fixed power-of-two size.

use crate::cplx::C;

pub struct Fft {
    n: usize,
    rev: Vec<usize>,
    tw: Vec<C>,
}

impl Fft {
    pub fn new(n: usize) -> Fft {
        assert!(n.is_power_of_two());
        let bits = n.trailing_zeros();
        let rev = (0..n)
            .map(|i| i.reverse_bits() >> (usize::BITS - bits))
            .collect();
        let tw = (0..n / 2)
            .map(|k| C::polar(1.0, -2.0 * std::f32::consts::PI * k as f32 / n as f32))
            .collect();
        Fft { n, rev, tw }
    }

    /// In place: out[k] = sum over n of in[n] * exp(-2 pi i k n / N). No scaling.
    pub fn forward(&self, x: &mut [C]) {
        assert_eq!(x.len(), self.n);
        for i in 0..self.n {
            let j = self.rev[i];
            if j > i {
                x.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= self.n {
            let step = self.n / len;
            for start in (0..self.n).step_by(len) {
                for k in 0..len / 2 {
                    let w = self.tw[k * step];
                    let a = x[start + k];
                    let b = x[start + k + len / 2] * w;
                    x[start + k] = a + b;
                    x[start + k + len / 2] = a - b;
                }
            }
            len *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_tone_lands_in_its_bin() {
        let n = 256;
        let f = Fft::new(n);
        let mut x: Vec<C> = (0..n)
            .map(|i| {
                C::new(
                    (2.0 * std::f32::consts::PI * 48.0 * i as f32 / n as f32).cos(),
                    0.0,
                )
            })
            .collect();
        f.forward(&mut x);
        assert!((x[48].re - 128.0).abs() < 1e-2 && x[48].im.abs() < 1e-2);
        assert!(x[47].norm_sqr() < 1e-3 && x[49].norm_sqr() < 1e-3);
    }
}
