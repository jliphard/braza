//! The two-note tone through the channel simulator: what the reading of it says.

use ratchet_core::channel::Watterson;
use ratchet_core::tone::{advantage_db, analyse, transmit, Report};
use ratchet_core::{sound, FS};

/// `wave` through a channel, with eight seconds of nothing either side.
/// `snr` is what a data transmission would have, dB in 3 kHz.
fn through(wave: &[f32], snr: f32, doppler: f32, hz: f32, seed: u64) -> Vec<f32> {
    let mut x = vec![0f32; 8 * FS];
    x.extend(wave);
    x.extend(vec![0f32; 8 * FS]);
    let mut ch = Watterson::new(snr, doppler, 1.0, seed, 900 + seed);
    ch.set_offset(hz);
    let mut y = vec![0f32; x.len()];
    ch.process(&x, &mut y);
    y
}

fn tone(snr: f32, doppler: f32, hz: f32, seed: u64) -> Report {
    analyse(&through(&transmit("W6AAA").0, snr, doppler, hz, seed))
}

#[test]
fn the_tone_is_about_seven_decibels_above_data() {
    assert!((advantage_db() - 7.1).abs() < 0.1, "{}", advantage_db());
}

#[test]
fn a_strong_tone_is_measured_as_it_was_sent() {
    let r = tone(10.0, 0.0, 3.0, 1);
    assert_eq!(r.calls, vec!["W6AAA".to_string()]);
    let t = r.tone.expect("not found");
    assert!((t.snr_db - (10.0 + advantage_db())).abs() < 0.5, "strength {}", t.snr_db);
    assert!((t.offset_hz - 3.0).abs() < 0.1, "offset {}", t.offset_hz);
    assert!((t.at_s - 10.0).abs() < 0.6, "at {}", t.at_s);
    assert!(t.spread_hz.unwrap() < 0.3, "spread {:?}", t.spread_hz);
}

#[test]
fn it_is_found_far_below_where_data_can_be_read() {
    // Data at -28 dB is 22 dB below the slowest sounding packet, and 20 dB
    // below anything the modem sends. The tone, 7 dB stronger, is still found,
    // steady or fading, and its strength is right to a couple of decibels.
    for (doppler, seed) in [(0.0f32, 2u64), (0.5, 3), (2.0, 4), (0.5, 5), (0.0, 6)] {
        let r = tone(-28.0, doppler, -4.0, seed);
        assert!(r.calls.is_empty());
        let t = r.tone.unwrap_or_else(|| panic!("not found with {doppler} Hz of fading, seed {seed}"));
        assert!((t.snr_db - (-28.0 + advantage_db())).abs() < 2.5, "strength {}", t.snr_db);
        assert!((t.offset_hz + 4.0).abs() < 0.6, "offset {}", t.offset_hz);
    }
}

#[test]
fn a_fading_path_shows_its_spread() {
    for (doppler, seed) in [(0.5f32, 7u64), (2.0, 8)] {
        let t = tone(5.0, doppler, 0.0, seed).tone.expect("not found");
        let hz = t.spread_hz.expect("too weak?");
        assert!(hz > 0.5 * doppler && hz < 1.6 * doppler, "{doppler} Hz read as {hz}");
    }
}

#[test]
fn noise_alone_holds_no_tone() {
    for seed in 0..12 {
        let r = analyse(&through(&vec![0f32; 15 * FS], 0.0, 0.0, 0.0, 40 + seed));
        assert!(r.tone.is_none(), "seed {seed}: {:?}", r.tone);
    }
}

#[test]
fn a_sounding_alone_holds_no_tone() {
    let r = analyse(&through(&sound::transmit("W6AAA").0, 15.0, 0.5, 0.0, 9));
    assert!(r.tone.is_none(), "{:?}", r.tone);
    assert_eq!(r.calls, vec!["W6AAA".to_string()]);
}

#[test]
fn a_steady_carrier_is_not_the_tone() {
    // Something that sits on one of the two frequencies the whole time, as
    // carriers on the bands do, with the tone not there at all.
    let carrier: Vec<f32> = (0..30 * FS).map(|n| 0.2 * (2.0 * std::f32::consts::PI * 1100.0 * n as f32 / FS as f32).sin()).collect();
    let r = analyse(&through(&carrier, 0.0, 0.0, 0.0, 10));
    assert!(r.tone.is_none(), "{:?}", r.tone);
}

#[test]
fn tone_and_sounding_in_one_recording_are_both_read() {
    let mut wave = transmit("W6AAA").0;
    wave.extend(vec![0f32; 2 * FS]);
    wave.extend(sound::transmit("W6AAA").0);
    let y = through(&wave, 20.0, 0.0, 2.0, 11);
    let t = analyse(&y).tone.expect("tone not found");
    assert!((t.snr_db - (20.0 + advantage_db())).abs() < 0.5, "strength {}", t.snr_db);
    let s = sound::analyse(&y);
    assert!(s.slots.iter().all(|p| p.first && p.again));
}

#[test]
fn a_receiver_far_off_frequency_still_finds_a_strong_tone_and_not_a_weak_one() {
    let t = tone(10.0, 0.0, -146.5, 12).tone.expect("not found");
    assert!((t.offset_hz + 146.5).abs() < 0.2, "offset {}", t.offset_hz);
    // Weak and far out is where chance pairs are: not claimed.
    assert!(tone(-25.0, 0.0, -146.5, 13).tone.is_none());
}
