(() => {
  if (window.__dcrVoice) return;
  window.__dcrVoice = true;
  const D = (window.__dcr = window.__dcr || {});
  const md = navigator.mediaDevices;
  if (!md || !md.getUserMedia) return;
  const post = (m) => {
    try {
      window.ipc.postMessage(m);
    } catch {}
  };
  const canNative =
    typeof MediaStreamTrackGenerator === "function" &&
    typeof AudioData === "function" &&
    !!(window.chrome && chrome.webview);

  let enabled = true;
  let profile = "standard";
  let ns = true;

  const bufs = new Map();
  const outs = { mic: new Set(), sys: new Set() };
  let micDevice = null;

  if (canNative) {
    chrome.webview.addEventListener("sharedbufferreceived", (e) => {
      const d = e.additionalData || {};
      if (d.type === "audio") bufs.set(d.kind, { buf: e.getBuffer(), ...d });
    });
  }

  const killOut = (o) => {
    try {
      o.writer.close();
    } catch {}
    try {
      o.origStop();
    } catch {}
    o.gen.dispatchEvent(new Event("ended"));
  };

  D.audio = (kind, generation, slot, ts) => {
    const set = outs[kind];
    const b = bufs.get(kind);
    if (!set || !set.size || !b || b.generation !== generation) return;
    let data;
    try {
      data = new AudioData({
        format: "f32",
        sampleRate: b.rate,
        numberOfFrames: b.frames,
        numberOfChannels: b.channels,
        timestamp: ts,
        data: new Float32Array(
          b.buf,
          slot * b.slotBytes,
          b.frames * b.channels,
        ),
      });
    } catch {
      return;
    }
    for (const o of set) {
      if (o.writer.desiredSize !== null && o.writer.desiredSize <= 0) continue;
      o.writer.write(data.clone()).catch(() => {
        // track died somehow, tell discord so it grabs a new mic instead of staying silent
        if (set.delete(o)) killOut(o);
      });
    }
    data.close();
  };

  D.audioEnded = (kind) => {
    const set = outs[kind];
    if (!set) return;
    for (const o of [...set]) {
      set.delete(o);
      killOut(o);
    }
  };

  const makeTrack = (kind, device) => {
    const set = outs[kind];
    const gen = new MediaStreamTrackGenerator({ kind: "audio" });
    const o = {
      gen,
      writer: gen.writable.getWriter(),
      origStop: gen.stop.bind(gen),
    };
    set.add(o);
    gen.stop = () => {
      if (set.delete(o)) {
        try {
          o.writer.close();
        } catch {}
        if (!set.size) post("audio:stop:" + kind);
      }
      o.origStop();
    };
    gen.applyConstraints = async () => {};
    const first = set.size === 1;
    if (kind === "mic") {
      if (first || (device && device !== micDevice)) {
        micDevice = device || "";
        post("audio:start:mic:" + micDevice);
      }
    } else if (first) {
      post("audio:start:sys:");
    }
    return gen;
  };

  D.startSystemAudio = () => (canNative ? makeTrack("sys", "") : null);
  D.stopSystemAudio = () => {
    for (const o of [...outs.sys]) o.gen.stop();
  };

  D.setVoiceNative = (on) => {
    enabled = !!on;
    renderPanel();
  };
  D.setVoiceProfile = (p, n) => {
    profile = p || "standard";
    ns = !!n;
    renderPanel();
  };

  const origGUM = md.getUserMedia.bind(md);
  let permitted = false;

  const wantedId = (audio) => {
    if (!audio || typeof audio !== "object") return null;
    const id = audio.deviceId;
    if (!id) return null;
    if (typeof id === "string") return id;
    const v = id.exact ?? id.ideal;
    return Array.isArray(v) ? v[0] : v || null;
  };

  md.getUserMedia = async (c = {}) => {
    if (!enabled || !canNative || !c.audio) return origGUM(c);
    if (!permitted) {
      const probe = await origGUM({ audio: true });
      probe.getTracks().forEach((t) => t.stop());
      permitted = true;
    }
    const want = wantedId(c.audio);
    let label = "";
    if (want && want !== "default" && want !== "communications") {
      try {
        const dev = (await md.enumerateDevices()).find(
          (d) => d.kind === "audioinput" && d.deviceId === want,
        );
        if (dev) label = dev.label;
      } catch {}
    }
    const tracks = [];
    if (c.video) {
      const v = await origGUM({ video: c.video });
      tracks.push(...v.getVideoTracks());
    }
    const gen = makeTrack("mic", label);
    const origSettings = gen.getSettings.bind(gen);
    gen.getSettings = () => ({
      ...origSettings(),
      deviceId: want || "default",
      sampleRate: 48000,
      channelCount: 2,
      echoCancellation: false,
      noiseSuppression: ns,
      autoGainControl: true,
    });
    tracks.push(gen);
    return new MediaStream(tracks);
  };

  const stereoSdp = (sdp) => {
    const m = sdp.match(/a=rtpmap:(\d+) opus\/48000\/2/i);
    if (!m) return sdp;
    const re = new RegExp("(a=fmtp:" + m[1] + " )([^\\r\\n]*)");
    if (re.test(sdp)) {
      return sdp.replace(re, (_, head, params) => {
        const keep = params
          .split(";")
          .map((x) => x.trim())
          .filter((x) => x && !/^(stereo|sprop-stereo)=/.test(x));
        return head + keep.concat(["stereo=1", "sprop-stereo=1"]).join(";");
      });
    }
    return sdp.replace(
      m[0],
      m[0] + "\r\na=fmtp:" + m[1] + " stereo=1;sprop-stereo=1",
    );
  };
  const pcs = new Set();
  for (const k of ["setLocalDescription", "setRemoteDescription"]) {
    const orig = RTCPeerConnection.prototype[k];
    RTCPeerConnection.prototype[k] = function (d, ...rest) {
      pcs.add(this);
      if (enabled && profile !== "standard" && d && typeof d.sdp === "string") {
        try {
          const before = d.sdp;
          d = { type: d.type, sdp: stereoSdp(d.sdp) };
          if (d.sdp !== before) post("log:sdp-stereo " + k + " " + d.type);
        } catch {}
      }
      return orig.call(this, d, ...rest);
    };
  }

  // dev: writes what the call really negotiated into stream.log, so we know if stereo made it
  let lastStats = "";
  setInterval(async () => {
    for (const pc of pcs) {
      if (pc.connectionState === "closed") {
        pcs.delete(pc);
        continue;
      }
      if (pc.connectionState !== "connected") continue;
      try {
        const st = await pc.getStats();
        const codecs = {};
        st.forEach((r) => {
          if (r.type === "codec") codecs[r.id] = r;
        });
        st.forEach((r) => {
          if (r.type !== "outbound-rtp" || r.kind !== "audio") return;
          const c = codecs[r.codecId];
          if (!c) return;
          const line = `profile=${profile} out ch=${c.channels} fmtp=${c.sdpFmtpLine}`;
          if (line !== lastStats) {
            lastStats = line;
            post("log:voice-stats " + line);
          }
        });
      } catch {}
    }
  }, 10000);

  const PROFILES = [
    ["standard", "Standard", "Mono wie bei Discord, spart Bandbreite"],
    ["stereo", "Stereo", "Breites Stereo, deine Stimme voll auf beiden Ohren"],
    ["studio", "Studio", "Breites Stereo mit leichtem Raumhall, klingt voller"],
  ];
  const CSS = `
  #dcr-voice{margin:24px 0 8px;padding:16px;border-radius:12px;background:rgba(232,40,60,.06);border:1px solid rgba(232,40,60,.25);font-family:inherit}
  #dcr-voice .t{display:flex;align-items:center;gap:8px;font-size:16px;font-weight:600;color:var(--header-primary,#f2f3f5);margin-bottom:4px}
  #dcr-voice .t i{font-style:normal;font-size:10px;font-weight:700;letter-spacing:.06em;padding:2px 6px;border-radius:4px;background:#e8283c;color:#fff}
  #dcr-voice .s{font-size:14px;color:var(--header-secondary,#b5bac1);margin-bottom:12px}
  #dcr-voice .o{all:unset;box-sizing:border-box;width:100%;cursor:pointer;display:flex;gap:12px;align-items:flex-start;padding:8px 10px;border-radius:8px}
  #dcr-voice .o:hover{background:rgba(255,255,255,.04)}
  #dcr-voice .o:focus-visible{outline:2px solid #e8283c}
  #dcr-voice .c{flex:none;width:20px;height:20px;margin-top:2px;border-radius:50%;border:2px solid var(--interactive-normal,#b5bac1);box-sizing:border-box;display:grid;place-items:center}
  #dcr-voice .o[aria-checked=true] .c{border-color:#e8283c;background:#e8283c}
  #dcr-voice .o[aria-checked=true] .c::after{content:"";width:8px;height:8px;border-radius:50%;background:#fff}
  #dcr-voice .o b{display:block;font-size:16px;font-weight:500;color:var(--header-primary,#f2f3f5)}
  #dcr-voice .o span{font-size:14px;color:var(--header-secondary,#b5bac1)}
  #dcr-voice .r{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:12px;padding:10px;border-top:1px solid rgba(255,255,255,.06)}
  #dcr-voice .r b{display:block;font-size:16px;font-weight:500;color:var(--header-primary,#f2f3f5)}
  #dcr-voice .r span{font-size:14px;color:var(--header-secondary,#b5bac1)}
  #dcr-voice .sw{all:unset;cursor:pointer;flex:none;width:40px;height:24px;border-radius:999px;background:#80848e;position:relative;transition:background .15s}
  #dcr-voice .sw::after{content:"";position:absolute;top:3px;left:3px;width:18px;height:18px;border-radius:50%;background:#fff;transition:transform .15s}
  #dcr-voice .sw[aria-checked=true]{background:#e8283c}
  #dcr-voice .sw[aria-checked=true]::after{transform:translateX(16px)}
  #dcr-voice .h{font-size:12px;color:var(--text-muted,#949ba4);margin-top:8px}
  #dcr-voice.off .o,#dcr-voice.off .r{opacity:.45;pointer-events:none}`;

  let panel = null;
  const renderPanel = () => {
    if (!panel) return;
    panel.classList.toggle("off", !enabled);
    panel
      .querySelectorAll(".o")
      .forEach((b) => b.setAttribute("aria-checked", b.dataset.p === profile));
    panel.querySelector(".sw").setAttribute("aria-checked", ns);
  };
  const buildPanel = () => {
    if (!document.getElementById("dcr-voice-css")) {
      const s = document.createElement("style");
      s.id = "dcr-voice-css";
      s.textContent = CSS;
      document.head.appendChild(s);
    }
    const el = document.createElement("div");
    el.id = "dcr-voice";
    el.innerHTML =
      `<div class="t">Klangprofil <i>DISCORD RUST</i></div>
      <div class="s">Läuft über die Rust Voice-Engine (im Tray an/aus).</div>
      <div role="radiogroup" aria-label="Klangprofil">` +
      PROFILES.map(
        ([id, name, desc]) =>
          `<button class="o" role="radio" data-p="${id}"><span class="c"></span><div><b>${name}</b><span>${desc}</span></div></button>`,
      ).join("") +
      `</div>
      <div class="r"><div><b>KI-Rauschunterdrückung</b><span>RNNoise filtert Lüfter, Tastatur und Hintergrund</span></div>
      <button class="sw" role="switch" aria-label="KI-Rauschunterdrückung"></button></div>
      <div class="h">Stereo und Studio greifen ab dem nächsten Beitritt in einen Sprachkanal.</div>`;
    el.addEventListener("click", (e) => {
      const o = e.target.closest(".o");
      if (o) {
        profile = o.dataset.p;
        post("voice:profile:" + profile);
      } else if (e.target.closest(".sw")) {
        ns = !ns;
        post("voice:ns:" + (ns ? 1 : 0));
      }
      renderPanel();
    });
    return el;
  };

  const ANCHOR = /^(aufnahmeprofil|input profile)/i;
  const placePanel = () => {
    if (document.getElementById("dcr-voice")) return;
    for (const g of document.querySelectorAll('[role="radiogroup"]')) {
      let a = g;
      for (let i = 0; i < 4 && a; i++, a = a.parentElement) {
        if (ANCHOR.test((a.innerText || "").trim())) {
          panel = buildPanel();
          a.insertAdjacentElement("afterend", panel);
          renderPanel();
          return;
        }
      }
    }
  };
  let pending = false;
  const watch = () => {
    // fix: panel never showed when settings were already open, check once right away too
    placePanel();
    new MutationObserver(() => {
      if (pending) return;
      pending = true;
      setTimeout(() => {
        pending = false;
        placePanel();
      }, 250);
    }).observe(document.body, { childList: true, subtree: true });
  };
  if (document.body) watch();
  else document.addEventListener("DOMContentLoaded", watch, { once: true });
})();
