# The introduction film

An 80-second film that introduces Nafs-Aql, made in code so that it can be rebuilt when the product changes.
It is **silent by design**: there is no narration and no music. The words on screen carry the story, and a
captions file repeats them for people who cannot see the picture. The storyboard is in `storyboard.md`.

## Rebuild it

```sh
tools/intro-video/render.sh            # the film: 1920x1080, 30 frames a second
tools/intro-video/render.sh --draft    # a quick look: 960x540, 10 frames a second, to out/draft.mp4
tools/intro-video/render.sh --720      # 1280x720, if the full size takes too long
```

It needs Google Chrome, Python 3 with the `websocket-client` package, and `ffmpeg` with libx264 and libvpx
(`/usr/local/bin/ffmpeg`, or set `FFMPEG`). It writes:

| File | What |
|---|---|
| `site/assets/video/nafs-aql-intro.mp4` | H.264, `yuv420p`, `+faststart` |
| `site/assets/video/nafs-aql-intro.webm` | VP9, the smaller alternative |
| `site/assets/video/intro-poster.jpg` | the frame shown before the film plays |
| `site/assets/video/intro.en.vtt` | captions |
| `site/assets/img/social-card.png` | the 1200x630 card for links shared elsewhere (from `card.html`) |

On the reference machine (4-core Intel i3, busy with other work) the 2,400 frames took about ten minutes
(1,885 drawn, 515 holds linked), H.264 two minutes and VP9 several more.

## How it works

- `film.html` is the film: a 1920x1080 stage with every element of every scene. `film.js` holds the timeline.
  `FILM.seek(t)` sets every property from `t`, a time in milliseconds. Nothing uses a clock or a timer, so
  the same `t` always gives the same picture.
- `render.py` serves the repository on a local port, opens `film.html` in a headless Chrome over the DevTools
  protocol, and for each frame calls `FILM.frame(t)` and saves a screenshot to `out/frames-…/NNNNN.jpg`.
  - **It can be resumed.** A frame that exists is skipped; stop it and start it again.
  - **Holds are not photographed twice.** `seek` returns a fingerprint of the stage; a frame with the same
    fingerprint as the one before it is a hard link to it.
  - **Stale frames are thrown away.** A stamp of `film.html`, `film.js` and the pictures they use is kept
    with the frames; when it differs, the frames are rendered again.
- `render.sh` runs `render.py`, then `ffmpeg` twice.
- Preview in a browser, from a server at the repository root (`python3 -m http.server`):
  `tools/intro-video/film.html?play` plays it on the clock; `?t=26400` shows one moment.

## When the screenshots are retaken

The film loads its pictures **by name** from `site/assets/img/` (`chat.png`, `desktop_chat.png`,
`knowledge_chat.png`, `knowledge_graph.png`) and the terminal screen from `docs/shared/tui/`. Nothing is baked
into another picture. Replace a file under the same name and run `render.sh`.

Then look at the crop: in `film.js`, `SHOTS` gives for each picture where the camera starts and ends as
`[scale, fx, fy]`, with `fx` and `fy` the point of the picture to centre, as fractions of its width and height.
If the new screenshot puts the answer somewhere else, change the end point. Render a draft and read a few
frames before the full render.

## Changing the words or the timing

Texts are in `film.html` (and, for the side notes and captions, near the top of `film.js`: `SIDES`, `CAPS`,
`CUES`). Scene times are `T`, `E_SUB` and `F_SUB`. Keep `CUES` in step with what is on screen: the captions
file is written from it. Every number on screen must be in the repository's documents; `storyboard.md` says
where each one comes from.
