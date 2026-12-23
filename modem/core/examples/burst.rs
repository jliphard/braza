//! What one short burst of interference costs. A steady 20 dB channel, one
//! burst of noise heard by both stations, at each point of the frame cycle.
//!
//!     cargo run --release --example burst -- [burst seconds] [burst SNR dB] [log MODE TIME]

use ratchet_core::channel::Watterson;
use ratchet_core::frame::Mode;
use ratchet_core::link::{Config, Policy, Role, Station};
use ratchet_core::rng::Rng;
use ratchet_core::{BLOCK, FS, TX_RMS};

fn run(mode: Mode, margin: f32, burst: Option<(f64, f64, f32)>, log: bool) -> (f64, u64, u64) {
    let mut r = Rng::new(3);
    let data: Vec<u8> = (0..24_000).map(|_| r.next_u64() as u8).collect();
    let cfg = |role| Config { role, mode, margin_db: margin, start_level: 2, policy: Policy::Fixed, calls: None };
    let mut a = Station::new(cfg(Role::Send));
    let mut b = Station::new(cfg(Role::Recv));
    a.push_data(&data);
    a.close_input();
    let mut to_a = Watterson::new(20.0, 0.0, 1.0, 1, 100);
    let mut to_b = Watterson::new(20.0, 0.0, 1.0, 1, 200);
    let mut noise = Rng::new(9);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = Vec::new();
    while !a.finished() && a.seconds() < 600.0 {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        if let Some((at, len, snr)) = burst {
            let t = a.seconds();
            if t >= at && t < at + len {
                let sigma = (TX_RMS * TX_RMS * (FS as f32 / 6000.0) / 10f32.powf(snr / 10.0)).sqrt();
                for (x, y) in rx_a.iter_mut().zip(rx_b.iter_mut()) {
                    let n = sigma * noise.gauss() as f32;
                    *x += n;
                    *y += n;
                }
            }
        }
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        got.extend(b.take_data());
        if log {
            for l in a.take_log() { println!("send: {l}"); }
            for l in b.take_log() { println!("recv: {l}"); }
        }
    }
    assert!(got == data, "corrupt or incomplete");
    (a.seconds(), a.stats.transmissions, a.stats.missed + b.stats.missed)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let len: f64 = args.get(1).map_or(1.0, |s| s.parse().unwrap());
    let snr: f32 = args.get(2).map_or(-10.0, |s| s.parse().unwrap());
    let modes = [(Mode::Discard, 2.0, "discard"), (Mode::Chase, -2.0, "chase"), (Mode::Ir, -3.0, "ir")];
    if args.get(3).is_some_and(|s| s == "log") {
        let m = modes.iter().find(|m| m.2 == args[4]).unwrap();
        let at: f64 = args[5].parse().unwrap();
        run(m.0, m.1, Some((at, len, snr)), true);
        return;
    }
    println!("burst of {len} s at {snr} dB SNR; cost in seconds and (extra transmissions, lost frames or replies)");
    println!("starts at\tdiscard\t\tchase\t\tir");
    let base: Vec<_> = modes.iter().map(|m| run(m.0, m.1, None, false)).collect();
    let mut k = 0;
    while k <= 26 {
        let at = 26.0 + k as f64 * 0.25;
        print!("{at:6.2} s");
        for (m, b) in modes.iter().zip(&base) {
            let (t, tx, miss) = run(m.0, m.1, Some((at, len, snr)), false);
            print!("\t{:5.1} ({},{})", t - b.0, tx - b.1, miss - b.2);
        }
        println!();
        k += 1;
    }
}
