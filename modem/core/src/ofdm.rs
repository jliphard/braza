//! The data waveform: OFDM on real audio samples.
//!
//! 61 carriers 31.25 Hz apart occupy 562.5 to 2437.5 Hz. A symbol is 256
//! samples (32 ms) preceded by a 64-sample (8 ms) cyclic prefix. Every fourth
//! carrier is a pilot with a known value. A transmission is a whole number of
//! symbols; 270 data cells among its first 31 symbols carry the header.

use crate::cplx::C;
use crate::fft::Fft;
use crate::rng::Rng;
use crate::TX_RMS;
use std::collections::HashMap;

pub const NFFT: usize = 256;
pub const NCP: usize = 64;
pub const SYM: usize = NFFT + NCP;
/// FFT bin of the lowest carrier (562.5 Hz).
pub const BIN0: usize = 18;
pub const NUSED: usize = 61;
pub const PILOT_STEP: usize = 4;
pub const NPIL: usize = 16;
pub const NDAT: usize = NUSED - NPIL;
/// Symbols in a full frame (5 s).
pub const NSYM_FULL: usize = 125;
/// The header is spread over this many leading symbols of every transmission.
pub const HDR_SYMS: usize = 31;
pub const HDR_INFO: usize = 24;
pub const HDR_CODED: usize = 3 * (HDR_INFO + crate::fec::TAIL);
pub const HDR_REP: usize = 6;
pub const HDR_CELLS: usize = HDR_CODED * HDR_REP / 2;
/// The receiver starts each FFT this many samples early, inside the cyclic
/// prefix, so that a late timing estimate or an earlier path does no harm.
/// A symbol with this many times the frame's usual noise is treated as hit by a burst.
const BURST: f32 = 2.5;
pub const BACKOFF: usize = 24;
/// Bins above the signal (3000 to 3750 Hz) used to measure the noise level.
pub const NOISE_BINS: std::ops::Range<usize> = 96..121;
/// Ratio of SNR per carrier to SNR measured in a 3 kHz bandwidth.
pub const CELL_SNR_FACTOR: f32 = 3000.0 / (NUSED as f32 * 31.25);

const QPSK: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// 16-QAM level for the bit pairs 00, 01, 10, 11 (Gray coded), before scaling.
const QAM: [f32; 4] = [-3.0, -1.0, 3.0, 1.0];
const QAM_SCALE: f32 = 0.316_227_77; // 1 / sqrt(10)

fn is_pilot(carrier: usize) -> bool {
    carrier % PILOT_STEP == 0
}

/// Payload bits carried by a transmission of `nsym` symbols at `bps` bits per cell.
pub fn payload_bits(nsym: usize, bps: usize) -> usize {
    (nsym * NDAT - HDR_CELLS) * bps
}

struct Layout {
    pay_cells: Vec<u32>,
    perm: Vec<u32>,
}

/// What the receiver extracts from one transmission.
pub struct Soft {
    /// One value per coded header bit, the six repeats already added.
    pub header: Vec<f32>,
    /// One value per payload bit, in the order the sender supplied them.
    pub payload: Vec<f32>,
    /// Estimated SNR in dB, referred to a 3 kHz bandwidth.
    pub snr_db: f32,
}

pub struct Ofdm {
    fft: Fft,
    pilots: Vec<C>,
    data_carriers: Vec<usize>,
    hdr_cells: Vec<u32>,
    hdr_mask: Vec<bool>,
    layouts: HashMap<(usize, usize), Layout>,
    derot: Vec<C>,
    amp: f32,
}

impl Default for Ofdm {
    fn default() -> Self {
        Self::new()
    }
}

impl Ofdm {
    pub fn new() -> Ofdm {
        let mut r = Rng::new(0x0B7A_2A01);
        let pilots = (0..NSYM_FULL * NPIL)
            .map(|_| {
                let v = r.next_u64();
                C::new(
                    if v & 1 == 0 { QPSK } else { -QPSK },
                    if v & 2 == 0 { QPSK } else { -QPSK },
                )
            })
            .collect();
        let data_carriers: Vec<usize> = (0..NUSED).filter(|&c| !is_pilot(c)).collect();
        // Header cells: 270 of the data cells in the first 31 symbols.
        let mut r = Rng::new(0x0B7A_2A02);
        let mut idx: Vec<u32> = (0..(HDR_SYMS * NDAT) as u32).collect();
        r.shuffle(&mut idx);
        let mut hdr_cells = idx[..HDR_CELLS].to_vec();
        hdr_cells.sort();
        let mut hdr_mask = vec![false; HDR_SYMS * NDAT];
        for &c in &hdr_cells {
            hdr_mask[c as usize] = true;
        }
        let derot = (0..NUSED)
            .map(|c| {
                C::polar(
                    1.0,
                    2.0 * std::f32::consts::PI * ((BIN0 + c) * BACKOFF) as f32 / NFFT as f32,
                )
            })
            .collect();
        Ofdm {
            fft: Fft::new(NFFT),
            pilots,
            data_carriers,
            hdr_cells,
            hdr_mask,
            layouts: HashMap::new(),
            derot,
            amp: TX_RMS * (2.0 / NUSED as f32).sqrt(),
        }
    }

    fn layout(&mut self, nsym: usize, bps: usize) -> &Layout {
        let mask = &self.hdr_mask;
        self.layouts.entry((nsym, bps)).or_insert_with(|| {
            let pay_cells: Vec<u32> = (0..(nsym * NDAT) as u32)
                .filter(|&c| (c as usize) >= mask.len() || !mask[c as usize])
                .collect();
            let mut perm: Vec<u32> = (0..(pay_cells.len() * bps) as u32).collect();
            Rng::new(0x0B7A_2B00 + (nsym * 8 + bps) as u64).shuffle(&mut perm);
            Layout { pay_cells, perm }
        })
    }

    fn map(bits: &[u8], bps: usize) -> C {
        if bps == 2 {
            C::new(
                if bits[0] == 0 { QPSK } else { -QPSK },
                if bits[1] == 0 { QPSK } else { -QPSK },
            )
        } else {
            C::new(
                QAM[(2 * bits[0] + bits[1]) as usize] * QAM_SCALE,
                QAM[(2 * bits[2] + bits[3]) as usize] * QAM_SCALE,
            )
        }
    }

    /// Builds the audio for `nsym` symbols. `hdr_code` is the 90 coded header
    /// bits; `bits` are the payload bits, exactly `payload_bits(nsym, bps)` of them.
    pub fn modulate(&mut self, hdr_code: &[u8], bits: &[u8], nsym: usize, bps: usize) -> Vec<f32> {
        assert_eq!(hdr_code.len(), HDR_CODED);
        assert_eq!(bits.len(), payload_bits(nsym, bps));
        assert!(nsym >= HDR_SYMS && nsym <= NSYM_FULL);
        let mut cells = vec![C::ZERO; nsym * NDAT];
        for (i, &cell) in self.hdr_cells.iter().enumerate() {
            let b = [
                hdr_code[(2 * i) % HDR_CODED],
                hdr_code[(2 * i + 1) % HDR_CODED],
            ];
            cells[cell as usize] = Self::map(&b, 2);
        }
        let lay = self.layout(nsym, bps);
        let mut il = vec![0u8; bits.len()];
        for (i, &p) in lay.perm.iter().enumerate() {
            il[p as usize] = bits[i];
        }
        let pay_cells = lay.pay_cells.clone();
        for (i, &cell) in pay_cells.iter().enumerate() {
            cells[cell as usize] = Self::map(&il[i * bps..(i + 1) * bps], bps);
        }
        let mut out = Vec::with_capacity(nsym * SYM);
        let mut x = vec![C::ZERO; NFFT];
        for s in 0..nsym {
            x.iter_mut().for_each(|v| *v = C::ZERO);
            let mut d = 0;
            for c in 0..NUSED {
                let v = if is_pilot(c) {
                    self.pilots[s * NPIL + c / PILOT_STEP]
                } else {
                    d += 1;
                    cells[s * NDAT + d - 1]
                };
                x[BIN0 + c] = v.conj(); // forward FFT of the conjugate gives the inverse's real part
            }
            self.fft.forward(&mut x);
            let start = out.len();
            out.extend(x[NFFT - NCP..].iter().map(|v| v.re * self.amp));
            out.extend(x.iter().map(|v| v.re * self.amp));
            debug_assert_eq!(out.len() - start, SYM);
        }
        out
    }

    /// Carrier values for `nsym` symbols and, for each symbol, the noise power
    /// per carrier measured above the band.
    /// `s` starts at the first sample of the first symbol's cyclic prefix.
    fn grid(&self, s: &[f32], nsym: usize) -> (Vec<C>, Vec<f32>) {
        let norm = 1.0 / (self.amp * NFFT as f32 / 2.0);
        let mut y = Vec::with_capacity(nsym * NUSED);
        let mut noise = Vec::with_capacity(nsym);
        let mut x = vec![C::ZERO; NFFT];
        for i in 0..nsym {
            let w = &s[i * SYM + NCP - BACKOFF..][..NFFT];
            for (a, &b) in x.iter_mut().zip(w) {
                *a = C::new(b, 0.0);
            }
            self.fft.forward(&mut x);
            for c in 0..NUSED {
                y.push(x[BIN0 + c].scale(norm) * self.derot[c]);
            }
            let n: f32 = NOISE_BINS.map(|b| x[b].norm_sqr() * norm * norm).sum();
            noise.push(n / NOISE_BINS.len() as f32);
        }
        (y, noise)
    }

    /// Channel estimate for every carrier of every symbol: pilots averaged over
    /// three symbols, then interpolated linearly across frequency. Also returns
    /// the noise power per carrier implied by how far each pilot sits from its
    /// three-symbol average, which, unlike the out-of-band measurement, sees
    /// in-band interference such as echoes longer than the cyclic prefix. That
    /// too is given for each symbol.
    fn estimate(&self, y: &[C], nsym: usize) -> (Vec<C>, Vec<f32>) {
        let mut hp = vec![C::ZERO; nsym * NPIL];
        for s in 0..nsym {
            for p in 0..NPIL {
                hp[s * NPIL + p] = y[s * NUSED + p * PILOT_STEP] * self.pilots[s * NPIL + p].conj();
            }
        }
        let mut h = vec![C::ZERO; nsym * NUSED];
        let mut sm = [C::ZERO; NPIL];
        let mut resid = vec![0f32; nsym];
        for s in 0..nsym {
            let a = s.saturating_sub(1);
            let b = (s + 1).min(nsym - 1);
            for p in 0..NPIL {
                sm[p] = (hp[a * NPIL + p] + hp[s * NPIL + p] + hp[b * NPIL + p]).scale(1.0 / 3.0);
                // A pilot minus the mean of itself and two neighbours has 2/3 of the noise power.
                resid[s] += 1.5 * (hp[s * NPIL + p] - sm[p]).norm_sqr() / NPIL as f32;
            }
            for c in 0..NUSED {
                let i = (c / PILOT_STEP).min(NPIL - 2);
                let f = (c - i * PILOT_STEP) as f32 / PILOT_STEP as f32;
                h[s * NUSED + c] = sm[i].scale(1.0 - f) + sm[i + 1].scale(f);
            }
        }
        // The first and last symbols have only one neighbour each.
        if nsym >= 3 {
            resid[0] = resid[1];
            resid[nsym - 1] = resid[nsym - 2];
        }
        (h, resid)
    }

    /// Mean of `v` over the symbols not marked in `hit`.
    fn quiet_mean(v: &[f32], hit: &[bool]) -> f32 {
        let (mut sum, mut n) = (0.0f64, 0usize);
        for (x, h) in v.iter().zip(hit) {
            if !h {
                sum += *x as f64;
                n += 1;
            }
        }
        (sum / n.max(1) as f64) as f32
    }

    /// Noise power per carrier for each symbol, and which symbols a burst hit.
    ///
    /// The frame's noise is the larger of the two measurements, each averaged
    /// over the symbols that look ordinary. A symbol whose own measurement is
    /// more than `BURST` times that is given its own, larger, value, so that
    /// what it carries counts for little when the bits are decoded.
    fn noise(above: &[f32], inband: &[f32]) -> (Vec<f32>, Vec<bool>, f32) {
        let median = |v: &[f32]| {
            let mut s = v.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            s[s.len() / 2].max(1e-12)
        };
        let (ma, mi) = (median(above), median(inband));
        let hit: Vec<bool> = above
            .iter()
            .zip(inband)
            .map(|(a, i)| a / ma > BURST || i / mi > BURST)
            .collect();
        let (qa, qi) = (
            Self::quiet_mean(above, &hit).max(1e-12),
            Self::quiet_mean(inband, &hit).max(1e-12),
        );
        let base = qa.max(qi);
        let per = (0..above.len())
            .map(|s| {
                if hit[s] {
                    base * (above[s] / qa).max(inband[s] / qi)
                } else {
                    base
                }
            })
            .collect();
        (per, hit, base)
    }

    fn demap(z: C, w: f32, bps: usize, out: &mut Vec<f32>) {
        if bps == 2 {
            let a = 4.0 * QPSK;
            out.push(a * z.re * w);
            out.push(a * z.im * w);
        } else {
            for x in [z.re, z.im] {
                let d: [f32; 4] = std::array::from_fn(|i| (x - QAM[i] * QAM_SCALE).powi(2));
                out.push((d[2].min(d[3]) - d[0].min(d[1])) * w);
                out.push((d[1].min(d[3]) - d[0].min(d[2])) * w);
            }
        }
    }

    /// Equalised value and weight (|H|^2 / noise) of data cell `cell`.
    fn cell(&self, y: &[C], h: &[C], noise: &[f32], cell: usize) -> (C, f32) {
        let idx = (cell / NDAT) * NUSED + self.data_carriers[cell % NDAT];
        let g = h[idx].norm_sqr().max(1e-12);
        (
            (h[idx].conj() * y[idx]).scale(1.0 / g),
            g / noise[cell / NDAT].max(1e-12),
        )
    }

    /// Demodulates only the header, from the first `HDR_SYMS` symbols.
    pub fn header(&self, s: &[f32]) -> Vec<f32> {
        let (y, above) = self.grid(s, HDR_SYMS);
        let (h, inband) = self.estimate(&y, HDR_SYMS);
        let (per, _, _) = Self::noise(&above, &inband);
        self.header_soft(&y, &h, &per)
    }

    fn header_soft(&self, y: &[C], h: &[C], noise: &[f32]) -> Vec<f32> {
        let mut out = vec![0f32; HDR_CODED];
        let mut tmp = Vec::with_capacity(2);
        for (i, &cell) in self.hdr_cells.iter().enumerate() {
            let (z, w) = self.cell(y, h, noise, cell as usize);
            tmp.clear();
            Self::demap(z, w, 2, &mut tmp);
            out[(2 * i) % HDR_CODED] += tmp[0];
            out[(2 * i + 1) % HDR_CODED] += tmp[1];
        }
        out
    }

    /// Demodulates a whole transmission of `nsym` symbols.
    pub fn demodulate(&mut self, s: &[f32], nsym: usize, bps: usize) -> Soft {
        let (y, above) = self.grid(s, nsym);
        let (h, inband) = self.estimate(&y, nsym);
        let (per, hit, noise) = Self::noise(&above, &inband);
        let header = self.header_soft(&y, &h, &per);
        let lay = self.layout(nsym, bps);
        let (pay_cells, perm) = (lay.pay_cells.clone(), lay.perm.clone());
        let mut by_cell = Vec::with_capacity(pay_cells.len() * bps);
        for &cell in &pay_cells {
            let (z, w) = self.cell(&y, &h, &per, cell as usize);
            Self::demap(z, w, bps, &mut by_cell);
        }
        let payload = perm.iter().map(|&p| by_cell[p as usize]).collect();
        // Effective SNR: average the capacity of every data carrier, then invert.
        // Symbols hit by a burst are left out: the figure is used to choose
        // the next frame's level, and a burst says little about the next frame.
        let all_hit = hit.iter().all(|h| *h);
        let mut cap = 0.0f64;
        let mut n = 0usize;
        for sym in 0..nsym {
            if hit[sym] && !all_hit {
                continue;
            }
            for &c in &self.data_carriers {
                let g = h[sym * NUSED + c].norm_sqr();
                let gamma = (g - noise / 3.0).max(0.0) / noise.max(1e-12);
                cap += (1.0 + gamma as f64).log2();
                n += 1;
            }
        }
        let eff = (2f64.powf(cap / n as f64) - 1.0).max(1e-9) / CELL_SNR_FACTOR as f64;
        Soft {
            header,
            payload,
            snr_db: (10.0 * eff.log10()) as f32,
        }
    }
}
