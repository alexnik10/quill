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
function setupHeroVideo() {
  const video = document.getElementById("hero-video");
  if (!video) return;
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)");
  const play = () => { if (!reduce.matches) video.play().catch(() => {}); };
  if (reduce.matches) {
    video.removeAttribute("autoplay");
    video.pause();
  }
  if ("IntersectionObserver" in window) {
    new IntersectionObserver((entries) => {
      for (const entry of entries) entry.isIntersecting ? play() : video.pause();
    }).observe(video);
  }
  reduce.addEventListener("change", () => (reduce.matches ? video.pause() : play()));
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

// The window looks (Settings → Appearance). A look's screenshots are
// img/look-<id>-<light|dark>.webp, 2000 × 1286. Until a look's pair is in
// place, mark it `ready: false`: the panel then shows the Classic shot of
// the same theme and says so, instead of a picture of another look.
const LOOKS = {
  classic: {
    ready: false, classic: true, name: "Classic",
    desc: "Panels divided by thin lines. This is the default.",
    setting: "Settings → Appearance → Layout → Classic",
    alt: "Quill's Classic layout: the chat list, a group chat and the composer, divided by thin lines",
  },
  floating: {
    ready: false, name: "Floating",
    desc: "The chat list, the chat header and the composer become rounded cards and pills over the chat's wallpaper.",
    setting: "Settings → Appearance → Layout → Floating",
    alt: "Quill's Floating layout: rounded cards and pills over the chat wallpaper",
  },
  glass: {
    ready: false, name: "Liquid Glass",
    desc: "Floating surfaces such as menus, bars and the composer are drawn as clear glass over what's behind them. Experimental: so far tried on real hardware only on a Mac. It pauses while Reduce Transparency, high contrast or battery saving is on.",
    setting: "Settings → Appearance → Glass effects (Experimental)",
    alt: "Quill with Glass effects on: menus, bars and the composer drawn as clear glass",
  },
  compact: {
    ready: false, name: "Compact",
    desc: "Smaller controls and tighter rows and bars, so more of the chat list and the chat fit on screen.",
    setting: "Settings → Appearance → Compact mode",
    alt: "Quill in Compact mode, with smaller controls and tighter rows",
  },
  "floating-glass": {
    ready: false, name: "Floating + Glass",
    desc: "The Floating layout with Glass effects: the cards and pills over the wallpaper are drawn as glass.",
    setting: "Settings → Appearance → Layout → Floating, and Glass effects on",
    alt: "Quill's Floating layout with Glass effects: glass cards and pills over the chat wallpaper",
  },
  "floating-glass-compact": {
    ready: false, name: "Floating + Glass + Compact",
    desc: "All three together: glass cards over the wallpaper, with Compact mode's smaller controls and tighter rows.",
    setting: "Settings → Appearance → Layout → Floating, Glass effects on, Compact mode on",
    alt: "Quill with the Floating layout, Glass effects and Compact mode all on",
  },
};

function setupLooks() {
  const bar = document.getElementById("looks-bar");
  if (!bar) return;
  const tabs = [...bar.querySelectorAll("[role=tab]")];
  const themes = [...bar.querySelectorAll("[data-theme-pick]")];
  const panel = document.getElementById("look-panel");
  const img = document.getElementById("look-img");
  const note = document.getElementById("look-note");
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let theme = window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
  let current = tabs[0];

  function show() {
    const id = current.dataset.look;
    const look = LOOKS[id];
    const real = look.ready;
    const src = real ? `img/look-${id}-${theme}.webp` : `img/shot-chat-${theme}.webp`;
    const themeName = theme === "light" ? "light" : "dark";
    document.getElementById("look-name").textContent = look.name;
    document.getElementById("look-desc").textContent = look.desc;
    document.getElementById("look-setting").textContent = look.setting;
    panel.setAttribute("aria-labelledby", current.id);
    const placeholder = !real && !look.classic;
    note.hidden = !placeholder;
    note.textContent = placeholder ? `A screenshot of this look is on its way. Until then this is the Classic layout in the ${themeName} theme.` : "";
    const alt = placeholder || !real ? `${LOOKS.classic.alt}, in the ${themeName} theme` : `${look.alt}, in the ${themeName} theme`;
    const swap = () => {
      img.onerror = real ? () => { img.onerror = null; img.src = `img/shot-chat-${theme}.webp`; } : null;
      img.src = src;
      img.alt = alt;
      img.classList.remove("fading");
    };
    if (img.getAttribute("src") === src) { img.alt = alt; return; }
    if (reduce) swap();
    else {
      img.classList.add("fading");
      setTimeout(swap, 160);
    }
  }
  rovingTabs(tabs, (tab) => { current = tab; show(); }, false)(tabs[0], false);
  for (const b of themes) {
    b.addEventListener("click", () => {
      theme = b.dataset.themePick;
      for (const o of themes) o.setAttribute("aria-pressed", String(o === b));
      show();
    });
    b.setAttribute("aria-pressed", String(b.dataset.themePick === theme));
  }
  panel.setAttribute("role", "tabpanel");
  bar.hidden = false;
  show();
}

// TDLib compatibility, from data/tdlib-compat.json (written at deploy by
// scripts/tdlib_compat.py). Without it the hero pill keeps its static text
// and the section shows the SVG card.
const REPO = "https://github.com/shinycake/quill";

function meter(used, total, label) {
  const m = el("span", label ? { class: "meter", role: "img", "aria-label": label } : { class: "meter", "aria-hidden": "true" });
  const fill = el("span", { class: "meter-fill" });
  fill.style.width = `${total ? (100 * used) / total : 0}%`;
  m.append(fill);
  return m;
}

function percentText(used, total) {
  return total ? `${Math.round((100 * used) / total)}%` : "–";
}

function nameList(names, cls) {
  const ul = el("ul", { class: `names ${cls || ""}`.trim() });
  for (const n of names) ul.append(el("li", {}, el("code", {}, n)));
  return ul;
}

function domainPanel(d, data) {
  const m = d.methods;
  const u = d.updates;
  const ver = data.tdlib.version;
  const parts = [
    el("div", { class: "cp-head" },
      el("h3", {}, d.label),
      el("p", { class: "cp-pct" }, percentText(m.used, m.total), el("span", {}, " of methods used"))),
    meter(m.used, m.total, `${m.used} of ${m.total} methods used`),
    el("p", { class: "cp-counts" }, `${m.used} of ${m.total} methods sent · ${u.handled} of ${u.total} updates read`),
    el("p", { class: "cp-blurb" }, d.blurb),
  ];
  if (d.highlights.length) {
    const ul = el("ul", { class: "cp-highlights" });
    for (const h of d.highlights) ul.append(el("li", {}, h));
    parts.push(el("h4", {}, "What works"), ul);
  }
  if (d.recent.length) {
    const ul = el("ul", { class: "recent" });
    for (const r of d.recent) {
      ul.append(el("li", { class: r.used ? "on" : "off" },
        el("code", {}, r.name),
        el("span", { class: "state" }, r.used ? "used" : "not yet")));
    }
    parts.push(el("h4", {}, `New in TDLib ${ver}`), ul);
  }
  const gaps = d.gaps.unused_methods.length + d.gaps.unhandled_updates.length;
  if (gaps) {
    const det = el("details", { class: "cp-gaps" },
      el("summary", {}, `Not used yet (${gaps})`));
    if (d.gaps.unused_methods.length) det.append(el("p", {}, "Methods"), nameList(d.gaps.unused_methods));
    if (d.gaps.unhandled_updates.length) det.append(el("p", {}, "Updates"), nameList(d.gaps.unhandled_updates));
    parts.push(det);
  }
  parts.push(el("p", { class: "cp-source" }, "Matched by name: ",
    el("code", {}, d.provenance.patterns.join(" | "))));
  return parts;
}

function excludedPanel(data) {
  const parts = [
    el("div", { class: "cp-head" }, el("h3", {}, "Excluded by design")),
    el("p", { class: "cp-blurb" }, "Left out on purpose, and kept out of every total above."),
  ];
  for (const e of data.excluded) {
    const count = e.count == null ? "" : ` · ${e.methods} methods, ${e.updates} updates`;
    const block = el("div", { class: "cp-excluded" },
      el("h4", {}, e.label, el("span", {}, count)),
      el("p", {}, e.reason));
    if (e.examples.length) block.append(nameList(e.examples, "compact"));
    parts.push(block);
  }
  return parts;
}

async function renderCompat() {
  let data;
  try {
    data = await loadJSON("data/tdlib-compat.json");
  } catch {
    return;
  }
  if (!data || data.schema_version !== 1) return;
  const t = data.tdlib;
  const s = data.summary;
  document.getElementById("tdlib-pill-text").textContent = `TDLib ${t.version} · Layer ${t.mtproto_layer}`;

  const recent = data.domains.flatMap((d) => d.recent);
  const stats = document.getElementById("compat-stats");
  stats.replaceChildren(
    ...[
      ["TDLib", t.version],
      ["MTProto layer", String(t.mtproto_layer)],
      ["Client methods used", `${s.methods_used.toLocaleString("en")} of ${s.client_methods.toLocaleString("en")}`],
      ["Updates read", `${s.updates_handled} of ${s.client_updates}`],
      [`New in ${t.version}, used`, `${recent.filter((r) => r.used).length} of ${recent.length}`],
    ].map(([k, v]) => el("div", {}, el("dt", {}, k), el("dd", {}, v))),
  );

  const list = document.getElementById("compat-tabs");
  const panel = document.getElementById("compat-panel");
  const entries = data.domains.map((d) => ({ id: d.id, label: d.label, used: d.methods.used, total: d.methods.total, render: () => domainPanel(d, data) }));
  entries.push({ id: "excluded", label: "Excluded by design", excluded: true, render: () => excludedPanel(data) });
  const tabs = entries.map((e) => {
    const tab = el("button", { type: "button", role: "tab", id: `compat-tab-${e.id}`, "aria-controls": "compat-panel", class: e.excluded ? "excluded" : "" },
      el("span", { class: "ct-label" }, e.label));
    if (!e.excluded) {
      tab.append(el("span", { class: "ct-num" }, `${e.used}/${e.total}`), meter(e.used, e.total));
    }
    tab.entry = e;
    list.append(tab);
    return tab;
  });
  const select = rovingTabs(tabs, (tab) => {
    panel.replaceChildren(...tab.entry.render());
    panel.setAttribute("aria-labelledby", tab.id);
  }, true);
  select(tabs[0], false);

  const commit = (data.source.commit || "").slice(0, 7);
  const when = data.generated_at ? formatDate(data.generated_at) : "";
  const method = document.getElementById("compat-method");
  if (commit) {
    method.append(" Measured at ", el("a", { href: `${REPO}/commit/${data.source.commit}` }, el("code", {}, commit)), when ? `, ${when}.` : ".");
  }
  document.getElementById("compat-card").hidden = true;
  document.getElementById("compat-explorer").hidden = false;
}

setupCopy();
const showInstallFromHash = setupInstallTabs();
setupOsTabs(document.getElementById("agents"));
setupHeroVideo();
setupGallery();
setupLooks();
renderCompat();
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
