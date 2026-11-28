(() => {
  if (window.__dcr) return;
  const post = (m) => {
    try {
      window.ipc.postMessage(m);
    } catch (_) {}
  };

  const st = { enabled: false, pressed: false, key: "", capturing: false };
  const tracks = new Set();
  const appWant = new WeakMap();
  const desc = Object.getOwnPropertyDescriptor(
    MediaStreamTrack.prototype,
    "enabled",
  );
  const pttOpen = () => !st.enabled || st.pressed;

  const applyTrack = (t) => {
    const app = appWant.has(t) ? appWant.get(t) : true;
    desc.set.call(t, app && pttOpen());
  };
  const apply = () => {
    for (const t of tracks) {
      if (t.readyState === "ended") {
        tracks.delete(t);
        continue;
      }
      applyTrack(t);
    }
    render();
  };
  const reg = (t) => {
    if (t && t.kind === "audio" && !tracks.has(t)) {
      appWant.set(t, desc.get.call(t));
      tracks.add(t);
      applyTrack(t);
    }
    return t;
  };

  Object.defineProperty(MediaStreamTrack.prototype, "enabled", {
    configurable: true,
    enumerable: desc.enumerable,
    get() {
      return tracks.has(this)
        ? appWant.has(this)
          ? appWant.get(this)
          : true
        : desc.get.call(this);
    },
    set(v) {
      if (tracks.has(this)) {
        appWant.set(this, !!v);
        applyTrack(this);
      } else desc.set.call(this, v);
    },
  });

  const md = navigator.mediaDevices;
  if (md && md.getUserMedia) {
    const orig = md.getUserMedia.bind(md);
    md.getUserMedia = async (c) => {
      const s = await orig(c);
      s.getAudioTracks().forEach(reg);
      return s;
    };
  }
  const origClone = MediaStreamTrack.prototype.clone;
  MediaStreamTrack.prototype.clone = function () {
    const t = origClone.call(this);
    if (tracks.has(this)) reg(t);
    return t;
  };

  let pill;
  const ensurePill = () => {
    if (pill || !document.body) return pill;
    const css = document.createElement("style");
    css.textContent = `
      #dcr-ptt{position:fixed;left:50%;bottom:14px;transform:translateX(-50%);z-index:2147483647;
        pointer-events:none;font:600 12px/1 "gg sans","Segoe UI",sans-serif;letter-spacing:.02em;
        display:flex;align-items:center;gap:8px;padding:7px 12px;border-radius:999px;color:#e6e6e8;
        background:rgba(24,25,28,.88);border:1px solid rgba(255,255,255,.08);
        box-shadow:0 4px 18px rgba(0,0,0,.35);transition:all .12s ease;opacity:.85}
      #dcr-ptt .dot{width:8px;height:8px;border-radius:50%;background:#6d6f78;transition:all .12s ease}
      #dcr-ptt.live{background:rgba(190,18,40,.95);border-color:rgba(255,120,120,.5);opacity:1;
        box-shadow:0 0 0 3px rgba(255,60,60,.25),0 6px 22px rgba(200,0,30,.45)}
      #dcr-ptt.live .dot{background:#fff;box-shadow:0 0 8px #fff}
      #dcr-ptt.cap{background:rgba(24,25,28,.96);border-color:#ff4848;opacity:1}
      #dcr-ptt.cap .dot{background:#ff4848;animation:dcrp 1s infinite}
      @keyframes dcrp{50%{opacity:.25}}`;
    document.head.appendChild(css);
    pill = document.createElement("div");
    pill.id = "dcr-ptt";
    pill.innerHTML = '<span class="dot"></span><span class="txt"></span>';
    document.body.appendChild(pill);
    return pill;
  };
  const render = () => {
    const p = ensurePill();
    if (!p) return;
    const txt = p.querySelector(".txt");
    p.className = "";
    if (st.capturing) {
      p.classList.add("cap");
      txt.textContent = "Drücke jetzt deine PTT-Taste …  (Esc = abbrechen)";
      p.style.display = "flex";
    } else if (st.enabled) {
      if (st.pressed) p.classList.add("live");
      txt.textContent = st.pressed ? "Sprechen" : `PTT · ${st.key}`;
      p.style.display = "flex";
    } else {
      p.style.display = "none";
    }
  };

  window.__dcr = {
    setMode(enabled, key) {
      st.enabled = !!enabled;
      st.key = key || "";
      st.pressed = false;
      apply();
    },
    ptt(down) {
      st.pressed = !!down;
      apply();
    },
    capture(on) {
      st.capturing = !!on;
      render();
    },
  };

  const ready = () => {
    render();
    post("ready");
  };
  if (document.readyState === "loading")
    document.addEventListener("DOMContentLoaded", ready);
  else ready();

  let last = -1;
  const report = () => {
    const m = document.title.match(/^\((\d+)\)/);
    const unread = m ? parseInt(m[1], 10) : 0;
    if (unread !== last) {
      last = unread;
      post("unread:" + unread);
    }
  };
  setInterval(report, 1500);
})();
