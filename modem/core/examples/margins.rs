//! Measures throughput of the link on steady, interrupted and fading channels
//! for each repeat mode and margin policy.
//!
//!     cargo run --release --example margins -- [seconds] [seeds]

use ratchet_core::channel::Watterson;
use ratchet_core::frame::Mode;
use ratchet_core::link::{Config, Policy, Role, Station};
use ratchet_core::rng::Rng;
use ratchet_core::{BLOCK, FS, TX_RMS};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
struct Chan {
    name: &'static str,
    snr: f32,
    doppler: f32,
    /// Interference: SNR while a burst is on (None: no bursts).
    burst_snr: Option<f32>,
    /// A shared reverberant room with this direct-to-reverberant ratio in dB.
    room: Option<f32>,
    /// A steady interfering signal: centre in Hz, width in Hz, and how far
    /// below the wanted signal its power is, in dB.
    interferer: Option<(f32, f32, f32)>,
}

/// Noise confined to a narrow band: complex noise through two one-pole
/// low-pass filters, moved up to the centre frequency.
struct Interferer {
    rng: Rng,
    a: f32,
    s1: (f32, f32),
    s2: (f32, f32),
    phase: f32,
    step: f32,
    gain: f32,
}

impl Interferer {
    fn new(centre: f32, width: f32, below_db: f32, seed: u64) -> Interferer {
        let a = (-std::f32::consts::PI * width / FS as f32).exp();
        let mut i = Interferer {
            rng: Rng::new(seed),
            a,
            s1: (0.0, 0.0),
            s2: (0.0, 0.0),
            phase: 0.0,
            step: 2.0 * std::f32::consts::PI * centre / FS as f32,
            gain: 1.0,
        };
        // Set the level by measurement.
        let mut p = 0.0f64;
        for _ in 0..4 * FS {
            let v = i.next();
            p += (v * v) as f64;
        }
        let rms = (p / (4 * FS) as f64).sqrt() as f32;
        i.gain = TX_RMS * 10f32.powf(-below_db / 20.0) / rms;
        i
    }
    fn next(&mut self) -> f32 {
        let (x, y) = (self.rng.gauss() as f32, self.rng.gauss() as f32);
        self.s1 = (self.a * self.s1.0 + (1.0 - self.a) * x, self.a * self.s1.1 + (1.0 - self.a) * y);
        self.s2 = (self.a * self.s2.0 + (1.0 - self.a) * self.s1.0, self.a * self.s2.1 + (1.0 - self.a) * self.s1.1);
        self.phase = (self.phase + self.step) % (2.0 * std::f32::consts::PI);
        self.gain * (self.s2.0 * self.phase.cos() - self.s2.1 * self.phase.sin())
    }
    fn add(&mut self, a: &mut [f32], b: &mut [f32]) {
        for (x, y) in a.iter_mut().zip(b.iter_mut()) {
            let v = self.next();
            *x += v;
            *y += v;
        }
    }
}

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
    h.reverse(); // so that a dot product with the newest samples last convolves
    h
}

/// Noise bursts with exponential on and off times, heard by both stations.
struct Bursts {
    rng: Rng,
    sigma: f32,
    on: bool,
    left: f64,
}

impl Bursts {
    fn new(snr_db: f32, seed: u64) -> Bursts {
        let power = TX_RMS * TX_RMS;
        Bursts {
            rng: Rng::new(seed),
            sigma: (power * (FS as f32 / 6000.0) / 10f32.powf(snr_db / 10.0)).sqrt(),
            on: false,
            left: 4.0,
        }
    }
    fn add(&mut self, a: &mut [f32], b: &mut [f32]) {
        self.left -= a.len() as f64 / FS as f64;
        if self.left <= 0.0 {
            self.on = !self.on;
            let mean = if self.on { 3.0 } else { 8.0 };
            let u = (self.rng.next_u64() >> 11) as f64 / (1u64 << 53) as f64;
            self.left = -mean * (1.0 - u).ln();
        }
        if self.on {
            for (x, y) in a.iter_mut().zip(b.iter_mut()) {
                let n = self.sigma * self.rng.gauss() as f32;
                *x += n;
                *y += n;
            }
        }
    }
}

fn run(ch: Chan, mode: Mode, margin: f32, policy: Policy, levels: bool, seed: u64, secs: f64) -> (f64, f64) {
    let mut r = Rng::new(seed);
    let data: Vec<u8> = (0..(secs * 400.0) as usize).map(|_| r.next_u64() as u8).collect();
    let cfg = |role| Config { role, mode, margin_db: margin, start_level: 2, policy, calls: None };
    let mut a = Station::new(cfg(Role::Send));
    let mut b = Station::new(cfg(Role::Recv));
    b.set_level_learning(levels);
    a.push_data(&data);
    let mut to_a = Watterson::new(ch.snr, ch.doppler, 1.0, 1000 + seed, 100 + seed);
    let mut to_b = Watterson::new(ch.snr, ch.doppler, 1.0, 1000 + seed, 200 + seed);
    let mut bursts = ch.burst_snr.map(|s| Bursts::new(s, 300 + seed));
    let mut interferer = ch.interferer.map(|(f, w, d)| Interferer::new(f, w, d, 500 + seed));
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut got = 0usize;
    let h = ch.room.map(|dr| room(0.4, dr, 11 + seed));
    let latency = FS / 10;
    let mut air: Vec<f32> = vec![0.0; h.as_ref().map_or(0, |h| h.len()) + latency];
    let mut silent = Watterson::new(ch.snr, 0.0, 1.0, 0, 400 + seed);
    let mut wet = vec![0f32; BLOCK];
    while a.seconds() < secs {
        if let Some(h) = &h {
            // One loudspeaker, one microphone: both stations hear the sum of both.
            for (i, w) in wet.iter_mut().enumerate() {
                air.push(tx_a[i] + tx_b[i]);
                let end = air.len() - latency;
                *w = h.iter().zip(&air[end - h.len()..end]).map(|(x, y)| x * y).sum();
            }
            let keep = h.len() + latency;
            let cut = air.len() - keep;
            air.drain(..cut);
            silent.process(&wet, &mut rx_a);
            rx_b.copy_from_slice(&rx_a);
        } else {
            to_a.process(&tx_b, &mut rx_a);
            to_b.process(&tx_a, &mut rx_b);
        }
        if let Some(bu) = &mut bursts {
            bu.add(&mut rx_a, &mut rx_b);
        }
        if let Some(it) = &mut interferer {
            it.add(&mut rx_a, &mut rx_b);
        }
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        let d = b.take_data();
        assert!(d[..] == data[got..got + d.len()], "corrupt data");
        got += d.len();
    }
    let s = &b.stats;
    let first_fail = 0.0f64.max(s.repeated as f64 / s.packets.max(1) as f64);
    (got as f64 * 8.0 / secs, first_fail)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let secs: f64 = args.get(1).map_or(900.0, |s| s.parse().unwrap());
    let seeds: u64 = args.get(2).map_or(2, |s| s.parse().unwrap());
    let which = args.get(3).map_or("all", |s| s.as_str()).to_string();
    let mut chans = vec![
        Chan { name: "steady  8 dB", snr: 8.0, doppler: 0.0, burst_snr: None, room: None, interferer: None },
        Chan { name: "steady 14 dB", snr: 14.0, doppler: 0.0, burst_snr: None, room: None, interferer: None },
        Chan { name: "steady 20 dB", snr: 20.0, doppler: 0.0, burst_snr: None, room: None, interferer: None },
        Chan { name: "bursts 20/8 dB", snr: 20.0, doppler: 0.0, burst_snr: Some(8.0), room: None, interferer: None },
        Chan { name: "bursts 12/2 dB", snr: 12.0, doppler: 0.0, burst_snr: Some(2.0), room: None, interferer: None },
    ];
    if which == "room" {
        chans = vec![
            Chan { name: "room D/R 10", snr: 25.0, doppler: 0.0, burst_snr: None, room: Some(10.0), interferer: None },
            Chan { name: "room D/R 15", snr: 25.0, doppler: 0.0, burst_snr: None, room: Some(15.0), interferer: None },
            Chan { name: "room D/R 20", snr: 25.0, doppler: 0.0, burst_snr: None, room: Some(20.0), interferer: None },
            Chan { name: "room D/R 15 + bursts", snr: 25.0, doppler: 0.0, burst_snr: Some(10.0), room: Some(15.0), interferer: None },
        ];
    }
    if which == "interferer" || which == "levels" {
        let c = |name, snr, doppler, i| Chan { name, snr, doppler, burst_snr: None, room: None, interferer: Some(i) };
        let ordinary = if which == "levels" { chans.clone() } else { Vec::new() };
        chans = vec![
            c("steady 20 dB, 100 Hz wide at 1000 Hz, equal power", 20.0, 0.0, (1000.0, 100.0, 0.0)),
            c("steady 20 dB, 100 Hz wide at 1000 Hz, 10 dB down", 20.0, 0.0, (1000.0, 100.0, 10.0)),
            c("steady 20 dB, 10 Hz wide at 1203 Hz, equal power", 20.0, 0.0, (1203.0, 10.0, 0.0)),
            c("steady 20 dB, 500 Hz wide at 900 Hz, 3 dB down", 20.0, 0.0, (900.0, 500.0, 3.0)),
            c("fading 6 dB 0.2 Hz, 100 Hz wide at 1000 Hz, equal power", 6.0, 0.2, (1000.0, 100.0, 0.0)),
            c("fading 12 dB 0.2 Hz, 100 Hz wide at 1500 Hz, equal power", 12.0, 0.2, (1500.0, 100.0, 0.0)),
        ];
        chans.extend(ordinary);
    }
    if which == "tuneroom" || which == "finalroom" {
        chans = vec![
            Chan { name: "room D/R 15", snr: 25.0, doppler: 0.0, burst_snr: None, room: Some(15.0), interferer: None },
            Chan { name: "room D/R 15 + bursts", snr: 25.0, doppler: 0.0, burst_snr: Some(10.0), room: Some(15.0), interferer: None },
        ];
    }
    for (snr, sn) in [(0.0, " 0"), (6.0, " 6"), (12.0, "12")] {
        if which.contains("room") || which == "interferer" { break; }
        for (d, dn) in [(0.1, "0.1"), (0.2, "0.2"), (1.0, "1.0")] {
            let name: &'static str = Box::leak(format!("fading {sn} dB {dn} Hz").into_boxed_str());
            chans.push(Chan { name, snr, doppler: d, burst_snr: None, room: None, interferer: None });
        }
    }
    let mut pols: Vec<(String, Option<f32>, Policy, bool)> = Vec::new();
    if which == "all" || which == "fixed" || which == "room" {
        for m in [-4.0, -2.0, 0.0, 2.0, 4.0] {
            pols.push((format!("fixed{m:+.0}"), Some(m), Policy::Fixed, false));
        }
    }
    if which == "all" || which == "loop" || which == "room" {
        for p in [0.05, 0.1, 0.2, 0.35, 0.5] {
            pols.push((format!("loop{p:.2}"), None, Policy::Loop { target: p, deep: 0.0 }, false));
        }
    }
    if which == "tune" || which == "tuneroom" {
        pols.push(("default".into(), None, Policy::Fixed, false));
        for (t, d) in [(0.15, 1.0), (0.25, 1.0), (0.35, 1.0), (0.45, 1.0), (0.45, 2.0), (0.35, 2.0), (0.25, 2.0)] {
            pols.push((format!("L{t:.2}/d{d:.0}"), None, Policy::Loop { target: t, deep: d }, false));
        }
    }
    if which == "final" || which == "finalroom" || which == "interferer" {
        pols.push(("default".into(), None, Policy::Fixed, false));
        pols.push(("learned".into(), None, Policy::Auto, false));
    }
    if which == "levels" {
        pols.push(("default".into(), None, Policy::Fixed, false));
        pols.push(("per-level".into(), None, Policy::Fixed, true));
    }
    if which == "readapt" {
        for m in [0.0, 2.0, 4.0] {
            pols.push((format!("fixed{m:+.0}"), Some(m), Policy::Fixed, false));
            pols.push((format!("readapt{m:+.0}"), Some(m), Policy::Fixed, false));
        }
    }
    let modes = [Mode::Discard, Mode::Chase, Mode::Ir];
    let mut jobs = Vec::new();
    for (ci, _) in chans.iter().enumerate() {
        for (mi, _) in modes.iter().enumerate() {
            if which == "readapt" && mi > 0 { continue; }
            for (pi, _) in pols.iter().enumerate() {
                for seed in 0..seeds {
                    jobs.push((ci, mi, pi, seed));
                }
            }
        }
    }
    let jobs = Arc::new(Mutex::new(jobs));
    let out = Arc::new(Mutex::new(Vec::new()));
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let (jobs, out, chans, pols) = (jobs.clone(), out.clone(), chans.clone(), pols.clone());
            std::thread::spawn(move || loop {
                let Some((ci, mi, pi, seed)) = jobs.lock().unwrap().pop() else { break };
                let mode = [Mode::Discard, Mode::Chase, Mode::Ir][mi];
                let start = [2.0, -2.0, -3.0][mi];
                let (_, m, pol, levels) = &pols[pi];
                let (bps, rep) = run(chans[ci], mode, m.unwrap_or(start), *pol, *levels, seed, secs);
                out.lock().unwrap().push((ci, mi, pi, seed, bps, rep));
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let out = out.lock().unwrap();
    println!("channel\tmode\tpolicy\tbit/s\trepeat_frac");
    for (ci, c) in chans.iter().enumerate() {
        for (mi, m) in modes.iter().enumerate() {
            for (pi, p) in pols.iter().enumerate() {
                let v: Vec<_> = out.iter().filter(|o| (o.0, o.1, o.2) == (ci, mi, pi)).collect();
                if v.is_empty() { continue; }
                let bps = v.iter().map(|o| o.4).sum::<f64>() / v.len() as f64;
                let rep = v.iter().map(|o| o.5).sum::<f64>() / v.len() as f64;
                println!("{}\t{:?}\t{}\t{:.0}\t{:.2}", c.name, m, p.0, bps, rep);
            }
        }
    }
}
