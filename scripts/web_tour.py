#!/usr/bin/env python3
"""The Web half of the parity test: the desktop tour's steps, done in the Web UI.

The desktop app has a scripted tour (`desktop/src/tour.rs`, `--features tour`) that walks every page against a
running gateway: it asks questions (quick, queued, checked, with a file, thorough), searches, opens the palette,
reads lessons, steps a scene, answers an exercise and a quiz, switches the theme, opens Knowledge and Files, runs
the Code harness and talks in a room. This script does the same steps, with the same names and the same questions,
in a headless Chrome (throw-away profile) driven over the DevTools protocol. It saves a screenshot per step and
writes `report.json` and `report.md` in the same format, so `scripts/ui_parity_check.py` can compare the two.

Usage: python3 scripts/web_tour.py --out DIR [--base http://127.0.0.1:8080]
Needs Google Chrome and the websocket-client package. Questions are real: answers take as long as the models do.
The room it creates is deleted at the end; the chats it starts stay in the history, as the desktop tour's do.
"""
import base64, json, os, shutil, subprocess, sys, tempfile, time, urllib.request

import websocket

args = sys.argv[1:]
BASE = args[args.index("--base") + 1] if "--base" in args else "http://127.0.0.1:8080"
OUT = args[args.index("--out") + 1] if "--out" in args else "web_tour"
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
PORT = 9341
W, H = 1280, 820


class Tab:
    def __init__(self, ws_url):
        self.ws = websocket.create_connection(ws_url, timeout=120, suppress_origin=True)
        self.n = 0

    def call(self, method, **params):
        self.n += 1
        self.ws.send(json.dumps({"id": self.n, "method": method, "params": params}))
        while True:
            m = json.loads(self.ws.recv())
            if m.get("id") == self.n:
                if "error" in m:
                    raise RuntimeError(f"{method}: {m['error']}")
                return m.get("result", {})

    def js(self, expr):
        r = self.call("Runtime.evaluate", expression=expr, awaitPromise=True, returnByValue=True)
        if r.get("exceptionDetails"):
            raise RuntimeError(r["exceptionDetails"].get("exception", {}).get("description", "script error"))
        return r.get("result", {}).get("value")

    def until(self, expr, secs):
        end = time.time() + secs
        while time.time() < end:
            try:
                if self.js(f"!!({expr})"):  # an element itself comes back as {}, which Python reads as false
                    return True
            except RuntimeError:
                pass
            time.sleep(0.25)
        return False

    def go(self, route):
        self.js(f"location.hash = {json.dumps(route)}")
        time.sleep(0.6)


def api(method, path, body=None):
    req = urllib.request.Request(BASE + path, data=None if body is None else json.dumps(body).encode(), method=method,
                                 headers={"content-type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        raw = r.read()
        return json.loads(raw) if raw else None


rows, n = [], [0]
t0 = time.time()


def snap(tab, name):
    time.sleep(0.45)
    n[0] += 1
    f = f"{n[0]:02d}-{name}.png"
    data = tab.call("Page.captureScreenshot", format="png")["data"]
    open(os.path.join(OUT, f), "wb").write(base64.b64decode(data))
    return f


def check(tab, name, ok, detail):
    shot = snap(tab, name)
    print(f"web tour: {'PASS' if ok else 'FAIL'} {name}: {detail}", flush=True)
    rows.append({"step": name, "ok": bool(ok), "detail": str(detail), "shot": shot, "at_s": round(time.time() - t0)})
    write()


def write():
    passed = sum(r["ok"] for r in rows)
    json.dump({"pass": passed, "total": len(rows), "steps": rows}, open(os.path.join(OUT, "report.json"), "w"), indent=2)
    md = f"# Web tour\n\n{passed} of {len(rows)} steps passed.\n\n| # | Step | Result | Detail | Window |\n|---|---|---|---|---|\n"
    for i, r in enumerate(rows):
        d = r["detail"].replace("|", "/").replace("\n", " ")[:160]
        md += f"| {i + 1} | {r['step']} | {'pass' if r['ok'] else '**fail**'} | {d} | {r['shot']} |\n"
    open(os.path.join(OUT, "report.md"), "w").write(md)


def short(a):
    s = " ".join((a or "").split())
    return s if len(s) <= 110 else s[:110] + "…"


def has(a, words):
    a = (a or "").lower()
    return any(w.lower() in a for w in words)


# ---- chat helpers ----
BUSY = "(document.querySelector('#sendBtn')?.getAttribute('aria-label') === 'Stop the answer')"
QUEUED = "(() => { const c = document.querySelector('#queueChip'); return c && !c.hidden ? (parseInt(c.textContent) || 0) : 0; })()"


def type_in(tab, text):
    tab.js(f"(() => {{ const i = document.querySelector('#input'); i.focus(); i.value = {json.dumps(text)}; i.dispatchEvent(new Event('input', {{bubbles: true}})); }})()")


def send(tab, text):
    type_in(tab, text)
    tab.js("(() => { const pop = document.querySelector('#slashPop'); if (pop) pop.hidden = true; document.querySelector('#input').dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()")


def answer(tab, back=0):
    return tab.js(f"(() => {{ const a = [...document.querySelectorAll('#inner .msg.bot')]; const m = a[a.length - 1 - {back}]; return m ? (m.querySelector('.answer')?.innerText || m.innerText) : ''; }})()") or ""


def ask(tab, text, secs):
    t = time.time()
    send(tab, text)
    time.sleep(0.8)
    done = tab.until(f"!{BUSY} && {QUEUED} === 0", secs)
    return done, answer(tab), time.time() - t


PACK_URL = "https://en.wikipedia.org/wiki/Western_barn_owl"  # the page both tours read (desktop/src/tour.rs)


def packs(tab):
    """Knowledge packs (Phase 48): look at a web page, add it, study it, search and ask within it."""
    kb = api("POST", "/v1/kb", {"name": "Tour pack", "description": "Made by the tour; deleted at its end"})["id"]
    q = lambda s: f"document.querySelector({json.dumps(s)})"
    tab.go("#/")
    tab.go("#/knowledge")
    tab.until(f"[...document.querySelectorAll('#kbList .kb-item')].some(x => x.innerText.includes('Tour pack'))", 20)
    tab.js("[...document.querySelectorAll('#kbList .kb-item')].find(x => x.innerText.includes('Tour pack')).click()")
    tab.until(q("#pkUrl"), 20)
    tab.js(f"{q('#pkUrl')}.value = {json.dumps(PACK_URL)}; {q('#pkLook')}.click()")
    ok = tab.until(q("#pkAdd"), 90)
    title = tab.js(f"{q('#pkPlan h4')}?.innerText || {q('#pkPlan')}?.innerText || ''")
    check(tab, "packs-look", ok, f"a web address was read and a plan suggested: {short(title)}")
    tab.js(q("[data-scope=page]") + ".click()")
    tab.js(q("#pkAdd") + ".click()")
    ok = tab.until("/Ready|Indexing/.test(document.querySelector('#pkUnits .kb-state')?.innerText || '')", 120)
    unit = api("GET", f"/v1/kb/{kb}/units")["units"][0]
    tab.js(q("#pkUnits [data-a=open]") + ".click()")
    time.sleep(1.2)
    check(tab, "packs-add", ok and unit["pages"] > 0, f"the source is ready with {unit['pages']} page(s)")
    tab.js(q("#pkUnits [data-a=study]") + ".click()")
    ok = tab.until("document.querySelectorAll('.pk-terms .rchip').length > 4", 30)
    k = tab.js("document.querySelectorAll('.pk-terms .rchip').length")
    check(tab, "packs-study", ok, f"the source shows its outline and {k} key terms")
    tab.js(q("#modal") + ".close()")
    tab.js(f"(() => {{ const w = {q('#kbWithin')}; w.value = {json.dumps(unit['id'])}; w.dispatchEvent(new Event('change', {{bubbles: true}})); const i = {q('#kbQ')}; i.value = 'what do barn owls eat'; i.closest('form').requestSubmit(); }})()")
    ok = tab.until("document.querySelectorAll('#kbResults .kb-hit').length > 0", 60)
    k = tab.js("document.querySelectorAll('#kbResults .kb-hit').length")
    check(tab, "packs-search", ok, f"a search within that source found {k} passages")
    tab.js(q("#kbCriteria") + ".click()")
    ok = tab.until(q("#crAbout"), 20)
    check(tab, "packs-rules", ok, "the rules for what belongs in the pack")
    tab.js(q("#modal") + ".close()")
    tab.js(q("#pkUnits [data-a=ask]") + ".click()")
    time.sleep(1.5)
    done, a, secs = ask(tab, "What do barn owls mostly eat?", 240)
    k = tab.js("(() => { const m = [...document.querySelectorAll('#inner .msg.bot')].pop(); return m ? m.querySelectorAll('a[href*=\"wikipedia.org\"]').length : 0; })()")
    check(tab, "packs-ask", done and k > 0 and has(a, ["rodent", "mammal", "vole", "mice", "mouse"]), f"{secs:.0f} s, {k} passages with their web page: {short(a)}")
    api("DELETE", f"/v1/kb/{kb}")
    tab.go("#/knowledge")
    ok = tab.until("document.querySelector('#kbList') && ![...document.querySelectorAll('#kbList .kb-item')].some(x => x.innerText.includes('Tour pack'))", 20)
    check(tab, "packs-delete", ok, "the pack was deleted again")


def run(tab):
    ok = tab.until("document.querySelector('#backendPill')?.textContent.includes('Ready')", 60)
    check(tab, "start", ok, "the page opened and the gateway answered its health check" if ok else "not ready in 60 s")

    # ---- Chat ----
    tab.go("#/chat")
    tab.until("document.querySelector('#input')", 15)
    tab.js("document.querySelector('#newConv')?.click()")
    time.sleep(0.5)
    check(tab, "chat-welcome", tab.js("!!document.querySelector('.welcome')"), "a new chat shows the welcome screen")

    type_in(tab, "/")
    rows_n = tab.js("document.querySelectorAll('#slashPop .sl-row').length")
    check(tab, "chat-slash-commands", rows_n >= 8, f"typing / lists {rows_n} commands")
    type_in(tab, "")

    done, a, s = ask(tab, "/quick What is 7 times 8? Answer in one short sentence.", 300)
    check(tab, "chat-quick-answer", done and has(a, ["56"]), f"{s:.1f} s: {short(a)}")

    send(tab, "Name the capital of France in one word.")
    time.sleep(0.4)
    send(tab, "And the capital of Japan? One word.")
    time.sleep(0.3)
    q = tab.js(QUEUED)
    check(tab, "chat-queue-waiting", q == 1, f"{q} question waiting while the first is answered")
    done = tab.until(f"!{BUSY} && {QUEUED} === 0", 400)
    a1, a2 = answer(tab, 1), answer(tab, 0)
    check(tab, "chat-queue-sent-in-order", done and has(a1, ["paris"]) and has(a2, ["tokyo"]), f"{short(a1)} / {short(a2)}")

    tab.js("(() => { const p = document.querySelector('#verifyPanel'); if (!p || p.hidden) document.querySelector('#verifyChip').click(); })()")
    time.sleep(0.3)
    tab.js("(() => { document.querySelector('#vTabs [data-t=ref]').click(); const r = document.querySelector('#vRef'); r.value = '391'; r.dispatchEvent(new Event('input', {bubbles: true})); })()")
    check(tab, "chat-add-a-check", tab.js("document.querySelector('#vRef').value") == "391", "the check panel holds the expected answer 391")
    done, a, s = ask(tab, "What is 17 times 23? Reply with the number only.", 600)
    checked = tab.js("(() => { const a = [...document.querySelectorAll('#inner .msg.bot')]; return !!a[a.length - 1]?.querySelector('.b-verified'); })()")
    check(tab, "chat-checked-answer", done and has(a, ["391"]) and checked, f"{s:.1f} s: {short(a)} · marked {'Checked' if checked else 'not checked'}")

    tmp = tempfile.mkdtemp()
    f = os.path.join(tmp, "meeting.txt")
    open(f, "w").write("Project sync: the meeting is on Thursday at 3 pm in room 4B. Bring the budget sheet.")
    node = tab.call("DOM.getDocument")["root"]["nodeId"]
    inp = tab.call("DOM.querySelector", nodeId=node, selector="#attachFile")["nodeId"]
    tab.call("DOM.setFileInputFiles", files=[f], nodeId=inp)
    tab.js("document.querySelector('#attachFile').dispatchEvent(new Event('change', {bubbles: true}))")
    ok = tab.until("(() => { const r = document.querySelector('#attachRow'); return r && !r.hidden && r.innerText.includes('meeting.txt') && !/reading/i.test(r.innerText); })()", 30)
    check(tab, "chat-attach-file", ok, "meeting.txt is attached to the next question")
    done, a, s = ask(tab, "/quick When and where is the meeting? One sentence.", 300)
    check(tab, "chat-answer-from-file", done and has(a, ["4b"]), f"{s:.1f} s: {short(a)}")

    done, a, s = ask(tab, "/thorough Is 221 a prime number? Answer yes or no and give its factors if any.", 1200)
    check(tab, "chat-thorough-answer", done and has(a, ["13"]) and has(a, ["17"]), f"{s:.1f} s: {short(a)}")
    tab.js("document.querySelector('#modeSeg [data-mode=auto], #modeSeg button')?.click()")

    tab.js("(() => { const s = document.querySelector('#convSearch'); s.value = 'capital of Japan'; s.dispatchEvent(new Event('input', {bubbles: true})); })()")
    ok = tab.until("document.querySelectorAll('#convList .conv').length >= 1 && /found/i.test(document.querySelector('#convList').innerText)", 10)
    hits = tab.js("document.querySelectorAll('#convList .conv').length")
    check(tab, "chat-search-messages", ok, f"{hits} chats found for a phrase inside a message")
    tab.js("(() => { const s = document.querySelector('#convSearch'); s.value = ''; s.dispatchEvent(new Event('input', {bubbles: true})); })()")

    tab.js("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'k', ctrlKey: true, bubbles: true}))")
    tab.until("document.querySelector('#palQ')", 5)
    tab.js("(() => { const q = document.querySelector('#palQ'); q.value = 'learn'; q.dispatchEvent(new Event('input', {bubbles: true})); })()")
    time.sleep(0.4)
    k = tab.js("document.querySelectorAll('#palList [role=option], #palList > *').length")
    check(tab, "palette", k > 0, f"the palette lists {k} entries for “learn”")
    # Closed as a person would: removing the element would leave its Enter key listening and open Learn later.
    tab.js("document.dispatchEvent(new KeyboardEvent('keydown', {key: 'Escape', bubbles: true}))")

    # ---- Learn ----
    tab.go("#/learn")
    ok = tab.until("document.querySelectorAll('.l-card').length >= 75", 30)
    k = tab.js("document.querySelectorAll('.l-card').length")
    check(tab, "learn-course-map", ok, f"{k} lessons on the map")

    tab.go("#/learn/n6")
    ok = tab.until("document.querySelector('.l-lesson') && document.querySelectorAll('.l-fig').length > 0", 60)
    check(tab, "learn-lesson-duo", ok, "lesson n6 (KV cache, prefix cache and shadow prefill) opened")
    fid = tab.js("(() => { const f = [...document.querySelectorAll('.l-fig')].find(x => x.querySelector('svg') && x.querySelector('.l-step')); if (!f) return null; f.scrollIntoView({block: 'start'}); window.__fig = f; return f.dataset.anim || f.querySelector('.l-fig-t')?.textContent || 'scene'; })()")
    if fid:
        time.sleep(0.8)
        check(tab, "learn-scene", True, f"scene {fid} on screen")
        res = tab.js("""(async () => { const f = window.__fig, sc = f.querySelector('.l-tx-scrub'); const steps = [...f.querySelectorAll('.l-step')];
          const from = +sc.value; steps[steps.length - 1].click(); const seen = [];
          for (let i = 0; i < 40; i++) { await new Promise(r => setTimeout(r, 30)); const v = +sc.value; if (seen[seen.length - 1] !== v) seen.push(v); }
          return {from, seen}; })()""")
        between = [v for v in res["seen"] if res["from"] + 1 < v < 999]
        check(tab, "learn-scene-glide", bool(between), f"a click on the last step moves the scrub {res['from']} → 1000 (of 1000) over frames at {res['seen']}")
        # Frame pacing while the scene plays from the start: intervals between display frames, and the player's own
        # work per frame (state + SVG) is what fills them. A 60 Hz frame is 16.7 ms.
        fr_t = tab.js("""(async () => { const f = window.__fig; f.querySelector('[data-tx=reset]')?.click(); f.querySelector('.l-tx-play').click();
          const ts = []; await new Promise(done => { const t0 = performance.now(); const go = (now) => { ts.push(now); if (now - t0 < 2000) requestAnimationFrame(go); else done(); }; requestAnimationFrame(go); });
          const d = ts.slice(1).map((x, i) => x - ts[i]).sort((a, b) => a - b); const q = p => d[Math.round((d.length - 1) * p)];
          return {n: d.length, med: q(0.5), p95: q(0.95), playing: f.classList.contains('playing')}; })()""")
        check(tab, "learn-frame-time", fr_t["p95"] <= 20 and fr_t["playing"], f"{fr_t['n']} frames while the scene played: median {fr_t['med']:.1f} ms, 95th percentile {fr_t['p95']:.1f} ms between frames")
        tab.js("(() => { const f = window.__fig; const st = [...f.querySelectorAll('.l-step')]; st[st.length - 1].click(); })()")
        time.sleep(1.5)
        end = tab.js("(() => { const f = window.__fig; const on = [...f.querySelectorAll('.l-step')].findIndex(b => b.getAttribute('aria-selected') === 'true' || b.classList.contains('on')); return {v: +f.querySelector('.l-tx-scrub').value, on, n: f.querySelectorAll('.l-step').length, cap: (f.querySelector('.l-step-cap')?.textContent || '').trim().length}; })()")
        # A step chip seeks to the end of that step's tween (spec 4.2), before its hold: not the end of the timeline.
        check(tab, "learn-scene-end", end["on"] == end["n"] - 1 and end["cap"] > 0 and end["v"] > res["from"], f"it stops at the end of the last step, {end['v']} of 1000, with its caption (step {end['on'] + 1} of {end['n']})")
    else:
        check(tab, "learn-scene", False, "lesson n6 has no scene figure")

    tab.go("#/learn/a1")
    ok = tab.until("document.querySelector('.l-lesson') && location.hash.endsWith('a1')", 60)
    fr = tab.js("(() => { const f = [...document.querySelectorAll('.l-fig')].find(x => x.querySelector('.l-frames-box')); if (!f) return null; f.scrollIntoView({block: 'start'}); window.__fr = f; return f.dataset.anim || 'frames'; })()")
    loaded = fr and tab.until("[...window.__fr.querySelectorAll('img')].some(i => i.complete && i.naturalWidth > 0)", 20)
    time.sleep(0.8)
    check(tab, "learn-frames", bool(ok and loaded), f"lesson a1: figure {fr}, its frames decoded")

    lesson = api("GET", "/v1/learn/lessons/a1")
    ans = lesson["exercises"][0]["answer"]
    typed = str(ans.get("num", ans.get("text", ""))) if isinstance(ans, dict) else str(ans)
    res = tab.js(f"""(() => {{ const it = document.querySelector('.l-ex-item'); it.scrollIntoView({{block: 'center'}}); const i = it.querySelector('input'), b = it.querySelector('[data-act=check]'), r = it.querySelector('.l-ex-r');
      i.value = 'zzz'; b.click(); const wrong = r.className.includes('right') ? true : (r.className.includes('wrong') ? false : null);
      i.value = {json.dumps(typed)}; b.click(); const right = r.className.includes('right'); return {{wrong, right}}; }})()""")
    check(tab, "learn-exercise", res["wrong"] is False and res["right"], f"a wrong answer is refused ({res['wrong']}), “{typed}” is accepted ({res['right']})")
    right_i = next(i for i, o in enumerate(lesson["quiz"][0]["options"]) if o.get("right"))
    tab.js(f"(() => {{ const q = document.querySelector('.l-q'); q.scrollIntoView({{block: 'center'}}); q.querySelector('.l-q-opt[data-i=\"{right_i}\"]').click(); }})()")
    time.sleep(1.0)
    done = (api("GET", "/v1/learn/progress") or {}).get("a1", {}).get("done") is True
    check(tab, "learn-quiz", done, "the right option of question 1 marks the lesson done")

    # The takeaways box and everything in the lesson: no element may reach past the lesson column.
    over = tab.js("""(() => { const col = document.querySelector('.l-lesson'); const r = col.getBoundingClientRect(); let bad = [], n = 0;
      col.querySelectorAll('*').forEach(e => { const b = e.getBoundingClientRect(); if (!b.width) return; n++;
        const clipped = ['auto', 'scroll', 'hidden'].includes(getComputedStyle(e.parentElement).overflowX);
        if (!clipped && (b.right > r.right + 1 || b.left < r.left - 1)) bad.push(e.className || e.tagName); });
      const t = document.querySelector('.l-take'); if (t) t.scrollIntoView({ block: 'center' }); return { n, bad: bad.slice(0, 5) }; })()""")
    check(tab, "learn-layout", over["bad"] == [], f"{over['n']} elements in the lesson, none reach past its column" + (f"; outside: {over['bad']}" if over["bad"] else ""))

    tab.js("document.querySelector('#themeBtn').click()")
    tab.go("#/learn")
    tab.until("document.querySelectorAll('.l-card').length >= 75", 20)
    check(tab, "learn-dark", True, "the course map in the other theme")
    tab.js("document.querySelector('#themeBtn').click()")

    # ---- Knowledge, Files ----
    tab.go("#/knowledge")
    ok = tab.until("document.querySelectorAll('#kbList .kb-item').length > 0", 20)
    nb = tab.js("document.querySelectorAll('#kbList .kb-item').length")
    tab.js("(() => { const a = [...document.querySelectorAll('#kbList .kb-item')]; const b = a.find(x => /nafs/i.test(x.innerText)) || a[0]; if (b && !b.classList.contains('on')) b.click(); })()")
    tab.until("document.querySelectorAll('#kbDocs tr, #kbDocs .doc, #kbDocs li, #kbDocs [data-doc]').length > 0", 30)
    nd = tab.js("document.querySelectorAll('#kbDocs tbody tr, #kbDocs .doc, #kbDocs li, #kbDocs [data-doc]').length")
    check(tab, "knowledge", ok and nd > 0, f"{nb} knowledge packs; the one opened lists {nd} documents")

    packs(tab)

    tab.go("#/files")
    tab.until("document.querySelectorAll('#fsList [data-u]').length > 0", 20)
    tab.js("(() => { const b = [...document.querySelectorAll('#fsList [data-u]')].find(x => x.dataset.u === 'nafs://memory'); if (b) b.click(); })()")
    time.sleep(1.0)
    ok = tab.until("document.querySelectorAll('#fsList [data-u]').length > 0", 20)
    items = tab.js("document.querySelectorAll('#fsList [data-u]').length")
    check(tab, "files-memory", ok, f"nafs://memory lists {items} entries")
    tab.js("(() => { document.querySelector('#fsHow [data-h=search]').click(); const q = document.querySelector('#fsQ'); q.value = 'model'; q.dispatchEvent(new Event('input', {bubbles: true})); document.querySelector('#fsGo').click(); })()")
    ok = tab.until("document.querySelectorAll('#fsMain .fs-hit, #fsMain [data-u], #fsMain li').length > 0", 30)
    k = tab.js("document.querySelectorAll('#fsMain .fs-hit, #fsMain [data-u], #fsMain li').length")
    check(tab, "files-search", ok, f"a search across documents, memories and skills found {k}")

    # ---- Code harness ----
    tab.go("#/code")
    tab.until("document.querySelector('#cgTask')", 15)
    tab.js("""(() => { const t = document.querySelector('#cgTask'), s = document.querySelector('#cgTests');
      t.value = 'Write a Python function add(a, b) that returns the sum of a and b.'; s.value = 'assert add(2, 3) == 5\\nassert add(-1, 1) == 0';
      for (const e of [t, s]) e.dispatchEvent(new Event('input', {bubbles: true})); document.querySelector('#cgGo').click(); })()""")
    ok = tab.until("!document.querySelector('#cgStop').hidden || /tests pass|attempt|step/i.test(document.querySelector('#cgRun')?.innerText || '')", 30)
    check(tab, "code-run-started", ok, "a harness run started with two tests")
    tc = time.time()
    tab.until("document.querySelector('#cgStop').hidden && (document.querySelector('#cgRun')?.innerText || '').length > 20", 1200)
    latest = (api("GET", "/v1/harness/runs") or {})
    runs = latest.get("runs", latest if isinstance(latest, list) else [])
    status = runs[0].get("status") if runs else "?"
    check(tab, "code-run-passed", status in ("verified", "passed"), f"{time.time() - tc:.0f} s, status {status}")

    # ---- Rooms ----
    tab.go("#/rooms")
    tab.until("document.querySelector('#newRoomBtn')", 15)
    tab.js("(() => { document.querySelector('#newRoomBtn').click(); const n = document.querySelector('#roomName'); n.value = 'Web tour room'; document.querySelector('#newRoomForm').requestSubmit(); })()")
    joined = tab.until("!document.querySelector('#rinput').disabled", 30)
    time.sleep(1.0)
    tab.js("(() => { const i = document.querySelector('#rinput'); i.value = 'Hello room. What is 2 plus 2? One word.'; i.dispatchEvent(new Event('input', {bubbles: true})); document.querySelector('#rsend').click(); })()")
    # Finished when the answer's action row (Regenerate) is there; "Show thinking" is part of a finished answer too.
    replied = tab.until("/Regenerate/.test(document.querySelector('#rinner .msg.bot:last-of-type')?.innerText || '')", 600)
    m = tab.js("[document.querySelectorAll('#rinner .msg').length, document.querySelectorAll('#rinner .msg.bot').length]")
    check(tab, "rooms-live", joined and replied, f"joined over the WebSocket; {m[0]} messages, {m[1]} from the assistant")
    rooms = api("GET", "/v1/rooms") or []
    for r in rooms if isinstance(rooms, list) else rooms.get("rooms", []):
        if r.get("name") == "Web tour room":
            api("DELETE", f"/v1/rooms/{r['room_id']}")

    # ---- Speed and Decide (Phase 49) ----
    def insight(route):
        tab.go(route)
        time.sleep(0.8)
        if tab.js("!!document.querySelector('#stubAdv')"):  # the Insights pages ask for Advanced mode first
            tab.js("document.querySelector('#stubAdv').click()")
    insight("#/bench")
    ok = tab.until("document.querySelectorAll('#spCard dl').length > 0 && !document.querySelector('#spCard .card-b.empty')", 20)
    speed = api("GET", "/v1/system/speed")["models"]
    check(tab, "speed-this-computer", ok and all(m.get("ok") for m in speed), f"{speed[0].get('cpu')}: {speed[0].get('kernels')}")
    tab.js("document.querySelector('#spCal').click()")
    time.sleep(0.5)
    tab.js("[...document.querySelectorAll('dialog[open] button')].find(b => b.textContent === 'Calibrate').click()")
    started = tab.until("!!document.querySelector('#spStop')", 20)
    ended = tab.until("!!document.querySelector('#spCal')", 1800)
    done = all(m.get("calibrated") for m in api("GET", "/v1/system/speed")["models"])
    check(tab, "speed-calibrated", started and ended and done, "both models were timed, and the page shows before and after")
    tab.go("#/decide")
    tab.until("!!document.querySelector('#dcText')", 10)
    tab.js("document.querySelector('#dcAdd').click()")
    tab.js("""(() => { const q = [...document.querySelectorAll('.dcq')]; const set = (r, k, v) => { r.querySelector(`[data-k=${k}]`).value = v; };
      document.querySelector('#dcText').value = 'The parcel came two weeks late and nobody answered my emails. I want my money back.';
      set(q[0], 'question', 'Is the writer unhappy?'); set(q[1], 'question', 'What is it about?'); set(q[1], 'type', 'choice');
      q[1].querySelector('[data-k=type]').onchange(); set(q[1], 'options', 'a late parcel, a recipe, praise'); document.querySelector('#dcGo').click(); })()""")
    done = tab.until("document.querySelectorAll('#dcOut section').length === 2", 120)
    a = tab.js("[...document.querySelectorAll('#dcOut section p b')].map(x => x.textContent)") or ["", ""]
    check(tab, "decide", done and a == ["Yes", "a late parcel"], f"unhappy: {a[0]}; about: {a[-1]}")

    # ---- Status, Settings ----
    tab.go("#/system")
    time.sleep(2.5)
    check(tab, "status", True, "the service status page")
    tab.js("document.querySelector('#settingsBtn').click()")
    time.sleep(0.8)
    check(tab, "settings", True, "settings, with the keyboard list and the waiting options")

    # ---- Models (Phase 46): suggested lists, a search, one small checked download, chosen state, clean-up ----
    TEST_FILE = "Qwen3-0.6B-Q8_0.gguf"
    tab.js("document.querySelector('#stModels').click()")
    ok = tab.until("document.querySelectorAll('#mdlRoot .mdl').length > 4", 20)
    n1 = tab.js("document.querySelectorAll('#mdlRoot .mdl-list:first-of-type .mdl').length") or 0
    tab.js("document.querySelector('#mdlRole [data-r=system2]').click()")
    time.sleep(0.5)
    n2 = tab.js("document.querySelectorAll('#mdlRoot h4 + .mdl-list .mdl').length") or 0
    defaults = tab.js("document.querySelectorAll('#mdlRoot .tag').length && [...document.querySelectorAll('#mdlRoot .tag')].filter(x => /^(Default|Best fit)/.test(x.textContent)).length")
    check(tab, "models-catalog", ok and n2 >= 4 and defaults == 1, f"Settings lists models for the reasoning model ({n2}); one default shown per role")
    tab.js("document.querySelector('#mdlRole [data-r=system1]').click()")
    time.sleep(0.4)
    tab.js("document.querySelector('#mdlQ').value = 'qwen3 gguf'; document.querySelector('#mdlGo').click()")
    found = tab.until("document.querySelectorAll('#mdlRoot [data-repo]').length > 0", 40)
    check(tab, "models-search", found, "a Hugging Face search lists models a processor can run, with each engine's verdict")
    tab.js("document.querySelector('#mdlUpd').click()")
    time.sleep(0.5)
    ok = tab.until("!document.querySelector('#mdlUpd').disabled && /Up to date|Update \\(|Could not be checked|No longer listed|Source not known/.test(document.querySelector('#mdlRoot').textContent)", 90)
    check(tab, "models-updates", ok, "each model on this computer was compared with the file Hugging Face lists now")
    tab.js(f"document.querySelector('[data-dl][data-file=\"{TEST_FILE}\"]').click()")
    time.sleep(6)
    prog = tab.js("!!document.querySelector('#mdlRoot .mdl-dl .progress') || /downloaded and checked/.test(document.querySelector('#mdlRoot')?.textContent || '')")
    check(tab, "models-progress", prog, "the download shows its progress")
    end = time.time() + 900
    done = False
    while time.time() < end and not done:
        done = any(f["file"] == TEST_FILE for f in api("GET", "/v1/models/installed")["files"])
        if not done:
            time.sleep(3)
    tab.until("/downloaded and checked/.test(document.querySelector('#mdlRoot')?.textContent || '')", 10)
    inst = api("GET", "/v1/models/installed")
    got = next((f for f in inst["files"] if f["file"] == TEST_FILE), None)
    verified = bool(got and got.get("inspect") and got["inspect"]["engines"]["smiley"]["status"] == "yes" and got["inspect"]["engines"]["peregrine"]["status"] == "yes")
    check(tab, "models-download", done and verified, "the file was downloaded, matched Hugging Face's SHA-256, and its header says both engines can run it")
    api("DELETE", f"/v1/models/files/{TEST_FILE}")
    tab.js("document.querySelector('#modal').close()")
    time.sleep(0.3)
    gone = not any(f["file"] == TEST_FILE for f in api("GET", "/v1/models/installed")["files"])
    check(tab, "models-remove", gone, "the test file was removed again")


def main():
    os.makedirs(OUT, exist_ok=True)
    prof = tempfile.mkdtemp(prefix="nafs-webtour-")
    chrome = subprocess.Popen([CHROME, "--headless=new", *(["--no-sandbox"] if os.geteuid() == 0 else []), f"--remote-debugging-port={PORT}", f"--user-data-dir={prof}",
                               "--no-first-run", "--no-default-browser-check", f"--window-size={W},{H}", "about:blank"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(60):
            try:
                tabs = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/json", timeout=2).read())
                page = next(t for t in tabs if t.get("type") == "page")
                break
            except Exception:
                time.sleep(0.5)
        tab = Tab(page["webSocketDebuggerUrl"])
        tab.call("Page.enable")
        tab.call("Emulation.setDeviceMetricsOverride", width=W, height=H, deviceScaleFactor=2, mobile=False)
        tab.call("Page.navigate", url=BASE + "/#/chat")
        time.sleep(2)
        try:
            run(tab)
        except Exception as e:  # a broken step is a failure in the report, not a crash
            check(tab, "tour-error", False, repr(e))
    finally:
        write()
        chrome.terminate()
        shutil.rmtree(prof, ignore_errors=True)
    passed = sum(r["ok"] for r in rows)
    print(f"web tour: {passed} of {len(rows)} steps passed; report in {OUT}")
    sys.exit(0 if passed == len(rows) else 1)


if __name__ == "__main__":
    main()
