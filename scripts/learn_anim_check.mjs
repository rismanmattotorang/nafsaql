#!/usr/bin/env node
// Checks every Learn animation on both front ends (Phase 43 + 45).
//
//   node scripts/learn_anim_check.mjs [--no-desktop] [--json OUT]
//
// Scenes (spec 4.2): the Web player's timeline (sceneModel in learn.js) and the desktop player's
// (Scene::state in desktop/src/learn/scene.rs) are evaluated at the same instants — every step start and end,
// inside every tween on both sides of the u = 0.5 switch, inside every hold, past the end, and on a 40-point grid —
// and every variant overlay. Each prop must agree to 1e-6 and each caption step exactly. It also times one frame
// of work (state + SVG markup on the Web, state on the desktop).
//
// Frames (spec 4.1): every frame file is read; frames of one figure must share their pixel size, match the
// figure's declared aspect, stay under the byte budget, and dwell long enough to read.
//
// Exit 1 on any failure.
import { readFileSync, readdirSync, writeFileSync, mkdtempSync, statSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { tmpdir } from 'node:os';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const noDesktop = args.includes('--no-desktop');
const jsonOut = args.includes('--json') ? args[args.indexOf('--json') + 1] : null;

globalThis.window = globalThis.window || {}; // learn.js reads window.matchMedia only inside functions
const { sceneModel } = await import(join(ROOT, 'rust/crates/nafs-web/assets/learn.js'));

const LEARN = join(ROOT, 'learn');
const FRAME_BYTES = 400 * 1024; // one frame
const FIG_BYTES = 2 * 1024 * 1024; // all frames of one figure, every variant
const MIN_DWELL = 700; // ms a timed frame stays up
const MAX_SCENE_MS = 40000;

const fails = [];
const fail = (where, msg) => fails.push(`${where}: ${msg}`);

// ---------------- gather ----------------
const figs = [];
for (const f of readdirSync(join(LEARN, 'lessons')).sort()) {
  const L = JSON.parse(readFileSync(join(LEARN, 'lessons', f), 'utf8'));
  for (const a of L.anims || []) figs.push({ lesson: L.id, a });
}
const scenes = figs.filter((x) => x.a.kind === 'scene');
const frameFigs = figs.filter((x) => x.a.kind === 'frames');

// ---------------- scenes ----------------
function timesFor(m) {
  const ts = new Set([-10, 0, m.T, m.T + 250]);
  for (const sp of m.spans) {
    for (const u of [0, 0.1, 0.25, 0.4999, 0.5001, 0.75, 0.9, 1]) ts.add(sp.start + sp.ms * u);
    ts.add(sp.start + sp.ms + sp.hold / 2);
    ts.add(sp.start + sp.ms + sp.hold - 0.01);
  }
  for (let i = 0; i <= 40; i++) ts.add((m.T * i) / 40);
  return [...ts].sort((x, y) => x - y);
}

function same(x, y, path, out) {
  if (typeof x === 'number' && typeof y === 'number') {
    if (Math.abs(x - y) > 1e-6) out.push(`${path} web ${x} desktop ${y}`);
    return;
  }
  if (Array.isArray(x) && Array.isArray(y)) {
    if (x.length !== y.length) { out.push(`${path} length web ${x.length} desktop ${y.length}`); return; }
    x.forEach((v, i) => same(v, y[i], `${path}[${i}]`, out));
    return;
  }
  if (x && y && typeof x === 'object' && typeof y === 'object') {
    for (const k of new Set([...Object.keys(x), ...Object.keys(y)])) {
      if (x[k] === undefined || y[k] === undefined) out.push(`${path}.${k} only on the ${x[k] === undefined ? 'desktop' : 'Web'}`);
      else same(x[k], y[k], `${path}.${k}`, out);
    }
    return;
  }
  if (x !== y) out.push(`${path} web ${JSON.stringify(x)} desktop ${JSON.stringify(y)}`);
}

const web = scenes.map(({ lesson, a }) => {
  const m = sceneModel(a);
  const times = timesFor(m);
  const where = `${lesson}/${a.id}`;
  if (!(m.T > 0)) fail(where, 'the timeline is empty');
  if (m.T > MAX_SCENE_MS) fail(where, `${m.T} ms is longer than ${MAX_SCENE_MS} ms`);
  m.spans.forEach((sp, k) => {
    if (!(sp.ms >= 150 && sp.ms <= 2500)) fail(where, `step ${k + 1} tweens for ${sp.ms} ms (150 to 2500 reads as motion)`);
    if (!(sp.hold >= 400)) fail(where, `step ${k + 1} holds for ${sp.hold} ms, too short to read its caption`);
  });
  // Every id a step or variant touches is an element.
  const ids = new Set(m.els.map((e) => e.id));
  m.steps.forEach((s, k) => Object.keys(s.set || {}).forEach((id) => ids.has(id) || fail(where, `step ${k + 1} sets unknown '${id}'`)));
  for (const [key, v] of Object.entries(a.variants || {})) Object.keys(v.set || {}).forEach((id) => ids.has(id) || fail(where, `variant ${key} sets unknown '${id}'`));
  // Timing: one frame of work, as the player does it (state, then SVG markup).
  const n = 300;
  const t0 = performance.now();
  let bytes = 0;
  for (let i = 0; i < n; i++) bytes += m.render(m.overlay(m.stateAt((m.T * i) / n), Object.keys(a.variants || {})[0] || '')).length;
  const us = ((performance.now() - t0) * 1000) / n;
  return {
    where, a, m, times,
    states: times.map((t) => m.stateAt(t)),
    caps: times.map((t) => m.stepAt(t)),
    overlays: Object.fromEntries(Object.keys(a.variants || {}).map((k) => [k, m.overlay(m.stateAt(m.T), k)])),
    us, svgBytes: Math.round(bytes / n),
  };
});

let desk = null;
if (!noDesktop) {
  const dir = mkdtempSync(join(tmpdir(), 'learn-anim-'));
  const inp = join(dir, 'samples.json'), out = join(dir, 'desktop.json');
  writeFileSync(inp, JSON.stringify(web.map((w) => ({ fig: w.a, times: w.times, keys: Object.keys(w.a.variants || {}) }))));
  const r = spawnSync('cargo', ['test', '--release', '--lib', 'scene_golden_dump', '--', '--ignored', '--quiet'], {
    cwd: join(ROOT, 'desktop'), env: { ...process.env, NAFS_SCENE_SAMPLES: inp, NAFS_SCENE_OUT: out }, encoding: 'utf8',
  });
  if (r.status !== 0) { console.error(r.stdout, r.stderr); fail('desktop', 'the scene dump test did not run'); }
  else desk = JSON.parse(readFileSync(out, 'utf8'));
}

const rows = [];
web.forEach((w, i) => {
  const d = desk?.[i];
  let diffs = [];
  if (d) {
    if (Math.abs(d.total - w.m.T) > 1e-9) diffs.push(`total web ${w.m.T} desktop ${d.total}`);
    w.times.forEach((t, j) => {
      const out = [];
      same(w.states[j], d.states[j], `t=${t.toFixed(2)}`, out);
      if (w.caps[j] !== d.caps[j]) out.push(`t=${t.toFixed(2)} caption step web ${w.caps[j]} desktop ${d.caps[j]}`);
      diffs.push(...out);
    });
    for (const [k, v] of Object.entries(w.overlays)) same(v, d.overlays[k], `variant ${k}`, diffs);
  }
  diffs.slice(0, 4).forEach((x) => fail(w.where, x));
  if (diffs.length > 4) fail(w.where, `${diffs.length - 4} more differences`);
  rows.push({ figure: w.where, kind: 'scene', steps: w.m.steps.length, ms: w.m.T, samples: w.times.length, variants: Object.keys(w.overlays).length,
    agree: d ? diffs.length === 0 : null, web_us: +w.us.toFixed(1), desktop_us: d ? +d.us.toFixed(1) : null, svg_bytes: w.svgBytes });
});

// ---------------- frames ----------------
function dims(buf) {
  if (buf.toString('ascii', 1, 4) === 'PNG') return [buf.readUInt32BE(16), buf.readUInt32BE(20)];
  if (buf.toString('ascii', 0, 4) !== 'RIFF' || buf.toString('ascii', 8, 12) !== 'WEBP') return null;
  const c = buf.toString('ascii', 12, 16);
  if (c === 'VP8X') return [1 + buf.readUIntLE(24, 3), 1 + buf.readUIntLE(27, 3)];
  if (c === 'VP8 ') return [buf.readUInt16LE(26) & 0x3fff, buf.readUInt16LE(28) & 0x3fff];
  if (c === 'VP8L') { const b = buf.readUInt32LE(21); return [1 + (b & 0x3fff), 1 + ((b >> 14) & 0x3fff)]; }
  return null;
}
for (const { lesson, a } of frameFigs) {
  const where = `${lesson}/${a.id}`;
  const seqs = [['', a.frames || []], ...(a.variants?.options || []).map((o) => [o.key, o.frames || []])];
  let total = 0, biggest = 0, size = null, n = 0;
  for (const [key, fr] of seqs) {
    fr.forEach((f, i) => {
      const at = `${where}${key ? ` (${key})` : ''} frame ${i + 1}`;
      let buf;
      try { buf = readFileSync(join(LEARN, 'figures', f.src)); } catch { fail(at, `missing ${f.src}`); return; }
      n++; total += buf.length; biggest = Math.max(biggest, buf.length);
      const d = dims(buf);
      if (!d) { fail(at, `${f.src} is not a WebP or PNG`); return; }
      if (size && (d[0] !== size[0] || d[1] !== size[1])) fail(at, `${d.join('x')} differs from the first frame's ${size.join('x')}`);
      size = size || d;
      if (buf.length > FRAME_BYTES) fail(at, `${(buf.length / 1024).toFixed(0)} KB is over the ${FRAME_BYTES / 1024} KB frame budget`);
      const ms = f.ms ?? a.ms ?? 1600;
      if (a.mode === 'time' && fr.length > 1 && ms < MIN_DWELL) fail(at, `dwells ${ms} ms, under ${MIN_DWELL} ms`);
    });
  }
  if (size && a.size) {
    const want = a.size[0] / a.size[1], got = size[0] / size[1];
    if (Math.abs(got / want - 1) > 0.02) fail(where, `frames are ${size.join('x')}, the figure says ${a.size.join('x')}`);
  }
  if (total > FIG_BYTES) fail(where, `${(total / 1024).toFixed(0)} KB of frames is over the ${FIG_BYTES / 1024 / 1024} MB figure budget`);
  rows.push({ figure: where, kind: 'frames', mode: a.mode, frames: n, px: size ? size.join('x') : '?', kb: Math.round(total / 1024), biggest_kb: Math.round(biggest / 1024) });
}

// ---------------- report ----------------
const sc = rows.filter((r) => r.kind === 'scene'), fr = rows.filter((r) => r.kind === 'frames');
const pct = (xs, p) => { const s = [...xs].sort((x, y) => x - y); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };
const samples = sc.reduce((n, r) => n + r.samples, 0);
console.log(`scenes: ${sc.length}, ${samples} instants compared${desk ? '' : ' (desktop skipped)'}; agree on ${sc.filter((r) => r.agree).length} of ${sc.length}`);
console.log(`  one frame of work: Web median ${pct(sc.map((r) => r.web_us), 0.5)} µs, worst ${Math.max(...sc.map((r) => r.web_us))} µs` +
  (desk ? `; desktop median ${pct(sc.map((r) => r.desktop_us), 0.5)} µs, worst ${Math.max(...sc.map((r) => r.desktop_us))} µs` : ''));
console.log(`frames: ${fr.length} figures, ${fr.reduce((n, r) => n + r.frames, 0)} frames, ${(fr.reduce((n, r) => n + r.kb, 0) / 1024).toFixed(1)} MB; largest frame ${Math.max(...fr.map((r) => r.biggest_kb))} KB`);
if (jsonOut) writeFileSync(jsonOut, JSON.stringify({ rows, fails }, null, 1));
for (const f of fails) console.log(`FAIL ${f}`);
console.log(fails.length ? `${fails.length} problems` : 'all animations pass');
process.exit(fails.length ? 1 : 0);
