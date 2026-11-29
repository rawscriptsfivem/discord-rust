<p align="center">
  <img src="assets/app.png" width="128" alt="Discord Rust icon">
</p>

<h1 align="center">Discord Rust</h1>

<p align="center">
  A tiny native Discord client for Windows, written in Rust.<br>
  ~1.5 MB executable · system WebView2 · no Electron
</p>

---

Discord Rust wraps the official Discord web app in a native Rust window ([tao](https://github.com/tauri-apps/tao) + [wry](https://github.com/tauri-apps/wry)) and adds the desktop features the browser version is missing.

## Features

- **Lightweight** – a ~1.5 MB executable that uses the WebView2 runtime already shipped with Windows instead of bundling Chromium.
- **System tray** – closing the window minimizes to the tray; left-click to restore, right-click for the menu.
- **Global push-to-talk** – works while a game or any other app is focused. Supports any keyboard key, mouse 4/5 and middle click. Respects Discord's own mute.
- **Rust voice engine** – your mic is captured with WASAPI and cleaned up before Discord gets it: RNNoise noise suppression, a noise gate, auto gain and push-to-talk applied right at the source. Restarts itself if the device drops out. Can be turned off in the tray.
- **Sound profiles** – right in Discord's *Voice & Video* settings, below *Input Profile*: **Standard** (mono), **Stereo** (your voice at full level in both ears, even with mics that only send on one channel) and **Studio** (stereo with a light room echo). Stereo and Studio negotiate a real stereo Opus stream with the call.
- **Stream audio** – when you share your screen, system sound is captured with process loopback and sent along. Sound from Discord Rust itself is left out, so viewers don't hear the call twice.
- **Account protection** – see [Security](#security) below.
- **Native screen share** – screens and windows are captured in Rust (DXGI Desktop Duplication / Windows Graphics Capture) and streamed at a steady 30 or 60 FPS. Built-in source picker, no extra Windows dialog and no "sharing your screen" bar. For system audio, the picker offers the standard Windows dialog as a fallback.
- **Game detection** – running games are matched against Discord's public list of detectable applications and shown as "Playing …".
- **Rich Presence server** – listens on `\\.\pipe\discord-ipc-N`, so games using the Discord SDK / RPC can set their status just like with the official client.
- **No background throttling** – voice and streams keep running smoothly while minimized or hidden.
- **Unread indicator** – unread count in the tray tooltip and a taskbar flash on new messages.
- **Single instance** – launching it again focuses the existing window.
- **Separate profile** – login data lives in `%LOCALAPPDATA%\DiscordRust`, so it doesn't interfere with the official client.
- **Vencord** – downloads and injects the official [Vencord](https://github.com/Vendicated/Vencord) web build into the Discord page (plugins, themes, settings). Toggle or update it from the tray menu; a restart is required after changes.

## Requirements

- Windows 10 or 11 (x64)
- [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) (preinstalled on most systems)
- To build: [Rust](https://rustup.rs) (stable, MSVC toolchain) and the Visual Studio C++ Build Tools

## Build & install

```powershell
git clone https://github.com/rawscriptsfivem/discord-rust.git
cd discord-rust
powershell -ExecutionPolicy Bypass -File .\install.ps1
```

`install.ps1` builds a release binary, copies it to `dist\` and creates shortcuts on the desktop and in the Start menu. To pin it to the taskbar, right-click the running app's taskbar icon and choose **Pin to taskbar**.

Build only:

```powershell
cargo build --release
```

## Usage

| Tray menu entry | What it does |
| --- | --- |
| Push-to-Talk (global) | Turns global push-to-talk on or off |
| PTT key | Press any key or mouse button to set it (Esc cancels) |
| Game detection & Rich Presence | Turns game detection and the RPC server bridge on or off |
| Vencord | Enables or disables Vencord (restart required) |
| Vencord aktualisieren | Re-downloads the latest Vencord web build (restart required) |
| Reload | Reloads the Discord web app |
| Quit | Exits the app |

**Push-to-talk setup:** in Discord, go to *Settings → Voice & Video* and set the input mode to **Voice Activity**. Discord Rust mutes your microphone at the source until the PTT key is held, so lower the sensitivity there if the first word gets cut off.

Settings are stored in `%LOCALAPPDATA%\DiscordRust\settings.txt`. Vencord files live in `%LOCALAPPDATA%\DiscordRust\vencord\` (`browser.js` / `browser.css` from the official Vencord `devbuild` release).

## Security

- Only pages on `discord.com` can talk to the native side. Embeds and iframes get ignored.
- DevTools and browser shortcuts (F12, Ctrl+Shift+I) are off in release builds, so "paste this into the console" scams don't work.
- Pasting or sending something that looks like a Discord token gets blocked with a warning.
- Password and form autofill are off, SmartScreen is on.
- Discord's own telemetry and error reporting (science, metrics, Sentry) are blocked.
- The Rich Presence pipe never hands out your account info or tokens to games.
- Login data stays in `%LOCALAPPDATA%\DiscordRust`, which Windows only lets your own user read.

What it **can't** do: malware running as your Windows user can read anything you can, including browser and app logins. Use 2FA and don't run random programs.

## Dev commands

Run these from a terminal to check single parts without starting the full app:

```powershell
.\dist\discord-rust.exe --dev-help
```

| Command | What it checks |
| --- | --- |
| `--dev-sources` | screens and windows the picker would show |
| `--dev-mic` | records the mic through the voice engine for 4s and prints the level |
| `--dev-sysaudio` | records system sound for 4s (without this app) and prints the level |
| `--dev-screen` | captures the main screen for 3s and prints the FPS |
| `--dev-rpc` | opens the Rich Presence pipe for 20s and prints what games send |
| `--dev-voicefx` | runs a fake voice through standard / stereo / studio and prints left/right levels |

## Project structure

```
src/
  main.rs         window, WebView, tray, event loop
  ptt.rs          low-level keyboard/mouse hooks, settings
  rpc.rs          discord-ipc named pipe server
  games.rs        process scanner for game detection
  capture.rs      native screen/window capture into a shared buffer
  audio.rs        mic + system audio capture, rnnoise, gate, agc
  security.rs     webview lockdown, ipc origin check
  devtest.rs      the --dev-* commands
  share.rs        hides the "sharing your screen" bar
  vencord.rs      downloads and injects the Vencord web build
assets/
  inject.js          PTT indicator, unread counter
  voice.js           hands the native mic / system audio to discord as tracks
  privacy.js         telemetry block, token paste guard
  screenshare.js     source picker, turns captured frames into a video track
  presence.js        bridge for game activity / Rich Presence
  hide-no-access.js  hides ShowHiddenChannels "No Access" / "Kein Zugriff" placeholders
  make-icon.ps1      generates app.ico / app.png
app.rc            Windows resources (icon, version info)
install.ps1       build + shortcuts
```

## Limitations

These features of the official desktop app depend on closed-source native modules and are not available here:

- Discord's own voice engine and Krisp (the Rust voice engine uses RNNoise instead)
- Echo cancellation in the Rust voice engine, so use headphones or switch the engine off in the tray if you use speakers
- In-game overlay
- Clips
- Hardware-accelerated game capture for streaming

## Disclaimer

This is an unofficial third-party project. It is not affiliated with, endorsed by or associated with Discord Inc. "Discord" is a trademark of Discord Inc. No Discord source code or binaries are included; the app loads the public web client from `discord.com`.

Game detection, Rich Presence and Vencord interact with Discord's internal web client code. Client modifications are against Discord's Terms of Service. Use at your own risk; you can turn these features off in the tray menu. Vencord is © its authors and licensed under GPL-3.0; this app downloads their official web build at runtime.
