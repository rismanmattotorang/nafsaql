/* Driven by tools/learn/capture_figures.py over the DevTools protocol: mount one Smiley figure with Smiley's own
   Viz.stage, move it to a step, a time or a control setting, and report the rectangle to photograph. */
"use strict";
window.H = (() => {
  let cur = null, spec = null;
  const figs = () => {
    const out = {};
    for (const l of Tutor.lessons()) for (const b of l.body || []) if (b && b.fig) out[b.fig.id] = { lesson: l.id, fig: b.fig };
    return out;
  };
  function mount(id) {
    if (cur) { try { cur.destroy(); } catch (e) { /* gone */ } cur = null; }
    const host = document.getElementById("host");
    host.innerHTML = "";
    const f = figs()[id];
    if (!f) return { ok: false, err: "no figure " + id };
    spec = f.fig;
    try { cur = Viz.stage(host, spec); } catch (e) { return { ok: false, err: String(e && e.message || e) }; }
    cur.pause();
    return { ok: true };
  }
  const settle = () => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
  async function seek(t) { cur.pause(); cur.seek(t); await settle(); return true; }
  async function step(i) { const s = spec.steps[i]; return seek(s.t ?? i / Math.max(1, spec.steps.length - 1)); }
  async function set(k, v) { cur.set(k, v); await settle(); return true; }
  async function press(label) {
    const b = [...cur.el.querySelectorAll(".tu-ct-btn")].find(x => x.textContent.trim() === label);
    if (!b) return false;
    b.click(); await settle(); return true;
  }
  function play() { cur.play(); return true; }
  function pause() { cur.pause(); return true; }
  /* The drawing only: the figure body (canvas plus any DOM overlay), without title, transport, controls or caption,
     which the Nafs-Aql players draw themselves. */
  function rect() {
    const b = cur.el.querySelector(".tu-fig-body").getBoundingClientRect();
    return { x: b.left + window.scrollX, y: b.top + window.scrollY, w: b.width, h: b.height };
  }
  /* How much of the canvas is drawn: a blank or nearly blank canvas means the figure failed to draw. */
  function ink() {
    const c = cur.el.querySelector("canvas");
    if (!c) return 1;
    const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    let n = 0;
    for (let i = 3; i < d.length; i += 16) if (d[i] > 0) n++;
    return n / (d.length / 16);
  }
  const busy = () => !!(cur && cur.el.classList.contains("busy"));
  const errors = () => [...(cur ? cur.el.querySelectorAll(".tu-fig-err") : [])].map(e => e.textContent);
  return { mount, seek, step, set, press, play, pause, rect, ink, busy, errors, ids: () => Object.keys(figs()) };
})();
