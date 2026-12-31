// vanGogh's script in a live app's pages (Interact mode; crates/vangogh-server/src/live.rs adds it
// first in every page's <head>). It does nothing unless the page is in a vanGogh frame: an iframe
// named "vangogh-live:<frameId>".
//  · Each frame keeps its own localStorage/sessionStorage, so two screens of one app (desktop,
//    phone) never share a theme, a draft or a login kept in storage.
//  · It tells vanGogh where the page is (route, title), what fails (errors), and hands back what
//    belongs to the canvas: ⌘/Ctrl + wheel and pinch (zoom), Space held (the hand), Esc (leave).
//  · For vanGogh's Comment tool it picks elements (a click picks instead of pressing) and says
//    where commented elements are now, so their pins sit on them.
//  · Messages go only to the window that greeted it ("hello"), at that window's origin.
(() => {
  // Read now: it's only set while this script first runs.
  const me = document.currentScript;
  const PREFIX = "vangogh-live:";
  if (window.parent === window || !String(window.name).startsWith(PREFIX)) return;
  if (window.__vangoghLive) return;
  const fid = String(window.name).slice(PREFIX.length);
  window.__vangoghLive = { fid };

  // 1. Messages to vanGogh, once it has said hello (until then they wait).
  let parentOrigin = null;
  const waiting = [];
  const post = (m) => {
    const msg = { vangogh: "live", fid, ...m };
    if (!parentOrigin) {
      if (waiting.length < 200) waiting.push(msg);
      return;
    }
    try { window.parent.postMessage(msg, parentOrigin); } catch { /* vanGogh went away */ }
  };
  addEventListener("message", (e) => {
    if (e.source !== window.parent || !e.data || e.data.vangogh !== "live") return;
    if (e.data.type === "hello") {
      parentOrigin = e.origin;
      for (const m of waiting.splice(0)) { try { window.parent.postMessage(m, parentOrigin); } catch { /* gone */ } }
      post({ type: "ready", ...where() });
    }
  });

  // 2. Storage of its own.
  const NS = `vangogh:${fid}:`;
  const SP = Storage.prototype;
  const raw = { get: SP.getItem, set: SP.setItem, del: SP.removeItem, key: SP.key, clear: SP.clear };
  const stores = [];
  try { stores.push(window.localStorage); } catch { /* blocked */ }
  try { stores.push(window.sessionStorage); } catch { /* blocked */ }
  const mine = (s) => stores.includes(s);
  const ownKeys = (s) => {
    const out = [];
    const n = Object.getOwnPropertyDescriptor(SP, "length").get.call(s);
    for (let i = 0; i < n; i++) { const k = raw.key.call(s, i); if (k && k.startsWith(NS)) out.push(k.slice(NS.length)); }
    return out;
  };
  SP.getItem = function (k) { return raw.get.call(this, mine(this) ? NS + k : k); };
  SP.setItem = function (k, v) { return raw.set.call(this, mine(this) ? NS + k : k, v); };
  SP.removeItem = function (k) { return raw.del.call(this, mine(this) ? NS + k : k); };
  SP.key = function (i) { return mine(this) ? (ownKeys(this)[i] ?? null) : raw.key.call(this, i); };
  SP.clear = function () {
    if (!mine(this)) return raw.clear.call(this);
    for (const k of ownKeys(this)) raw.del.call(this, NS + k);
  };
  const len = Object.getOwnPropertyDescriptor(SP, "length");
  Object.defineProperty(SP, "length", { configurable: true, get() { return mine(this) ? ownKeys(this).length : len.get.call(this); } });

  // 3. Where it is: the route as vanGogh names it, on every navigation (links, history, hash).
  const where = () => ({ path: location.pathname + location.search + location.hash, title: document.title });
  let last = "";
  const nav = () => {
    const w = where();
    const key = w.path + "\n" + w.title;
    if (key !== last) { last = key; post({ type: "nav", ...w }); }
  };
  for (const m of ["pushState", "replaceState"]) {
    const orig = history[m];
    history[m] = function (...a) { const r = orig.apply(this, a); queueMicrotask(nav); return r; };
  }
  addEventListener("popstate", nav);
  addEventListener("hashchange", nav);
  addEventListener("load", () => { nav(); post({ type: "loaded" }); });
  document.addEventListener("DOMContentLoaded", () => {
    const t = document.querySelector("title");
    if (t) new MutationObserver(nav).observe(t, { childList: true, characterData: true, subtree: true });
  });

  // 4. What belongs to the canvas.
  addEventListener("wheel", (e) => {
    if (!(e.ctrlKey || e.metaKey)) return;
    e.preventDefault();
    post({ type: "wheel", x: e.clientX, y: e.clientY, dy: e.deltaY, mode: e.deltaMode });
  }, { passive: false, capture: true });
  const typing = (el) => !!el && !!el.closest && !!el.closest("input, textarea, select, [contenteditable]:not([contenteditable=false])");
  let space = false;
  addEventListener("keydown", (e) => {
    if (e.code === "Space" && !typing(e.target) && !e.metaKey && !e.ctrlKey && !e.altKey) {
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!space) { space = true; post({ type: "space", down: true }); }
      return;
    }
    // Esc the app didn't use (closing its own dialog uses it) leaves the frame.
    if (e.key === "Escape") setTimeout(() => { if (!e.defaultPrevented) post({ type: "esc" }); }, 0);
  }, true);
  addEventListener("keyup", (e) => {
    if (e.code === "Space" && space) {
      e.preventDefault();
      e.stopImmediatePropagation();
      space = false;
      post({ type: "space", down: false });
    }
  }, true);
  addEventListener("blur", () => { if (space) { space = false; post({ type: "space", down: false }); } });
  addEventListener("pointerdown", () => post({ type: "focus" }), true);

  // 5. Comments (vanGogh's Comment tool): picking an element, and where commented ones are now.
  let picking = false;
  let hl = null;
  const highlight = (el) => {
    if (!hl) {
      hl = document.createElement("div");
      hl.setAttribute("data-vangogh-live", "");
      hl.style.cssText = "position:fixed;z-index:2147483647;pointer-events:none;border:2px solid #0d99ff;background:rgba(13,153,255,.08);border-radius:2px;box-sizing:border-box;transition:all 60ms ease-out";
      document.documentElement.appendChild(hl);
    }
    if (!el) { hl.style.display = "none"; return; }
    const r = el.getBoundingClientRect();
    Object.assign(hl.style, { display: "block", left: `${r.left - 2}px`, top: `${r.top - 2}px`, width: `${r.width + 4}px`, height: `${r.height + 4}px` });
  };
  const pickable = (el) => el && el.nodeType === 1 && !el.hasAttribute("data-vangogh-live") ? el : null;
  addEventListener("message", (e) => {
    if (e.source !== window.parent || !e.data || e.data.vangogh !== "live") return;
    if (e.data.type === "pick") {
      picking = !!e.data.on;
      document.documentElement.style.cursor = picking ? "crosshair" : "";
      if (!picking) highlight(null);
    } else if (e.data.type === "track") {
      tracked = Array.isArray(e.data.items) ? e.data.items : [];
      sendPins();
    }
  });
  addEventListener("pointermove", (e) => { if (picking) highlight(pickable(e.target)); }, true);
  addEventListener("pointerleave", () => picking && highlight(null), true);
  document.addEventListener("mouseleave", () => picking && highlight(null));
  // While picking, presses don't reach the app: a click picks.
  for (const type of ["pointerdown", "mousedown", "pointerup", "mouseup", "touchstart", "dblclick", "contextmenu"]) {
    addEventListener(type, (e) => { if (picking) { e.preventDefault(); e.stopImmediatePropagation(); } }, true);
  }
  addEventListener("click", (e) => {
    if (!picking) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const el = pickable(e.target);
    if (!el) return;
    const r = el.getBoundingClientRect();
    const frac = (v, a, len) => (len > 0 ? Math.min(1, Math.max(0, (v - a) / len)) : 0.5);
    post({
      type: "picked",
      x: e.clientX,
      y: e.clientY,
      target: {
        ...where(),
        selector: selectorOf(el),
        label: labelOf(el),
        text: (el.innerText || el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 500),
        html: htmlOf(el),
        at: { x: frac(e.clientX, r.left, r.width), y: frac(e.clientY, r.top, r.height) },
        viewport: { x: innerWidth, y: innerHeight },
      },
    });
  }, true);

  /** A selector that finds this element again: ids and test ids first, else its place under the nearest one. */
  function selectorOf(el) {
    const esc = (s) => (window.CSS && CSS.escape ? CSS.escape(s) : s.replace(/[^\w-]/g, "\\$&"));
    const unique = (sel) => { try { return document.querySelectorAll(sel).length === 1; } catch { return false; } };
    const parts = [];
    for (let n = el; n && n.nodeType === 1 && n !== document.documentElement; n = n.parentElement) {
      for (const a of ["data-testid", "data-test", "data-cy"]) {
        const v = n.getAttribute(a);
        if (v && unique(`[${a}="${v.replace(/"/g, '\\"')}"]`)) { parts.unshift(`[${a}="${v.replace(/"/g, '\\"')}"]`); return parts.join(" > "); }
      }
      if (n.id && unique(`#${esc(n.id)}`)) { parts.unshift(`#${esc(n.id)}`); return parts.join(" > "); }
      const tag = n.tagName.toLowerCase();
      if (tag === "body") { parts.unshift("body"); break; }
      const same = n.parentElement ? [...n.parentElement.children].filter((c) => c.tagName === n.tagName) : [n];
      parts.unshift(same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(n) + 1})` : tag);
    }
    return parts.join(" > ");
  }
  /** `button “Save”`, `input “Email”`, `img “Logo”`, `div.card`. */
  function labelOf(el) {
    const tag = el.tagName.toLowerCase();
    const name = (el.getAttribute("aria-label") || el.getAttribute("alt") || el.getAttribute("title") || el.getAttribute("placeholder") || (el.innerText || el.textContent || "")).trim().replace(/\s+/g, " ");
    if (name) return `${tag} “${name.length > 40 ? name.slice(0, 40) + "…" : name}”`;
    const cls = typeof el.className === "string" ? el.className.trim().split(/\s+/)[0] : "";
    return cls ? `${tag}.${cls}` : tag;
  }
  /** Its HTML, short: the opening tag and some of what's inside. */
  function htmlOf(el) {
    const html = el.outerHTML || "";
    if (html.length <= 600) return html;
    const open = html.slice(0, html.indexOf(">") + 1).slice(0, 400);
    const text = (el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 120);
    return `${open}${text ? text + "…" : "…"}</${el.tagName.toLowerCase()}>`;
  }

  // Where tracked elements are now (vanGogh draws their comment pins there), on every layout change.
  let tracked = [];
  let pinsRaf = 0;
  const sendPins = () => {
    if (pinsRaf || !tracked.length) return;
    pinsRaf = requestAnimationFrame(() => {
      pinsRaf = 0;
      const here = location.pathname;
      post({
        type: "pins",
        items: tracked.map((t) => {
          let el = null;
          try { el = new URL(t.path, location.href).pathname === here ? document.querySelector(t.selector) : null; } catch { el = null; }
          if (!el || !el.getClientRects().length) return { id: t.id, x: null, y: null };
          const r = el.getBoundingClientRect();
          return { id: t.id, x: r.left + r.width * (t.at?.x ?? 0.5), y: r.top + r.height * (t.at?.y ?? 0.5) };
        }),
      });
    });
  };
  addEventListener("scroll", sendPins, true);
  addEventListener("resize", sendPins);
  addEventListener("transitionend", sendPins, true);
  document.addEventListener("DOMContentLoaded", () => {
    new MutationObserver(sendPins).observe(document.documentElement, { subtree: true, childList: true, attributes: true, attributeFilter: ["hidden", "class", "style", "open"] });
  });

  // 6. Pages served as files (no dev server reloads them): follow the folder's changes. Style
  //    sheets are swapped in place (the page keeps its state); any other change reloads it.
  if (me && me.hasAttribute("data-watch") && window.EventSource) {
    const es = new EventSource("/__vangogh/changes");
    es.onmessage = (e) => {
      let paths = [];
      try { paths = JSON.parse(e.data).paths || []; } catch { /* not ours */ }
      if (!paths.length) return;
      if (paths.every((p) => /\.css$/i.test(p))) {
        for (const l of document.querySelectorAll('link[rel="stylesheet"]')) {
          const u = new URL(l.href, location.href);
          if (u.origin !== location.origin) continue;
          u.searchParams.set("vangoghv", String(Date.now()));
          l.href = u.toString();
        }
      } else {
        location.reload();
      }
    };
  }

  // 7. Errors, shown on the frame.
  addEventListener("error", (e) => {
    if (e.target && e.target !== window && e.target.tagName) post({ type: "error", message: `Couldn't load ${e.target.src || e.target.href || e.target.tagName.toLowerCase()}` });
    else post({ type: "error", message: String(e.message || "Script error"), source: String(e.filename || "").replace(location.origin, ""), line: e.lineno || 0 });
  }, true);
  addEventListener("unhandledrejection", (e) => post({ type: "error", message: String((e.reason && e.reason.message) || e.reason) }));
})();
