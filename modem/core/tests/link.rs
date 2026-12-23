//! Two stations and a simulated channel in one process: a file must arrive
//! intact in every mode, through fading, with real synchronisation and
//! acknowledgements.

use ratchet_core::channel::Watterson;
use ratchet_core::frame::Mode;
use ratchet_core::link::{Config, Policy, Role, Station};
use ratchet_core::rng::Rng;
use ratchet_core::BLOCK;

fn transfer_with(
    policy: Policy,
    mode: Mode,
    margin_db: f32,
    snr_db: f32,
    doppler_hz: f32,
    bytes: usize,
) -> (Vec<u8>, Vec<u8>, f64) {
    let mut r = Rng::new(42);
    let data: Vec<u8> = (0..bytes).map(|_| r.next_u64() as u8).collect();
    let mut a = Station::new(Config {
        role: Role::Send,
        mode,
        margin_db,
        start_level: 2,
        policy,
        calls: None,
    });
    let mut b = Station::new(Config {
        role: Role::Recv,
        mode,
        margin_db,
        start_level: 2,
        policy,
        calls: None,
    });
    a.push_data(&data);
    a.close_input();
    let mut to_a = Watterson::new(snr_db, doppler_hz, 1.0, 7, 100);
    let mut to_b = Watterson::new(snr_db, doppler_hz, 1.0, 7, 200);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = Vec::new();
    while !a.finished() && a.seconds() < 3600.0 {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        got.extend(b.take_data());
    }
    (data, got, a.seconds())
}

fn transfer(mode: Mode, margin_db: f32, snr_db: f32, doppler_hz: f32, bytes: usize) -> (Vec<u8>, Vec<u8>, f64) {
    transfer_with(Policy::Fixed, mode, margin_db, snr_db, doppler_hz, bytes)
}

#[test]
fn learned_margin_delivers_through_fading() {
    for (mode, margin) in [(Mode::Discard, 2.0), (Mode::Chase, -2.0), (Mode::Ir, -3.0)] {
        let (sent, got, secs) = transfer_with(Policy::Auto, mode, margin, 6.0, 0.5, 12_000);
        assert!(sent == got, "{mode:?}: {} of {} bytes", got.len(), sent.len());
        assert!(secs < 600.0, "{mode:?} took {secs} s");
    }
}

#[test]
fn clean_channel_delivers_at_top_speed() {
    let (sent, got, secs) = transfer(Mode::Ir, -3.0, 30.0, 0.0, 20_000);
    assert!(sent == got);
    assert!(secs < 80.0, "took {secs} s");
}

#[test]
fn every_mode_delivers_through_fading() {
    for (mode, margin) in [(Mode::Discard, 2.0), (Mode::Chase, -2.0), (Mode::Ir, -3.0)] {
        let (sent, got, secs) = transfer(mode, margin, 6.0, 0.5, 12_000);
        assert!(
            sent == got,
            "{mode:?}: {} of {} bytes",
            got.len(),
            sent.len()
        );
        assert!(secs < 600.0, "{mode:?} took {secs} s");
    }
}

#[test]
fn weak_signal_still_delivers() {
    let (sent, got, _) = transfer(Mode::Chase, -2.0, -4.0, 0.2, 1_500);
    assert!(sent == got);
}

/// Seconds to deliver 24,000 bytes over a steady 20 dB channel, with an
/// optional burst of strong noise (start, length in seconds) heard by both stations.
fn steady_transfer(mode: Mode, margin_db: f32, burst: Option<(f64, f64)>) -> f64 {
    use ratchet_core::{FS, TX_RMS};
    let mut r = Rng::new(3);
    let data: Vec<u8> = (0..24_000).map(|_| r.next_u64() as u8).collect();
    let cfg = |role| Config {
        role,
        mode,
        margin_db,
        start_level: 2,
        policy: Policy::Fixed,
        calls: None,
    };
    let (mut a, mut b) = (Station::new(cfg(Role::Send)), Station::new(cfg(Role::Recv)));
    a.push_data(&data);
    a.close_input();
    let mut to_a = Watterson::new(20.0, 0.0, 1.0, 1, 100);
    let mut to_b = Watterson::new(20.0, 0.0, 1.0, 1, 200);
    // Noise 10 dB above the signal, in 3 kHz.
    let sigma = (TX_RMS * TX_RMS * (FS as f32 / 6000.0) * 10.0).sqrt();
    let mut noise = Rng::new(9);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = Vec::new();
    while !a.finished() && a.seconds() < 600.0 {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        if burst.is_some_and(|(at, len)| a.seconds() >= at && a.seconds() < at + len) {
            for (x, y) in rx_a.iter_mut().zip(rx_b.iter_mut()) {
                let n = sigma * noise.gauss() as f32;
                *x += n;
                *y += n;
            }
        }
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        got.extend(b.take_data());
    }
    assert!(got == data, "{mode:?}: {} of {} bytes", got.len(), data.len());
    a.seconds()
}

/// One second of strong noise in the middle of a frame must cost no more than
/// about one frame. It used to cost two, because the spoiled symbols were
/// trusted as much as the clean ones and dragged the reported SNR down.
#[test]
fn one_burst_costs_about_one_frame() {
    for (mode, margin) in [(Mode::Discard, 2.0), (Mode::Chase, -2.0), (Mode::Ir, -3.0)] {
        let clean = steady_transfer(mode, margin, None);
        let hit = steady_transfer(mode, margin, Some((27.0, 1.0)));
        let cost = hit - clean;
        assert!(cost > 0.0 && cost < 8.0, "{mode:?}: the burst cost {cost:.1} s");
    }
}

/// Two stations sharing one loudspeaker and microphone hear their own
/// transmissions a little late. The end of a "not accepted" reply can pass
/// for a frame preamble; the receiver must not lose the real frame that
/// follows while it finds that out.
#[test]
fn own_reply_heard_late_does_not_hide_the_next_frame() {
    use ratchet_core::{FS, TX_RMS};
    use std::collections::VecDeque;
    let run = |burst: bool| {
        let mut r = Rng::new(3);
        let data: Vec<u8> = (0..24_000).map(|_| r.next_u64() as u8).collect();
        let cfg = |role| Config {
            role,
            mode: Mode::Ir,
            margin_db: -3.0,
            start_level: 2,
            policy: Policy::Fixed,
            calls: None,
        };
        let (mut a, mut b) = (Station::new(cfg(Role::Send)), Station::new(cfg(Role::Recv)));
        a.push_data(&data);
        a.close_input();
        let mut air: VecDeque<f32> = VecDeque::from(vec![0.0; FS / 10]); // 100 ms late
        let quiet = TX_RMS * (FS as f32 / 6000.0 / 100.0).sqrt(); // 20 dB SNR in 3 kHz
        let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        let mut heard = vec![0f32; BLOCK];
        let mut got = Vec::new();
        while !a.finished() && a.seconds() < 600.0 {
            let loud = burst && a.seconds() >= 27.0 && a.seconds() < 28.0;
            for (i, v) in heard.iter_mut().enumerate() {
                air.push_back(tx_a[i] + tx_b[i]);
                let sigma = if loud { quiet * 31.6 } else { quiet };
                *v = air.pop_front().unwrap() + sigma * r.gauss() as f32;
            }
            a.process(&heard, &mut tx_a);
            b.process(&heard, &mut tx_b);
            got.extend(b.take_data());
        }
        assert!(got == data);
        (a.seconds(), a.stats.missed)
    };
    let (clean, _) = run(false);
    let (hit, unanswered) = run(true);
    assert_eq!(unanswered, 0, "a frame went unanswered");
    assert!(hit - clean < 8.0, "the burst cost {:.1} s", hit - clean);
}

/// A steady tone as strong as the whole signal, in the middle of the band,
/// spoils a few carriers out of 61. The receiver must find them and carry on
/// with the rest. With one noise figure for all carriers it was all but deaf.
#[test]
fn a_strong_tone_in_the_band_costs_only_its_carriers() {
    use ratchet_core::{FS, TX_RMS};
    let mut r = Rng::new(4);
    let data: Vec<u8> = (0..8_000).map(|_| r.next_u64() as u8).collect();
    let cfg = |role| Config {
        role,
        mode: Mode::Ir,
        margin_db: -3.0,
        start_level: 2,
        policy: Policy::Fixed,
        calls: None,
    };
    let (mut a, mut b) = (Station::new(cfg(Role::Send)), Station::new(cfg(Role::Recv)));
    a.push_data(&data);
    a.close_input();
    let mut to_a = Watterson::new(20.0, 0.0, 1.0, 1, 100);
    let mut to_b = Watterson::new(20.0, 0.0, 1.0, 1, 200);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = Vec::new();
    let mut n = 0u64;
    while !a.finished() && a.seconds() < 120.0 {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        for (x, y) in rx_a.iter_mut().zip(rx_b.iter_mut()) {
            let tone = TX_RMS * std::f32::consts::SQRT_2
                * (2.0 * std::f32::consts::PI * 1203.0 * (n % FS as u64) as f32 / FS as f32).sin();
            *x += tone;
            *y += tone;
            n += 1;
        }
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        got.extend(b.take_data());
    }
    assert!(got == data, "{} of {} bytes in {:.0} s", got.len(), data.len(), a.seconds());
    assert!(a.seconds() < 60.0, "took {:.0} s", a.seconds());
}
