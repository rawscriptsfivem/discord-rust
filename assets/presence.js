(() => {
  const D = window.__dcr;
  if (!D || D.rpc) return;

  let dispatcher = null;
  const isDispatcher = (v) =>
    v &&
    typeof v === "object" &&
    typeof v.dispatch === "function" &&
    typeof v.subscribe === "function" &&
    typeof v.unsubscribe === "function" &&
    typeof v.register === "function";
  const findDispatcher = () => {
    if (dispatcher) return dispatcher;
    const chunk = window.webpackChunkdiscord_app;
    if (!chunk || typeof chunk.push !== "function") return null;
    let req;
    try {
      chunk.push([
        [Symbol("dcr")],
        {},
        (r) => {
          req = r;
        },
      ]);
      chunk.pop();
    } catch {
      return null;
    }
    if (!req || !req.c) return null;
    for (const id in req.c) {
      const ex = req.c[id] && req.c[id].exports;
      if (!ex) continue;
      try {
        if (isDispatcher(ex)) return (dispatcher = ex);
        for (const k in ex) {
          let v;
          try {
            v = ex[k];
          } catch {
            continue;
          }
          if (isDispatcher(v)) return (dispatcher = v);
        }
      } catch {}
    }
    return null;
  };

  const pending = new Map();
  const flush = () => {
    if (!pending.size) return;
    const d = findDispatcher();
    if (!d) return;
    for (const p of pending.values()) {
      try {
        d.dispatch(p);
      } catch {}
    }
    pending.clear();
  };
  setInterval(flush, 2000);
  const send = (socketId, activity, pid) => {
    pending.set(socketId, {
      type: "LOCAL_ACTIVITY_UPDATE",
      socketId,
      pid: pid || 0,
      activity,
    });
    flush();
  };

  let enabled = true;
  const active = new Map();

  const apps = new Map();
  const appInfo = (id) => {
    if (!apps.has(id)) {
      apps.set(
        id,
        (async () => {
          const out = { name: null, assets: {} };
          try {
            const r = await fetch(`/api/v9/oauth2/applications/${id}/rpc`);
            if (r.ok) out.name = (await r.json()).name;
          } catch {}
          try {
            const r = await fetch(`/api/v9/oauth2/applications/${id}/assets`);
            if (r.ok) for (const a of await r.json()) out.assets[a.name] = a.id;
          } catch {}
          return out;
        })(),
      );
    }
    return apps.get(id);
  };

  D.rpc = async (ev) => {
    if (!enabled) return;
    const sid = "rpc:" + ev.socket;
    if (ev.closed || !ev.activity) {
      if (active.has(sid)) {
        send(sid, null, active.get(sid));
        active.delete(sid);
      }
      return;
    }
    const a = JSON.parse(JSON.stringify(ev.activity));
    const info = await appInfo(ev.client_id);
    a.application_id = ev.client_id;
    a.name = a.name || info.name || "Spiel";
    a.type = a.type ?? 0;
    if (a.timestamps)
      for (const k in a.timestamps) {
        const v = a.timestamps[k];
        if (typeof v === "number" && v > 0 && v < 1e12)
          a.timestamps[k] = Math.floor(v * 1000);
      }
    if (Array.isArray(a.buttons)) {
      a.metadata = {
        ...(a.metadata || {}),
        button_urls: a.buttons.map((b) => b.url),
      };
      a.buttons = a.buttons.map((b) => b.label);
    }
    if (a.instance) {
      a.flags = (a.flags || 0) | 1;
    }
    delete a.instance;
    if (a.assets)
      for (const k of ["large_image", "small_image"]) {
        const v = a.assets[k];
        if (!v) continue;
        if (/^https?:\/\//i.test(v)) delete a.assets[k];
        else if (info.assets[v]) a.assets[k] = info.assets[v];
      }
    active.set(sid, ev.pid);
    send(sid, a, ev.pid);
  };

  let index = null,
    loading = null;
  const loadIndex = () =>
    loading ||
    (loading = fetch("/api/v9/applications/detectable")
      .then((r) => (r.ok ? r.json() : Promise.reject(r.status)))
      .then((list) => {
        const idx = new Map();
        for (const app of list)
          for (const ex of app.executables || []) {
            if (ex.os !== "win32" || !ex.name) continue;
            let n = ex.name.toLowerCase().replace(/\\/g, "/");
            const exact = n.startsWith(">");
            if (exact) n = n.slice(1);
            const base = n.split("/").pop();
            if (!idx.has(base)) idx.set(base, []);
            idx.get(base).push({ app, n, exact });
          }
        index = idx;
      })
      .catch(() => {
        loading = null;
      }));

  const running = new Map();
  D.procs = async (procs) => {
    if (!enabled) return;
    await loadIndex();
    if (!index) return;
    const found = new Map();
    for (const [pid, path] of procs) {
      const base = path.split("/").pop();
      const cands = index.get(base);
      if (!cands) continue;
      for (const c of cands) {
        const hit = c.exact
          ? base === c.n
          : path === c.n || path.endsWith("/" + c.n);
        if (hit) {
          found.set(c.app.id, { app: c.app, pid });
          break;
        }
      }
    }
    for (const [id, { app, pid }] of found) {
      if (running.has(id)) continue;
      running.set(id, pid);
      send(
        "game:" + id,
        {
          application_id: id,
          name: app.name,
          type: 0,
          flags: 0,
          timestamps: { start: Date.now() },
        },
        pid,
      );
    }
    for (const [id, pid] of running) {
      if (found.has(id)) continue;
      running.delete(id);
      send("game:" + id, null, pid);
    }
  };

  D.setPresenceEnabled = (on) => {
    enabled = !!on;
    if (enabled) return;
    for (const [sid, pid] of active) send(sid, null, pid);
    for (const [id, pid] of running) send("game:" + id, null, pid);
    active.clear();
    running.clear();
  };
})();
