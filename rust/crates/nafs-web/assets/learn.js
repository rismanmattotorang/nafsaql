// Learn page (Phase 43): the course map, the lesson reader, and the two figure players (captured frames and
// declarative scenes). Vanilla ES module, no dependencies, nothing loaded from another host. The content is data in
// learn/ (schema nafs-learn/1, docs/spec/learn_schema.md), served by the gateway; this file draws it.
//
//   mountLearn(view, ctx)   ctx = { api, toast, md, esc, icon, route }
//     api(path, opts) -> parsed JSON (throws on error); md(src) -> HTML; route(hash) navigates.
//   Routes: #/learn (course map), #/learn/<lesson id> (a lesson).

const SVGNS = 'http://www.w3.org/2000/svg';
const TONES = ['text', 'muted', 'accent', 'blue', 'green', 'red', 'purple', 'c6', 'c7', 'c8'];
const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
// Smiley's ease-in-out quad (spec section 4.2).
const ease = (u) => (u < 0.5 ? 2 * u * u : 1 - (-2 * u + 2) ** 2 / 2);
const reduced = () => !!(window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)').matches);
const toneVar = (t) => `var(--lt-${TONES.includes(t) ? t : 'muted'})`;

// Shared between mounts: the course and the glossary change only when the content is redeployed.
const cache = { course: null, glossary: null, lessons: new Map(), progress: null };

// Smiley's seeded option order (tutor.js `order`), bit for bit: FNV-1a over the seed, then xorshift Fisher-Yates.
export function order(seed, n) {
  let h = 2166136261;
  for (const ch of seed) { h ^= ch.charCodeAt(0); h = Math.imul(h, 16777619); }
  const ix = [...Array(n).keys()];
  for (let i = n - 1; i > 0; i--) {
    h ^= h << 13; h ^= h >>> 17; h ^= h << 5;
    const j = (h >>> 0) % (i + 1);
    [ix[i], ix[j]] = [ix[j], ix[i]];
  }
  return ix;
}

// Answer checking (spec section 6).
export function parseNum(v) {
  const t = String(v).trim().replace(/,/g, '').replace(/\s+/g, '');
  const m = t.match(/^([-+]?\d*\.?\d+(?:e[-+]?\d+)?)([kmgtb%]?)$/i);
  if (!m) return NaN;
  const mult = { k: 1e3, m: 1e6, g: 1e9, b: 1e9, t: 1e12, '%': 1 }[m[2].toLowerCase()] || 1;
  return Number(m[1]) * mult;
}
export function judge(answer, v) {
  if (answer && typeof answer.num === 'number') {
    const x = parseNum(v);
    if (!Number.isFinite(x)) return null;
    return Math.abs(x - answer.num) <= Math.max(Math.abs(answer.num) * (answer.tol ?? 0.02), answer.abs ?? 1e-9);
  }
  const norm = (s) => String(s).trim().toLowerCase().replace(/\s+/g, ' ');
  return (answer?.text || []).some((a) => norm(a) === norm(v));
}

export async function mountLearn(view, ctx) {
  const { api, esc } = ctx;
  const cleanups = [];
  if (!document.querySelector('link[href="/learn.css"]')) { const l = document.createElement('link'); l.rel = 'stylesheet'; l.href = '/learn.css'; document.head.appendChild(l); }
  const page = document.createElement('div');
  page.className = 'page learn';
  view.innerHTML = '';
  view.appendChild(page);
  const id = decodeURIComponent((location.hash.replace(/^#\/?/, '').split(/[?]/)[0].split('/')[1] || '')).trim();
  try {
    if (!cache.course) cache.course = await api('/v1/learn/course');
    if (!cache.progress) { try { cache.progress = (await api('/v1/learn/progress')) || {}; } catch { cache.progress = {}; } }
    if (id) await renderLesson(page, id, ctx, cleanups);
    else renderCourse(page, ctx);
  } catch (e) {
    page.innerHTML = `<div class="notice bad" role="alert"><span>The course could not be loaded. ${esc(e?.message || '')}</span><span class="sp"></span><button type="button" class="btn sm ghost" id="lRetry">Try again</button></div>`;
    page.querySelector('#lRetry').onclick = () => window.dispatchEvent(new HashChangeEvent('hashchange')); // the page is drawn again
  }
  return () => { for (const f of cleanups) { try { f(); } catch { /* already gone */ } } closePop(); };
}

// ------------------------------------------------------------------ helpers
function flatOrder(course) { return course.tracks.flatMap((t) => t.lessons.map((l) => ({ id: l, track: t }))); }
function lessonMeta(id) { return (cache.course.index || {})[id] || null; }
function prog(id) { return cache.progress[id] || {}; }
function pctOf(p) { return p.done ? 1 : p.seen ? (Object.keys(p.quiz || {}).length || Object.keys(p.ex || {}).length ? 0.6 : 0.25) : 0; }
const label = (id) => id.toUpperCase();

async function saveProgress(ctx, id, patch) {
  const p = Object.assign({ seen: false, done: false, quiz: {}, ex: {} }, prog(id), patch, { updated_at: new Date().toISOString() });
  cache.progress[id] = p;
  try { await ctx.api(`/v1/learn/progress/${encodeURIComponent(id)}`, { method: 'PUT', body: p }); }
  catch (e) { if (!saveProgress.warned) { saveProgress.warned = true; ctx.toast?.('Your progress could not be saved. It is kept on this page until you leave.', { kind: 'error' }); } }
  return p;
}

function ring(frac, tone) {
  const r = 9, c = 2 * Math.PI * r;
  return `<svg class="l-ring" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="${r}" class="l-ring-bg"/><circle cx="12" cy="12" r="${r}" class="l-ring-fg" style="stroke:${toneVar(tone)};stroke-dasharray:${(frac * c).toFixed(2)} ${c.toFixed(2)}"/>${frac >= 1 ? '<path d="M8 12.2l2.6 2.6L16 9.4" class="l-ring-ok"/>' : ''}</svg>`;
}

// Course prose: Markdown through the app's renderer, plus [[term|words]] and [[lesson:id|words]].
function prose(ctx, src, inline = false) {
  const links = [];
  const s = String(src ?? '').replace(/\[\[(lesson:)?([a-z0-9_]+)\|([^\]]+)\]\]/gi, (_, isLesson, key, words) => {
    links.push({ lesson: !!isLesson, key, words });
    return `LRNLINK${links.length - 1}LRNEND`;
  });
  let html = ctx.md(s) || '';
  html = html.replace(/LRNLINK(\d+)LRNEND/g, (_, i) => {
    const l = links[+i];
    return l.lesson ? `<a href="#/learn/${ctx.esc(l.key)}" class="l-lesson-link">${ctx.esc(l.words)}</a>`
      : `<a href="#" class="l-term" data-term="${ctx.esc(l.key)}">${ctx.esc(l.words)}</a>`;
  });
  if (inline) html = html.replace(/^\s*<p[^>]*>/, '').replace(/<\/p>\s*$/, '');
  return html;
}

// ------------------------------------------------------------------ the course map
function renderCourse(page, ctx) {
  const { esc } = ctx;
  const c = cache.course;
  const all = flatOrder(c);
  const done = all.filter((x) => prog(x.id).done).length;
  const mins = all.reduce((n, x) => n + (lessonMeta(x.id)?.mins || 6), 0);
  // Continue: the lesson touched most recently that is not finished, else the first one not finished.
  const touched = all.filter((x) => prog(x.id).seen && !prog(x.id).done).sort((a, b) => String(prog(b.id).updated_at || '').localeCompare(String(prog(a.id).updated_at || '')));
  const next = touched[0] || all.find((x) => !prog(x.id).done) || all[0];
  const nm = next && lessonMeta(next.id);
  page.innerHTML = `
    <section class="l-hero">
      <div class="l-hero-t">
        <h2>${esc(c.title || 'Learn')}</h2>
        <p class="l-hero-p">${esc(c.blurb || '')}</p>
        <div class="l-hero-act">
          ${next ? `<a class="btn" href="#/learn/${esc(next.id)}">${done || touched.length ? 'Continue' : 'Start'}: ${esc(label(next.id))} ${esc(nm?.title || '')}</a>` : ''}
          <span class="l-hero-prog"><span class="progress"><i style="width:${Math.round((100 * done) / (all.length || 1))}%"></i></span>${done} of ${all.length} lessons read</span>
        </div>
      </div>
      <dl class="l-stats"><div><dt>Lessons</dt><dd>${all.length}</dd></div><div><dt>Tracks</dt><dd>${c.tracks.length}</dd></div><div><dt>Reading time</dt><dd>${Math.round(mins / 6) / 10} h</dd></div></dl>
    </section>
    <div class="l-tools">
      <input type="search" class="l-find" placeholder="Search lessons" aria-label="Search lessons" spellcheck="false">
      ${(c.paths || []).length ? `<div class="seg l-paths" role="group" aria-label="Reading paths"><button type="button" class="on" data-path="">All tracks</button>${c.paths.map((p) => `<button type="button" data-path="${esc(p.id)}" title="${esc(p.who || '')}">${esc(p.title)}</button>`).join('')}</div>` : ''}
    </div>
    <p class="l-path-who muted small" hidden></p>
    <div class="l-tracks">${c.tracks.map((t) => trackHTML(ctx, t)).join('')}</div>
    <p class="l-none muted" hidden>No lesson matches your search.</p>`;
  const find = page.querySelector('.l-find');
  let path = '';
  const apply = () => {
    const q = find.value.trim().toLowerCase();
    const p = (c.paths || []).find((x) => x.id === path);
    let any = false;
    page.querySelectorAll('.l-track').forEach((sec) => {
      const inPath = !p || p.tracks.includes(sec.dataset.track);
      let shown = 0;
      sec.querySelectorAll('.l-card').forEach((card) => {
        const m = lessonMeta(card.dataset.id) || {};
        const hay = [m.title, m.blurb, ...(m.keywords || []), card.dataset.id].join(' ').toLowerCase();
        const ok = inPath && (!q || hay.includes(q));
        card.hidden = !ok; if (ok) shown++;
      });
      sec.hidden = !shown; if (shown) any = true;
    });
    page.querySelector('.l-none').hidden = any;
    const who = page.querySelector('.l-path-who');
    who.hidden = !p; who.textContent = p ? `${p.who}.` : '';
  };
  find.addEventListener('input', apply);
  page.querySelectorAll('.l-paths button').forEach((b) => b.addEventListener('click', () => {
    path = b.dataset.path; page.querySelectorAll('.l-paths button').forEach((x) => x.classList.toggle('on', x === b)); apply();
  }));
}

function trackHTML(ctx, t) {
  const { esc } = ctx;
  const d = t.lessons.filter((l) => prog(l).done).length;
  return `<section class="l-track" data-track="${esc(t.id)}" style="--l-track:${toneVar(t.tone)}">
    <header class="l-track-h"><span class="l-track-ix">${esc(t.id.toUpperCase())}</span><div><h3>${esc(t.title)}</h3>${t.sub ? `<p class="l-track-sub">${esc(t.sub)}</p>` : ''}</div><span class="l-track-n">${d} / ${t.lessons.length}</span></header>
    <p class="l-track-blurb">${esc(t.blurb || '')}</p>
    <div class="l-cards">${t.lessons.map((id) => {
      const m = lessonMeta(id) || { title: id };
      const p = prog(id);
      return `<a class="l-card${p.done ? ' done' : ''}" href="#/learn/${esc(id)}" data-id="${esc(id)}">
        <span class="l-card-top"><span class="l-card-ix">${esc(label(id))}</span>${ring(pctOf(p), t.tone)}</span>
        <span class="l-card-t">${esc(m.title)}</span>
        <span class="l-card-b">${esc(m.blurb || '')}</span>
        <span class="l-card-m">${m.mins || 6} min${p.done ? ' · read' : p.seen ? ' · started' : ''}</span></a>`;
    }).join('')}</div></section>`;
}

// ------------------------------------------------------------------ a lesson
async function renderLesson(page, id, ctx, cleanups) {
  const { esc, api } = ctx;
  const c = cache.course;
  const all = flatOrder(c);
  const at = all.findIndex((x) => x.id === id);
  if (at < 0) { page.innerHTML = `<div class="empty"><h2>There is no lesson called ${esc(id)}</h2><p><a class="btn" href="#/learn">Back to the course</a></p></div>`; return; }
  page.innerHTML = '<div class="l-loading muted">Opening the lesson…</div>';
  let L = cache.lessons.get(id);
  if (!L) { L = await api(`/v1/learn/lessons/${encodeURIComponent(id)}`); cache.lessons.set(id, L); }
  if (!cache.glossary) api('/v1/learn/glossary').then((g) => { cache.glossary = g; }).catch(() => {});
  const track = all[at].track;
  const prev = all[at - 1], next = all[at + 1];
  const inTrack = track.lessons.indexOf(id) + 1;
  const P = prog(id);
  const termName = (k) => cache.glossary?.terms?.[k]?.term || k.replace(/_/g, ' ');
  const anims = new Map((L.anims || []).map((a) => [a.id, a]));
  page.innerHTML = `<article class="l-lesson" style="--l-track:${toneVar(track.tone)}">
    <nav class="l-crumb" aria-label="Where you are"><a href="#/learn">Course</a><span aria-hidden="true">›</span><span><i class="l-dot"></i>${esc(track.title)}</span></nav>
    <header class="l-head">
      <p class="l-kicker"><span class="l-ix">${esc(label(id))}</span>lesson ${inTrack} of ${track.lessons.length} · ${L.mins || 6} min</p>
      <h2>${esc(L.title)}</h2>
      <p class="l-blurb">${prose(ctx, L.blurb, true)}</p>
      <div class="l-metas">
        ${(L.terms || []).length ? `<p><span class="l-meta-k">terms</span><span class="l-meta-v">${L.terms.map((t) => `<a href="#" class="l-chip l-term" data-term="${esc(t)}">${esc(termName(t))}</a>`).join('')}</span></p>` : ''}
        ${(L.prereq || []).length ? `<p><span class="l-meta-k">builds on</span><span class="l-meta-v">${L.prereq.map((x) => `<a class="l-chip" href="#/learn/${esc(x)}">${esc(label(x))} · ${esc(lessonMeta(x)?.title || '')}</a>`).join('')}</span></p>` : ''}
        ${(L.concordance || []).length ? `<p><span class="l-meta-k">also taught in</span><span class="l-meta-v">${L.concordance.map((x) => `<span class="l-chip plain">${esc(x.course)} · ${esc(x.lec)}</span>`).join('')}</span></p>` : ''}
      </div>
    </header>
    ${(L.goals || []).length ? `<section class="l-goals"><h3>By the end of this lesson you can</h3><ul>${L.goals.map((g) => `<li>${prose(ctx, g, true)}</li>`).join('')}</ul></section>` : ''}
    <div class="l-body"></div>
    ${(L.takeaways || []).length ? `<section class="l-take"><h3>What to keep</h3><ol>${L.takeaways.map((g) => `<li>${prose(ctx, g, true)}</li>`).join('')}</ol></section>` : ''}
    <div class="l-ex-host"></div>
    <div class="l-quiz-host"></div>
    ${(L.readings || []).length ? `<section class="l-read"><h3>Go deeper</h3><ul>${L.readings.map((r) => `<li><span class="l-read-t">${r.url ? `<a href="${esc(r.url)}" target="_blank" rel="noopener noreferrer">${esc(r.title)}</a>` : esc(r.title)}</span>${r.who ? `<span class="l-read-w">${esc(r.who)}${r.year ? ', ' + esc(r.year) : ''}</span>` : ''}${r.why ? `<span class="l-read-y">${prose(ctx, r.why, true)}</span>` : ''}</li>`).join('')}</ul></section>` : ''}
    <nav class="l-nav" aria-label="Move through the course">
      ${prev ? `<a class="l-nav-b prev" href="#/learn/${esc(prev.id)}"><span class="l-nav-k">previous</span><span class="l-nav-t">${esc(label(prev.id))} ${esc(lessonMeta(prev.id)?.title || '')}</span></a>` : '<span></span>'}
      <button type="button" class="btn ghost sm l-mark${P.done ? ' on' : ''}">${P.done ? '✓ Read' : 'Mark as read'}</button>
      ${next ? `<a class="l-nav-b next" href="#/learn/${esc(next.id)}"><span class="l-nav-k">next${next.track.id !== track.id ? ' · ' + esc(next.track.title) : ''}</span><span class="l-nav-t">${esc(label(next.id))} ${esc(lessonMeta(next.id)?.title || '')}</span></a>` : '<a class="l-nav-b next" href="#/learn"><span class="l-nav-k">done</span><span class="l-nav-t">Back to the course</span></a>'}
    </nav>
  </article>`;
  const body = page.querySelector('.l-body');
  for (const b of L.body || []) {
    if (b.anim) {
      const a = anims.get(b.anim);
      if (!a) continue;
      const host = document.createElement('div');
      body.appendChild(host);
      try { cleanups.push(a.kind === 'scene' ? scenePlayer(host, a, ctx, track.tone) : framePlayer(host, a, ctx, track.tone)); }
      catch (e) { host.innerHTML = `<div class="notice bad">This figure could not be drawn.</div>`; console.warn('learn figure', a.id, e); }
    } else if (b.h) body.insertAdjacentHTML('beforeend', `<h3 class="l-h">${esc(b.h)}</h3>`);
    else if (b.callout) body.insertAdjacentHTML('beforeend', `<div class="l-callout ${esc(b.callout)}">${b.label ? `<b>${esc(b.label)}</b>` : ''}${prose(ctx, b.md)}</div>`);
    else if (b.code != null) body.insertAdjacentHTML('beforeend', `<div class="l-code">${ctx.md('```' + (b.lang || '') + '\n' + b.code + '\n```')}</div>`);
    else if (b.md) body.insertAdjacentHTML('beforeend', `<div class="l-prose">${prose(ctx, b.md)}</div>`);
  }
  // Progress: opening counts as seen; the end of the lesson, the first question right, or the button, as read.
  const markBtn = page.querySelector('.l-mark');
  const setMark = (on) => { markBtn.classList.toggle('on', on); markBtn.textContent = on ? '✓ Read' : 'Mark as read'; };
  const markDone = (on = true) => { if (!!prog(id).done === on) return; saveProgress(ctx, id, { seen: true, done: on }); setMark(on); };
  if (!P.seen) saveProgress(ctx, id, { seen: true });
  markBtn.addEventListener('click', () => markDone(!prog(id).done));
  if ((L.exercises || []).length) renderExercises(page.querySelector('.l-ex-host'), L, ctx);
  if ((L.quiz || []).length) renderQuiz(page.querySelector('.l-quiz-host'), L, ctx, markDone);
  const endIo = new IntersectionObserver((es) => { if (es.some((e) => e.isIntersecting)) { markDone(true); endIo.disconnect(); } }, { threshold: 0.6 });
  // Only after the reader has scrolled: a short lesson on a tall screen is not "read" on opening.
  const sc = page.closest('.view') || window;
  const onScroll = () => { endIo.observe(page.querySelector('.l-nav')); sc.removeEventListener('scroll', onScroll); };
  sc.addEventListener('scroll', onScroll, { passive: true });
  cleanups.push(() => { endIo.disconnect(); sc.removeEventListener('scroll', onScroll); });
  // Glossary popovers and lesson links.
  page.addEventListener('click', (e) => {
    const t = e.target.closest('.l-term');
    if (t) { e.preventDefault(); openTerm(t, t.dataset.term, ctx); }
  });
  // ← and → move between lessons when the focus is not in a field or a figure.
  const onKey = (e) => {
    if (e.defaultPrevented || e.altKey || e.metaKey || e.ctrlKey || e.shiftKey) return;
    if (e.target.closest?.('input, textarea, select, [contenteditable], .l-fig')) return;
    if (e.key === 'ArrowLeft' && prev) ctx.route(`#/learn/${prev.id}`);
    if (e.key === 'ArrowRight' && next) ctx.route(`#/learn/${next.id}`);
  };
  document.addEventListener('keydown', onKey);
  cleanups.push(() => document.removeEventListener('keydown', onKey));
  (page.closest('.view') || document.scrollingElement).scrollTop = 0;
}

// ------------------------------------------------------------------ glossary popover
let pop = null;
function closePop() { if (pop) { pop.remove(); pop = null; document.removeEventListener('keydown', popKey, true); document.removeEventListener('mousedown', popOutside, true); } }
function popKey(e) { if (e.key === 'Escape') { e.stopPropagation(); const from = pop?._from; closePop(); from?.focus?.(); } }
function popOutside(e) { if (pop && !pop.contains(e.target) && !e.target.closest('.l-term')) closePop(); }
async function openTerm(anchor, key, ctx) {
  const { esc } = ctx;
  closePop();
  if (!cache.glossary) { try { cache.glossary = await ctx.api('/v1/learn/glossary'); } catch { cache.glossary = { terms: {} }; } }
  const t = cache.glossary.terms?.[key];
  pop = document.createElement('div');
  pop.className = 'l-pop';
  pop.setAttribute('role', 'dialog');
  pop.setAttribute('aria-label', t ? t.term : key);
  pop._from = anchor;
  pop.innerHTML = t ? `<b class="l-pop-t">${esc(t.term)}</b><p class="l-pop-s">${prose(ctx, t.short, true)}</p>${t.body ? `<p class="l-pop-b">${prose(ctx, t.body, true)}</p>` : ''}
    ${(t.see || []).length ? `<p class="l-pop-see">See also ${t.see.map((s) => `<a href="#" class="l-term" data-term="${esc(s)}">${esc(cache.glossary.terms[s]?.term || s)}</a>`).join(' · ')}</p>` : ''}
    ${t.lesson ? `<p class="l-pop-l"><a href="#/learn/${esc(t.lesson)}">Open lesson ${esc(label(t.lesson))}: ${esc(lessonMeta(t.lesson)?.title || '')} →</a></p>` : ''}`
    : `<p class="muted">No definition for “${esc(key)}”.</p>`;
  pop.addEventListener('click', (e) => { const s = e.target.closest('.l-term'); if (s) { e.preventDefault(); openTerm(anchor, s.dataset.term, ctx); } });
  document.body.appendChild(pop);
  const r = anchor.getBoundingClientRect(), w = Math.min(360, window.innerWidth - 24);
  pop.style.width = w + 'px';
  pop.style.left = clamp(r.left, 12, window.innerWidth - w - 12) + 'px';
  const below = r.bottom + 8, h = pop.offsetHeight;
  pop.style.top = (below + h < window.innerHeight - 8 ? below : Math.max(8, r.top - h - 8)) + 'px';
  document.addEventListener('keydown', popKey, true);
  document.addEventListener('mousedown', popOutside, true);
}

// ------------------------------------------------------------------ exercises
function renderExercises(host, L, ctx) {
  const { esc } = ctx;
  const xs = L.exercises;
  const solved = () => xs.filter((_, k) => prog(L.id).ex?.[k]).length;
  host.innerHTML = `<section class="l-ex"><header><h3>Problem set</h3><span class="l-ex-n">${solved()} of ${xs.length} solved</span></header>
    <p class="l-ex-intro muted small">Work these out on paper first. Numbers are checked to within a couple of per cent; type the number alone (1.5e9 and 1.5b both work).</p>
    ${xs.map((x, k) => `<div class="l-ex-item${prog(L.id).ex?.[k] ? ' ok' : ''}" data-k="${k}">
      <div class="l-ex-q"><span class="l-ex-ix">${k + 1}</span><div>${prose(ctx, x.q)}</div></div>
      <div class="l-ex-a">
        <input type="text" class="mono" placeholder="${x.answer && typeof x.answer.num === 'number' ? 'your answer' : 'your answer, in words'}" aria-label="Answer to problem ${k + 1}" spellcheck="false" autocomplete="off">
        ${x.unit ? `<span class="l-ex-u">${esc(x.unit)}</span>` : ''}
        <button type="button" class="btn sm" data-act="check">Check</button>
        ${x.hint ? '<button type="button" class="btn sm ghost" data-act="hint">Hint</button>' : ''}
        <button type="button" class="btn sm ghost" data-act="sol">Worked solution</button>
        <span class="l-ex-r" aria-live="polite"></span>
      </div>
      <div class="l-ex-hint" hidden>${x.hint ? prose(ctx, x.hint) : ''}</div>
      <div class="l-ex-sol" hidden>${prose(ctx, x.solution || '')}</div></div>`).join('')}</section>`;
  host.querySelectorAll('.l-ex-item').forEach((item) => {
    const k = +item.dataset.k, x = xs[k];
    const inp = item.querySelector('input'), out = item.querySelector('.l-ex-r');
    const check = () => {
      const ok = judge(x.answer, inp.value);
      if (ok == null) { out.textContent = 'That is not a number this can read.'; out.className = 'l-ex-r wrong'; return; }
      out.textContent = ok ? 'Correct.' : 'Not yet. The hint may help.';
      out.className = 'l-ex-r ' + (ok ? 'right' : 'wrong');
      if (ok && !prog(L.id).ex?.[k]) {
        item.classList.add('ok');
        saveProgress(ctx, L.id, { ex: Object.assign({}, prog(L.id).ex, { [k]: true }) }).then(() => { host.querySelector('.l-ex-n').textContent = `${solved()} of ${xs.length} solved`; });
      }
    };
    item.addEventListener('click', (e) => {
      const b = e.target.closest('[data-act]'); if (!b) return;
      if (b.dataset.act === 'check') check();
      if (b.dataset.act === 'hint') item.querySelector('.l-ex-hint').hidden = false;
      if (b.dataset.act === 'sol') item.querySelector('.l-ex-sol').hidden = false;
    });
    inp.addEventListener('keydown', (e) => { if (e.key === 'Enter') check(); });
  });
}

// ------------------------------------------------------------------ quiz
function renderQuiz(host, L, ctx, markDone) {
  const qs = L.quiz;
  host.innerHTML = `<section class="l-quiz"><h3>Check yourself${qs.length > 1 ? ` <span class="l-quiz-n">${qs.length} questions</span>` : ''}</h3>
    ${qs.map((q, k) => `<div class="l-q" data-k="${k}"><p class="l-q-q">${qs.length > 1 ? `<span class="l-q-ix">${k + 1}</span>` : ''}${prose(ctx, q.q, true)}</p>
      <div class="l-q-opts">${order(`${L.id}#${k}`, q.options.length).map((i) => `<button type="button" class="l-q-opt" data-i="${i}">${prose(ctx, q.options[i].label, true)}</button>`).join('')}</div>
      <div class="l-q-why" hidden></div></div>`).join('')}</section>`;
  const allRight = () => qs.every((q, k) => { const p = prog(L.id).quiz?.[k]; return p != null && q.options[p]?.right; });
  host.querySelectorAll('.l-q').forEach((block) => {
    const k = +block.dataset.k, q = qs[k];
    const why = block.querySelector('.l-q-why');
    const reveal = (i, quiet) => {
      const o = q.options[i];
      why.hidden = false;
      why.className = 'l-q-why ' + (o.right ? 'right' : 'wrong');
      why.innerHTML = `<b>${o.right ? 'Yes.' : 'Not quite.'}</b> ${prose(ctx, o.why, true)}`;
      block.querySelectorAll('.l-q-opt').forEach((b) => {
        const j = +b.dataset.i;
        b.classList.toggle('picked', j === i);
        b.classList.toggle('right', !!q.options[j].right);
        b.setAttribute('aria-pressed', j === i ? 'true' : 'false');
      });
      if (quiet) return;
      saveProgress(ctx, L.id, { quiz: Object.assign({}, prog(L.id).quiz, { [k]: i }) }).then(() => { if (o.right && (k === 0 || allRight())) markDone(true); });
    };
    block.querySelectorAll('.l-q-opt').forEach((b) => b.addEventListener('click', () => reveal(+b.dataset.i)));
    const prior = prog(L.id).quiz?.[k];
    if (prior != null && q.options[prior]) reveal(+prior, true);
  });
}

// ------------------------------------------------------------------ the transport (shared by both players)
const ICON_PLAY = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5.5v13l10-6.5z"/></svg>';
const ICON_PAUSE = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M8 5h3v14H8zM13 5h3v14h-3z"/></svg>';
function figureShell(host, a, ctx, tone) {
  const { esc } = ctx;
  host.innerHTML = `<figure class="l-fig" data-fig="${esc(a.id)}" style="--l-track:${toneVar(tone)}" tabindex="-1">
    <figcaption class="l-fig-head"><span class="l-fig-t">${esc(a.title || '')}</span></figcaption>
    <div class="l-fig-ctl" hidden></div>
    <div class="l-fig-stage"></div>
    <div class="l-tx" hidden>
      <button type="button" class="l-tx-play" aria-label="Play">${ICON_PLAY}</button>
      <button type="button" class="l-tx-b" data-tx="back" aria-label="Back one step" title="Back one step">‹</button>
      <button type="button" class="l-tx-b" data-tx="fwd" aria-label="Forward one step" title="Forward one step">›</button>
      <span class="l-tx-track"><input type="range" class="l-tx-scrub" min="0" max="1000" step="1" value="0" aria-label="Position in the figure"><span class="l-tx-marks" aria-hidden="true"></span></span>
      <button type="button" class="l-tx-b" data-tx="reset" aria-label="Back to the start" title="Back to the start">↺</button>
    </div>
    <div class="l-steps" role="tablist" hidden></div>
    <div class="l-step-cap" aria-live="polite" hidden></div>
    <div class="l-fig-cap">${prose(ctx, a.caption || '', true)}</div>
    ${a.note ? `<div class="l-fig-note">${prose(ctx, a.note, true)}</div>` : ''}
  </figure>`;
  const fig = host.firstElementChild;
  return {
    fig, stage: fig.querySelector('.l-fig-stage'), tx: fig.querySelector('.l-tx'), play: fig.querySelector('.l-tx-play'),
    scrub: fig.querySelector('.l-tx-scrub'), marks: fig.querySelector('.l-tx-marks'), steps: fig.querySelector('.l-steps'),
    cap: fig.querySelector('.l-step-cap'), ctl: fig.querySelector('.l-fig-ctl'),
  };
}
function stepChips(sh, labels, onPick) {
  sh.steps.hidden = labels.length < 2;
  sh.steps.innerHTML = labels.map((l, i) => `<button type="button" class="l-step" role="tab" data-i="${i}"><b>${i + 1}</b>${l}</button>`).join('');
  sh.steps.querySelectorAll('.l-step').forEach((b) => b.addEventListener('click', () => onPick(+b.dataset.i)));
  return (cur) => sh.steps.querySelectorAll('.l-step').forEach((b, i) => { b.classList.toggle('on', i === cur); b.setAttribute('aria-selected', i === cur ? 'true' : 'false'); });
}
function segControl(sh, ctx, lab, opts, value, onPick) {
  const { esc } = ctx;
  sh.ctl.hidden = false;
  const g = document.createElement('div');
  g.className = 'l-ctl';
  g.innerHTML = `<span class="l-ctl-k">${esc(lab)}</span><span class="seg" role="group" aria-label="${esc(lab)}">${opts.map((o) => `<button type="button" data-v="${esc(o.value)}" class="${o.value === value ? 'on' : ''}" aria-pressed="${o.value === value}">${esc(o.label)}</button>`).join('')}</span>`;
  g.querySelectorAll('button').forEach((b) => b.addEventListener('click', () => {
    g.querySelectorAll('button').forEach((x) => { x.classList.toggle('on', x === b); x.setAttribute('aria-pressed', String(x === b)); });
    onPick(b.dataset.v);
  }));
  sh.ctl.appendChild(g);
}
// Autoplay once a sixth of the figure is on screen, pause when it leaves.
function visibility(fig, onShow, onHide) {
  const io = new IntersectionObserver((es) => { for (const e of es) (e.isIntersecting ? onShow : onHide)(); }, { threshold: 0.15 });
  io.observe(fig);
  return () => io.disconnect();
}

// ------------------------------------------------------------------ frame player (spec 4.1)
function framePlayer(host, a, ctx, tone) {
  const sh = figureShell(host, a, ctx, tone);
  const still = reduced();
  const [w, h] = a.size || [720, 300];
  sh.stage.classList.add('l-frames');
  sh.stage.style.maxWidth = `${Math.min(760, w * 1.25)}px`;
  sh.stage.innerHTML = `<div class="l-frames-box" style="aspect-ratio:${w} / ${h}"></div>`;
  const box = sh.stage.firstElementChild;
  const seqs = { '': a.frames || [] };
  for (const o of a.variants?.options || []) seqs[o.key] = o.frames || [];
  let vkey = '', frames = seqs[''], i = 0, playing = false, timer = 0, wantPlay = !still && a.mode === 'time';
  const imgs = new Map();
  const img = (f) => {
    if (!imgs.has(f.src)) {
      const el = document.createElement('img');
      el.src = `/learn/figures/${f.src}`; el.alt = f.label || ''; el.decoding = 'async'; el.draggable = false;
      if (f.size) el.style.objectFit = 'contain';
      box.appendChild(el); imgs.set(f.src, el);
    }
    return imgs.get(f.src);
  };
  let mark = () => {};
  const show = (k, instant) => {
    i = clamp(k, 0, frames.length - 1);
    const f = frames[i];
    const el = img(f);
    for (const x of imgs.values()) { x.classList.toggle('instant', !!(instant || still)); x.classList.toggle('on', x === el); }
    if (frames[i + 1]) img(frames[i + 1]); // fetch the next one ahead
    sh.scrub.value = frames.length > 1 ? Math.round((1000 * i) / (frames.length - 1)) : 1000;
    mark(i);
    sh.cap.hidden = !f.caption; sh.cap.innerHTML = f.caption ? prose(ctx, f.caption, true) : '';
  };
  const setup = () => {
    sh.tx.hidden = frames.length < 2;
    sh.scrub.max = 1000;
    sh.marks.innerHTML = frames.length > 1 ? frames.map((_, k) => `<i style="left:${((100 * k) / (frames.length - 1)).toFixed(2)}%"></i>`).join('') : '';
    mark = stepChips(sh, frames.map((f) => ctx.esc(f.label || '')), (k) => { pause(); show(k); });
  };
  const tick = () => {
    clearTimeout(timer);
    if (!playing) return;
    timer = setTimeout(() => {
      if (i >= frames.length - 1) { if (a.loop) show(0); else { pause(); return; } } else show(i + 1);
      tick();
    }, frames[i].ms || a.ms || 1600);
  };
  function play() {
    if (frames.length < 2) return;
    if (i >= frames.length - 1 && !a.loop) show(0);
    playing = true; sh.play.innerHTML = ICON_PAUSE; sh.play.setAttribute('aria-label', 'Pause'); sh.fig.classList.add('playing'); tick();
  }
  function pause() { playing = false; clearTimeout(timer); sh.play.innerHTML = ICON_PLAY; sh.play.setAttribute('aria-label', 'Play'); sh.fig.classList.remove('playing'); }
  sh.play.addEventListener('click', () => { wantPlay = false; playing ? pause() : play(); });
  sh.tx.addEventListener('click', (e) => {
    const b = e.target.closest('[data-tx]'); if (!b) return;
    pause(); wantPlay = false;
    if (b.dataset.tx === 'back') show(i - 1); else if (b.dataset.tx === 'fwd') show(i + 1); else show(0);
  });
  sh.scrub.addEventListener('input', () => { pause(); wantPlay = false; show(Math.round((+sh.scrub.value / 1000) * (frames.length - 1))); });
  if (a.variants?.options?.length) {
    const opts = [{ value: '', label: a.variants.default || 'as shown' }, ...a.variants.options.map((o) => ({ value: o.key, label: o.label }))];
    segControl(sh, ctx, a.variants.label || 'setting', opts, '', (v) => { vkey = v; frames = seqs[vkey]; setup(); show(Math.min(i, frames.length - 1)); });
  }
  setup();
  show(still ? frames.length - 1 : 0, true);
  const stopVis = visibility(sh.fig, () => { if (wantPlay && !playing) { wantPlay = false; play(); } }, () => { if (playing) { pause(); wantPlay = true; } });
  return () => { pause(); stopVis(); };
}

// ------------------------------------------------------------------ scene player (spec 4.2)
const NUM = new Set(['x', 'y', 'w', 'h', 'r', 'size', 'opacity', 'progress', 'max', 'pad', 'width', 'value']);
function primOf(el) { for (const k of ['box', 'token', 'arrow', 'bars', 'label', 'highlight']) if (el[k]) return k; return null; }
function applySet(state, set) {
  const out = Object.assign({}, state);
  for (const [id, props] of Object.entries(set || {})) if (out[id]) out[id] = Object.assign({}, out[id], props);
  return out;
}
function mixProps(a, b, e) {
  if (a === b) return a;
  const out = {};
  for (const k of new Set([...Object.keys(a), ...Object.keys(b)])) {
    const x = a[k], y = b[k];
    if (x === undefined) { if (e >= 0.5) out[k] = y; continue; } // a prop the step adds switches on halfway, as any non-tweened one
    if (y === undefined) { out[k] = x; continue; }
    if (NUM.has(k) && typeof x === 'number' && typeof y === 'number') out[k] = x + (y - x) * e;
    else if ((k === 'values' || k === 'rect') && Array.isArray(x) && Array.isArray(y) && x.length === y.length && x.every((v) => typeof v === 'number')) out[k] = x.map((v, i) => v + (y[i] - v) * e);
    else out[k] = e < 0.5 ? x : y;
  }
  return out;
}
function mixState(A, B, e) {
  if (e <= 0) return A;
  if (e >= 1) return B;
  const out = {};
  for (const id of Object.keys(B)) out[id] = A[id] ? mixProps(A[id], B[id], e) : B[id];
  return out;
}

// The timeline of a scene, without the DOM (spec 4.2): the desktop player computes the same states, and
// scripts/learn_anim_check.mjs compares the two at every step boundary and inside every tween.
export function sceneModel(a) {
  const els = a.elements || [];
  const prims = {}; const base = {};
  for (const el of els) { const p = primOf(el); prims[el.id] = p; base[el.id] = Object.assign({}, el[p]); }
  const steps = a.steps || [];
  const S = [base];
  for (const s of steps) S.push(applySet(S[S.length - 1], s.set));
  const holdDef = a.hold ?? 900;
  const spans = []; let T = 0;
  for (const s of steps) { const ms = s.ms ?? a.ms ?? 700, hold = s.hold ?? holdDef; spans.push({ start: T, ms, hold }); T += ms + hold; }
  const endOf = (k) => (k < 0 ? 0 : spans[k].start + spans[k].ms);
  const stateAt = (t) => {
    if (!steps.length) return base;
    let k = spans.findIndex((sp, j) => t < (spans[j + 1]?.start ?? Infinity));
    if (k < 0) k = steps.length - 1;
    const sp = spans[k];
    const u = sp.ms ? clamp((t - sp.start) / sp.ms, 0, 1) : 1;
    return mixState(S[k], S[k + 1], ease(u));
  };
  // The step whose caption shows: the last one whose tween has ended (-1 before the first).
  const stepAt = (t) => { let k = -1; for (let j = 0; j < spans.length; j++) if (t >= endOf(j) - 1e-6) k = j; return k; };
  const overlay = (st, key) => applySet(st, a.variants?.[key]?.set || {});
  return { els, prims, steps, spans, T, endOf, stateAt, stepAt, overlay, render: (st) => renderScene(els, prims, st) };
}

function scenePlayer(host, a, ctx, tone) {
  const sh = figureShell(host, a, ctx, tone);
  const still = reduced();
  const [VW, VH] = a.view || [760, 260];
  const { els, prims, steps, T, endOf, stateAt, stepAt } = sceneModel(a);
  // Variants.
  const ctrls = a.controls || [];
  const vals = Object.fromEntries(ctrls.map((c) => [c.key, c.value]));
  const vkey = () => ctrls.map((c) => `${c.key}=${vals[c.key]}`).join('&');
  let overlay = ctrls.length ? (a.variants?.[vkey()]?.set || {}) : {}, overlayFrom = null, vT0 = 0;
  // SVG.
  sh.stage.classList.add('l-scene');
  sh.stage.style.maxWidth = `${VW * 1.25}px`;
  const svg = document.createElementNS(SVGNS, 'svg');
  svg.setAttribute('viewBox', `0 0 ${VW} ${VH}`);
  svg.setAttribute('role', 'img');
  svg.setAttribute('aria-label', a.title || 'figure');
  sh.stage.appendChild(svg);
  let t = 0, playing = false, raf = 0, last = 0, wantPlay = !still && a.autoplay !== false, tween = 0;
  let shown = '';
  const mark = stepChips(sh, steps.map((s) => ctx.esc(s.label || '')), (k) => goStep(k));
  sh.tx.hidden = steps.length < 1;
  sh.marks.innerHTML = steps.length > 1 ? steps.map((_, k) => `<i style="left:${((100 * endOf(k)) / (T || 1)).toFixed(2)}%"></i>`).join('') : '';
  function draw() {
    let st = stateAt(t);
    let ov = applySet(st, overlay);
    if (overlayFrom) {
      const e = clamp((performance.now() - vT0) / 500, 0, 1);
      ov = mixState(applySet(st, overlayFrom), ov, ease(e));
      if (e >= 1) overlayFrom = null;
    }
    st = ov;
    // During a hold the picture does not change: leave the SVG alone (only the scrub moves).
    const markup = renderScene(els, prims, st);
    if (markup !== shown) { svg.innerHTML = markup; shown = markup; }
    sh.scrub.value = T ? Math.round((1000 * t) / T) : 1000;
    const k = stepAt(t);
    mark(k);
    const cap = k >= 0 ? steps[k].caption : '';
    sh.cap.hidden = !cap; sh.cap.textContent = cap || '';
  }
  function loop(ts) {
    if (!playing && !overlayFrom) { raf = 0; return; }
    if (playing) {
      const dt = last ? Math.min(100, ts - last) : 0; last = ts;
      t += dt;
      if (t >= T) { if (a.loop) t = 0; else { t = T; pause(); } }
    }
    draw();
    raf = requestAnimationFrame(loop);
  }
  const kick = () => { if (!raf) { last = 0; raf = requestAnimationFrame(loop); } };
  function play() {
    if (!steps.length) return;
    if (t >= T) t = 0;
    playing = true; sh.play.innerHTML = ICON_PAUSE; sh.play.setAttribute('aria-label', 'Pause'); sh.fig.classList.add('playing'); kick();
  }
  function pause() { playing = false; cancelAnimationFrame(tween); sh.play.innerHTML = ICON_PLAY; sh.play.setAttribute('aria-label', 'Play'); sh.fig.classList.remove('playing'); }
  // Going to a step tweens time like Smiley's goStep: 340 + 220 x the share of the timeline crossed, eased.
  function seekTo(target) {
    pause(); wantPlay = false;
    cancelAnimationFrame(tween);
    if (still) { t = target; draw(); return; }
    const from = t, t0 = performance.now(), dur = 340 + 220 * Math.abs(target - from) / (T || 1);
    const run = (now) => { const k = clamp((now - t0) / dur, 0, 1); t = from + (target - from) * ease(k); draw(); if (k < 1) tween = requestAnimationFrame(run); };
    tween = requestAnimationFrame(run);
  }
  const goStep = (k) => seekTo(k < 0 ? 0 : endOf(clamp(k, 0, steps.length - 1)));
  sh.play.addEventListener('click', () => { wantPlay = false; playing ? pause() : play(); });
  sh.tx.addEventListener('click', (e) => {
    const b = e.target.closest('[data-tx]'); if (!b) return;
    const k = stepAt(t);
    if (b.dataset.tx === 'back') goStep(k - 1); else if (b.dataset.tx === 'fwd') goStep(Math.min(steps.length - 1, k + 1)); else { pause(); wantPlay = false; t = 0; draw(); }
  });
  sh.scrub.addEventListener('input', () => { pause(); wantPlay = false; cancelAnimationFrame(tween); t = (+sh.scrub.value / 1000) * T; draw(); });
  for (const c of ctrls) {
    segControl(sh, ctx, c.label || c.key, c.options.map((o) => ({ value: o, label: o })), c.value, (v) => {
      vals[c.key] = v;
      overlayFrom = still ? null : overlay; vT0 = performance.now();
      overlay = a.variants?.[vkey()]?.set || {};
      if (still) draw(); else kick();
    });
  }
  t = still ? T : 0;
  draw();
  const stopVis = visibility(sh.fig, () => { if (wantPlay && !playing) { wantPlay = false; play(); } }, () => { if (playing) { pause(); wantPlay = true; } });
  return () => { pause(); cancelAnimationFrame(raf); stopVis(); };
}

// The six primitives, as SVG markup (spec 4.2). Sizes are virtual units; the viewBox scales them.
const xmlEsc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const n2 = (v) => (Number.isFinite(v) ? Math.round(v * 100) / 100 : 0);
function rectOf(prim, p, rects) {
  switch (prim) {
    case 'box': case 'bars': return [p.x, p.y, p.w, p.h];
    case 'token': { const size = p.size ?? 13; const w = p.w ?? String(p.text ?? '').length * 0.62 * size + 16; return [p.x, p.y, w, p.h ?? 26]; }
    case 'label': { const size = p.size ?? 12; const w = String(p.text ?? '').length * 0.55 * size; const x = p.align === 'center' ? p.x - w / 2 : p.align === 'right' ? p.x - w : p.x; return [x, p.y - size / 2, w, size]; }
    case 'highlight': return p.rect || rects[p.target] || [0, 0, 0, 0];
    default: return null;
  }
}
function edgePoint(r, from, to) {
  const cx = r[0] + r[2] / 2, cy = r[1] + r[3] / 2;
  const dx = to[0] - cx, dy = to[1] - cy, len = Math.hypot(dx, dy) || 1;
  const s = Math.min(Math.abs(dx) > 1e-9 ? r[2] / 2 / Math.abs(dx) : Infinity, Math.abs(dy) > 1e-9 ? r[3] / 2 / Math.abs(dy) : Infinity);
  const k = Math.min(1, Number.isFinite(s) ? s : 0);
  return [cx + dx * k + (dx / len) * 4, cy + dy * k + (dy / len) * 4];
}
function renderScene(els, prims, st) {
  const rects = {};
  for (const el of els) { const r = rectOf(prims[el.id], st[el.id], rects); if (r) rects[el.id] = r; }
  const out = [];
  for (const el of els) {
    const prim = prims[el.id], p = st[el.id];
    if (!p) continue;
    const op = p.opacity ?? 1;
    if (op <= 0.001) continue;
    out.push(`<g opacity="${n2(op)}">${drawPrim(prim, p, rects)}</g>`);
  }
  return out.join('');
}
function drawPrim(prim, p, rects) {
  const col = (t, d) => toneVar(t || d);
  const text = (x, y, s, size, extra = '') => `<text x="${n2(x)}" y="${n2(y + 0.35 * size)}" font-size="${n2(size)}" ${extra}>${xmlEsc(s)}</text>`;
  switch (prim) {
    case 'box': {
      const tone = p.tone || 'muted', fill = p.fill || 'soft', size = p.size ?? 13, c = col(tone);
      const fillStyle = fill === 'solid' ? `fill:${c}` : fill === 'none' ? 'fill:none' : `fill:${c};fill-opacity:.14`;
      const ink = fill === 'solid' ? 'var(--lt-panel)' : 'var(--lt-text)';
      const cx = p.x + p.w / 2, cy = p.y + p.h / 2;
      let s = `<rect x="${n2(p.x)}" y="${n2(p.y)}" width="${n2(p.w)}" height="${n2(p.h)}" rx="${n2(p.r ?? 6)}" style="${fillStyle}"/><rect x="${n2(p.x)}" y="${n2(p.y)}" width="${n2(p.w)}" height="${n2(p.h)}" rx="${n2(p.r ?? 6)}" style="fill:none;stroke:${c};stroke-width:${tone === 'accent' ? 1.8 : 1}"/>`;
      if (p.sub) {
        s += text(cx, cy - 0.45 * size, p.text, size, `text-anchor="middle" font-weight="600" style="fill:${ink}"`);
        s += text(cx, cy + 0.6 * size, p.sub, size * 0.82, `text-anchor="middle" style="fill:${fill === 'solid' ? ink : 'var(--lt-muted)'}"`);
      } else if (p.text) s += text(cx, cy, p.text, size, `text-anchor="middle" font-weight="600" style="fill:${ink}"`);
      return s;
    }
    case 'token': {
      const tone = p.tone || 'text', size = p.size ?? 13, [x, y, w, h] = rectOf('token', p), c = col(tone);
      const fill = tone === 'text' ? 'fill:var(--lt-panel2)' : `fill:${c};fill-opacity:.14`;
      return `<rect x="${n2(x)}" y="${n2(y)}" width="${n2(w)}" height="${n2(h)}" rx="5" style="${fill}"/><rect x="${n2(x)}" y="${n2(y)}" width="${n2(w)}" height="${n2(h)}" rx="5" style="fill:none;stroke:${tone === 'text' ? 'var(--lt-border)' : c};stroke-width:1"/>`
        + text(x + w / 2, y + h / 2, p.text, size, `text-anchor="middle" class="mono" style="fill:${c}"`);
    }
    case 'label': {
      const size = p.size ?? 12, anchor = p.align === 'center' ? 'middle' : p.align === 'right' ? 'end' : 'start';
      return text(p.x, p.y, p.text, size, `text-anchor="${anchor}" font-weight="${p.weight ?? 400}" ${p.mono ? 'class="mono"' : ''} style="fill:${col(p.tone, 'text')}"`);
    }
    case 'highlight': {
      const r = p.rect || rects[p.target]; if (!r) return '';
      const pad = p.pad ?? 6, c = col(p.tone, 'accent');
      return `<rect x="${n2(r[0] - pad)}" y="${n2(r[1] - pad)}" width="${n2(r[2] + 2 * pad)}" height="${n2(r[3] + 2 * pad)}" rx="8" style="fill:${c};fill-opacity:.12;stroke:${c};stroke-width:1.8"/>`;
    }
    case 'arrow': {
      const c = col(p.tone, 'muted');
      const at = (v) => (typeof v === 'string' ? rects[v] : null);
      let pts;
      if (Array.isArray(p.points) && p.points.length >= 2) pts = p.points.map((q) => [q[0], q[1]]);
      else {
        const ra = at(p.from), rb = at(p.to);
        const ca = ra ? [ra[0] + ra[2] / 2, ra[1] + ra[3] / 2] : p.from, cb = rb ? [rb[0] + rb[2] / 2, rb[1] + rb[3] / 2] : p.to;
        if (!ca || !cb) return '';
        pts = [ra ? edgePoint(ra, ca, cb) : ca, rb ? edgePoint(rb, cb, ca) : cb];
      }
      const prog = clamp(p.progress ?? 1, 0, 1);
      if (prog <= 0) return '';
      const segs = []; let total = 0;
      for (let i = 1; i < pts.length; i++) { const l = Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]); segs.push(l); total += l; }
      let left = total * prog; const drawn = [pts[0]];
      for (let i = 1; i < pts.length && left > 0; i++) {
        const l = segs[i - 1];
        if (left >= l) { drawn.push(pts[i]); left -= l; } else { const f = left / (l || 1); drawn.push([pts[i - 1][0] + (pts[i][0] - pts[i - 1][0]) * f, pts[i - 1][1] + (pts[i][1] - pts[i - 1][1]) * f]); left = 0; }
      }
      const width = p.width ?? 1.5;
      let s = `<polyline points="${drawn.map((q) => `${n2(q[0])},${n2(q[1])}`).join(' ')}" style="fill:none;stroke:${c};stroke-width:${width}${p.dashed ? ';stroke-dasharray:5 4' : ''}"/>`;
      if (p.head !== false && drawn.length >= 2) {
        const [x1, y1] = drawn[drawn.length - 2], [x2, y2] = drawn[drawn.length - 1];
        const ang = Math.atan2(y2 - y1, x2 - x1), hd = 7;
        s += `<path d="M${n2(x2)},${n2(y2)} L${n2(x2 - hd * Math.cos(ang - 0.45))},${n2(y2 - hd * Math.sin(ang - 0.45))} L${n2(x2 - hd * Math.cos(ang + 0.45))},${n2(y2 - hd * Math.sin(ang + 0.45))} Z" style="fill:${c}"/>`;
      }
      if (p.label) {
        const m = drawn[Math.floor((drawn.length - 1) / 2)], m2 = drawn[Math.ceil((drawn.length - 1) / 2)];
        const mx = pts.length === 2 ? (pts[0][0] + pts[1][0]) / 2 : (m[0] + m2[0]) / 2, my = pts.length === 2 ? (pts[0][1] + pts[1][1]) / 2 : (m[1] + m2[1]) / 2;
        s += text(mx, my - 8, p.label, 11, 'text-anchor="middle" style="fill:var(--lt-muted)"');
      }
      return s;
    }
    case 'bars': {
      const vals = p.values || [], n = vals.length || 1, labels = p.labels || [];
      const max = p.max ?? Math.max(1e-9, ...vals.map((v) => Math.abs(v)));
      const fmt = p.format ?? 2, show = p.showValues !== false, horiz = p.orient === 'h';
      let s = '';
      vals.forEach((v, i) => {
        const tone = (p.tones && p.tones[i]) || p.tone || 'blue', c = col(tone);
        const f = clamp(v / (max || 1e-9), 0, 1);
        if (!horiz) {
          const slot = p.w / n, bw = slot * 0.78, x = p.x + i * slot + (slot - bw) / 2, bh = f * p.h, y = p.y + p.h - bh;
          s += `<rect x="${n2(x)}" y="${n2(y)}" width="${n2(bw)}" height="${n2(Math.max(0, bh))}" rx="3" style="fill:${c};fill-opacity:.85"/>`;
          if (show) s += text(x + bw / 2, y - 9, Number(v).toFixed(fmt), 11, 'text-anchor="middle" class="mono" style="fill:var(--lt-text)"');
          if (labels[i] != null) s += text(x + bw / 2, p.y + p.h + 13, labels[i], 11, 'text-anchor="middle" style="fill:var(--lt-muted)"');
        } else {
          const slot = p.h / n, bh = slot * 0.78, y = p.y + i * slot + (slot - bh) / 2, bw = f * p.w;
          s += `<rect x="${n2(p.x)}" y="${n2(y)}" width="${n2(Math.max(0, bw))}" height="${n2(bh)}" rx="3" style="fill:${c};fill-opacity:.85"/>`;
          if (show) s += text(p.x + bw + 6, y + bh / 2, Number(v).toFixed(fmt), 11, 'class="mono" style="fill:var(--lt-text)"');
          if (labels[i] != null) s += text(p.x - 6, y + bh / 2, labels[i], 11, 'text-anchor="end" style="fill:var(--lt-muted)"');
        }
      });
      if (p.ref && typeof p.ref.value === 'number') {
        const c = col(p.ref.tone, 'accent'), f = clamp(p.ref.value / (max || 1e-9), 0, 1);
        if (!horiz) { const y = p.y + p.h - f * p.h; s += `<line x1="${n2(p.x)}" y1="${n2(y)}" x2="${n2(p.x + p.w)}" y2="${n2(y)}" style="stroke:${c};stroke-width:1.2;stroke-dasharray:5 4"/>`; if (p.ref.label) s += text(p.x + p.w, y - 8, p.ref.label, 11, `text-anchor="end" style="fill:${c}"`); }
        else { const x = p.x + f * p.w; s += `<line x1="${n2(x)}" y1="${n2(p.y)}" x2="${n2(x)}" y2="${n2(p.y + p.h)}" style="stroke:${c};stroke-width:1.2;stroke-dasharray:5 4"/>`; if (p.ref.label) s += text(x + 4, p.y - 6, p.ref.label, 11, `style="fill:${c}"`); }
      }
      return s;
    }
    default: return '';
  }
}
