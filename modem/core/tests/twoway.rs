//! Data in both directions within one session.

use ratchet_core::channel::Watterson;
use ratchet_core::frame::Mode;
use ratchet_core::link::{Calls, Config, Event, Policy, Role, Station};
use ratchet_core::rng::Rng;
use ratchet_core::BLOCK;

fn station(role: Role, my: &str, to: &str) -> Station {
    Station::new(Config {
        role,
        mode: Mode::Ir,
        margin_db: -3.0,
        start_level: 2,
        policy: Policy::Fixed,
        calls: Some(Calls { my: my.into(), to: to.into() }),
    })
}

fn bytes(n: usize, seed: u64) -> Vec<u8> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| r.next_u64() as u8).collect()
}

/// Two stations and what each has received, with a log of both.
struct Pair {
    a: Station,
    b: Station,
    to_a: Watterson,
    to_b: Watterson,
    tx_a: Vec<f32>,
    tx_b: Vec<f32>,
    got_a: Vec<u8>,
    got_b: Vec<u8>,
    ev_a: Vec<Event>,
    ev_b: Vec<Event>,
    log: Vec<String>,
    /// Seconds during which A hears nothing, and likewise B.
    deaf_a: Option<(f64, f64)>,
    deaf_b: Option<(f64, f64)>,
}

impl Pair {
    fn new(snr: f32, doppler: f32, seed: u64) -> Pair {
        Pair {
            a: station(Role::Send, "W6AAA", "K7BBB"),
            b: station(Role::Recv, "K7BBB", ""),
            to_a: Watterson::new(snr, doppler, 1.0, seed, 100 + seed),
            to_b: Watterson::new(snr, doppler, 1.0, seed, 200 + seed),
            tx_a: vec![0.0; BLOCK],
            tx_b: vec![0.0; BLOCK],
            got_a: vec![],
            got_b: vec![],
            ev_a: vec![],
            ev_b: vec![],
            log: vec![],
            deaf_a: None,
            deaf_b: None,
        }
    }
    fn secs(&self) -> f64 {
        self.a.seconds()
    }
    fn step(&mut self) {
        let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
        self.to_a.process(&self.tx_b, &mut rx_a);
        self.to_b.process(&self.tx_a, &mut rx_b);
        let t = self.secs();
        if self.deaf_a.is_some_and(|(x, y)| t >= x && t < y) {
            rx_a.iter_mut().for_each(|v| *v = 0.0);
        }
        if self.deaf_b.is_some_and(|(x, y)| t >= x && t < y) {
            rx_b.iter_mut().for_each(|v| *v = 0.0);
        }
        self.a.process(&rx_a, &mut self.tx_a);
        self.b.process(&rx_b, &mut self.tx_b);
        self.got_a.extend(self.a.take_data());
        self.got_b.extend(self.b.take_data());
        self.ev_a.extend(self.a.take_events());
        self.ev_b.extend(self.b.take_events());
        self.log.extend(self.a.take_log().into_iter().map(|l| format!("A {l}")));
        self.log.extend(self.b.take_log().into_iter().map(|l| format!("B {l}")));
    }
    /// Steps until `done` holds; panics with the log if `limit` seconds pass first.
    fn until(&mut self, limit: f64, what: &str, mut done: impl FnMut(&Pair) -> bool) {
        while !done(self) {
            assert!(self.secs() < limit, "{what}: not by {limit} s\n{}", self.log.join("\n"));
            self.step();
        }
    }
    fn run_for(&mut self, secs: f64) {
        let end = self.secs() + secs;
        while self.secs() < end {
            self.step();
        }
    }
    fn count(&self, word: &str) -> usize {
        self.log.iter().filter(|l| l.contains(word)).count()
    }
}

#[test]
fn a_conversation_goes_back_and_forth() {
    for (snr, doppler, limit) in [(20.0, 0.0, 120.0), (6.0, 0.5, 400.0), (0.0, 0.2, 900.0)] {
        let (m1, m2, m3) = (bytes(3000, 1), bytes(2000, 2), bytes(1000, 3));
        let mut p = Pair::new(snr, doppler, 7);
        p.a.push_data(&m1);
        p.until(limit, "first message", |p| p.got_b.len() == m1.len());
        p.b.push_data(&m2);
        p.until(limit, "the reply", |p| p.got_a.len() == m2.len());
        p.a.push_data(&m3);
        p.a.close_input();
        p.until(limit, "the close", |p| p.a.finished() && p.b.finished());
        let all: Vec<u8> = m1.iter().chain(&m3).copied().collect();
        assert!(p.got_b == all && p.got_a == m2, "data differs at {snr} dB");
        assert_eq!(p.ev_a, [Event::Connected("K7BBB".into()), Event::Disconnected("K7BBB".into(), "closed")]);
        assert_eq!(
            p.ev_b,
            [Event::Connected("W6AAA".into()), Event::Disconnected("W6AAA".into(), "closed by the other station")]
        );
    }
}

#[test]
fn the_called_station_can_speak_first() {
    // As in a Winlink session: the caller connects and says nothing.
    let hello = bytes(300, 4);
    let mut p = Pair::new(20.0, 0.0, 7);
    p.b.push_data(&hello);
    p.until(15.0, "the greeting", |p| p.got_a.len() == hello.len());
    assert!(p.got_a == hello);
    assert!(p.secs() < 12.0, "the greeting took {} s", p.secs());
}

#[test]
fn both_can_have_something_to_say_at_once() {
    let (m1, m2) = (bytes(5000, 5), bytes(4000, 6));
    let mut p = Pair::new(6.0, 0.5, 9);
    p.a.push_data(&m1);
    p.b.push_data(&m2);
    p.until(400.0, "both messages", |p| p.got_b.len() == m1.len() && p.got_a.len() == m2.len());
    assert!(p.got_b == m1 && p.got_a == m2);
}

#[test]
fn many_short_exchanges_stay_quick() {
    // Twenty messages of 200 bytes, alternating, on a good channel.
    let mut p = Pair::new(20.0, 0.0, 7);
    let (mut sent_a, mut sent_b) = (Vec::new(), Vec::new());
    for i in 0..10 {
        let (x, y) = (bytes(200, 10 + i), bytes(200, 30 + i));
        p.a.push_data(&x);
        sent_a.extend(&x);
        let n = sent_a.len();
        p.until(300.0, "A's message", |p| p.got_b.len() == n);
        p.b.push_data(&y);
        sent_b.extend(&y);
        let n = sent_b.len();
        p.until(300.0, "B's message", |p| p.got_a.len() == n);
    }
    assert!(p.got_b == sent_a && p.got_a == sent_b);
    let per = (p.secs() - 3.0) / 20.0;
    // Each fits a quarter-length packet: 1.4 s on the air, and 0.9 s for the answer.
    assert!(per < 2.9, "{per:.1} s per message\n{}", p.log.join("\n"));
    eprintln!("200-byte messages: {per:.2} s each");
}

#[test]
fn a_lost_answer_at_the_handover_does_no_harm() {
    // A says "over"; B accepts and takes the turn, but A hears neither B's
    // answer nor the start of B's reply. Try the deaf spell at several moments.
    for from in [8.0, 9.0, 9.5, 10.0, 10.5, 11.0, 12.0, 14.0] {
        for len in [1.0, 2.5, 6.0] {
            let (m1, m2) = (bytes(400, 1), bytes(3000, 2));
            let mut p = Pair::new(20.0, 0.0, 7);
            p.deaf_a = Some((from, from + len));
            p.a.push_data(&m1);
            p.b.push_data(&m2);
            p.until(120.0, &format!("deaf from {from} for {len}"), |p| {
                p.got_b.len() == m1.len() && p.got_a.len() == m2.len()
            });
            assert!(p.got_b == m1 && p.got_a == m2, "deaf from {from} for {len}");
        }
    }
    // The same with B deaf, around the moment the turn comes back to A.
    for from in [3.0, 5.0, 8.0, 10.0, 12.0, 15.0, 18.0, 20.0] {
        let (m1, m2, m3) = (bytes(400, 1), bytes(1500, 2), bytes(900, 3));
        let mut p = Pair::new(20.0, 0.0, 7);
        p.deaf_b = Some((from, from + 2.5));
        p.a.push_data(&m1);
        p.b.push_data(&m2);
        let n = m2.len();
        p.until(200.0, &format!("B deaf from {from}: reply"), |p| p.got_a.len() == n);
        p.a.push_data(&m3);
        let n = m1.len() + m3.len();
        p.until(200.0, &format!("B deaf from {from}: third"), |p| p.got_b.len() == n);
        let all: Vec<u8> = m1.iter().chain(&m3).copied().collect();
        assert!(p.got_b == all && p.got_a == m2, "B deaf from {from}");
    }
}

#[test]
fn the_called_station_can_close() {
    let m1 = bytes(800, 1);
    let mut p = Pair::new(20.0, 0.0, 7);
    p.a.push_data(&m1);
    p.until(60.0, "the message", |p| p.got_b.len() == m1.len());
    p.b.close_input();
    let t = p.secs();
    p.until(60.0, "the close", |p| p.a.finished() && p.b.finished());
    assert!(p.secs() - t < 12.0, "closing took {} s", p.secs() - t);
    assert_eq!(p.ev_b.last(), Some(&Event::Disconnected("W6AAA".into(), "closed")));
    assert_eq!(p.ev_a.last(), Some(&Event::Disconnected("K7BBB".into(), "closed by the other station")));
}

#[test]
fn an_idle_session_grows_quiet_but_stays_open() {
    let m1 = bytes(500, 1);
    let mut p = Pair::new(20.0, 0.0, 7);
    p.a.push_data(&m1);
    p.until(60.0, "the message", |p| p.got_b.len() == m1.len());
    p.run_for(240.0);
    assert!(p.a.connected() && p.b.connected(), "the idle session dropped\n{}", p.log.join("\n"));
    // Offers at 1.5, 3, 6, 12, 24 s and then every 30 s: about a dozen in four minutes.
    let offers = p.count("id    de");
    assert!((8..=14).contains(&offers), "{offers} identification frames\n{}", p.log.join("\n"));
    // And either station can still be heard at once.
    let m2 = bytes(500, 2);
    p.a.push_data(&m2);
    let n = m1.len() + m2.len();
    p.until(p.secs() + 45.0, "data after the idle spell", |p| p.got_b.len() == n);
}

#[test]
fn fading_and_noise_do_not_corrupt_or_stall_a_long_exchange() {
    for seed in [1, 2, 3] {
        let mut p = Pair::new(3.0, 1.0, seed);
        let (mut sent_a, mut sent_b) = (Vec::new(), Vec::new());
        for i in 0..4 {
            let (x, y) = (bytes(1500, 50 + i), bytes(700, 70 + i));
            p.a.push_data(&x);
            sent_a.extend(&x);
            let n = sent_a.len();
            p.until(1500.0, "A's message", |p| p.got_b.len() == n);
            p.b.push_data(&y);
            sent_b.extend(&y);
            let n = sent_b.len();
            p.until(1500.0, "B's message", |p| p.got_a.len() == n);
        }
        assert!(p.got_b == sent_a && p.got_a == sent_b, "seed {seed}");
        assert!(p.a.connected() && p.b.connected());
    }
}

#[test]
fn a_long_transfer_identifies_at_least_every_ten_minutes() {
    let m = bytes(30_000, 8);
    let mut p = Pair::new(0.0, 0.2, 3);
    p.a.push_data(&m);
    p.a.close_input();
    p.until(3000.0, "the transfer", |p| p.a.finished());
    assert!(p.got_b == m);
    assert!(p.secs() > 700.0, "too short to test: {} s", p.secs());
    // Times at which A put its call sign on the air.
    let times: Vec<f64> = p
        .log
        .iter()
        .filter(|l| l.starts_with("A ") && (l.contains("call  ") || l.contains("id    de") || l.contains("bye   ")))
        .map(|l| l[2..].trim_start().split('s').next().unwrap().parse().unwrap())
        .collect();
    assert!(times.len() >= 3, "{times:?}");
    for w in times.windows(2) {
        assert!(w[1] - w[0] < 600.0, "{} s without identifying: {times:?}", w[1] - w[0]);
    }
}

#[test]
fn random_deaf_spells_never_stall_or_corrupt() {
    // Each station goes deaf for a few seconds at a random moment, over and
    // over, during a three-part exchange. Whatever is lost, the exchange must
    // finish, with every byte in place once.
    let mut r = Rng::new(99);
    let mut pick = |lo: f64, hi: f64| lo + (hi - lo) * ((r.next_u64() >> 11) as f64 / (1u64 << 53) as f64);
    let mut worst: f64 = 0.0;
    for trial in 0..60 {
        let (m1, m2, m3) = (bytes(700, 1), bytes(2500, 2), bytes(900, 3));
        let mut p = Pair::new(20.0, 0.0, 7);
        let (fa, fb) = (pick(3.0, 45.0), pick(3.0, 45.0));
        p.deaf_a = Some((fa, fa + pick(0.5, 7.0)));
        p.deaf_b = Some((fb, fb + pick(0.5, 7.0)));
        let what = format!("trial {trial}: A deaf {:?}, B deaf {:?}", p.deaf_a, p.deaf_b);
        p.a.push_data(&m1);
        p.b.push_data(&m2);
        let n = m2.len();
        p.until(400.0, &what, |p| p.got_a.len() == n);
        p.a.push_data(&m3);
        p.a.close_input();
        p.until(400.0, &what, |p| p.a.finished() && p.b.finished());
        let all: Vec<u8> = m1.iter().chain(&m3).copied().collect();
        assert!(p.got_b == all && p.got_a == m2, "{what}");
        worst = worst.max(p.secs());
    }
    assert!(worst < 200.0, "the slowest trial took {worst} s");
}

#[test]
fn short_messages_use_short_packets_on_poor_channels_too() {
    // Thirty-byte messages, as in the opening lines of a mail session.
    for (snr, doppler, limit) in [(20.0, 0.0, 2.6), (6.0, 0.5, 4.5), (0.0, 0.2, 8.0)] {
        let mut p = Pair::new(snr, doppler, 11);
        let (mut sent_a, mut sent_b) = (Vec::new(), Vec::new());
        let mut t0 = 0.0;
        for i in 0..12 {
            let (x, y) = (bytes(30, 100 + i), bytes(30, 200 + i));
            p.a.push_data(&x);
            sent_a.extend(&x);
            let n = sent_a.len();
            p.until(600.0, "A's line", |p| p.got_b.len() == n);
            if i == 0 {
                t0 = p.secs(); // the first carries the call and the first speed report
            }
            p.b.push_data(&y);
            sent_b.extend(&y);
            let n = sent_b.len();
            p.until(600.0, "B's line", |p| p.got_a.len() == n);
        }
        assert!(p.got_b == sent_a && p.got_a == sent_b);
        let per = (p.secs() - t0) / 23.0;
        eprintln!("30-byte messages at {snr} dB: {per:.2} s each");
        assert!(per < limit, "{per:.1} s per message at {snr} dB\n{}", p.log.join("\n"));
    }
}

#[test]
fn a_false_acknowledgement_is_found_out_and_repaired() {
    // B is deaf while A sends a packet, and A is then made to believe the
    // packet was accepted. Acknowledgements carry no checksum, so this can
    // happen, if rarely. The byte count in the control frames must catch it.
    for (first, more, close) in [(300, 2000, false), (300, 0, true), (3000, 0, true), (40, 40, true)] {
        let (m1, m2) = (bytes(first, 1), bytes(more, 2));
        let mut p = Pair::new(20.0, 0.0, 7);
        p.until(10.0, "the session", |p| p.a.connected() && p.b.connected());
        p.deaf_b = Some((p.secs(), p.secs() + 6.0));
        p.a.push_data(&m1);
        p.until(60.0, "A to be waiting", |p| p.count("A ") >= 3);
        let mut forged = false;
        while !forged {
            p.step();
            forged = p.a.hear_false_ack();
            assert!(p.secs() < 30.0, "never waited for an acknowledgement");
        }
        p.a.push_data(&m2);
        if close {
            p.a.close_input();
        }
        let n = first + more;
        p.until(200.0, "the data, despite the false acknowledgement", |p| p.got_b.len() == n);
        let all: Vec<u8> = m1.iter().chain(&m2).copied().collect();
        assert!(p.got_b == all, "{first}+{more}: bytes differ");
        assert!(p.count("sending the rest again") >= 1, "{first}+{more}: no repair was needed?\n{}", p.log.join("\n"));
        if close {
            p.until(260.0, "the close", |p| p.a.finished() && p.b.finished());
            assert_eq!(p.ev_a.last(), Some(&Event::Disconnected("K7BBB".into(), "closed")));
        }
    }
}

#[test]
fn a_station_can_be_driven_while_it_runs() {
    use ratchet_core::link::{State, Summary};
    // As a host program drives it: both stations start idle, and are told what to do.
    let mut p = Pair::new(20.0, 0.0, 7);
    p.a = station(Role::Recv, "W6AAA", "");
    p.b = station(Role::Recv, "K7BBB", "");
    p.b.set_listening(false);
    p.run_for(3.0);
    assert_eq!((p.a.state(), p.b.state()), (State::Idle, State::Idle));
    assert!(p.log.is_empty(), "idle stations transmitted: {:?}", p.log);

    // Nobody is listening: the call fails after the tries asked for.
    assert!(p.a.call("K7BBB", 3));
    assert_eq!(p.a.state(), State::Calling);
    assert!(!p.a.call("K7BBB", 3), "a second call was accepted during the first");
    p.until(30.0, "the call to fail", |p| p.a.state() == State::Idle);
    assert_eq!(p.ev_a, [Event::CallFailed("K7BBB".into())]);
    assert_eq!(p.a.take_summary(), Some(Summary::default()));
    assert_eq!(p.count("call  "), 3);

    // Now it listens.
    p.b.set_listening(true);
    assert!(p.a.call("K7BBB", 0));
    p.until(60.0, "the session", |p| p.a.state() == State::Connected && p.b.state() == State::Connected);
    assert!(p.b.incoming() && !p.a.incoming());
    let (m1, m2) = (bytes(900, 1), bytes(400, 2));
    p.a.push_data(&m1);
    p.b.push_data(&m2);
    p.until(120.0, "both messages", |p| p.got_b.len() == 900 && p.got_a.len() == 400);
    assert_eq!(p.a.progress(), (900, 900));
    assert!(p.a.take_link().is_some());
    p.b.close_input();
    p.until(150.0, "the close", |p| p.a.state() == State::Idle && p.b.state() == State::Idle);
    assert_eq!(p.b.take_summary(), Some(Summary { delivered: 400, lost: 0, received: 900 }));
    assert_eq!(p.a.take_summary(), Some(Summary { delivered: 900, lost: 0, received: 400 }));
    assert!(p.a.take_heard().iter().any(|(from, _, _)| from == "K7BBB"));

    // A second session, the other way round, on the same two stations.
    let t = p.secs();
    p.got_a.clear();
    p.got_b.clear();
    assert!(p.b.call("W6AAA", 0));
    p.until(t + 30.0, "the second session", |p| p.a.state() == State::Connected && p.b.state() == State::Connected);
    assert!(p.a.incoming());
    let m3 = bytes(5000, 3);
    p.b.push_data(&m3);
    p.until(t + 60.0, "some of the data", |p| p.got_a.len() >= 400);
    // And it is cut short.
    assert!(p.b.abort());
    p.until(t + 90.0, "the abort", |p| p.a.state() == State::Idle && p.b.state() == State::Idle);
    assert_eq!(p.ev_b.last(), Some(&Event::Disconnected("W6AAA".into(), "aborted")));
    assert_eq!(p.ev_a.last(), Some(&Event::Disconnected("K7BBB".into(), "closed by the other station")));
    let s = p.b.take_summary().unwrap();
    assert!(s.lost > 0 && s.delivered + s.lost == 5000, "{s:?}");
    assert!(m3.starts_with(&p.got_a));
    assert!(!p.a.abort() && !p.b.identify());
}

#[test]
fn the_transmitter_can_be_keyed_ahead_of_every_transmission() {
    // A host is told to key the transmitter when `transmission()` first says
    // there is one. With a key lead set, that must be at least the lead
    // before the first sample, for every kind of frame, and the end it names
    // must be where the audio ends.
    for lead in [400u64, 2400] {
        let mut p = Pair::new(20.0, 0.2, 11);
        p.a = station(Role::Recv, "W6AAA", "");
        p.b = station(Role::Recv, "K7BBB", "");
        p.a.set_key_lead(lead);
        p.b.set_key_lead(lead);
        p.run_for(1.0);
        assert!(p.a.call("K7BBB", 0));
        let (m1, m2) = (bytes(3000, 5), bytes(700, 6));
        p.a.push_data(&m1);
        p.b.push_data(&m2);
        // For each station: when keying was announced, and the transmissions seen.
        let mut keyed: [Option<(u64, u64, u64, bool)>; 2] = [None, None];
        let mut count = [0u32; 2];
        let mut closed = false;
        while p.secs() < 200.0 && !(closed && p.a.state() == ratchet_core::link::State::Idle && p.b.state() == ratchet_core::link::State::Idle && keyed == [None, None]) {
            p.step();
            if !closed && p.got_b.len() == 3000 && p.got_a.len() == 700 {
                p.a.close_input();
                closed = true;
            }
            for (i, (st, tx)) in [(&p.a, &p.tx_a), (&p.b, &p.tx_b)].into_iter().enumerate() {
                // The block just written starts at sample `now`.
                let block_start = st.now();
                let loud = tx.iter().position(|v| *v != 0.0).map(|k| block_start + k as u64);
                match (keyed[i], st.transmission()) {
                    (None, Some((start, end))) => {
                        assert!(start >= st.now() + lead, "station {i}: {} samples of warning, not {lead}", start as i64 - st.now() as i64);
                        assert!(loud.map_or(true, |l| l >= start), "station {i}: audio before the announced start");
                        keyed[i] = Some((start, end, st.now(), false));
                    }
                    (Some((start, end, at, heard)), now) => {
                        if let Some(l) = loud {
                            assert!(l >= start && l < end, "station {i}: audio at {l} outside {start}..{end}");
                            assert!(l >= at + lead, "station {i}: audio {} samples after keying, not {lead}", l - at);
                            keyed[i] = Some((start, end, at, true));
                        }
                        match now {
                            None => {
                                assert!(heard || keyed[i].unwrap().3, "station {i}: keyed for nothing");
                                count[i] += 1;
                                keyed[i] = None;
                            }
                            // One transmission straight after another: the same keying covers it.
                            Some((s2, e2)) if (s2, e2) != (start, end) => keyed[i] = Some((s2, e2, at, keyed[i].unwrap().3)),
                            _ => {}
                        }
                    }
                    (None, None) => assert!(loud.is_none(), "station {i}: audio without keying"),
                }
            }
        }
        assert!(closed && p.got_b == m1 && p.got_a == m2, "lead {lead}: transfer incomplete at {:.0} s", p.secs());
        assert!(count[0] > 5 && count[1] > 5, "{count:?}");
    }
}

#[test]
fn radios_tuned_apart_still_talk() {
    // Two radios are never on the same frequency. One direction is then
    // heard too high and the other too low by the same amount.
    for (hz, snr, doppler) in [(0.0f32, 12.0, 0.5), (7.0, 12.0, 0.5), (-18.0, 12.0, 0.5), (33.0, 6.0, 0.2), (-52.0, 6.0, 1.0), (71.0, 20.0, 0.0), (-90.0, 3.0, 0.5)] {
        let mut p = Pair::new(snr, doppler, 21);
        p.to_b.set_offset(hz);
        p.to_a.set_offset(-hz);
        p.a = station(Role::Send, "W6AAA", "K7BBB");
        p.b = station(Role::Recv, "K7BBB", "");
        let (m1, m2) = (bytes(4000, 7), bytes(1500, 8));
        p.a.push_data(&m1);
        p.b.push_data(&m2);
        p.until(400.0, &format!("both messages at {hz} Hz"), |p| p.got_b.len() == 4000 && p.got_a.len() == 1500);
        assert!(p.got_b == m1 && p.got_a == m2, "corrupt at {hz} Hz");
        eprintln!("offset {hz:+5.0} Hz at {snr} dB: both messages in {:.0} s", p.secs());
    }
}
