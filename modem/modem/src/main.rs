//! braza-modem: one station of the link.
//!
//! Connects to an audio stream (for now, the channel simulator), and either
//! sends bytes to the other station or receives them. See docs/interface.md.

use braza_core::frame::{Mode, LEVELS};
use braza_core::link::{Config, Role, Station};
use braza_core::{BLOCK, FS};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

const HELLO: &[u8; 6] = b"BRAZA\x01";

struct Args {
    role: Role,
    channel: String,
    mode: Mode,
    margin: Option<f32>,
    start_level: usize,
    send: Option<String>,
    text: Option<String>,
    recv: Option<String>,
    data_port: Option<u16>,
    max_seconds: f64,
    station: u8,
    quiet: bool,
}

fn usage() -> ! {
    eprintln!(
        "braza-modem --role send|recv [options]\n\
         \n\
         --channel HOST:PORT  audio stream to connect to (default 127.0.0.1:7355)\n\
         --mode MODE          discard, chase or ir (default ir)\n\
         --margin DB          receiver: safety margin when choosing the speed level\n\
         \x20                    (default +2 for discard, -2 for chase, -3 for ir)\n\
         --start-level N      sender: level of the first packet, 0 to {} (default 2)\n\
         --send FILE          sender: file to send\n\
         --text STRING        sender: text to send\n\
         --recv FILE          receiver: where to write what arrives (default: standard output)\n\
         --data-port PORT     exchange data over a local TCP port instead (see docs/interface.md)\n\
         --max-seconds S      stop after this much audio (default: no limit)\n\
         --station N          which end of the channel simulator to be, 0 or 1\n\
         \x20                    (default 0 for send, 1 for recv)\n\
         --quiet              print the summary only",
        LEVELS.len() - 1
    );
    std::process::exit(2)
}

fn parse() -> Args {
    let mut a = Args {
        role: Role::Recv,
        channel: "127.0.0.1:7355".into(),
        mode: Mode::Ir,
        margin: None,
        start_level: 2,
        send: None,
        text: None,
        recv: None,
        data_port: None,
        max_seconds: f64::INFINITY,
        station: 255,
        quiet: false,
    };
    let mut role = None;
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = || it.next().unwrap_or_else(|| usage());
        match k.as_str() {
            "--role" => {
                role = Some(match val().as_str() {
                    "send" => Role::Send,
                    "recv" => Role::Recv,
                    _ => usage(),
                })
            }
            "--channel" => a.channel = val(),
            "--mode" => a.mode = Mode::parse(&val()).unwrap_or_else(|| usage()),
            "--margin" => a.margin = Some(val().parse().unwrap_or_else(|_| usage())),
            "--start-level" => a.start_level = val().parse().unwrap_or_else(|_| usage()),
            "--send" => a.send = Some(val()),
            "--text" => a.text = Some(val()),
            "--recv" => a.recv = Some(val()),
            "--data-port" => a.data_port = Some(val().parse().unwrap_or_else(|_| usage())),
            "--max-seconds" => a.max_seconds = val().parse().unwrap_or_else(|_| usage()),
            "--station" => a.station = val().parse().unwrap_or_else(|_| usage()),
            "--quiet" => a.quiet = true,
            _ => usage(),
        }
    }
    a.role = role.unwrap_or_else(|| usage());
    if a.station == 255 {
        a.station = if a.role == Role::Send { 0 } else { 1 };
    }
    if a.station > 1 {
        usage();
    }
    if a.start_level >= LEVELS.len() {
        usage();
    }
    a
}

/// Events from the data port's reader thread.
enum Port {
    Data(Vec<u8>),
    Closed,
}

/// Clients to write delivered bytes to.
type Clients = Arc<Mutex<Vec<TcpStream>>>;

/// Opens the data port. Bytes a client writes are forwarded to the returned
/// receiver; the returned list holds the clients to write delivered bytes to.
fn data_port(port: u16) -> std::io::Result<(Receiver<Port>, Clients)> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let (tx, rx) = channel();
    let clients = Arc::new(Mutex::new(Vec::new()));
    let list = clients.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { continue };
            if let Ok(w) = s.try_clone() {
                list.lock().unwrap().push(w);
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                loop {
                    match s.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if tx.send(Port::Data(buf[..n].to_vec())).is_err() {
                                return;
                            }
                        }
                    }
                }
                let _ = tx.send(Port::Closed);
            });
        }
    });
    Ok((rx, clients))
}

fn main() -> std::io::Result<()> {
    let a = parse();
    let margin = a.margin.unwrap_or(match a.mode {
        Mode::Discard => 2.0,
        Mode::Chase => -2.0,
        Mode::Ir => -3.0,
    });
    let mut st = Station::new(Config {
        role: a.role,
        mode: a.mode,
        margin_db: margin,
        start_level: a.start_level,
    });
    let name = if a.role == Role::Send { "send" } else { "recv" };

    let port = match a.data_port {
        Some(p) => Some(data_port(p)?),
        None => None,
    };
    if a.role == Role::Send {
        if let Some(path) = &a.send {
            st.push_data(&std::fs::read(path)?);
        }
        if let Some(text) = &a.text {
            st.push_data(text.as_bytes());
        }
        if port.is_none() {
            st.close_input();
        }
    }
    let mut sink: Box<dyn Write> = match (&a.recv, a.role) {
        (Some(path), Role::Recv) => Box::new(std::fs::File::create(path)?),
        _ => Box::new(std::io::stdout()),
    };

    let mut sock = TcpStream::connect(&a.channel)?;
    sock.set_nodelay(true)?;
    sock.write_all(HELLO)?;
    sock.write_all(&[a.station, BLOCK as u8])?;

    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    let mut bytes = vec![0u8; BLOCK * 4];
    let mut pending: Vec<u8> = Vec::new();
    loop {
        if sock.read_exact(&mut bytes).is_err() {
            break; // the audio stream ended
        }
        for (v, b) in rx.iter_mut().zip(bytes.chunks_exact(4)) {
            *v = f32::from_le_bytes(b.try_into().unwrap());
        }
        if let Some((events, _)) = &port {
            loop {
                match events.try_recv() {
                    Ok(Port::Data(d)) if a.role == Role::Send => st.push_data(&d),
                    Ok(Port::Closed) if a.role == Role::Send => st.close_input(),
                    Ok(_) => {}
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
        }
        st.process(&rx, &mut tx);
        if !a.quiet {
            for line in st.take_log() {
                eprintln!("{name}: {line}");
            }
        }
        let data = st.take_data();
        if !data.is_empty() {
            match &port {
                Some((_, clients)) => {
                    pending.extend_from_slice(&data);
                    let mut list = clients.lock().unwrap();
                    if !list.is_empty() {
                        list.retain_mut(|c| c.write_all(&pending).is_ok());
                        pending.clear();
                    }
                }
                None => {
                    sink.write_all(&data)?;
                    sink.flush()?;
                }
            }
        }
        if (a.role == Role::Send && st.finished()) || st.seconds() > a.max_seconds {
            break;
        }
        for (b, v) in bytes.chunks_exact_mut(4).zip(&tx) {
            b.copy_from_slice(&v.to_le_bytes());
        }
        if sock.write_all(&bytes).is_err() {
            break;
        }
    }
    sink.flush()?;
    let s = &st.stats;
    eprintln!(
        "{name}: {} bytes in {:.1} s = {:.0} bit/s; {} packets ({} needed a repeat), {} transmissions, {} missed{}",
        s.bytes,
        st.seconds(),
        s.bytes as f64 * 8.0 / st.seconds().max(1.0 / FS as f64),
        s.packets,
        s.repeated,
        s.transmissions,
        s.missed,
        if a.role == Role::Send && !st.finished() { " (transfer not finished)" } else { "" }
    );
    Ok(())
}
