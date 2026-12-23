//! Two stations sharing one loudspeaker and one microphone in a room.
//!
//! Both stations hear the same thing: the sum of everything either of them
//! plays, including their own transmissions, after the sound card's sample-rate
//! conversion, a delay, and a reverberant room. Nothing here fades, but a
//! station must not mistake its own echo for the other station.

use ratchet_core::frame::Mode;
use ratchet_core::link::{Config, Policy, Role, Station};
use ratchet_core::resample::{Down, Up};
use ratchet_core::rng::Rng;
use ratchet_core::{BLOCK, FS};
use std::collections::VecDeque;

/// Direct sound plus an exponentially decaying tail of random reflections.
fn room(rt60_s: f32, direct_to_reverb_db: f32, seed: u64) -> Vec<f32> {
    let n = (rt60_s * FS as f32) as usize;
    let mut r = Rng::new(seed);
    let mut h: Vec<f32> = (0..n)
        .map(|i| r.gauss() as f32 * (-6.9 * i as f32 / n as f32).exp())
        .collect();
    let tail: f32 = h.iter().map(|v| v * v).sum();
    let g = (10f32.powf(-direct_to_reverb_db / 10.0) / tail).sqrt();
    h.iter_mut().for_each(|v| *v *= g);
    h[0] = 1.0;
    h
}

fn transfer(
    policy: Policy,
    mode: Mode,
    margin_db: f32,
    card_rate: f64,
    noise_rms: f32,
    bytes: usize,
) -> (Vec<u8>, Vec<u8>, f64) {
    let mut r = Rng::new(5);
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

    let h = room(0.4, 5.0, 11);
    let latency = FS / 10; // 100 ms through the sound hardware
    let mut air: VecDeque<f32> = VecDeque::from(vec![0.0; h.len() + latency]);
    let (mut up, mut down) = (Up::new(card_rate), Down::new(card_rate));
    let (mut card, mut back) = (Vec::new(), Vec::new());
    let mut pending: VecDeque<f32> = VecDeque::new();
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut heard = vec![0f32; BLOCK];
    let mut got = Vec::new();
    while !a.finished() && a.seconds() < 900.0 {
        // What both stations played goes through the card and into the room.
        let played: Vec<f32> = tx_a.iter().zip(&tx_b).map(|(x, y)| x + y).collect();
        card.clear();
        up.push(&played, &mut card);
        back.clear();
        down.push(&card, &mut back);
        pending.extend(back.iter());
        for v in heard.iter_mut() {
            air.pop_front();
            air.push_back(pending.pop_front().unwrap_or(0.0));
            let n = air.len();
            let mut acc = 0.0f32;
            for (k, hk) in h.iter().enumerate() {
                acc += hk * air[n - 1 - latency - k];
            }
            *v = acc + noise_rms * r.gauss() as f32;
        }
        a.process(&heard, &mut tx_a);
        b.process(&heard, &mut tx_b);
        got.extend(b.take_data());
    }
    (data, got, a.seconds())
}

#[test]
fn shared_speaker_and_microphone_in_a_reverberant_room() {
    for (policy, mode, margin, rate) in [
        (Policy::Fixed, Mode::Ir, -3.0, 48_000.0),
        (Policy::Auto, Mode::Ir, -3.0, 44_100.0),
        (Policy::Fixed, Mode::Chase, -2.0, 48_000.0),
        (Policy::Auto, Mode::Chase, -2.0, 48_000.0),
        (Policy::Auto, Mode::Discard, 2.0, 44_100.0),
    ] {
        {
            let (sent, got, secs) = transfer(policy, mode, margin, rate, 0.003, 3_000);
            assert!(
                sent == got,
                "{mode:?} at {rate} Hz: {} of {} bytes after {secs:.0} s",
                got.len(),
                sent.len()
            );
            eprintln!(
                "{mode:?} {policy:?} at {rate} Hz: {} bytes in {secs:.0} s = {:.0} bit/s",
                sent.len(),
                sent.len() as f64 * 8.0 / secs
            );
        }
    }
}
