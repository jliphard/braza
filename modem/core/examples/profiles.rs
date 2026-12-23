//! Throughput of each repeat mode on three channel profiles in common use for
//! comparing HF modems: white noise only, "good" multipath (two paths 0.5 ms
//! apart, 0.1 Hz Doppler spread) and "poor" multipath (2 ms, 1 Hz).
//!
//!     cargo run --release --example profiles -- [seconds] [seeds]
//!     cargo run --release --example profiles -- [seconds] [seeds] DOPPLER_HZ DELAY_MS
//!
//! The second form measures one channel of your own choosing.
//!
//! One-way transfer with default margins and no session, as in `margins`.

use ratchet_core::channel::Watterson;
use ratchet_core::frame::Mode;
use ratchet_core::link::{Config, Policy, Role, Station};
use ratchet_core::rng::Rng;
use ratchet_core::BLOCK;
use std::sync::{Arc, Mutex};

const PROFILES: [(&str, f32, f32); 3] = [("white noise", 0.0, 1.0), ("good multipath", 0.1, 0.5), ("poor multipath", 1.0, 2.0)];
const SNRS: [f32; 5] = [0.0, 5.0, 10.0, 15.0, 20.0];
const MODES: [(Mode, f32, &str); 3] = [(Mode::Discard, 2.0, "discard"), (Mode::Chase, -2.0, "chase"), (Mode::Ir, -3.0, "ir")];

fn run(doppler: f32, delay_ms: f32, snr: f32, mode: Mode, margin: f32, seed: u64, secs: f64) -> f64 {
    let mut r = Rng::new(seed);
    let data: Vec<u8> = (0..(secs * 400.0) as usize).map(|_| r.next_u64() as u8).collect();
    let cfg = |role| Config { role, mode, margin_db: margin, start_level: 2, policy: Policy::Fixed, calls: None };
    let mut a = Station::new(cfg(Role::Send));
    let mut b = Station::new(cfg(Role::Recv));
    a.push_data(&data);
    let mut to_a = Watterson::new(snr, doppler, delay_ms, 1000 + seed, 100 + seed);
    let mut to_b = Watterson::new(snr, doppler, delay_ms, 1000 + seed, 200 + seed);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = 0usize;
    while a.seconds() < secs {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        let d = b.take_data();
        assert!(d[..] == data[got..got + d.len()], "corrupt data");
        got += d.len();
    }
    got as f64 * 8.0 / secs
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1800.0);
    let seeds: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
    let custom: Option<(f32, f32)> = args.get(3).and_then(|d| Some((d.parse().ok()?, args.get(4)?.parse().ok()?)));
    let profiles: Vec<(String, f32, f32)> = match custom {
        Some((doppler, delay)) => vec![(format!("{doppler} Hz, {delay} ms"), doppler, delay)],
        None => PROFILES.iter().map(|p| (p.0.to_string(), p.1, p.2)).collect(),
    };
    let profiles = Arc::new(profiles);
    let mut jobs = Vec::new();
    for p in 0..profiles.len() {
        for s in 0..SNRS.len() {
            for m in 0..MODES.len() {
                for seed in 0..seeds {
                    jobs.push((p, s, m, seed));
                }
            }
        }
    }
    let jobs = Arc::new(Mutex::new(jobs));
    let out = Arc::new(Mutex::new(Vec::new()));
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let threads: Vec<_> = (0..workers)
        .map(|_| {
            let (jobs, out, profiles) = (jobs.clone(), out.clone(), profiles.clone());
            std::thread::spawn(move || loop {
                let Some((p, s, m, seed)) = jobs.lock().unwrap().pop() else { break };
                let bps = run(profiles[p].1, profiles[p].2, SNRS[s], MODES[m].0, MODES[m].1, seed, secs);
                out.lock().unwrap().push((p, s, m, seed, bps));
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let out = out.lock().unwrap();
    println!("profile\tsnr_db\tdiscard\tchase\tir\tchase_gain\tir_gain\tir_bytes_per_min\tir_lowest_seed\tir_highest_seed");
    for (p, prof) in profiles.iter().enumerate() {
        for (s, snr) in SNRS.iter().enumerate() {
            let per = |m: usize| -> Vec<f64> {
                let mut v: Vec<(u64, f64)> = out.iter().filter(|o| (o.0, o.1, o.2) == (p, s, m)).map(|o| (o.3, o.4)).collect();
                v.sort_by_key(|x| x.0);
                v.into_iter().map(|x| x.1).collect()
            };
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            let (d, c, i) = (per(0), per(1), per(2));
            let (md, mc, mi) = (mean(&d), mean(&c), mean(&i));
            let gain = |x: f64| if md > 0.0 { format!("{:+.0}%", 100.0 * (x / md - 1.0)) } else { "n/a".into() };
            let lo = i.iter().cloned().fold(f64::MAX, f64::min);
            let hi = i.iter().cloned().fold(0.0, f64::max);
            println!("{}\t{snr:.0}\t{md:.0}\t{mc:.0}\t{mi:.0}\t{}\t{}\t{:.0}\t{lo:.0}\t{hi:.0}", prof.0, gain(mc), gain(mi), mi * 7.5);
        }
    }
}
