/* A recording stand-in for Smiley's Tutor shell: the lesson files register their lessons here, and nothing is drawn
   until harness.js mounts one figure. Same merge rules as Smiley's tutor.js (register / augment / terms). */
"use strict";
window.Tutor = (() => {
  const L = new Map(), EXTRA = new Map();
  const KEYS = ["goals", "takeaways", "readings", "stanford", "exercises", "checks", "prereq", "lab"];
  const merge = (l, x) => { for (const k of Object.keys(x)) {
    if (k === "body" && Array.isArray(x.body)) { l.body = (l.body || []).concat(x.body); continue; }
    if (KEYS.includes(k) && Array.isArray(l[k]) && Array.isArray(x[k])) { l[k] = l[k].concat(x[k]); continue; }
    if (l[k] == null) l[k] = x[k]; } };
  return {
    register(l) { if (L.has(l.id)) return; if (EXTRA.has(l.id)) { merge(l, EXTRA.get(l.id)); EXTRA.delete(l.id); } L.set(l.id, l); },
    augment(id, x) { const l = L.get(id); if (l) merge(l, x); else EXTRA.set(id, Object.assign(EXTRA.get(id) || {}, x)); },
    terms(obj) { if (!window.Glossary) return; for (const [k, v] of Object.entries(obj)) if (!window.Glossary.terms[k]) window.Glossary.terms[k] = Object.assign({ tab: "course", see: [] }, v); },
    lessons: () => [...L.values()], get: id => L.get(id), onShow() {}, open() {}, route() {},
  };
})();
