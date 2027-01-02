/* Nafs-Aql project site: optional enhancements only.
   The pages are fully usable without this file. No network requests, no cookies. */
(function () {
  "use strict";
  var root = document.documentElement;
  root.classList.add("js");

  var KEY = "nafsaql-site-theme";
  function stored() {
    try { return window.localStorage.getItem(KEY); } catch (e) { return null; }
  }
  function store(value) {
    try { window.localStorage.setItem(KEY, value); } catch (e) { /* private window: keep it for this page only */ }
  }
  var saved = stored();
  if (saved === "light" || saved === "dark") { root.setAttribute("data-theme", saved); }

  function currentTheme() {
    var explicit = root.getAttribute("data-theme");
    if (explicit) { return explicit; }
    return window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }

  function ready() {
    var themeBtn = document.querySelector(".theme-toggle");
    function label() {
      if (!themeBtn) { return; }
      var next = currentTheme() === "dark" ? "light" : "dark";
      themeBtn.setAttribute("aria-label", "Switch to the " + next + " theme");
      themeBtn.setAttribute("title", "Switch to the " + next + " theme");
    }
    if (themeBtn) {
      label();
      themeBtn.addEventListener("click", function () {
        var next = currentTheme() === "dark" ? "light" : "dark";
        root.setAttribute("data-theme", next);
        store(next);
        label();
      });
    }

    var navBtn = document.querySelector(".nav-toggle");
    var nav = document.getElementById("site-nav");
    if (navBtn && nav) {
      navBtn.addEventListener("click", function () {
        var open = nav.classList.toggle("open");
        navBtn.setAttribute("aria-expanded", open ? "true" : "false");
      });
      document.addEventListener("keydown", function (ev) {
        if (ev.key === "Escape" && nav.classList.contains("open")) {
          nav.classList.remove("open");
          navBtn.setAttribute("aria-expanded", "false");
          navBtn.focus();
        }
      });
    }

    reveals();
    runs();

    var blocks = document.querySelectorAll("[data-copy]");
    Array.prototype.forEach.call(blocks, function (block) {
      var bar = block.querySelector(".terminal-bar");
      var pre = block.querySelector("pre");
      if (!bar || !pre || !navigator.clipboard) { return; }
      var btn = document.createElement("button");
      btn.type = "button";
      btn.className = "copy-btn";
      btn.textContent = "Copy";
      btn.setAttribute("aria-label", "Copy the commands");
      btn.addEventListener("click", function () {
        var lines = pre.querySelectorAll("[data-cmd]");
        var text = Array.prototype.map.call(lines, function (l) { return l.textContent; }).join("\n");
        navigator.clipboard.writeText(text || pre.textContent).then(function () {
          btn.textContent = "Copied";
          window.setTimeout(function () { btn.textContent = "Copy"; }, 1600);
        }, function () { /* clipboard refused: leave the text selectable */ });
      });
      bar.appendChild(btn);
    });
  }

  /* The recorded runs on the home page become tabs. Without this script they stand one after the other. */
  function runs() {
    var box = document.querySelector(".runs");
    if (!box) { return; }
    var panels = Array.prototype.slice.call(box.querySelectorAll(".run"));
    var bar = document.createElement("div");
    bar.className = "run-tabs";
    bar.setAttribute("role", "tablist");
    bar.setAttribute("aria-label", "Recorded runs");
    var tabs = panels.map(function (p, i) {
      var steps = p.querySelectorAll(".lane li");
      Array.prototype.forEach.call(steps, function (li, k) { li.style.setProperty("--i", k); });
      p.style.setProperty("--n", steps.length);
      p.setAttribute("role", "tabpanel");
      p.setAttribute("aria-labelledby", "tab-" + i);
      p.tabIndex = 0;
      var b = document.createElement("button");
      b.type = "button";
      b.id = "tab-" + i;
      b.textContent = p.getAttribute("data-tab");
      b.setAttribute("role", "tab");
      b.setAttribute("aria-controls", p.id);
      b.addEventListener("click", function () { pick(i, true); });
      b.addEventListener("keydown", function (ev) {
        var d = ev.key === "ArrowRight" ? 1 : ev.key === "ArrowLeft" ? -1 : 0;
        if (d) { ev.preventDefault(); var n = (i + d + tabs.length) % tabs.length; pick(n, true); tabs[n].focus(); }
      });
      bar.appendChild(b);
      return b;
    });
    function pick(n, play) {
      panels.forEach(function (p, i) {
        p.hidden = i !== n;
        p.classList.remove("play");
        tabs[i].setAttribute("aria-selected", i === n ? "true" : "false");
        tabs[i].tabIndex = i === n ? 0 : -1;
      });
      if (play) { void panels[n].offsetWidth; panels[n].classList.add("play"); }
    }
    box.parentNode.insertBefore(bar, box);
    pick(Math.min(1, panels.length - 1), false);
  }

  /* Sections rise into place as they are scrolled to. Without IntersectionObserver, or when the visitor asked
     for less motion, everything is simply visible (the CSS does nothing until the class "in" matters). */
  function reveals() {
    var items = document.querySelectorAll(".reveal");
    if (!items.length) { return; }
    var show = function (el) { el.classList.add("in"); };
    if (!("IntersectionObserver" in window)) { Array.prototype.forEach.call(items, show); return; }
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (e) { if (e.isIntersecting) { show(e.target); io.unobserve(e.target); } });
    }, { rootMargin: "0px 0px -8% 0px", threshold: 0.05 });
    Array.prototype.forEach.call(items, function (el) { io.observe(el); });
    /* a page opened at an anchor, or printed: never leave anything hidden */
    window.addEventListener("beforeprint", function () { Array.prototype.forEach.call(items, show); });
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", ready);
  } else {
    ready();
  }
})();
