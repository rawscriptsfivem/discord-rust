// quick checks for when something acts weird
// run from a terminal: discord-rust.exe --dev-mic   (or --dev-help)

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::{audio, capture, rpc};

pub fn run(cmd: &str) {
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
    println!();
    match cmd {
        "--dev-sources" => {
            let l = capture::list_sources();
            println!("{}", serde_json::to_string_pretty(&l).unwrap_or_default());
        }
        "--dev-mic" => audio_test(audio::Kind::Mic, 4),
        "--dev-sysaudio" => audio_test(audio::Kind::System, 4),
        "--dev-screen" => screen_test(3),
        "--dev-rpc" => rpc_test(20),
        "--dev-voicefx" => {
            println!("[voicefx] fake voice, only on the LEFT mic channel (like a cheap usb mic)");
            for p in 0..3u8 {
                let (l, r, d) = audio::fx_selftest(p);
                println!(
                    "  {:<8} loudness L {l:.3}  R {r:.3}  L/R diff {d:.3}",
                    audio::profile_name(p)
                );
            }
            println!(
                "  want: standard L/R diff 0, stereo + studio diff > 0 (wide), all levels high"
            );
        }
        _ => {
            println!("dev cmds:");
            println!("  --dev-sources   list screens + windows the picker would show");
            println!("  --dev-mic       record mic 4s through the voice fx, print level");
            println!("  --dev-sysaudio  record system sound 4s (without this app), print level");
            println!("  --dev-screen    capture main screen 3s, print fps");
            println!("  --dev-rpc       open the rpc pipe 20s and print what games send");
            println!("  --dev-voicefx   run a fake voice through standard/stereo/studio");
        }
    }
}

fn audio_test(kind: audio::Kind, secs: u64) {
    let ch = kind.channels();
    let bytes = audio::slot_bytes(ch);
    let mut buf = vec![0u8; bytes * audio::SLOTS];
    let ptr = buf.as_mut_ptr() as usize;
    let (tx, rx) = mpsc::channel();
    println!("[{}] recording {secs}s ... make some noise", kind.name());
    let sess = audio::start(kind, ptr, 1, String::new(), move |e| {
        let _ = tx.send(e);
    });
    let t0 = Instant::now();
    let (mut chunks, mut peak, mut loud) = (0u32, 0f32, 0u32);
    while t0.elapsed() < Duration::from_secs(secs) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(audio::AudioEvent::Chunk { slot, .. }) => {
                chunks += 1;
                let off = slot as usize * bytes;
                let mut p = 0f32;
                for c in buf[off..off + bytes].chunks_exact(4) {
                    p = p.max(f32::from_le_bytes([c[0], c[1], c[2], c[3]]).abs());
                }
                if p > 0.02 {
                    loud += 1;
                }
                peak = peak.max(p);
            }
            Ok(audio::AudioEvent::Ended { .. }) => {
                println!("  ended early?? check the device");
                break;
            }
            Err(_) => {}
        }
    }
    sess.stop();
    let db = if peak > 0.0 {
        20.0 * peak.log10()
    } else {
        -120.0
    };
    println!(
        "  chunks {chunks} ({:.1}/s, want ~50)",
        chunks as f32 / secs as f32
    );
    println!("  peak {peak:.4} ({db:.1} dBFS), chunks with sound: {loud}");
    if chunks == 0 {
        println!("  -> nothing came in, wrong device or blocked by windows privacy settings");
    }
    drop(buf);
}

fn screen_test(secs: u64) {
    let list = capture::list_sources();
    let Some(mon) = list["monitors"]
        .as_array()
        .and_then(|a| a.iter().find(|m| m["primary"] == true).or(a.first()))
    else {
        println!("no monitor found??");
        return;
    };
    let id = mon["id"].as_u64().unwrap_or(0) as usize;
    let (tx, rx) = mpsc::channel();
    let Some(sess) = capture::start("monitor", id, 60, move |e| {
        let _ = tx.send(e);
    }) else {
        println!("capture didnt start");
        return;
    };
    println!("[screen] {} for {secs}s, move a window around", mon["name"]);
    let mut buf: Vec<u8> = Vec::new();
    let mut frames = 0u32;
    let mut size = (0, 0);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(capture::CapEvent::NeedBuffer { w, h }) => {
                buf = vec![0u8; (w * h * 4) as usize * capture::SLOTS as usize];
                sess.set_target(buf.as_mut_ptr() as usize, w, h, 1);
                size = (w, h);
            }
            Ok(capture::CapEvent::Frame { .. }) => frames += 1,
            Ok(capture::CapEvent::Ended) => {
                println!("  capture ended early");
                break;
            }
            Err(_) => {}
        }
    }
    sess.stop();
    println!(
        "  {}x{} , {frames} frames, {:.1} fps",
        size.0,
        size.1,
        frames as f32 / secs as f32
    );
    drop(buf);
}

fn rpc_test(secs: u64) {
    rpc::start(|e| println!("  {e:?}"));
    std::thread::sleep(Duration::from_millis(300));
    match rpc::pipe_name() {
        Some(p) => println!("[rpc] listening on {p}, start a game with rich presence now"),
        None => println!("[rpc] no free discord-ipc pipe (0-9 all taken?)"),
    }
    std::thread::sleep(Duration::from_secs(secs));
}
