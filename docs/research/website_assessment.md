# Website assessment, the benchmark, and the introduction film (2026-12-25)

Scope: the public site in `site/` (GitHub Pages), rebuilt for release 0.4.0, and the film in `tools/intro-video/`.
The owner named palantir.com as the benchmark for the site. A benchmark here is a quality bar. Nothing of that
site (text, pictures, logo, layout, typefaces) was copied, and it is not mentioned on the site itself.

How the benchmark was read: its home page and two product pages (`/platforms/foundry/`, `/platforms/aip/`) were
loaded on 2026-12-25 in a browser pane (screenshots, page text, computed styles) and measured with
`scripts/site_audit.py --url …` in a headless Chrome. The site did not refuse automated access. Judgements about
its art direction are mine, from those pages; they are opinions, not measurements.

## 1. What the benchmark does well

| Criterion | What was seen |
|---|---|
| Art direction | One idea per screen. A full-bleed, near-black opening picture with a single centred sentence; then white pages with a great deal of empty space. Product pages use fine technical line drawings instead of stock pictures. |
| Typography | One licensed grotesque family in two cuts, used at very few sizes: a 100 px first heading on a desktop product page against 18 px body text. Small capitals with wide tracking for labels. Weight is light to regular; emphasis comes from size and from grey against black, not from bold. |
| Restraint | Two neutrals and almost no colour. No gradients behind text, no drop shadows, square corners, hairline rules. |
| Grid | A wide measure with hairlines that span it; numbered items (`/0.1` … `/0.5`) give a list the feel of a specification. |
| Motion | Slow, few, and tied to scroll: a headline whose words turn from grey to black as you pass, a ticker of news. |
| Narrative | Claim, then the list of products, then quotes from named customers, then careers. A newcomer learns who uses it before learning what it is. |
| Proof | Named customer quotes with figures. Strong, and not available to a research preview with no customers. |
| Navigation | A menu button and a search button; product pages add a second row of links for that product. |

## 2. Where the benchmark is weak (measured)

`benchmarks/site/benchmark_site.json`, one load of each page from Indonesia with an empty cache, 1366x900.

| | Home | Foundry | AIP |
|---|---|---|---|
| Requests | 102 | 93 | 108 |
| Bytes on the wire, without video | 32.0 MB | 9.9 MB | 19.6 MB |
| Video bytes fetched before any click | 18.1 MB | 0 | 43.7 MB |
| Requests to other sites | 30 (13 hosts) | 35 (13 hosts) | 61 (13 hosts) |
| Images without width and height | 39 of 42 | 3 of 24 | 15 of 18 |
| Videos / with a captions track / set to play by themselves | 6 / 1 / 0 | 0 | 10 / 0 / 9 |
| Text visible with JavaScript off | none | none | none |
| Sideways scroll at 360 px | no | no | no |
| One `<h1>`, skip link, alt text on images | yes | yes | yes |

"Other sites" counts every host outside the page's own registrable domain: it includes the site's own content
network as well as advertising, analytics, consent and marketing hosts (`doubleclick.net`, `google-analytics.com`,
`ads.linkedin.com`, `cookielaw.org`, `mktoweb.com`). Megabytes are 1,048,576 bytes.

Not relied on: the audit's contrast and focus-ring results for that site. It reported text below 4.5:1 on all
three pages and one Tab stop without a ring, but the method cannot see a picture placed behind text by a sibling
element, and the pages are driven by scripts the audit does not know. Those two rows are reliable for our own
static pages and only indicative elsewhere. First-paint times (0.8 to 1.3 s) are a mix of their network and this
machine's load and are not compared.

Clarity for a newcomer is a judgement: the opening sentence says what the company wants to be, not what the
software does, and the first plain description comes after a ticker of nine campaign names.

## 3. The site before this work, against the same criteria

`benchmarks/site/audit_before.json` (the 0.3.0 site, same script). It was already sound technically: 15 of 15
checks on five pages, no request to another host, 375 KB and 5 requests for the home page.

| Criterion | Score (1 to 5, my judgement) | Evidence |
|---|---|---|
| Art direction | 2 | A generic product-page look: rounded cards with shadows, pills, a teal button. Nothing on the page was specific to this product except its screenshots. |
| Typography | 3 | A system stack, used well, but the first heading topped out at 66 px and the scale between heading, sub-heading and body was shallow. Labels were small bold sans, like every template. |
| Restraint | 3 | Six accent colours in use (teal, amber, green, red, violet, navy); violet stood for the careful model on the site and amber did in the app's mark. |
| Grid | 3 | A 1,120 px column and equal card grids throughout; no change of rhythm between sections. |
| Motion | 1 | None. |
| Narrative | 2 | Twelve sections on the home page, five of them release notes ("New in 0.3.0", "New since 0.2.0", "New: two engines", "New in 0.2.0"). The two-system idea, the reason the product exists, was the sixth thing on the page and had no picture above the fold. No video. |
| Proof | 5 | Nine measured figures, each with its conditions, a limits section and a list of what did not work. Kept as it was. |
| Navigation | 4 | Five pages, a skip link, a menu that works without JavaScript. |
| Performance | 5 | See above. |
| Accessibility | 5 | See above. |
| Newcomer clarity | 3 | Plain sentences, but the home page did not say that there are two models until the second screen, and never showed the terminal or MCP because they did not exist yet. |

Root problems: (1) no identity of its own; (2) the home page was organised by release instead of by what a
newcomer needs to learn, in order; (3) the central idea had no visual and no film; (4) the colour code for the
two systems was not the mark's; (5) the home page loaded a 310 KB screenshot before anything else.

## 4. What "outperform" means here

Measurable, and measured by `scripts/site_audit.py` (results in `benchmarks/site/audit.json`):

1. Home page weight without the video file: under 200 KB. (Benchmark home page: 32.0 MB.)
2. Requests on the home page: under 10. (Benchmark: 102.)
3. Requests to any other host: 0. (Benchmark: 30.)
4. Every text and background pair at 4.5:1 or better in the light and in the dark theme.
5. One `<h1>`; header, nav, main and footer landmarks; a skip link; alt text and width and height on every image.
6. Every Tab stop shows a focus ring.
7. With "reduce motion" asked for, no animation runs and scrolling is not smoothed.
8. No sideways scroll at 360 px.
9. With JavaScript off, every block of text, the navigation and the pictures are there.
10. The film has controls, a poster, captions, a text version beside it, and never plays by itself.
11. Layout shift under 0.1.

Not measurable, and not claimed: that the design is better. The benchmark has a commissioned typeface, original
photography and film, and a design team; this site uses system fonts and the product's own screenshots. What can
be said is narrower: the new site adopts the same disciplines (few sizes, large contrast of scale, hairlines,
numbered sections, two meaningful colours, slow and sparse motion), tells a newcomer what the product is in its
first sentence, and attaches conditions to every figure. Whether it looks as good is for a reader to judge.

## 5. What was changed

- **Identity.** Ink on warm paper (dark navy on off-white, and the reverse at night), hairline rules, square-ish
  corners, monospace labels with tracking, numbered sections, and a first heading up to 72 px on the home page.
  Two colours with one meaning each, taken from the mark: teal is System 1, amber is System 2. The header and
  footer carry the linked rings instead of the app icon. System fonts only: no font file is shipped, so there is
  no `site/assets/fonts/` and no font licence to record.
- **Order of the home page.** What it is (one sentence, the mark with its key, four facts); the film; how the two
  systems work (an animated route diagram and the four labels); proof (nine figures with conditions, on a dark
  band in both themes); the four ways in (Web, desktop, terminal as real text, MCP with the command); knowledge
  and memory; new in 0.4.0; who it is for; limits; quick start; open source and licence. Release notes for 0.2.0
  and 0.3.0 moved to one line that points at the evidence page.
- **Motion.** Sections rise as they are scrolled to; the rings draw themselves once; in the route diagram one dot
  takes the short path and the next takes the long one. All of it is off under `prefers-reduced-motion`, and the
  page is complete without JavaScript.
- **Other pages.** Same content, new skin, shared header and footer, plus: a "Terminal and MCP" section on How it
  works, set-up for both on Docs, and "what 0.4.0 was tested with, and what it was not" on Evidence.
- **Plumbing.** `sitemap.xml`, `robots.txt` naming it, canonical links, an Open Graph card made of the mark and
  words (`site/assets/img/social-card.png`), `llms.txt` for 0.4.0. A marked block `<!-- RAG-0.4.0 -->` in the
  knowledge section holds one neutral sentence until the vector and graph search results are in the repository.
- **Checks.** `scripts/site_check.py` now also checks the video (controls, poster, captions, no autoplay), the
  social card, the sitemap, robots, `llms.txt` links and the contrast of 23 colour pairs in both themes.
  `scripts/site_audit.py` is new.

## 6. Results

<!-- RESULTS -->
Measured with `scripts/site_audit.py` on a local server (2026-12-25 20:22:14, load average 60.4).

| Home page | Before | After | Benchmark home page |
|---|---|---|---|
| Requests | 5 | 6 | 102 |
| Bytes, without video | 374 KB | 158 KB | 32.0 MB |
| Requests to other hosts | 0 | 0 | 30 |
| First contentful paint (local) | 116 ms | 152 ms | not comparable (over the network) |

All six pages pass all 15 scripted checks (contrast in both themes, landmarks, alt text and sizes, visible focus,
reduced motion, no sideways scroll at 360 px, readable without JavaScript, video rules). The goals of section 4 are
met. The benchmark's figures come from `benchmarks/site/benchmark_site.json`. Design quality is not measured here.
<!-- /RESULTS -->

## 7. The film

### The benchmark for craft

Two kinds of product film widely regarded as the standard were taken as the bar: Linear's release films and
Apple's product introduction films. They were not re-watched or measured in this session (no tool here plays
video); what follows is the craft they are known for, from memory, and it is what the film was held to. Nothing
of theirs (shots, music, wording, layouts) is reproduced.

| Craft | The bar | What this film does |
|---|---|---|
| Structure | Hook in the first seconds, the problem, the product, proof, a call to action | A question answered at once (0 to 7.6 s); a hard question where the draft fails and System 2 takes over (to 23.2 s); the line and one number (to 32 s); where it runs (to 41 s); four ways in (to 61.5 s); knowledge (to 72 s); the repository (to 80 s) |
| Pacing | Short shots, about two to five seconds, and a hold at the end | Nineteen beats in 80 s: most are 2.5 to 5 s; the closing card holds four seconds |
| Typographic animation | Type arrives once, quickly, and then stays still to be read | Every line rises 12 to 60 px and fades in over 0.45 to 0.9 s, then does not move; typed text is typed at a fixed rate |
| Easing | One family, fast out and slow in; no bounce | Exponential ease-out for arrivals, cubic in-out for moves and exits; nothing overshoots |
| Restraint | One idea on screen; few colours; a dark ground | Near-black navy, white, grey, and the two colours of the mark with their meanings kept; a faint grid |
| How the interface is shown | Cropped and zoomed to the one thing the shot is about; the camera moves slowly | Each screenshot sits in a 1200x675 frame and the camera moves from the whole window to the answer, the Checked label, the numbered passages or the graph; the terminal is real text from the repository |
| Colour | A palette that belongs to the brand | The mark's teal and amber on the app's dark navy |

Where it falls short of that bar, plainly: there is no music or sound design (by decision: the film is silent
and captioned); the interface is shown as moving stills, not as recorded interaction with a cursor; system fonts
stand in for a brand typeface; and the screenshots are 1440 px wide, so at the end of each zoom they are enlarged
by about 15 %.

### What was built

`tools/intro-video/`: `film.html` and `film.js` (a timeline where one number, the time in milliseconds, sets
every property), `render.py` (frames through headless Chrome, resumable, holds linked, stale frames discarded),
`render.sh` (one command: frames, H.264, VP9, poster, captions, social card), `storyboard.md`, `README.md`.

<!-- FILM -->
| | |
|---|---|
| Length | 80.0 s, 2,400 frames at 30 frames a second |
| Size | 1920x1080 (the full size; the 720p fallback was not needed) |
| H.264 MP4 (`yuv420p`, `+faststart`) | 7.07 MB (target: under 8 MB) |
| VP9 WebM | 4.89 MB (target: under 6 MB) |
| Poster (JPEG) | 83 KB |
| Captions | WebVTT, 19 cues, written from the same table as the on-screen words |
| Sound | none, by design |
| Render | 1,885 frames drawn and 515 holds linked in 628 s; H.264 about 2 min; VP9 about 9 min, on the shared 4-core machine |

A first encode at higher quality gave 11.1 MB and 8.0 MB, over the targets; the quality settings were lowered
(CRF 25 for H.264, 42 for VP9) to the figures above. Frames were looked at before the final render: three
passes of sampled frames at half size (contact sheets across the whole film), then four full-size frames of the
final render. Fixed from those looks: the terminal text was too small (empty rows are now collapsed and the
camera pushes in), a label in the route wrapped to two lines, the reasoning lines and the first question were
too small, and a condition under the graph figure wrapped. The finished MP4 and WebM files themselves were
checked with `ffprobe` for size, codec and length, but were not played back.
<!-- /FILM -->

Every number on screen is in the repository's documents; `storyboard.md` lists the source of each. The terminal
shot is one of the client's scripted example screens and says so on screen, because the timings printed on it
are not measurements.
