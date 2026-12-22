//! Two stations and a simulated channel in one process: a file must arrive
//! intact in every mode, through fading, with real synchronisation and
//! acknowledgements.

use braza_core::channel::Watterson;
use braza_core::frame::Mode;
use braza_core::link::{Config, Policy, Role, Station};
use braza_core::rng::Rng;
use braza_core::BLOCK;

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
    });
    let mut b = Station::new(Config {
        role: Role::Recv,
        mode,
        margin_db,
        start_level: 2,
        policy,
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
