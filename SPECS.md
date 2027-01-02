# Nafs-Aql knowledge packs: technical specification and roadmap

Phase 48, release 0.5.0. Status of each requirement: [section 13](#13-roadmap). Research behind it:
[assessment of Open Ontologies and Auto Ontology](docs/research/open_ontologies_auto_ontology_assessment.md).
The CPU engine upgrade that follows it (Phase 49) has its own specification and roadmap:
[docs/spec/cpu_engine.md](docs/spec/cpu_engine.md). The specification of the rest of the product is in [docs/spec](docs/spec/).

## 1. Purpose

A person gives Nafs-Aql a URL or files and can then ask precise questions about them, with every model running on that
person's machine. The content is kept as a **knowledge pack** that the person owns, edits and keeps up to date.

| Word | Meaning | In the store |
|---|---|---|
| Knowledge pack | A named collection with its own criteria, ontology, vectors and graph | table `kb` (called a knowledge base before 0.5.0; the API path stays `/v1/kb`) |
| Knowledge unit | One thing added to a pack: a crawled source, or one uploaded file | table `unit` for a crawled source; a file is the document itself |
| Document | One page or file of a unit | table `document` |
| Passage | A piece of a document that is searched and cited | table `chunk` |
| Criteria | What belongs in the pack | field `kb.criteria` |

## 2. Scenarios

| Id | A person can | Requirements |
|---|---|---|
| U1 | Learn about a subject from Wikipedia or another site | P01-P16, P50-P53 |
| U2 | Give a URL and see what it is before anything is added | P10-P14 |
| U3 | Have the pages crawled into the vector and graph stores | P01-P09, P20-P24 |
| U4 | Say what belongs in a pack | P15, P16 |
| U5 | Add units from URLs and from PDF, Word, PowerPoint (`.ppt`, `.pptx`), LaTeX, EPUB and other files | P20, P25 |
| U6 | Rename, update, delete packs and units; refresh when a source changes, by hand or on a schedule | P21, P30-P36 |
| U7 | Ask a whole pack or chosen units, and open the source | P50-P52 |
| U8 | Study one unit: outline, key terms, questions with checked answers | P53 |
| U9 | Search, download, update, choose and remove models | P60 |
| U10 | Do all of this in the Web and the Desktop app, installed from one file | P61, P63 |

## 3. Requirements

**Crawl**

- **FR-P01** Fetch `http` and `https` pages. Content types: HTML, plain text, Markdown, PDF, DOCX, PPTX, EPUB.
- **FR-P02** Obey robots.txt (RFC 9309) for the configured agent name, including `Crawl-delay` up to 10 s. A robots.txt
  that answers 5xx or does not answer stops the crawl of that host; 4xx allows it.
- **FR-P03** One request at a time per host, at least `delay_ms` apart (default 1,000 ms). `429` and `503` are retried
  twice, honouring `Retry-After` up to 60 s.
- **FR-P04** Scopes: `page` (this page), `section` (pages under this address), `linked` (pages this page links to in its
  text, and onward to `max_depth`), `site` (this host).
- **FR-P05** Limits: pages per unit (default 20, most 500), depth (most 5), bytes per page (10 MB; 50 MB for files), time
  per request (30 s), redirects (5).
- **FR-P06** URLs are normalised before they are compared: lower-case host, no fragment, default port and tracking
  parameters removed, `rel=canonical` honoured on the same host.
- **FR-P07** Best-first order: the page with the highest expected relevance is fetched next.
- **FR-P08** Every page not kept is listed with one reason from a closed set.
- **FR-P09** A crawl can be stopped; the pages fetched so far stay.

**Understand**

- **FR-P10** `preview` fetches one page and returns its title, description, language, kind, outline, size, links grouped
  by role, the facts it states and sample text. It stores nothing.
- **FR-P11** Rules decide the kind: `encyclopedia`, `book`, `documentation`, `article`, `index`, `file`.
- **FR-P12** System 1 reads the title, outline and numbered links and returns a one-sentence summary, a subject and the
  numbers of the links worth following. Only numbers that were sent are kept. The page is data, delimited as such.
- **FR-P13** The plan names the recommended scope, the pages it would take and the reason. The person can change all of it.
- **FR-P14** Without a model the plan comes from rules alone and says so.

**Criteria**

- **FR-P15** A pack's criteria: what it is about, words of which a page must have one, words that exclude a page,
  fewest words, languages, and lowest relevance (0 to 1).
- **FR-P16** They apply to crawled pages. The first page of a unit and uploaded files are always kept: the person chose
  them by name.

**Store**

- **FR-P20** A unit has a source, scope, state, progress, skip list, last check, last change and schedule.
- **FR-P21** Deleting a unit deletes its documents, vectors and the facts only it supports.
- **FR-P22** A crawled document records its URL, when it was fetched and when its text last changed.
- **FR-P23** Passages and vectors are made as pages arrive, so a pack can be searched during a crawl.
- **FR-P24** Page facts are stored without a model: infobox rows whose value is a link, and links in the text between two
  pages of the pack. Each keeps its sentence or row. The model's graph pass stays optional per unit.
- **FR-P25** `.ppt` (PowerPoint 97-2003) and `.epub` files can be read.

**Update**

- **FR-P30** Refresh asks for each page again with `If-None-Match` and `If-Modified-Since`, and compares the hash of the
  extracted text.
- **FR-P31** A page is unchanged, changed, new or gone. The counts are shown.
- **FR-P32** In a changed document an unchanged passage keeps its id, vector, sentence windows and graph facts.
- **FR-P33** A page that could not be fetched keeps its last good version. A page that is gone (404, 410) is kept and
  marked, until the person removes it.
- **FR-P34** Answers and source lists show the date a web passage was fetched.
- **FR-P35** A schedule per unit: never, daily, weekly, monthly. Missed checks run once after start.
- **FR-P36** A restart resumes an interrupted crawl.

**Graph**

- **FR-P40** Disagreements: one subject, one single-valued relation, different objects from different passages. Both
  sentences and sources are shown. A relation is single-valued if the ontology says `cardinality: one`, or, without an
  ontology entry, if it is on a short built-in list.
- **FR-P41** A name with a trailing legal form and the same name without it are one entity.

**Ask**

- **FR-P50** Chat and search accept `units`, a list of unit or document ids; only their passages can be used.
- **FR-P51** A source in an answer carries its URL and fetch date, and opens the page at the cited words.
- **FR-P52** A question whose units hold nothing relevant is answered as such, as for a whole pack.
- **FR-P53** Study: outline and key terms without a model, and on request questions with answers by System 1. Each answer
  must quote its passage word for word, or the question is dropped.

**Product**

- **FR-P60** Installed models show whether Hugging Face has a newer file under the same name, and can be updated. The
  embedding model is in the list.
- **FR-P61** Web and Desktop offer every function above.
- **FR-P62** The MCP server lists units and can add and refresh them (write tools stay off by default).
- **FR-P63** The Mac and Linux installers contain the knowledge store and start it.

**Quality and security**

- **NFR-P01** Extracting a 500 kB page takes under 100 ms on the reference machine.
- **NFR-P02** Search limited to units costs no more than search of the pack.
- **NFR-P03** A crawl holds no page in memory after it is stored.
- **SR-P01** Loopback, private, link-local, carrier-grade NAT, multicast and reserved addresses (IPv4, IPv6 and mapped
  forms) are refused. The address that was checked is the address connected to. Every redirect is checked again.
- **SR-P02** No cookies, no credentials in URLs, no scripts run, no proxy settings or `.curlrc` read.
- **SR-P03** The body size is limited while it is received, not by its header, and after decompression.
- **SR-P04** Page text reaches a model only as delimited data.
- **SR-P05** The agent name is generic and can be changed in the settings. Nothing about the person is sent.

## 4. Architecture

```
 Web UI    Desktop    nafs-mcp
    \         |         /
     nafs-gateway  /v1/kb/{kb}/units/...        routes, scheduler
            |
     nafs-kb::units                             unit life cycle, refresh, page facts, disagreements
        |            \
   nafs-crawl         store, index, graph       SurrealDB and the in-process index
   url robots fetch extract plan frontier
        |
   system curl (TLS)                            one process per request, address pinned
```

`nafs-crawl` is a new crate with no store and no model of its own. The fetcher, the relevance scorer and the sink are
traits, so the whole crawl runs in tests against pages in memory.

**Why `curl`.** The gateway has no TLS stack by design and already reaches Hugging Face through the system's `curl`. A
crawl waits about a second between requests, so starting a process per request costs nothing that matters. `--resolve`
pins the checked address, `--max-filesize` and a bounded pipe cap the body, `-q` ignores `.curlrc`, and redirects are
followed by us, one checked hop at a time.

## 5. Crawl algorithm

```
normalise(start); fetch; extract
frontier <- links of start that the plan allows, scored
while kept < max_pages and frontier is not empty and not stopped:
    url <- best score, then lowest depth, then page order
    skip if seen, out of scope, disallowed by robots (with the reason)
    wait for the host; fetch; follow redirects, checking scope and address each time
    extract; skip if canonical seen, same text seen, or criteria not met (with the reason)
    hand the page to the sink
    if depth < max_depth: score its links and add them
```

The score of a link is the similarity of the name of the page it leads to, plus how often the page mentions it, to the focus (the criteria's subject, or
the start page's title and first paragraph). It comes from the local embedder in one batch per page, or from shared words
when the embedder is off. Links named by the plan get +1, so they come first. In `section` and `site` scope with a book
or documentation, page order wins, because the chapters are the content.

## 6. Page reader

1. Parse with html5ever. Read title, description, language, canonical address, robots meta tag.
2. Pick the main element: known layouts first (MediaWiki, mdBook, Sphinx, Docusaurus, MkDocs, GitBook), then
   `main`/`article`, then the element with the most paragraph text weighted by the share of it that is not links.
3. Remove navigation, edit links, reference markers, hatnotes, navigation boxes, hidden elements, scripts, forms.
   MediaWiki: cut at References, See also, External links, Further reading, Notes.
4. Write Markdown with headings, lists, tables, code and maths (`alttext`). Links keep their words only.
5. Keep apart: outline, links with their sentence, and infobox rows as facts.

The stored document is the Markdown, so passages, hash and citations describe the text a person can read.

## 7. Data model

```
kb        + criteria: string (JSON)
unit      kb, url, title, summary, plan (JSON: scope, max_pages, max_depth, focus, picks, only_picks, graph),
          refresh: manual|daily|weekly|monthly, status: queued|crawling|ready|failed|stopped, error,
          progress (JSON), outcome (JSON: new, changed, unchanged, gone, fetched, skipped), created_at, started_at,
          checked_at, changed_at
document  + unit: option<record<unit>>, url, depth, etag, last_modified, fetched_at, changed_at, gone, renamed: bool
```

Page facts and links are kept beside the stored file (`<hash>.page.json`), so reading a document again restores them.
Fields are optional, so a 0.4.0 database opens unchanged.

## 8. API

All under the gateway's authentication and same-origin guard.

| Method and path | Purpose |
|---|---|
| `GET PUT /v1/kb/{kb}/criteria` | read, set the criteria |
| `POST /v1/kb/{kb}/units/preview` `{url, ai}` | the plan; stores nothing |
| `GET POST /v1/kb/{kb}/units` | list units (crawled and files), add one |
| `GET PATCH DELETE /v1/kb/{kb}/units/{unit}` | one unit with its pages and skip list; rename, schedule; delete |
| `POST /v1/kb/{kb}/units/{unit}/refresh`, `/stop` | check the source now; stop a crawl |
| `GET /v1/kb/{kb}/units/{unit}/study` | outline and key terms |
| `POST /v1/kb/{kb}/units/{unit}/questions` `{n, start}` | study questions with checked quotes |
| `GET /v1/kb/{kb}/graph/conflicts` | disagreements |
| `POST /v1/kb/{kb}/search` | + `units` |
| `POST /v1/chat`, `/v1/chat/stream` | `knowledge.units` |
| `GET /v1/models/updates` | newer files of installed models |

Errors use the existing `{code, message}` envelope.

## 9. Update algorithm

Old and new passages are matched by heading path and text. A match keeps its row, and only its position is updated. The
rest is deleted and created, and only new passages are embedded and read for the graph. Facts lose the evidence of deleted
passages and disappear when none is left. If the title changed, every passage is replaced, because the title is part of
the text that is indexed.

## 10. Settings

```toml
[crawl]
enabled = true
user_agent = "KnowledgePackReader/1.0"   # generic; some sites ask for a contact address, which you may add
delay_ms = 1000
max_pages = 500                          # the most one unit may ask for
max_page_mb = 10
max_file_mb = 50
timeout_s = 30
allow_private_hosts = []                 # exact host names on your own network that may be read
```

## 11. Limits known in advance

- Pages that need JavaScript to show their text give little or nothing. The preview says so.
- No sign-in, so nothing behind a login or paywall.
- Scanned PDFs need OCR, which is not included.
- The person is responsible for the right to copy a source. robots.txt is obeyed, and the source stays linked.

## 12. Test plan

| Level | What |
|---|---|
| Unit | URL rules, robots.txt, address checks, extraction on saved layouts, plan checking, frontier order, `.ppt`, `.epub`, passage matching |
| Integration | A site served on this machine: redirects, loops, traps, slow and endless bodies, wrong types, private addresses, changes between two crawls; with SurrealDB |
| Live | Wikipedia, a web book, an article, a PDF; System 1, System 2 and the embedder |
| Measured | extraction against a reference text, retrieval and answers on questions with known answers, passages kept after an edit (packed and section-bound), model time saved, search time against pack size |
| Interface | the scripted tours of both apps with the new steps, accessibility check, screenshots |

## 13. Roadmap

| Step | Content | Exit check |
|---|---|---|
| R1 | Assessment, this document | decisions have a source file and a requirement |
| R2 | `nafs-crawl` | unit tests and the hostile-site suite pass |
| R3 | Store, units, criteria, refresh, passage updates, page facts, disagreements, `.ppt`, `.epub` | integration tests with SurrealDB pass |
| R4 | API, scheduler, chat scope, study, model updates, MCP tools | contract test passes |
| R5 | Web screens | tour and accessibility check pass |
| R6 | Desktop screens | tour passes, parity table has no gap without a reason |
| R7 | Evaluation on real pages | numbers stored in `benchmarks/packs_phase48/` |
| R8 | Sweep, review, refactor | all suites pass, findings fixed or listed |
| R9 | Screenshots, README, site, paper, installers, 0.5.0 | CI green, release has Mac and Linux files |
