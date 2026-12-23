//! ratchet-modem: one station of the link.
//!
//! Connects to an audio stream (the channel simulator, or with `--audio` the
//! computer's sound devices) and either sends bytes to the other station or
//! receives them. See docs/interface.md.

#[cfg(feature = "soundcard")]
mod audio;
mod host;
mod hostport;
mod ptt;

/// A copy of everything printed, when a test run is keeping one.
static LOG: Mutex<Option<File>> = Mutex::new(None);

/// Prints to standard error, and to the log file if there is one.
macro_rules! say {
    ($($arg:tt)*) => {{
        let line = format!($($arg)*);
        eprintln!("{line}");
        if let Ok(mut log) = LOG.lock() {
            if let Some(f) = log.as_mut() {
                let _ = writeln!(f, "{line}");
            }
        }
    }};
}


use ratchet_core::frame::{normalize_call, Mode, LEVELS};
use ratchet_core::link::{Calls, Config, Policy, Role, Station};
use ratchet_core::{BLOCK, FS};
use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::atomic::{AtomicBool, Ordering};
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
    learn_levels: bool,
    mycall: Option<String>,
    call: Option<String>,
    start_level: usize,
    send: Option<String>,
    text: Option<String>,
    recv: Option<String>,
    data_port: Option<u16>,
    host_port: Option<u16>,
    record: Option<String>,
    replay: Option<String>,
    audio_in: Option<String>,
    audio_out: Option<String>,
    rigctld: Option<String>,
    ptt_lead_ms: Option<u32>,
    ptt_tail_ms: u32,
    vox_tone_ms: u32,
    max_seconds: f64,
    station: u8,
    quiet: bool,
    test: bool,
}

fn usage() -> ! {
    say!(
        "ratchet-modem --role send|recv [options]\n\
         ratchet-modem --host-port PORT [options]\n\
         \n\
         --host-port PORT     be run by a host program connecting to this local TCP port\n\
         \x20                    (see docs/host-interface.md); then --role, --call, --send,\n\
         \x20                    --text, --recv and --data-port do not apply, and --station\n\
         \x20                    defaults to 0\n\
         --channel HOST:PORT  channel simulator to connect to (default 127.0.0.1:7355)\n\
         --audio              use the default microphone and speaker instead\n\
         --audio-in NAME      use the input device with NAME in its name (implies --audio)\n\
         --audio-out NAME     likewise for the output device\n\
         --list-audio         print the audio devices and exit\n\
         --test               an on-air test: with --mycall, and --call at the station\n\
         \x20                    that calls. Sends a known file each way, checks what\n\
         \x20                    arrives, and keeps a log and a recording in a new folder\n\
         --record FILE        write the audio this station hears to FILE, a WAV file\n\
         --replay FILE        hear such a file in place of a channel or a sound card;\n\
         \x20                    what this station transmits goes nowhere\n\
         --rigctld HOST:PORT  key the transmitter through Hamlib's rigctld\n\
         --ptt-lead-ms MS     key this long before the audio (default 100 with --rigctld)\n\
         --ptt-tail-ms MS     unkey this long after the audio (default 100)\n\
         --vox-tone MS        play a tone this long before each transmission, for a\n\
         \x20                    radio keyed by VOX (try 100)\n\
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
         --learn-levels       receiver: also learn a margin for each level from its own\n\
         \x20                    failures; helps when part of the band is jammed\n\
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
        learn_levels: false,
        mycall: None,
        call: None,
        start_level: 2,
        send: None,
        text: None,
        recv: None,
        data_port: None,
        host_port: None,
        record: None,
        replay: None,
        audio_in: None,
        audio_out: None,
        rigctld: None,
        ptt_lead_ms: None,
        ptt_tail_ms: 100,
        vox_tone_ms: 0,
        max_seconds: f64::INFINITY,
        station: 255,
        quiet: false,
        test: false,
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
            "--audio-in" => {
                a.audio = true;
                a.audio_in = Some(val());
            }
            "--audio-out" => {
                a.audio = true;
                a.audio_out = Some(val());
            }
            "--list-audio" => list_audio(),
            "--record" => a.record = Some(val()),
            "--replay" => a.replay = Some(val()),
            "--rigctld" => a.rigctld = Some(val()),
            "--ptt-lead-ms" => a.ptt_lead_ms = Some(val().parse().ok().filter(|v| *v <= 1000).unwrap_or_else(|| usage())),
            "--ptt-tail-ms" => a.ptt_tail_ms = val().parse().ok().filter(|v| *v <= 1000).unwrap_or_else(|| usage()),
            "--vox-tone" => a.vox_tone_ms = val().parse().ok().filter(|v| *v <= 500).unwrap_or_else(|| usage()),
            "--linger" => a.linger = val().parse().unwrap_or_else(|_| usage()),
            "--mode" => a.mode = Mode::parse(&val()).unwrap_or_else(|| usage()),
            "--learn-margin" => a.learn_margin = true,
            "--learn-levels" => a.learn_levels = true,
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
            "--test" => a.test = true,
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
    if a.test {
        // The station that calls sends first; the other listens.
        if role.is_some() || a.mycall.is_none() || a.send.is_some() || a.text.is_some() || a.recv.is_some() || a.record.is_some() || a.data_port.is_some() {
            usage();
        }
        role = Some(if a.call.is_some() { Role::Send } else { Role::Recv });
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

fn list_audio() -> ! {
    #[cfg(feature = "soundcard")]
    match audio::list() {
        Ok((inputs, outputs)) => {
            println!("input devices, for --audio-in:");
            inputs.iter().for_each(|n| println!("  {n}"));
            println!("output devices, for --audio-out:");
            outputs.iter().for_each(|n| println!("  {n}"));
            std::process::exit(0);
        }
        Err(e) => {
            say!("audio: {e}");
            std::process::exit(1);
        }
    }
    #[cfg(not(feature = "soundcard"))]
    {
        say!("this build has no sound-card support; rebuild with: cargo build --release --features soundcard");
        std::process::exit(2);
    }
}

/// Set when the user interrupts the program, so that it can unkey the
/// transmitter before it stops.
static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_interrupt(_: i32) {
    if STOP.swap(true, Ordering::SeqCst) {
        // A second interrupt: the first did not get through. Stop now.
        std::process::abort();
    }
}

extern "C" {
    /// The C library's `signal`, which every platform this builds on has.
    fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
}

/// Keying, if any was asked for, with the key lead the station needs for it.
fn open_ptt(a: &Args, st: &mut Station) -> std::io::Result<Option<ptt::Ptt>> {
    if a.rigctld.is_none() && a.vox_tone_ms == 0 {
        return Ok(None);
    }
    let lead = a.ptt_lead_ms.unwrap_or(if a.rigctld.is_some() { 100 } else { 0 }).max(a.vox_tone_ms);
    st.set_key_lead(lead as u64 * FS as u64 / 1000);
    let ptt = ptt::Ptt::open(a.rigctld.as_deref(), a.ptt_tail_ms, a.vox_tone_ms > 0)?;
    // Interrupting the program must not leave the transmitter keyed.
    const SIGINT: i32 = 2;
    unsafe {
        signal(SIGINT, on_interrupt);
    }
    Ok(Some(ptt))
}

/// Where the audio comes from and goes to.
enum Io {
    Simulator(TcpStream, Vec<u8>),
    /// A recording made with --record, heard again.
    Replay(std::io::BufReader<File>),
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
            Io::Replay(file) => {
                let mut bytes = [0u8; 4];
                for v in rx.iter_mut() {
                    if file.read_exact(&mut bytes).is_err() {
                        return false;
                    }
                    *v = f32::from_le_bytes(bytes);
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
            Io::Replay(_) => true,
            #[cfg(feature = "soundcard")]
            Io::Card(a) => {
                a.write(tx);
                true
            }
        }
    }
}

/// Writes what a station hears as a WAV file: one channel of 32-bit floats
/// at the modem's 8 kHz. The sizes in its header are filled in at the end;
/// a file cut short still holds every sample written.
struct Recorder {
    file: std::io::BufWriter<File>,
    samples: u32,
}

const WAV_HEADER: usize = 44;

impl Recorder {
    fn create(path: &str) -> std::io::Result<Recorder> {
        let mut file = std::io::BufWriter::new(File::create(path)?);
        file.write_all(&Self::header(0))?;
        Ok(Recorder { file, samples: 0 })
    }

    fn header(samples: u32) -> [u8; WAV_HEADER] {
        let data = samples * 4;
        let mut h = [0u8; WAV_HEADER];
        h[0..4].copy_from_slice(b"RIFF");
        h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
        h[8..16].copy_from_slice(b"WAVEfmt ");
        h[16..20].copy_from_slice(&16u32.to_le_bytes());
        h[20..22].copy_from_slice(&3u16.to_le_bytes()); // IEEE float
        h[22..24].copy_from_slice(&1u16.to_le_bytes()); // one channel
        h[24..28].copy_from_slice(&(FS as u32).to_le_bytes());
        h[28..32].copy_from_slice(&(FS as u32 * 4).to_le_bytes());
        h[32..34].copy_from_slice(&4u16.to_le_bytes());
        h[34..36].copy_from_slice(&32u16.to_le_bytes());
        h[36..40].copy_from_slice(b"data");
        h[40..44].copy_from_slice(&data.to_le_bytes());
        h
    }

    fn write(&mut self, rx: &[f32]) {
        for v in rx {
            let _ = self.file.write_all(&v.to_le_bytes());
        }
        self.samples += rx.len() as u32;
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        use std::io::{Seek, SeekFrom};
        let _ = self.file.flush();
        let header = Self::header(self.samples);
        let f = self.file.get_mut();
        if f.seek(SeekFrom::Start(0)).is_ok() {
            let _ = f.write_all(&header);
        }
    }
}

fn open_io(a: &Args) -> std::io::Result<Io> {
    if let Some(path) = &a.replay {
        let mut file = std::io::BufReader::new(File::open(path)?);
        let mut header = [0u8; WAV_HEADER];
        file.read_exact(&mut header)?;
        if &header[0..4] != b"RIFF" || u16::from_le_bytes([header[20], header[21]]) != 3 || u32::from_le_bytes(header[24..28].try_into().unwrap()) != FS as u32 {
            return Err(std::io::Error::other(format!("{path} is not a recording made with --record")));
        }
        return Ok(Io::Replay(file));
    }
    if a.audio {
        #[cfg(feature = "soundcard")]
        {
            let card = audio::Audio::open(a.audio_in.as_deref(), a.audio_out.as_deref()).map_err(std::io::Error::other)?;
            say!("audio: {}", card.description);
            return Ok(Io::Card(card));
        }
        #[cfg(not(feature = "soundcard"))]
        {
            say!("this build has no sound-card support; rebuild with: cargo build --release --features soundcard");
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
    let mut ptt = open_ptt(a, &mut st)?;
    host.min_key_lead_ms = if ptt.is_some() { a.ptt_lead_ms.unwrap_or(if a.rigctld.is_some() { 100 } else { 0 }).max(a.vox_tone_ms) } else { 0 };
    let mut io = open_io(a)?;
    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    say!("modem: waiting for a host program on 127.0.0.1:{port}");
    while io.read(&mut rx) {
        host.before(&mut st);
        st.process(&rx, &mut tx);
        if !a.quiet {
            for line in st.take_log() {
                say!("modem: {line}");
            }
        }
        host.after(&mut st);
        if let Some(p) = &mut ptt {
            p.update(&st, &mut tx);
        }
        if STOP.load(Ordering::SeqCst) || st.seconds() > a.max_seconds || !io.write(&tx) {
            break;
        }
    }
    Ok(())
}

/// Bytes a test sends: the same every time, so that the other station can
/// check them without having the file.
const TEST_FROM_CALLER: usize = 6000;
const TEST_FROM_LISTENER: usize = 2000;

fn test_bytes(from_caller: bool) -> Vec<u8> {
    let mut r = ratchet_core::rng::Rng::new(if from_caller { 0x7E57_0001 } else { 0x7E57_0002 });
    (0..if from_caller { TEST_FROM_CALLER } else { TEST_FROM_LISTENER }).map(|_| r.next_u64() as u8).collect()
}

/// The date and time in UTC, as 20261225-183000, from the system clock.
fn utc_stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, rest) = (secs / 86400, secs % 86400);
    // Days since 1970 to a calendar date (the usual civil-calendar arithmetic).
    let z = days as i64 + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + if month <= 2 { 1 } else { 0 };
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// Sets a test run up: a folder for what it leaves behind, the file to send,
/// and where to put what arrives and what is heard.
fn prepare_test(a: &mut Args) -> std::io::Result<String> {
    let my = a.mycall.clone().unwrap_or_default();
    let dir = format!("ratchet-test-{}-{}", utc_stamp(), my.replace('/', "-"));
    std::fs::create_dir_all(&dir)?;
    *LOG.lock().unwrap() = Some(File::create(format!("{dir}/log.txt"))?);
    // A test is for reading afterwards: every frame goes in the log.
    a.quiet = false;
    let caller = a.role == Role::Send;
    std::fs::write(format!("{dir}/sent.bin"), test_bytes(caller))?;
    a.send = Some(format!("{dir}/sent.bin"));
    a.recv = Some(format!("{dir}/received.bin"));
    a.record = Some(format!("{dir}/heard.wav"));
    say!("ratchet-modem {} on {} {}, test as {} ({})", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, my, if caller { "calling" } else { "listening" });
    say!("options: {}", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    say!("started {} UTC; everything from this run is kept in {dir}/", utc_stamp());
    Ok(dir)
}

/// Says how a test went and what to do with what it left.
fn conclude_test(dir: &str, caller: bool, st: &Station) {
    let want = test_bytes(!caller);
    let got = std::fs::read(format!("{dir}/received.bin")).unwrap_or_default();
    let s = &st.stats;
    let own = if caller { TEST_FROM_CALLER } else { TEST_FROM_LISTENER } as u64;
    say!("");
    if got == want {
        say!("RECEIVED: all {} bytes from the other station, correct", got.len());
    } else if want.starts_with(&got) {
        say!("RECEIVED: {} of {} bytes from the other station, correct as far as they go", got.len(), want.len());
    } else {
        say!("RECEIVED: {} bytes that DIFFER from what the other station sent. Please report this.", got.len());
    }
    say!("SENT: {} of {} bytes handed to the modem were sent{}", s.sent.min(own), own, if st.finished() { "; the session closed" } else { "; the session did not close" });
    say!("");
    say!("Whatever happened, the result is useful. Please zip the folder {dir}/");
    say!("(it holds this log and heard.wav, a recording of what your receiver heard) and");
    say!("send it to test.hf.ratchet@proton.me, or attach it to an issue at");
    say!("https://github.com/jliphard/ratchet-hf/issues");
}

fn main() -> std::io::Result<()> {
    let mut a = parse();
    let test_dir = if a.test { Some(prepare_test(&mut a)?) } else { None };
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
    st.set_level_learning(a.learn_levels);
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

    let mut ptt = open_ptt(&a, &mut st)?;
    let mut io = open_io(&a)?;
    let mut recorder = match &a.record {
        Some(path) => Some(Recorder::create(path)?),
        None => None,
    };

    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    let mut pending: Vec<u8> = Vec::new();
    let mut finished_at: Option<f64> = None;
    let (mut level_sum, mut level_n, mut level_next) = (0f64, 0u64, 5.0f64);
    loop {
        if STOP.load(Ordering::SeqCst) || !io.read(&mut rx) {
            break; // interrupted, or the audio stream ended
        }
        if let Some(r) = &mut recorder {
            r.write(&rx);
        }
        if a.audio && !a.quiet {
            // With real audio, say now and then how loud the input is: silence
            // from the modem then means "nothing heard", not "nothing working".
            level_sum += rx.iter().map(|v| (v * v) as f64).sum::<f64>();
            level_n += rx.len() as u64;
            if st.seconds() >= level_next {
                let db = 10.0 * (level_sum / level_n.max(1) as f64 + 1e-12).log10();
                say!(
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
        if let Some(p) = &mut ptt {
            p.update(&st, &mut tx);
        }
        if !a.quiet {
            for line in st.take_log() {
                say!("{name}: {line}");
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
            say!(
                "{name}: audio output ran dry for {} samples",
                card.underruns()
            );
        }
    }
    sink.flush()?;
    let s = &st.stats;
    say!(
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
    if let Some(dir) = &test_dir {
        drop(sink);
        conclude_test(dir, a.role == Role::Send, &st);
    }
    Ok(())
}
