#![windows_subsystem = "windows"]

mod audio;
mod capture;
mod devtest;
mod games;
mod ptt;
mod rpc;
mod security;
mod share;
mod vencord;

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

const OK_HOSTS: &[&str] = &[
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
    "--disable-features=msWebOOUI,msPdfOOUI,CalculateNativeWinOcclusion,IntensiveWakeUpThrottling",
    " --disable-background-timer-throttling",
    " --disable-renderer-backgrounding",
    " --disable-backgrounding-occluded-windows",
    " --enable-gpu-rasterization",
    " --enable-zero-copy",
    " --ignore-gpu-blocklist",
    " --autoplay-policy=no-user-gesture-required",
);

const INIT_SCRIPT: &str = concat!(
    include_str!("../assets/privacy.js"),
    "\n",
    include_str!("../assets/inject.js"),
    "\n",
    include_str!("../assets/voice.js"),
    "\n",
    include_str!("../assets/screenshare.js"),
    "\n",
    include_str!("../assets/presence.js"),
    "\n",
    include_str!("../assets/hide-no-access.js"),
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
    AudioStart(audio::Kind, String),
    AudioStop(audio::Kind),
    Audio(audio::AudioEvent),
    VoiceProfile(u8),
    VoiceNs(bool),
}

struct AudioRunning {
    session: audio::AudioSession,
    buffer: ICoreWebView2SharedBuffer,
}

fn main() {
    if let Some(cmd) = std::env::args().nth(1).filter(|a| a.starts_with("--dev")) {
        devtest::run(&cmd);
        return;
    }
    if !acquire_single_instance() {
        focus_existing_window();
        return;
    }

    let mut settings = Settings::load();
    if settings.vencord_enabled {
        if let Err(e) = vencord::ensure(false) {
            log_line(&format!("vencord-ensure: {e}"));
        }
    }
    let vencord_script = if settings.vencord_enabled {
        vencord::init_script()
    } else {
        None
    };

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
    audio::set_noise_suppression(settings.noise_suppression);
    audio::set_profile(settings.voice_profile);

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
    let mut webview_builder = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(START_URL)
        .with_additional_browser_args(BROWSER_ARGS)
        .with_background_color((49, 51, 56, 255))
        .with_devtools(cfg!(debug_assertions))
        .with_browser_accelerator_keys(cfg!(debug_assertions));
    if let Some(script) = vencord_script {
        webview_builder = webview_builder.with_initialization_script(script);
    }
    let webview = webview_builder
        .with_initialization_script(INIT_SCRIPT)
        .with_ipc_handler(move |req| {
            // only discord.com is allowed to talk to us, embeds/iframes get ignored
            if !security::ipc_allowed(&req.uri().to_string()) {
                return;
            }
            let body = req.body();
            if let Some(p) = body.strip_prefix("voice:profile:") {
                let _ = proxy.send_event(UserEvent::VoiceProfile(audio::profile_from(p)));
            } else if let Some(v) = body.strip_prefix("voice:ns:") {
                let _ = proxy.send_event(UserEvent::VoiceNs(v == "1"));
            } else if let Some(rest) = body.strip_prefix("audio:start:") {
                let (kind, device) = rest.split_once(':').unwrap_or((rest, ""));
                let kind = if kind == "sys" {
                    audio::Kind::System
                } else {
                    audio::Kind::Mic
                };
                let _ = proxy.send_event(UserEvent::AudioStart(kind, device.to_string()));
            } else if let Some(kind) = body.strip_prefix("audio:stop:") {
                let kind = if kind == "sys" {
                    audio::Kind::System
                } else {
                    audio::Kind::Mic
                };
                let _ = proxy.send_event(UserEvent::AudioStop(kind));
            } else if body == "ready" {
                let _ = proxy.send_event(UserEvent::PageReady);
            } else if body == "share:list" {
                let _ = proxy.send_event(UserEvent::ShareList);
            } else if body == "share:stop" {
                let _ = proxy.send_event(UserEvent::ShareStop);
            } else if let Some(j) = body.strip_prefix("share:start:") {
                let _ = proxy.send_event(UserEvent::ShareStart(j.to_string()));
            } else if let Some(line) = body.strip_prefix("log:") {
                log_line(line);
            } else if let Some(n) = body.strip_prefix("unread:") {
                if let Ok(n) = n.parse::<u32>() {
                    let _ = proxy.send_event(UserEvent::Unread(n));
                }
            }
        })
        .with_navigation_handler(|url| {
            if is_discord_url(&url) {
                true
            } else {
                let _ = open::that_detached(&url);
                false
            }
        })
        .with_new_window_req_handler(|url, _features| {
            // OAuth + Vencord QuickCSS (about:blank Monaco popup)
            if url.starts_with("about:blank") || (is_discord_url(&url) && url.contains("/oauth2/"))
            {
                return wry::NewWindowResponse::Allow;
            }
            let _ = open::that_detached(&url);
            wry::NewWindowResponse::Deny
        })
        .build(&window)
        .expect("WebView2 konnte nicht gestartet werden – ist die WebView2 Runtime installiert?");
    security::harden_webview(&webview);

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
    let item_voice = CheckMenuItem::new("Voice-Engine (Rust)", true, settings.voice_native, None);
    let item_ns = CheckMenuItem::new(
        "KI-Rauschunterdrückung",
        settings.voice_native,
        settings.noise_suppression,
        None,
    );
    let item_vencord = CheckMenuItem::new("Vencord", true, settings.vencord_enabled, None);
    let item_vencord_update =
        MenuItem::new("Vencord aktualisieren", settings.vencord_enabled, None);
    let item_reload = MenuItem::new("Neu laden", true, None);
    let item_quit = MenuItem::new("Beenden", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[
        &item_show,
        &PredefinedMenuItem::separator(),
        &item_voice,
        &item_ns,
        &PredefinedMenuItem::separator(),
        &item_ptt,
        &item_key,
        &item_rpc,
        &PredefinedMenuItem::separator(),
        &item_vencord,
        &item_vencord_update,
        &PredefinedMenuItem::separator(),
        &item_reload,
        &item_quit,
    ]);

    let mut tray: Option<TrayIcon> = None;
    let mut rpc_acts: HashMap<u32, String> = HashMap::new();
    let mut procs_json: String = String::from("[]");
    let mut cap_sess: Option<capture::Session> = None;
    let mut cap_buf: Option<ICoreWebView2SharedBuffer> = None;
    let mut cap_gen: u32 = 0;
    let cap_px = event_loop.create_proxy();
    let mut audios: HashMap<&'static str, AudioRunning> = HashMap::new();
    let mut audio_gen: u32 = 0;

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
                    send_ptt_mode(&webview, &settings);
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
                        resend_rpc_stuff(&webview, &rpc_acts, &procs_json);
                    }
                } else if e.id == *item_voice.id() {
                    settings.voice_native = item_voice.is_checked();
                    settings.save();
                    item_ns.set_enabled(settings.voice_native);
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.setVoiceNative&&window.__dcr.setVoiceNative({})",
                        settings.voice_native
                    ));
                } else if e.id == *item_ns.id() {
                    settings.noise_suppression = item_ns.is_checked();
                    settings.save();
                    audio::set_noise_suppression(settings.noise_suppression);
                    send_voice_profile(&webview, &settings);
                } else if e.id == *item_vencord.id() {
                    settings.vencord_enabled = item_vencord.is_checked();
                    settings.save();
                    item_vencord_update.set_enabled(settings.vencord_enabled);
                    // Init-Scripts werden nur beim Start registriert – Neustart nötig.
                    log_line(if settings.vencord_enabled {
                        "vencord: enabled – bitte App neu starten"
                    } else {
                        "vencord: disabled – bitte App neu starten"
                    });
                } else if e.id == *item_vencord_update.id() {
                    match vencord::ensure(true) {
                        Ok(()) => {
                            log_line("vencord: updated – bitte App neu starten");
                            item_vencord_update.set_text("Vencord aktualisiert (Neustart)");
                        }
                        Err(err) => {
                            log_line(&format!("vencord-update: {err}"));
                            item_vencord_update.set_text("Vencord-Update fehlgeschlagen");
                        }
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
                    send_ptt_mode(&webview, &settings);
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
                            rpc_acts.remove(&socket);
                        } else {
                            rpc_acts.insert(socket, p.clone());
                        }
                        p
                    }
                    rpc::RpcEvent::Closed { socket } => {
                        rpc_acts.remove(&socket);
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
                procs_json = serde_json::to_string(&procs).unwrap_or_else(|_| "[]".into());
                if settings.rpc_enabled {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.procs&&window.__dcr.procs({procs_json})"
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
                if let Some(s) = cap_sess.take() {
                    s.stop();
                }
                close_buf(&mut cap_buf);
                let v: serde_json::Value = serde_json::from_str(&j).unwrap_or_default();
                let kind = v["kind"].as_str().unwrap_or("monitor").to_string();
                let id = v["id"].as_u64().unwrap_or(0) as usize;
                let fps = v["fps"].as_u64().unwrap_or(60) as u32;
                let p = cap_px.clone();
                cap_sess = capture::start(&kind, id, fps, move |e| {
                    let _ = p.send_event(UserEvent::Cap(e));
                });
                log_line(&format!("native-start kind={kind} fps={fps} ok={}", cap_sess.is_some()));
                if cap_sess.is_none() {
                    let _ = webview.evaluate_script("window.__dcr&&window.__dcr.shareEnded&&window.__dcr.shareEnded()");
                }
            }

            Event::UserEvent(UserEvent::ShareStop) => {
                if let Some(s) = cap_sess.take() {
                    s.stop();
                }
                close_buf(&mut cap_buf);
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::NeedBuffer { w, h })) => {
                if let Some(s) = &cap_sess {
                    close_buf(&mut cap_buf);
                    cap_gen += 1;
                    let size = w as u64 * h as u64 * 4 * capture::SLOTS as u64;
                    let meta = serde_json::json!({ "generation": cap_gen, "w": w, "h": h, "slots": capture::SLOTS });
                    match send_buf_to_page(&webview, size, meta) {
                        Some((buf, ptr)) => {
                            s.set_target(ptr, w, h, cap_gen);
                            cap_buf = Some(buf);
                        }
                        None => log_line(&format!("buffer-failed {w}x{h}")),
                    }
                }
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::Frame { generation, slot, ts })) => {
                if cap_sess.is_some() {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.frame&&window.__dcr.frame({generation},{slot},{ts})"
                    ));
                }
            }

            Event::UserEvent(UserEvent::Cap(capture::CapEvent::Ended)) => {
                if let Some(s) = cap_sess.take() {
                    s.stop();
                }
                close_buf(&mut cap_buf);
                let _ = webview.evaluate_script("window.__dcr&&window.__dcr.shareEnded&&window.__dcr.shareEnded()");
            }

            Event::UserEvent(UserEvent::AudioStart(kind, device)) => {
                kill_audio(&mut audios, kind);
                audio_gen += 1;
                let ch = kind.channels();
                let bytes = audio::slot_bytes(ch);
                let meta = serde_json::json!({
                    "type": "audio", "kind": kind.name(), "generation": audio_gen,
                    "slotBytes": bytes, "channels": ch, "frames": audio::CHUNK, "rate": audio::RATE
                });
                match send_buf_to_page(&webview, (bytes * audio::SLOTS) as u64, meta) {
                    Some((buffer, ptr)) => {
                        let p = cap_px.clone();
                        let session = audio::start(kind, ptr, audio_gen, device, move |e| {
                            let _ = p.send_event(UserEvent::Audio(e));
                        });
                        audios.insert(kind.name(), AudioRunning { session, buffer });
                        log_line(&format!("audio-start {}", kind.name()));
                    }
                    None => {
                        log_line("audio-buffer-failed");
                        let _ = webview.evaluate_script(&format!(
                            "window.__dcr&&window.__dcr.audioEnded&&window.__dcr.audioEnded('{}')",
                            kind.name()
                        ));
                    }
                }
            }

            Event::UserEvent(UserEvent::AudioStop(kind)) => kill_audio(&mut audios, kind),

            Event::UserEvent(UserEvent::Audio(audio::AudioEvent::Chunk { kind, generation, slot, ts })) => {
                if generation == audio_gen || audios.contains_key(kind.name()) {
                    let _ = webview.evaluate_script(&format!(
                        "window.__dcr&&window.__dcr.audio&&window.__dcr.audio('{}',{generation},{slot},{ts})",
                        kind.name()
                    ));
                }
            }

            Event::UserEvent(UserEvent::Audio(audio::AudioEvent::Ended { kind })) => {
                kill_audio(&mut audios, kind);
                let _ = webview.evaluate_script(&format!(
                    "window.__dcr&&window.__dcr.audioEnded&&window.__dcr.audioEnded('{}')",
                    kind.name()
                ));
            }

            Event::UserEvent(UserEvent::PageReady) => {
                send_ptt_mode(&webview, &settings);
                let _ = webview.evaluate_script(&format!(
                    "window.__dcr&&window.__dcr.setVoiceNative&&window.__dcr.setVoiceNative({})",
                    settings.voice_native
                ));
                send_voice_profile(&webview, &settings);
                if settings.rpc_enabled {
                    resend_rpc_stuff(&webview, &rpc_acts, &procs_json);
                }
            }

            Event::UserEvent(UserEvent::VoiceProfile(p)) => {
                settings.voice_profile = p;
                settings.save();
                audio::set_profile(p);
                log_line(&format!("voice profile -> {}", audio::profile_name(p)));
            }

            Event::UserEvent(UserEvent::VoiceNs(on)) => {
                settings.noise_suppression = on;
                settings.save();
                audio::set_noise_suppression(on);
                item_ns.set_checked(on);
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

fn send_ptt_mode(webview: &WebView, s: &Settings) {
    let key = s.ptt_key_name.replace('\\', "\\\\").replace('\'', "\\'");
    let _ = webview.evaluate_script(&format!(
        "window.__dcr&&window.__dcr.setMode({}, '{}')",
        s.ptt_enabled, key
    ));
}

fn resend_rpc_stuff(webview: &WebView, rpc_acts: &HashMap<u32, String>, procs: &str) {
    for p in rpc_acts.values() {
        let _ = webview.evaluate_script(&format!(
            "window.__dcr&&window.__dcr.rpc&&window.__dcr.rpc({p})"
        ));
    }
    let _ = webview.evaluate_script(&format!(
        "window.__dcr&&window.__dcr.procs&&window.__dcr.procs({procs})"
    ));
}

fn send_buf_to_page(
    webview: &WebView,
    size: u64,
    meta: serde_json::Value,
) -> Option<(ICoreWebView2SharedBuffer, usize)> {
    unsafe {
        let env: ICoreWebView2Environment12 = webview.environment().cast().ok()?;
        let buf = env.CreateSharedBuffer(size).ok()?;
        let mut ptr: *mut u8 = std::ptr::null_mut();
        buf.Buffer(&mut ptr).ok()?;
        if ptr.is_null() {
            return None;
        }
        let core: ICoreWebView2_17 = webview.webview().cast().ok()?;
        let meta = HSTRING::from(meta.to_string());
        core.PostSharedBufferToScript(&buf, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, &meta)
            .ok()?;
        Some((buf, ptr as usize))
    }
}

fn send_voice_profile(webview: &WebView, s: &Settings) {
    let _ = webview.evaluate_script(&format!(
        "window.__dcr&&window.__dcr.setVoiceProfile&&window.__dcr.setVoiceProfile('{}',{})",
        audio::profile_name(s.voice_profile),
        s.noise_suppression
    ));
}

fn kill_audio(slots: &mut HashMap<&'static str, AudioRunning>, kind: audio::Kind) {
    if let Some(a) = slots.remove(kind.name()) {
        a.session.stop();
        unsafe {
            let _ = a.buffer.Close();
        }
    }
}

fn close_buf(buf: &mut Option<ICoreWebView2SharedBuffer>) {
    if let Some(b) = buf.take() {
        unsafe {
            let _ = b.Close();
        }
    }
}

fn log_line(line: &str) {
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

fn is_discord_url(url: &str) -> bool {
    if url.starts_with("about:") || url.starts_with("data:") || url.starts_with("blob:") {
        return true;
    }
    let host = url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .map(|h| h.split(':').next().unwrap_or(h).to_ascii_lowercase())
        .unwrap_or_default();
    OK_HOSTS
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
