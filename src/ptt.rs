use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, MSLLHOOKSTRUCT, SetWindowsHookExW,
    WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
};

const VK_MBUTTON: u32 = 0x04;
const VK_XBUTTON1: u32 = 0x05;
const VK_XBUTTON2: u32 = 0x06;
const VK_ESCAPE: u32 = 0x1B;

#[derive(Debug, Clone)]
pub enum HookEvent {
    Ptt(bool),
    Captured(Option<(u32, String)>),
}

static SINK: OnceLock<Box<dyn Fn(HookEvent) + Send + Sync>> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static CAPTURE: AtomicBool = AtomicBool::new(false);
static PRESSED: AtomicBool = AtomicBool::new(false);
static KEY: AtomicU32 = AtomicU32::new(0);

fn fire(e: HookEvent) {
    if let Some(s) = SINK.get() {
        s(e);
    }
}

pub fn install(sink: impl Fn(HookEvent) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
    unsafe {
        let hmod = GetModuleHandleW(std::ptr::null());
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), hmod, 0);
        SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), hmod, 0);
    }
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
    if !on && PRESSED.swap(false, Ordering::SeqCst) {
        fire(HookEvent::Ptt(false));
    }
}

pub fn mic_open() -> bool {
    !ENABLED.load(Ordering::Relaxed) || PRESSED.load(Ordering::Relaxed)
}

pub fn set_key(vk: u32) {
    KEY.store(vk, Ordering::SeqCst);
}

pub fn start_capture() {
    CAPTURE.store(true, Ordering::SeqCst);
}

fn on_key(vk: u32, down: bool, name: impl FnOnce() -> String) -> bool {
    if CAPTURE.load(Ordering::SeqCst) {
        if down {
            CAPTURE.store(false, Ordering::SeqCst);
            if vk == VK_ESCAPE {
                fire(HookEvent::Captured(None));
            } else {
                fire(HookEvent::Captured(Some((vk, name()))));
            }
        }
        return true;
    }
    if !ENABLED.load(Ordering::SeqCst) || vk != KEY.load(Ordering::SeqCst) || vk == 0 {
        return false;
    }
    if PRESSED.swap(down, Ordering::SeqCst) != down {
        fire(HookEvent::Ptt(down));
    }
    false
}

unsafe extern "system" fn kb_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let msg = wparam as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
        if down || up {
            let ext = k.flags & LLKHF_EXTENDED != 0;
            if on_key(k.vkCode, down, || key_name(k.vkCode, k.scanCode, ext)) {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        let msg = wparam as u32;
        let (vk, down) = match msg {
            WM_MBUTTONDOWN => (VK_MBUTTON, true),
            WM_MBUTTONUP => (VK_MBUTTON, false),
            WM_XBUTTONDOWN | WM_XBUTTONUP => {
                let vk = if (m.mouseData >> 16) & 0xFFFF == 1 {
                    VK_XBUTTON1
                } else {
                    VK_XBUTTON2
                };
                (vk, msg == WM_XBUTTONDOWN)
            }
            _ => (0, false),
        };
        if vk != 0 && on_key(vk, down, || key_name(vk, 0, false)) {
            return 1;
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub fn key_name(vk: u32, scan: u32, extended: bool) -> String {
    match vk {
        VK_MBUTTON => return "Mausrad-Klick".into(),
        VK_XBUTTON1 => return "Maus 4".into(),
        VK_XBUTTON2 => return "Maus 5".into(),
        _ => {}
    }
    let mut buf = [0u16; 64];
    let lp = ((scan << 16) | if extended { 1 << 24 } else { 0 }) as i32;
    let n = unsafe { GetKeyNameTextW(lp, buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        format!("Taste 0x{vk:02X}")
    }
}

#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub ptt_enabled: bool,
    pub ptt_key: u32,
    pub ptt_key_name: String,
    pub rpc_enabled: bool,
    pub voice_native: bool,
    pub noise_suppression: bool,
    pub vencord_enabled: bool,
    pub voice_profile: u8,
}

fn settings_path() -> PathBuf {
    crate::app_dir().join("settings.txt")
}

impl Settings {
    pub fn load() -> Self {
        let mut s = Settings {
            rpc_enabled: true,
            voice_native: true,
            noise_suppression: true,
            vencord_enabled: true,
            ..Default::default()
        };
        if let Ok(text) = std::fs::read_to_string(settings_path()) {
            for line in text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    match k.trim() {
                        "ptt_enabled" => s.ptt_enabled = v.trim() == "1",
                        "ptt_key" => s.ptt_key = v.trim().parse().unwrap_or(0),
                        "ptt_key_name" => s.ptt_key_name = v.trim().to_string(),
                        "rpc_enabled" => s.rpc_enabled = v.trim() == "1",
                        "voice_native" => s.voice_native = v.trim() == "1",
                        "noise_suppression" => s.noise_suppression = v.trim() == "1",
                        "vencord_enabled" => s.vencord_enabled = v.trim() == "1",
                        "voice_profile" => s.voice_profile = v.trim().parse().unwrap_or(0),
                        _ => {}
                    }
                }
            }
        }
        if s.ptt_key == 0 {
            s.ptt_enabled = false;
        }
        s
    }

    pub fn save(&self) {
        let text = format!(
            "ptt_enabled={}\nptt_key={}\nptt_key_name={}\nrpc_enabled={}\nvoice_native={}\nnoise_suppression={}\nvencord_enabled={}\nvoice_profile={}\n",
            self.ptt_enabled as u8,
            self.ptt_key,
            self.ptt_key_name,
            self.rpc_enabled as u8,
            self.voice_native as u8,
            self.noise_suppression as u8,
            self.vencord_enabled as u8,
            self.voice_profile
        );
        let _ = std::fs::write(settings_path(), text);
    }

    pub fn key_label(&self) -> String {
        if self.ptt_key == 0 {
            "PTT-Taste festlegen…".into()
        } else {
            format!("PTT-Taste: {} (ändern…)", self.ptt_key_name)
        }
    }
}
