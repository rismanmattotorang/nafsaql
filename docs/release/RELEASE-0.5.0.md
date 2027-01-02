# Nafs-Aql 0.5.0

Prepared on 2027-01-02 (Phase 48). A research preview, as 0.4.0 was. Give it a web address or files, and it builds a
**knowledge pack** you can question, study and keep up to date, with every model running on your own computer.

## Install

| Your computer | File | What is in it |
|---|---|---|
| Mac with Apple silicon (M1 or later) | `Nafs-Aql-0.5.0-macos-arm64.dmg` | The app, the gateway, the Smiley Core engine, the knowledge store and the course |
| Mac with an Intel processor | `Nafs-Aql-0.5.0-macos-x86_64.dmg` | The same |
| Linux, 64-bit Intel or AMD | `nafs-aql_0.5.0_amd64.deb`, or `Nafs-Aql-0.5.0-linux-x86_64.tar.gz` for other distributions | The same |
| Windows, 64-bit | `Nafs-Aql-0.5.0-windows-x64-setup.exe` | The app only: it needs a gateway on a Mac, on Linux or in Docker |

Each file has a `.sha256` beside it. First start, models and checksums are as in
[0.4.0](RELEASE-0.4.0.md#install): the installers are not signed with an Apple or Microsoft certificate, and the models
are downloaded from **Settings > Models**. A 0.4.0 database opens unchanged; its knowledge bases are now called packs.

## What is new

**Packs from web addresses.** Paste an address. The page is read and shown before anything is added: what it is, its
outline, the facts in its side table, and which further pages are worth reading. Choose this page, the pages it links to,
the pages under its address (a book or a manual) or the whole site, and how many at most. The crawler obeys robots.txt,
waits between requests, refuses addresses on private networks, and says why each page it left out was left out.

**What belongs in a pack.** Say what the pack is about, words a page must or must not have, the fewest words and the
languages. Pages that do not fit are left out and listed.

**Kept up to date.** Check a source by hand, or every day, week or month. Passages that did not change keep their index
and their graph facts, so an edit costs only the edited text. A page that disappeared is kept and marked.

**Ask one source, or a few.** Chat and search can be limited to chosen sources. A cited passage shows its page and the
date it was read, and opens it.

**Study a source.** Its key terms, its outline, and questions written by the quick model. A question is shown only if
its answer quotes the passage word for word.

**Where sources disagree.** If two sources give different values for something that can have only one, both are listed
with their sentences.

**More files.** PowerPoint 97-2003 (`.ppt`) and e-books (`.epub`).

**Models.** The search model is in the list, and a check says whether Hugging Face has a newer file.

**For other agents.** Three new MCP tools list, add and refresh sources: 26 in all, 19 without `--allow-write`.

**Installers that include the knowledge store** for Mac and Linux, so the Knowledge page works after installing one file.

## Security

Reading an address someone else wrote is the new risk of this release. Loopback, private, link-local and reserved
addresses are refused, before the first request and after every redirect, and the address that was checked is the one
connected to. Body size is capped while it arrives and after decompression. No cookies are kept, no scripts are run, and
nothing about you is sent: the agent name is generic. Text from a page reaches a model only as marked data. Also fixed:
a presentation file whose index repeats one slide can no longer multiply its text.

## How it was checked

CHECKS

## Known limits

- Pages that need JavaScript to show their text give little or nothing. The preview says so.
- Nothing behind a sign-in or a paywall can be read, and scanned PDFs need OCR, which is not included.
- Proxy settings are not read, so a computer that reaches the web only through a proxy cannot add web addresses.
- You are responsible for the right to copy a source.
- The installers are not signed, and the Windows installer has no gateway or engine inside, as in 0.4.0.
