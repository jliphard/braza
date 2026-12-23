//! ratchet-channel: a simulated HF channel between two modems.
//!
//! Listens on a TCP port and waits for two modems to connect. It then acts as
//! the clock: on every tick it sends each modem a block of received audio and
//! reads back a block of transmitted audio. What one modem transmits reaches
//! the other through two fading paths plus noise. See docs/interface.md.

use ratchet_core::channel::Watterson;
use ratchet_core::{BLOCK, FS};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

/// A modem opens with these six bytes, then its station number (0 or 1) and
/// the block size in samples.
const HELLO: &[u8; 6] = b"RATCH\x02";

struct Args {
    port: u16,
    snr: f32,
    doppler: f32,
    delay_ms: f32,
    offset: f32,
    seed: u64,
    realtime: bool,
    quiet: bool,
}

fn usage() -> ! {
    eprintln!(
        "ratchet-channel [--port 7355] [--snr DB] [--doppler HZ] [--delay-ms MS] [--offset HZ] [--seed N] [--realtime] [--quiet]\n\
         \n\
         --snr       signal-to-noise ratio in dB, measured in 3 kHz (default 10)\n\
         --doppler   Doppler spread in Hz; 0 gives a steady single path (default 0.5)\n\
         --delay-ms  delay of the second path in ms (default 1)\n\
         --offset    how far apart the two radios are tuned, in Hz (default 0); one\n\
         \x20           station hears the other that much high, the other hears it low\n\
         --seed      chooses the fading and noise sequences (default 1)\n\
         --realtime  run at the speed of real audio instead of as fast as possible"
    );
    std::process::exit(2)
}

fn parse() -> Args {
    let mut a = Args {
        port: 7355,
        snr: 10.0,
        doppler: 0.5,
        delay_ms: 1.0,
        offset: 0.0,
        seed: 1,
        realtime: false,
        quiet: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().unwrap_or_else(|| usage());
        match k.as_str() {
            "--port" => a.port = val().parse().unwrap_or_else(|_| usage()),
            "--snr" => a.snr = val().parse().unwrap_or_else(|_| usage()),
            "--doppler" => a.doppler = val().parse().unwrap_or_else(|_| usage()),
            "--delay-ms" => a.delay_ms = val().parse().unwrap_or_else(|_| usage()),
            "--offset" => a.offset = val().parse().unwrap_or_else(|_| usage()),
            "--seed" => a.seed = val().parse().unwrap_or_else(|_| usage()),
            "--realtime" => a.realtime = true,
            "--quiet" => a.quiet = true,
            _ => usage(),
        }
    }
    a
}

/// Waits for one modem as station 0 and one as station 1, in either order.
fn accept(listener: &TcpListener) -> std::io::Result<[TcpStream; 2]> {
    let mut slots: [Option<TcpStream>; 2] = [None, None];
    loop {
        let (mut s, _) = listener.accept()?;
        s.set_nodelay(true)?;
        let mut hello = [0u8; 8];
        let ok = s.read_exact(&mut hello).is_ok()
            && &hello[..6] == HELLO
            && hello[6] < 2
            && hello[7] as usize == BLOCK
            && slots[hello[6] as usize].is_none();
        if ok {
            slots[hello[6] as usize] = Some(s);
        } // otherwise drop the connection and keep waiting
        if let [Some(_), Some(_)] = &slots {
            let [a, b] = slots;
            return Ok([a.unwrap(), b.unwrap()]);
        }
    }
}

fn main() -> std::io::Result<()> {
    let a = parse();
    let listener = TcpListener::bind(("127.0.0.1", a.port))?;
    if !a.quiet {
        eprintln!(
            "channel: listening on 127.0.0.1:{}  SNR {} dB, Doppler spread {} Hz, second path {} ms later",
            a.port, a.snr, a.doppler, a.delay_ms
        );
    }
    let mut socks = accept(&listener)?;
    if !a.quiet {
        eprintln!("channel: two modems connected");
    }
    // Both directions fade identically (the same paths), with independent noise.
    let mut chans = [
        Watterson::new(
            a.snr,
            a.doppler,
            a.delay_ms,
            a.seed,
            a.seed.wrapping_mul(7919) + 1,
        ),
        Watterson::new(
            a.snr,
            a.doppler,
            a.delay_ms,
            a.seed,
            a.seed.wrapping_mul(7919) + 2,
        ),
    ];
    chans[0].set_offset(a.offset);
    chans[1].set_offset(-a.offset);
    let mut tx = [vec![0f32; BLOCK], vec![0f32; BLOCK]];
    let mut rx = vec![0f32; BLOCK];
    let mut bytes = vec![0u8; BLOCK * 4];
    let started = Instant::now();
    let mut ticks = 0u64;
    'run: loop {
        for s in 0..2 {
            chans[s].process(&tx[1 - s], &mut rx);
            for (b, v) in bytes.chunks_exact_mut(4).zip(&rx) {
                b.copy_from_slice(&v.to_le_bytes());
            }
            if socks[s].write_all(&bytes).is_err() {
                break 'run;
            }
        }
        for s in 0..2 {
            if socks[s].read_exact(&mut bytes).is_err() {
                break 'run;
            }
            for (v, b) in tx[s].iter_mut().zip(bytes.chunks_exact(4)) {
                *v = f32::from_le_bytes(b.try_into().unwrap());
            }
        }
        ticks += 1;
        if a.realtime {
            let due = Duration::from_secs_f64(ticks as f64 * BLOCK as f64 / FS as f64);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                std::thread::sleep(wait);
            }
        }
    }
    if !a.quiet {
        eprintln!(
            "channel: a modem disconnected after {:.1} s of audio ({:.1} s of wall time)",
            ticks as f64 * BLOCK as f64 / FS as f64,
            started.elapsed().as_secs_f64()
        );
    }
    Ok(())
}
