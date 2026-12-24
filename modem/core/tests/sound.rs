//! A sounding through the channel simulator: what the reading of it says.

use ratchet_core::channel::Watterson;
use ratchet_core::sound::{analyse, transmit, Report, LEVELS};

/// The sequence through a channel, with silence either side.
fn through(snr: f32, doppler: f32, delay_ms: f32, hz: f32, seed: u64) -> Report {
    let (wave, _) = transmit("W6AAA");
    let mut x = vec![0f32; 4000];
    x.extend(&wave);
    x.extend(vec![0f32; 4000]);
    let mut ch = Watterson::new(snr, doppler, delay_ms, seed, 900 + seed);
    ch.set_offset(hz);
    let mut y = vec![0f32; x.len()];
    ch.process(&x, &mut y);
    analyse(&y)
}

#[test]
fn a_strong_steady_signal_gives_every_packet_at_once() {
    let r = through(25.0, 0.0, 1.0, 37.0, 1);
    assert_eq!(r.calls, vec!["W6AAA".to_string()]);
    assert!((r.offset_hz.unwrap() - 37.0).abs() < 1.0, "offset read as {:?}", r.offset_hz);
    assert!(r.slots.iter().all(|s| s.first && s.again), "{:#?}", r.slots.iter().map(|s| (s.level, s.first, s.again)).collect::<Vec<_>>());
    assert_eq!(r.discard, r.ir);
}

#[test]
fn below_every_level_nothing_is_claimed() {
    let r = through(-12.0, 0.5, 1.0, 0.0, 2);
    assert_eq!((r.discard.packets, r.chase.packets, r.ir.packets), (0, 0, 0));
}

#[test]
fn keeping_failed_frames_never_delivers_less_and_usually_more() {
    // Fading paths at signal levels where some packets fail at first. What
    // decodes from one transmission still decodes with more added, so on
    // every path Chase and incremental redundancy deliver at least the
    // packets whose first transmission got through; over all of them they
    // deliver more than discarding does, in less air time for IR.
    let (mut discard, mut chase, mut ir) = (0, 0, 0);
    let (mut t_discard, mut t_ir) = (0f32, 0f32);
    for seed in 0..12u64 {
        let snr = [3.0, 6.0, 9.0, 12.0][seed as usize % 4];
        let r = through(snr, 0.5, 1.0, -22.0, 10 + seed);
        for s in &r.slots {
            assert!(!s.first || (s.chase && s.ir1 && s.ir2), "level {} at {snr} dB, seed {seed}", s.level);
        }
        discard += r.discard.packets;
        chase += r.chase.packets;
        ir += r.ir.packets;
        t_discard += r.discard.seconds;
        t_ir += r.ir.seconds;
    }
    let all = 12 * LEVELS.len();
    println!("of {all} packets: discard {discard}, Chase {chase}, IR {ir}; air time discard {t_discard:.0} s, IR {t_ir:.0} s");
    assert!(discard > all / 6 && discard < all, "the paths must be neither easy nor hopeless: {discard} of {all}");
    assert!(chase >= discard, "Chase {chase} against discard {discard}");
    assert!(ir > discard, "IR {ir} against discard {discard}");
    assert!(t_ir < t_discard);
}
