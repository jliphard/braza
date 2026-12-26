//! A steady tone, sent to find out whether a path exists at all.
//!
//! A data transmission needs the signal about as strong as the noise across
//! the whole band it occupies. A steady tone can be found tens of decibels
//! below that: all of the transmitter's power is at one frequency, and a
//! receiver can look for it in a slice of spectrum one hertz wide. So ten
//! seconds of tone, between two identifications, tells a station with a
//! recording from a distant receiver
//!
//! - whether anything of its signal arrives there,
//! - how strong it is, and so whether data could be read,
//! - how far off frequency transmitter and receiver are from each other, and
//! - how much the path smears a single frequency, which is how fast it fades.
//!
//! The bands are full of steady tones: carriers, people tuning up, other
//! modes' pilots, most of them near the middle of the audio. So this one is
//! two notes, five seconds low and then five seconds high. Something that
//! happens to be at one of the two frequencies is not also at the other,
//! 800 Hz away, starting the moment the first stops.

use crate::cplx::C;
use crate::fec::{encode, send_order, viterbi, TAIL};
use crate::fft::Fft;
use crate::frame::{self, Kind, CONTROL_INFO};
use crate::ofdm::{payload_bits, Ofdm, HDR_INFO, HDR_SYMS, OFFSET_LEAD, SYM};
use crate::sync::{chirp, Detector, CHIRP_LEN, DETECT};
use crate::{FS, TX_RMS};

/// The two notes as sent, Hz: the low one first.
pub const NOTES_HZ: [f32; 2] = [1100.0, 1900.0];
/// How long each note lasts, samples.
pub const NOTE_LEN: usize = 5 * FS;
/// How long the tone lasts, samples.
pub const TONE_LEN: usize = 2 * NOTE_LEN;
/// Its peak. A data transmission's samples exceed this one time in a
/// thousand, so a radio set up for data sends the tone at about the most
/// it can, without being driven harder than data drives it.
pub const TONE_AMP: f32 = 0.32;
/// Quiet between the identifications and the tone, samples.
pub const GAP: usize = 6 * FS / 10;
/// The tone rises and falls over this many samples, so that it does not click.
const RAMP: usize = FS / 50;
/// How far from where they were sent the notes are looked for, Hz.
pub const REACH_HZ: f32 = 450.0;

/// How much stronger the tone is than a data transmission's average, dB.
pub fn advantage_db() -> f32 {
    10.0 * (TONE_AMP * TONE_AMP / 2.0 / (TX_RMS * TX_RMS)).log10()
}

fn id_frame(my_call: &str) -> Vec<f32> {
    let mut ofdm = Ofdm::new();
    let mut w = chirp(true);
    let code = encode(&frame::build_control(Kind::Id, "", my_call, 0));
    let order = send_order(CONTROL_INFO + TAIL);
    let bits: Vec<u8> = (0..payload_bits(HDR_SYMS, 2)).map(|i| code[order[i % order.len()] as usize]).collect();
    w.extend(ofdm.modulate(&encode(&frame::control_header_bits(Kind::Id)), &bits, HDR_SYMS, 2));
    w
}

/// Identification, tone, identification: the audio, and the span of samples
/// each of the three transmissions occupies.
pub fn transmit(my_call: &str) -> (Vec<f32>, Vec<(usize, usize)>) {
    let id = id_frame(my_call);
    // One note runs into the next without a break in phase, so the step
    // between them makes no click.
    let mut phase = 0f32;
    let tone: Vec<f32> = (0..TONE_LEN)
        .map(|n| {
            let edge = n.min(TONE_LEN - 1 - n);
            let shape = if edge < RAMP { 0.5 - 0.5 * (std::f32::consts::PI * edge as f32 / RAMP as f32).cos() } else { 1.0 };
            phase = (phase + 2.0 * std::f32::consts::PI * NOTES_HZ[n / NOTE_LEN] / FS as f32) % (2.0 * std::f32::consts::PI);
            TONE_AMP * shape * phase.sin()
        })
        .collect();
    let mut wave = Vec::new();
    let mut spans = Vec::new();
    for part in [&id, &tone, &id] {
        if !wave.is_empty() {
            wave.extend(std::iter::repeat_n(0f32, GAP));
        }
        spans.push((wave.len(), wave.len() + part.len()));
        wave.extend(part.iter());
    }
    (wave, spans)
}

/// What a recording says of the tone.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Call signs read from the identifications, if any were.
    pub calls: Vec<String>,
    /// The tone, if it was found.
    pub tone: Option<Tone>,
    /// The strongest thing that looked at all like it, when it was not found:
    /// how far it stood above the noise in the test `find` applies, dB.
    pub best_db: f32,
}

#[derive(Clone, Debug)]
pub struct Tone {
    /// When it starts in the recording, seconds.
    pub at_s: f32,
    /// Where it sits in the recording, less where it was sent, Hz.
    pub offset_hz: f32,
    /// Its strength against the noise in 3 kHz, dB: the scale the modem's
    /// other figures use.
    pub snr_db: f32,
    /// Its strength against the noise in 1 Hz, dB.
    pub snr_1hz_db: f32,
    /// How wide the path has smeared it, Hz (twice the root-mean-square
    /// width), when it is strong enough to tell; a note's own length makes
    /// anything under about 0.3 Hz unmeasurable.
    pub spread_hz: Option<f32>,
}

/// Frame length for the search, samples: about a second, so about 1 Hz a bin.
const N: usize = 8192;
const HOP: usize = N / 4;
/// Each note must stand this far above the noise, averaged over its length,
/// in the bin it is strongest in and the two beside it together.
/// Dimensionless: multiples of one bin's noise.
const EACH: f32 = 2.0;
/// The two notes together must stand this far above it when they are within
/// `NEAR_HZ` of where they were sent, which is where a radio and a receiver
/// that keep good frequency put them...
const BOTH_NEAR: f32 = 20.0;
const NEAR_HZ: f32 = 25.0;
/// ...and this far when they are further out, as far as `REACH_HZ`. Real
/// noise throws up weak pairs by chance among the hundreds of places looked
/// at out there; a receiver that far off frequency is an uncalibrated one
/// near its transmitter, and hears it strongly.
const BOTH_FAR: f32 = 2000.0;
/// Half the frames of each note must hold at least this share of its
/// average: a tone is there the whole time, a crash of static is not.
const STEADY: f32 = 0.3;
/// And each must be this many times stronger while it lasts than the same
/// frequency is while the other note lasts, and than both are just before
/// and after: which is what tells it from a carrier that is simply there.
const CONTRAST: f32 = 3.0;

fn hann(n: usize, len: usize) -> f32 {
    0.5 - 0.5 * (2.0 * std::f32::consts::PI * n as f32 / len as f32).cos()
}

/// Where a tone of about `hz` sits in `seg`, in Hz, and twice the
/// root-mean-square width the path has given it.
fn measure(seg: &[f32], hz: f32) -> (f32, f32) {
    let long = 1usize << 16; // 8.2 s: one note, padded
    let big = Fft::new(long);
    let mut x = vec![C::ZERO; long];
    for (n, v) in seg.iter().enumerate() {
        x[n] = C { re: v * hann(n, seg.len()), im: 0.0 };
    }
    big.forward(&mut x);
    let fine = FS as f32 / long as f32;
    let centre = (hz / fine).round() as usize;
    let half = (4.0 / fine) as usize;
    let p: Vec<f32> = (centre - half..=centre + half).map(|i| x[i].norm_sqr()).collect();
    let peak = p.iter().cloned().fold(0f32, f32::max);
    // Only what stands well clear of the noise counts toward the moments.
    let floor = peak / 100.0;
    let (mut m0, mut m1) = (0f64, 0f64);
    for (i, v) in p.iter().enumerate().filter(|(_, v)| **v > floor) {
        m0 += *v as f64;
        m1 += *v as f64 * i as f64;
    }
    let mean = m1 / m0;
    let m2: f64 = p.iter().enumerate().filter(|(_, v)| **v > floor).map(|(i, v)| *v as f64 * (i as f64 - mean).powi(2)).sum();
    // The window alone gives a note of this length some width; take it off.
    let own = 1.44 * FS as f32 / seg.len() as f32 / 2.355; // Hann main lobe, as a standard deviation
    let sigma = ((m2 / m0) as f32 * fine * fine - own * own).max(0.0).sqrt();
    ((centre - half) as f32 * fine + mean as f32 * fine, 2.0 * sigma)
}

/// Reads a recording: one channel at 8 kHz.
pub fn analyse(s: &[f32]) -> Report {
    let mut r = Report { calls: calls(s), best_db: -99.0, ..Default::default() };
    if s.len() < TONE_LEN + N {
        return r;
    }
    let fft = Fft::new(N);
    let bin = FS as f32 / N as f32;
    let reach = (REACH_HZ / bin) as usize;
    let at = [(NOTES_HZ[0] / bin).round() as usize, (NOTES_HZ[1] / bin).round() as usize];
    // Power in each bin within reach of each note, frame by frame, as a
    // multiple of that frame's noise. The noise is the median over all the
    // bins looked at, which two notes and a few stray carriers do not move;
    // the median of such power is ln 2 of its mean.
    let width = 2 * reach + 3;
    let frames = (s.len() - N) / HOP + 1;
    let mut rel = [vec![0f32; frames * width], vec![0f32; frames * width]];
    let mut buf = vec![C::ZERO; N];
    let mut sorted = vec![0f32; 2 * width];
    for t in 0..frames {
        for (n, b) in buf.iter_mut().enumerate() {
            *b = C { re: s[t * HOP + n] * hann(n, N), im: 0.0 };
        }
        fft.forward(&mut buf);
        for (note, rel) in rel.iter_mut().enumerate() {
            for k in 0..width {
                rel[t * width + k] = buf[at[note] - reach - 1 + k].norm_sqr();
            }
            sorted[note * width..(note + 1) * width].copy_from_slice(&rel[t * width..(t + 1) * width]);
        }
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let noise = (sorted[width] / std::f32::consts::LN_2).max(1e-20);
        for rel in rel.iter_mut() {
            for v in &mut rel[t * width..(t + 1) * width] {
                *v /= noise;
            }
        }
    }
    // A note fills every frame that lies wholly inside it.
    let inside = (NOTE_LEN - N) / HOP + 1;
    let step = NOTE_LEN / HOP; // frames from the start of one note to the start of the next
    let guard = N / HOP; // frames that straddle an edge
    if frames < step + inside + 1 {
        return r;
    }
    // Three bins together, less the 3 that noise alone averages: a tone
    // between two bins is split, and one that drifts a little moves.
    let three = |note: usize, t: usize, k: usize| {
        let v = &rel[note];
        v[t * width + k - 1] + v[t * width + k] + v[t * width + k + 1] - 3.0
    };
    let mean = |note: usize, k: usize, from: usize, to: usize| -> Option<f32> {
        let to = to.min(frames);
        (to > from + 1).then(|| (from..to).map(|t| three(note, t, k)).sum::<f32>() / (to - from) as f32)
    };
    let median = |note: usize, k: usize, from: usize| -> f32 {
        let mut v: Vec<f32> = (from..from + inside).map(|t| three(note, t, k)).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[inside / 2]
    };
    let mut best: Option<(f32, usize, usize, [f32; 2])> = None;
    // The same shift for both notes: they left one transmitter and arrived
    // at one receiver.
    for k in 1..width - 1 {
        for t0 in 0..=frames - step - inside {
            let on = [mean(0, k, t0, t0 + inside).unwrap(), mean(1, k, t0 + step, t0 + step + inside).unwrap()];
            let both = on[0] + on[1];
            r.best_db = r.best_db.max(10.0 * (both.max(1e-3) / 2.0).log10());
            let near = (k as f32 - 1.0 - reach as f32).abs() * bin <= NEAR_HZ;
            let need = if near { BOTH_NEAR } else { BOTH_FAR };
            if on[0] < EACH || on[1] < EACH || both < need || best.is_some_and(|b| both <= b.0) {
                continue;
            }
            if median(0, k, t0) < STEADY * on[0] || median(1, k, t0 + step) < STEADY * on[1] {
                continue;
            }
            // Each note's frequency while the other note lasts.
            let other = [mean(0, k, t0 + step, t0 + step + inside).unwrap(), mean(1, k, t0, t0 + inside).unwrap()];
            // Both frequencies before the tone and after it, clear of the
            // frames that straddle an edge. A recording that begins or ends
            // inside the tone has one of the two to go by.
            let quiet = inside / 2;
            let before = (t0 >= guard + 2).then(|| t0.saturating_sub(guard + quiet)..t0 - guard);
            let after = t0 + step + inside + guard..t0 + step + inside + guard + quiet;
            let mut worst = other[0].max(other[1]);
            let mut sides = 0;
            for span in [before, Some(after)].into_iter().flatten() {
                for note in 0..2 {
                    if let Some(v) = mean(note, k, span.start, span.end) {
                        worst = worst.max(v);
                        sides += 1;
                    }
                }
            }
            if sides == 0 {
                continue;
            }
            if on[0].min(on[1]) > CONTRAST * worst.max(0.0) {
                best = Some((both, k, t0, on));
            }
        }
    }
    let Some((_, k, t0, on)) = best else {
        return r;
    };
    // Found. Measure each note on the stretch it fills. Under a Hann window
    // a tone's three bins hold 1.5 times its middle bin, and noise is 1.5
    // bins wide, so the two cancel: the three-bin excess is the tone's power
    // against the noise in one bin's width.
    let start = t0 * HOP;
    let snr_1hz = (on[0] + on[1]) / 2.0 * bin;
    let shift = (k as f32 - 1.0 - reach as f32) * bin;
    let (mut offset, mut spread) = (0f32, 0f32);
    for (note, hz) in NOTES_HZ.iter().enumerate() {
        let from = start + note * NOTE_LEN;
        let (found_at, width) = measure(&s[from..(from + NOTE_LEN).min(s.len())], hz + shift);
        offset += (found_at - hz) / 2.0;
        spread += width / 2.0;
    }
    r.tone = Some(Tone {
        at_s: start as f32 / FS as f32,
        offset_hz: offset,
        snr_db: 10.0 * (snr_1hz / 3000.0).log10(),
        snr_1hz_db: 10.0 * snr_1hz.log10(),
        spread_hz: (snr_1hz > 200.0).then_some(spread),
    });
    r
}

/// Call signs in the identifications of a recording, each once.
fn calls(s: &[f32]) -> Vec<String> {
    let det = Detector::new(true);
    let mut ofdm = Ofdm::new();
    let head = HDR_SYMS * SYM;
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i + CHIRP_LEN <= s.len() {
        if det.rho(&s[i..i + CHIRP_LEN]) <= DETECT {
            i += 2;
            continue;
        }
        let (mut best, mut at) = (0f32, i);
        for j in i..(i + 48).min(s.len() - CHIRP_LEN + 1) {
            let v = det.rho(&s[j..j + CHIRP_LEN]);
            if v > best {
                (best, at) = (v, j);
            }
        }
        i = at + CHIRP_LEN;
        let start = at + CHIRP_LEN;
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
        if !matches!(frame::parse_frame(&bits[..HDR_INFO]), Some(frame::Frame::Control(Kind::Id))) {
            continue;
        }
        ofdm.cfo_hz = ofdm.cfo_used();
        let soft = ofdm.demodulate(&s[begin..begin + head], HDR_SYMS, 2);
        let order = send_order(CONTROL_INFO + TAIL);
        let mut sum = vec![0f32; order.len()];
        for (n, v) in soft.payload.iter().enumerate() {
            sum[order[n % order.len()] as usize] += v;
        }
        let bits = viterbi(&sum, CONTROL_INFO + TAIL);
        if let Some((_, from, _)) = frame::parse_control(&bits[..CONTROL_INFO], Kind::Id) {
            if !out.contains(&from) {
                out.push(from);
            }
        }
    }
    out
}
