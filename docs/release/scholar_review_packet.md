# Scholar review packet (SR-005, gate G6)

Refreshed 2027-01-01 against the text in the repository. The packet of October and November 2026, which quoted a longer
analogy that the app no longer shows, is in the repository history at `3f67afd`.

**Status: pending; no reviewer assigned.** The team does not sign for the reviewer.

## 1. What this is, and what we ask

Nafs-Aql is a private AI assistant. A small, quick language model answers first. When an answer looks doubtful, a slower
model thinks the question through, and a checker decides where one can. The name borrows two classical terms for that
pair. The project claims no religious authority and nothing in the software depends on the name.

Before release, we ask a scholar of the tradition to read the text in section 2 and answer:

1. Are *nafs* and *ʿaql* described accurately enough for one sentence each, and clearly marked as an analogy?
2. Is it acceptable to name a computer program this way?
3. Does any wording suggest religious authority, a ruling, or a claim about the soul?
4. Is anything disrespectful or likely to offend?
5. Should any word be changed, softened or removed?

The review is of these words only, not of the software.

## 2. The text people read

The same short paragraph appears in four places.

**In the app** ("About the name", opened from the logo; `rust/crates/nafs-web/assets/app.js`, `designNotes`):

> Nafs-Aql pairs a quick first response with careful thought. The name joins two classical terms, *nafs* (the impulse
> that acts first) and *ʿaql* (the reason that restrains and corrects it), as a naming analogy for a fast process and a
> deliberate one. Nothing in how the assistant works depends on the analogy.

**In the user guide** (`docs/user_guide.md`, "The name") **and on the website** (`site/how-it-works.html`):

> Nafs-Aql joins two classical terms, *nafs* (the impulse that acts first) and *ʿaql* (the reason that restrains and
> corrects it), as a naming analogy for a quick answer and a considered one. Nothing in how the assistant works depends
> on the analogy.

**In the technical paper** (`docs/report/sections/intro.tex`, "Inspiration"):

> The name joins two terms from the classical philosophy of mind of the Islamic intellectual tradition: *nafs*, the
> impulsive self that acts first, and *ʿaql*, the faculty of reason that restrains and corrects it. We use the pair only
> as a naming analogy for a fast process and a deliberate one, in the same spirit as the System 1 and System 2 of
> dual-process psychology. Nothing in the design depends on the analogy, and every component has a plain engineering
> name.

One point to weigh: in classical usage *nafs* is the self or soul as a whole, and the impulse is one of its states. The
text uses the word for the impulse alone.

## 3. Older documents that still carry the longer analogy

These are public in the repository but are not part of the app. They map more terms, and cite the Qur'an (12:53, 75:2,
89:27), al-Ghazālī and Ibn Sīnā.

| Document | What it says |
|---|---|
| Slides, "The classical self as a design metaphor" (`docs/slides/nafs_aql_slides.tex`) | The three states of the *nafs* as mnemonics; the heart as king and the intellect as vizier; *wahm*; *muḥāsaba*; a figure of the mapping |
| Specification, glossary (`docs/spec/nafs_aql_spec.tex`) | Maps *nafs*, *ʿaql*, *qalb*, *wahm*, *dhākira*, *murāqaba*, *muḥāsaba* and *tazkiyat al-nafs* to software parts; states that *rūḥ*, *ilhām* and the Active Intellect are not mapped |
| Laboratory results, section 1 (`docs/publication/nafs_aql_lab_results.tex`) | Labels the steps of an answer *nafs*, *lawwāma*, *ʿaql*, *muṭmaʾinna* and *tawaqquf* |

The owner decides before sending whether these are trimmed to the paragraph in section 2 or reviewed as they stand. If
they are reviewed, attach the three PDFs and add two questions: are the citations rightly attributed, and is it
acceptable to give a machine's first draft and its refusal to answer the names of states of the soul?

A few internal names remain in file names, commands and web addresses inside the software, such as `tazkiya` for the
training step. People using the app see "Learning" as the page title.

## 4. Sources the team relied on

`docs/research/islamic_sources.md` lists them, each checked against a page that confirms author, title, year and
publisher. The main ones are Abdel Haleem's translation of the Qur'an (2008), the *Encyclopaedia of Islam* article
"Nafs" (Calverley and Netton), Schimmel's *Mystical Dimensions of Islam* (1975), al-Ghazālī's *Iḥyāʾ ʿulūm al-dīn*, Book
21 (Skellie translation, 2010), and Rothman and Coyle (2018).

## 5. One example of the assistant on a question about the tradition

Asked who wrote *The Incoherence of the Philosophers*, the quick model answered Michel de Montaigne. The careful model
corrected this to al-Ghazālī, but invented an Arabic title. The app showed the answer as *unverified* (stored run
`5e87f534`, 18 October 2026). The assistant can be wrong about the tradition, and it is not presented as a source on it.

## 6. The reviewer's decision

The reviewer may answer in any form. Their decision is then stored, in their words, as `docs/release/scholar_review.json`,
which gate G6 reads:

```json
{"reviewer": "Name, affiliation", "date": "YYYY-MM-DD", "decision": "approved",
 "scope": "the text in section 2", "notes": "requested changes, or conditions of approval"}
```

`decision` is `approved` or `changes_requested`. With `changes_requested` the gate shows as failing until the text is
changed and approved. The record is added only after a reviewer has replied.
