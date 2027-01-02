/* Nafs-Aql introduction film: the timeline.
   One function, FILM.seek(t), sets every property of the page from t (milliseconds). The same t always gives
   the same picture, so frames can be rendered one at a time, in any order, and a render can be resumed.
   No timers and no clock are used, except in the preview (film.html?play).

   To change the film: edit the texts in film.html, the times in T below, or the crops in SHOTS. The pictures are
   loaded by file name; when a screenshot is retaken under the same name the film picks it up on the next render
   (check the crop: fx and fy say which point of the picture the camera ends on, as fractions of its size). */
(function () {
  "use strict";
  var IMG = "../../site/assets/img/";
  var TUI = "../../docs/shared/tui/";

  /* Scene times, ms. */
  var T = { A: [0, 7600], B: [7600, 23200], C: [23200, 32000], D: [32000, 41000], S: [41000, 51000], E: [51000, 71500], F: [71500, 87000], X: [87000, 98000], G: [98000, 106000] };
  var E_SUB = { title: [51000, 53600], web: [53600, 58300], desk: [58300, 62900], term: [62900, 67300], mcp: [67300, 71500] };
  var F_SUB = { chat: [71500, 76600], graph: [76600, 82000], pack: [82000, 87000] };
  var DURATION = 106000;
  var POSTER_AT = 26400;

  /* Screenshots and where the camera goes on each: from (scale, focus) to (scale, focus). */
  var SHOTS = {
    web:   { img: "img-web",   file: "chat.png",            from: [1.0, 0.50, 0.40], to: [1.38, 0.63, 0.47] },
    desk:  { img: "img-desk",  file: "desktop_chat.png",    from: [1.0, 0.50, 0.40], to: [1.45, 0.63, 0.70] },
    kchat: { img: "img-kchat", file: "knowledge_chat.png",  from: [1.0, 0.50, 0.30], to: [1.42, 0.50, 0.33] },
    graph: { img: "img-graph", file: "knowledge_graph.png", from: [1.0, 0.50, 0.50], to: [1.50, 0.52, 0.57] },
    pack:  { img: "img-pack",  file: "pack_preview.png",    from: [1.0, 0.50, 0.40], to: [1.40, 0.60, 0.45] }
  };
  var TERM_SCREEN = "04-checked-answer.ans";
  var FRAME = { x: 140, y: 170, w: 1200, h: 675 };

  var TOOLS = ["ask", "kb_list", "kb_search", "kb_units", "fs_ls", "fs_tree", "fs_read", "fs_stat", "fs_glob", "fs_grep", "fs_find", "fs_search",
    "memory_list", "conversations_list", "conversation_get", "verify", "code_run_get", "system_status", "models_list",
    "kb_unit_add", "kb_unit_refresh", "fs_write", "memory_add", "memory_forget", "code_agent", "code_run_stop"];
  var WRITE_TOOLS = 7; /* the last seven need --allow-write */

  var Q1 = "Name the capital of France in one word.";
  var Q2 = "A train leaves at 3:40 pm and arrives at 6:05 pm. How many minutes is the trip?";
  var THINK = "3:40 to 5:40 is two hours: 120 minutes.\n5:40 to 6:05 is 25 minutes, not 15.\n120 + 25 = 145.";

  /* Captions (WebVTT). They repeat the words on screen, for people who cannot see them. */
  var CUES = [
    [400, 3300, "A question is typed: Name the capital of France in one word."],
    [3300, 7500, "System 1, the quick model, answers at once: Paris. A typical quick answer on the reference machine takes 0.49 seconds."],
    [7800, 10900, "A harder question: A train leaves at 3:40 pm and arrives at 6:05 pm. How many minutes is the trip?"],
    [10900, 13000, "System 1 drafts an answer: 135 minutes. A checker tests it."],
    [13000, 14200, "The draft fails its check."],
    [14200, 19100, "System 2, the careful model, takes over and reasons it through: 120 plus 25 is 145."],
    [19100, 23100, "Its answer, 145 minutes, is checked before you see it. Label: Checked."],
    [23500, 27100, "Fast when it can. Careful when it must."],
    [27500, 31900, "36 percent of the cost of always reasoning, at the same accuracy. Six mixed tasks, six of six right each way, on the reference machine. A small sample: it shows direction."],
    [32300, 36300, "Semantic Duo LLM serving, on four CPU cores. No GPU. No API key."],
    [36300, 40900, "Nothing leaves the machine. Reference machine: one shared 4-core Intel i3-8100 with 32 GB of memory. Models: Qwen3-1.7B and Qwen3-4B-Thinking."],
    [41300, 45400, "One engine for both models. It guesses ahead where text repeats: code edits are written 1.78 times as fast, with the same reply."],
    [45400, 50900, "It reads a conversation back after a restart in 0.05 of the time it takes to read 835 tokens again, and it holds a reply to JSON, a list of choices or a pattern. Measured on a cloud machine with 4 CPU cores."],
    [51200, 53500, "One assistant. Four ways in: Web, desktop, terminal, MCP."],
    [53700, 58200, "The Web app. Every answer carries a label and the passages it came from."],
    [58400, 62800, "The desktop app, native on macOS, Windows and Linux. The same features as the Web app."],
    [63000, 67200, "A terminal client, nafs. The same chat from the keyboard. The screen shown is one of its scripted examples."],
    [67400, 71400, "An MCP server with 26 tools, over stdio and Streamable HTTP, read-only unless you allow writes."],
    [71700, 76500, "Knowledge: ask your own documents. 18 of 20 held-out questions were answered with passages, against 2 of 20 without."],
    [76700, 81900, "A graph of what your documents name, kept under an ontology. Facts not supported by the document fell from 7.6 to 1.5 percent on 30 documents."],
    [82200, 86900, "New in 0.5.0: paste a web address. See the page before it is added, then ask it, study it and keep it up to date."],
    [87300, 97900, "Where could a duo go next? Research directions, not features: triage where the internet is unreliable, manuals on a ship or in a mine, an exact checker for other AI agents, practice with exact feedback, and a gate that learns when a second thought is worth the wait."],
    [98300, 105900, "Nafs-Aql. Open source, under the Apache-2.0 licence. github.com/rismanmattotorang/nafsaql. Version 0.5.0, a research preview by the Dirac R&D Team."]
  ];

  /* ---- small maths ---- */
  function c01(x) { return x < 0 ? 0 : x > 1 ? 1 : x; }
  function seg(t, a, b) { return c01((t - a) / (b - a)); }
  function lerp(a, b, x) { return a + (b - a) * x; }
  var ease = {
    out: function (x) { return 1 - Math.pow(1 - x, 3); },
    inout: function (x) { return x < 0.5 ? 4 * x * x * x : 1 - Math.pow(-2 * x + 2, 3) / 2; },
    expo: function (x) { return x >= 1 ? 1 : 1 - Math.pow(2, -10 * x); },
    soft: function (x) { return x * x * (3 - 2 * x); }
  };
  function $(id) { return document.getElementById(id); }
  function put(el, opacity, dy, more) {
    el.style.opacity = opacity.toFixed(3);
    el.style.transform = "translate3d(0," + dy.toFixed(2) + "px,0)" + (more || "");
  }
  /* Appear at `a` (rise and fade in), leave at `b` if given. */
  function rise(el, t, a, b, dur, dist) {
    var i = ease.expo(seg(t, a, a + (dur || 700)));
    var o = b === undefined ? 0 : ease.inout(seg(t, b, b + 320));
    put(el, i * (1 - o), (1 - i) * (dist === undefined ? 30 : dist) - o * 16);
  }
  function typed(text, t, a, cps) { return text.slice(0, Math.floor(c01((t - a) / 1000 * cps / text.length) * text.length + 1e-6)); }
  function blink(t) { return (t % 1000) < 560 ? 1 : 0; }

  /* ---- route nodes (scene B) ---- */
  var COL = { teal: "#5FD0D4", amber: "#F2B544", ok: "#6CD08A", bad: "#F08A7C", line: "#22344C", dim: "#63768C", ink: "#EEF2F6" };
  function node(id, colour, k) {
    var el = $(id), ring = el.querySelector(".ring");
    el.style.borderColor = k > 0.5 ? colour : COL.line;
    ring.style.borderColor = k > 0.5 ? colour : COL.dim;
    el.style.opacity = lerp(0.5, 1, k).toFixed(3);
  }
  function link(id, k) { $(id).firstElementChild.style.height = (k * 100).toFixed(1) + "%"; }

  /* ---- camera on a screenshot inside its frame ---- */
  function cam(key, p) {
    var s = SHOTS[key], img = $(s.img);
    var ratio = (img.naturalHeight || 900) / (img.naturalWidth || 1440);
    function state(c) {
      var sc = c[0], w = FRAME.w * sc, h = FRAME.w * ratio * sc;
      var ox = Math.min(Math.max(c[1] * w - FRAME.w / 2, 0), Math.max(w - FRAME.w, 0));
      var oy = Math.min(Math.max(c[2] * h - FRAME.h / 2, 0), Math.max(h - FRAME.h, 0));
      return [sc, ox, oy];
    }
    var a = state(s.from), b = state(s.to);
    img.style.transform = "translate3d(" + (-lerp(a[1], b[1], p)).toFixed(2) + "px," + (-lerp(a[2], b[2], p)).toFixed(2) + "px,0) scale(" + lerp(a[0], b[0], p).toFixed(4) + ")";
  }
  function placeFrame(el) { el.style.left = FRAME.x + "px"; el.style.top = FRAME.y + "px"; el.style.width = FRAME.w + "px"; el.style.height = FRAME.h + "px"; }

  /* Side column beside a frame: a number, a title, a sentence, and (optionally) one figure with its condition. */
  var side;
  function sideHTML(n, title, body, fig, cond) {
    return '<div class="mono" style="font-size:24px;letter-spacing:.14em;color:#63768C">' + n + '</div>' +
      '<div class="h" style="font-size:76px;margin-top:22px">' + title + '</div>' +
      '<div style="font:500 30px/1.36 var(--sans);letter-spacing:-.008em;color:#9FB0C3;margin-top:26px">' + body + '</div>' +
      (fig ? '<div class="h teal" style="font-size:74px;margin-top:54px;white-space:nowrap">' + fig + '</div><div class="mono" style="font-size:21px;line-height:1.5;color:#9FB0C3;margin-top:16px">' + cond + '</div>' : "");
  }
  var SIDES = {
    web: sideHTML("01 / 04", "Web", "Every answer is labelled: Checked, Cross-checked, Not checked or Not sure."),
    desk: sideHTML("02 / 04", "Desktop", "Native on macOS, Windows and Linux. The same features as the Web app."),
    term: sideHTML("03 / 04", "Terminal", "The same chat from the keyboard, and one-line questions for scripts."),
    chat: sideHTML("Knowledge", "Sources", "Ask your own documents. Every claim points at the passage that states it.", "18 of 20", "held-out questions answered<br>with passages; 2 of 20 without"),
    graph: sideHTML("Knowledge", "Graph", "What your documents name and how it relates, kept under an ontology.", "7.6 → 1.5 %", "of the graph's facts are not in<br>the document (30 documents)"),
    pack: sideHTML("New in 0.5.0", "Packs", "Paste a web address. See the page first. Then ask it, study it, and keep it up to date.", "30 of 36", "questions find their passage in<br>the first four; 22 web pages")
  };
  var CAPS = {
    web: "The Web app, in your browser.<small>127.0.0.1:8080, served from your own machine</small>",
    desk: "The desktop app.<small>Drawn natively by GPUI; not a webview</small>",
    term: "The terminal client, <span class='mono' style='font-size:.9em'>nafs</span>.<small>A scripted example screen from the repository; the timings on it are not measurements</small>",
    chat: "Answers from your documents, with numbered sources.<small>Same 20 questions, quick model, paired</small>",
    graph: "A graph of the things they name.<small>Under five schemas; it was 7.6 % before the ontology</small>",
    pack: "Knowledge packs, from the web pages you choose.<small>It obeys robots.txt and refuses addresses on private networks</small>"
  };
  var lastSide = "", lastCap = {};
  function setSide(key) { if (lastSide !== key) { side.innerHTML = key ? SIDES[key] : ""; lastSide = key; } }
  function setHTML(el, html) { if (lastCap[el.id] !== html) { el.innerHTML = html; lastCap[el.id] = html; } }

  /* ---- the scenes ---- */
  function sceneA(t) {
    var typing = t >= 500 && t < 2500;
    $("A-q").textContent = typed(Q1, t, 500, 20);
    var up = ease.inout(seg(t, 2900, 3450));
    $("A-bar").style.top = lerp(470, 280, up).toFixed(2) + "px";
    $("A-bar").style.opacity = ease.expo(seg(t, 80, 600)).toFixed(3);
    $("A-bar").style.borderColor = up > 0.5 ? COL.line : "#3A5576";
    $("A-caret").style.opacity = t >= 2850 ? "0" : (typing ? "1" : String(blink(t)));
    rise($("A-who"), t, 3350, undefined, 500, 14);
    rise($("A-ans"), t, 3550, undefined, 800, 46);
    rise($("A-cap"), t, 4200);
  }

  function sceneB(t) {
    rise($("B-tag"), t, 100, undefined, 500, 0);
    rise($("B-q"), t, 200, undefined, 500, 16);
    $("B-qt").textContent = typed(Q2, t, 450, 31);
    $("B-caret").style.opacity = t < 3050 ? "1" : "0";
    $("B-route").style.opacity = ease.out(seg(t, 300, 1000)).toFixed(3);
    rise($("B-who1"), t, 3300, undefined, 450, 12);
    rise($("B-draft"), t, 3700, undefined, 650, 30);
    node("n-s1", COL.teal, seg(t, 3300, 3301));
    link("l-1", ease.inout(seg(t, 4300, 4800)));
    var failed = t >= 5400;
    node("n-c1", failed ? COL.bad : COL.ink, seg(t, 4800, 4801));
    $("n-c1-t").textContent = failed ? "the draft fails" : "an exact checker decides";
    $("n-c1-t").style.color = failed ? COL.bad : "";
    $("B-strike").style.width = (ease.out(seg(t, 5400, 5850)) * 470).toFixed(1) + "px";
    $("B-draft-t").style.opacity = lerp(1, 0.42, seg(t, 5400, 5900)).toFixed(3);
    link("l-2", ease.inout(seg(t, 6100, 6600)));
    node("n-s2", COL.amber, seg(t, 6600, 6601));
    rise($("B-who2"), t, 6600, undefined, 450, 12);
    $("B-think").textContent = typed(THINK, t, 7050, 24);
    $("B-think").style.opacity = t >= 7050 ? "1" : "0";
    link("l-3", ease.inout(seg(t, 11400, 11900)));
    rise($("B-final"), t, 11600, undefined, 800, 40);
    var passed = t >= 12700;
    node("n-c2", passed ? COL.ok : COL.ink, seg(t, 11900, 11901));
    $("n-c2-t").textContent = passed ? "passed" : "before you see the answer";
    $("n-c2-t").style.color = passed ? COL.ok : "";
    rise($("B-checked"), t, 12700, undefined, 500, 14);
    link("l-4", ease.inout(seg(t, 12800, 13200)));
    node("n-a", COL.ok, seg(t, 13200, 13201));
    var cap = t < 3300 ? "" : t < 5400 ? "System 1 drafts an answer. A checker tests it." : t < 6600 ? "The draft fails its check." :
      t < 11500 ? "System 2 takes over and reasons it through." : "Its answer is checked before you see it.";
    setHTML($("B-cap"), cap);
    var starts = [3300, 5400, 6600, 11500], s0 = 3300;
    for (var i = 0; i < starts.length; i++) { if (t >= starts[i]) { s0 = starts[i]; } }
    rise($("B-cap"), t, s0, undefined, 450, 12);
  }

  function sceneC(t) {
    rise($("C-1"), t, 300, 3900);
    $("C-1u").style.width = (ease.out(seg(t, 800, 1400)) * 200).toFixed(1) + "px";
    $("C-1u").style.opacity = (1 - seg(t, 3900, 4200)).toFixed(3);
    rise($("C-2"), t, 1500, 3900);
    $("C-2u").style.width = (ease.out(seg(t, 2000, 2600)) * 200).toFixed(1) + "px";
    $("C-2u").style.opacity = (1 - seg(t, 3900, 4200)).toFixed(3);
    rise($("C-n"), t, 4350, undefined, 900, 60);
    rise($("C-w"), t, 4800);
    rise($("C-c"), t, 5500);
  }

  function sceneD(t) {
    rise($("D-tag"), t, 100, undefined, 500, 0);
    var cores = $("D-cores").children;
    for (var i = 0; i < cores.length; i++) {
      var k = ease.expo(seg(t, 300 + i * 170, 1000 + i * 170));
      var busy = 0.62 + 0.38 * Math.sin(t / 260 + i * 1.7) * Math.sin(t / 610 + i);
      cores[i].style.opacity = (k * lerp(0.55, 1, c01(busy))).toFixed(3);
      cores[i].style.transform = "scale(" + lerp(0.8, 1, k).toFixed(4) + ")";
    }
    rise($("D-h"), t, 1100);
    rise($("D-1"), t, 2400);
    rise($("D-2"), t, 3300);
    rise($("D-3"), t, 4300);
    rise($("D-c"), t, 5600);
  }

  function sub(t, range) { return t >= range[0] && t < range[1]; }
  function inOut(t, range, lead) { return ease.out(seg(t, range[0], range[0] + (lead || 450))) * (1 - ease.inout(seg(t, range[1] - 300, range[1]))); }

  function sceneE(tAbs) {
    var S = E_SUB, t = tAbs;
    /* title */
    var tt = t - S.title[0];
    rise($("E-h"), tt, 200, 2250);
    var words = $("E-list").children;
    for (var i = 0; i < words.length; i++) { rise(words[i], tt, 900 + i * 230, 2250, 500, 12); }
    $("E-h").style.display = $("E-list").style.display = sub(t, S.title) ? "block" : "none";

    var key = sub(t, S.web) ? "web" : sub(t, S.desk) ? "desk" : sub(t, S.term) ? "term" : sub(t, S.mcp) ? "mcp" : "";
    var frames = { web: "E-web", desk: "E-desk", term: "E-term" };
    for (var k in frames) { $(frames[k]).style.display = key === k ? "block" : "none"; }
    $("E-mcp").style.display = key === "mcp" ? "block" : "none";
    var framed = key === "web" || key === "desk" || key === "term";
    $("E-tag").style.display = $("E-cap").style.display = side.style.display = framed ? "block" : "none";
    if (framed) {
      var r = S[key], o = inOut(t, r), p = ease.soft(seg(t, r[0] + 500, r[1] - 200));
      var el = $(frames[key]);
      put(el, o, (1 - ease.expo(seg(t, r[0], r[0] + 700))) * 36);
      if (key === "term") { $("E-pre").style.transform = "scale(" + (termScale * lerp(1, 1.2, p)).toFixed(5) + ")"; } else { cam(key, p); }
      setSide(key);
      put(side, inOut(t, [r[0] + 250, r[1]]), (1 - ease.expo(seg(t, r[0] + 250, r[0] + 900))) * 24);
      setHTML($("E-cap"), CAPS[key]);
      put($("E-cap"), inOut(t, [r[0] + 500, r[1]]), 0);
      setHTML($("E-tag"), "<b>—</b>Four ways in");
      $("E-tag").style.opacity = "1";
    }
    if (key === "mcp") {
      var m = t - S.mcp[0], end = S.mcp[1] - S.mcp[0] - 320;
      rise($("M-h"), m, 100, end);
      rise($("M-s"), m, 450, end);
      rise($("M-f"), m, 850, end);
      var chips = $("M-tools").children;
      for (var j = 0; j < chips.length; j++) { rise(chips[j], m, 500 + j * 70, end, 420, 14); }
    }
  }

  function sceneF(t) {
    var key = sub(t, F_SUB.chat) ? "chat" : sub(t, F_SUB.graph) ? "graph" : "pack", r = F_SUB[key];
    var ids = { chat: "F-chat", graph: "F-graph", pack: "F-pack" };
    for (var k in ids) { $(ids[k]).style.display = key === k ? "block" : "none"; }
    put($(ids[key]), inOut(t, r), (1 - ease.expo(seg(t, r[0], r[0] + 700))) * 36);
    cam(key === "chat" ? "kchat" : key, ease.soft(seg(t, r[0] + 500, r[1] - 200)));
    setSide(key);
    side.style.display = "block";
    put(side, inOut(t, [r[0] + 250, r[1]]), (1 - ease.expo(seg(t, r[0] + 250, r[0] + 900))) * 24);
    setHTML($("F-cap"), CAPS[key]);
    put($("F-cap"), inOut(t, [r[0] + 500, r[1]]), 0);
    setHTML($("F-tag"), "<b>—</b>Knowledge");
  }

  /* The engine: three rows, each a claim, a pair of bars and the figure. */
  function sceneS(t) {
    rise($("S-tag"), t, 100, undefined, 500, 0);
    rise($("S-h"), t, 200);
    for (var i = 0; i < 3; i++) {
      var at = 1300 + i * 1700;
      rise($("S-" + i), t, at, undefined, 600, 24);
      var bars = $("S-" + i).querySelectorAll(".sbar");
      for (var j = 0; j < bars.length; j++) { bars[j].style.width = (ease.inout(seg(t, at + 250 + j * 250, at + 1150 + j * 250)) * Number(bars[j].getAttribute("data-w"))).toFixed(1) + "px"; }
    }
    rise($("S-c"), t, 6900);
  }

  /* Research directions: they arrive in turn, and are called what they are. */
  function sceneX(t) {
    rise($("X-tag"), t, 100, undefined, 500, 0);
    rise($("X-h"), t, 200);
    var rows = $("X-list").children;
    for (var i = 0; i < rows.length; i++) { rise(rows[i], t, 1500 + i * 950, undefined, 600, 20); }
    rise($("X-c"), t, 6900);
  }

  function sceneG(t) {
    $("G-r1").style.strokeDashoffset = (440 * (1 - ease.inout(seg(t, 200, 1100)))).toFixed(1);
    $("G-r2").style.strokeDashoffset = (440 * (1 - ease.inout(seg(t, 550, 1450)))).toFixed(1);
    $("G-over").style.opacity = t >= 1450 ? "1" : "0";
    rise($("G-name"), t, 1200, undefined, 900, 50);
    rise($("G-sub"), t, 1900);
    rise($("G-url"), t, 2500);
    rise($("G-cmd"), t, 3100);
    rise($("G-by"), t, 3600, undefined, 700, 0);
  }

  var SCENES = { A: sceneA, B: sceneB, C: sceneC, D: sceneD, S: sceneS, E: sceneE, F: sceneF, X: sceneX, G: sceneG };
  var ABSOLUTE = { E: true, F: true }; /* these take the film time, not the scene time */

  function hash(s) { var h = 5381; for (var i = 0; i < s.length; i++) { h = ((h << 5) + h + s.charCodeAt(i)) | 0; } return (h >>> 0).toString(36) + "-" + s.length; }

  function draw(t) {
    t = Math.max(0, Math.min(DURATION - 1, t));
    var shown = "";
    for (var id in T) {
      var on = t >= T[id][0] && t < T[id][1], el = $(id);
      el.style.display = on ? "block" : "none";
      if (on) {
        shown = id;
        /* a short dip between scenes instead of a hard cut */
        var o = ease.out(seg(t, T[id][0], T[id][0] + 260)) * (1 - ease.inout(seg(t, T[id][1] - 300, T[id][1])));
        el.style.opacity = (id === "A" && t < 300 ? ease.out(seg(t, 0, 300)) : id === "G" ? ease.out(seg(t, T.G[0], T.G[0] + 260)) : o).toFixed(3);
        SCENES[id](ABSOLUTE[id] ? t : t - T[id][0]);
      }
    }
    if (shown !== "E" && shown !== "F") { side.style.display = "none"; }
    $("grid").style.opacity = (shown === "E" || shown === "F") && !(t >= E_SUB.title[0] && t < E_SUB.title[1]) ? "0.12" : "0.22";
    return hash($("stage").innerHTML);
  }

  /* ---- terminal screens: ANSI colours to HTML ---- */
  function xterm(n) {
    var base = ["#000000", "#cd3131", "#0dbc79", "#e5e510", "#2472c8", "#bc3fbc", "#11a8cd", "#e5e5e5", "#666666", "#f14c4c", "#23d18b", "#f5f543", "#3b8eea", "#d670d6", "#29b8db", "#ffffff"];
    if (n < 16) { return base[n]; }
    if (n >= 232) { var g = 8 + (n - 232) * 10; return "rgb(" + g + "," + g + "," + g + ")"; }
    n -= 16; var v = [0, 95, 135, 175, 215, 255];
    return "rgb(" + v[Math.floor(n / 36)] + "," + v[Math.floor(n / 6) % 6] + "," + v[n % 6] + ")";
  }
  function ansiToHTML(text) {
    var out = "", fg = null, bg = null, bold = false, open = false;
    var esc = function (s) { return s.replace(/&/g, "&amp;").replace(/</g, "&lt;"); };
    var parts = text.split(/\x1b\[([0-9;]*)m/);
    for (var i = 0; i < parts.length; i++) {
      if (i % 2 === 0) {
        if (!parts[i]) { continue; }
        var st = (fg ? "color:" + fg + ";" : "") + (bg ? "background:" + bg + ";" : "") + (bold ? "font-weight:700;" : "");
        out += st ? '<span style="' + st + '">' + esc(parts[i]) + "</span>" : esc(parts[i]);
      } else {
        var c = parts[i].split(";").map(Number);
        for (var j = 0; j < c.length; j++) {
          if (c[j] === 0) { fg = bg = null; bold = false; }
          else if (c[j] === 1) { bold = true; }
          else if (c[j] === 22) { bold = false; }
          else if (c[j] === 38 && c[j + 1] === 5) { fg = xterm(c[j + 2]); j += 2; }
          else if (c[j] === 48 && c[j + 1] === 5) { bg = xterm(c[j + 2]); j += 2; }
          else if (c[j] === 39) { fg = null; }
          else if (c[j] === 49) { bg = null; }
          else if (c[j] >= 30 && c[j] <= 37) { fg = xterm(c[j] - 30); }
          else if (c[j] >= 90 && c[j] <= 97) { fg = xterm(c[j] - 82); }
        }
      }
    }
    return out;
  }

  /* ---- set-up ---- */
  var termScale = 1;
  function build() {
    side = document.createElement("div");
    side.className = "abs";
    side.id = "side";
    side.style.cssText = "left:1400px;top:176px;width:400px;display:none";
    $("stage").appendChild(side);
    ["E-web", "E-desk", "E-term", "F-chat", "F-graph", "F-pack"].forEach(function (id) { placeFrame($(id)); });
    for (var i = 0; i < 4; i++) { var c = document.createElement("div"); c.className = "core"; c.style.left = (140 + i * 184) + "px"; c.style.top = "212px"; $("D-cores").appendChild(c); }
    ["Web", "Desktop", "Terminal", "MCP"].forEach(function (w, i) {
      var s = document.createElement("span"); s.style.cssText = "display:inline-block;margin-right:56px;color:" + (i % 2 ? "#F2B544" : "#5FD0D4"); s.textContent = w; $("E-list").appendChild(s);
    });
    TOOLS.forEach(function (name, i) {
      var d = document.createElement("div"), write = i >= TOOLS.length - WRITE_TOOLS;
      d.className = "tool"; d.textContent = name;
      d.style.left = (1040 + (i % 2) * 380) + "px"; d.style.top = (196 + Math.floor(i / 2) * 60) + "px";
      d.style.color = write ? "#F2B544" : "#EEF2F6"; if (write) { d.style.borderColor = "#6B5220"; }
      $("M-tools").appendChild(d);
    });
    var note = document.createElement("div");
    note.className = "tool"; note.textContent = "amber: only with --allow-write";
    note.style.cssText = "left:140px;top:792px;color:#F2B544;border-color:#6B5220;font-size:22px";
    $("M-tools").appendChild(note);
  }

  function loadAll() {
    var jobs = Object.keys(SHOTS).map(function (k) {
      return new Promise(function (res, rej) { var im = $(SHOTS[k].img); im.onload = res; im.onerror = function () { rej(new Error("missing picture " + SHOTS[k].file)); }; im.src = IMG + SHOTS[k].file; });
    });
    jobs.push(fetch(TUI + TERM_SCREEN).then(function (r) { if (!r.ok) { throw new Error("missing terminal screen"); } return r.text(); }).then(function (txt) {
      /* the screen has a run of empty rows between the answer and the input line: keep one of them */
      var lines = [], blank = 0;
      txt.replace(/\r/g, "").split("\n").forEach(function (l) {
        blank = l.replace(/\x1b\[[0-9;]*m/g, "").trim() === "" ? blank + 1 : 0;
        if (blank <= 1) { lines.push(l); }
      });
      $("E-pre").innerHTML = ansiToHTML(lines.join("\n"));
      var pre = $("E-pre"); pre.style.transformOrigin = "0 0"; pre.style.display = "inline-block";
      $("E-term").style.display = "block"; $("E").style.display = "block";
      termScale = Math.min(0.985 * FRAME.w / pre.offsetWidth, 1.25 * FRAME.h / pre.offsetHeight);
      $("E-term").style.display = "none"; $("E").style.display = "none";
    }));
    if (document.fonts && document.fonts.ready) { jobs.push(document.fonts.ready); }
    return Promise.all(jobs);
  }

  function vtt() {
    function ts(ms) { var h = Math.floor(ms / 3600000), m = Math.floor(ms / 60000) % 60, s = Math.floor(ms / 1000) % 60, r = ms % 1000; return ("0" + h).slice(-2) + ":" + ("0" + m).slice(-2) + ":" + ("0" + s).slice(-2) + "." + ("00" + r).slice(-3); }
    return "WEBVTT\n\nNOTE The film has no sound. These captions repeat the words shown on screen.\n\n" + CUES.map(function (c, i) { return (i + 1) + "\n" + ts(c[0]) + " --> " + ts(c[1]) + "\n" + c[2] + "\n"; }).join("\n");
  }

  build();
  var FILM = window.FILM = {
    duration: DURATION, posterAt: POSTER_AT, cues: CUES, vtt: vtt,
    ready: loadAll().then(function () { draw(0); return true; }),
    seek: function (t) { return draw(t); },
    /* seek, then wait until the browser has drawn it */
    frame: function (t) { var s = draw(t); return new Promise(function (res) { requestAnimationFrame(function () { requestAnimationFrame(function () { res(s); }); }); }); }
  };

  /* Preview only: film.html?play runs on the clock; film.html?t=12000 shows one moment. */
  var q = new URLSearchParams(location.search);
  if (q.has("play") || q.has("t")) {
    var fit = function () { var k = Math.min(innerWidth / 1920, innerHeight / 1080); $("stage").style.transform = "scale(" + k + ")"; };
    fit(); addEventListener("resize", fit);
    FILM.ready.then(function () {
      if (q.has("t")) { draw(Number(q.get("t"))); return; }
      var t0 = performance.now();
      (function tick() { var t = (performance.now() - t0) % DURATION; draw(t); $("play").textContent = (t / 1000).toFixed(1) + " s"; requestAnimationFrame(tick); })();
    });
  }
})();
