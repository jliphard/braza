//! ratchet-modem: one station of the link.
//!
//! Connects to an audio stream (the channel simulator, or with `--audio` the
//! computer's sound devices) and either sends bytes to the other station or
//! receives them. See docs/interface.md.

#[cfg(feature = "soundcard")]
mod audio;
mod host;
mod hostport;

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
    host_port: Option<u16>,
    max_seconds: f64,
    station: u8,
    quiet: bool,
}

fn usage() -> ! {
    eprintln!(
        "ratchet-modem --role send|recv [options]\n\
         ratchet-modem --host-port PORT [options]\n\
         \n\
         --host-port PORT     be run by a host program connecting to this local TCP port\n\
         \x20                    (see docs/host-interface.md); then --role, --call, --send,\n\
         \x20                    --text, --recv and --data-port do not apply, and --station\n\
         \x20                    defaults to 0\n\
         --channel HOST:PORT  channel simulator to connect to (default 127.0.0.1:7355)\n\
         --audio              use the default microphone and speaker instead\n\
         \x20                    (needs a build with --features soundcard)\n\
         --linger S           receiver with --audio: keep answering this long after\n\
         \x20                    the last packet, in case the reply was lost (default 8);\n\
         \x20                    caller in a session: close when its data is delivered\n\
         \x20                    and nothing has arrived for this long\n\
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
         --send FILE          file to send (sender; either station in a session)\n\
         --text STRING        text to send (likewise)\n\
         --recv FILE          where to write what arrives (receiver; either station in a\n\
         \x20                    session; default: standard output)\n\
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
        host_port: None,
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
            "--host-port" => a.host_port = Some(val().parse().unwrap_or_else(|_| usage())),
            "--max-seconds" => a.max_seconds = val().parse().unwrap_or_else(|_| usage()),
            "--station" => a.station = val().parse().unwrap_or_else(|_| usage()),
            "--quiet" => a.quiet = true,
            _ => usage(),
        }
    }
    if a.host_port.is_some() {
        // A host program decides what this station does: none of the options
        // that say so on the command line apply.
        if role.is_some() || a.call.is_some() || a.send.is_some() || a.text.is_some() || a.recv.is_some() || a.data_port.is_some() {
            usage();
        }
        a.role = Role::Recv;
        if a.station == 255 {
            a.station = 0;
        }
        if a.station > 1 {
            usage();
        }
        return a;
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

/// The station does what a host program tells it, until the audio ends.
fn run_for_host(a: &Args, mut st: Station, port: u16) -> std::io::Result<()> {
    let mut host = hostport::HostPort::open(port, !a.quiet)?;
    // Nothing is answered until a host says to listen.
    st.set_listening(false);
    let mut io = open_io(a)?;
    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    eprintln!("modem: waiting for a host program on 127.0.0.1:{port}");
    while io.read(&mut rx) {
        host.before(&mut st);
        st.process(&rx, &mut tx);
        if !a.quiet {
            for line in st.take_log() {
                eprintln!("modem: {line}");
            }
        }
        host.after(&mut st);
        if st.seconds() > a.max_seconds || !io.write(&tx) {
            break;
        }
    }
    Ok(())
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
        calls: match (&a.mycall, a.host_port) {
            (Some(my), _) => Some(Calls { my: my.clone(), to: a.call.clone().unwrap_or_default() }),
            // For a host program there are always sessions; it names the station later.
            (None, Some(_)) => Some(Calls { my: String::new(), to: String::new() }),
            (None, None) => None,
        },
    });
    let name = if a.role == Role::Send { "send" } else { "recv" };
    if let Some(port) = a.host_port {
        return run_for_host(&a, st, port);
    }

    let port = match a.data_port {
        Some(p) => Some(data_port(p)?),
        None => None,
    };
    // In a session either station may send and receive. Without one, only the
    // sender sends and only the receiver writes what arrives.
    let session = a.mycall.is_some();
    let mut to_send = 0u64;
    if a.role == Role::Send || session {
        if let Some(path) = &a.send {
            let data = std::fs::read(path)?;
            to_send += data.len() as u64;
            st.push_data(&data);
        }
        if let Some(text) = &a.text {
            to_send += text.len() as u64;
            st.push_data(text.as_bytes());
        }
        if port.is_none() && !session {
            st.close_input();
        }
    }
    let mut sink: Box<dyn Write> = match &a.recv {
        Some(path) if a.role == Role::Recv || session => Box::new(std::fs::File::create(path)?),
        _ => Box::new(std::io::stdout()),
    };
    // The station that called closes the session: once its own bytes are
    // delivered and nothing has arrived for `--linger` seconds.
    let mut quiet_since: Option<f64> = None;
    let mut seen = 0u64;
    let mut closed = false;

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
                    Ok(Port::Data(d)) if a.role == Role::Send || session => st.push_data(&d),
                    Ok(Port::Closed) if a.role == Role::Send || session => st.close_input(),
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
        if session && a.role == Role::Send && port.is_none() && !closed && st.connected() {
            if st.stats.received != seen || st.stats.sent < to_send {
                seen = st.stats.received;
                quiet_since = None;
            } else if st.seconds() - *quiet_since.get_or_insert(st.seconds()) > a.linger {
                st.close_input();
                closed = true;
            }
        }
        if ((a.role == Role::Send || session) && st.finished()) || st.seconds() > a.max_seconds {
            break;
        }
        if a.audio && a.role == Role::Recv && !session && st.finished() {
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
        "{name}: {}{} bytes in {:.1} s = {:.0} bit/s; {} packets ({} needed a repeat), {} transmissions, {} missed{}",
        if session { format!("sent {}, received {}, in all ", s.sent, s.received) } else { String::new() },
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
