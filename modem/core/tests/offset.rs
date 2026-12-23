//! How well the receiver measures a frequency offset, and what an offset
//! does when it is left alone.

use ratchet_core::channel::Watterson;
use ratchet_core::fec::encode;
use ratchet_core::frame::{Header, Mode};
use ratchet_core::ofdm::{payload_bits, Ofdm, HDR_SYMS, NSYM_FULL, OFFSET_LEAD, SAMPLES_PER_HZ, SYM};
use ratchet_core::rng::Rng;

/// A full frame of random QPSK bits through a channel `hz` off, with silence
/// either side. Returns the audio and the sample where the frame starts.
fn frame(hz: f32, snr: f32, doppler: f32, seed: u64) -> (Vec<f32>, usize) {
    let mut ofdm = Ofdm::new();
    let mut r = Rng::new(seed);
    let bits: Vec<u8> = (0..payload_bits(NSYM_FULL, 2)).map(|_| (r.next_u64() & 1) as u8).collect();
    let hdr = Header { level: 4, pkt: 1, txn: 0, last: false, mode: Mode::Ir };
    let quiet = 2000;
    let mut x = vec![0f32; quiet];
    x.extend(ofdm.modulate(&encode(&hdr.to_bits()), &bits, NSYM_FULL, 2));
    x.extend(vec![0f32; quiet]);
    let mut ch = Watterson::new(snr, doppler, 1.0, seed, 50 + seed);
    ch.set_offset(hz);
    let mut y = vec![0f32; x.len()];
    ch.process(&x, &mut y);
    (y, quiet + 63) // the channel's filter delays by 63 samples
}

#[test]
fn an_offset_is_measured_to_a_fraction_of_a_hertz() {
    let mut ofdm = Ofdm::new();
    ofdm.fine = true;
    let (mut worst, mut worst_fine) = (0f32, 0f32);
    for (i, &(snr, doppler)) in [(20.0f32, 0.0f32), (6.0, 0.5), (0.0, 1.0), (-4.0, 0.2)].iter().enumerate() {
        for (j, hz) in [-97.0f32, -61.3, -31.25, -15.7, -4.2, 0.0, 0.8, 11.0, 15.6, 29.9, 46.9, 75.0, 104.0].into_iter().enumerate() {
            let (y, start) = frame(hz, snr, doppler, (10 * i + j) as u64);
            // The preamble would have been found early or late by this much.
            let found = (start as f32 - hz * SAMPLES_PER_HZ).round() as usize;
            // Below the noise and fading, a frame can be too far gone to say
            // where its pilots are; then the receiver goes by what it measured
            // on the same station before, here taken to be 6 Hz out.
            let near = (snr < 0.0).then_some(hz + 6.0);
            let (got, late) = ofdm.offset(&y[found - OFFSET_LEAD..found + HDR_SYMS * SYM + OFFSET_LEAD], near);
            let err = (got - hz).abs();
            assert!(err < 3.0, "{hz} Hz at {snr} dB, {doppler} Hz spread: measured {got}");
            // The first measure is good to a few hertz. Reading the header
            // with it settles the rest from the pilots.
            ofdm.cfo_hz = got;
            let begin = (found as i64 + late) as usize;
            ofdm.header(&y[begin..begin + HDR_SYMS * SYM]);
            let fine = (ofdm.cfo_used() - hz).abs();
            // Fading moves the signal's frequency about by itself, by a good
            // part of the spread, so that much is not error.
            let allowed = if snr < 0.0 { 0.8 } else { 0.15 } + 0.6 * doppler;
            assert!(fine < allowed, "{hz} Hz at {snr} dB, {doppler} Hz spread: settled on {}", ofdm.cfo_used());
            worst_fine = worst_fine.max(fine - 0.6 * doppler);
            assert!((found as i64 + late - start as i64).abs() <= 2, "{hz} Hz: start off by {}", found as i64 + late - start as i64);
            worst = worst.max(err);
        }
    }
    eprintln!("worst error {worst:.2} Hz at first, {worst_fine:.2} Hz beyond what fading explains once settled");
}

#[test]
fn an_offset_left_alone_ruins_the_frame() {
    // Why any of this is needed: 3 Hz, a tenth of the carrier spacing, is
    // already costly, and half a spacing leaves nothing.
    let mut ofdm = Ofdm::new();
    let mut snrs = Vec::new();
    for hz in [0.0f32, 3.0, 8.0, 15.0] {
        let (y, start) = frame(hz, 30.0, 0.0, 3);
        let soft = ofdm.demodulate(&y[start..start + NSYM_FULL * SYM], NSYM_FULL, 2);
        snrs.push(soft.snr_db);
        ofdm.cfo_hz = hz;
        let fixed = ofdm.demodulate(&y[start..start + NSYM_FULL * SYM], NSYM_FULL, 2);
        ofdm.cfo_hz = 0.0;
        eprintln!("{hz:4.0} Hz off at 30 dB: reads as {:5.1} dB alone, {:5.1} dB corrected", soft.snr_db, fixed.snr_db);
        assert!(fixed.snr_db > 24.0, "{hz} Hz corrected: {} dB", fixed.snr_db);
    }
    assert!(snrs[0] > 24.0 && snrs[1] < snrs[0] - 3.0 && snrs[3] < 8.0, "{snrs:?}");
}
