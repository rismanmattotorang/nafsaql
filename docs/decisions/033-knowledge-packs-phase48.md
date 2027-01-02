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

RESULTS
