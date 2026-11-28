(() => {
  const md = navigator.mediaDevices;
  if (!md || !md.getDisplayMedia || window.__dcrShare) return;
  window.__dcrShare = true;
  const D = (window.__dcr = window.__dcr || {});
  const post = (m) => {
    try {
      window.ipc.postMessage(m);
    } catch {}
  };
  const log = (tag, data) =>
    post("log:" + tag + " " + JSON.stringify(data ?? null));
  const orig = md.getDisplayMedia.bind(md);
  const canNative =
    typeof MediaStreamTrackGenerator === "function" &&
    typeof VideoFrame === "function" &&
    !!(window.chrome && chrome.webview);

  const store = {
    get() {
      try {
        return JSON.parse(localStorage.getItem("dcr-share2") || "{}");
      } catch {
        return {};
      }
    },
    set(v) {
      try {
        localStorage.setItem("dcr-share2", JSON.stringify(v));
      } catch {}
    },
  };

  const bufs = new Map();
  let active = null;
  let listWaiter = null;

  if (canNative) {
    chrome.webview.addEventListener("sharedbufferreceived", (e) => {
      const d = e.additionalData || {};
      if (d.type === "audio") return;
      bufs.clear();
      bufs.set(d.generation, { buf: e.getBuffer(), ...d });
    });
  }

  D.shareList = (list) => {
    if (listWaiter) listWaiter(list);
    listWaiter = null;
  };

  D.frame = (generation, slot, ts) => {
    const a = active;
    if (!a) return;
    const b = bufs.get(generation);
    if (!b) return;
    if (a.writer.desiredSize !== null && a.writer.desiredSize <= 0) return;
    const size = b.w * b.h * 4;
    let vf;
    try {
      vf = new VideoFrame(new Uint8Array(b.buf, slot * size, size), {
        format: "BGRX",
        codedWidth: b.w,
        codedHeight: b.h,
        timestamp: ts,
      });
    } catch (e) {
      log("frame-error", String(e));
      return;
    }
    a.w = b.w;
    a.h = b.h;
    a.writer.write(vf).catch(() => {});
    if (a.onFirst) {
      a.onFirst();
      a.onFirst = null;
    }
  };

  const stopActive = (fromNative) => {
    const a = active;
    if (!a) return;
    active = null;
    if (D.stopSystemAudio) D.stopSystemAudio();
    if (!fromNative) post("share:stop");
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
  D.shareEnded = () => stopActive(true);

  const sp = RTCRtpSender.prototype.setParameters;
  RTCRtpSender.prototype.setParameters = function (p, ...rest) {
    if (this.track && this.track.kind === "video" && active) {
      log("sender-params", (p && p.encodings) || null);
    }
    return sp.call(this, p, ...rest);
  };

  const ICON = {
    monitor:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3.5" width="19" height="13" rx="2.5"/><path d="M8 20.5h8M12 16.5v4"/></svg>',
    window:
      '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="M2.5 8.5h19"/></svg>',
  };

  const CSS = `
  .dcr-ov{position:fixed;inset:0;z-index:2147483646;display:grid;place-items:center;
    background:rgba(8,8,10,.62);backdrop-filter:blur(6px);animation:dcrf .14s ease-out}
  .dcr-card{width:min(600px,calc(100vw - 32px));max-height:calc(100vh - 48px);display:flex;flex-direction:column;
    color:#ececef;font-family:"gg sans","Segoe UI",system-ui,sans-serif;
    background:linear-gradient(180deg,#232428,#1b1c1f);border:1px solid rgba(255,255,255,.07);border-radius:18px;
    box-shadow:0 24px 80px rgba(0,0,0,.55);padding:22px;animation:dcrs .18s cubic-bezier(.2,.9,.3,1.2)}
  .dcr-h{display:flex;align-items:center;gap:12px}
  .dcr-badge{width:34px;height:34px;border-radius:10px;display:grid;place-items:center;color:#fff;
    background:linear-gradient(135deg,#ff4a4a,#b0001c);box-shadow:0 4px 14px rgba(220,20,40,.45)}
  .dcr-badge svg{width:19px;height:19px}
  .dcr-t{font-size:18px;font-weight:700}
  .dcr-tabs{display:grid;grid-template-columns:1fr 1fr;gap:4px;background:#1a1b1e;border-radius:12px;padding:4px;margin:18px 0 12px}
  .dcr-tabs button,.dcr-seg button{all:unset;cursor:pointer;display:flex;align-items:center;justify-content:center;gap:8px;
    padding:9px;border-radius:9px;font-size:13px;font-weight:600;color:#a3a6ad;transition:all .12s ease}
  .dcr-tabs button svg{width:16px;height:16px}
  .dcr-tabs button[aria-selected=true],.dcr-seg button[aria-pressed=true]{background:#2f3036;color:#fff;box-shadow:0 2px 8px rgba(0,0,0,.3)}
  .dcr-tabs button:focus-visible,.dcr-seg button:focus-visible{outline:2px solid #ff5a5a}
  .dcr-list{overflow:auto;display:grid;gap:6px;min-height:120px;max-height:340px;padding-right:2px}
  .dcr-item{all:unset;cursor:pointer;display:flex;align-items:center;gap:12px;padding:11px 13px;border-radius:12px;
    background:#2a2b30;border:1.5px solid transparent;transition:all .1s ease}
  .dcr-item:hover{background:#303137}
  .dcr-item:focus-visible{outline:2px solid #ff5a5a;outline-offset:1px}
  .dcr-item[aria-pressed=true]{border-color:#ff4a4a;background:linear-gradient(180deg,rgba(255,74,74,.14),rgba(255,74,74,.05))}
  .dcr-item svg{width:22px;height:22px;flex:none;color:#c9cbd0}
  .dcr-item[aria-pressed=true] svg{color:#ff6b6b}
  .dcr-item div{min-width:0;flex:1}
  .dcr-item b{display:block;font-size:13.5px;font-weight:650;white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
  .dcr-item span{font-size:12px;color:#9a9da5}
  .dcr-item i{font-style:normal;font-size:10.5px;font-weight:700;letter-spacing:.06em;padding:3px 7px;border-radius:6px;
    background:rgba(255,74,74,.16);color:#ff8a8a}
  .dcr-empty{color:#8d9099;font-size:13px;text-align:center;padding:30px 0}
  .dcr-row{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:14px}
  .dcr-lbl{font-size:11px;font-weight:700;letter-spacing:.08em;text-transform:uppercase;color:#8d9099}
  .dcr-seg{display:grid;grid-template-columns:1fr 1fr;gap:4px;background:#1a1b1e;border-radius:10px;padding:3px;min-width:170px}
  .dcr-seg button{padding:7px 12px}
  .dcr-sw{all:unset;cursor:pointer;width:40px;height:24px;border-radius:999px;background:#4a4c54;position:relative;transition:background .15s}
  .dcr-sw::after{content:"";position:absolute;top:3px;left:3px;width:18px;height:18px;border-radius:50%;background:#fff;transition:transform .15s}
  .dcr-sw[aria-checked=true]{background:#e8283c}.dcr-sw[aria-checked=true]::after{transform:translateX(16px)}
  .dcr-sw:focus-visible{outline:2px solid #ff5a5a;outline-offset:2px}
  .dcr-f{display:flex;align-items:center;justify-content:space-between;gap:12px;margin-top:18px}
  .dcr-link{all:unset;cursor:pointer;font-size:12px;color:#8d9099;text-decoration:underline;text-underline-offset:3px}
  .dcr-link:hover{color:#c9cbd0}
  .dcr-btns{display:flex;gap:8px}
  .dcr-b{all:unset;cursor:pointer;padding:10px 18px;border-radius:10px;font-size:13.5px;font-weight:650;transition:all .12s ease}
  .dcr-b.g{color:#d0d2d6}.dcr-b.g:hover{background:#2c2d32}
  .dcr-b.p{color:#fff;background:linear-gradient(180deg,#ff4545,#d1112b);box-shadow:0 4px 16px rgba(220,20,40,.4)}
  .dcr-b.p[disabled]{opacity:.45;cursor:default;box-shadow:none}
  .dcr-b:focus-visible,.dcr-link:focus-visible{outline:2px solid #ff8a8a;outline-offset:2px}
  @keyframes dcrf{from{opacity:0}}@keyframes dcrs{from{opacity:0;transform:translateY(6px) scale(.98)}}
  @media (prefers-reduced-motion:reduce){.dcr-ov,.dcr-card{animation:none}}`;

  let cssDone = false;
  const ensureCss = () => {
    if (cssDone) return;
    const s = document.createElement("style");
    s.textContent = CSS;
    document.head.appendChild(s);
    cssDone = true;
  };

  const esc = (s) =>
    String(s).replace(
      /[&<>"']/g,
      (c) =>
        ({
          "&": "&amp;",
          "<": "&lt;",
          ">": "&gt;",
          '"': "&quot;",
          "'": "&#39;",
        })[c],
    );

  const requestList = () =>
    new Promise((resolve) => {
      listWaiter = resolve;
      post("share:list");
      setTimeout(() => {
        if (listWaiter === resolve) {
          listWaiter = null;
          resolve({ monitors: [], windows: [] });
        }
      }, 3000);
    });

  const openPicker = (list) =>
    new Promise((resolve) => {
      ensureCss();
      const saved = store.get();
      const st = {
        tab: "monitor",
        sel: null,
        fps: saved.fps || 60,
        audio: saved.audio !== false,
      };
      const prim = list.monitors.find((m) => m.primary) || list.monitors[0];
      if (prim) st.sel = { kind: "monitor", id: prim.id };
      const ov = document.createElement("div");
      ov.className = "dcr-ov";
      ov.innerHTML = `
        <div class="dcr-card" role="dialog" aria-modal="true" aria-labelledby="dcr-t">
          <div class="dcr-h"><div class="dcr-badge">${ICON.monitor}</div><div class="dcr-t" id="dcr-t">Was möchtest du streamen?</div></div>
          <div class="dcr-tabs" role="tablist">
            <button role="tab" data-tab="monitor">${ICON.monitor}Bildschirme</button>
            <button role="tab" data-tab="window">${ICON.window}Fenster</button>
          </div>
          <div class="dcr-list"></div>
          <div class="dcr-row"><span class="dcr-lbl">Bildrate</span>
            <div class="dcr-seg"><button data-fps="30">30 FPS</button><button data-fps="60">60 FPS</button></div></div>
          <div class="dcr-row"><span class="dcr-lbl">Ton mitübertragen</span>
            <button class="dcr-sw" role="switch" aria-label="Ton mitübertragen" data-act="audio"></button></div>
          <div class="dcr-f">
            <button class="dcr-link" data-act="system">Windows-Auswahl (mit Ton)</button>
            <div class="dcr-btns"><button class="dcr-b g" data-act="cancel">Abbrechen</button><button class="dcr-b p" data-act="ok">Live gehen</button></div>
          </div>
        </div>`;
      const listEl = ov.querySelector(".dcr-list");
      const renderList = () => {
        const items = st.tab === "monitor" ? list.monitors : list.windows;
        if (!items.length) {
          listEl.innerHTML = `<div class="dcr-empty">Keine ${st.tab === "monitor" ? "Bildschirme" : "Fenster"} gefunden.</div>`;
          return;
        }
        listEl.innerHTML = items
          .map(
            (
              it,
            ) => `<button class="dcr-item" data-id="${it.id}">${st.tab === "monitor" ? ICON.monitor : ICON.window}
              <div><b>${esc(it.name)}</b><span>${esc(it.detail || "")}</span></div>${it.primary ? "<i>HAUPT</i>" : ""}</button>`,
          )
          .join("");
      };
      const sync = () => {
        ov.querySelectorAll("[data-tab]").forEach((b) =>
          b.setAttribute("aria-selected", b.dataset.tab === st.tab),
        );
        ov.querySelectorAll("[data-fps]").forEach((b) =>
          b.setAttribute("aria-pressed", Number(b.dataset.fps) === st.fps),
        );
        ov.querySelector(".dcr-sw").setAttribute("aria-checked", st.audio);
        ov.querySelectorAll(".dcr-item").forEach((b) =>
          b.setAttribute(
            "aria-pressed",
            !!st.sel &&
              st.sel.kind === st.tab &&
              String(st.sel.id) === b.dataset.id,
          ),
        );
        const ok = ov.querySelector("[data-act=ok]");
        if (st.sel) ok.removeAttribute("disabled");
        else ok.setAttribute("disabled", "");
      };
      const done = (result) => {
        document.removeEventListener("keydown", onKey, true);
        ov.remove();
        if (result && !result.system)
          store.set({ fps: st.fps, audio: st.audio });
        resolve(result);
      };
      const onKey = (e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          done(null);
        }
      };
      ov.addEventListener("click", (e) => {
        const t = e.target.closest("button");
        if (!t) {
          if (e.target === ov) done(null);
          return;
        }
        if (t.dataset.tab) {
          st.tab = t.dataset.tab;
          renderList();
        } else if (t.dataset.fps) st.fps = Number(t.dataset.fps);
        else if (t.dataset.id)
          st.sel = { kind: st.tab, id: Number(t.dataset.id) };
        else if (t.dataset.act === "audio") st.audio = !st.audio;
        else if (t.dataset.act === "cancel") return done(null);
        else if (t.dataset.act === "system") return done({ system: true });
        else if (t.dataset.act === "ok" && st.sel)
          return done({ ...st.sel, fps: st.fps, audio: st.audio });
        sync();
      });
      ov.addEventListener("dblclick", (e) => {
        const t = e.target.closest(".dcr-item");
        if (t)
          done({
            kind: st.tab,
            id: Number(t.dataset.id),
            fps: st.fps,
            audio: st.audio,
          });
      });
      document.addEventListener("keydown", onKey, true);
      renderList();
      sync();
      document.body.appendChild(ov);
      ov.querySelector("[data-act=ok]").focus();
    });

  md.getDisplayMedia = async (c = {}) => {
    log("discord-request", c);
    if (!canNative) return orig(c);
    const list = await requestList();
    const choice = await openPicker(list);
    if (!choice)
      throw new DOMException(
        "Bildschirmfreigabe abgebrochen",
        "NotAllowedError",
      );
    if (choice.system) return orig(c);

    stopActive(false);
    const gen = new MediaStreamTrackGenerator({ kind: "video" });
    const a = {
      gen,
      writer: gen.writable.getWriter(),
      w: 0,
      h: 0,
      fps: choice.fps,
      origStop: gen.stop.bind(gen),
      onFirst: null,
    };
    try {
      gen.contentHint = "motion";
    } catch {}
    const origSettings = gen.getSettings.bind(gen);
    gen.getSettings = () => ({
      ...origSettings(),
      width: a.w || undefined,
      height: a.h || undefined,
      frameRate: a.fps,
      displaySurface: choice.kind === "monitor" ? "monitor" : "window",
      deviceId: "dcr:" + choice.id,
    });
    gen.applyConstraints = async () => {};
    gen.stop = () => {
      if (active === a) stopActive(false);
      a.origStop();
    };
    active = a;
    const first = new Promise((res) => {
      a.onFirst = res;
      setTimeout(res, 4000);
    });
    post(
      "share:start:" +
        JSON.stringify({ kind: choice.kind, id: choice.id, fps: choice.fps }),
    );
    await first;
    log("share-started", {
      kind: choice.kind,
      fps: choice.fps,
      w: a.w,
      h: a.h,
    });
    const tracks = [gen];
    if (choice.audio && D.startSystemAudio) {
      const at = D.startSystemAudio();
      if (at) tracks.push(at);
    }
    return new MediaStream(tracks);
  };
})();
