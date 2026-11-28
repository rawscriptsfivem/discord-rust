use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;

use serde_json::{Value, json};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

#[derive(Debug, Clone)]
pub enum RpcEvent {
    Activity {
        socket: u32,
        pid: u32,
        client_id: String,
        activity: Value,
    },
    Closed {
        socket: u32,
    },
}

type Sink = Arc<dyn Fn(RpcEvent) + Send + Sync>;

static SOCK_ID: AtomicU32 = AtomicU32::new(1);
static PIPE_NAME: OnceLock<String> = OnceLock::new();

#[allow(dead_code)]
pub fn pipe_name() -> Option<&'static str> {
    PIPE_NAME.get().map(|s| s.as_str())
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn new_pipe(name: &[u16], first: bool) -> HANDLE {
    let mut mode = PIPE_ACCESS_DUPLEX;
    if first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            std::ptr::null(),
        )
    }
}

pub fn start(sink: impl Fn(RpcEvent) + Send + Sync + 'static) {
    let sink: Sink = Arc::new(sink);
    thread::spawn(move || {
        let mut found = None;
        for i in 0..10 {
            let name = format!(r"\\.\pipe\discord-ipc-{i}");
            let w = wide(&name);
            let h = new_pipe(&w, true);
            if h != INVALID_HANDLE_VALUE {
                found = Some((name, w, h));
                break;
            }
        }
        let Some((name, w, mut h)) = found else {
            return;
        };
        let _ = PIPE_NAME.set(name);

        loop {
            let ok = unsafe { ConnectNamedPipe(h, std::ptr::null_mut()) } != 0
                || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
            if ok {
                let conn = h as usize;
                let sink = sink.clone();
                thread::spawn(move || handle_client(conn as HANDLE, sink));
            } else {
                unsafe { CloseHandle(h) };
            }
            h = new_pipe(&w, false);
            if h == INVALID_HANDLE_VALUE {
                thread::sleep(std::time::Duration::from_secs(1));
                h = new_pipe(&w, false);
                if h == INVALID_HANDLE_VALUE {
                    return;
                }
            }
        }
    });
}

fn read_exact(h: HANDLE, buf: &mut [u8]) -> bool {
    let mut off = 0;
    while off < buf.len() {
        let mut n = 0u32;
        let ok = unsafe {
            ReadFile(
                h,
                buf[off..].as_mut_ptr(),
                (buf.len() - off) as u32,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || n == 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

fn read_frame(h: HANDLE) -> Option<(u32, Value)> {
    let mut hdr = [0u8; 8];
    if !read_exact(h, &mut hdr) {
        return None;
    }
    let op = u32::from_le_bytes(hdr[0..4].try_into().ok()?);
    let len = u32::from_le_bytes(hdr[4..8].try_into().ok()?) as usize;
    if len > 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; len];
    if !read_exact(h, &mut body) {
        return None;
    }
    Some((op, serde_json::from_slice(&body).unwrap_or(Value::Null)))
}

fn write_frame(h: HANDLE, op: u32, v: &Value) -> bool {
    let body = v.to_string();
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&op.to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(body.as_bytes());
    let mut off = 0;
    while off < buf.len() {
        let mut n = 0u32;
        let ok = unsafe {
            WriteFile(
                h,
                buf[off..].as_ptr(),
                (buf.len() - off) as u32,
                &mut n,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return false;
        }
        off += n as usize;
    }
    true
}

fn handle_client(h: HANDLE, sink: Sink) {
    let socket = SOCK_ID.fetch_add(1, Ordering::SeqCst);
    let mut client_id = String::new();

    while let Some((op, msg)) = read_frame(h) {
        match op {
            0 => {
                client_id = msg["client_id"].as_str().unwrap_or_default().to_string();
                let ready = json!({
                    "cmd": "DISPATCH",
                    "evt": "READY",
                    "nonce": null,
                    "data": {
                        "v": 1,
                        "config": {
                            "cdn_host": "cdn.discordapp.com",
                            "api_endpoint": "//discord.com/api",
                            "environment": "production"
                        },
                        "user": {
                            // never hand out the real user, games dont need it
                            "id": "0",
                            "username": "discord-rust",
                            "discriminator": "0",
                            "global_name": "Discord Rust",
                            "avatar": null,
                            "bot": false,
                            "flags": 0
                        }
                    }
                });
                if !write_frame(h, 1, &ready) {
                    break;
                }
            }
            1 => {
                let cmd = msg["cmd"].as_str().unwrap_or_default().to_string();
                let nonce = msg["nonce"].clone();
                let reply = match cmd.as_str() {
                    "SET_ACTIVITY" => {
                        let activity = msg["args"]["activity"].clone();
                        let pid = msg["args"]["pid"].as_u64().unwrap_or(0) as u32;
                        sink(RpcEvent::Activity {
                            socket,
                            pid,
                            client_id: client_id.clone(),
                            activity: activity.clone(),
                        });
                        json!({ "cmd": cmd, "data": activity, "evt": null, "nonce": nonce })
                    }
                    "SUBSCRIBE" | "UNSUBSCRIBE" => {
                        json!({ "cmd": cmd, "data": { "evt": msg["evt"] }, "evt": null, "nonce": nonce })
                    }
                    _ => json!({ "cmd": cmd, "data": null, "evt": null, "nonce": nonce }),
                };
                if !write_frame(h, 1, &reply) {
                    break;
                }
            }
            2 => break,
            3 => {
                if !write_frame(h, 4, &msg) {
                    break;
                }
            }
            _ => {}
        }
    }

    sink(RpcEvent::Closed { socket });
    unsafe {
        DisconnectNamedPipe(h);
        CloseHandle(h);
    }
}
