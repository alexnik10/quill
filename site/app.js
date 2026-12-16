"use strict";

// Release assets the pipeline publishes (see .github/workflows/release.yml).
// Each platform's card and the hero button open its install instructions.
const PLATFORMS = [
  // The first name the release has is the one the card shows: the disk image
  // and the installer arrived after the zips (2026-11).
  { id: "mac", label: "macOS", detail: "Apple Silicon · macOS 14+", assets: ["quill-macos-aarch64.dmg", "quill-macos-aarch64.zip"], panel: "mac-install" },
  { id: "win", label: "Windows", detail: "x64 · Windows 10+", assets: ["quill-windows-x86_64-setup.exe", "quill-windows-x86_64.zip"], panel: "windows-install" },
  { id: "linux", label: "Linux", detail: "x86_64 or arm64 · glibc", assets: ["quill-linux-x86_64-bundle.tar.gz"], panel: "linux-install" },
];

function el(tag, attrs = {}, ...children) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") node.className = v;
    else node.setAttribute(k, v);
  }
  for (const child of children) {
    if (child != null) node.append(child);
  }
  return node;
}

function detectPlatform() {
  const ua = navigator.userAgent;
  const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "";
  // Phones and tablets can't run Quill; iPadOS and iOS also report "Mac OS X".
  if (/iPhone|iPad|iPod|Android/i.test(ua) || navigator.maxTouchPoints > 1 && /Mac/i.test(platform)) return null;
  if (/Mac/i.test(platform) || /Mac OS X/.test(ua)) return "mac";
  if (/Win/i.test(platform) || /Windows/.test(ua)) return "win";
  if (/Linux|X11/i.test(platform) || /Linux/.test(ua)) return "linux";
  return null;
}

function formatSize(bytes) {
  if (!bytes) return "";
  return bytes >= 1e6 ? `${(bytes / 1e6).toFixed(1)} MB` : `${Math.round(bytes / 1e3)} KB`;
}

function formatDate(iso) {
  try {
    return new Date(iso).toLocaleDateString(undefined, { year: "numeric", month: "long", day: "numeric" });
  } catch {
    return iso;
  }
}

async function loadJSON(path) {
  const res = await fetch(path, { cache: "no-cache" });
  if (!res.ok) throw new Error(`${path}: ${res.status}`);
  return res.json();
}

async function renderRelease() {
  let release = null;
  try {
    release = (await loadJSON("data/release.json")).release;
  } catch {
    release = null;
  }
  if (!release || !Array.isArray(release.assets)) return;

  const current = detectPlatform();
  const grid = document.getElementById("platforms");
  let currentAsset = null;
  for (const p of PLATFORMS) {
    const asset = p.assets.map((name) => release.assets.find((a) => a.name === name)).find(Boolean);
    if (!asset) continue;
    if (p.id === current) currentAsset = { p, asset };
    const card = el(
      "a",
      { class: `plat${p.id === current ? " current" : ""}`, href: `#${p.panel}` },
      el("span", { class: "name" }, p.label),
      el("span", { class: "meta" }, `${p.detail} · ${formatSize(asset.size)}`),
      asset.sha256 ? el("span", { class: "sha", title: "SHA-256" }, `SHA-256 ${asset.sha256}`) : null,
      el("span", { class: "go" }, `Install ${release.tag}`),
    );
    grid.append(card);
  }
  if (!grid.children.length) return;

  // Install cards for files only newer releases have.
  const names = new Set(release.assets.map((a) => a.name));
  for (const card of document.querySelectorAll("[data-asset]")) card.hidden = !names.has(card.dataset.asset);
  for (const card of document.querySelectorAll("[data-asset-missing]")) card.hidden = names.has(card.dataset.assetMissing);

  document.getElementById("no-release").hidden = true;
  grid.hidden = false;

  const label = document.getElementById("hero-download-label");
  const hero = document.getElementById("hero-download");
  const meta = document.getElementById("hero-meta");
  if (currentAsset) {
    label.textContent = `Install for ${currentAsset.p.label}`;
    hero.href = `#${currentAsset.p.panel}`;
  } else {
    label.textContent = "Download";
  }
  meta.textContent = `${release.tag} · ${formatDate(release.published_at)} · Unofficial. Not affiliated with Telegram.`;

  if (release.body_html) {
    const box = document.getElementById("whatsnew");
    document.getElementById("whatsnew-title").textContent = `What's new in ${release.tag}`;
    // body_html is rendered and sanitized by GitHub's Markdown API at build time.
    document.getElementById("whatsnew-body").innerHTML = release.body_html;
    document.getElementById("whatsnew-link").href = release.html_url;
    box.hidden = false;
  }
}

function setupGallery() {
  const tabs = [...document.querySelectorAll("#screens .tabs [role=tab]")];
  const img = document.getElementById("gallery-img");
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  // Warm the cache so switching tabs doesn't flash.
  const preload = () => tabs.forEach((t) => { new Image().src = `img/${t.dataset.shot}.webp`; });
  if ("requestIdleCallback" in window) requestIdleCallback(preload);
  else setTimeout(preload, 1500);

  function select(tab, focus) {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
    }
    if (focus) tab.focus();
    const swap = () => {
      img.src = `img/${tab.dataset.shot}.webp`;
      img.alt = tab.dataset.alt;
      img.classList.remove("fading");
    };
    if (reduce) swap();
    else {
      img.classList.add("fading");
      setTimeout(swap, 180);
    }
  }
  tabs.forEach((tab, i) => {
    tab.tabIndex = i === 0 ? 0 : -1;
    tab.addEventListener("click", () => select(tab, false));
    tab.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      select(tabs[(i + step + tabs.length) % tabs.length], true);
    });
  });
}

// The hero clip only plays while it's on screen, and not at all for people
// who asked for reduced motion (they see the poster frame instead).
function hasBrowserGraphics() {
  if (typeof WebAssembly !== "object") return false;
  if ("gpu" in navigator) return true;
  try {
    const canvas = document.createElement("canvas");
    return Boolean(canvas.getContext("webgl2"));
  } catch {
    return false;
  }
}

function setupHeroDemo() {
  const screen = document.getElementById("hero-laptop-screen");
  const frame = document.getElementById("hero-demo-frame");
  const bar = document.getElementById("hero-demo-bar");
  const caption = document.getElementById("hero-demo-caption");
  const toggle = document.getElementById("hero-demo-toggle");
  if (!screen || !frame || !hasBrowserGraphics()) return;

  let tourAuto = !window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let loaded = false;

  const updateBar = (auto, text) => {
    tourAuto = Boolean(auto);
    if (caption && text) {
      caption.textContent = `Live Rust + WebGPU demo · ${text}`;
    }
    if (toggle) {
      toggle.hidden = false;
      toggle.textContent = tourAuto ? "Pause tour" : "Resume tour";
      toggle.setAttribute("aria-pressed", String(!tourAuto));
    }
  };

  const fallback = () => {
    screen.classList.remove("is-live");
    frame.hidden = true;
    frame.removeAttribute("src");
    if (bar) bar.hidden = true;
  };

  window.addEventListener("message", (event) => {
    if (event.source !== frame.contentWindow || !event.data || typeof event.data !== "object") return;
    if (event.data.type === "quill-demo-ready") {
      loaded = true;
      frame.hidden = false;
      screen.classList.add("is-live");
      if (bar) bar.hidden = false;
      updateBar(event.data.auto, event.data.caption || "Interactive");
    } else if (event.data.type === "quill-tour-status") {
      updateBar(event.data.auto, event.data.caption || "Interactive");
    } else if (event.data.type === "quill-demo-error") {
      fallback();
    }
  });

  if (toggle) {
    toggle.addEventListener("click", () => {
      if (!frame.contentWindow) return;
      frame.contentWindow.postMessage(
        { type: tourAuto ? "quill-tour-pause" : "quill-tour-resume" },
        "*",
      );
    });
  }

  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  reduce.addEventListener("change", () => {
    if (frame.contentWindow) {
      frame.contentWindow.postMessage(
        { type: "quill-reduced-motion", reduced: reduce.matches },
        "*",
      );
    }
  });

  const mount = () => {
    if (bar) bar.hidden = false;
    frame.hidden = false;
    frame.src = "demo.html";
    // If WASM fails to boot within 20s (e.g., offline or blocked), keep the crisp poster.
    setTimeout(() => {
      if (!loaded) fallback();
    }, 20000);
  };

  if ("requestIdleCallback" in window) requestIdleCallback(mount, { timeout: 600 });
  else setTimeout(mount, 100);
}

function setupCopy() {
  for (const button of document.querySelectorAll(".cmd .copy")) {
    const code = button.parentElement.querySelector("code");
    if (!code || !navigator.clipboard) {
      button.hidden = true;
      continue;
    }
    button.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(code.textContent);
        button.textContent = "Copied";
      } catch {
        button.textContent = "Select and copy";
      }
      setTimeout(() => { button.textContent = "Copy"; }, 2000);
    });
  }
}

// One panel per system at a time, the visitor's own first. `root` holds an
// .os-tabs list whose tabs name their panels. Without script every panel
// shows, each under its own heading.
function setupOsTabs(root) {
  const list = root && root.querySelector(".os-tabs");
  if (!list) return null;
  const tabs = [...list.querySelectorAll("[role=tab]")];
  const panelOf = (tab) => document.getElementById(tab.getAttribute("aria-controls"));
  function select(tab, focus) {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
      panelOf(t).setAttribute("role", "tabpanel");
      panelOf(t).hidden = !on;
    }
    if (focus) tab.focus();
  }
  tabs.forEach((tab, i) => {
    tab.addEventListener("click", () => select(tab, false));
    tab.addEventListener("keydown", (e) => {
      const to = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      select(tabs[(to + tabs.length) % tabs.length], true);
    });
  });
  root.classList.add("js-tabs");
  list.hidden = false;
  const own = detectPlatform();
  select(tabs.find((t) => t.dataset.os === own) || tabs[0], false);
  return { tabs, select };
}

// The install tabs also follow links that name a panel (#windows-install, a
// platform card, the hero button).
function setupInstallTabs() {
  const install = document.getElementById("install");
  const group = setupOsTabs(install);
  if (!group) return null;
  function fromHash(instant) {
    const tab = group.tabs.find((t) => t.getAttribute("aria-controls") === location.hash.slice(1));
    if (!tab) return false;
    group.select(tab, false);
    install.scrollIntoView({ behavior: instant === true ? "instant" : "auto" });
    return true;
  }
  fromHash();
  window.addEventListener("hashchange", fromHash);
  return fromHash;
}

// Tabs in one list that move with the arrow keys, Home and End. `onSelect`
// gets the tab; only the selected tab is in the Tab order.
function rovingTabs(tabs, onSelect, vertical) {
  function select(tab, focus) {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
    }
    if (focus) tab.focus();
    onSelect(tab);
  }
  tabs.forEach((tab, i) => {
    tab.addEventListener("click", () => select(tab, false));
    tab.addEventListener("keydown", (e) => {
      const keys = { Home: 0, End: tabs.length - 1, ArrowRight: i + 1, ArrowLeft: i - 1 };
      if (vertical) Object.assign(keys, { ArrowDown: i + 1, ArrowUp: i - 1 });
      const to = keys[e.key];
      if (to === undefined) return;
      e.preventDefault();
      select(tabs[(to + tabs.length) % tabs.length], true);
    });
  });
  return select;
}

// Highly customizable UI: featured screenshot stage switched by 3 visual cards.
function setupLooks() {
  const list = document.getElementById("look-cards");
  const panel = document.getElementById("look-panel");
  const img = document.getElementById("look-img");
  if (!list || !panel || !img) return;
  const tabs = [...list.querySelectorAll("[role=tab]")];
  if (!tabs.length) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let swapTimer = null;

  rovingTabs(tabs, (tab) => {
    const src = tab.dataset.src;
    const alt = tab.dataset.alt || "";
    panel.setAttribute("aria-labelledby", tab.id);
    if (img.getAttribute("src") === src) {
      img.alt = alt;
      return;
    }
    clearTimeout(swapTimer);
    const swap = () => {
      img.src = src;
      img.alt = alt;
      img.classList.remove("fading");
    };
    if (reduce) {
      swap();
    } else {
      img.classList.add("fading");
      swapTimer = setTimeout(swap, 150);
    }
  }, false)(tabs[0], false);
}

setupCopy();
const showInstallFromHash = setupInstallTabs();
setupOsTabs(document.getElementById("agents"));
setupHeroDemo();
setupGallery();
setupLooks();
// The release cards and notes arrive late and push the install
// panels down, so a link straight to one scrolls again once they're in,
// unless the visitor has started scrolling on their own.
let scrolledByHand = false;
for (const type of ["wheel", "touchstart", "keydown"]) {
  window.addEventListener(type, () => { scrolledByHand = true; }, { once: true, passive: true });
}
renderRelease().then(() => {
  if (showInstallFromHash && !scrolledByHand) showInstallFromHash(true);
});
