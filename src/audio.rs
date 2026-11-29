use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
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
const FRAME: usize = DenoiseState::FRAME_SIZE;

static NS_ON: AtomicBool = AtomicBool::new(true);
static PROFILE: AtomicU8 = AtomicU8::new(0);

pub fn set_noise_suppression(on: bool) {
    NS_ON.store(on, Ordering::SeqCst);
}

// 0 standard, 1 stereo, 2 studio
pub fn set_profile(p: u8) {
    PROFILE.store(p.min(2), Ordering::SeqCst);
}

pub fn profile_name(p: u8) -> &'static str {
    match p {
        1 => "stereo",
        2 => "studio",
        _ => "standard",
    }
}

pub fn profile_from(name: &str) -> u8 {
    match name {
        "stereo" => 1,
        "studio" => 2,
        _ => 0,
    }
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
        2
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
        let mut out = ChunkOut {
            ptr,
            kind,
            generation,
            next: 0,
            samples: 0,
            sink: sink.clone(),
        };
        let mut fx = MicFx::new();
        let mut fails = 0u32;
        // keep it alive: device unplugged, default device switched, pc woke up etc
        while !s.load(Ordering::SeqCst) {
            let r = match kind {
                Kind::Mic => mic_loop(&mut out, &mut fx, &device, &s),
                Kind::System => sys_loop(&mut out, &s),
            };
            match r {
                Ok(()) => break,
                Err(e) => {
                    fails += 1;
                    crate::log_line(&format!("{} capture restart #{fails}: {e}", kind.name()));
                    if fails > 30 {
                        sink(AudioEvent::Ended { kind });
                        break;
                    }
                    thread::sleep(Duration::from_millis(500 + 200 * fails.min(10) as u64));
                }
            }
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

fn pop_f32(raw: &mut VecDeque<u8>) -> f32 {
    let b = [
        raw.pop_front().unwrap_or(0),
        raw.pop_front().unwrap_or(0),
        raw.pop_front().unwrap_or(0),
        raw.pop_front().unwrap_or(0),
    ];
    let v = f32::from_le_bytes(b);
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn mic_loop(out: &mut ChunkOut, fx: &mut MicFx, device: &str, stop: &AtomicBool) -> Res {
    let _ = initialize_mta();
    let dev = find_mic(device)?;
    let mut client = dev.get_iaudioclient()?;
    // grab both channels, some mics only put sound on the left one
    init_client(&mut client, 2)?;
    let event = client.set_get_eventhandle()?;
    let capture = client.get_audiocaptureclient()?;
    client.start_stream()?;

    let mut raw: VecDeque<u8> = VecDeque::new();
    let mut l = [0f32; FRAME];
    let mut r = [0f32; FRAME];
    let mut chunk: Vec<f32> = Vec::with_capacity(CHUNK * 2);
    let mut last_data = Instant::now();

    while !stop.load(Ordering::SeqCst) {
        if event.wait_for_event(100).is_err() {
            if last_data.elapsed() > Duration::from_secs(2) {
                let _ = client.stop_stream();
                return Err("mic sent nothing for 2s".into());
            }
            continue;
        }
        capture.read_from_device_to_deque(&mut raw)?;
        if !raw.is_empty() {
            last_data = Instant::now();
        }
        while raw.len() >= FRAME * 8 {
            for i in 0..FRAME {
                l[i] = pop_f32(&mut raw);
                r[i] = pop_f32(&mut raw);
            }
            for s in fx.process(&l, &r) {
                chunk.push(*s);
                if chunk.len() == CHUNK * 2 {
                    out.push(&chunk);
                    chunk.clear();
                }
            }
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

fn sys_loop(out: &mut ChunkOut, stop: &AtomicBool) -> Res {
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
    let base = out.samples / CHUNK as u64;
    let chunk_dur = Duration::from_micros(CHUNK as u64 * 1_000_000 / RATE as u64);

    while !stop.load(Ordering::SeqCst) {
        let _ = event.wait_for_event(10);
        capture.read_from_device_to_deque(&mut raw)?;
        while raw.len() >= bytes {
            for s in chunk.iter_mut() {
                *s = pop_f32(&mut raw);
            }
            out.push(&chunk);
        }
        let expected = base + (started.elapsed().as_micros() / chunk_dur.as_micros()) as u64;
        let sent = out.samples / CHUNK as u64;
        // fix: loopback sends nothing when nothing plays, discord hates gaps so pad with silence
        if expected > sent + 3 {
            out.push(&silence);
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

struct Room {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    lp_l: f32,
    lp_r: f32,
}

impl Room {
    const LEN: usize = 4096;

    fn new() -> Self {
        Self {
            buf_l: vec![0.0; Self::LEN],
            buf_r: vec![0.0; Self::LEN],
            pos: 0,
            lp_l: 0.0,
            lp_r: 0.0,
        }
    }

    fn tap(buf: &[f32], pos: usize, d: usize) -> f32 {
        buf[(pos + Self::LEN - d) % Self::LEN]
    }

    // small room, different delays per ear so it sounds wide but not like a cave
    fn run(&mut self, x: f32) -> (f32, f32) {
        let tl = Self::tap(&self.buf_l, self.pos, 1100) * 0.6
            + Self::tap(&self.buf_l, self.pos, 2900) * 0.4;
        let tr = Self::tap(&self.buf_r, self.pos, 1500) * 0.6
            + Self::tap(&self.buf_r, self.pos, 3800) * 0.4;
        self.lp_l += (tl - self.lp_l) * 0.35;
        self.lp_r += (tr - self.lp_r) * 0.35;
        self.buf_l[self.pos] = x + self.lp_r * 0.28;
        self.buf_r[self.pos] = x + self.lp_l * 0.28;
        self.pos = (self.pos + 1) % Self::LEN;
        (x + self.lp_l * 0.16, x + self.lp_r * 0.16)
    }
}

struct AllPass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl AllPass {
    fn new(delay: usize, g: f32) -> Self {
        Self {
            buf: vec![0.0; delay],
            pos: 0,
            g,
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let old = self.buf[self.pos];
        let w = x + self.g * old;
        self.buf[self.pos] = w;
        self.pos = (self.pos + 1) % self.buf.len();
        old - self.g * w
    }
}

// mono voice -> wide stereo. mid stays the voice, side is a smeared copy,
// so both ears stay loud but it doesnt sound like one speaker in the middle anymore
struct Widener {
    chain: [AllPass; 3],
    em: f32,
    el: f32,
    er: f32,
}

impl Widener {
    fn new() -> Self {
        Self {
            chain: [
                AllPass::new(241, 0.5),
                AllPass::new(383, 0.5),
                AllPass::new(557, 0.5),
            ],
            em: 0.0,
            el: 0.0,
            er: 0.0,
        }
    }

    fn run(&mut self, m: f32, width: f32) -> (f32, f32) {
        let mut s = m;
        for a in self.chain.iter_mut() {
            s = a.run(s);
        }
        let s = s * width;
        let (l, r) = (m + s, m - s);
        // fix: one ear was ~2.5db louder, keep both sides as loud as the plain voice
        const A: f32 = 0.0004;
        self.em += (m * m - self.em) * A;
        self.el += (l * l - self.el) * A;
        self.er += (r * r - self.er) * A;
        let gl = (self.em / (self.el + 1e-9)).sqrt().clamp(0.5, 2.0);
        let gr = (self.em / (self.er + 1e-9)).sqrt().clamp(0.5, 2.0);
        (l * gl, r * gr)
    }
}

struct MicFx {
    ns: Box<DenoiseState<'static>>,
    scratch: [f32; FRAME],
    mono: [f32; FRAME],
    out: Vec<f32>,
    warm: bool,
    gate: f32,
    hold: u32,
    ptt: f32,
    agc: f32,
    room: Room,
    wide: Widener,
}

impl MicFx {
    fn new() -> Self {
        Self {
            ns: DenoiseState::new(),
            scratch: [0.0; FRAME],
            mono: [0.0; FRAME],
            out: vec![0.0; FRAME * 2],
            warm: false,
            gate: 0.0,
            hold: 0,
            ptt: 1.0,
            agc: 1.0,
            room: Room::new(),
            wide: Widener::new(),
        }
    }

    fn process(&mut self, l: &[f32; FRAME], r: &[f32; FRAME]) -> &[f32] {
        let el: f32 = l.iter().map(|s| s * s).sum();
        let er: f32 = r.iter().map(|s| s * s).sum();
        // one dead channel? take the live one at full level instead of averaging it down
        for i in 0..FRAME {
            self.scratch[i] = if el > er * 8.0 {
                l[i]
            } else if er > el * 8.0 {
                r[i]
            } else {
                (l[i] + r[i]) * 0.5
            };
        }

        let ns_on = NS_ON.load(Ordering::Relaxed);
        let mut vad;
        if ns_on {
            for s in self.scratch.iter_mut() {
                *s *= 32767.0;
            }
            vad = self.ns.process_frame(&mut self.mono, &self.scratch);
            let mut bad = !vad.is_finite();
            for s in self.mono.iter_mut() {
                *s /= 32767.0;
                if !s.is_finite() {
                    bad = true;
                }
            }
            if bad {
                // fix: rnnoise got nan once and stayed silent forever, just start fresh
                self.ns = DenoiseState::new();
                self.mono.fill(0.0);
                self.warm = false;
                vad = 0.0;
                crate::log_line("rnnoise reset (nan)");
            }
            if !self.warm {
                self.warm = true;
                self.mono.fill(0.0);
            }
        } else {
            self.mono.copy_from_slice(&self.scratch);
            let rms = (self.mono.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
            vad = if rms > 0.01 { 1.0 } else { 0.0 };
        }

        if vad > 0.5 {
            self.hold = 25;
        } else if self.hold > 0 {
            self.hold -= 1;
        }
        let gate_target = if !ns_on || self.hold > 0 { 1.0 } else { 0.0 };
        let ptt_target = if crate::ptt::mic_open() { 1.0 } else { 0.0 };

        let rms = (self.mono.iter().map(|s| s * s).sum::<f32>() / FRAME as f32).sqrt();
        if vad > 0.6 && rms > 1e-4 {
            let desired = (0.1 / rms).clamp(0.5, 4.0);
            self.agc += (desired - self.agc) * 0.02;
        }
        if !self.agc.is_finite() {
            self.agc = 1.0;
        }

        let profile = PROFILE.load(Ordering::Relaxed);
        for i in 0..FRAME {
            self.gate += (gate_target - self.gate)
                * if gate_target > self.gate {
                    0.02
                } else {
                    0.0015
                };
            self.ptt += (ptt_target - self.ptt) * 0.01;
            let v = soft_clip(self.mono[i] * self.agc * self.gate * self.ptt);
            let (a, b) = match profile {
                1 => self.wide.run(v, 0.6),
                2 => {
                    let (wl, wr) = self.wide.run(v, 0.45);
                    let (rl, rr) = self.room.run(v);
                    (wl + rl - v, wr + rr - v)
                }
                _ => (v, v),
            };
            self.out[i * 2] = soft_clip(a);
            self.out[i * 2 + 1] = soft_clip(b);
        }
        &self.out
    }
}

fn soft_clip(v: f32) -> f32 {
    if !v.is_finite() {
        0.0
    } else if v.abs() > 0.9 {
        v.signum() * (0.9 + (v.abs() - 0.9).tanh() * 0.1)
    } else {
        v
    }
}

// dev check: push a fake voice through the fx chain and see what comes out per profile
pub fn fx_selftest(profile: u8) -> (f32, f32, f32) {
    let old_p = PROFILE.load(Ordering::SeqCst);
    let old_ns = NS_ON.load(Ordering::SeqCst);
    PROFILE.store(profile, Ordering::SeqCst);
    NS_ON.store(false, Ordering::SeqCst);
    let mut fx = MicFx::new();
    let (mut pl, mut pr, mut diff, mut n) = (0f32, 0f32, 0f32, 0f32);
    let mut l = [0f32; FRAME];
    let r = [0f32; FRAME];
    let (mut seed, mut lp) = (12345u32, 0f32);
    for f in 0..200 {
        for (i, s) in l.iter_mut().enumerate() {
            let t = (f * FRAME + i) as f32 / RATE as f32;
            let burst = if (t * 4.0).fract() < 0.5 { 1.0 } else { 0.0 };
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (seed >> 9) as f32 / (1u32 << 23) as f32 * 2.0 - 1.0;
            lp += (noise - lp) * 0.3;
            *s = (lp * 0.6 + (t * 180.0 * std::f32::consts::TAU).sin() * 0.15) * burst;
        }
        let out = fx.process(&l, &r);
        if f > 20 {
            for c in out.chunks_exact(2) {
                pl += c[0] * c[0];
                pr += c[1] * c[1];
                n += 1.0;
                diff = diff.max((c[0] - c[1]).abs());
            }
        }
    }
    PROFILE.store(old_p, Ordering::SeqCst);
    NS_ON.store(old_ns, Ordering::SeqCst);
    ((pl / n).sqrt(), (pr / n).sqrt(), diff)
}
