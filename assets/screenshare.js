(() => {
  const md = navigator.mediaDevices;
  if (!md || !md.getDisplayMedia || window.__dcrShare) return;
  window.__dcrShare = true;
  const orig = md.getDisplayMedia.bind(md);

  const store = {
    get() {
      try {
        return JSON.parse(localStorage.getItem("dcr-share") || "{}");
      } catch {
        return {};
      }
    },
    set(v) {
      try {
        localStorage.setItem("dcr-share", JSON.stringify(v));
      } catch {}
    },
  };

  const ICON = {
    monitor:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3.5" width="19" height="13" rx="2.5"/><path d="M8 20.5h8M12 16.5v4"/></svg>',
    window:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="M2.5 8.5h19"/><circle cx="6" cy="6.25" r=".6" fill="currentColor"/><circle cx="8.3" cy="6.25" r=".6" fill="currentColor"/></svg>',
    motion:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 11h4M8 9v4"/><circle cx="15.5" cy="10" r=".9" fill="currentColor"/><circle cx="17.5" cy="12.5" r=".9" fill="currentColor"/><path d="M7.5 5.5h9a5 5 0 0 1 4.9 6l-.9 4.4a2.3 2.3 0 0 1-4 1L14.6 15H9.4l-1.9 1.9a2.3 2.3 0 0 1-4-1l-.9-4.4a5 5 0 0 1 4.9-6Z"/></svg>',
    detail:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M14 3.5H7a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8.5Z"/><path d="M14 3.5v5h5M8.5 13h7M8.5 16.5h5"/></svg>',
    sound:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 9.5v5h3.5L12 18.5v-13L7.5 9.5Z"/><path d="M15.5 9a4 4 0 0 1 0 6M18 6.5a7.5 7.5 0 0 1 0 11"/></svg>',
  };

  const CSS = `
  .dcr-ov{position:fixed;inset:0;z-index:2147483646;display:grid;place-items:center;
    background:rgba(8,8,10,.62);backdrop-filter:blur(6px);animation:dcrf .14s ease-out}
  .dcr-card{width:min(560px,calc(100vw - 32px));color:#ececef;font-family:"gg sans","Segoe UI",system-ui,sans-serif;
    background:linear-gradient(180deg,#232428,#1b1c1f);border:1px solid rgba(255,255,255,.07);border-radius:18px;
    box-shadow:0 24px 80px rgba(0,0,0,.55),0 0 0 1px rgba(255,60,60,.05);padding:22px;animation:dcrs .18s cubic-bezier(.2,.9,.3,1.2)}
  .dcr-h{display:flex;align-items:center;gap:12px;margin-bottom:4px}
  .dcr-badge{width:34px;height:34px;border-radius:10px;display:grid;place-items:center;color:#fff;
    background:linear-gradient(135deg,#ff4a4a,#b0001c);box-shadow:0 4px 14px rgba(220,20,40,.45)}
  .dcr-badge svg{width:19px;height:19px}
  .dcr-t{font-size:18px;font-weight:700;letter-spacing:-.01em}
  .dcr-sub{color:#a3a6ad;font-size:13px;margin:2px 0 18px 46px}
  .dcr-lbl{font-size:11px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#8d9099;margin:16px 0 8px}
  .dcr-grid{display:grid;grid-template-columns:1fr 1fr;gap:10px}
  .dcr-opt{all:unset;cursor:pointer;display:flex;flex-direction:column;gap:10px;padding:16px;border-radius:14px;
    background:#2a2b30;border:1.5px solid transparent;transition:all .12s ease}
  .dcr-opt:hover{background:#303137}
  .dcr-opt:focus-visible{outline:2px solid #ff5a5a;outline-offset:2px}
  .dcr-opt[aria-pressed=true]{border-color:#ff4a4a;background:linear-gradient(180deg,rgba(255,74,74,.13),rgba(255,74,74,.04))}
  .dcr-opt svg{width:26px;height:26px;color:#d7d8dc}
  .dcr-opt[aria-pressed=true] svg{color:#ff6b6b}
  .dcr-opt b{font-size:14px;font-weight:650}
  .dcr-opt span{font-size:12px;color:#9a9da5;line-height:1.35}
  .dcr-seg{display:grid;grid-template-columns:1fr 1fr;background:#1a1b1e;border-radius:12px;padding:4px;gap:4px}
  .dcr-seg button{all:unset;cursor:pointer;display:flex;align-items:center;justify-content:center;gap:8px;padding:10px;
    border-radius:9px;font-size:13px;font-weight:600;color:#a3a6ad;transition:all .12s ease}
  .dcr-seg button svg{width:17px;height:17px}
  .dcr-seg button[aria-pressed=true]{background:#2f3036;color:#fff;box-shadow:0 1px 0 rgba(255,255,255,.05) inset,0 2px 8px rgba(0,0,0,.3)}
  .dcr-seg button:focus-visible{outline:2px solid #ff5a5a}
  .dcr-row{display:flex;align-items:center;gap:12px;margin-top:16px;padding:12px 14px;border-radius:12px;background:#2a2b30}
  .dcr-row svg{width:20px;height:20px;color:#d7d8dc;flex:none}
  .dcr-row div{flex:1}.dcr-row b{display:block;font-size:13.5px;font-weight:650}
  .dcr-row span{font-size:12px;color:#9a9da5}
  .dcr-sw{all:unset;cursor:pointer;width:40px;height:24px;border-radius:999px;background:#4a4c54;position:relative;transition:background .15s}
  .dcr-sw::after{content:"";position:absolute;top:3px;left:3px;width:18px;height:18px;border-radius:50%;background:#fff;
    transition:transform .15s cubic-bezier(.3,.9,.4,1.3);box-shadow:0 1px 3px rgba(0,0,0,.4)}
  .dcr-sw[aria-checked=true]{background:#e8283c}.dcr-sw[aria-checked=true]::after{transform:translateX(16px)}
  .dcr-sw:focus-visible{outline:2px solid #ff5a5a;outline-offset:2px}
  .dcr-f{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:20px}
  .dcr-hint{font-size:11.5px;color:#7f828b;max-width:260px;line-height:1.4}
  .dcr-btns{display:flex;gap:8px}
  .dcr-b{all:unset;cursor:pointer;padding:10px 18px;border-radius:10px;font-size:13.5px;font-weight:650;transition:all .12s ease}
  .dcr-b.g{color:#d0d2d6}.dcr-b.g:hover{background:#2c2d32}
  .dcr-b.p{color:#fff;background:linear-gradient(180deg,#ff4545,#d1112b);box-shadow:0 4px 16px rgba(220,20,40,.4)}
  .dcr-b.p:hover{filter:brightness(1.08)}
  .dcr-b:focus-visible{outline:2px solid #ff8a8a;outline-offset:2px}
  .dcr-live{position:fixed;top:10px;left:50%;transform:translateX(-50%);z-index:2147483645;display:flex;align-items:center;gap:10px;
    padding:6px 6px 6px 12px;border-radius:999px;font:600 12.5px/1 "gg sans","Segoe UI",sans-serif;color:#f2f2f4;
    background:rgba(22,23,26,.92);border:1px solid rgba(255,80,80,.35);box-shadow:0 6px 24px rgba(0,0,0,.4);animation:dcrs .2s ease-out}
  .dcr-live i{width:8px;height:8px;border-radius:50%;background:#ff3b3b;box-shadow:0 0 10px #ff3b3b;animation:dcrp 1.4s infinite}
  .dcr-live .n{max-width:240px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;color:#c9cbd0;font-weight:500}
  .dcr-live .tm{font-variant-numeric:tabular-nums;color:#9a9da5}
  .dcr-live button{all:unset;cursor:pointer;padding:6px 12px;border-radius:999px;background:#e8283c;color:#fff;font-weight:650}
  .dcr-live button:hover{filter:brightness(1.1)}
  @keyframes dcrf{from{opacity:0}}@keyframes dcrs{from{opacity:0;transform:translate(var(--x,0),6px) scale(.98)}}
  @keyframes dcrp{50%{opacity:.35}}
  @media (prefers-reduced-motion:reduce){.dcr-ov,.dcr-card,.dcr-live,.dcr-live i{animation:none}}`;

  let cssDone = false;
  const ensureCss = () => {
    if (cssDone) return;
    const s = document.createElement("style");
    s.textContent = CSS;
    document.head.appendChild(s);
    cssDone = true;
  };

  const openPicker = () =>
    new Promise((resolve) => {
      ensureCss();
      const saved = store.get();
      const st = {
        surface: saved.surface || "monitor",
        hint: saved.hint || "motion",
        audio: saved.audio !== false,
      };
      const ov = document.createElement("div");
      ov.className = "dcr-ov";
      ov.innerHTML = `
      <div class="dcr-card" role="dialog" aria-modal="true" aria-labelledby="dcr-t">
        <div class="dcr-h"><div class="dcr-badge">${ICON.monitor}</div><div class="dcr-t" id="dcr-t">Bildschirm teilen</div></div>
        <div class="dcr-sub">Wähle, was deine Freunde sehen sollen.</div>
        <div class="dcr-lbl">Quelle</div>
        <div class="dcr-grid">
          <button class="dcr-opt" data-surface="monitor">${ICON.monitor}<b>Ganzer Bildschirm</b><span>Alles auf einem Monitor – ideal für Spiele im Vollbild.</span></button>
          <button class="dcr-opt" data-surface="window">${ICON.window}<b>Einzelnes Fenster</b><span>Nur eine App – der Rest deines Desktops bleibt privat.</span></button>
        </div>
        <div class="dcr-lbl">Optimiert für</div>
        <div class="dcr-seg">
          <button data-hint="motion">${ICON.motion}Flüssig · Spiele & Video</button>
          <button data-hint="detail">${ICON.detail}Scharf · Text & Code</button>
        </div>
        <div class="dcr-row">${ICON.sound}<div><b>Ton mitübertragen</b><span>Systemsound (Spiel, Musik, Video) wird mitgesendet.</span></div>
          <button class="dcr-sw" role="switch" aria-label="Ton mitübertragen"></button></div>
        <div class="dcr-f">
          <div class="dcr-hint">Im nächsten Schritt wählst du den genauen Monitor bzw. das Fenster aus.</div>
          <div class="dcr-btns"><button class="dcr-b g" data-act="cancel">Abbrechen</button><button class="dcr-b p" data-act="ok">Weiter</button></div>
        </div>
      </div>`;
      const sync = () => {
        ov.querySelectorAll("[data-surface]").forEach((b) =>
          b.setAttribute("aria-pressed", b.dataset.surface === st.surface),
        );
        ov.querySelectorAll("[data-hint]").forEach((b) =>
          b.setAttribute("aria-pressed", b.dataset.hint === st.hint),
        );
        ov.querySelector(".dcr-sw").setAttribute("aria-checked", st.audio);
      };
      const done = (ok) => {
        document.removeEventListener("keydown", onKey, true);
        ov.remove();
        if (ok) {
          store.set(st);
          resolve({ ...st });
        } else resolve(null);
      };
      const onKey = (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          done(false);
        } else if (
          e.key === "Enter" &&
          !e.target.closest?.(".dcr-opt,.dcr-seg button,.dcr-sw")
        ) {
          e.preventDefault();
          e.stopPropagation();
          done(true);
        }
      };
      ov.addEventListener("click", (e) => {
        const t = e.target.closest("button");
        if (!t) {
          if (e.target === ov) done(false);
          return;
        }
        if (t.dataset.surface) st.surface = t.dataset.surface;
        else if (t.dataset.hint) st.hint = t.dataset.hint;
        else if (t.classList.contains("dcr-sw")) st.audio = !st.audio;
        else if (t.dataset.act) return done(t.dataset.act === "ok");
        sync();
      });
      document.addEventListener("keydown", onKey, true);
      sync();
      document.body.appendChild(ov);
      ov.querySelector("[data-act=ok]").focus();
    });

  let liveBar = null;
  const showLive = (stream, vt, choice) => {
    ensureCss();
    if (liveBar) liveBar.remove();
    const bar = document.createElement("div");
    bar.className = "dcr-live";
    bar.style.setProperty("--x", "-50%");
    const what = choice.surface === "window" ? "Fenster" : "Bildschirm";
    const name = (vt.label || "").replace(/^(screen|window):\S*\s*/i, "");
    bar.innerHTML = `<i></i><span>Live · ${what}</span>${name ? '<span class="n"></span>' : ""}<span class="tm">0:00</span><button>Beenden</button>`;
    if (name) bar.querySelector(".n").textContent = name;
    const t0 = Date.now();
    const tm = bar.querySelector(".tm");
    const iv = setInterval(() => {
      const s = Math.floor((Date.now() - t0) / 1000);
      tm.textContent = `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
    }, 1000);
    const end = () => {
      clearInterval(iv);
      bar.remove();
      if (liveBar === bar) liveBar = null;
    };
    bar.querySelector("button").onclick = () => {
      stream.getTracks().forEach((t) => {
        t.stop();
        t.dispatchEvent(new Event("ended"));
      });
      end();
    };
    vt.addEventListener("ended", end);
    document.body.appendChild(bar);
    liveBar = bar;
  };

  md.getDisplayMedia = async (c = {}) => {
    const choice = await openPicker();
    if (!choice)
      throw new DOMException(
        "Bildschirmfreigabe abgebrochen",
        "NotAllowedError",
      );
    const video = c.video && typeof c.video === "object" ? { ...c.video } : {};
    video.displaySurface = choice.surface;
    const opts = {
      ...c,
      video,
      selfBrowserSurface: "exclude",
      surfaceSwitching: "include",
      monitorTypeSurfaces: choice.surface === "monitor" ? "include" : "exclude",
    };
    if (choice.audio) {
      opts.audio =
        c.audio && typeof c.audio === "object"
          ? c.audio
          : {
              echoCancellation: false,
              noiseSuppression: false,
              autoGainControl: false,
            };
      opts.systemAudio = "include";
    } else {
      opts.audio = false;
    }
    const stream = await orig(opts);
    const vt = stream.getVideoTracks()[0];
    if (vt) {
      try {
        vt.contentHint = choice.hint;
      } catch {}
      showLive(stream, vt, choice);
    }
    return stream;
  };
})();
