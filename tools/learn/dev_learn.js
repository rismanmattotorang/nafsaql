// Development harness for the Learn page (tools/learn/dev_server.py): builds the same ctx app.js passes and mounts it.
import { markdown, esc } from '/render.js';
import { mountLearn } from '/learn.js';

const qs = new URLSearchParams(location.search);
if (qs.get('theme')) document.documentElement.dataset.theme = qs.get('theme');
async function api(path, opts = {}) {
  const r = await fetch(path, { method: opts.method || 'GET', headers: { 'Content-Type': 'application/json' }, body: opts.body === undefined ? undefined : JSON.stringify(opts.body) });
  if (r.status === 204) return null;
  const d = await r.json().catch(() => null);
  if (!r.ok) { const e = new Error((d && d.message) || `HTTP ${r.status}`); e.status = r.status; throw e; }
  return d;
}
function toast(msg) { const t = document.createElement('div'); t.className = 'toast'; t.textContent = msg; document.getElementById('toast').appendChild(t); setTimeout(() => t.remove(), 3000); }
let cleanup = null;
async function go() {
  if (!/^#\/learn/.test(location.hash)) { location.hash = '#/learn'; return; }
  if (cleanup) { cleanup(); cleanup = null; }
  const old = document.getElementById('view'); const view = document.createElement('section'); view.id = 'view'; view.className = 'view'; old.replaceWith(view);
  cleanup = await mountLearn(view, { api, toast, md: (s) => markdown(s), esc, icon: {}, route: (h) => { location.hash = h; } });
}
window.addEventListener('hashchange', go);
go();
