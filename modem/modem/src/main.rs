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
use ratchet_core::{sound, tone, BLOCK, FS};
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
    sound: bool,
    sound_read: Option<String>,
    tone: bool,
    tone_read: Option<String>,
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
         --sound              send a sounding: with --mycall and the audio and keying\n\
         \x20                    options, nothing else. Identifies, sends four known\n\
         \x20                    packets at four speeds with the repeats each way of\n\
         \x20                    repeating would send, identifies again: 70 seconds,\n\
         \x20                    one way, nothing answers. Stay at the radio\n\
         --sound-read FILE    read a recording of a sounding, a WAV file from any\n\
         \x20                    receiver: says which packets got through and what each\n\
         \x20                    way of repeating would have delivered\n\
         --tone               send a steady tone for ten seconds between two\n\
         \x20                    identifications: with --mycall and the audio and keying\n\
         \x20                    options. A distant receiver can find it some 25 dB\n\
         \x20                    below what data needs. With --sound, the tone goes first\n\
         --tone-read FILE     read a recording of that tone: whether it was heard, how\n\
         \x20                    strong, how far off frequency, how fast the path fades,\n\
         \x20                    and what data could be read there. With --sound-read,\n\
         \x20                    both are read from the one recording\n\
         --record FILE        write the audio this station hears to FILE, a WAV file\n\
         --replay FILE        hear a WAV file in place of a channel or a sound card:\n\
         \x20                    one made with --record, or by any receiver or program\n\
         \x20                    (8 kHz or faster). What this station transmits goes nowhere\n\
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
        sound: false,
        sound_read: None,
        tone: false,
        tone_read: None,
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
            "--sound" => a.sound = true,
            "--sound-read" => a.sound_read = Some(val()),
            "--tone" => a.tone = true,
            "--tone-read" => a.tone_read = Some(val()),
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
    if a.sound || a.tone || a.sound_read.is_some() || a.tone_read.is_some() {
        // None of these is a station in the usual sense: two only send a
        // fixed sequence, two only read a file.
        let other = role.is_some() || a.call.is_some() || a.send.is_some() || a.text.is_some() || a.recv.is_some() || a.record.is_some() || a.replay.is_some() || a.data_port.is_some() || a.test;
        let sends = a.sound || a.tone;
        let reads = a.sound_read.is_some() || a.tone_read.is_some();
        if other || (sends && reads) || (sends && a.mycall.is_none()) {
            usage();
        }
        if a.station == 255 {
            a.station = 0;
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
/// Opens whatever keys the transmitter. Also returns how many samples ahead
/// of each transmission it must be keyed.
fn open_ptt(a: &Args) -> std::io::Result<(Option<ptt::Ptt>, u64)> {
    if a.rigctld.is_none() && a.vox_tone_ms == 0 {
        return Ok((None, 0));
    }
    let lead = a.ptt_lead_ms.unwrap_or(if a.rigctld.is_some() { 100 } else { 0 }).max(a.vox_tone_ms);
    let ptt = ptt::Ptt::open(a.rigctld.as_deref(), a.ptt_tail_ms, a.vox_tone_ms > 0)?;
    // Interrupting the program must not leave the transmitter keyed.
    const SIGINT: i32 = 2;
    unsafe {
        signal(SIGINT, on_interrupt);
    }
    Ok((Some(ptt), lead as u64 * FS as u64 / 1000))
}

/// Where the audio comes from and goes to.
enum Io {
    Simulator(TcpStream, Vec<u8>),
    /// A recording heard again: its samples at 8 kHz, and how far in we are.
    Replay(Vec<f32>, usize),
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
            Io::Replay(samples, at) => {
                if *at + rx.len() > samples.len() {
                    return false;
                }
                rx.copy_from_slice(&samples[*at..*at + rx.len()]);
                *at += rx.len();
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
            Io::Replay(..) => true,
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

/// The audio in a WAV file, as the modem wants it: one channel at 8 kHz.
///
/// Reads what --record writes and what other receivers and programs write:
/// 8, 16, 24 or 32-bit whole numbers or 32-bit floating point, any number of
/// channels (the first is used), at 8 kHz or any higher rate.
fn wav_samples(b: &[u8]) -> Result<Vec<f32>, String> {
    if b.len() < 12 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV file".into());
    }
    let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
    let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    let mut fmt = None;
    let mut at = 12;
    while at + 8 <= b.len() {
        let size = u32_at(at + 4) as usize;
        let body = at + 8;
        match &b[at..at + 4] {
            b"fmt " if size >= 16 && body + 16 <= b.len() => {
                let mut tag = u16_at(body);
                if tag == 0xFFFE && size >= 26 && body + 26 <= b.len() {
                    // The extensible form keeps the real format further in.
                    tag = u16_at(body + 24);
                }
                fmt = Some((tag, u16_at(body + 2) as usize, u32_at(body + 4), u16_at(body + 14) as usize));
            }
            b"data" => {
                let (tag, channels, rate, bits) = fmt.ok_or("no format before the audio")?;
                let width = bits / 8;
                if channels == 0 || !matches!((tag, bits), (1, 8 | 16 | 24 | 32) | (3, 32)) {
                    return Err(format!("format {tag} with {bits} bits is not one this reads"));
                }
                if rate < FS as u32 {
                    return Err(format!("{rate} samples a second is too few: 8000 or more is needed"));
                }
                // Programs that write as they go can leave the length wrong.
                let data = &b[body..body.saturating_add(size).min(b.len())];
                let first: Vec<f32> = data
                    .chunks_exact(width * channels)
                    .map(|f| match (tag, bits) {
                        (3, _) => f32::from_le_bytes([f[0], f[1], f[2], f[3]]),
                        (_, 8) => (f[0] as f32 - 128.0) / 128.0,
                        (_, 16) => i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0,
                        (_, 24) => (i32::from_le_bytes([0, f[0], f[1], f[2]]) >> 8) as f32 / 8388608.0,
                        _ => i32::from_le_bytes([f[0], f[1], f[2], f[3]]) as f32 / 2147483648.0,
                    })
                    .collect();
                if rate == FS as u32 {
                    return Ok(first);
                }
                let mut out = Vec::with_capacity(first.len() * FS / rate as usize + 8);
                ratchet_core::resample::Down::new(rate as f64).push(&first, &mut out);
                return Ok(out);
            }
            _ => {}
        }
        at = body.saturating_add(size + (size & 1));
    }
    Err("no audio in it".into())
}

fn open_io(a: &Args) -> std::io::Result<Io> {
    if let Some(path) = &a.replay {
        let bytes = std::fs::read(path)?;
        let mut samples = wav_samples(&bytes).map_err(|why| std::io::Error::other(format!("{path}: {why}")))?;
        // A recording from a receiver that was off frequency by more than a
        // live station follows is moved to where it can be read.
        let moved = sound::find_shift(&samples);
        if moved != 0.0 {
            say!("replay: {path} is too far off frequency to read as it is; moved {moved:+.0} Hz");
            samples = ratchet_core::shift::shifted(&samples, moved);
        }
        return Ok(Io::Replay(samples, 0));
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
    let (mut ptt, lead) = open_ptt(a)?;
    st.set_key_lead(lead);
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
            p.update(st.now(), st.transmission(), &mut tx);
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

/// Sends the sounding sequence once and stops.
fn run_sound(a: &Args) -> std::io::Result<()> {
    let my = a.mycall.clone().unwrap_or_default();
    // The tone first, if asked for, then the sounding, if asked for.
    let (mut wave, mut spans, mut lines): (Vec<f32>, Vec<(usize, usize)>, Vec<String>) = (Vec::new(), Vec::new(), Vec::new());
    if a.tone {
        (wave, spans) = tone::transmit(&my);
        lines = vec![
            format!("identification, {my}"),
            format!("tone, {:.0} seconds at {:.0} Hz and {:.0} seconds at {:.0} Hz", tone::NOTE_LEN as f32 / FS as f32, tone::NOTES_HZ[0], tone::NOTE_LEN as f32 / FS as f32, tone::NOTES_HZ[1]),
            format!("identification, {my}"),
        ];
    }
    if a.sound {
        let at = if wave.is_empty() { 0 } else { wave.len() + 2 * FS };
        let (w, s) = sound::transmit(&my);
        wave.resize(at, 0.0);
        wave.extend(w);
        spans.extend(s.iter().map(|&(b, e)| (at + b, at + e)));
        lines.extend(sound::sequence().iter().map(|item| match item.0 {
            sound::Item::Id => format!("identification, {my}"),
            sound::Item::Data(slot, part) => format!(
                "level {:2}, {}",
                sound::LEVELS[slot],
                ["first transmission", "top-up 1", "top-up 2", "repeat"][part as usize]
            ),
        }));
    }
    let name = match (a.tone, a.sound) {
        (true, true) => "tone and sounding",
        (true, false) => "tone",
        _ => "sounding",
    };
    let (mut ptt, key_lead) = open_ptt(a)?;
    let mut io = open_io(a)?;
    // Half a second of quiet first, or the key lead if that is longer.
    let t0 = key_lead.max(FS as u64 / 2);
    let end = t0 + wave.len() as u64 + FS as u64 / 2;
    let spans: Vec<(u64, u64)> = spans.iter().map(|&(s, e)| (t0 + s as u64, t0 + e as u64)).collect();
    say!("ratchet-modem {} on {} {}, {} as {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH, name, my);
    say!("options: {}", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    say!("started {} UTC: {} transmissions over {:.0} seconds, one way. Ctrl-C stops and unkeys.", utc_stamp(), spans.len(), wave.len() as f32 / FS as f32);
    let mut rx = vec![0f32; BLOCK];
    let mut tx = vec![0f32; BLOCK];
    let (mut now, mut said) = (0u64, 0usize);
    while now < end {
        if STOP.load(Ordering::SeqCst) || !io.read(&mut rx) {
            say!("sound: stopped before the end");
            break;
        }
        for (k, v) in tx.iter_mut().enumerate() {
            let t = now + k as u64;
            *v = if t >= t0 && ((t - t0) as usize) < wave.len() { wave[(t - t0) as usize] } else { 0.0 };
        }
        // The transmission under way, or near enough that the key must go down.
        let current = spans.iter().copied().find(|&(s, e)| now < e && now + key_lead + BLOCK as u64 > s);
        if let Some(p) = &mut ptt {
            p.update(now, current, &mut tx);
        }
        if said < spans.len() && now + BLOCK as u64 > spans[said].0 {
            say!("sound: {:6.2}s  {}", now as f32 / FS as f32, lines[said]);
            said += 1;
        }
        if !io.write(&tx) {
            break;
        }
        now += BLOCK as u64;
    }
    say!(
        "sound: done. A recording of this from any receiver can be read with {}.",
        match (a.tone, a.sound) {
            (true, true) => "--tone-read and --sound-read",
            (true, false) => "--tone-read",
            _ => "--sound-read",
        }
    );
    Ok(())
}

/// Reads a recording of the tone and says what it shows.
fn tone_read(path: &str) -> std::io::Result<()> {
    let bytes = std::fs::read(path)?;
    let samples = wav_samples(&bytes).map_err(|why| std::io::Error::other(format!("{path}: {why}")))?;
    let r = tone::analyse(&samples);
    println!("ratchet-modem {}: {path}, {:.1} seconds of audio", env!("CARGO_PKG_VERSION"), samples.len() as f32 / FS as f32);
    if !r.calls.is_empty() {
        println!("station: {}", r.calls.join(", "));
    }
    let Some(t) = r.tone else {
        println!("No tone was found in this recording.");
        if samples.len() < tone::TONE_LEN + 4 * FS {
            println!("It is too short: the tone lasts {:.0} seconds and needs a few seconds of quiet beside it.", tone::TONE_LEN as f32 / FS as f32);
        } else {
            println!("Nothing in it is {:.0} seconds near {:.0} Hz and then {:.0} seconds near {:.0} Hz.", tone::NOTE_LEN as f32 / FS as f32, tone::NOTES_HZ[0], tone::NOTE_LEN as f32 / FS as f32, tone::NOTES_HZ[1]);
            println!("The tone is found down to about -24 dB in 3 kHz when receiver and transmitter are within 25 Hz of");
            println!("each other, and down to about -5 dB when they are further apart, up to 450 Hz.");
        }
        return Ok(());
    };
    println!("tone heard, starting {:.1} s into the recording", t.at_s);
    println!("  strength        {:+.1} dB against the noise in 3 kHz ({:+.1} dB in 1 Hz)", t.snr_db, t.snr_1hz_db);
    println!("  frequency       {:+.1} Hz from where it was sent", t.offset_hz);
    match t.spread_hz {
        Some(hz) if hz < 0.3 => println!("  spread          under 0.3 Hz: a steady path, or one fading slower than a note lasts"),
        Some(hz) => println!("  spread          {hz:.1} Hz: the path changes about every {:.1} s", 1.0 / hz),
        None => println!("  spread          too weak to measure"),
    }
    let data = t.snr_db - tone::advantage_db();
    println!();
    println!(
        "Data from the same station would arrive about {:.0} dB weaker, near {:+.0} dB, because a",
        tone::advantage_db(),
        data
    );
    println!("data transmission's average power is that far below the tone's. A sounding's packets need:");
    for level in sound::LEVELS {
        let need = ratchet_core::frame::THRESHOLDS[level];
        println!(
            "  level {level}   {need:+5.1} dB   {}",
            if data >= need + 3.0 {
                "should decode"
            } else if data >= need - 3.0 {
                "may decode, more likely with a top-up or a repeat"
            } else if data >= need - 9.0 {
                "unlikely at once; possible with a top-up or a repeat if the path fades upward"
            } else {
                "out of reach"
            }
        );
    }
    println!("These are estimates from one tone. Fading moves a path by 10 dB and more within seconds.");
    Ok(())
}

/// Reads a recording of a sounding and says what it shows.
fn sound_read(path: &str) -> std::io::Result<()> {
    let bytes = std::fs::read(path)?;
    let samples = wav_samples(&bytes).map_err(|why| std::io::Error::other(format!("{path}: {why}")))?;
    let r = sound::analyse(&samples);
    println!("ratchet-modem {}: {path}, {:.1} seconds of audio, {} preambles found", env!("CARGO_PKG_VERSION"), samples.len() as f32 / FS as f32, r.preambles);
    let heard = r.slots.iter().flat_map(|s| s.parts.iter()).filter(|p| p.found).count();
    if heard == 0 && r.calls.is_empty() {
        println!("No sounding was found in this recording.");
        println!("Check that it covers the transmission, that the receiver was on upper sideband");
        println!("within 400 Hz of the frequency, and that its filter passes 500 to 2,500 Hz.");
        return Ok(());
    }
    println!("station: {}", if r.calls.is_empty() { "identification not read".to_string() } else { r.calls.join(", ") });
    if let Some(hz) = r.offset_hz {
        println!("the signal sat {:+.1} Hz from where it was sent", hz);
    }
    if r.moved_hz != 0.0 {
        println!("That is further than a live station follows (about 94 Hz), so the recording was moved");
        println!("{:+.0} Hz before it was read. The receiver that made it needs its frequency corrected.", r.moved_hz);
    }
    println!();
    println!("What was heard of each transmission (signal-to-noise ratio in dB, in 3 kHz; -- is not heard):");
    println!("level  needs    first  top-up 1  top-up 2  repeat");
    for s in &r.slots {
        let cell = |i: usize| if s.parts[i].found { format!("{:5.1}", s.parts[i].snr_db) } else { "   --".to_string() };
        println!("{:4}  {:5.1}    {}     {}     {}   {}", s.level, ratchet_core::frame::THRESHOLDS[s.level], cell(0), cell(1), cell(2), cell(3));
    }
    println!();
    println!("Whether each packet decoded:");
    println!("level  bytes  first alone  with top-up 1  with both top-ups  repeat alone  first and repeat added");
    let yn = |b: bool| if b { "yes" } else { "no " };
    for s in &r.slots {
        println!("{:4}  {:5}      {}           {}              {}              {}                {}", s.level, s.bytes, yn(s.first), yn(s.ir1), yn(s.ir2), yn(s.again), yn(s.chase));
    }
    println!();
    println!("What each way of repeating would have delivered of these four packets:");
    for (name, t) in [("discard and resend", r.discard), ("Chase combining", r.chase), ("incremental redundancy", r.ir)] {
        println!("  {name:24} {} of 4 packets, {:4} bytes in {:5.1} s of air time: {:4.0} bit/s", t.packets, t.bytes, t.seconds, t.bit_rate());
    }
    println!();
    println!("Discard and Chase were allowed one repeat of each packet, incremental redundancy two");
    println!("top-ups. Air time counts the pause and acknowledgement a session spends after each");
    println!("transmission. A session would also pick its speed from what it measures, which a");
    println!("sounding does not: this compares the ways of repeating, not the whole modem.");
    Ok(())
}

fn main() -> std::io::Result<()> {
    let mut a = parse();
    if a.sound_read.is_some() || a.tone_read.is_some() {
        // Both may be asked of one recording: the tone first, as it is sent.
        if let Some(path) = &a.tone_read {
            tone_read(path)?;
        }
        if let Some(path) = &a.sound_read {
            if a.tone_read.is_some() {
                println!();
            }
            sound_read(path)?;
        }
        return Ok(());
    }
    if a.sound || a.tone {
        return run_sound(&a);
    }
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

    let (mut ptt, lead) = open_ptt(&a)?;
    st.set_key_lead(lead);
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
            p.update(st.now(), st.transmission(), &mut tx);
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

#[cfg(test)]
mod wav_tests {
    use super::wav_samples;

    /// A WAV file holding `frames`, each a group of raw sample bytes.
    fn wav(tag: u16, channels: u16, rate: u32, bits: u16, extra: &[u8], data: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&tag.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * (bits as u32 / 8) * channels as u32).to_le_bytes());
        b.extend_from_slice(&(bits / 8 * channels).to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        b.extend_from_slice(extra);
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(data);
        b
    }

    fn tone(rate: f64, n: usize) -> impl Iterator<Item = f64> {
        (0..n).map(move |i| 0.5 * (2.0 * std::f64::consts::PI * 1000.0 * i as f64 / rate).sin())
    }

    /// Strength of a 1 kHz tone in 8 kHz samples, as an amplitude.
    fn at_1k(x: &[f32]) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate() {
            let ph = 2.0 * std::f64::consts::PI * 1000.0 * i as f64 / 8000.0;
            re += *v as f64 * ph.cos();
            im += *v as f64 * ph.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    #[test]
    fn its_own_recordings_come_back_exactly() {
        let x: Vec<f32> = tone(8000.0, 800).map(|v| v as f32).collect();
        let data: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(wav_samples(&wav(3, 1, 8000, 32, &[], &data)).unwrap(), x);
    }

    #[test]
    fn a_receiver_s_file_at_another_rate_is_brought_to_8_khz() {
        // 16-bit at 12 kHz, as a KiwiSDR writes; with a chunk before the audio.
        let data: Vec<u8> = tone(12000.0, 24000).flat_map(|v| ((v * 32767.0) as i16).to_le_bytes()).collect();
        let list = b"LIST\x05\0\0\0abcde\0";
        let x = wav_samples(&wav(1, 1, 12000, 16, list, &data)).unwrap();
        assert!((x.len() as i64 - 16000).abs() < 8, "{} samples", x.len());
        let a = at_1k(&x[2000..14000]);
        assert!((a - 0.5).abs() < 0.01, "tone came back at {a}");
    }

    #[test]
    fn two_channels_and_24_bits_are_read() {
        // The first channel carries the tone and the second a constant.
        let data: Vec<u8> = tone(48000.0, 96000)
            .flat_map(|v| {
                let s = ((v * 8388607.0) as i32).to_le_bytes();
                [s[0], s[1], s[2], 0, 0, 0x40]
            })
            .collect();
        let x = wav_samples(&wav(1, 2, 48000, 24, &[], &data)).unwrap();
        assert!((x.len() as i64 - 16000).abs() < 8);
        let a = at_1k(&x[2000..14000]);
        assert!((a - 0.5).abs() < 0.01, "tone came back at {a}");
    }

    #[test]
    fn what_it_cannot_read_is_refused_with_a_reason() {
        assert!(wav_samples(b"not a wav file at all").is_err());
        assert!(wav_samples(&wav(1, 1, 4000, 16, &[], &[0; 64])).unwrap_err().contains("too few"));
        assert!(wav_samples(&wav(85, 1, 44100, 16, &[], &[0; 64])).unwrap_err().contains("format 85"));
        assert!(wav_samples(&wav(1, 1, 8000, 16, &[], &[])).unwrap().is_empty());
    }
}
