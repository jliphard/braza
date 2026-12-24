//! Keying a transmitter: through Hamlib's `rigctld`, or by giving a radio's
//! voice-operated switch (VOX) a tone to key on before each transmission.
//!
//! The station is asked to schedule every transmission a little ahead (its
//! key lead). This module uses that time: it keys the radio, or plays the
//! tone, as soon as a transmission is scheduled, and unkeys a set time after
//! the last sample has been handed to the sound device.

use ratchet_core::{FS, TX_RMS};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The longest the transmitter is held keyed without a break, whatever the
/// modem says. No transmission is a quarter of this.
const LONGEST: Duration = Duration::from_secs(30);
const TONE_HZ: f32 = 1500.0;

pub struct Ptt {
    rig: Option<(Sender<bool>, JoinHandle<()>)>,
    keyed: bool,
    tail: u64,
    /// When to unkey, in samples, once nothing more is scheduled.
    off_at: Option<u64>,
    tone: bool,
    phase: f32,
}

fn command(sock: &mut TcpStream, on: bool) -> std::io::Result<()> {
    sock.write_all(if on { b"T 1\n" } else { b"T 0\n" })?;
    let mut line = String::new();
    BufReader::new(sock.try_clone()?).read_line(&mut line)?;
    if line.trim() == "RPRT 0" {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("rigctld answered {:?}", line.trim())))
    }
}

impl Ptt {
    /// `rigctld` is the address of a running rigctld, if the radio is keyed
    /// that way. `tone` plays a tone during the key lead, for VOX.
    pub fn open(rigctld: Option<&str>, tail_ms: u32, tone: bool) -> std::io::Result<Ptt> {
        let rig = match rigctld {
            None => None,
            Some(addr) => {
                let mut sock = TcpStream::connect(addr)
                    .map_err(|e| std::io::Error::other(format!("cannot reach rigctld at {addr}: {e}")))?;
                sock.set_nodelay(true)?;
                sock.set_read_timeout(Some(Duration::from_secs(2)))?;
                // Start from a known state, and find out now if keying does not work.
                command(&mut sock, false).map_err(|e| std::io::Error::other(format!("rigctld at {addr} refused to unkey: {e}")))?;
                let (tx, rx) = channel::<bool>();
                let handle = std::thread::spawn(move || {
                    let mut since: Option<Instant> = None;
                    let mut forced = false;
                    loop {
                        let want = match rx.recv_timeout(Duration::from_millis(250)) {
                            Ok(on) => Some(on),
                            Err(RecvTimeoutError::Timeout) => None,
                            // The modem is gone, cleanly or not: never leave the radio keyed.
                            Err(RecvTimeoutError::Disconnected) => {
                                let _ = command(&mut sock, false);
                                return;
                            }
                        };
                        match want {
                            Some(true) if !forced => {
                                if let Err(e) = command(&mut sock, true) {
                                    eprintln!("ptt: could not key the transmitter: {e}");
                                }
                                since.get_or_insert_with(Instant::now);
                            }
                            Some(true) => {}
                            Some(false) => {
                                if let Err(e) = command(&mut sock, false) {
                                    eprintln!("ptt: COULD NOT UNKEY THE TRANSMITTER: {e}");
                                    // Try once more on a fresh connection.
                                    if let Ok(peer) = sock.peer_addr() {
                                        if let Ok(mut again) = TcpStream::connect(peer) {
                                            let _ = again.set_read_timeout(Some(Duration::from_secs(2)));
                                            if command(&mut again, false).is_ok() {
                                                eprintln!("ptt: unkeyed on a second attempt");
                                                sock = again;
                                            }
                                        }
                                    }
                                }
                                since = None;
                                forced = false;
                            }
                            None => {
                                if !forced && since.is_some_and(|t| t.elapsed() > LONGEST) {
                                    eprintln!("ptt: keyed for over {} s; unkeying", LONGEST.as_secs());
                                    let _ = command(&mut sock, false);
                                    forced = true;
                                }
                            }
                        }
                    }
                });
                Some((tx, handle))
            }
        };
        Ok(Ptt { rig, keyed: false, tail: tail_ms as u64 * FS as u64 / 1000, off_at: None, tone, phase: 0.0 })
    }

    /// Call after each block is written, before it is handed to the sound
    /// device. `tx` is that block; it begins at sample `now`. `transmission`
    /// is the one scheduled or under way, as `Station::transmission` gives it.
    pub fn update(&mut self, now: u64, transmission: Option<(u64, u64)>, tx: &mut [f32]) {
        match transmission {
            Some((start, _)) => {
                self.off_at = None;
                if !self.keyed {
                    self.keyed = true;
                    if let Some((rig, _)) = &self.rig {
                        let _ = rig.send(true);
                    }
                }
                if self.tone {
                    let step = 2.0 * std::f32::consts::PI * TONE_HZ / FS as f32;
                    for (k, v) in tx.iter_mut().enumerate() {
                        if now + (k as u64) < start {
                            *v = TX_RMS * std::f32::consts::SQRT_2 * self.phase.sin();
                            self.phase = (self.phase + step) % (2.0 * std::f32::consts::PI);
                        }
                    }
                }
            }
            None if self.keyed => {
                // The last samples are in the block before this one, on their
                // way through the sound device.
                let off_at = *self.off_at.get_or_insert(now + self.tail);
                if now >= off_at {
                    self.release();
                }
            }
            None => {}
        }
    }

    fn release(&mut self) {
        self.keyed = false;
        self.off_at = None;
        self.phase = 0.0;
        if let Some((rig, _)) = &self.rig {
            let _ = rig.send(false);
        }
    }
}

impl Drop for Ptt {
    fn drop(&mut self) {
        // However the modem stops, the transmitter is unkeyed first.
        if let Some((rig, handle)) = self.rig.take() {
            let _ = rig.send(false);
            drop(rig);
            let _ = handle.join();
        }
    }
}
