//! ratchet-modem: one station of the link.
//!
//! Connects to an audio stream (the channel simulator, or with `--audio` the
//! computer's sound devices) and either sends bytes to the other station or
//! receives them. See docs/interface.md.

#[cfg(feature = "soundcard")]
mod audio;

use ratchet_core::frame::{normalize_call, Mode, LEVELS};
use ratchet_core::link::{Calls, Config, Policy, Role, Station};
use ratchet_core::{BLOCK, FS};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

const HELLO: &[u8; 6] = b"RATCH\x02";

struct Args {
    role: Role,
    channel: String,
    audio: bool,
    linger: f64,
    mode: Mode,
    margin: Option<f32>,
    learn_margin: bool,
    mycall: Option<String>,
    call: Option<String>,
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
        "ratchet-modem --role send|recv [options]\n\
         \n\
         --channel HOST:PORT  channel simulator to connect to (default 127.0.0.1:7355)\n\
         --audio              use the default microphone and speaker instead\n\
         \x20                    (needs a build with --features soundcard)\n\
         --linger S           receiver with --audio: keep answering this long after\n\
         \x20                    the last packet, in case the reply was lost (default 8)\n\
         --mode MODE          discard, chase or ir (default ir)\n\
         --mycall CALL        this station's call sign; turns on sessions: the sender\n\
         \x20                    calls, the receiver answers only calls to it, and both\n\
         \x20                    identify (3 to 10 characters: letters, digits, / and -)\n\
         --call CALL          sender, with --mycall: the station to call\n\
         --margin DB          receiver: safety margin when choosing the speed level\n\
         \x20                    (default +2 for discard, -2 for chase, -3 for ir)\n\
         --learn-margin       receiver: start at the margin and adjust it from results;\n\
         \x20                    for channels where measured SNR misleads, such as a room\n\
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
        audio: false,
        linger: 8.0,
        mode: Mode::Ir,
        margin: None,
        learn_margin: false,
        mycall: None,
        call: None,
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
            "--audio" => a.audio = true,
            "--linger" => a.linger = val().parse().unwrap_or_else(|_| usage()),
            "--mode" => a.mode = Mode::parse(&val()).unwrap_or_else(|| usage()),
            "--learn-margin" => a.learn_margin = true,
            "--mycall" => a.mycall = Some(normalize_call(&val()).unwrap_or_else(|| usage())),
            "--call" => a.call = Some(normalize_call(&val()).unwrap_or_else(|| usage())),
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
    // A sender needs both call signs or neither; a receiver never calls.
    if a.call.is_some() != (a.mycall.is_some() && a.role == Role::Send) {
        usage();
    }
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

/// Where the audio comes from and goes to.
enum Io {
    Simulator(TcpStream, Vec<u8>),
    #[cfg(feature = "soundcard")]
    Card(audio::Audio),
}

impl Io {
    /// Next block of received audio. False when the stream has ended.
    fn read(&mut self, rx: &mut [f32]) -> bool {
        match self {
            Io::Simulator(sock, bytes) => {
                if sock.read_exact(bytes).is_err() {
                    return false;
                }
                for (v, b) in rx.iter_mut().zip(bytes.chunks_exact(4)) {
                    *v = f32::from_le_bytes(b.try_into().unwrap());
                }
                true
            }
            #[cfg(feature = "soundcard")]
            Io::Card(a) => {
                a.read(rx);
                true
            }
        }
    }

    /// Hands over the block to transmit. False when the stream has ended.
    fn write(&mut self, tx: &[f32]) -> bool {
        match self {
            Io::Simulator(sock, bytes) => {
                for (b, v) in bytes.chunks_exact_mut(4).zip(tx) {
                    b.copy_from_slice(&v.to_le_bytes());
                }
                sock.write_all(bytes).is_ok()
            }
            #[cfg(feature = "soundcard")]
            Io::Card(a) => {
                a.write(tx);
                true
            }
        }
    }
}

fn open_io(a: &Args) -> std::io::Result<Io> {
    if a.audio {
        #[cfg(feature = "soundcard")]
        {
            let card = audio::Audio::open().map_err(std::io::Error::other)?;
            eprintln!("audio: {}", card.description);
            return Ok(Io::Card(card));
        }
        #[cfg(not(feature = "soundcard"))]
        {
            eprintln!("this build has no sound-card support; rebuild with: cargo build --release --features soundcard");
            std::process::exit(2);
        }
    }
    let mut sock = TcpStream::connect(&a.channel)?;
    sock.set_nodelay(true)?;
    sock.write_all(HELLO)?;
    sock.write_all(&[a.station, BLOCK as u8])?;
    Ok(Io::Simulator(sock, vec![0u8; BLOCK * 4]))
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
        policy: if a.learn_margin { Policy::Auto } else { Policy::Fixed },
        calls: a.mycall.clone().map(|my| Calls {
            my,
            to: a.call.clone().unwrap_or_default(),
        }),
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

    let mut io = open_io(&a)?;

    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    let mut pending: Vec<u8> = Vec::new();
    let mut finished_at: Option<f64> = None;
    let (mut level_sum, mut level_n, mut level_next) = (0f64, 0u64, 5.0f64);
    loop {
        if !io.read(&mut rx) {
            break; // the audio stream ended
        }
        if a.audio && !a.quiet {
            // With real audio, say now and then how loud the input is: silence
            // from the modem then means "nothing heard", not "nothing working".
            level_sum += rx.iter().map(|v| (v * v) as f64).sum::<f64>();
            level_n += rx.len() as u64;
            if st.seconds() >= level_next {
                let db = 10.0 * (level_sum / level_n.max(1) as f64 + 1e-12).log10();
                eprintln!(
                    "{name}: {:8.2}s  input level {:5.1} dB relative to full scale",
                    st.seconds(),
                    db
                );
                (level_sum, level_n, level_next) = (0.0, 0, level_next + 5.0);
            }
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
        if a.audio && a.role == Role::Recv && st.finished() {
            // Nothing closes a sound card when the sender is done, so stop a
            // while after the final packet, having answered any repeats of it.
            let t = *finished_at.get_or_insert(st.seconds());
            if st.seconds() - t > a.linger {
                break;
            }
        }
        if !io.write(&tx) {
            break;
        }
    }
    #[cfg(feature = "soundcard")]
    if let Io::Card(card) = &io {
        if card.underruns() > 0 {
            eprintln!(
                "{name}: audio output ran dry for {} samples",
                card.underruns()
            );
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
