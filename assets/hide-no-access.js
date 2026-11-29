(() => {
  if (window.__dcrHideNoAccess) return;
  window.__dcrHideNoAccess = true;

  // Discord's obfuscated placeholder; UI may show EN or DE.
  const NO_ACCESS = /^(no access|kein zugriff)$/i;
  const isNoAccessName = (name) =>
    typeof name === "string" && NO_ACCESS.test(name.trim());

  const filterChannels = (channels) => {
    if (!channels || typeof channels !== "object") return channels;
    const res = {};
    for (const [key, maybe] of Object.entries(channels)) {
      if (!Array.isArray(maybe)) {
        res[key] = maybe;
        continue;
      }
      res[key] = maybe.filter(
        (obj) => !isNoAccessName(obj?.channel?.name),
      );
    }
    // Drop empty categories (GuildChannelStore uses "4" for category list).
    if (Array.isArray(res["4"])) {
      res["4"] = res["4"].filter((cat) => {
        const id = cat?.channel?.id;
        if (!id) return true;
        if (isNoAccessName(cat?.channel?.name)) return false;
        const kids = res[id];
        return !Array.isArray(kids) || kids.length > 0;
      });
    }
    return res;
  };

  const patchPlugin = () => {
    const p = window.Vencord?.Plugins?.plugins?.ShowHiddenChannels;
    if (!p || typeof p.resolveGuildChannels !== "function" || p.__dcrPatched) {
      return !!p?.__dcrPatched;
    }
    const orig = p.resolveGuildChannels.bind(p);
    p.resolveGuildChannels = (channels, shouldIncludeHidden) =>
      filterChannels(orig(channels, shouldIncludeHidden));
    p.__dcrPatched = true;
    return true;
  };

  // DOM fallback if the plugin patch is late or missing.
  const hideDom = () => {
    const nodes = document.querySelectorAll(
      '[class*="channel"] [class*="name"], [class*="Channel"] [class*="name"], [data-list-item-id^="channels___"]',
    );
    for (const n of nodes) {
      const text = (n.textContent || "").trim();
      if (!NO_ACCESS.test(text)) continue;
      const row =
        n.closest('[class*="containerDefault"]') ||
        n.closest('[class*="channelContainer"]') ||
        n.closest("li") ||
        n.closest('[role="listitem"]') ||
        n.parentElement;
      if (row) row.style.display = "none";
    }
  };

  let tries = 0;
  const tick = () => {
    if (patchPlugin() || ++tries > 120) {
      clearInterval(timer);
    }
  };
  const timer = setInterval(tick, 500);
  tick();

  const startDom = () => {
    hideDom();
    const obs = new MutationObserver(() => hideDom());
    obs.observe(document.body || document.documentElement, {
      childList: true,
      subtree: true,
      characterData: true,
    });
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", startDom, { once: true });
  } else {
    startDom();
  }
})();
