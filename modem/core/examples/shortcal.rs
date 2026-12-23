//! Frame error rate of each short level on a steady channel, at and around
//! the threshold of the ordinary level it is paired with.
use ratchet_core::channel::Watterson;
use ratchet_core::fec::{encode, send_order, viterbi, TAIL};
use ratchet_core::frame::{self, Header, Mode, SHORT, SHORT_BASE, SHORT_EQUIV, THRESHOLDS};
use ratchet_core::ofdm::{payload_bits, Ofdm, HDR_SYMS, SYM};
use ratchet_core::rng::Rng;

fn main() {
    let frames = 200;
    let mut ofdm = Ofdm::new();
    let mut rng = Rng::new(1);
    for i in 0..SHORT.len() {
        let level = SHORT_BASE + i;
        let bps = frame::spec(level).bps;
        let k = frame::info_bits(level);
        let order = send_order(k + TAIL);
        let nb = payload_bits(HDR_SYMS, bps);
        let thr = THRESHOLDS[SHORT_EQUIV[i]];
        print!("level {level} ({} bytes), paired with level {} at {thr:5.1} dB:", frame::capacity(level), SHORT_EQUIV[i]);
        for d in [-1.0, 0.0, 1.0] {
            let mut ch = Watterson::new(thr + d, 0.0, 1.0, 1, 100 + level as u64);
            let mut fail = 0;
            for f in 0..frames {
                let data: Vec<u8> = (0..frame::capacity(level)).map(|_| rng.next_u64() as u8).collect();
                let info = frame::build_info(&data, 0, level, f as u8 & 63);
                let code = encode(&info);
                let bits: Vec<u8> = (0..nb).map(|i| code[order[i % order.len()] as usize]).collect();
                let hdr = Header { level, pkt: f as u8 & 63, txn: 0, last: false, mode: Mode::Chase };
                let mut x = ofdm.modulate(&encode(&hdr.to_bits()), &bits, HDR_SYMS, bps);
                x.extend(std::iter::repeat(0.0).take(200));
                let mut y = vec![0.0; x.len()];
                ch.process(&x, &mut y);
                let soft = ofdm.demodulate(&y[63..63 + HDR_SYMS * SYM], HDR_SYMS, bps);
                let mut buf = vec![0f32; 3 * (k + TAIL)];
                for (i, v) in soft.payload.iter().enumerate() {
                    buf[order[i % order.len()] as usize] += v;
                }
                let out = viterbi(&buf, k + TAIL);
                if frame::parse_info(&out[..k], level, f as u8 & 63).is_none() {
                    fail += 1;
                }
            }
            print!("  {:+.0} dB: {:4.1}% fail", d, 100.0 * fail as f64 / frames as f64);
        }
        println!();
    }
}
