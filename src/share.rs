use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SW_HIDE,
    ShowWindow,
};

pub fn start_indicator_hider() {
    thread::spawn(|| {
        loop {
            hide_share_bar();
            thread::sleep(Duration::from_millis(400));
        }
    });
}

fn our_webview_pids() -> HashSet<u32> {
    let me = std::process::id();
    let mut all: Vec<(u32, u32, String)> = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return HashSet::new();
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                let len = e.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                let name = String::from_utf16_lossy(&e.szExeFile[..len]).to_lowercase();
                all.push((e.th32ProcessID, e.th32ParentProcessID, name));
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    let mut ours: HashSet<u32> = HashSet::new();
    ours.insert(me);
    loop {
        let before = ours.len();
        for (pid, parent, _) in &all {
            if ours.contains(parent) {
                ours.insert(*pid);
            }
        }
        if ours.len() == before {
            break;
        }
    }
    all.into_iter()
        .filter(|(pid, _, name)| ours.contains(pid) && name == "msedgewebview2.exe")
        .map(|(pid, _, _)| pid)
        .collect()
}

fn hide_share_bar() {
    let pids = our_webview_pids();
    if pids.is_empty() {
        return;
    }
    let ptr = &pids as *const HashSet<u32> as LPARAM;
    unsafe {
        EnumWindows(Some(enum_proc), ptr);
    }
}

unsafe extern "system" fn enum_proc(h: HWND, lp: LPARAM) -> i32 {
    unsafe {
        let pids = &*(lp as *const HashSet<u32>);
        if IsWindowVisible(h) == 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if !pids.contains(&pid) {
            return 1;
        }
        let mut c = [0u16; 64];
        let k = GetClassNameW(h, c.as_mut_ptr(), c.len() as i32);
        if String::from_utf16_lossy(&c[..k as usize]) != "Chrome_WidgetWin_1" {
            return 1;
        }
        let mut t = [0u16; 256];
        let n = GetWindowTextW(h, t.as_mut_ptr(), t.len() as i32);
        let title = String::from_utf16_lossy(&t[..n as usize]).to_lowercase();
        // todo other languages? only tested de + en
        if title.contains(" teilt ") || title.contains(" is sharing ") {
            ShowWindow(h, SW_HIDE);
        }
    }
    1
}
