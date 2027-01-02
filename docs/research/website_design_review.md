# Website design review for 0.5.0 (2 January 2027)

The owner asked for a debate between two chief design engineers, one from Meta and one from Google, and for its result to
be built. **This is a written exercise by one author arguing from two schools of product design. Nobody at Meta or Google
took part, and neither company has endorsed it.** It builds on the measured
[assessment of December](website_assessment.md), whose limits (page weight, contrast, no third parties, usable without
scripts) stay in force.

## What both see on the 0.4.0 site

- The identity works: ink on paper, teal for System 1, amber for System 2. Nothing should replace it.
- The home page is 14,463 px tall on a desktop, with ten numbered sections. The reader meets nine statistics before the
  product.
- The thing that makes Nafs-Aql different, two models and a check on one CPU, is *described*. It is never *shown
  happening* above the fold.
- The engine, which is most of the work since 0.4.0, has no page. Nor does the research.

## The debate

| Question | The Meta view: show it moving, one feeling per screen | The Google view: answer the question, prove it, stay out of the way | Decision |
|---|---|---|---|
| What comes first? | The product in motion. People decide in seconds | A plain sentence that says what it is and for whom | Both: one plain sentence, and directly under it a **real run** that the visitor can play |
| A live demo? | Let visitors type | A static host cannot run the models, and a fake one is a lie | Four **recorded** runs from the real service with their real times and labels, and the page says "recorded" |
| Motion | Autoplay the film, scroll-driven scenes | Nothing moves unasked; `prefers-reduced-motion` is law | The film waits for a click. The demo moves when a run is chosen. No scroll-driven scenes |
| Nine statistics | Three, huge | All, with conditions | Four on the home page, each with its condition. The rest are on Evidence, where they already were |
| Colour | A gradient hero to stand out in a feed | Two colours that mean something are worth more than a gradient | No gradient. Teal and amber carry the meaning everywhere, film and paper included |
| Four surfaces | A carousel | Carousels hide content from people and from search | Four short rows, each with a picture. No hidden slides |
| Depth | Keep it off the home page | Keep it one click away, with a stable address | New pages: **Serving** (the engine) and **Research** (the paper, future use, open questions) |
| Limits | On the home page they cost sign-ups | They are why the rest is believed | They stay on the home page, shortened |
| Future use cases | Show the vision, with pictures | A vision mixed with features misleads | On Research, every item marked *possible* or *in study*. The use cases page keeps all its examples |
| Call to action | "Get started", once, everywhere | Installers first: most people do not have a compiler | Download for your system first, build from source second |

Where they did not agree, the tie-break was the same each time: *which choice would still be right if the reader checked it?*

## What was built

1. Home: the sentence, the recorded runs, the film, four figures, the four ways in, packs, who it is for, limits, install.
2. `serving.html`: one question's path through the engine, what the engine does on a CPU, and its measurements.
3. `research.html`: the paper, what the results suggest, future uses marked as such, and the open problems.
4. The use cases page: nothing removed.

## How it is checked

`scripts/site_check.py` (links, landmarks, contrast of every colour pair in both themes) and `scripts/site_audit.py`
(weight, requests, focus rings, no sideways scroll at 360 px, no scripts needed). Without JavaScript, all four recorded
runs are on the page one after the other.
