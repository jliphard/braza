//! Prints the tables an independent implementation needs to check itself
//! against: the acknowledgement tone sequences and the start of each
//! generated sequence named in docs/protocol.md.
//!
//!     cargo run --release --example tables

use ratchet_core::ack::codebook;
use ratchet_core::fec::send_order;
use ratchet_core::frame::{capacity, info_bits, LEVELS, THRESHOLDS};
use ratchet_core::rng::Rng;

fn main() {
    println!("Acknowledgement tone sequences (message: eight tone numbers)");
    for (m, w) in codebook().iter().enumerate() {
        println!(
            "{:2}: {}",
            m,
            w.iter()
                .map(|t| format!("{:2}", t))
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
    println!("\nGenerator check: first four outputs for seed 1, in hexadecimal");
    let mut r = Rng::new(1);
    for _ in 0..4 {
        println!("{:016x}", r.next_u64());
    }
    println!("\nSend order for a block of 100 steps, first eight positions");
    println!("{:?}", &send_order(100)[..8]);
    println!("\nLevels (number: bits per carrier, code rate, information bits, user bytes, threshold dB)");
    for (i, l) in LEVELS.iter().enumerate() {
        println!(
            "{:2}: {} {}/{} {:5} {:4} {:5.1}",
            i,
            l.bps,
            l.num,
            l.den,
            info_bits(i),
            capacity(i),
            THRESHOLDS[i]
        );
    }
}
