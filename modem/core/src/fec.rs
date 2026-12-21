//! Error control: the rate-1/3 convolutional code, its Viterbi decoder, the
//! order in which coded bits are sent, and the two checksums.

/// Generators of the constraint-length-7 code, in octal: 133, 171, 165.
pub const GEN: [u32; 3] = [0o133, 0o171, 0o165];
/// Zero bits appended to every block so the encoder ends in state 0.
pub const TAIL: usize = 6;

fn parity(x: u32) -> u8 {
    (x.count_ones() & 1) as u8
}

/// Encodes `info` (one bit per byte). Returns 3 * (len + TAIL) coded bits:
/// for each step the outputs of the three generators, in order.
pub fn encode(info: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(3 * (info.len() + TAIL));
    let mut state = 0u32; // previous six inputs, newest in bit 5
    for &u in info.iter().chain(std::iter::repeat(&0u8).take(TAIL)) {
        let reg = ((u as u32) << 6) | state;
        for g in GEN {
            out.push(parity(reg & g));
        }
        state = reg >> 1;
    }
    out
}

/// Soft-decision Viterbi decoder. `llr` holds 3 * n values, positive meaning
/// "bit is 0" and zero meaning "never received". Returns n bits; the last
/// TAIL of them are the tail.
pub fn viterbi(llr: &[f32], n: usize) -> Vec<u8> {
    assert_eq!(llr.len(), 3 * n);
    const NS: usize = 64;
    let mut sign = [[[0f32; 3]; 2]; NS];
    let mut prev = [[0usize; 2]; NS];
    for ns in 0..NS {
        for b in 0..2 {
            let p = ((ns << 1) | b) & 63;
            let reg = ((((ns >> 5) & 1) << 6) | p) as u32;
            prev[ns][b] = p;
            for j in 0..3 {
                sign[ns][b][j] = if parity(reg & GEN[j]) == 1 { -1.0 } else { 1.0 };
            }
        }
    }
    let mut pm = [-1e30f32; NS];
    pm[0] = 0.0;
    let mut nm = [0f32; NS];
    let mut dec = vec![0u8; n * NS];
    for t in 0..n {
        let l = &llr[3 * t..3 * t + 3];
        let d = &mut dec[t * NS..(t + 1) * NS];
        for ns in 0..NS {
            let s0 = &sign[ns][0];
            let s1 = &sign[ns][1];
            let m0 = pm[prev[ns][0]] + l[0] * s0[0] + l[1] * s0[1] + l[2] * s0[2];
            let m1 = pm[prev[ns][1]] + l[0] * s1[0] + l[1] * s1[1] + l[2] * s1[2];
            if m1 > m0 {
                nm[ns] = m1;
                d[ns] = 1;
            } else {
                nm[ns] = m0;
                d[ns] = 0;
            }
        }
        pm = nm;
    }
    let mut out = vec![0u8; n];
    let mut s = 0usize;
    for t in (0..n).rev() {
        out[t] = ((s >> 5) & 1) as u8;
        s = ((s << 1) | dec[t * NS + s] as usize) & 63;
    }
    out
}

/// The order in which the 3 * n coded bits of a block are sent: all of
/// generator 0's bits, then generator 1's, then generator 2's. Within each,
/// steps are visited with a stride near n / golden ratio, so that any leading
/// stretch of the order is spread evenly over the block.
pub fn send_order(n: usize) -> Vec<u32> {
    fn gcd(a: usize, b: usize) -> usize {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }
    let mut step = ((n as f64) * 0.618_033_988_7).round() as usize;
    step = step.max(1);
    while gcd(step, n) != 1 {
        step += 1;
    }
    let mut out = Vec::with_capacity(3 * n);
    for j in 0..3 {
        for i in 0..n {
            out.push((3 * ((i * step) % n) + j) as u32);
        }
    }
    out
}

/// CRC-8 with polynomial x^8 + x^2 + x + 1, initial value 0, over bits.
pub fn crc8_bits(bits: &[u8]) -> u8 {
    let mut c = 0u8;
    for &b in bits {
        let top = (c >> 7) ^ (b & 1);
        c <<= 1;
        if top == 1 {
            c ^= 0x07;
        }
    }
    c
}

/// CRC-32 (the IEEE 802.3 one: reflected, polynomial 0xEDB88320).
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 == 1 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn crc32_known_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn encoder_matches_reference_vector() {
        // Same input through the Python reference (sim/modem.py, encode()).
        let info: Vec<u8> = (0..16)
            .map(|i| ((0xB38Fu32 >> (15 - i)) & 1) as u8)
            .collect();
        let code = encode(&info);
        let hex: String = code
            .chunks(4)
            .map(|c| {
                let v = c.iter().fold(0u8, |a, &b| (a << 1) | b);
                std::char::from_digit(v as u32, 16).unwrap()
            })
            .collect();
        assert_eq!(hex, REFERENCE);
    }
    const REFERENCE: &str = "ec2b79143be572273";

    #[test]
    fn decodes_through_noise_and_punctures() {
        let mut r = Rng::new(1);
        let info: Vec<u8> = (0..400).map(|_| (r.next_u64() & 1) as u8).collect();
        let code = encode(&info);
        let mut llr: Vec<f32> = code
            .iter()
            .map(|&b| (1.0 - 2.0 * b as f32) + 0.7 * r.gauss() as f32)
            .collect();
        for i in (0..llr.len()).step_by(5) {
            llr[i] = 0.0; // never received
        }
        let out = viterbi(&llr, info.len() + TAIL);
        assert_eq!(&out[..info.len()], &info[..]);
        assert!(out[info.len()..].iter().all(|&b| b == 0));
    }

    #[test]
    fn send_order_is_a_permutation() {
        for n in [7usize, 100, 895, 3570] {
            let mut o = send_order(n);
            o.sort();
            assert!(o.iter().enumerate().all(|(i, &v)| v as usize == i));
        }
    }
}
