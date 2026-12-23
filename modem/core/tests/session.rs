//! Sessions: calling, accepting, closing, identifying and timing out.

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

struct Run {
    a_events: Vec<Event>,
    b_events: Vec<Event>,
    got: Vec<u8>,
    a_log: Vec<String>,
    b_log: Vec<String>,
    secs: f64,
}

/// Runs `a` (sender) and `b` against each other until `a` finishes or `limit`
/// seconds pass. `deaf` gives a stretch of seconds during which `a` hears nothing.
fn run(mut a: Station, mut b: Station, snr: f32, doppler: f32, limit: f64, deaf: Option<(f64, f64)>) -> Run {
    let mut to_a = Watterson::new(snr, doppler, 1.0, 7, 100);
    let mut to_b = Watterson::new(snr, doppler, 1.0, 7, 200);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let mut out = Run { a_events: vec![], b_events: vec![], got: vec![], a_log: vec![], b_log: vec![], secs: 0.0 };
    while !a.finished() && a.seconds() < limit {
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        if deaf.is_some_and(|(from, to)| a.seconds() >= from && a.seconds() < to) {
            rx_a.iter_mut().for_each(|v| *v = 0.0);
        }
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        out.got.extend(b.take_data());
        out.a_events.extend(a.take_events());
        out.b_events.extend(b.take_events());
        out.a_log.extend(a.take_log());
        out.b_log.extend(b.take_log());
    }
    // Let the receiver finish hearing and answering the last frame.
    for _ in 0..200 {
        to_b.process(&tx_a, &mut rx_b);
        to_a.process(&tx_b, &mut rx_a);
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        out.b_events.extend(b.take_events());
    }
    out.secs = a.seconds();
    out
}

fn data(n: usize) -> Vec<u8> {
    let mut r = Rng::new(5);
    (0..n).map(|_| r.next_u64() as u8).collect()
}

#[test]
fn a_session_opens_carries_data_and_closes() {
    for (snr, doppler) in [(20.0, 0.0), (6.0, 0.5), (0.0, 0.2)] {
        let sent = data(6_000);
        let mut a = station(Role::Send, "W6AAA", "K7BBB-5");
        let b = station(Role::Recv, "K7BBB-5", "");
        a.push_data(&sent);
        a.close_input();
        let r = run(a, b, snr, doppler, 900.0, None);
        let what = format!("{snr} dB, {doppler} Hz\n{}", r.a_log.join("\n"));
        assert!(r.got == sent, "{} of {} bytes at {what}", r.got.len(), sent.len());
        assert_eq!(
            r.a_events,
            [Event::Connected("K7BBB-5".into()), Event::Disconnected("K7BBB-5".into(), "closed")],
            "{what}"
        );
        assert_eq!(
            r.b_events,
            [
                Event::Connected("W6AAA".into()),
                Event::Disconnected("W6AAA".into(), "closed by the other station")
            ],
            "{what}"
        );
    }
}

#[test]
fn a_call_to_someone_else_goes_unanswered() {
    let mut a = station(Role::Send, "W6AAA", "N0CCC");
    let b = station(Role::Recv, "K7BBB", "");
    a.push_data(&data(500));
    a.close_input();
    let r = run(a, b, 20.0, 0.0, 120.0, None);
    assert_eq!(r.a_events, [Event::CallFailed("N0CCC".into())]);
    assert!(r.b_events.is_empty(), "{:?}", r.b_events);
    assert!(r.got.is_empty());
    assert!(r.secs < 45.0, "the caller kept calling for {} s", r.secs);
    // The listener transmitted nothing: every line of its log is something heard.
    assert!(r.b_log.iter().all(|l| l.contains("heard")), "{:?}", r.b_log);
}

#[test]
fn a_lost_accept_is_repeated() {
    // The caller hears nothing for the first five seconds, so it misses the
    // first answer and must call again; the listener must answer again.
    let sent = data(2_000);
    let mut a = station(Role::Send, "W6AAA", "K7BBB");
    let b = station(Role::Recv, "K7BBB", "");
    a.push_data(&sent);
    a.close_input();
    let r = run(a, b, 20.0, 0.0, 300.0, Some((0.0, 5.0)));
    assert!(r.got == sent);
    assert_eq!(r.b_events.iter().filter(|e| matches!(e, Event::Connected(_))).count(), 1);
    assert!(r.a_log.iter().filter(|l| l.contains("call ")).count() >= 2, "{:?}", r.a_log);
}

#[test]
fn a_link_that_goes_dead_times_out_on_both_sides() {
    // From 30 s on the caller hears nothing more.
    let mut a = station(Role::Send, "W6AAA", "K7BBB");
    let b = station(Role::Recv, "K7BBB", "");
    a.push_data(&data(400_000));
    a.close_input();
    let r = run(a, b, 20.0, 0.0, 400.0, Some((30.0, 1e9)));
    assert_eq!(r.a_events.last(), Some(&Event::Disconnected("K7BBB".into(), "link timed out")));
    assert!(r.secs > 140.0 && r.secs < 175.0, "gave up after {} s", r.secs);
    assert!(r.a_log.iter().any(|l| l.contains("bye ")), "the caller left without a goodbye");
    assert!(!r.got.is_empty());
}

#[test]
fn an_idle_session_stays_open_and_identifies() {
    // Data arrives, then nothing for two minutes, then the input closes.
    let sent = data(1_500);
    let mut a = station(Role::Send, "W6AAA", "K7BBB");
    let mut b = station(Role::Recv, "K7BBB", "");
    a.push_data(&sent);
    let mut to_a = Watterson::new(20.0, 0.0, 1.0, 7, 100);
    let mut to_b = Watterson::new(20.0, 0.0, 1.0, 7, 200);
    let (mut tx_a, mut tx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut rx_a, mut rx_b) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let (mut got, mut log, mut events) = (Vec::new(), Vec::new(), Vec::new());
    let mut closed = false;
    while !a.finished() && a.seconds() < 400.0 {
        if !closed && a.seconds() > 180.0 {
            a.close_input();
            closed = true;
        }
        to_a.process(&tx_b, &mut rx_a);
        to_b.process(&tx_a, &mut rx_b);
        a.process(&rx_a, &mut tx_a);
        b.process(&rx_b, &mut tx_b);
        got.extend(b.take_data());
        log.extend(a.take_log());
        events.extend(b.take_events());
    }
    assert!(got == sent);
    let ids = log.iter().filter(|l| l.contains("id  ")).count();
    assert!((4..=7).contains(&ids), "{ids} identifications in three idle minutes\n{}", log.join("\n"));
    assert!(a.finished(), "the session never closed");
    assert!(!events.iter().any(|e| matches!(e, Event::Disconnected(_, "link timed out"))), "{events:?}");
}
