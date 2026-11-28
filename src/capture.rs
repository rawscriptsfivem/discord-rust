use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::dxgi_duplication_api::{
    DxgiDuplicationApi, DxgiDuplicationFormat, Error as DupError,
};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

pub const SLOTS: u32 = 4;

#[derive(Debug)]
pub enum CapEvent {
    NeedBuffer { w: u32, h: u32 },
    Frame { generation: u32, slot: u32, ts: u64 },
    Ended,
}

pub struct OutBuf {
    pub ptr: usize,
    pub w: u32,
    pub h: u32,
    pub generation: u32,
    next: u32,
}

type Sink = Arc<dyn Fn(CapEvent) + Send + Sync>;

pub struct CapState {
    target: Mutex<Option<OutBuf>>,
    asked_for_buf: AtomicBool,
    stop: AtomicBool,
    sink: Sink,
    interval: Duration,
    started: Instant,
    last_sent: Mutex<Option<Instant>>,
    last_slot: Mutex<Option<(u32, u32)>>,
}

impl CapState {
    fn resend_last(&self) -> bool {
        let Some((generation, slot)) = *self.last_slot.lock().unwrap() else {
            return false;
        };
        let current = self.target.lock().unwrap().as_ref().map(|t| t.generation);
        if current != Some(generation) {
            return false;
        }
        let ts = self.started.elapsed().as_micros() as u64;
        (self.sink)(CapEvent::Frame {
            generation,
            slot,
            ts,
        });
        true
    }

    fn push_frame(&self, data: &[u8], w: u32, h: u32, force: bool) {
        // fix: 144hz screen gave like 48fps with the old check, pace with a due time instead
        if !force {
            let now = Instant::now();
            let mut due = self.last_sent.lock().unwrap();
            if let Some(d) = *due {
                if now + Duration::from_millis(3) < d {
                    return;
                }
                let next = d + self.interval;
                *due = Some(if next < now {
                    now + self.interval
                } else {
                    next
                });
            } else {
                *due = Some(now + self.interval);
            }
        }
        let size = (w * h * 4) as usize;
        if data.len() < size {
            return;
        }
        let mut guard = self.target.lock().unwrap();
        match guard.as_mut() {
            Some(t) if t.w == w && t.h == h => {
                let slot = t.next;
                t.next = (slot + 1) % SLOTS;
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        data.as_ptr(),
                        (t.ptr as *mut u8).add(slot as usize * size),
                        size,
                    );
                }
                let ts = self.started.elapsed().as_micros() as u64;
                *self.last_slot.lock().unwrap() = Some((t.generation, slot));
                (self.sink)(CapEvent::Frame {
                    generation: t.generation,
                    slot,
                    ts,
                });
            }
            _ => {
                if !self.asked_for_buf.swap(true, Ordering::SeqCst) {
                    (self.sink)(CapEvent::NeedBuffer { w, h });
                }
            }
        }
    }
}

pub struct Session {
    pub shared: Arc<CapState>,
    window: Option<CaptureControl<WinCap, Box<dyn std::error::Error + Send + Sync>>>,
    monitor: Option<thread::JoinHandle<()>>,
}

impl Session {
    pub fn set_target(&self, ptr: usize, w: u32, h: u32, generation: u32) {
        *self.shared.target.lock().unwrap() = Some(OutBuf {
            ptr,
            w,
            h,
            generation,
            next: 0,
        });
        self.shared.asked_for_buf.store(false, Ordering::SeqCst);
    }

    pub fn stop(mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        *self.shared.target.lock().unwrap() = None;
        if let Some(c) = self.window.take() {
            let _ = c.stop();
        }
        if let Some(h) = self.monitor.take() {
            let _ = h.join();
        }
    }
}

pub fn list_sources() -> Value {
    let me = std::process::id();
    let mut monitors = Vec::new();
    if let Ok(list) = Monitor::enumerate() {
        let primary = Monitor::primary()
            .ok()
            .map(|m| m.as_raw_hmonitor() as usize);
        for (i, m) in list.iter().enumerate() {
            let (w, h) = (m.width().unwrap_or(0), m.height().unwrap_or(0));
            monitors.push(json!({
                "id": m.as_raw_hmonitor() as usize,
                "name": format!("Bildschirm {}", i + 1),
                "detail": format!("{w} × {h} · {} Hz", m.refresh_rate().unwrap_or(60)),
                "primary": primary == Some(m.as_raw_hmonitor() as usize),
            }));
        }
    }
    let mut windows = Vec::new();
    if let Ok(list) = Window::enumerate() {
        for wnd in list {
            let Ok(title) = wnd.title() else { continue };
            if title.trim().is_empty() || !wnd.is_valid() {
                continue;
            }
            if wnd.process_id().ok() == Some(me) {
                continue;
            }
            let (w, h) = (wnd.width().unwrap_or(0), wnd.height().unwrap_or(0));
            if w < 120 || h < 80 {
                continue;
            }
            let app = wnd
                .process_name()
                .unwrap_or_default()
                .trim_end_matches(".exe")
                .to_string();
            if app.eq_ignore_ascii_case("msedgewebview2")
                || app.eq_ignore_ascii_case("discord-rust")
            {
                continue;
            }
            windows.push(json!({
                "id": wnd.as_raw_hwnd() as usize,
                "name": title,
                "detail": app,
            }));
        }
    }
    json!({ "monitors": monitors, "windows": windows })
}

pub fn start(
    kind: &str,
    id: usize,
    fps: u32,
    sink: impl Fn(CapEvent) + Send + Sync + 'static,
) -> Option<Session> {
    let shared = Arc::new(CapState {
        target: Mutex::new(None),
        asked_for_buf: AtomicBool::new(false),
        stop: AtomicBool::new(false),
        sink: Arc::new(sink),
        interval: Duration::from_micros(1_000_000 / fps.clamp(15, 60) as u64),
        started: Instant::now(),
        last_sent: Mutex::new(None),
        last_slot: Mutex::new(None),
    });
    match kind {
        "monitor" => {
            let s = shared.clone();
            let handle = thread::spawn(move || monitor_loop(id, s));
            Some(Session {
                shared,
                window: None,
                monitor: Some(handle),
            })
        }
        "window" => {
            let wnd = Window::from_raw_hwnd(id as *mut std::ffi::c_void);
            let make = |border| {
                Settings::new(
                    wnd,
                    CursorCaptureSettings::WithCursor,
                    border,
                    SecondaryWindowSettings::Default,
                    MinimumUpdateIntervalSettings::Default,
                    DirtyRegionSettings::Default,
                    ColorFormat::Bgra8,
                    shared.clone(),
                )
            };
            let control = WinCap::start_free_threaded(make(DrawBorderSettings::WithoutBorder))
                .or_else(|_| WinCap::start_free_threaded(make(DrawBorderSettings::Default)))
                .ok()?;
            Some(Session {
                shared,
                window: Some(control),
                monitor: None,
            })
        }
        _ => None,
    }
}

fn monitor_loop(id: usize, s: Arc<CapState>) {
    let monitor = Monitor::from_raw_hmonitor(id as *mut std::ffi::c_void);
    let Ok(mut dup) = DxgiDuplicationApi::new_options(monitor, &[DxgiDuplicationFormat::Bgra8])
    else {
        (s.sink)(CapEvent::Ended);
        return;
    };
    let mut buf: Vec<u8> = Vec::new();
    let mut last_frame = Instant::now();
    while !s.stop.load(Ordering::SeqCst) {
        let wait = s.interval.as_millis().max(1) as u32;
        match dup.acquire_next_frame(wait) {
            Ok(mut frame) => {
                let (w, h) = (frame.width(), frame.height());
                if let Ok(fb) = frame.buffer() {
                    let data = fb.as_nopadding_buffer(&mut buf);
                    s.push_frame(data, w, h, false);
                    last_frame = Instant::now();
                }
            }
            // nothing changed on screen, resend old frame so the stream doesnt freeze for viewers
            Err(DupError::Timeout) => {
                if last_frame.elapsed() >= Duration::from_millis(250) && s.resend_last() {
                    last_frame = Instant::now();
                }
            }
            Err(DupError::AccessLost) => {
                match dup.recreate_options(&[DxgiDuplicationFormat::Bgra8]) {
                    Ok(d) => dup = d,
                    Err(_) => {
                        thread::sleep(Duration::from_millis(200));
                        match DxgiDuplicationApi::new_options(
                            monitor,
                            &[DxgiDuplicationFormat::Bgra8],
                        ) {
                            Ok(d) => dup = d,
                            Err(_) => break,
                        }
                    }
                }
            }
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
    if !s.stop.load(Ordering::SeqCst) {
        (s.sink)(CapEvent::Ended);
    }
}

pub struct WinCap {
    shared: Arc<CapState>,
    buf: Vec<u8>,
}

impl GraphicsCaptureApiHandler for WinCap {
    type Flags = Arc<CapState>;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            shared: ctx.flags,
            buf: Vec::new(),
        })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        if self.shared.stop.load(Ordering::SeqCst) {
            control.stop();
            return Ok(());
        }
        let (w, h) = (frame.width(), frame.height());
        let fb = frame.buffer()?;
        let data = fb.as_nopadding_buffer(&mut self.buf);
        self.shared.push_frame(data, w, h, false);
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        (self.shared.sink)(CapEvent::Ended);
        Ok(())
    }
}
