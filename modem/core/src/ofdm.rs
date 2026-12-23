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
pub const BACKOFF: usize = 24;
/// A symbol with this many times the frame's usual noise is treated as hit by a burst.
const BURST: f32 = 2.5;
/// A carrier with this many times the usual noise is treated as hit by an interfering signal.
const JAMMED: f32 = 2.0;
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

/// Arrangements of payload bits on cells (see `Ofdm::arrangement`).
pub const ARRANGEMENTS: usize = 4;

/// Half-widths, in seconds, of the spreads of path delay the channel
/// estimate is fitted for. The receiver tries each and keeps the one that
/// predicts the pilots best.
const DELAY_HALF_WIDTHS: [f64; 4] = [0.4e-3, 1.2e-3, 2.5e-3, 4.5e-3];
/// Noise power assumed at a pilot, relative to the channel's, when fitting.
const FIT_NOISE: f64 = 0.05;

/// Turns the channel measured at the pilots into the channel at every
/// carrier, for channels whose paths lie within one spread of delay. It is
/// the linear estimate with the least mean squared error for paths anywhere
/// in that spread: narrower spreads average more noise away, wider ones
/// follow a channel that changes faster across frequency.
struct Fit {
    /// Carrier values from pilot values, NUSED rows of NPIL.
    carriers: Vec<f32>,
    /// Pilot values from pilot values, NPIL rows of NPIL.
    pilots: Vec<f32>,
}

impl Fit {
    fn new(half_width: f64) -> Fit {
        // Correlation of the channel at two frequencies `df` apart, for paths
        // spread evenly over delays from -half_width to +half_width.
        let corr = |df: f64| {
            let x = std::f64::consts::PI * 2.0 * half_width * df;
            if x.abs() < 1e-9 { 1.0 } else { x.sin() / x }
        };
        let spacing = crate::FS as f64 / NFFT as f64;
        let n = NPIL;
        // Invert (R + noise I) by Gauss-Jordan elimination; it is symmetric
        // and positive definite.
        let mut a = vec![0f64; n * 2 * n];
        for i in 0..n {
            for j in 0..n {
                a[i * 2 * n + j] = corr((i as f64 - j as f64) * PILOT_STEP as f64 * spacing) + if i == j { FIT_NOISE } else { 0.0 };
            }
            a[i * 2 * n + n + i] = 1.0;
        }
        for i in 0..n {
            let big = (i..n).max_by(|&x, &y| a[x * 2 * n + i].abs().total_cmp(&a[y * 2 * n + i].abs())).unwrap();
            for k in 0..2 * n {
                a.swap(i * 2 * n + k, big * 2 * n + k);
            }
            let d = a[i * 2 * n + i];
            for k in 0..2 * n {
                a[i * 2 * n + k] /= d;
            }
            for r in 0..n {
                if r != i {
                    let f = a[r * 2 * n + i];
                    for k in 0..2 * n {
                        a[r * 2 * n + k] -= f * a[i * 2 * n + k];
                    }
                }
            }
        }
        let inv = |i: usize, j: usize| a[i * 2 * n + n + j];
        let row = |at: f64| -> Vec<f32> {
            (0..n)
                .map(|j| (0..n).map(|k| corr((at - (k * PILOT_STEP) as f64) * spacing) * inv(k, j)).sum::<f64>() as f32)
                .collect()
        };
        Fit {
            carriers: (0..NUSED).flat_map(|c| row(c as f64)).collect(),
            pilots: (0..n).flat_map(|p| row((p * PILOT_STEP) as f64)).collect(),
        }
    }
}

pub struct Ofdm {
    fits: Vec<Fit>,
    fft: Fft,
    pilots: Vec<C>,
    data_carriers: Vec<usize>,
    hdr_cells: Vec<u32>,
    hdr_mask: Vec<bool>,
    layouts: HashMap<(usize, usize, usize), Layout>,
    /// Which arrangement of payload bits on cells the next transmission made
    /// or read uses, 0 to `ARRANGEMENTS` - 1. Chase repeats step through
    /// them, so that bits which sat under a narrow interfering signal the
    /// first time sit elsewhere the next. Everything else uses 0.
    pub arrangement: usize,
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
            fits: DELAY_HALF_WIDTHS.iter().map(|w| Fit::new(*w)).collect(),
            fft: Fft::new(NFFT),
            pilots,
            data_carriers,
            hdr_cells,
            hdr_mask,
            layouts: HashMap::new(),
            arrangement: 0,
            derot,
            amp: TX_RMS * (2.0 / NUSED as f32).sqrt(),
        }
    }

    fn layout(&mut self, nsym: usize, bps: usize) -> &Layout {
        let mask = &self.hdr_mask;
        let arr = self.arrangement % ARRANGEMENTS;
        self.layouts.entry((nsym, bps, arr)).or_insert_with(|| {
            let pay_cells: Vec<u32> = (0..(nsym * NDAT) as u32)
                .filter(|&c| (c as usize) >= mask.len() || !mask[c as usize])
                .collect();
            let mut perm: Vec<u32> = (0..(pay_cells.len() * bps) as u32).collect();
            Rng::new(0x0B7A_2B00 + (nsym * 8 + bps) as u64 + 0x1_0000 * arr as u64).shuffle(&mut perm);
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
    /// three symbols, then fitted across frequency (see `Fit`).
    ///
    /// The fit is made for several spreads of path delay. For each, every
    /// pilot is predicted from the other fifteen, and the spread whose
    /// predictions come closest over the whole transmission is used.
    ///
    /// Also returns, for each symbol and pilot, the noise power per carrier
    /// implied by how far the pilot sits from its three-symbol average. Unlike
    /// the measurement above the band, this sees interference inside it. And
    /// it returns each pilot's noise relative to the others': 1 for an
    /// ordinary pilot, more for one sitting under an interfering signal. Such
    /// a pilot is left out of the channel estimate, which is interpolated
    /// across it from its neighbours.
    fn estimate(&self, y: &[C], nsym: usize) -> (Vec<C>, Vec<f32>, [f32; NPIL]) {
        let mut hp = vec![C::ZERO; nsym * NPIL];
        for s in 0..nsym {
            for p in 0..NPIL {
                hp[s * NPIL + p] = y[s * NUSED + p * PILOT_STEP] * self.pilots[s * NPIL + p].conj();
            }
        }
        let mut sm = vec![C::ZERO; nsym * NPIL];
        let mut resid = vec![0f32; nsym * NPIL];
        for s in 0..nsym {
            let a = s.saturating_sub(1);
            let b = (s + 1).min(nsym - 1);
            for p in 0..NPIL {
                let i = s * NPIL + p;
                sm[i] = (hp[a * NPIL + p] + hp[i] + hp[b * NPIL + p]).scale(1.0 / 3.0);
                // A pilot minus the mean of itself and two neighbours has 2/3 of the noise power.
                resid[i] = 1.5 * (hp[i] - sm[i]).norm_sqr();
            }
        }
        // The first and last symbols have only one neighbour each.
        if nsym >= 3 {
            for p in 0..NPIL {
                resid[p] = resid[NPIL + p];
                resid[(nsym - 1) * NPIL + p] = resid[(nsym - 2) * NPIL + p];
            }
        }
        let mut per_pilot = [0f32; NPIL];
        for (i, r) in resid.iter().enumerate() {
            per_pilot[i % NPIL] += r / nsym as f32;
        }
        let mut sorted = per_pilot;
        sorted.sort_by(|a, b| a.total_cmp(b));
        let median = sorted[NPIL / 2].max(1e-12);
        let ok: Vec<bool> = per_pilot.iter().map(|v| v / median <= JAMMED).collect();
        let usual = (0..NPIL).filter(|&p| ok[p]).map(|p| per_pilot[p]).sum::<f32>()
            / ok.iter().filter(|o| **o).count().max(1) as f32;
        let mut factor = [1f32; NPIL];
        for p in 0..NPIL {
            if !ok[p] {
                factor[p] = per_pilot[p] / usual.max(1e-12);
            }
        }
        // For a pilot under interference, the nearest sound pilots on each side.
        let near: Vec<(usize, usize, f32)> = (0..NPIL)
            .map(|p| {
                if ok[p] {
                    return (p, p, 0.0);
                }
                let lo = (0..p).rev().find(|&q| ok[q]);
                let hi = (p + 1..NPIL).find(|&q| ok[q]);
                match (lo, hi) {
                    (Some(l), Some(h)) => (l, h, (p - l) as f32 / (h - l) as f32),
                    (Some(l), None) => (l, l, 0.0),
                    (None, Some(h)) => (h, h, 0.0),
                    (None, None) => (p, p, 0.0),
                }
            })
            .collect();
        let mut rows = vec![C::ZERO; nsym * NPIL];
        for s in 0..nsym {
            for p in 0..NPIL {
                let (l, u, f) = near[p];
                rows[s * NPIL + p] = sm[s * NPIL + l].scale(1.0 - f) + sm[s * NPIL + u].scale(f);
            }
        }
        // The paths' mean delay shows as a steady turn of phase from one
        // pilot to the next. Take it out, so that the delays left lie either
        // side of zero, and put it back afterwards.
        let mut turn = C::ZERO;
        for s in 0..nsym {
            for p in 0..NPIL - 1 {
                turn += rows[s * NPIL + p + 1] * rows[s * NPIL + p].conj();
            }
        }
        let step = turn.im.atan2(turn.re);
        for s in 0..nsym {
            for p in 0..NPIL {
                rows[s * NPIL + p] = rows[s * NPIL + p] * C::polar(1.0, -step * p as f32);
            }
        }
        // Which spread of delay predicts each pilot best from the others?
        // For a fit of this kind, the error of the prediction made without a
        // pilot is the error made with it, divided by one minus the weight
        // the pilot has on itself.
        let mut best = (f32::MAX, 0);
        for (k, fit) in self.fits.iter().enumerate() {
            let mut err = 0f32;
            for s in 0..nsym {
                let r = &rows[s * NPIL..(s + 1) * NPIL];
                for p in 0..NPIL {
                    let w = &fit.pilots[p * NPIL..(p + 1) * NPIL];
                    let mut v = C::ZERO;
                    for (q, x) in r.iter().enumerate() {
                        v += x.scale(w[q]);
                    }
                    err += (r[p] - v).norm_sqr() / (1.0 - w[p]).powi(2);
                }
            }
            if err < best.0 {
                best = (err, k);
            }
        }
        let fit = &self.fits[best.1];
        let back: Vec<C> = (0..NUSED).map(|c| C::polar(1.0, step * c as f32 / PILOT_STEP as f32)).collect();
        let mut h = vec![C::ZERO; nsym * NUSED];
        for s in 0..nsym {
            let r = &rows[s * NPIL..(s + 1) * NPIL];
            for c in 0..NUSED {
                let w = &fit.carriers[c * NPIL..(c + 1) * NPIL];
                let mut v = C::ZERO;
                for (q, x) in r.iter().enumerate() {
                    v += x.scale(w[q]);
                }
                h[s * NUSED + c] = v * back[c];
            }
        }
        (h, resid, factor)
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
    /// what it carries counts for little when the bits are decoded. Pilots
    /// under an interfering signal are left out throughout.
    fn noise(above: &[f32], resid: &[f32], pilot: &[f32; NPIL]) -> (Vec<f32>, Vec<bool>, f32) {
        let sound = pilot.iter().filter(|f| **f == 1.0).count().max(1) as f32;
        let inband: Vec<f32> = resid
            .chunks(NPIL)
            .map(|r| (0..NPIL).filter(|&p| pilot[p] == 1.0).map(|p| r[p]).sum::<f32>() / sound)
            .collect();
        let median = |v: &[f32]| {
            let mut s = v.to_vec();
            s.sort_by(|a, b| a.total_cmp(b));
            s[s.len() / 2].max(1e-12)
        };
        let (ma, mi) = (median(above), median(&inband));
        let hit: Vec<bool> = above
            .iter()
            .zip(&inband)
            .map(|(a, i)| a / ma > BURST || i / mi > BURST)
            .collect();
        let (qa, qi) = (
            Self::quiet_mean(above, &hit).max(1e-12),
            Self::quiet_mean(&inband, &hit).max(1e-12),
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

    /// Each carrier's noise relative to the usual, as far as the pilots show it:
    /// interpolated between the pilots on either side.
    fn carriers_from_pilots(pilot: &[f32; NPIL]) -> Vec<f32> {
        (0..NUSED)
            .map(|c| {
                let i = (c / PILOT_STEP).min(NPIL - 2);
                let f = (c - i * PILOT_STEP) as f32 / PILOT_STEP as f32;
                pilot[i] * (1.0 - f) + pilot[i + 1] * f
            })
            .collect()
    }

    /// Squared distance from `z` to the nearest point of the constellation.
    fn miss(z: C, bps: usize) -> f32 {
        let axis = |x: f32| {
            if bps == 2 {
                (x.abs() - QPSK).powi(2)
            } else {
                QAM.iter()
                    .map(|l| (x - l * QAM_SCALE).powi(2))
                    .fold(f32::MAX, f32::min)
            }
        };
        axis(z.re) + axis(z.im)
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

    /// Equalised value and weight (|H|^2 / noise) of data cell `cell`. The
    /// noise is the symbol's, times the carrier's factor.
    fn cell(&self, y: &[C], h: &[C], noise: &[f32], carrier: &[f32], cell: usize) -> (C, f32) {
        let c = self.data_carriers[cell % NDAT];
        let idx = (cell / NDAT) * NUSED + c;
        let g = h[idx].norm_sqr().max(1e-12);
        (
            (h[idx].conj() * y[idx]).scale(1.0 / g),
            // Capped at 40 dB: digital silence must not turn into unbounded confidence.
            (g / (noise[cell / NDAT] * carrier[c]).max(1e-12)).min(1e4),
        )
    }

    /// Demodulates only the header, from the first `HDR_SYMS` symbols.
    pub fn header(&self, s: &[f32]) -> Vec<f32> {
        let (y, above) = self.grid(s, HDR_SYMS);
        let (h, resid, pilot) = self.estimate(&y, HDR_SYMS);
        let (per, _, _) = Self::noise(&above, &resid, &pilot);
        self.header_soft(&y, &h, &per, &Self::carriers_from_pilots(&pilot))
    }

    fn header_soft(&self, y: &[C], h: &[C], noise: &[f32], carrier: &[f32]) -> Vec<f32> {
        let mut out = vec![0f32; HDR_CODED];
        let mut tmp = Vec::with_capacity(2);
        for (i, &cell) in self.hdr_cells.iter().enumerate() {
            let (z, w) = self.cell(y, h, noise, carrier, cell as usize);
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
        let (h, resid, pilot) = self.estimate(&y, nsym);
        let (per, hit, noise) = Self::noise(&above, &resid, &pilot);
        let lay = self.layout(nsym, bps);
        let (pay_cells, perm) = (lay.pay_cells.clone(), lay.perm.clone());
        // Noise on each carrier, from how far its cells land from the nearest
        // constellation point. The pilots are 125 Hz apart and can miss a
        // narrow interfering signal; this cannot. A carrier well above the
        // usual is weighed down accordingly.
        let ones = vec![1f32; NUSED];
        let mut off = vec![0f32; NUSED];
        let mut count = vec![0u32; NUSED];
        let cells = self.hdr_cells.iter().map(|c| (*c, 2)).chain(pay_cells.iter().map(|c| (*c, bps)));
        for (cell, b) in cells {
            let sym = cell as usize / NDAT;
            if hit[sym] {
                continue;
            }
            let c = self.data_carriers[cell as usize % NDAT];
            let (z, _) = self.cell(&y, &h, &per, &ones, cell as usize);
            off[c] += Self::miss(z, b) * h[sym * NUSED + c].norm_sqr();
            count[c] += 1;
        }
        let mut seen: Vec<f32> = (0..NUSED)
            .filter(|&c| count[c] > 0)
            .map(|c| off[c] / count[c] as f32)
            .collect();
        seen.sort_by(|a, b| a.total_cmp(b));
        let usual = seen.get(seen.len() / 2).copied().unwrap_or(1.0).max(1e-12);
        let mut carrier = Self::carriers_from_pilots(&pilot);
        for c in 0..NUSED {
            if count[c] > 0 {
                let r = off[c] / count[c] as f32 / usual;
                if r > JAMMED {
                    carrier[c] = carrier[c].max(r);
                }
            }
        }
        let header = self.header_soft(&y, &h, &per, &carrier);
        let mut by_cell = Vec::with_capacity(pay_cells.len() * bps);
        for &cell in &pay_cells {
            let (z, w) = self.cell(&y, &h, &per, &carrier, cell as usize);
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
                let gamma = (g - noise / 3.0).max(0.0) / (noise * carrier[c]).max(1e-12);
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
