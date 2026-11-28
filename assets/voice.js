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
  D.setVoiceNative = (on) => {
    enabled = !!on;
  };

  const bufs = new Map();
  const active = {};

  if (canNative) {
    chrome.webview.addEventListener("sharedbufferreceived", (e) => {
      const d = e.additionalData || {};
      if (d.type === "audio") bufs.set(d.kind, { buf: e.getBuffer(), ...d });
    });
  }

  D.audio = (kind, generation, slot, ts) => {
    const a = active[kind];
    const b = bufs.get(kind);
    if (!a || !b || b.generation !== generation) return;
    if (a.writer.desiredSize !== null && a.writer.desiredSize <= 0) return;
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
    a.writer.write(data).catch(() => {});
  };

  const endAudio = (kind, fromNative) => {
    const a = active[kind];
    if (!a) return;
    delete active[kind];
    if (!fromNative) post("audio:stop:" + kind);
    try {
      a.writer.close();
    } catch {}
    if (fromNative) {
      try {
        a.origStop();
      } catch {}
      a.gen.dispatchEvent(new Event("ended"));
    }
  };
  D.audioEnded = (kind) => endAudio(kind, true);

  const startAudio = (kind, device) => {
    endAudio(kind, false);
    const gen = new MediaStreamTrackGenerator({ kind: "audio" });
    const a = {
      gen,
      writer: gen.writable.getWriter(),
      origStop: gen.stop.bind(gen),
    };
    active[kind] = a;
    gen.stop = () => {
      if (active[kind] === a) endAudio(kind, false);
      a.origStop();
    };
    gen.applyConstraints = async () => {};
    post("audio:start:" + kind + ":" + (device || ""));
    return gen;
  };

  D.startSystemAudio = () => (canNative ? startAudio("sys", "") : null);
  D.stopSystemAudio = () => endAudio("sys", false);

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
    const gen = startAudio("mic", label);
    const origSettings = gen.getSettings.bind(gen);
    gen.getSettings = () => ({
      ...origSettings(),
      deviceId: want || "default",
      sampleRate: 48000,
      channelCount: 1,
      echoCancellation: false,
      noiseSuppression: true,
      autoGainControl: true,
    });
    tracks.push(gen);
    return new MediaStream(tracks);
  };
})();
