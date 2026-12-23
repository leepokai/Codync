---
description: Read before you add, split, move or lengthen a page in docs/, or when repo-lint's docs-pages or docs-links fails.
---
# Writing docs

An agent pays for every line it opens, so a page is read only by someone who needs it. `tools/repo-lint.mjs` checks what a tool can: `docs-pages` and `docs-links`.

## The shape

1. **A description first.** Every page opens with frontmatter whose `description:` says when to read it: "Read when …", "Read before …", on one line of 50 tokens at most. Name the task or the symptom, not the topic: "Read when a spec passes here and fails on CI", not "About flaky specs".
2. **1,000 tokens at most**, frontmatter included. The lint estimates: four characters are a token, a Chinese, Japanese or Korean one is a token by itself.
3. **A bigger subject is an overview and a folder.** `guides/x.md` says what it is, the few facts everyone needs, and has a table of "when you …, read …". Its detail pages are `guides/x/<topic>.md`. The overview keeps its path when a page is split, so links to it go on working.
4. **A detail page stands alone.** It is about one question, and names what it relies on with a link instead of "see above".
5. **Every page is in the table above it**: a detail page in its overview, an overview in its area's `README.md`.

**The index is the descriptions.** Nothing is generated: `git grep '^description:' -- docs/guides` lists an area, and [docs/README.md](../README.md) leads to each area's `README.md`.

## Adding to a page from before the rule

`tools/docs-long-pages.txt` lists the pages that broke the rule when it came in. The list only gets shorter.

- **A listed page may not grow** by more than 40 tokens over the whole pull request: room for a link or a corrected word. What you add goes on a new page in its folder (`features/work/<topic>.md`), linked from the listed page. Its new description doesn't count.
- Tables where another rule asks for a row may grow: `reference/analytics-events.md`, `compatibility.md`, `secrets.md` and `upstream-agents/`.
- When a listed page complies, take its line out of the list; when it moves, change the line.

## Splitting a page

Move the text, don't rewrite it. Cut only what is stale or said elsewhere, and list each cut and its reason in the pull request. Point every link, code comment, workflow and lint message at the new page: `docs-links` names those whose page or heading is gone. Say it to the agents whose open branches change the page.

## What to write

- Implemented behavior in the present tense. Label proposals and unverified deployment steps.
- One explanation per topic, linked from the others. Link to source for schemas and APIs instead of copying them.
- Lowercase kebab-case file names, relative links. A source path in backticks is relative to the repository root.
- What was verified and what wasn't. An old test report or audit is not a current pass.
- No private prompts or chat excerpts ([lint rules](clean-code.md#lint-rules)).
- Figures go in `docs/images/`, generated pictures and logs in `build/`; `docs/screenshots/` is frozen.

A plan is marked Built as its parts land, and moves to `features/` when it is finished.
