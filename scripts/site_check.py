#!/usr/bin/env python3
"""Check the static website in site/ before it is published.

For every HTML page: each relative link and asset resolves to a file in site/ (and each #fragment to an id on the
page it points at); no URL starts with "/" (the site is served under /nafsaql/); nothing is loaded from another
host by a script, a stylesheet or an image; every image has alt, width and height; there is exactly one <h1>, a
<title>, a description and lang; and no page is left without the shared navigation.

Also: every <video> has controls, a poster and a captions track that exist, and does not play by itself; the
social card named in og:image exists; every address in sitemap.xml is a page of the site and robots.txt names the
sitemap; llms.txt links resolve; and the colour pairs the stylesheet uses for text meet 4.5:1 in the light and in
the dark theme (computed from the custom properties in assets/site.css).

Usage: python3 scripts/site_check.py            (exit code 1 when something is wrong)
"""
import os, re, sys
from html.parser import HTMLParser

ROOT = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "site")
SITE_URL = "https://rismanmattotorang.github.io/nafsaql/"

# Text colour on background colour, as the stylesheet uses them. Each pair must reach 4.5:1 in both themes.
PAIRS = [("text", "bg"), ("text", "surface"), ("text", "surface-2"), ("muted", "bg"), ("muted", "surface"),
         ("muted", "surface-2"), ("accent", "bg"), ("accent", "surface"), ("accent", "accent-soft"), ("amber", "bg"),
         ("amber", "surface"), ("amber", "amber-soft"), ("ok", "ok-soft"), ("bad", "bad-soft"), ("bg", "text"),
         ("accent-ink", "accent"), ("band-text", "band"), ("band-muted", "band"), ("band-accent", "band"),
         ("band-amber", "band"), ("code-text", "code-bg"), ("code-muted", "code-bg"), ("code-accent", "code-bg")]


def luminance(hex_colour):
    v = [int(hex_colour[i:i + 2], 16) / 255 for i in (1, 3, 5)]
    v = [c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4 for c in v]
    return 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2]


def contrast_problems():
    """Read the custom properties of the light theme and of the dark theme and check every pair in PAIRS."""
    css = open(os.path.join(ROOT, "assets", "site.css"), encoding="utf-8").read()
    blocks = re.findall(r'(:root(?:\[data-theme="dark"\])?)\s*\{([^}]*)\}', css)
    read = lambda body: dict(re.findall(r"--([\w-]+):\s*(#[0-9A-Fa-f]{6})\b", body))
    light = next((read(b) for sel, b in blocks if sel == ":root"), {})
    dark = dict(light)
    dark.update(next((read(b) for sel, b in blocks if "dark" in sel), {}))
    out = []
    if not light or dark == light:
        return ["assets/site.css: could not read the light and dark colours"]
    for name, theme in (("light", light), ("dark", dark)):
        for fg, bg in PAIRS:
            if fg not in theme or bg not in theme:
                out.append(f"assets/site.css: --{fg} or --{bg} is not a plain colour in the {name} theme")
                continue
            a, b = luminance(theme[fg]), luminance(theme[bg])
            ratio = (max(a, b) + 0.05) / (min(a, b) + 0.05)
            if ratio < 4.5:
                out.append(f"assets/site.css: --{fg} on --{bg} is {ratio:.2f}:1 in the {name} theme (needs 4.5)")
    return out


class Page(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.ids, self.links, self.assets, self.problems = set(), [], [], []
        self.h1 = 0
        self.title = self.desc = self.lang = self.nav = False
        self.video = None

    def handle_endtag(self, tag):
        if tag == "video" and self.video is not None:
            if not self.video["captions"]:
                self.problems.append("<video> has no captions track")
            self.video = None

    def handle_starttag(self, tag, attrs):
        a = dict(attrs)
        if "id" in a:
            self.ids.add(a["id"])
        if tag == "html":
            self.lang = bool(a.get("lang"))
        if tag == "h1":
            self.h1 += 1
        if tag == "title":
            self.title = True
        if tag == "nav":
            self.nav = True
        if tag == "meta" and a.get("name") == "description" and a.get("content"):
            self.desc = True
        if tag == "a" and "href" in a:
            self.links.append(a["href"])
        if tag == "img":
            self.assets.append(("img", a.get("src", "")))
            for need in ("alt", "width", "height"):
                if need not in a:
                    self.problems.append(f"<img src={a.get('src')!r}> has no {need}")
        if tag == "script" and a.get("src"):
            self.assets.append(("script", a["src"]))
        if tag == "link" and a.get("href"):
            if a.get("rel") == "canonical":
                if not a["href"].startswith(SITE_URL):
                    self.problems.append(f"canonical is not under {SITE_URL}: {a['href']}")
            else:
                self.assets.append(("link " + (a.get("rel") or ""), a["href"]))
        if tag in ("source", "video", "audio", "iframe", "track") and a.get("src"):
            self.assets.append((tag, a["src"]))
        if tag == "video":
            self.video = {"captions": False}
            if "controls" not in a:
                self.problems.append("<video> has no controls")
            if "autoplay" in a:
                self.problems.append("<video> plays by itself")
            if not a.get("poster"):
                self.problems.append("<video> has no poster")
            else:
                self.assets.append(("poster", a["poster"]))
            for need in ("width", "height"):
                if need not in a:
                    self.problems.append(f"<video> has no {need}")
        if tag == "track" and self.video is not None and a.get("kind") in ("captions", "subtitles") and a.get("srclang"):
            self.video["captions"] = True
        if tag == "meta" and a.get("property") == "og:image" and a.get("content", "").startswith(SITE_URL):
            self.assets.append(("og:image", a["content"][len(SITE_URL):]))
        if tag == "meta" and a.get("property") in ("og:image", "og:url") and a.get("content", "").startswith("/"):
            self.problems.append(f"{a['property']} starts with /")


def main():
    if "-h" in sys.argv[1:] or "--help" in sys.argv[1:]:
        print(__doc__)
        return 0
    pages = {}
    for dirpath, _, files in os.walk(ROOT):
        for f in files:
            if f.endswith(".html"):
                p = Page()
                p.feed(open(os.path.join(dirpath, f), encoding="utf-8").read())
                pages[os.path.relpath(os.path.join(dirpath, f), ROOT)] = p
    bad = 0
    for name, p in sorted(pages.items()):
        here = os.path.dirname(name)
        problems = list(p.problems)
        if p.h1 != 1:
            problems.append(f"{p.h1} <h1> elements")
        for ok, what in ((p.title, "<title>"), (p.desc, "meta description"), (p.lang, "lang"), (p.nav, "<nav>")):
            if not ok:
                problems.append(f"no {what}")
        for kind, url in p.assets:
            if url.startswith(("http://", "https://", "//")):
                problems.append(f"{kind} loads from another host: {url}")
            elif url.startswith("/"):
                problems.append(f"{kind} URL starts with /: {url}")
            elif not url.startswith("data:") and not os.path.isfile(os.path.join(ROOT, here, url.split("#")[0].split("?")[0])):
                problems.append(f"{kind} not found: {url}")
        for url in p.links:
            if url.startswith(("http://", "https://", "mailto:")):
                continue
            if url.startswith("/"):
                problems.append(f"link starts with /: {url}")
                continue
            path, _, frag = url.partition("#")
            target = os.path.normpath(os.path.join(here, path)) if path else name
            if path and not os.path.isfile(os.path.join(ROOT, target)):
                problems.append(f"link not found: {url}")
            elif frag and target in pages and frag not in pages[target].ids:
                problems.append(f"no id #{frag} on {target} (from {url})")
        print(("ok   " if not problems else "FAIL ") + name + (f"  ({len(p.links)} links, {len(p.assets)} assets)" if not problems else ""))
        for x in problems:
            print("     " + x)
        bad += len(problems)
    extra = contrast_problems()
    sm = os.path.join(ROOT, "sitemap.xml")
    if not os.path.isfile(sm):
        extra.append("sitemap.xml is missing")
    else:
        locs = re.findall(r"<loc>([^<]+)</loc>", open(sm, encoding="utf-8").read())
        if not locs:
            extra.append("sitemap.xml lists no page")
        for loc in locs:
            rel = loc[len(SITE_URL):] if loc.startswith(SITE_URL) else None
            if rel is None:
                extra.append(f"sitemap.xml: {loc} is not under {SITE_URL}")
            elif (rel or "index.html") not in pages:
                extra.append(f"sitemap.xml: no page for {loc}")
    robots = os.path.join(ROOT, "robots.txt")
    if not os.path.isfile(robots) or (SITE_URL + "sitemap.xml") not in open(robots, encoding="utf-8").read():
        extra.append("robots.txt does not name the sitemap")
    llms = os.path.join(ROOT, "llms.txt")
    if os.path.isfile(llms):
        for url in re.findall(r"\]\(([^)]+)\)", open(llms, encoding="utf-8").read()):
            if not url.startswith(("http://", "https://")) and not os.path.isfile(os.path.join(ROOT, url.split("#")[0])):
                extra.append(f"llms.txt: link not found: {url}")
    vtt = [os.path.join(d, f) for d, _, fs in os.walk(ROOT) for f in fs if f.endswith(".vtt")]
    for v in vtt:
        if not open(v, encoding="utf-8").read().startswith("WEBVTT"):
            extra.append(f"{os.path.relpath(v, ROOT)} is not a WebVTT file")
    print(("ok   " if not extra else "FAIL ") + f"site-wide: contrast of {len(PAIRS)} colour pairs in two themes, sitemap, robots, llms.txt, captions")
    for x in extra:
        print("     " + x)
    bad += len(extra)
    print(f"{len(pages)} pages, {bad} problems")
    return 1 if bad or not pages else 0


if __name__ == "__main__":
    sys.exit(main())
