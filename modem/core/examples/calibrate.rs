//! Measures each speed level's threshold on a steady channel: the lowest SNR,
//! in 0.5 dB steps, at which no more than 10% of frames fail, here and at the
//! next step up. Prints the values for `frame::THRESHOLDS`.
//!
//!     cargo run --release --example calibrate

use ratchet_core::channel::Watterson;
use ratchet_core::fec::{encode, send_order, viterbi, TAIL};
use ratchet_core::frame::{self, Header, Mode, LEVELS};
use ratchet_core::ofdm::{payload_bits, Ofdm, NSYM_FULL, SYM};
use ratchet_core::rng::Rng;

fn main() {
    let frames = 40;
    let mut ofdm = Ofdm::new();
    let mut rng = Rng::new(1);
    let mut thr: Vec<f32> = Vec::new();
    for level in 0..LEVELS.len() {
        let bps = LEVELS[level].bps;
        let k = frame::info_bits(level);
        let order = send_order(k + TAIL);
        let nb = payload_bits(NSYM_FULL, bps);
        let mut snr = thr.last().map_or(-14.0, |t| t - 1.0);
        let mut good = 0;
        loop {
            let mut ch = Watterson::new(snr, 0.0, 1.0, 1, 100 + level as u64);
            let mut fail = 0;
            for f in 0..frames {
                let data: Vec<u8> = (0..frame::capacity(level))
                    .map(|_| rng.next_u64() as u8)
                    .collect();
                let info = frame::build_info(&data, 0, level, f as u8 & 63);
                let code = encode(&info);
                let bits: Vec<u8> = (0..nb)
                    .map(|i| code[order[i % order.len()] as usize])
                    .collect();
                let hdr = Header {
                    level,
                    pkt: f as u8 & 63,
                    txn: 0,
                    last: false,
                    mode: Mode::Chase,
                };
                let mut x = ofdm.modulate(&encode(&hdr.to_bits()), &bits, NSYM_FULL, bps);
                x.extend(std::iter::repeat(0.0).take(200)); // the channel filter delays by 63 samples
                let mut y = vec![0.0; x.len()];
                ch.process(&x, &mut y);
                let soft = ofdm.demodulate(&y[63..63 + NSYM_FULL * SYM], NSYM_FULL, bps);
                let mut buf = vec![0f32; 3 * (k + TAIL)];
                for (i, v) in soft.payload.iter().enumerate() {
                    buf[order[i % order.len()] as usize] += v;
                }
                let out = viterbi(&buf, k + TAIL);
                if frame::parse_info(&out[..k], level, f as u8 & 63).is_none() {
                    fail += 1;
                }
            }
            good = if fail * 10 <= frames { good + 1 } else { 0 };
            if good == 2 {
                thr.push(snr - 0.5);
                break;
            }
            snr += 0.5;
        }
        println!(
            "level {:2}: {} bits/carrier, rate {}/{}, {:5} bytes, threshold {:5.1} dB",
            level,
            bps,
            LEVELS[level].num,
            LEVELS[level].den,
            frame::capacity(level),
            thr[level]
        );
    }
    println!("pub const THRESHOLDS: [f32; 11] = {:?};", thr);
}
