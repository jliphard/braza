//! Sound-card audio: the default output and input devices, converted to and
//! from the modem's 8 kHz. Built only with `--features soundcard`.

use ratchet_core::resample::{Down, Up};
use ratchet_core::FS;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Queue = Arc<Mutex<VecDeque<f32>>>;

pub struct Audio {
    // Kept alive for as long as audio should flow.
    _input: cpal::Stream,
    _output: cpal::Stream,
    heard: Queue,   // from the input device, at its rate, one channel
    to_play: Queue, // to the output device, at its rate, one channel
    down: Down,
    up: Up,
    ready: VecDeque<f32>, // received audio at 8 kHz, not yet handed out
    scratch: Vec<f32>,
    out_rate: f64,
    underruns: Arc<AtomicU64>,
    pub description: String,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Audio {
    pub fn open() -> Result<Audio, String> {
        let host = cpal::default_host();
        let input = host.default_input_device().ok_or("no audio input device")?;
        let output = host
            .default_output_device()
            .ok_or("no audio output device")?;
        let in_cfg = input.default_input_config().map_err(err)?;
        let out_cfg = output.default_output_config().map_err(err)?;
        let (in_rate, out_rate) = (in_cfg.sample_rate() as f64, out_cfg.sample_rate() as f64);
        let (in_ch, out_ch) = (in_cfg.channels() as usize, out_cfg.channels() as usize);

        let heard: Queue = Arc::new(Mutex::new(VecDeque::new()));
        let to_play: Queue = Arc::new(Mutex::new(VecDeque::new()));
        let underruns = Arc::new(AtomicU64::new(0));
        // Start with 150 ms queued, so a late block from the modem leaves no gap in a frame.
        to_play
            .lock()
            .unwrap()
            .extend(std::iter::repeat(0.0).take((0.15 * out_rate) as usize));

        let q = heard.clone();
        let on_err = |e| eprintln!("audio: {e}");
        let in_stream = match in_cfg.sample_format() {
            cpal::SampleFormat::F32 => input.build_input_stream(
                in_cfg.config(),
                move |d: &[f32], _: &cpal::InputCallbackInfo| {
                    q.lock().unwrap().extend(d.chunks(in_ch).map(|f| f[0]));
                },
                on_err,
                None,
            ),
            cpal::SampleFormat::I16 => input.build_input_stream(
                in_cfg.config(),
                move |d: &[i16], _: &cpal::InputCallbackInfo| {
                    q.lock()
                        .unwrap()
                        .extend(d.chunks(in_ch).map(|f| f[0] as f32 / 32768.0));
                },
                on_err,
                None,
            ),
            other => return Err(format!("unsupported input sample format {other:?}")),
        }
        .map_err(err)?;

        let (q, under) = (to_play.clone(), underruns.clone());
        let out_stream = match out_cfg.sample_format() {
            cpal::SampleFormat::F32 => output.build_output_stream(
                out_cfg.config(),
                move |d: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let mut q = q.lock().unwrap();
                    for frame in d.chunks_mut(out_ch) {
                        let v = q.pop_front().unwrap_or_else(|| {
                            under.fetch_add(1, Ordering::Relaxed);
                            0.0
                        });
                        frame.iter_mut().for_each(|s| *s = v);
                    }
                },
                on_err,
                None,
            ),
            cpal::SampleFormat::I16 => output.build_output_stream(
                out_cfg.config(),
                move |d: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    let mut q = q.lock().unwrap();
                    for frame in d.chunks_mut(out_ch) {
                        let v = q.pop_front().unwrap_or_else(|| {
                            under.fetch_add(1, Ordering::Relaxed);
                            0.0
                        });
                        frame
                            .iter_mut()
                            .for_each(|s| *s = (v.clamp(-1.0, 1.0) * 32767.0) as i16);
                    }
                },
                on_err,
                None,
            ),
            other => return Err(format!("unsupported output sample format {other:?}")),
        }
        .map_err(err)?;
        in_stream.play().map_err(err)?;
        out_stream.play().map_err(err)?;

        let name = |d: &cpal::Device| {
            d.description()
                .map(|x| x.name().to_string())
                .unwrap_or_else(|_| "?".into())
        };
        let description = format!(
            "input \"{}\" at {} Hz, output \"{}\" at {} Hz",
            name(&input),
            in_rate,
            name(&output),
            out_rate
        );
        Ok(Audio {
            _input: in_stream,
            _output: out_stream,
            heard,
            to_play,
            down: Down::new(in_rate),
            up: Up::new(out_rate),
            ready: VecDeque::new(),
            scratch: Vec::new(),
            out_rate,
            underruns,
            description,
        })
    }

    /// Waits for the next block of received audio at 8 kHz.
    pub fn read(&mut self, block: &mut [f32]) {
        while self.ready.len() < block.len() {
            let got: Vec<f32> = self.heard.lock().unwrap().drain(..).collect();
            if got.is_empty() {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            self.scratch.clear();
            self.down.push(&got, &mut self.scratch);
            self.ready.extend(self.scratch.iter());
        }
        for v in block.iter_mut() {
            *v = self.ready.pop_front().unwrap();
        }
    }

    /// Queues a block of audio at 8 kHz for playing.
    pub fn write(&mut self, block: &[f32]) {
        let silent = block.iter().all(|&v| v == 0.0);
        let mut q = self.to_play.lock().unwrap();
        // The two devices' clocks may differ slightly. Let silence absorb the
        // difference: skip a silent block when too much is already queued.
        if silent && q.len() as f64 > 0.4 * self.out_rate {
            return;
        }
        self.scratch.clear();
        self.up.push(block, &mut self.scratch);
        q.extend(self.scratch.iter());
    }

    /// Output samples the device asked for while nothing was queued.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }
}

const _: () = assert!(FS == 8000);
