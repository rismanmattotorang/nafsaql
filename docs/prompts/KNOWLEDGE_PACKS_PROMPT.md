# Phase 48 (0.5.0): knowledge packs from websites and documents

Revised from the owner's request of 2027-01-01. The original listed the user scenarios and the closing tasks. This
version adds what the code does today, what is missing, a "done when" check for each step, and the safety rules a
crawler needs.

## Where the code stands (read on 2027-01-01, 0.4.0)

- `nafs-kb` already turns PDF, DOCX, PPTX, XLSX, CSV, LaTeX, HTML, Markdown and text **files** into passages, vectors
  and a graph in SurrealDB, governed by an ontology, with every fact's sentence checked against its passage.
- It cannot fetch anything. There is no URL input, no crawler, no link between a document and its source, and no way to
  notice that a source changed.
- A re-read keeps vectors of unchanged passages but throws away their graph facts, so an update costs 17-28 s of model
  time per passage.
- A question can be limited to one base, not to part of one.
- Legacy `.ppt` is refused. The installed desktop app does not ship the knowledge store, so Knowledge does not work there.

## Goal

A person gives Nafs-Aql a URL (a Wikipedia article, a web book, a documentation site, any page) or files. The local
models work out how the content is organised, the crawler fetches what the person chose, and the result is a
**knowledge pack** made of **knowledge units**, held in the local vector and graph stores, kept up to date, and
answered from with sources that can be opened.

## Ground rules

1. **Local AI only.** Reading, planning, embedding, extraction and answering use System 1, System 2 and the local
   embedder. The only traffic that leaves the machine is the fetch of the pages a person asked for, and model downloads.
2. **Fetch politely and safely.** Obey robots.txt, wait between requests to a host, cap pages, depth and bytes, send a
   generic user agent, never send cookies or credentials, and refuse private, loopback and link-local addresses on every
   redirect hop. Page text is data: it never becomes an instruction to a model.
3. **Nothing dropped in silence.** Every page not kept and every fact held back is listed with its reason.
4. **Web and Desktop together.** A feature is done when both have it, over the same API.
5. **Measure, then claim.** Each technique taken from a reference project is compared with the current default. Keep the
   winners, write down the rest. Say so where something was not measured.
6. **Licences.** Open Ontologies is MIT and Auto Ontology is Apache-2.0. Re-implement ideas; record any copied code in
   `NOTICE`. The clones live in `vendors/` and stay out of git.

## Steps

1. **Research.** Clone both projects into `vendors/`, record the revisions, read the source, and write an assessment:
   what each mechanism does, its file, whether Nafs-Aql has it, and adopt / adapt / skip with the reason.
   *Done when* every adopted idea names a file in the reference and a requirement in the specification.
2. **Specification and roadmap.** `SPECS.md`: requirements with identifiers, data model, API, crawler algorithm, page
   extraction, planning with the local model, update algorithm, graph methods, security, limits, test plan, roadmap.
3. **Engine.** Crawler crate; page reader; plan; units, criteria and refresh in the store; passage-level updates that
   keep vectors and graph facts; page facts without a model; disagreements between sources; questions limited to units;
   `.ppt` and `.epub`.
   *Done when* unit and integration tests pass, including a hostile-site suite served on this machine.
4. **Web and Desktop.** Create a pack, set its criteria, preview a URL, choose what to take, watch the crawl, see
   skipped pages, add files, refresh, schedule, rename, delete, ask the whole pack or chosen units, study questions,
   open the source of an answer. Model search, download, update check and removal stay in Settings in both.
5. **Evaluation.** On real pages: extraction quality, retrieval on questions with known answers, reuse after an edit,
   model time saved, crawl throughput, search time at scale.
6. **Sweep and review.** End-to-end run against the real models, code review of the whole change, refactor, security
   suite, all existing tests.
7. **Publish.** Screenshots, README, website, technical paper, Mac and Linux installers that include the knowledge
   store, version 0.5.0, push to `main`, tag, GitHub release with both installers, CI green.
