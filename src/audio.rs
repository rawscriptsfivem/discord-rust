use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use nnnoiseless::DenoiseState;
use wasapi::{
    AudioClient, DeviceEnumerator, Direction, Role, SampleType, StreamMode, WaveFormat,
    initialize_mta,
};

pub const RATE: u32 = 48_000;
pub const CHUNK: usize = 960;
pub const SLOTS: usize = 32;

static NS_ON: AtomicBool = AtomicBool::new(true);

pub fn set_noise_suppression(on: bool) {
    NS_ON.store(on, Ordering::SeqCst);
}

pub fn slot_bytes(channels: usize) -> usize {
    CHUNK * channels * 4
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mic,
    System,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Mic => "mic",
            Kind::System => "sys",
        }
    }
    pub fn channels(self) -> usize {
        match self {
            Kind::Mic => 1,
            Kind::System => 2,
        }
    }
}

#[derive(Debug)]
pub enum AudioEvent {
    Chunk {
        kind: Kind,
        generation: u32,
        slot: u32,
        ts: u64,
    },
    Ended {
        kind: Kind,
    },
}

type Sink = Arc<dyn Fn(AudioEvent) + Send + Sync>;

struct ChunkOut {
    ptr: usize,
    kind: Kind,
    generation: u32,
    next: u32,
    samples: u64,
    sink: Sink,
}

impl ChunkOut {
    fn push(&mut self, chunk: &[f32]) {
        let bytes = slot_bytes(self.kind.channels());
        let slot = self.next;
        self.next = (slot + 1) % SLOTS as u32;
        unsafe {
            std::ptr::copy_nonoverlapping(
                chunk.as_ptr() as *const u8,
                (self.ptr as *mut u8).add(slot as usize * bytes),
                bytes,
            );
        }
        let ts = self.samples * 1_000_000 / RATE as u64;
        self.samples += CHUNK as u64;
        (self.sink)(AudioEvent::Chunk {
            kind: self.kind,
            generation: self.generation,
            slot,
            ts,
        });
    }
}

pub struct AudioSession {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioSession {
    pub fn stop(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

pub fn start(
    kind: Kind,
    ptr: usize,
    generation: u32,
    device: String,
    sink: impl Fn(AudioEvent) + Send + Sync + 'static,
) -> AudioSession {
    let stop = Arc::new(AtomicBool::new(false));
    let s = stop.clone();
    let sink: Sink = Arc::new(sink);
    let handle = thread::spawn(move || {
        let out = ChunkOut {
            ptr,
            kind,
            generation,
            next: 0,
            samples: 0,
            sink: sink.clone(),
        };
        let result = match kind {
            Kind::Mic => mic_loop(out, &device, &s),
            Kind::System => sys_loop(out, &s),
        };
        if result.is_err() || !s.load(Ordering::SeqCst) {
            sink(AudioEvent::Ended { kind });
        }
    });
    AudioSession {
        stop,
        handle: Some(handle),
    }
}

type Res = Result<(), Box<dyn std::error::Error>>;

fn init_client(client: &mut AudioClient, channels: usize) -> Res {
    let fmt = WaveFormat::new(32, 32, SampleType::Float, RATE as usize, channels, None);
    client.initialize_client(
        &fmt,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: 200_000,
        },
        None,
    )?;
    Ok(())
}

fn find_mic(name: &str) -> Result<wasapi::Device, Box<dyn std::error::Error>> {
    let en = DeviceEnumerator::new()?;
    if !name.is_empty() {
        let wanted = name.to_lowercase();
        let col = en.get_device_collection(Direction::Capture)?;
        for dev in &col {
            let Ok(dev) = dev else { continue };
            let Ok(n) = dev.get_friendlyname() else {
                continue;
            };
            let n = n.to_lowercase();
            if n == wanted || n.contains(&wanted) || wanted.contains(&n) {
                return Ok(dev);
            }
        }
    }
    Ok(en.get_default_device_for_role(Direction::Capture, Role::Communications)?)
}

fn mic_loop(mut out: ChunkOut, device: &str, stop: &AtomicBool) -> Res {
    let _ = initialize_mta();
    let dev = find_mic(device)?;
    let mut client = dev.get_iaudioclient()?;
    init_client(&mut client, 1)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;

    let mut raw: VecDeque<u8> = VecDeque::new();
    let mut dsp = MicFx::new();
    let mut frame_in = [0f32; DenoiseState::FRAME_SIZE];
    let mut chunk: Vec<f32> = Vec::with_capacity(CHUNK);

    while !stop.load(Ordering::SeqCst) {
        if event.wait_for_event(100).is_err() {
            continue;
        }
        capture.read_from_device_to_deque(&mut raw)?;
        while raw.len() >= DenoiseState::FRAME_SIZE * 4 {
            for s in frame_in.iter_mut() {
                let b = [
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                ];
                *s = f32::from_le_bytes(b);
            }
            for s in dsp.process(&frame_in) {
                chunk.push(*s);
                if chunk.len() == CHUNK {
                    out.push(&chunk);
                    chunk.clear();
                }
            }
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

fn sys_loop(mut out: ChunkOut, stop: &AtomicBool) -> Res {
    let _ = initialize_mta();
    let mut client = AudioClient::new_application_loopback_client(std::process::id(), false)?;
    init_client(&mut client, 2)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;

    let mut raw: VecDeque<u8> = VecDeque::new();
    let bytes = slot_bytes(2);
    let mut chunk = vec![0f32; CHUNK * 2];
    let silence = vec![0f32; CHUNK * 2];
    let started = Instant::now();
    let chunk_dur = Duration::from_micros(CHUNK as u64 * 1_000_000 / RATE as u64);

    while !stop.load(Ordering::SeqCst) {
        let _ = event.wait_for_event(10);
        capture.read_from_device_to_deque(&mut raw)?;
        while raw.len() >= bytes {
            for s in chunk.iter_mut() {
                let b = [
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                    raw.pop_front().unwrap(),
                ];
                *s = f32::from_le_bytes(b);
            }
            out.push(&chunk);
        }
        let expected = (started.elapsed().as_micros() / chunk_dur.as_micros()) as u64;
        let sent = out.samples / CHUNK as u64;
        // fix: loopback sends nothing when nothing plays, discord hates gaps so pad with silence
        if expected > sent + 3 {
            out.push(&silence);
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

struct MicFx {
    ns: Box<DenoiseState<'static>>,
    scratch: [f32; DenoiseState::FRAME_SIZE],
    out: [f32; DenoiseState::FRAME_SIZE],
    warm: bool,
    gate: f32,
    hold: u32,
    ptt: f32,
    agc: f32,
}

impl MicFx {
    fn new() -> Self {
        Self {
            ns: DenoiseState::new(),
            scratch: [0.0; DenoiseState::FRAME_SIZE],
            out: [0.0; DenoiseState::FRAME_SIZE],
            warm: false,
            gate: 0.0,
            hold: 0,
            ptt: 1.0,
            agc: 1.0,
        }
    }

    fn process(&mut self, input: &[f32; DenoiseState::FRAME_SIZE]) -> &[f32] {
        let ns_on = NS_ON.load(Ordering::Relaxed);
        let vad;
        if ns_on {
            for (d, s) in self.scratch.iter_mut().zip(input) {
                *d = s * 32767.0;
            }
            vad = self.ns.process_frame(&mut self.out, &self.scratch);
            for s in self.out.iter_mut() {
                *s /= 32767.0;
            }
            // first rnnoise frame is junk, just mute it
            if !self.warm {
                self.warm = true;
                self.out.fill(0.0);
            }
        } else {
            self.out.copy_from_slice(input);
            let rms = (input.iter().map(|s| s * s).sum::<f32>() / input.len() as f32).sqrt();
            vad = if rms > 0.01 { 1.0 } else { 0.0 };
        }

        if vad > 0.5 {
            self.hold = 25;
        } else if self.hold > 0 {
            self.hold -= 1;
        }
        let gate_target = if !ns_on || self.hold > 0 { 1.0 } else { 0.0 };
        let ptt_target = if crate::ptt::mic_open() { 1.0 } else { 0.0 };

        let rms = (self.out.iter().map(|s| s * s).sum::<f32>() / self.out.len() as f32).sqrt();
        if vad > 0.6 && rms > 1e-4 {
            let desired = (0.1 / rms).clamp(0.5, 4.0);
            self.agc += (desired - self.agc) * 0.02;
        }

        for s in self.out.iter_mut() {
            self.gate += (gate_target - self.gate)
                * if gate_target > self.gate {
                    0.02
                } else {
                    0.0015
                };
            self.ptt += (ptt_target - self.ptt) * 0.01;
            let v = *s * self.agc * self.gate * self.ptt;
            *s = if v.abs() > 0.9 {
                v.signum() * (0.9 + (v.abs() - 0.9).tanh() * 0.1)
            } else {
                v
            };
        }
        &self.out
    }
}
