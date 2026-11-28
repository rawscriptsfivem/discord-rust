(() => {
  if (window.__dcrPrivacy) return;
  window.__dcrPrivacy = true;

  const TRACKING = [
    /\/api\/v\d+\/science\b/,
    /\/api\/v\d+\/metrics\b/,
    /\/api\/v\d+\/track\b/,
    /\/error-reporting-proxy\//,
    /sentry\.io\//,
  ];
  const TOKEN =
    /(?<![\w-])(?!eyJ)[\w-]{24,28}\.[\w-]{6}\.[\w-]{25,110}(?![\w-])|mfa\.[\w-]{80,}/;
  const MESSAGE = /\/api\/v\d+\/channels\/\d+\/messages(\/\d+)?$/;

  const urlOf = (u) => {
    try {
      return String(u instanceof Request ? u.url : u);
    } catch {
      return "";
    }
  };
  const isTracking = (u) => TRACKING.some((r) => r.test(urlOf(u)));
  const hasToken = (body) => typeof body === "string" && TOKEN.test(body);

  let toastEl = null;
  const toast = (text) => {
    if (!document.body) return;
    if (!toastEl) {
      toastEl = document.createElement("div");
      toastEl.style.cssText =
        "position:fixed;top:16px;left:50%;transform:translateX(-50%);z-index:2147483647;max-width:520px;" +
        "padding:12px 16px;border-radius:12px;background:#1e1f22;border:1px solid #ff4a4a;color:#f2f2f4;" +
        'font:600 13.5px/1.4 "gg sans","Segoe UI",sans-serif;box-shadow:0 10px 30px rgba(0,0,0,.45);pointer-events:none';
      document.body.appendChild(toastEl);
    }
    toastEl.textContent = text;
    toastEl.style.display = "block";
    clearTimeout(toastEl.__t);
    toastEl.__t = setTimeout(() => (toastEl.style.display = "none"), 6000);
  };
  const TOKEN_WARNING =
    "🛡️ Blockiert: Das sieht aus wie ein Discord-Token. Wer deinen Token hat, hat deinen Account – gib ihn niemals weiter.";

  const origFetch = window.fetch;
  window.fetch = function (input, init) {
    if (isTracking(input))
      return Promise.resolve(new Response(null, { status: 204 }));
    if (MESSAGE.test(urlOf(input)) && init && hasToken(init.body)) {
      toast(TOKEN_WARNING);
      return Promise.reject(new TypeError("blocked"));
    }
    return origFetch.apply(this, arguments);
  };

  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    this.__dcrUrl = urlOf(url);
    if (isTracking(url))
      return origOpen.call(this, "GET", "data:application/json,{}", ...rest);
    return origOpen.call(this, method, url, ...rest);
  };
  XMLHttpRequest.prototype.send = function (body) {
    if (MESSAGE.test(this.__dcrUrl || "") && hasToken(body)) {
      toast(TOKEN_WARNING);
      this.abort();
      return;
    }
    return origSend.apply(this, arguments);
  };

  const origBeacon =
    navigator.sendBeacon && navigator.sendBeacon.bind(navigator);
  if (origBeacon) {
    navigator.sendBeacon = (url, data) =>
      isTracking(url) ? true : origBeacon(url, data);
  }

  document.addEventListener(
    "paste",
    (e) => {
      const text = e.clipboardData && e.clipboardData.getData("text");
      if (text && TOKEN.test(text)) {
        e.preventDefault();
        e.stopImmediatePropagation();
        toast(TOKEN_WARNING);
      }
    },
    true,
  );
})();
