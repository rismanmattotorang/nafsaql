# Decision 033: Knowledge packs from web addresses, read and updated by rules, with the model asked last (Phase 48)

Date 2027-01-02. Status: **on by default** (`[crawl] enabled = true`); nothing is fetched until a person gives an
address. Specification: [`SPECS.md`](../../SPECS.md). Research:
[`open_ontologies_auto_ontology_assessment.md`](../research/open_ontologies_auto_ontology_assessment.md). Measurements:
[`benchmarks/packs_phase48/`](../../benchmarks/packs_phase48/).

## 1. A crawler of our own, with the system's `curl` as its network layer

**What.** `nafs-crawl` is a crate with no store and no model. It decides what to fetch, obeys robots.txt, pins the
address it checked (`--resolve`), follows redirects one checked hop at a time, and caps pages, depth, bytes and time.
`curl` moves the bytes.

**Why.** The gateway has no TLS stack by design and already reaches Hugging Face this way. A crawl waits about a second
between requests to one host, so a process per request costs nothing that matters. The fetcher is a trait, so the hostile
cases (loops, traps, endless bodies, redirects to private addresses) run in tests without the internet.

**Cost.** Proxy settings are not read (SR-P02), so a computer that reaches the web only through a proxy cannot crawl.

## 2. Rules first, the quick model last

Rules decide the kind of page, its main text, its links, its side-table facts and a plan. System 1 is asked for three
things only: a one-sentence summary, a subject, and which of the numbered links to follow; a number that was not sent is
dropped. Without a model the plan comes from the rules and says so. Page text reaches a model only as delimited data.

## 3. The unit of update is the passage

**What.** A changed page is split again and compared with its stored passages. A match keeps its row, and with it its
vector and its graph facts. Only new passages are embedded.

**Two ways to split were measured.** One sentence was added to a page, at ten places, one at a time
(`nafs-kb/examples/edit_eval.rs`, 13 pages, `edit_eval.md`):

| | Packed across headings (what the store does) | Ending at every heading |
|---|---|---|
| Passages kept after the edit, over the 13 pages | 96.7 % (lowest page 92.9 %) | 97.2 % (lowest page 93.3 %) |
| Passages made | 554 | 638 |

**Decision.** Packed stays. Ending at every heading keeps 0.5 points more and makes 15 % more passages, each
shorter, which costs indexing time on every page to save part of a passage on an edited one.

## 4. What is shown instead of decided

- **Disagreements** between sources are listed with both sentences. No rule or model picks a winner.
- **A page that is gone** is kept and marked until the person removes it. A failed fetch keeps the last good version.
- **A model file without a published checksum** is shown as "source not known", never as up to date.

## 5. What was not built

Pages that need scripts to show their text, pages behind a sign-in, OCR for scanned PDFs, and the OWL reasoning and
SQL parts of the two projects that were read.

## 6. Measured

| What | Result |
|---|---|
| The right passage is among the first four, 36 questions with known answers | 30; 31 in the first eight |
| The quick model's answers to the same 36 questions | 31 right, about 11 s each (32 in the two runs before it) |
| Questions the pack does not cover | 4 of 4 declined |
| Passages that keep their index after a sentence is added to a page, 13 pages | 96.7 % |
| Text of 12 Wikipedia pages found in the stored pages, against the encyclopedia's own plain text | at least 98.5 % on every page |

Cloud machine, 4-core Intel Xeon, 15 GB, 2027-01-02; page text on the reference iMac, 2027-01-01. 22 pages, 647 passages.
Retrieval gave the same counts on both machines. Words alone find 32 in the first eight, one more than both together.

**The first run of the questions showed two faults, both fixed.** (1) "What does Rust call the action of creating a
reference?" was classed as a request for code because it holds the word "Rust", and the model was told to return a
Python program; a question about a pack now keeps that instruction only if it asks for a program. (2) A question no
passage answers was answered from general knowledge, two times in four wrongly (`answers_before_fix.json`); allowing one
sentence "only if you are sure" still gave a violin 48 strings, so the model is now told to decline and to suggest asking
without the pack. A message about the person ("what is my cat called?") is exempt, because the conversation answers it.

**The five misses** (`answers.json`): three where no passage with the answer was found and the model said so (the
subspecies, the Royal Society, the `crate` keyword, which the two earlier runs answered from general knowledge and so
counted 32); "borrow" where the pattern asks for "borrowing"; and five eggs, which the page also states, where the pattern
asks for four. The patterns were left as written.
