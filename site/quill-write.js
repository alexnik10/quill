"use strict";

// On load, a feather lifts off above the headline and flies to the header,
// curling as it goes, to become the feather that completes the logo's Q.
// Until then the logo shows only its ring. It is decoration: the headline is
// painted with the page and the feather never passes over it. A small script
// in the page's head hides the logo's feather before first paint; reduced
// motion skips all of this.

// The feather, drawn upright with the nib at (0, 0) and the feather
// 128 units long. `bow` bends the shaft to the right; the logo's feather has
// a bow of about 9.
function drawFeather(pen, bow) {
  const L = 128;
  const at = (s) => [bow * Math.sin(Math.PI * s) * (0.6 + 0.4 * s), -L * s];
  const tangent = (s) => {
    const a = at(Math.max(s - 1e-3, 0));
    const b = at(Math.min(s + 1e-3, 1));
    const n = Math.hypot(b[0] - a[0], b[1] - a[1]);
    return [(b[0] - a[0]) / n, (b[1] - a[1]) / n];
  };
  // A point `w` out from the shaft on one side, leaning toward the tip.
  const out = (s, w, side, lean) => {
    const c = at(s);
    const t = tangent(s);
    const n = side > 0 ? [-t[1], t[0]] : [t[1], -t[0]];
    return [c[0] + n[0] * w + t[0] * w * lean, c[1] + n[1] * w + t[1] * w * lean];
  };
  // Splits in the vane: the edge steps in sharply, then grows back out.
  const notch = (s, at, depth) => {
    let m = 1;
    for (const c of at) if (s > c && s < c + 0.07) m *= 1 - depth * (1 - (s - c) / 0.07);
    return m;
  };
  const wide = (s) => (s < 0.12 ? 0 : 24 * Math.sin(Math.PI * ((s - 0.12) / 0.88) ** 0.8) ** 0.9 * notch(s, [0.36, 0.6], 0.55));
  const narrow = (s) => (s < 0.2 ? 0 : 12 * Math.sin(Math.PI * ((s - 0.2) / 0.8) ** 0.75) ** 0.9 * notch(s, [0.45, 0.7], 0.6));
  const f = (p) => `${p[0].toFixed(2)} ${p[1].toFixed(2)}`;
  const left = [];
  const right = [];
  for (let s = 0.1; s <= 1.0001; s += 0.008) {
    left.push(f(out(s, wide(s), -1, 0.55)));
    right.push(f(out(s, narrow(s), 1, 0.6)));
  }
  const barbs = [];
  for (let s = 0.16; s < 0.96; s += 0.028) {
    for (const [side, width] of [[-1, wide], [1, narrow]]) {
      const w = width(s);
      if (w > 2) barbs.push(`M${f(out(s, w * 0.12, side, 0.2))} L${f(out(s, w * 0.9, side, 0.5))}`);
    }
  }
  const line = (from, to, fn) => {
    const pts = [];
    for (let i = from; i <= to; i++) pts.push(f(fn(i / 60)));
    return "M" + pts.join(" L");
  };
  const parts = {
    vane: `M${f(at(0.1))} L${left.join(" L")} L${f(at(1))} L${right.reverse().join(" L")} Z`,
    barbs: barbs.join(" "),
    rachis: line(4, 60, at),
    groove: line(14, 57, (s) => out(s, 0.9, 1, 0)),
    nib: `M0 0 L${f(out(0.06, 1.5, -1, 0))} L${f(out(0.06, 1.5, 1, 0))} Z`,
  };
  for (const path of pen.querySelectorAll("[data-part]")) path.setAttribute("d", parts[path.dataset.part]);
}

const ease = (p) => (p < 0.5 ? 4 * p * p * p : 1 - Math.pow(-2 * p + 2, 3) / 2);
const mix = (a, b, p) => a + (b - a) * p;

const RISE = 420;
const FLIGHT = 1100;
const START_BOW = 3;
const LOGO_BOW = 9;
const START_ANGLE = 45;
// In the icon the feather runs from its nib at (712, 850) to (400, 515)
// of 1024: 458 long, leaning 43° left of upright.
const LOGO_NIB = [712 / 1024, 850 / 1024];
const LOGO_LEN = 458 / 1024;
const LOGO_ANGLE = -42.97;

// Any failure, now or in a later frame, ends with the full logo.
function setupTitleQuill() {
  const root = document.documentElement;
  const title = document.getElementById("hero-title");
  const pen = document.getElementById("quill-pen");
  const brand = document.querySelector(".brand");
  const logo = brand?.querySelector(".brand-full");
  const reveal = () => root.classList.remove("quill-awaiting");
  // A page opened already scrolled has no room for the flight.
  if (!title || !pen || !logo || !root.classList.contains("quill-awaiting") || window.scrollY > 0) {
    pen?.remove();
    reveal();
    return;
  }
  document.body.append(pen);
  drawFeather(pen, START_BOW);

  // The drawing's viewBox is -32 -132 64 136 with the nib at (0, 0), the
  // feather pointing straight up and 128 units long.
  const unit = pen.getBoundingClientRect().width / 64;
  const ox = 32 * unit;
  const oy = 132 * unit;
  pen.style.transformOrigin = `${ox}px ${oy}px`;
  const startScale = 0.42;

  const place = (x, y, angle, scale, lift) => {
    pen.style.transform = `translate(${(x - ox).toFixed(2)}px, ${(y - oy).toFixed(2)}px) rotate(${angle.toFixed(2)}deg) scale(${scale.toFixed(4)})`;
    pen.style.filter = `drop-shadow(${(2 + lift * 7).toFixed(1)}px ${(3 + lift * 12).toFixed(1)}px ${(2 + lift * 6).toFixed(1)}px rgba(4, 20, 40, ${(0.32 - lift * 0.07).toFixed(3)}))`;
  };

  let done = false;
  let landed = false;
  const finish = () => {
    if (done) return;
    done = true;
    window.removeEventListener("resize", finish);
    window.removeEventListener("scroll", finish);
    pen.remove();
    reveal();
  };
  window.addEventListener("resize", finish);
  window.addEventListener("scroll", finish, { passive: true });

  // The feather settles into the ring and the full logo takes over.
  const land = () => {
    landed = true;
    reveal();
    brand.querySelector(".brand-mark")?.animate(
      [{ transform: "scale(1)" }, { transform: "scale(1.12)" }, { transform: "scale(1)" }],
      { duration: 520, easing: "cubic-bezier(.3, .7, .3, 1)" },
    );
  };

  const start = performance.now() + 150;
  function tick(clock) {
    try {
      step(clock);
    } catch {
      finish();
    }
  }
  function step(clock) {
    if (done) return;
    const now = clock - start;
    if (now >= RISE + FLIGHT) return finish();
    requestAnimationFrame(tick);
    if (now < 0) return;

    // The nib stays on or above the headline's top edge, and the feather
    // only ever extends upward from the nib, so the text is never covered.
    const box = title.getBoundingClientRect();
    const from = { x: box.left + box.width * 0.62, y: box.top };
    if (now < RISE) {
      const p = ease(now / RISE);
      pen.style.opacity = String(p);
      place(from.x, from.y - p * 8, START_ANGLE - p * 8, startScale, p * 1.2);
      return;
    }

    const e = ease((now - RISE) / FLIGHT);
    const r = logo.getBoundingClientRect();
    if (!r.width) return finish();
    const aloft = { x: from.x, y: from.y - 8 };
    const to = { x: r.left + LOGO_NIB[0] * r.width, y: r.top + LOGO_NIB[1] * r.height };
    const ctrl = { x: mix(aloft.x, to.x, 0.35), y: Math.min(aloft.y, to.y) };
    const x = (1 - e) * (1 - e) * aloft.x + 2 * (1 - e) * e * ctrl.x + e * e * to.x;
    const y = (1 - e) * (1 - e) * aloft.y + 2 * (1 - e) * e * ctrl.y + e * e * to.y;
    const logoScale = (LOGO_LEN * r.width) / (128 * unit);
    // The shaft curls past the logo's bend on the way in, then eases back to it.
    drawFeather(pen, mix(START_BOW, LOGO_BOW, e) + 7 * Math.sin(Math.PI * Math.min(1, e * 1.08)));
    place(x, y, mix(START_ANGLE - 8, LOGO_ANGLE, e), startScale * Math.pow(logoScale / startScale, e), 1.2 * (1 - e));
    if (e > 0.9 && !landed) land();
    if (e > 0.9) pen.style.opacity = String(Math.max(0, 1 - (e - 0.9) / 0.1));
  }
  requestAnimationFrame(tick);
}

try {
  setupTitleQuill();
  window.quillWrite = true;
} catch {
  document.getElementById("quill-pen")?.remove();
  document.documentElement.classList.remove("quill-awaiting");
}
