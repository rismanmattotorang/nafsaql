# Nafs-Aql user guide

Nafs-Aql answers in two ways. A quick model answers at once. A thorough model thinks a question through before answering, when it needs it. In **Auto** mode Nafs-Aql decides which to use, and answers that can be checked exactly are marked **Checked**.

**On this page:** [Start here](#start-here) · [Chatting](#chatting) · [Reading an answer](#reading-an-answer) · [Your documents](#your-documents) · [Code](#code) · [Speed](#speed) · [Decide](#decide) · [Files](#files) · [What it remembers](#what-it-remembers) · [Rooms](#rooms) · [Terminal and other tools](#from-the-terminal-and-from-other-tools) · [Privacy](#privacy) · [When something is wrong](#when-something-is-wrong)

## Start here

### 1. Install

| Your computer | What to do |
|---|---|
| **Mac** | Open the `.dmg` for your processor (*Apple menu > About This Mac* says which), drag Nafs-Aql to Applications and open it. The app is not notarised by Apple, so the first time choose **System Settings > Privacy & Security > Open Anyway** |
| **Ubuntu, Debian, Mint** | `sudo apt install ./nafs-aql_0.5.0_amd64.deb`, then open Nafs-Aql from the menu |
| **Other Linux** | Unpack the `.tar.gz` and run `./nafs-aql` in it |
| **Windows** | Run the setup file. It is not signed, so choose **More info > Run anyway**. This is the app only: give it the address of a gateway on a Mac, on Linux or in Docker in **Settings > Connection** |
| **From source** | `make models`, then `make up`, then open `http://127.0.0.1:8080`. See the [README](../README.md#build-from-source) |

The files are on the [release page](https://github.com/rismanmattotorang/nafsaql/releases). Each has a `.sha256` beside it to compare with.

### 2. Get the models

The models are not in the installers. Open **Settings > Models** and download the quick and the careful model, about 3.8 GB together, then quit the app and open it again. A computer with 8 GB of memory is the least to plan for: with both models and the search model running, the engines used 5.4 GB on our test machine.

<p align="center"><img src="shared/screenshots/web_models.png" alt="The Models page of Settings, with a model in use and others to download" width="820"><br><sub>Settings > Models. You can also search Hugging Face and choose another model.</sub></p>

### 3. Ask something

Type a question and press Enter. Then try the three things that make Nafs-Aql different:

1. **Ask something that can be checked.** Press *Add a check*, type `391` as the expected answer, and ask *What is 17 times 23?* The answer carries the label **Checked**.
2. **Ask something hard.** Choose *Thorough*, and read how it reasoned. On four cores this takes a minute or two.
3. **Ask a web page.** Open **Knowledge**, make a pack, paste an address, and ask about it with numbered sources.

<p align="center"><img src="shared/screenshots/chat.png" alt="A conversation with an answer marked Checked" width="820"><br><sub>An answer, its label, and how it was made.</sub></p>

## Chatting

- **Ask anything.** Press Enter to send and Shift+Enter for a new line. Press `?` on any page for keyboard shortcuts.
- **Mode** (under the message box):
  - *Auto* answers quickly, and thinks it through when the question needs it.
  - *Quick* always answers at once.
  - *Thorough* always thinks first. It is slower: a minute or two on this computer.
- **Add a check:** give the expected answer, Python tests or a JSON format, and the reply is checked against it exactly. An answer that passes is marked *Checked*. A JSON format that is not valid yet is said beside the field as you type.
- **Attach a file** to a question with the paperclip, by dropping it on the conversation, or by pasting it: PDF, Word, PowerPoint, Excel, CSV, LaTeX, web pages, Markdown and text. Its text is read on this computer and goes beside your question. One question carries about 8,000 characters of attached text; a longer file is cut and the page says so. To ask about the whole of a long document, add it to a knowledge base.
- **Change your mind.** Point at a message of yours and press the pencil to edit it and send it again: what followed it is replaced. **Regenerate** under an answer writes that answer again in its place.
- **Save an answer or a chat as a file.** *Save as…* under an answer, or *Save chat as a file…* in the chat's menu (the three dots), offers Markdown, Word, PDF, PowerPoint, a web page, LaTeX, plain text, and Excel or CSV when there is a table. The file is made on this computer. The chat's menu also renames the chat.
- **Settings** (the gear at the bottom left, or the sliders icon on a phone). Every setting says what it does and how it is when untouched; *Put back* returns one to that, *Put everything back* returns all of them, and the box at the top finds a setting by a word. They are kept in this browser.
  - *How Auto should answer* is a starting point: *Quicker*, *Balanced* (how this service is set up) or *More careful*.
  - *Balance between speed and care* decides how readily Auto takes the thorough path. Leave *As this service is set up* ticked unless you want your own.
  - *Thinking time* sets how long a thorough answer may think; *Automatic* uses the measured setting for the topic.
  - *Show the thinking* displays the thorough model's reasoning while it writes.
  - *Reuse earlier checked answers* lets checked answers to similar questions inform the reply; they are shown as sources.
  - *Appearance* switches between light, dark and the computer's own setting.
  - *Access key* is needed only when your administrator has set one up.

## Reading an answer

- **Badges** show how the answer was made and how far to trust it:
  - *Quick* or *Thorough*, and how long it took.
  - *Checked*: an exact check passed (tests, the expected answer, or the required format).
  - *Cross-checked*: independent attempts agree, or a review found it sound. A good sign, not a proof.
  - *Not sure*: no answer passed the checks in the time allowed; a note explains why.
  - Open questions have no exact check, so they carry no check badge.
- **Why?** explains in one sentence why the answer took the path it did.
- **Next** suggests a follow-up: *Think harder* (or *Quick answer*), *Explain step by step*, or *Check this answer*.
- **👍 / 👎** records your rating. Ratings help reviewers; they never change the answers directly.

## Finding your way

Press **Ctrl/Cmd + K** on any page to jump to a page or do something (new chat, settings, light or dark, Advanced mode). Type to narrow the list, **Enter** to choose, **Esc** to close. A new chat is **Ctrl/Cmd + Shift + O**. When you scroll up in a long chat, a **Latest** button brings you back to the newest message.

**Esc** closes whatever is open on top: a dialog, a menu, a picture opened larger. With nothing open, it stops the answer being written. A dialog also closes when you click the dimmed page behind it; if you had typed something in it, you are asked first.

**When the service cannot be reached**, a bar under the top of the page says so. The page keeps trying and reconnects by itself, and what you typed is kept. A question that could not be answered shows **Try again** beside the reason. If the bar says no model is ready, *Choose or download models* opens the place to get one.

## Tables, formulas, diagrams and code

<p align="center"><img src="shared/screenshots/rich_answer.png" alt="An answer with a table, a flowchart and formulas" width="820"><br><sub>Drawn from a fixed sample, to show every kind at once.</sub></p>

Answers are drawn the way you would read them.

- **A table** sorts by a column when you click its heading (again to reverse, a third time to put the rows back); numbers sort as numbers. Above it: *Copy table* (pastes into a spreadsheet), *Copy Markdown* and *Save CSV*.
- **A formula** such as $x^2$ is typeset; a displayed formula has *Copy LaTeX*.
- **A diagram** (flowchart, sequence, states or pie) and **a chart** have *Source*, *Save SVG*, *Save PNG* and *Expand*. Expanded, a diagram zooms with + and − (or Ctrl/Cmd and the wheel) and closes with Esc. A chart also shows its data as a table and saves it as CSV.
- **Code** has *copy*, *wrap* for long lines and *save* (a file with the right ending); from six lines its lines are numbered, and long code folds with **Show all lines**.
- **A footnote** such as `[^1]` becomes a small number, with the notes listed under the answer. While an answer is still being written, a half-finished formula or diagram shows as plain text and turns into the picture when it is complete.

In **Knowledge**, the graph shows what your documents name: bigger circles are mentioned more, a colour is a group. Point at a circle to light up what it connects to, click it to read the sentences that say so, double-click to open what is around it, drag to move it, scroll to zoom, and use the arrows button for full screen.

## Comparing answers

Turn on *Show Insights pages and technical details* in **Settings** (the *Advanced* section) to add:

- *Compare* mode: a quick and a thorough answer side by side; pick the better one. Your choices help decide when thinking longer is worth the wait.
- *Details* on every answer: how it was routed, what each check found, and where the time went.
- The **Insights** pages (see below).

## Rooms

<p align="center"><img src="shared/screenshots/rooms.png" alt="A room with three people and the assistant" width="820"><br><sub>Several people, one assistant, in turns.</sub></p>

A room is a shared chat. Everyone connected sees each question and the assistant's answer as it is written, and the transcript is kept until the room is deleted. Open **Rooms** in the left bar.

- **Create** a room with *New room*. Names are unique without regard to case; spaces are tidied and the name is cut to 80 characters.
- **Join** by clicking a room, or from a link: *Link* in the room's header copies an address of the form `…/#/rooms/<id>`. The page reopens the last room you were in.
- **Your name** (bottom left) is shown to everyone. If someone in the room already uses it, you appear as *Name 2*, and a note tells you so. *Assistant* and *System* are reserved.
- **Ask** with Enter (Shift+Enter for a new line). *Auto*, *Quick* and *Thorough* work as in Chat. The assistant answers one question at a time; up to three more wait, and the header says whose question is being answered. A message may hold 8,000 characters; a counter appears near the limit and a longer message is refused, not cut. *Regenerate* and *Think harder* under an answer ask the same question again as a new question in the room.
- **See who is here**: avatars in the header, the sidebar's *n online*, a dot for new activity since you last looked, and "… is typing". Date separators and join and leave notes mark the flow. Long histories show the latest 60 messages with *Show earlier*.
- **Rename** with the pencil beside the title. Everyone in the room sees the new name at once.
- **Export** downloads a Markdown transcript or the full JSON records.
- **Delete** removes the room *for everyone* and cannot be undone: the room, its messages, and the saved decisions, feedback and retrieval-memory entries made from it. The dialog says how many questions and people are affected. Others in the room are told and disconnected; an answer being written is stopped.
- **If the connection drops** (a restart, a laptop that slept) the header shows *Reconnecting…* with a countdown and *Retry now*; your draft stays in the box. When the connection returns the transcript is rebuilt from the server, so nothing is missing or doubled. A room that was deleted meanwhile is reported as such.
- **On a phone** the room list moves into a drawer behind the *Rooms* button, and the header actions become icons.

Rooms are not removed by the 90-day retention purge: they stay until someone deletes them. There are no accounts, so anyone who can reach the service can read, rename or delete any room; run it with access keys (see the operator runbook) when that is not acceptable.

## Your documents

Open **Knowledge** in the left bar to give the assistant documents of your own. Everything stays on this machine.

- **A knowledge pack** is a set of sources you can ask about. Create one with *New pack*. Each source in it, a web page, a site, a book or a file, is a **knowledge unit** you can ask, study, update or delete on its own.
- **Add a web page** by pasting its address. The assistant reads the page and shows what it found: what kind of page it is, its outline, the facts in its side table, and which further pages it proposes to read. Choose *This page only*, *Pages it links to*, *Pages under this address* (a book or a manual, in reading order) or *The whole site*, and how many pages at most. The proposal from the rules appears in about a second; with *Let the quick model help* it takes longer, up to half a minute on a busy computer. Only text is taken: menus, adverts and footers are left out, tables stay tables. A site's own rules for robots are followed, and addresses inside your own network are refused. A page that shows its text only through scripts cannot be read; save it as a PDF and upload that.

<p align="center"><img src="shared/screenshots/pack_preview.png" alt="A web page looked at before it is added" width="820"><br><sub>Look first: what the page is, its outline, and what to take.</sub></p>

- **Say what belongs in a pack** with *What belongs here*: what it is about and how close a page must be to that, words a page must have or must not have, the fewest words, and the language. Pages that do not fit are left out, and the list of skipped pages says why.
- **Keep it up to date.** *Check for changes* asks each page again; passages that did not change keep their meaning index, so only new text costs time. Or choose *Every day*, *Every week* or *Every month*; a check missed while the computer was off is made once when it is on again. A page that disappeared from its site is kept and marked. A page you remove does not come back.
- **Study a source** to learn from it: its key terms, its outline, its facts, and questions written from its passages, each with the passage that holds the answer.

<p align="center"><img src="shared/screenshots/pack_study.png" alt="Key terms, an outline and questions from a source" width="820"><br><sub>Study a source: every answer quotes the text word for word.</sub></p>

- **Facts that disagree** between two sources of a pack (two dates for one event, for example) are listed with both pages, so you can judge.
- **Ask one source** with *Ask about this source*, or choose sources beside the pack in Chat. The answer then uses only those, and its numbers open the web page or the passage.
- **Add files** by dropping them anywhere on the page or choosing them: PDF, Word, PowerPoint, Excel, CSV, LaTeX, web pages, Markdown and text, up to 50 MB each. A spreadsheet becomes one table per sheet under the sheet's name, with the column headings repeated so a passage from the middle of a long sheet still says what its columns are; a formula is read as its last value. A scanned PDF or a picture cannot be read. Each file gets its own row with its stage, a *Cancel*, and, if it is refused, the reason and a *Try again*. A document is *Ready* within seconds and searchable by its words at once; its meaning index follows in the background (the row says *Words only* until then), and a bigger upload never holds a smaller one up. PDFs are read by their layout: columns in reading order, section titles as headings, tables as rows, running headers and page numbers left out. A scanned PDF with no text layer cannot be read. Each passage is also searched sentence by sentence; a document stored before this version gets both the new reading and the sentence search when it is read again (the circular arrow under *Passages*).
- **Search** the pack by *Meaning and words* (the default), *Meaning* alone, or *Words* alone. Results appear as you type. Each hit shows its document, heading and page, with your words highlighted; click it to open the passage where it sits in the document, or *Ask about this* to start a chat on it. Search runs in memory, so it stays fast while the machine is busy.
- **Passages** opens a document's passages, each with the heading it sits under; the circular arrow reads a document again (after a parser or chunking change; passages that did not change keep their meaning index), and the cross removes it with its passages.
- **The knowledge graph** card shows a map of your documents as soon as they are read: the names, acronyms and identifiers they share, linked when passages mention both (drawn from the text, no waiting). Scroll to zoom, drag to move, click a legend entry to show one group or a kind (person, method, system) to show one kind. *Fit* brings everything into view; with the keyboard, the arrow keys move the view, + and − zoom and 0 fits. *Save SVG* and *Save PNG* keep the picture. For relations with the sentence that states each, build the full graph with *Build the graph* (it reads every passage with the quick model, so it takes about a minute per passage on a 4-core CPU and runs in the background). Pick a thing to see its relations, each with the sentence that states it; a relation is kept only when that sentence (or the sentence around it) really names both things in the passage, and the panel says how each fact was checked. *Kinds of things* sets what the graph is read under: the kinds of things your documents talk about and, if you like, the kinds of relations between them (for example *supplier ships product*), from one of four templates or your own; the pack keeps its own kinds, and relations of a declared kind are checked for direction. *Held back (n)* lists what the model proposed and the checks did not accept, each with the reason. Tables whose header names a kind are read row by row without the model. *Export* saves the graph as JSON, Turtle, JSON-LD, GraphML, Mermaid or Neo4j CSV. The same is available through the API (`PUT /v1/kb/{kb}/ontology`, `/graph/held`, `/graph/export`).

<p align="center"><img src="shared/screenshots/knowledge_graph.png" alt="The map of a pack" width="820"><br><sub>The map of a pack. Pick a thing to read the sentences that connect it.</sub></p>

- **Ask about a pack** from Chat: pick it in the box under the composer, then choose *Passages* (the answer cites numbered passages), *Passages and graph* (relations are shown above the passages, and a question that needs two steps follows the chain), or *Choose for me*. Every answer says which searches ran and why any was skipped, and lists the passages it used, so a claim can be checked against its source: click a number such as [2] in the answer to read that passage. If nothing in the pack matches the question well, the answer says *No strong match*. You can leave the Chat page while an answer is being written; it keeps going and is there when you return.

<p align="center"><img src="shared/screenshots/knowledge_chat.png" alt="An answer with numbered sources" width="820"><br><sub>Click a number to read the passage it came from.</sub></p>

- **Is the answer in the documents?** Under an answer from documents you see either *Every sentence of this answer is in the passages* or how many are not, with those sentences listed. The comparison is by words and numbers, with no model: it catches a number or a claim the passages do not contain; it does not prove an answer right.
- **Follow-up questions** such as "And how fast is it?" are searched together with your previous question, and the answer says so.
- **Typing slips** in a question ("converetr") are matched to the nearest word your documents contain.
- **Memory** modes (experimental, *Advanced* only) use a module trained on the pack's documents; they appear once a module has been trained and activated from the *Memory* card. A module that gives the same memory whatever is asked is recognised and not used; the answer then comes from passages and says why.


## Code

<p align="center"><img src="shared/screenshots/code.png" alt="The Code page with a finished run" width="820"><br><sub>A function, its tests, and every step that was tried.</sub></p>

**Code** in the left bar has a small program written and checked for you. Say what the function should do and give the tests it must pass, one Python `assert` per line. The program is written to `solution.py`, run against your tests in a sandbox that has no network access, and tried again from what failed until the tests pass or the attempts are used up.

- Each step appears as it ends: who wrote it (the quick model first, the careful model after), what it did, whether the tests passed, and what came back. **Stop** ends the run after the step in progress.
- At the end you get the program, with *copy* and *save*, and what changed from any starting code you gave. A run that did not pass shows the best version and how many of the tests it passes.
- *Earlier runs* keeps the runs on this computer; *Use these again* puts a run's task and tests back in the form.
- It is for one function or a small file. One run is served at a time.

## Speed

<p align="center"><img src="shared/screenshots/speed.png" alt="The Speed page" width="820"><br><sub>What was found on this computer, calibration, and saved conversations.</sub></p>

**Settings → Speed.** *Get the careful model ready while you read*: after each answer, while you read, the careful
(reasoning) model reads the conversation, so if your next question needs it, it starts in a couple of seconds instead of
half a minute; anything you send stops it at once. The model that just answered reads the conversation too, so your
next question to the same model starts in under a second instead of several. *Between messages* is the default; *also while drafting* makes every
quick answer slower on this kind of computer and is off unless you choose it. *Keep the start of a conversation the
same* puts the sources and notes for a question next to the question, so both models can reuse what they read; it is on
by default and changed no answers in testing.

**This computer** shows which processor was found and can *calibrate* the engine: it tries a few settings in turns, shows
the speed before and after, and keeps a change only when it is faster. *Guess ahead* reuses wording that is already in the
conversation, which makes code edits and extraction faster without changing the reply; it pauses itself when it does not
help. Saved conversations let a chat continue quickly after a restart; the same page shows their size and clears them.
Private chats and rooms are never saved, and deleting a chat deletes its saved copy.

## Decide

Sometimes you want a number, not a paragraph. **Decide** reads a text once and answers up to 64 questions about it with probabilities. Nothing is written by the model.

<p align="center"><img src="shared/screenshots/decide.png" alt="The Decide page with questions and probability bars" width="820"><br><sub>Three kinds of question about one text.</sub></p>

1. Open **Decide** and paste the text: a letter, a ticket, a paragraph.
2. Add questions. *Yes or no*: "Does the writer ask for a refund?" *Choice*: "Which department?", with 2 to 26 options. *Score*: 2 to 26 levels, for example from calm to angry.
3. Read the bars. A probability near the middle means: let a person look.

The probabilities were calibrated on 128 questions. The quick model was right on 92.2 % of them and the careful model on 98.4 %. Your own texts may differ, so try twenty of them before you rely on it. Text in the input can try to steer the answer; do not let a decision act without a person where that matters.

## Files

<p align="center"><img src="shared/screenshots/files.png" alt="A document overview on the Files page" width="820"><br><sub>Every document, memory and chat has an address and a summary.</sub></p>

**Files** shows everything the assistant knows in one tree, each item with a one-line summary: your knowledge packs and
their documents and passages, your memory, your skills and the chats you saved as files. Every item has an address
such as `nafs://memory/preferences/answer-language`.

- **Summary, Overview, Full**: an item opens at its overview (for a document: its first paragraph, its sections, its
  tables and figures and its key terms); *Summary* is one line, *Full* is the whole text.
- **Search here** searches only the folder you are in (a knowledge pack, one document, your memory); *Everywhere* lets
  the assistant choose where to look.
- **Memory** holds files you can read, edit, add (*New*) and delete: who you are, how you like things done, people and
  things in your life, events, and notes. Your profile and preferences are used in every chat. *Recent changes* lists
  every change and why, and *Undo* puts a file back.
- **Sessions → Save as file** writes a chat out in full and keeps what you said about yourself ("call me …", "I prefer
  …", "my manager is …", "remember that …") as memory files.
- **Skills** are instructions for tasks, written in Markdown; the assistant finds one by its description.
- A knowledge pack can be **compiled** into a wiki, a map of its terms or one report, downloaded as Markdown.

## What it remembers

<p align="center"><img src="shared/screenshots/files_memory.png" alt="Memory files and their change log" width="820"><br><sub>Each memory is a file you can read, edit and undo.</sub></p>

The assistant keeps a short note of each finished turn of your saved chats, so that something you told it in one chat can be found in another. Nothing is sent anywhere; the notes are in the same local database as your chats.

- **When it looks.** Only when your question is about you or points back: it says *my*, *we*, *last time*, *you said*, *remember*. A general question ("what is a B-tree?") is answered without the notes, so it is not slowed down by them. When a knowledge base is selected, the documents answer and the notes are left out.
- **Keep something on purpose.** Start a message with *Remember that …* ("Remember that the staging server is on port 8443"). Such a note is never removed by the size limit.
- **See and delete.** *Settings → Memory → Show what is remembered* lists every note with a *Forget* button, *Merge repeated notes*, and *Forget everything* (your chats themselves are kept). Deleting a chat deletes its notes.
- **What is never remembered.** Private chats, rooms (what is said there is shared by its members) and the Lab.
- When an answer used notes it says so under the answer (*Used 2 notes from earlier conversations*) and shows them.

Turn the whole feature off with `[recall] enabled = false` in the configuration.

### Your own rules for using the memory

Once six notes are remembered, the assistant writes a small set of rules for you, from your own words, the next time it is idle (in milliseconds; no model). With them:

- **It looks when your words bear on the request,** even without *my*: someone who said "I'm vegetarian" gets that remembered for "any ideas for dinner tonight?", and someone who said "I'm allergic to peanuts" for "recommend a snack for the road".
- **It leaves the memory alone for a plain task** ("explain how my laptop battery works"), so the answer is not slowed down or steered by unrelated notes.
- **It keeps up with you.** "I live in Bandung now" replaces "I live in Jakarta"; "I've stopped drinking coffee" replaces "I love coffee"; "please forget what I said about …" keeps those notes out.
- **See, try and delete.** *Settings → Memory* shows *How your memory is used*: what it took from what you said (likes, limits, facts), when earlier chats are read, how many kinds of note are left out. Type a question to see what the rules would read for it, beside what the one-rule-for-everyone memory would read. *Write my rules again now* and *Delete my rules* are there too. Forgetting any note, or a chat, deletes the rules; they are written again from what is left.
- An answer that used the rules says so under it (*Your memory was read for this question*, or *Your memory was not needed for this question*), with the short reminder it was given.

The rules only ever quote what you said: a rule whose words are not in your own history is refused. Turn them off with `[persona] enabled = false`; the memory then works as described above. `[persona] constructor = "model"` lets the reasoning model improve the rules while the machine is idle (minutes per build; checked the same way before use).

## From the terminal and from other tools

**Terminal.** `nafs` is the same chat from the keyboard, and `nafs ask "What is 17 * 23?"` prints one answer, for scripts. Build it with `cargo build --release -p nafs-tui` in `rust/`. [Terminal guide](operations/tui.md)

**Other AI tools.** `nafs-mcp` lets an MCP client ask Nafs-Aql, search your packs and run its exact checks. With Claude Code: `claude mcp add nafs-aql -- /path/to/nafs-mcp --stdio`. It is read-only unless you start it with `--allow-write`. [MCP guide](operations/mcp.md)

**Your own program.** Every feature is an HTTP call on `127.0.0.1:8080`. [API reference](api/api_reference.md)

## When something is wrong

| What you see | What to do |
|---|---|
| *No model is ready* | Press *Choose or download models*. After a download, quit and open the app again |
| A bar says the service cannot be reached | The app reconnects by itself. From source, run `make up`; `scripts/gateway.sh logs` shows why it stopped |
| Thorough answers take many minutes | Close other heavy programs, then **Settings > Speed > Calibrate**. Lower *Thinking time* if you need answers sooner |
| *No strong match* on a question you know is covered | Use the words of the document. A question worded differently often misses its passage; this is a known limit |
| A web page adds no text | It shows its text only through scripts. Save it as a PDF and add that |
| A PDF is refused or empty | It is a scan. Nafs-Aql cannot read pictures |
| **Code** or code checks fail on Ubuntu 24.04 | The sandbox needs unprivileged user namespaces, which Ubuntu turns off. [How to allow them](serving_and_operations.md), under *Platform notes* |
| An answer is *Not sure* | Nothing passed its check in time. Give it more thinking time, or ask for one step at a time |
| The app on Windows finds nothing to talk to | Set the address of your gateway in **Settings > Connection** |

## Privacy

Chats may be used to improve answers, after personal details are removed and a person has reviewed them. To keep a chat out, open the chat's menu (the three dots above it) and choose **Don't use to improve answers**. Chats are kept for 90 days by default.

## The name

Nafs-Aql joins two classical terms, *nafs* (the impulse that acts first) and *ʿaql* (the reason that restrains and corrects it), as a naming analogy for a quick answer and a considered one. Nothing in how the assistant works depends on the analogy. Click the logo for the same note in the app.

## Insights (Advanced mode)

The Insights pages are for the people who run and study Nafs-Aql. On a phone they sit behind *More*.

- **Quality**: how Auto decides when to think longer, how trustworthy each check is, reliability by topic, what people prefer in Compare, whether quality is changing, warnings and spot checks.
- **Learning**: which checked answers the quick model can learn from, the review queue, the models in use, and the operator steps to train and replace a model.
- **Experiments:** ready-made experiments (routing, speed against care, independence, thinking time, the full service, strong code tests, early stopping). *Which strategy wins?* shows the best strategy per topic at each speed weight, pooled over every experiment. *Release readiness* tracks the release milestones. Reports download as Markdown and CSV.
- **Speed:** load tests, the standard load test with 1, 2 and 4 users, and *Where the time goes*: the share of time per step of recent answers, with how fast the models read and write and how much of each question they could reuse.
- **Status:** whether both models are ready, the settings in force, a reliability summary, and *Try a check* for running the exact checks on any answer. Four model servers can be switched here: Smiley Core (the default, ParagonCorp's Rust engine, started by `make up`), Peregrine (RantAI's Rust engine, `make up-peregrine`; faster with several people at once and for indexing), llama.cpp (`make up-llama`) and vLLM. *Which engine runs each model* puts the quick and the thorough model on different engines, and *Speed → Compare engines* measures them on the same questions; the switch warms the new servers before it takes effect, and answers already being written finish on the old one.

## For developers

- **Math and code harness:** `GET /v1/harness` says what this server offers.
  - *Formal proofs.* Send `verification.lean = {"statement": "<a .lean file whose theorem is proved by sorry>"}` with a chat request; the answer is **verified** only if Lean accepts a proof that keeps the statement byte for byte, with no `sorry`, no axioms beyond Lean's three standard ones, and no commands that run code. The server needs a Lean toolchain (`verifiers.lean`); otherwise the request is refused rather than answered unverified.
  - *Repairs.* When System 2's answer fails its tests, the next attempt repairs the candidate that passed the most tests (`repair_policy = "best"`), and is shown what earlier repairs of it already tried. Set `"patch_repair": true` on a code request to let System 2 answer a repair with a small patch instead of the whole program (experimental; off by default).
  - *Code agent.* `POST /v1/harness/code` with `{"task": ..., "files": {"solution.py": ...}, "verification": {"tests": [...]}}` lets the models run their own code in the sandbox and edit it until the hidden tests pass (at most `max_steps` model calls). The first step goes to System 1 as four candidates in one request, each checked by the tests; System 2 takes over only when none passes (`"cascade": false` turns that off). The reply lists every step and returns the passing files, or the best ones it found, labelled *unverified*.
  - *Parallel work on the four cores (Phase 13).* Nothing to switch on: when a checkable task's first answer fails its exact check, Nafs-Aql tries four more quick answers at once (each checked as it finishes) before it asks the thorough model, which saves an escalation of several minutes in about one failed draft in six. For power users, a request can set `rescue` (0 to 4 quick extra tries), `parallel` (candidates the thorough model tries at once; 1 by default because it did not pay on this machine), `repair_rounds` and `hedge_after_failure`; `GET /v1/harness` shows the server's settings.

