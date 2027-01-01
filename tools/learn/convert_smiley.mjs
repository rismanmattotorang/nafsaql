#!/usr/bin/env node
// Convert the Smiley course (third_party/smiley-learn) into the nafs-learn/1 JSON of learn/ (Phase 43).
//
// Smiley's lesson files are classic scripts that call Tutor.register / Tutor.augment / Tutor.terms. They are read as
// DATA: each file is evaluated in a node:vm sandbox whose browser globals are inert stubs (no DOM, no network, no
// timers), with Smiley's own pure modules (tutorviz.js, tutorlab.js, glossary.js) loaded so that module-level
// destructuring works. Figure `build()` functions are never called. Smiley's app is never run.
//
// Figures are not converted here: tools/learn/capture_figures.py renders them with Smiley's own canvas code and writes
// tools/learn/figures_manifest.json, which this script turns into "kind": "frames" figures. Run capture first.
//
// Usage: node tools/learn/convert_smiley.mjs [--smiley third_party/smiley-learn] [--out learn] [--dump-figs FILE]
//   --dump-figs writes the figure specs (ids, steps, controls, timing) the capture script needs, then exits.
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const argv = process.argv.slice(2);
const opt = (k, d) => (argv.includes(k) ? argv[argv.indexOf(k) + 1] : d);
const SMILEY = path.resolve(ROOT, opt('--smiley', 'third_party/smiley-learn'));
const UI = path.join(SMILEY, 'smiley', 'ui');
const OUT = path.resolve(ROOT, opt('--out', 'learn'));
const COMMIT = execFileSync('git', ['-C', SMILEY, 'rev-parse', 'HEAD']).toString().trim();
const FROM = `smiley@${COMMIT}`;

// ---------------------------------------------------------------- what is ported (assessment section 5)
const VERBATIM = 'a1 a2 a4 a5 a6 a7 a8 b1 b2 b3 b4 b5 c1 c2 c3 c4 c5 c6 c7 c8 c9 c10 c11 c12 r1 r2 r3 r4 r5 r6 d1 d2 d3 d4 d5 d6 d7 d8 d9 s1 s2 s3 s4 s5 s6 e1 e2 e3 e4 e6 e7 f4'.split(' ');
const EDITED = 'e5 p1 p2 p3 p4 p5 p6 f1 g4 g8 g9'.split(' ');
const PORT = new Set([...VERBATIM, ...EDITED]);
const NEW_TRACK_N = ['n1', 'n2', 'n3', 'n4', 'n5', 'n6', 'n7', 'n8', 'n9', 'n10', 'n11', 'n12'];

// ---------------------------------------------------------------- an inert browser
// Any property read, call or construction on a stub returns the stub; it converts to 0 / "" and iterates as empty.
function stub(name = 'stub') {
  const f = function () {};
  const p = new Proxy(f, {
    get(t, k) {
      if (k === Symbol.toPrimitive) return (hint) => (hint === 'number' ? 0 : '');
      if (k === Symbol.iterator) return function* () {};
      if (k === 'then') return undefined; // not a promise
      if (k === 'length') return 0;
      if (k === 'toString' || k === 'valueOf') return () => '';
      return p;
    },
    apply() { return p; },
    construct() { return p; },
    set() { return true; },
    has() { return true; },
  });
  return p;
}

const sandbox = {
  console: { log() {}, info() {}, warn() {}, error: (...a) => console.error('[smiley]', ...a), debug() {} },
  Math, JSON, Date, Number, String, Array, Object, Map, Set, WeakMap, Symbol, Promise, Error, TypeError, RangeError,
  Float32Array, Float64Array, Int32Array, Uint8Array, Uint16Array, Uint32Array, Int8Array, Int16Array, Uint8ClampedArray, ArrayBuffer, DataView,
  isFinite, isNaN, parseFloat, parseInt, structuredClone, TextEncoder, TextDecoder, BigInt, Proxy, Reflect,
  document: stub('document'),
  navigator: { userAgent: 'node', hardwareConcurrency: 4 },
  location: { hash: '', href: 'http://localhost/' },
  localStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  sessionStorage: { getItem: () => null, setItem() {}, removeItem() {} },
  matchMedia: () => ({ matches: false, addEventListener() {}, addListener() {} }),
  getComputedStyle: () => ({ getPropertyValue: () => '' }),
  requestAnimationFrame: () => 0, cancelAnimationFrame() {},
  setTimeout: () => 0, clearTimeout() {}, setInterval: () => 0, clearInterval() {},
  fetch: () => new Promise(() => {}), // never resolves: nothing is loaded
  WebAssembly: stub('WebAssembly'),
  IntersectionObserver: class { observe() {} disconnect() {} },
  ResizeObserver: class { observe() {} disconnect() {} },
  MutationObserver: class { observe() {} disconnect() {} },
  performance: { now: () => 0 },
  CSS: { escape: (s) => s },
  addEventListener() {}, removeEventListener() {}, dispatchEvent() {},
  devicePixelRatio: 1, innerWidth: 1200, innerHeight: 800,
  HTMLElement: class {}, Event: class {}, CustomEvent: class {},
};
sandbox.window = sandbox;
sandbox.self = sandbox;
sandbox.globalThis = sandbox;

// ---------------------------------------------------------------- Tutor, recording
const LESSONS = new Map(); // id -> lesson object (Smiley's own, merged)
const EXTRA = new Map();
const FILES = new Map(); // id -> Set of files contributing
const COURSE_TERMS = {};
let currentFile = '';
const MERGE_KEYS = ['goals', 'takeaways', 'readings', 'stanford', 'exercises', 'checks', 'prereq', 'lab'];
function merge(l, x) { // tutor.js merge(), same rules
  for (const k of Object.keys(x)) {
    if (k === 'body' && Array.isArray(x.body)) { l.body = (l.body || []).concat(x.body); continue; }
    if (MERGE_KEYS.includes(k) && Array.isArray(l[k]) && Array.isArray(x[k])) { l[k] = l[k].concat(x[k]); continue; }
    if (l[k] == null) l[k] = x[k];
  }
}
const note = (id) => { if (!FILES.has(id)) FILES.set(id, new Set()); FILES.get(id).add(currentFile); };
sandbox.Tutor = {
  register(l) {
    if (LESSONS.has(l.id)) return;
    note(l.id);
    if (EXTRA.has(l.id)) { merge(l, EXTRA.get(l.id)); EXTRA.delete(l.id); }
    LESSONS.set(l.id, l);
  },
  augment(id, x) { note(id); const l = LESSONS.get(id); if (l) merge(l, x); else EXTRA.set(id, Object.assign(EXTRA.get(id) || {}, x)); },
  terms(obj) { for (const [k, v] of Object.entries(obj)) if (!COURSE_TERMS[k]) COURSE_TERMS[k] = Object.assign({ tab: 'course', see: [] }, v); },
  lessons: () => [...LESSONS.values()], get: (id) => LESSONS.get(id),
  onShow() {}, open() {}, route() {},
};
vm.createContext(sandbox);

// Script order from Smiley's index.html (the lesson files and the modules they use at load time).
const ORDER = ['js/glossary.js', 'vendor/tutorkit.js', 'js/tutorviz.js', 'js/tutorlab.js',
  'js/tutorlessons.js', 'js/tutorlessons2.js', 'js/tutorlessons3.js', 'js/tutorlessons4.js', 'js/tutorlessons5.js',
  'js/tutorlessons-x.js', 'js/tutorlessons-r.js', 'js/tutorlessons-s.js', 'js/tutorlessons-m.js', 'js/tutorlessons-p.js',
  'js/tutorlessons-w.js', 'js/learnwasm.js', 'js/tutorlessons-n.js', 'js/tutorlessons-meta1.js', 'js/tutorlessons-meta2.js',
  'js/tutorlessons-meta3.js'];
for (const rel of ORDER) {
  const file = path.join(UI, rel);
  if (!fs.existsSync(file)) continue;
  currentFile = 'ui/' + rel;
  try { vm.runInContext(fs.readFileSync(file, 'utf8'), sandbox, { filename: rel, timeout: 20000 }); }
  catch (e) { console.error(`convert: ${rel} did not evaluate cleanly: ${e.message}`); }
}
const GLOSS = vm.runInContext('typeof Glossary !== "undefined" ? Glossary.terms : {}', sandbox);
const GLOSS_LESSON = { // glossary.js LESSON: which lesson teaches each term
  tensor: 'a1', parameter: 'a1', neuron: 'a2', activation: 'a2', ffn: 'c6', token: 'b1', vocabulary: 'b1', embedding: 'b2',
  logit: 'c9', logprob: 'b3', perplexity: 'b3', head: 'c2', pattern: 'c3', induction: 'c4', residual: 'c6', layer: 'c8',
  head_out: 'c8', template: 'd4', quantisation: 'e1', bpw: 'e1', kquant: 'e1', imatrix: 'e1', rtn: 'e1', moe: 'e3',
  router: 'e3', lens: 'f2', tuned_lens: 'f2', dla: 'f2', tracing: 'f2', gguf: 'f1', metadata: 'f1', steer: 'f3', cvec: 'f3',
  wsp: 'f3', lora: 'd3', edit: 'f3',
};

// ---------------------------------------------------------------- figure specs, for the capture script
const figsOf = (l) => (l.body || []).filter((b) => b && typeof b === 'object' && b.fig).map((b) => b.fig);
if (argv.includes('--dump-figs')) {
  const out = [];
  for (const id of PORT) {
    const l = LESSONS.get(id);
    if (!l) continue;
    for (const f of figsOf(l)) {
      out.push({ lesson: id, id: f.id, title: f.title || '', kind: f.kind || 'canvas', duration: f.duration || 6, loop: !!f.loop,
        transport: f.transport !== false, autoplay: f.autoplay !== false, steps: (f.steps || []).map((s, i, a) => ({ label: s.label, caption: s.caption || '', t: s.t ?? i / Math.max(1, a.length - 1) })),
        controls: (f.controls || []).map((c) => ({ key: c.key, type: c.type, label: c.label || c.key, value: c.value, min: c.min, max: c.max, step: c.step,
          options: c.options ? c.options.map((o) => (typeof o === 'object' ? { value: o.value, label: o.label ?? String(o.value) } : { value: o, label: String(o) })) : undefined })),
        live: !!f.live, hasState: !!f.state });
    }
  }
  fs.writeFileSync(opt('--dump-figs'), JSON.stringify(out, null, 1));
  console.log(`convert: ${out.length} figure specs written to ${opt('--dump-figs')}`);
  process.exit(0);
}

// ---------------------------------------------------------------- Smiley-product references, rewritten
// Every rewrite is [lesson or "*", exact Smiley text, replacement]; a rewrite that no longer matches is reported, so a
// change in the Smiley source cannot silently drop one. "*" rewrites apply to every ported lesson and may match nothing.
const REWRITES = JSON.parse(fs.readFileSync(path.join(ROOT, 'tools', 'learn', 'rewrites.json'), 'utf8'));
// Lesson-level edits that are not a string replacement.
const DROP_UNLOCKS = true; // `unlocks` links to Smiley views (Explore, Models); Nafs-Aql has none of them

const used = new Map();
function rewrite(id, s) {
  if (typeof s !== 'string') return s;
  for (const [i, [lid, from, to]] of REWRITES.rewrites.entries()) {
    if (lid !== '*' && lid !== id) continue;
    if (s.includes(from)) { s = s.split(from).join(to); used.set(i, (used.get(i) || 0) + 1); }
  }
  return s;
}
const deep = (id, v) => (typeof v === 'string' ? rewrite(id, v) : Array.isArray(v) ? v.map((x) => deep(id, x)) : v && typeof v === 'object' ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, deep(id, x)])) : v);

// ---------------------------------------------------------------- the conversion
const MANIFEST_FILE = path.join(ROOT, 'tools', 'learn', 'figures_manifest.json');
const MANIFEST = fs.existsSync(MANIFEST_FILE) ? JSON.parse(fs.readFileSync(MANIFEST_FILE, 'utf8')) : {};
const missingFigs = [];

function figure(id, f) {
  const m = MANIFEST[f.id];
  if (!m) { missingFigs.push(f.id); return null; }
  const out = { id: f.id, kind: 'frames', title: f.title || m.title || '', caption: typeof f.caption === 'string' ? f.caption : (m.caption || '') };
  if (typeof f.note === 'string' && f.note) out.note = f.note;
  Object.assign(out, { size: m.size, mode: m.mode, loop: !!m.loop, ms: m.ms, frames: m.frames });
  if (m.variants) out.variants = m.variants;
  if (m.substitute) out.substitute = m.substitute;
  return out;
}

function answer(x) {
  if (typeof x.answer === 'number') {
    const a = { num: x.answer };
    if (x.tol != null) a.tol = x.tol;
    if (x.abs != null) a.abs = x.abs;
    return a;
  }
  return { text: [].concat(x.answer).map(String) };
}

function convert(id) {
  const l = LESSONS.get(id);
  const edits = [];
  const body = [];
  const anims = [];
  for (const b of l.body || []) {
    if (typeof b === 'string') { body.push({ md: b }); continue; }
    if (!b || typeof b !== 'object') continue;
    if (b.h) body.push({ h: b.h });
    else if (b.note || b.warn || b.aside) body.push(Object.assign({ callout: b.warn ? 'warn' : b.aside ? 'aside' : 'note', md: b.note || b.warn || b.aside }, b.label ? { label: b.label } : {}));
    else if (b.fig) {
      const f = figure(id, b.fig);
      if (f) { body.push({ anim: f.id }); anims.push(f); }
      if (b.fig.live) edits.push(`figure ${b.fig.id}: the "Your own model" button is dropped`);
    } else if (b.html) body.push({ md: String(b.html).replace(/<[^>]+>/g, '') });
  }
  const quiz = [].concat(l.quiz || [], l.checks || []).map((q) => ({ q: q.q, options: q.options.map((o) => Object.assign({ label: o.label }, o.right ? { right: true } : {}, { why: o.why || '' })) }));
  const exercises = (l.exercises || []).map((x) => Object.assign({ q: x.q, answer: answer(x) }, x.unit ? { unit: x.unit } : {}, x.hint ? { hint: x.hint } : {}, { solution: x.solution || '' }));
  const kw = typeof l.keywords === 'string' ? l.keywords.split(/\s+/).filter(Boolean) : (l.keywords || []);
  if (l.unlocks && DROP_UNLOCKS) edits.push('the "What this unlocks" link to a Smiley view is dropped');
  let out = {
    schema: 'nafs-learn/1', id, track: l.track, title: l.title, mins: l.mins || 6, blurb: l.blurb || '', keywords: kw,
    terms: (l.terms || []).slice(), prereq: (l.prereq || []).filter((p) => PORT.has(p)),
    ...(l.stanford && l.stanford.length ? { concordance: l.stanford.map((s) => ({ course: s.course, lec: s.lec })) } : {}),
    goals: l.goals || [], body, anims, takeaways: l.takeaways || [], exercises, quiz,
    readings: (l.readings || []).map((r) => Object.fromEntries(Object.entries({ title: r.title, who: r.who, year: r.year, url: r.url, why: r.why }).filter(([, v]) => v != null && v !== ''))),
  };
  const before = JSON.stringify(out);
  out = deep(id, out);
  if (JSON.stringify(out) !== before) edits.push('Smiley-product references rewritten for Nafs-Aql (tools/learn/rewrites.json)');
  const dropped = (l.prereq || []).filter((p) => !PORT.has(p));
  if (dropped.length) edits.push(`prerequisites not ported dropped: ${dropped.join(', ')}`);
  out.source = { from: FROM, files: [...(FILES.get(id) || [])].sort() };
  if (edits.length) out.source.edited = edits.join('; ');
  return out;
}

// ---------------------------------------------------------------- write
fs.mkdirSync(path.join(OUT, 'lessons'), { recursive: true });
const written = [];
for (const id of PORT) {
  if (!LESSONS.has(id)) { console.error(`convert: lesson ${id} is not in the Smiley source`); continue; }
  const L = convert(id);
  fs.writeFileSync(path.join(OUT, 'lessons', `${id}.json`), JSON.stringify(L, null, 1) + '\n');
  written.push(L);
}

// Glossary: Smiley's terms (Explore glossary plus course terms), then the Track N terms, keeping only what the course
// can reach (terms named by a lesson, linked in prose, or named by such a term's `see`), Smiley wording rewritten.
const all = { ...GLOSS, ...COURSE_TERMS };
for (const f of fs.readdirSync(path.join(ROOT, 'tools', 'learn')).filter((f) => /^glossary_n.*\.json$/.test(f)).sort()) {
  const extra = JSON.parse(fs.readFileSync(path.join(ROOT, 'tools', 'learn', f), 'utf8')).terms || {};
  for (const [k, v] of Object.entries(extra)) if (!all[k]) all[k] = v; // the Smiley definition wins on a clash
}
const lessonFiles = fs.readdirSync(path.join(OUT, 'lessons')).filter((f) => f.endsWith('.json')).map((f) => JSON.parse(fs.readFileSync(path.join(OUT, 'lessons', f), 'utf8')));
const want = new Set();
const scan = (v) => { if (typeof v === 'string') { for (const m of v.matchAll(/\[\[([a-z0-9_]+)\|/gi)) want.add(m[1]); } else if (Array.isArray(v)) v.forEach(scan); else if (v && typeof v === 'object') Object.values(v).forEach(scan); };
for (const L of lessonFiles) { (L.terms || []).forEach((t) => want.add(t)); scan(L); }
const queue = [...want];
while (queue.length) { const k = queue.pop(); for (const s of (all[k] && all[k].see) || []) if (all[s] && !want.has(s)) { want.add(s); queue.push(s); } }
const lessonIds = new Set(lessonFiles.map((L) => L.id));
const teaches = {};
for (const L of lessonFiles) for (const t of L.terms || []) if (!teaches[t]) teaches[t] = L.id;
const terms = {};
for (const k of [...want].sort()) {
  const t = all[k];
  if (!t) { console.error(`convert: glossary term '${k}' is used but defined nowhere`); continue; }
  const lesson = (t.lesson && lessonIds.has(t.lesson) ? t.lesson : null) || (GLOSS_LESSON[k] && lessonIds.has(GLOSS_LESSON[k]) ? GLOSS_LESSON[k] : null) || teaches[k] || null;
  terms[k] = Object.assign({ term: rewrite('*', t.term), short: rewrite('*', t.short || ''), body: rewrite('*', t.body || ''), see: (t.see || []).filter((s) => all[s] && want.has(s)), tab: t.tab || 'course' }, lesson ? { lesson } : {});
}
fs.writeFileSync(path.join(OUT, 'glossary.json'), JSON.stringify({ schema: 'nafs-learn/1', source: { from: FROM, files: ['ui/js/glossary.js', 'ui/js/tutorlessons*.js (Tutor.terms)'], also: 'tools/learn/glossary_n*.json (Track N)' }, terms }, null, 1) + '\n');

// Course: Smiley's track order and blurbs (product references rewritten), then Track N.
const TRACKS = JSON.parse(fs.readFileSync(path.join(ROOT, 'tools', 'learn', 'tracks.json'), 'utf8'));
const byTrack = {};
for (const id of [...LESSONS.keys()]) { const l = LESSONS.get(id); if (PORT.has(id)) (byTrack[l.track] = byTrack[l.track] || []).push(id); }
const tracks = [];
for (const t of TRACKS.tracks) {
  const lessons = t.id === 'n' ? NEW_TRACK_N.filter((id) => fs.existsSync(path.join(OUT, 'lessons', `${id}.json`))) : (byTrack[t.id] || []);
  if (!lessons.length) continue;
  tracks.push({ id: t.id, title: t.title, sub: t.sub, blurb: t.blurb, tone: t.tone, lessons });
}
const course = { schema: 'nafs-learn/1', title: TRACKS.title, blurb: TRACKS.blurb, tracks, paths: TRACKS.paths.map((p) => ({ ...p, tracks: p.tracks.filter((x) => tracks.some((t) => t.id === x)) })),
  source: { from: FROM, note: 'Lessons of tracks a-f are ported from the Smiley course (Apache-2.0, ParagonCorp) by tools/learn/convert_smiley.mjs; Track N is new.' } };
fs.writeFileSync(path.join(OUT, 'course.json'), JSON.stringify(course, null, 1) + '\n');

// ---------------------------------------------------------------- report
const unused = REWRITES.rewrites.map((r, i) => [r, i]).filter(([r, i]) => r[0] !== '*' && !used.has(i));
for (const [r] of unused) console.error(`convert: rewrite for ${r[0]} no longer matches: ${JSON.stringify(r[1].slice(0, 70))}`);
if (missingFigs.length) console.error(`convert: ${missingFigs.length} figures have no capture in ${path.relative(ROOT, MANIFEST_FILE)}: ${missingFigs.join(', ')}`);
const leftover = written.filter((L) => /Smiley(?! Core)|Explore\b/.test(JSON.stringify({ ...L, source: null }))).map((L) => L.id);
if (leftover.length) console.error(`convert: lessons still naming Smiley or Explore: ${leftover.join(', ')}`);
console.log(`convert: ${written.length} lessons from ${FROM.slice(0, 14)}, ${Object.keys(terms).length} glossary terms, ${tracks.length} tracks`);
