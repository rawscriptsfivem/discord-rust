#![windows_subsystem = "windows"]

mod capture;
mod games;
mod ptt;
mod rpc;
mod share;

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, ICoreWebView2_17, ICoreWebView2Environment12,
    ICoreWebView2SharedBuffer,
};
use windows_core::{HSTRING, Interface};
use wry::WebViewExtWindows;

use tao::{
    dpi::LogicalSize,
    event::{Event, StartCause, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::IconExtWindows,
    window::{Icon as WindowIcon, Window, WindowBuilder},
};
use tray_icon::{
    Icon as TrayIconImage, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

use ptt::{HookEvent, Settings};

const APP_NAME: &str = "Discord Rust";
const START_URL: &str = "https://discord.com/app";
const ICON_RES: u16 = 1;

const INTERNAL_HOSTS: &[&str] = &[
    "discord.com",
    "discordapp.com",
    "discord.gg",
    "discord.new",
    "discordapp.net",
    "discord.media",
    "hcaptcha.com",
    "js.stripe.com",
    "checkout.stripe.com",
];

const BROWSER_ARGS: &str = concat!(
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion,IntensiveWakeUpThrottling",
    " --disable-background-timer-throttling",
    " --disable-renderer-backgrounding",
    " --disable-backgrounding-occluded-windows",
    " --enable-gpu-rasterization",
    " --enable-zero-copy",
    " --ignore-gpu-blocklist",
    " --autoplay-policy=no-user-gesture-required",
);

const INIT_SCRIPT: &str = concat!(
    include_str!("../assets/inject.js"),
    "\n",
    include_str!("../assets/screenshare.js"),
    "\n",
    include_str!("../assets/presence.js"),
);

#[derive(Debug)]
enum UserEvent {
    Tray(TrayIconEvent),
    Menu(MenuEvent),
    Hook(HookEvent),
    Rpc(rpc::RpcEvent),
    Procs(Vec<(u32, String)>),
    Unread(u32),
    PageReady,
    Cap(capture::CapEvent),
    ShareList,
    ShareStart(String),
    ShareStop,
}

fn main() {
    if !acquire_single_instance() {
        focus_existing_window();
        return;
    }

    let mut settings = Settings::load();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();

    let proxy = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = proxy.send_event(UserEvent::Tray(e));
    }));
    let proxy = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = proxy.send_event(UserEvent::Menu(e));
    })));

    let proxy = event_loop.create_proxy();
    share::start_indicator_hider();

    ptt::install(move |e| {
        let _ = proxy.send_event(UserEvent::Hook(e));
    });
    ptt::set_key(settings.ptt_key);
    ptt::set_enabled(settings.ptt_enabled);

    let proxy = event_loop.create_proxy();
    rpc::start(move |e| {
        let _ = proxy.send_event(UserEvent::Rpc(e));
    });
    let proxy = event_loop.create_proxy();
    games::set_enabled(settings.rpc_enabled);
    games::start(move |p| {
        let _ = proxy.send_event(UserEvent::Procs(p));
    });

    let window = WindowBuilder::new()
        .with_title(APP_NAME)
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(940.0, 500.0))
        .with_window_icon(WindowIcon::from_resource(ICON_RES, None).ok())
        .build(&event_loop)
        .expect("Fenster konnte nicht erstellt werden");

    let mut web_context = WebContext::new(Some(app_dir().join("WebView")));
    let proxy = event_loop.create_proxy();
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(START_URL)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_background_color((49, 51, 56, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_initialization_script(INIT_SCRIPT)
        .with_ipc_handler(move |req| {
            let body = req.body();
            if body == "ready" {
                let _ = proxy.send_event(UserEvent::PageReady);
            } else if body == "share:list" {
                let _ = proxy.send_event(UserEvent::ShareList);
            } else if body == "share:stop" {
                let _ = proxy.send_event(UserEvent::ShareStop);
            } else if let Some(j) = body.strip_prefix("share:start:") {
                let _ = proxy.send_event(UserEvent::ShareStart(j.to_string()));
            } else if let Some(line) = body.strip_prefix("log:") {
                write_log(line);
            } else if let Some(n) = body.strip_prefix("unread:") {
                if let Ok(n) = n.parse::<u32>() {
                    let _ = proxy.send_event(UserEvent::Unread(n));
                }
            }
        })
        .with_navigation_handler(|url| {
            if is_internal(&url) {
                true
            } else {
                let _ = open::that_detached(&url);
                false
            }
        })
        .with_new_window_req_handler(|url, _features| {
            if is_internal(&url) && url.contains("/oauth2/") {
                return wry::NewWindowResponse::Allow;
            }
            let _ = open::that_detached(&url);
            wry::NewWindowResponse::Deny
        })
        .build(&window)
        .expect("WebView2 konnte nicht gestartet werden – ist die WebView2 Runtime installiert?");

    let item_show = MenuItem::new("Discord Rust öffnen", true, None);
    let item_ptt = CheckMenuItem::new(
        "Push-to-Talk (global)",
        settings.ptt_key != 0,
        settings.ptt_enabled,
        None,
    );
    let item_key = MenuItem::new(settings.key_label(), true, None);
    let item_rpc = CheckMenuItem::new(
        "Spielerkennung && Rich Presence",
        true,
        settings.rpc_enabled,
        None,
    );
    let item_reload = MenuItem::new("Neu laden", true, None);
    let item_quit = MenuItem::new("Beenden", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &item_show,
        &PredefinedMenuItem::separator(),
        &item_ptt,
        &item_key,
        &item_rpc,
        &PredefinedMenuItem::separator(),
        &item_reload,
        &item_quit,
    ]);

    let mut tray: Option<TrayIcon> = None;
    let mut rpc_state: HashMap<u32, String> = HashMap::new();
    let mut last_procs: String = String::from("[]");
    let mut share_session: Option<capture::Session> = None;
    let mut share_buffer: Option<ICoreWebView2SharedBuffer> = None;
    let mut share_generation: u32 = 0;
    let cap_proxy = event_loop.create_proxy();

    event_loop.run(move |event, _target, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::NewEvents(StartCause::Init) => {
                let icon = TrayIconImage::from_resource(ICON_RES, Some((32, 32))).ok();
                let mut b = TrayIconBuilder::new()
                    .with_tooltip(APP_NAME)
                    .with_menu(Box::new(menu.clone()))
                    .with_menu_on_left_click(false);
                if let Some(icon) = icon {
                    b = b.with_icon(icon);
                }
                tray = b.build().ok();
            }

            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                window.set_visible(false);
            }

            Event::UserEvent(UserEvent::Tray(TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }))
            | Event::UserEvent(UserEvent::Tray(TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            })) => show_window(&window),

            Event::UserEvent(UserEvent::Menu(e)) => {
                if e.id == *item_show.id() {
                    show_window(&window);
                } else if e.id == *item_ptt.id() {
                    settings.ptt_enabled = item_ptt.is_checked() && settings.ptt_key != 0;
                    item_ptt.set_checked(settings.ptt_enabled);
                    settings.save();
                    ptt::set_enabled(settings.ptt_enabled);
                    push_mode(&webview, &settings);
                } else if e.id == *item_key.id() {
                    ptt::start_capture();
                    show_window(&window);
                    let _ = webview.evaluate_script("window.__dcr&&window.__dcr.capture(true)");
                } else if e.id == *item_rpc.id() {
                    settings.rpc_enabled = item_rpc.is_checked();
                    settings.save();
                    games::set_enabled(settings.rpc_enabled);
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.setPresenceEnabled&&window.__dcr.setPresenceEnabled({})",
                        settings.rpc_enabled
                    ));
                    if settings.rpc_enabled {
                        resend_presence(&webview, &rpc_state, &last_procs);
                    }
                } else if e.id == *item_reload.id() {
                    let _ = webview.reload();
                } else if e.id == *item_quit.id() {
                    tray.take();
                    *control_flow = ControlFlow::Exit;
                }
            }

            Event::UserEvent(UserEvent::Hook(HookEvent::Ptt(down))) => {
                let _ = webview.evaluate_script(&format!(
                    "window.__dcr&&window.__dcr.ptt({down})"
                ));
            }

            Event::UserEvent(UserEvent::Hook(HookEvent::Captured(result))) => {
                let _ = webview.evaluate_script("window.__dcr&&window.__dcr.capture(false)");
                if let Some((vk, name)) = result {
                    settings.ptt_key = vk;
                    settings.ptt_key_name = name;
                    settings.ptt_enabled = true;
                    settings.save();
                    ptt::set_key(vk);
                    ptt::set_enabled(true);
                    item_key.set_text(settings.key_label());
                    item_ptt.set_enabled(true);
                    item_ptt.set_checked(true);
                    push_mode(&webview, &settings);
                }
            }

            Event::UserEvent(UserEvent::Rpc(ev)) => {
                let payload = match ev {
                    rpc::RpcEvent::Activity { socket, pid, client_id, activity } => {
                        let p = serde_json::json!({
                            "socket": socket, "pid": pid,
                            "client_id": client_id, "activity": activity
                        })
                        .to_string();
                        if activity.is_null() {
                            rpc_state.remove(&socket);
                        } else {
                            rpc_state.insert(socket, p.clone());
                        }
                        p
                    }
                    rpc::RpcEvent::Closed { socket } => {
                        rpc_state.remove(&socket);
                        serde_json::json!({ "socket": socket, "closed": true }).to_string()
                    }
                };
                if settings.rpc_enabled {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.rpc&&window.__dcr.rpc({payload})"
                    ));
                }
            }

            Event::UserEvent(UserEvent::Procs(procs)) => {
                last_procs = serde_json::to_string(&procs).unwrap_or_else(|_| "[]".into());
                if settings.rpc_enabled {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.procs&&window.__dcr.procs({last_procs})"
                    ));
                }
            }

            Event::UserEvent(UserEvent::ShareList) => {
                let list = capture::list_sources();
                let _ = webview.evaluate_script(&format!(
                    "window.__dcr&&window.__dcr.shareList&&window.__dcr.shareList({list})"
                ));
            }

            Event::UserEvent(UserEvent::ShareStart(j)) => {
                if let Some(s) = share_session.take() {
                    s.stop();
                }
                close_buffer(&mut share_buffer);
                let v: serde_json::Value = serde_json::from_str(&j).unwrap_or_default();
                let kind = v["kind"].as_str().unwrap_or("monitor").to_string();
                let id = v["id"].as_u64().unwrap_or(0) as usize;
                let fps = v["fps"].as_u64().unwrap_or(60) as u32;
                let p = cap_proxy.clone();
                share_session = capture::start(&kind, id, fps, move |e| {
                    let _ = p.send_event(UserEvent::Cap(e));
                });
                write_log(&format!("native-start kind={kind} fps={fps} ok={}", share_session.is_some()));
                if share_session.is_none() {
                    let _ = webview.evaluate_script("window.__dcr&&window.__dcr.shareEnded&&window.__dcr.shareEnded()");
                }
            }

            Event::UserEvent(UserEvent::ShareStop) => {
                if let Some(s) = share_session.take() {
                    s.stop();
                }
                close_buffer(&mut share_buffer);
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::NeedBuffer { w, h })) => {
                if let Some(s) = &share_session {
                    close_buffer(&mut share_buffer);
                    share_generation += 1;
                    match create_shared_buffer(&webview, w, h, share_generation) {
                        Some((buf, ptr)) => {
                            s.set_target(ptr, w, h, share_generation);
                            share_buffer = Some(buf);
                        }
                        None => write_log(&format!("buffer-failed {w}x{h}")),
                    }
                }
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::Frame { generation, slot, ts })) => {
                if share_session.is_some() {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.frame&&window.__dcr.frame({generation},{slot},{ts})"
                    ));
                }
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::Ended)) => {
                if let Some(s) = share_session.take() {
                    s.stop();
                }
                close_buffer(&mut share_buffer);
                let _ = webview.evaluate_script("window.__dcr&&window.__dcr.shareEnded&&window.__dcr.shareEnded()");
            }

            Event::UserEvent(UserEvent::PageReady) => {
                push_mode(&webview, &settings);
                if settings.rpc_enabled {
                    resend_presence(&webview, &rpc_state, &last_procs);
                }
            }

            Event::UserEvent(UserEvent::Unread(n)) => {
                if let Some(t) = &tray {
                    let tip = if n > 0 {
                        format!("{APP_NAME} – {n} ungelesen")
                    } else {
                        APP_NAME.to_string()
                    };
                    let _ = t.set_tooltip(Some(tip));
                }
                if n > 0 && !window.is_focused() {
                    window.request_user_attention(Some(
                        tao::window::UserAttentionType::Informational,
                    ));
                }
            }

            _ => {}
        }
    });
}

fn push_mode(webview: &WebView, s: &Settings) {
    let key = s.ptt_key_name.replace('\\', "\\\\").replace('\'', "\\'");
    let _ = webview.evaluate_script(&format!(
        "window.__dcr&&window.__dcr.setMode({}, '{}')",
        s.ptt_enabled, key
    ));
}

fn resend_presence(webview: &WebView, rpc_state: &HashMap<u32, String>, procs: &str) {
    for p in rpc_state.values() {
        let _ = webview.evaluate_script(&format!(
            "window.__dcr&&window.__dcr.rpc&&window.__dcr.rpc({p})"
        ));
    }
    let _ = webview.evaluate_script(&format!(
        "window.__dcr&&window.__dcr.procs&&window.__dcr.procs({procs})"
    ));
}

fn create_shared_buffer(
    webview: &WebView,
    w: u32,
    h: u32,
    generation: u32,
) -> Option<(ICoreWebView2SharedBuffer, usize)> {
    unsafe {
        let env: ICoreWebView2Environment12 = webview.environment().cast().ok()?;
        let size = w as u64 * h as u64 * 4 * capture::SLOTS as u64;
        let buf = env.CreateSharedBuffer(size).ok()?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        buf.Buffer(&mut ptr).ok()?;
        if ptr.is_null() {
            return None;
        }
        let core: ICoreWebView2_17 = webview.webview().cast().ok()?;
        let meta = HSTRING::from(
            serde_json::json!({ "generation": generation, "w": w, "h": h, "slots": capture::SLOTS })
                .to_string(),
        );
        core.PostSharedBufferToScript(&buf, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, &meta)
            .ok()?;
        Some((buf, ptr as usize))
    }
}

fn close_buffer(buf: &mut Option<ICoreWebView2SharedBuffer>) {
    if let Some(b) = buf.take() {
        unsafe {
            let _ = b.Close();
        }
    }
}

fn write_log(line: &str) {
    let path = app_dir().join("stream.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "{t} {line}");
    }
}

fn show_window(window: &Window) {
    window.set_visible(true);
    window.set_minimized(false);
    window.set_focus();
}

fn is_internal(url: &str) -> bool {
    if url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:") {
        return true;
    }
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .map(|h| h.split(':').next().unwrap_or(h).to_ascii_lowercase())
        .unwrap_or_default();
    INTERNAL_HOSTS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("DiscordRust");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn acquire_single_instance() -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide("Local\\DiscordRust.SingleInstance");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        !(h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
    }
}

fn focus_existing_window() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };
    let title = wide(APP_NAME);
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if !hwnd.is_null() {
            ShowWindow(hwnd, SW_SHOW);
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
    }
}
