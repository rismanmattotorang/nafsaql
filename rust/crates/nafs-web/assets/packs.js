// Knowledge packs (Phase 48): adding web addresses to a pack, its sources and their updates, what belongs in it,
// studying one source, and where its sources disagree. Vanilla ES module; the Knowledge page and Chat mount it.
//
//   createPacks(ctx, host)   ctx = the page's helpers, host = { kb(), root(), busy(), onChange(), ask(units, draft) }

const SCOPES = [['page', 'This page only'], ['linked', 'Pages it links to'], ['section', 'Pages under this address'], ['site', 'The whole site']];
const SCOPE_HELP = {
  page: 'One page is read.',
  linked: 'The pages this page links to in its text are read too, the closest to the subject first.',
  section: 'For a book or a manual: every page below this address, in its order.',
  site: 'Any page of this site, the closest to the subject first.',
};
const KIND = { encyclopedia: 'Encyclopedia article', book: 'Book', documentation: 'Documentation', article: 'Article', index: 'List of links', file: 'File' };
const STATE = { queued: ['Waiting', 'warn'], crawling: ['Reading pages', 'warn'], ready: ['Ready', 'ok'], stopped: ['Stopped', 'ok'], failed: ['Failed', 'bad'] };
const SKIP = { robots: 'The site asks programs not to read it', out_of_scope: 'Outside what you chose', duplicate: 'Already in this pack', criteria: 'Does not fit this pack', no_text: 'Almost no text', needs_scripts: 'Shows its text only in a browser',
  too_large: 'Too large', type: 'Not a page or a document', gone: 'No longer there', unreachable: 'Could not be fetched', unreadable: 'Could not be read', removed: 'You removed it' };
const REFRESH = [['manual', 'Only when I ask'], ['daily', 'Every day'], ['weekly', 'Every week'], ['monthly', 'Every month']];
const RELEVANCE = [[0, 'Any page'], [0.35, 'Related pages'], [0.5, 'Closely related pages']];

// Only web addresses become links, whatever a stored page says.
const safeUrl = (u) => { try { const x = new URL(u); return /^https?:$/.test(x.protocol) ? x.href : null; } catch { return null; } };
/** The page a passage is from, opened at its first words (a text fragment, which browsers scroll to). */
export function citeUrl(url, text) {
  const u = safeUrl(url); if (!u) return null;
  const line = String(text || '').split('\n').map(l => l.replace(/^#{1,6} .*/, '').replace(/^[-*>|\s]+/, '').replace(/[*_`]/g, '').trim()).find(l => l.split(/\s+/).length >= 6);
  if (!line) return u;
  const words = line.split(/\s+/).slice(0, 7).join(' ').replace(/[.,;:]$/, '');
  return `${u.split('#')[0]}#:~:text=${encodeURIComponent(words).replace(/-/g, '%2D')}`;
}
export const readOn = (iso) => { const d = new Date(iso); return isNaN(d) ? '' : d.toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }); };

export function createPacks(ctx, host) {
  const { $, $$, api, esc, icon, modal, confirmDialog, toast, toastErr, guard, plural, ago, fmtCount, humanError, plain } = ctx;
  const S = { units: [], plan: null, url: '', looking: false, error: '', open: new Set(), pages: new Map(), ai: true, seq: 0 };
  const path = (p = '') => `/v1/kb/${encodeURIComponent(host.kb())}${p}`;
  const unitPath = (id, p = '') => path(`/units/${encodeURIComponent(id)}${p}`);
  const open = (u) => u.status === 'queued' || u.status === 'crawling';
  const working = (u) => open(u) || +u.reading > 0;
  const web = () => S.units.filter(u => u.kind === 'web');
  const ext = (url, words) => { const u = safeUrl(url); return u ? `<a href="${esc(u)}" target="_blank" rel="noopener noreferrer">${esc(words)}</a>` : esc(words); };
  const shortUrl = (u) => String(u || '').replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '');

  // ---- the card: an address, what it is, and what to take from it ----
  const card = () => `<div class="card" id="pkCard"><div class="card-h"><h3>From the web</h3><span class="hint small muted">An article, a web book, a manual or a file. The pages are read on this computer and kept in this pack.</span></div>
    <div class="card-b"><form id="pkForm" class="row kb-search" autocomplete="off"><input id="pkUrl" type="text" inputmode="url" placeholder="Paste a web address, e.g. en.wikipedia.org/wiki/Barn_owl" aria-label="Web address to add" value="${esc(S.url)}"><button class="btn" type="submit" id="pkLook">${icon.search}Look at it</button></form>
      <label class="pk-ai small muted"><input type="checkbox" id="pkAi" ${S.ai ? 'checked' : ''}> Let the quick model read it and suggest what to take (up to half a minute)</label>
      <div id="pkPlan" aria-live="polite"></div><div id="pkUnits"></div></div></div>`;

  function mount() {
    const root = host.root(); const f = $('#pkForm', root); if (!f) return;
    f.onsubmit = (e) => { e.preventDefault(); look($('#pkUrl', root).value.trim()); };
    $('#pkAi', root).onchange = (e) => { S.ai = e.target.checked; };
    $('#pkUnits', root).addEventListener('click', act);
    $('#pkUnits', root).addEventListener('change', guard(async (e) => { const s = e.target.closest('[data-refresh]'); if (!s) return;
      await api.patch(unitPath(s.closest('[data-unit]').dataset.unit), { refresh: s.value }); toast(s.value === 'manual' ? 'Checked only when you ask' : 'The source will be checked by itself while the app is running'); await load(); }, 'The schedule was not changed.'));
    drawPlan(); drawUnits();
  }

  async function look(url) {
    if (!url || S.looking) return; const my = ++S.seq; S.url = url; S.looking = true; S.plan = null; S.error = ''; drawPlan();
    try { const p = await api.post(path('/units/preview'), { url, ai: S.ai }); if (my !== S.seq) return;
      const pl = p.plan; S.plan = { p, scope: pl.scope, pages: pl.max_pages, depth: Math.max(1, pl.max_depth), focus: '', refresh: 'manual', graph: false, only: false, picks: new Set(pl.picks.map(x => x.url)) }; }
    catch (e) { if (my === S.seq) S.error = humanError(e); }
    if (my === S.seq) { S.looking = false; drawPlan(); }
  }

  function drawPlan() {
    const box = $('#pkPlan', host.root()); if (!box) return; const b = $('#pkLook', host.root()); if (b) b.disabled = S.looking;
    if (S.looking) { box.innerHTML = `<div class="pk-plan"><div><span class="spin"></span> Reading the page${S.ai ? ' and thinking about what is worth taking' : ''}…</div></div>`; return; }
    if (S.error) { box.innerHTML = `<div class="notice bad" role="alert">${icon.alert}<span>${esc(S.error)}</span></div>`; return; }
    if (!S.plan) { box.innerHTML = ''; return; }
    const t = S.plan, p = t.p, pl = p.plan; const picks = pl.picks || [], many = t.scope !== 'page';
    const facts = (p.facts || []).slice(0, 8);
    box.innerHTML = `<div class="pk-plan"><div class="row" style="align-items:flex-start;gap:10px"><div style="flex:1;min-width:0"><h4>${esc(p.title)}</h4>
        <div class="tiny faint">${esc(KIND[p.kind] || p.kind)} · ${fmtCount(p.words)} words${p.lang ? ` · ${esc(p.lang)}` : ''} · ${ext(p.url, shortUrl(p.url))}</div></div><button type="button" class="ibtn" id="pkClose" aria-label="Close this preview" title="Close">${icon.x}</button></div>
      ${p.existing ? `<div class="notice">${icon.alert}<span>This address is already in this pack. Check it for changes in the list below.</span></div>` : ''}${p.note ? `<div class="notice warn">${icon.alert}<span>${esc(p.note)}</span></div>` : ''}
      <p class="small">${esc(pl.summary || p.description || '')}</p>
      ${facts.length ? `<details class="pk-more"><summary>${plural(p.facts.length, 'fact')} stated on the page</summary><dl class="kv small">${facts.map(f => `<dt>${esc(f.label)}</dt><dd>${esc(f.value)}</dd>`).join('')}</dl></details>` : ''}
      ${(p.outline || []).length ? `<details class="pk-more"><summary>Outline (${p.outline.length})</summary><ul class="pk-outline small">${p.outline.map(h => `<li style="margin-left:${Math.max(0, h.level - 2) * 14}px">${esc(h.text)}</li>`).join('')}</ul></details>` : ''}
      <fieldset class="pk-take"><legend>What to take</legend><div class="seg" role="group" aria-label="What to take">${SCOPES.map(([k, l]) => `<button type="button" data-scope="${k}" class="${t.scope === k ? 'on' : ''}">${l}</button>`).join('')}</div>
        <p class="tiny faint">${t.scope === pl.scope ? esc(pl.reason) : SCOPE_HELP[t.scope]}</p>
        ${many ? `<div class="row pk-nums"><label class="f">At most<input type="number" id="pkN" min="1" max="500" value="${t.pages}"> </label><label class="f">Links away<input type="number" id="pkD" min="1" max="5" value="${t.depth}"></label>
          <label class="f" style="flex:1">Look for (optional)<input type="text" id="pkF" maxlength="500" placeholder="${esc(pl.subject || p.title)}" value="${esc(t.focus)}"></label></div>
          ${picks.length && t.scope === pl.scope ? `<div class="small">Suggested ${pl.by === 'model' ? 'by the quick model' : 'from the page'}, read first:</div><div class="pk-picks">${picks.map((x, i) => `<label title="${esc(x.context || x.url)}"><input type="checkbox" data-pick="${i}" ${t.picks.has(x.url) ? 'checked' : ''}> ${esc(x.text || shortUrl(x.url))}</label>`).join('')}</div>
          <label class="small"><input type="checkbox" id="pkOnly" ${t.only ? 'checked' : ''}> Only these, nothing else</label>` : ''}` : ''}
        <div class="row pk-nums"><label class="f">Check for changes<select id="pkR">${REFRESH.map(([v, l]) => `<option value="${v}" ${t.refresh === v ? 'selected' : ''}>${l}</option>`).join('')}</select></label>
          <label class="small" style="align-self:flex-end"><input type="checkbox" id="pkG" ${t.graph ? 'checked' : ''}> Read the pages for the knowledge graph too (slow: about 15 seconds a passage)</label></div></fieldset>
      <div class="row"><button class="btn" type="button" id="pkAdd" ${p.existing ? 'disabled' : ''}>${icon.plus}Add to this pack</button><span class="tiny faint">${many ? `Up to ${plural(t.pages, 'page')}, with a pause between requests to be polite to the site.` : 'One page.'} Please respect the site's terms and copyright.</span></div></div>`;
    $('#pkClose', box).onclick = () => { S.plan = null; drawPlan(); };
    $$('[data-scope]', box).forEach(x => x.onclick = () => { keep(); t.scope = x.dataset.scope; if (t.scope !== 'page' && t.pages < 2) t.pages = 20; drawPlan(); $(`[data-scope="${t.scope}"]`, box)?.focus(); });
    const keep = () => { const v = (id) => $(id, box); if (v('#pkN')) { t.pages = Math.min(500, Math.max(1, +v('#pkN').value || 1)); t.depth = Math.min(5, Math.max(1, +v('#pkD').value || 1)); t.focus = v('#pkF').value.trim(); }
      t.refresh = v('#pkR').value; t.graph = v('#pkG').checked; if (v('#pkOnly')) t.only = v('#pkOnly').checked;
      $$('[data-pick]', box).forEach(c => { const u = picks[+c.dataset.pick].url; c.checked ? t.picks.add(u) : t.picks.delete(u); }); };
    $('#pkAdd', box).onclick = async (e) => { keep(); e.target.disabled = true; const same = t.scope === pl.scope;
      try { await api.post(path('/units'), { url: p.url, title: p.title, summary: pl.summary, scope: t.scope, max_pages: many ? t.pages : 1, max_depth: many ? t.depth : 0, focus: t.focus, picks: many && same ? picks.map(x => x.url).filter(u => t.picks.has(u)) : [],
          only_picks: many && same && t.only, graph: t.graph, refresh: t.refresh });
        S.plan = null; S.url = ''; const i = $('#pkUrl', host.root()); if (i) i.value = ''; drawPlan(); toast(`Reading “${p.title}”`); await load(); host.onChange(); }
      catch (err) { e.target.disabled = false; toastErr(err, 'The source was not added.'); } };
  }

  // ---- the web sources of the pack ----
  const counts = (o) => [[o.new, 'new'], [o.changed, 'changed'], [o.gone, 'no longer there'], [o.unchanged, 'unchanged']].filter(x => +x[0]).map(([n, w]) => `${n} ${w}`).join(', ');
  function unitHTML(u) {
    let [label, cls] = STATE[u.status] || [u.status, 'warn']; const pr = u.progress || {};
    if (u.status === 'crawling') label = `Reading page ${Math.min((+pr.kept || 0) + 1, +pr.max_pages || 1)} of at most ${+pr.max_pages || +u.plan?.max_pages || 1}`;
    else if (+u.reading) { label = `Storing ${plural(+u.reading, 'page')}`; cls = 'warn'; }
    else if (u.status === 'ready' && +u.embedded < +u.passages && host.meaning()) { label = `Indexing ${Math.floor(100 * u.embedded / u.passages)}%`; cls = 'warn'; }
    const on = S.open.has(u.id), pages = S.pages.get(u.id), o = u.outcome;
    return `<div class="pk-uh"><button type="button" class="pk-tog" data-a="open" aria-expanded="${on}" aria-label="Pages of ${esc(u.title)}">▶</button>
        <div class="pk-ut"><div class="kb-dtitle">${esc(u.title)}</div><div class="tiny faint">${ext(u.url, shortUrl(u.url))} · ${plural(+u.pages, 'page')} · ${fmtCount(u.passages)} passages${u.checked_at ? ` · checked ${ago(u.checked_at)}` : ''}${+u.gone ? ` · <span class="kb-err">${plural(+u.gone, 'page')} no longer at the source</span>` : ''}</div>
          ${u.error ? `<div class="tiny kb-err">${esc(plain(u.error))}</div>` : ''}${o && u.checked_at && !open(u) ? `<div class="tiny muted">Last check: ${esc(counts(o) || 'nothing found')}${+o.skipped_total ? ` · ${plural(+o.skipped_total, 'page')} left out` : ''}</div>` : ''}</div>
        <span class="kb-state ${cls}">${cls === 'warn' ? '<span class="spin"></span>' : ''}${esc(label)}</span>
        <div class="pk-ua">${open(u) ? `<button class="btn sm ghost" type="button" data-a="stop">Stop</button>` : `<button class="btn sm ghost" type="button" data-a="ask" ${+u.pages ? '' : 'disabled'}>Ask</button><button class="btn sm ghost" type="button" data-a="study" ${+u.pages ? '' : 'disabled'}>Study</button><button class="btn sm ghost" type="button" data-a="refresh">Check for changes</button>`}
          <button class="ibtn" type="button" data-a="del" aria-label="Delete ${esc(u.title)}" title="Delete">${icon.x}</button></div></div>
      ${on ? `<div class="pk-body"><div class="row pk-nums"><label class="small">Check for changes <select data-refresh aria-label="When to check ${esc(u.title)}">${REFRESH.map(([v, l]) => `<option value="${v}" ${u.refresh === v ? 'selected' : ''}>${l}</option>`).join('')}</select></label><button type="button" class="linkbtn" data-a="rename">Rename</button></div>
        ${!pages ? '<div class="tiny faint"><span class="spin"></span> Loading the pages…</div>' : `<ul class="pk-pages">${pages.map(d => `<li data-doc="${esc(d.id)}"><span class="pk-pt">${ext(d.url, d.title)} <span class="tiny faint">${fmtCount(d.n_chunks)} passages${d.fetched_at ? ` · read ${esc(readOn(d.fetched_at))}` : ''}${d.changed_at ? ` · changed ${esc(readOn(d.changed_at))}` : ''}</span>${d.gone ? ' <span class="tag warn">No longer at the source</span>' : ''}${d.error ? `<div class="tiny kb-err">${esc(plain(d.error))}</div>` : ''}</span>
          <button type="button" class="btn sm ghost" data-a="read" ${d.status === 'ready' || +d.n_chunks ? '' : 'disabled'}>Passages</button><button type="button" class="ibtn" data-a="drop" aria-label="Remove the page ${esc(d.title)}" title="Remove this page">${icon.x}</button></li>`).join('') || '<li class="small muted">No pages.</li>'}</ul>`}
        ${o && (o.skipped || []).length ? `<details class="pk-more"><summary>${plural(+o.skipped_total, 'page')} left out, and why</summary><ul class="pk-skips small">${o.skipped.map(s => `<li>${ext(s.url, shortUrl(s.url))}<span class="faint"> · ${esc(SKIP[s.reason] || s.reason)}${s.detail ? `: ${esc(s.detail)}` : ''}</span></li>`).join('')}</ul></details>` : ''}</div>` : ''}`;
  }
  function drawUnits() {
    const box = $('#pkUnits', host.root()); if (!box) return; const us = web();
    if (!us.length) { box.innerHTML = ''; return; }
    const have = new Map($$('[data-unit]', box).map(x => [x.dataset.unit, x])); let prev = null;
    for (const u of us) {
      let el = have.get(u.id); if (!el) { el = document.createElement('div'); el.className = 'pk-unit'; el.dataset.unit = u.id; } have.delete(u.id);
      const html = unitHTML(u);
      // A row is rewritten only when it changed, and not under an open list someone is choosing from.
      if (el._h !== html && document.activeElement?.closest('[data-unit]') !== el || !el._h) { el._h = html; el.innerHTML = html; }
      else if (el._h !== html) { const a = document.activeElement?.dataset?.a; if (document.activeElement?.tagName !== 'SELECT') { const more = $$('details', el).map(d => d.open); el._h = html; el.innerHTML = html; $$('details', el).forEach((d, i) => { d.open = !!more[i]; }); if (a) $(`[data-a="${a}"]:not([disabled])`, el)?.focus({ preventScroll: true }); } }
      const want = prev ? prev.nextElementSibling : box.firstElementChild; if (want !== el) box.insertBefore(el, want); prev = el;
    }
    have.forEach(el => el.remove());
  }
  async function loadPages(id) { const r = await api.get(unitPath(id)); S.pages.set(id, r.documents || []); }
  async function load() {
    const kb = host.kb(); if (!kb) { S.units = []; return; }
    const r = await api.get(path('/units')); if (kb !== host.kb()) return;
    const was = new Map(S.units.map(u => [u.id, u])); S.units = r.units || [];
    for (const u of web()) { const b = was.get(u.id);
      if (S.open.has(u.id) && (!S.pages.has(u.id) || !b || b.pages !== u.pages || b.passages !== u.passages || b.checked_at !== u.checked_at)) await loadPages(u.id).catch(() => {});
      if (b && open(b) && !open(u)) { u.status === 'failed' ? toast(`“${u.title}” could not be read. The reason is beside it.`, { kind: 'error' }) : toast(`“${u.title}”: ${counts(u.outcome || {}) || 'nothing to add'}`); host.onChange(); } }
    drawUnits();
  }
  const act = guard(async (e) => {
    const b = e.target.closest('[data-a]'); if (!b || b.disabled) return; const id = b.closest('[data-unit]').dataset.unit, u = S.units.find(x => x.id === id); if (!u) return; const doc = (S.pages.get(id) || []).find(d => d.id === b.closest('[data-doc]')?.dataset.doc);
    switch (b.dataset.a) {
      case 'open': if (S.open.delete(id)) return drawUnits(); S.open.add(id); drawUnits(); await loadPages(id); return drawUnits();
      case 'stop': await api.post(unitPath(id, '/stop')); toast('Stopping. The pages read so far are kept.'); return load();
      case 'refresh': await api.post(unitPath(id, '/refresh')); toast(`Checking “${u.title}” for changes`); await load(); return host.onChange();
      case 'ask': return host.ask([id], '');
      case 'study': return study(u);
      case 'rename': return rename(u);
      case 'read': return host.passages(doc);
      case 'drop': if (!await confirmDialog({ title: `Remove “${doc.title}”?`, ok: 'Remove', body: '<p class="small">The page and its passages are deleted from this pack. Checking the source again will not bring it back.</p>' })) return;
        await api.del(path(`/documents/${encodeURIComponent(doc.id)}`)); S.pages.delete(id); await load(); return host.onChange();
      case 'del': if (!await confirmDialog({ title: `Delete “${u.title}”?`, body: `<p class="small">Its ${plural(+u.pages, 'page')}, their passages and the facts only they state are deleted from this pack. This cannot be undone; the address can be added again.</p>` })) return;
        b.disabled = true; await api.del(unitPath(id)); S.open.delete(id); S.pages.delete(id); toast('Deleted'); await load(); return host.onChange();
    }
  }, 'That did not work.');
  function rename(u) {
    modal(`<h3 style="margin-top:0">Rename source</h3><form id="pkRen" class="stack" autocomplete="off"><label class="f">Name<input id="pkRn" type="text" maxlength="200" value="${esc(u.title)}"></label><div class="rerr" id="pkRe" role="alert"></div><div class="row" style="justify-content:flex-end"><button class="btn" type="submit">Save</button></div></form>`);
    $('#pkRn').focus(); $('#pkRn').select();
    $('#pkRen').onsubmit = async (e) => { e.preventDefault(); try { await api.patch(unitPath(u.id), { title: $('#pkRn').value }); $('#modal').close(); await load(); host.onChange(); } catch (err) { $('#pkRe').textContent = humanError(err); } };
  }

  // ---- what belongs in the pack ----
  const words = (s) => s.split(/[,\n]/).map(x => x.trim()).filter(Boolean);
  const criteria = guard(async () => {
    const c = await api.get(path('/criteria')); const rel = +c.min_relevance || 0;
    const opts = RELEVANCE.some(r => Math.abs(r[0] - rel) < 0.01) ? RELEVANCE : [...RELEVANCE, [rel, `At least ${Math.round(rel * 100)}% related`]];
    modal(`<h3 style="margin-top:0">What belongs in this pack</h3><p class="small muted">These rules decide which pages are kept when a source is read. The address you add yourself and the files you upload are always kept.</p>
      <form id="pkCr" class="stack" autocomplete="off"><label class="f">What the pack is about<input id="crAbout" type="text" maxlength="500" placeholder="For example: the biology and protection of owls" value="${esc(c.about)}"></label>
      <label class="f">How close a page must be to that<select id="crRel">${opts.map(([v, l]) => `<option value="${v}" ${Math.abs(v - rel) < 0.01 ? 'selected' : ''}>${esc(l)}</option>`).join('')}</select></label>
      <label class="f">Keep a page only if it has one of these words<input id="crIn" type="text" placeholder="owl, nest, prey" value="${esc((c.include || []).join(', '))}"></label>
      <label class="f">Leave out pages with any of these words<input id="crEx" type="text" placeholder="cookie policy, sign in" value="${esc((c.exclude || []).join(', '))}"></label>
      <div class="row"><label class="f">Fewest words on a page<input id="crMin" type="number" min="0" max="10000" value="${+c.min_words || 0}"></label><label class="f">Languages<input id="crLang" type="text" placeholder="en, id (empty: any)" value="${esc((c.languages || []).join(', '))}"></label></div>
      <div class="rerr" id="crErr" role="alert"></div><div class="row" style="justify-content:flex-end"><button class="btn" type="submit">Save</button></div></form>`);
    $('#pkCr').onsubmit = async (e) => { e.preventDefault(); const v = (id) => $(id).value;
      try { await api.put(path('/criteria'), { about: v('#crAbout').trim(), min_relevance: +v('#crRel'), include: words(v('#crIn')), exclude: words(v('#crEx')), min_words: +v('#crMin') || 0, languages: words(v('#crLang')) }); $('#modal').close(); toast('Saved. It applies to pages read from now on.'); }
      catch (err) { $('#crErr').textContent = humanError(err); } };
  }, 'The rules could not be loaded.');

  // ---- study one source: its outline and key terms, and questions whose answers are quoted from it ----
  const study = guard(async (u) => {
    const s = await api.get(unitPath(u.id, '/study')); const T = { items: [], next: 0, dropped: 0, busy: false, err: '', shown: new Set() };
    modal(`<h3 style="margin-top:0">Study: ${esc(s.title)}</h3><div class="pk-study"><section><h4>Key terms</h4><div class="pk-terms">${s.terms.map(t => `<button type="button" class="rchip" data-term="${esc(t)}">${esc(t)}</button>`).join('') || '<span class="small muted">None found.</span>'}</div>
        <h4>Outline</h4>${s.pages.map(p => `<details class="pk-more" ${s.pages.length === 1 ? 'open' : ''}><summary>${esc(p.title)} <span class="tiny faint">${plural(p.passages, 'passage')}</span></summary><p class="small muted">${esc(p.lead)}</p><ul class="pk-outline small">${p.sections.filter(x => x[0]).map(x => `<li><button type="button" class="linkbtn" data-sec="${esc(p.doc_id)}" data-ord="${+x[1]}">${esc(x[0])}</button></li>`).join('')}</ul></details>`).join('')}</section>
      <section><h4>Test yourself</h4><p class="small muted">The quick model writes questions from this source. A question is shown only if its answer is quoted from the text, word for word.</p><div id="pkQs"></div></section></div>`);
    const draw = () => { const box = $('#pkQs'); if (!box) return;
      box.innerHTML = `${T.items.map((q, i) => `<div class="pk-q"><b>${i + 1}. ${esc(q.question)}</b>${T.shown.has(i) ? `<p>${esc(q.answer)}</p><blockquote>“${esc(q.quote)}”</blockquote><div class="tiny faint">${esc(q.doc_title)}${q.heading && q.heading !== q.doc_title ? ` › ${esc(q.heading)}` : ''} · <button type="button" class="linkbtn" data-src="${i}">Read the passage</button></div>` : `<div><button type="button" class="btn sm ghost" data-show="${i}">Show the answer</button></div>`}</div>`).join('')}
        ${T.err ? `<div class="small kb-err" role="alert">${esc(T.err)}</div>` : ''}<div class="row">${T.next == null ? '<span class="small muted">Every passage has been used.</span>' : `<button type="button" class="btn sm" id="pkMore" ${T.busy ? 'disabled' : ''}>${T.busy ? '<span class="spin"></span> Writing and checking…' : T.items.length ? 'Three more' : 'Write three questions'}</button>`}${T.dropped ? `<span class="tiny faint">${plural(T.dropped, 'question')} did not pass the check and ${T.dropped === 1 ? 'is' : 'are'} not shown.</span>` : ''}</div>`;
      $$('[data-show]', box).forEach(b => b.onclick = () => { T.shown.add(+b.dataset.show); draw(); });
      $$('[data-src]', box).forEach(b => b.onclick = () => { const q = T.items[+b.dataset.src]; host.passages({ id: q.doc_id, title: q.doc_title }, { chunkId: q.chunk_id, query: q.answer }); });
      const m = $('#pkMore'); if (m) m.onclick = async () => { T.busy = true; T.err = ''; draw();
        try { const r = await api.post(unitPath(u.id, '/questions'), { n: 3, start: T.next || 0 }); T.items.push(...r.questions); T.next = r.next ?? null; T.dropped += r.dropped; if (!r.questions.length) T.err = 'No question passed the check this time.'; } catch (e) { T.err = humanError(e); }
        T.busy = false; draw(); }; };
    draw();
    $$('[data-term]').forEach(b => b.onclick = () => { $('#modal').close(); host.ask([u.id], `What does this source say about ${b.dataset.term}?`); });
    $$('[data-sec]').forEach(b => b.onclick = () => host.passages({ id: b.dataset.sec, title: s.pages.find(p => p.doc_id === b.dataset.sec)?.title }, { ord: +b.dataset.ord }));
  }, 'The source could not be opened.');

  // ---- where sources disagree ----
  const conflicts = guard(async () => {
    const r = await api.get(path('/graph/conflicts')); const list = r.conflicts || [];
    modal(`<h3 style="margin-top:0">Where your sources disagree</h3><p class="small muted">Something that can have only one answer has more than one in this pack. Both sentences are shown: which one is right is for you to judge.</p>
      ${list.map(c => `<div class="pk-conf"><div><b>${esc(c.subject)}</b> ${esc(String(c.predicate).replace(/_/g, ' '))}</div><ul>${c.values.map((v, i) => `<li><b>${esc(v.value)}</b>${v.quote ? `<blockquote>“${esc(v.quote)}”</blockquote>` : ''}<div class="tiny faint">${esc(v.doc_title || '')}${v.url ? ` · ${ext(citeUrl(v.url, v.quote) || v.url, 'Open the page')}` : ''}</div></li>`).join('')}</ul></div>`).join('') || '<p class="small">No disagreements found.</p>'}`);
  }, 'The comparison could not be made.');
  const conflictCount = async () => { try { return (await api.get(path('/graph/conflicts'))).conflicts.length; } catch { return 0; } };

  return { card, mount, load, criteria, study, conflicts, conflictCount, busy: () => web().some(working), reset: () => { S.units = []; S.plan = null; S.error = ''; S.looking = false; S.seq++; S.url = ''; S.open.clear(); S.pages.clear(); }, units: () => S.units };
}

/** Chat: choose which sources of a pack an answer may use. Returns the chosen unit ids, or null when cancelled. */
export async function pickUnits(ctx, kb, name, chosen) {
  const { $, $$, api, esc, modal, plural } = ctx; const us = (await api.get(`/v1/kb/${encodeURIComponent(kb)}/units`)).units || [];
  return new Promise((done) => {
    const on = new Set((chosen || []).filter(id => us.some(u => u.id === id)));
    modal(`<h3 style="margin-top:0">Answer from which sources?</h3><p class="small muted">Of “${esc(name)}”. With none chosen, every source is used.</p><div class="row"><input type="search" id="puQ" placeholder="Find a source" aria-label="Find a source" style="flex:1"></div>
      <ul class="pk-pick">${us.map(u => `<li><label><input type="checkbox" value="${esc(u.id)}" ${on.has(u.id) ? 'checked' : ''}> <span>${esc(u.title)}</span> <span class="tiny faint">${u.kind === 'web' ? `web · ${plural(+u.pages, 'page')}` : 'file'}</span></label></li>`).join('') || '<li class="small muted">This pack is empty.</li>'}</ul>
      <div class="row" style="justify-content:flex-end"><button type="button" class="btn ghost" id="puAll">Use every source</button><button type="button" class="btn" id="puOk">Use the chosen ones</button></div>`);
    let out = null; const close = (v) => { out = v; $('#modal').close(); };
    $('#modal').addEventListener('close', () => done(out), { once: true });
    $('#puQ').oninput = (e) => { const q = e.target.value.toLowerCase(); $$('.pk-pick li').forEach(li => { li.hidden = !li.textContent.toLowerCase().includes(q); }); };
    $('#puAll').onclick = () => close([]); $('#puOk').onclick = () => close($$('.pk-pick input:checked').map(x => x.value));
  });
}
