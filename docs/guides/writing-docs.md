---
description: Read before you add, split, move or lengthen a page in docs/, or when repo-lint's docs-pages or docs-links fails.
---
# Writing docs

Put [progressive disclosure](../README.md#progressive-disclosure) first. Lead with the answer or decision. Keep steps readers use together on one page. Link to a specific section for a special case, naming the condition that makes it relevant. For example, [when a page already exceeds the limits](#adding-to-a-page-that-is-over-the-limits), check where new material belongs.

The sizes are the ones Anthropic publishes for Claude. `tools/repo-lint.mjs` checks what a tool can: `docs-pages` and `docs-links`, `docs-plans` for a [plan](writing-docs/plans.md), and `manual-map` for a page in `features/`.

## The shape

1. **A description first.** Every page opens with frontmatter whose `description:` says when to read it: "Read when …", "Read before …", on one line of 100 tokens at most. Name the task or the symptom, not the topic: "Read when a spec passes here and fails on CI", not "About flaky specs".
2. **Under 5,000 tokens and 500 lines**, frontmatter included. The lint estimates: four characters are a token, a Chinese, Japanese or Korean one is a token by itself.
3. **A limit is not a target.** Short is fine. Split a page when it holds subjects that are read apart or is about to pass a limit, never to make it smaller, and never pad one.
4. **A bigger subject is an overview and one level of detail pages.** `guides/x.md` says what it is and what everyone needs, and links every detail page, `guides/x/<topic>.md`, with when to read it. A detail page has no pages below it. The overview keeps its path when a page is split, so links to it go on working.
5. **Over 100 lines, a page opens with its contents**, so that a reader who takes only the first lines sees all it holds. `node tools/docs-pages.mjs --contents <page>` writes them, and again after you add a section.
6. **A page stands alone.** It names what it relies on with a link instead of "see above".
7. **Every page is linked from the one above it**: a detail page from its overview, an overview from its area's `README.md`.
8. **A new page in `features/` stands in the user manual's tables**, in the *Docs* of the manual page that tells users the same or with the reason none does ([pages and their sources](user-docs.md#pages-and-their-sources)). A detail page goes by its overview.

**The index is the descriptions.** Only the lists of [plans](../plans/README.md) and of [archived plans](../archive/README.md) are generated: `git grep '^description:' -- docs/guides` lists an area, and [docs/README.md](../README.md) leads to each area's `README.md`.

### Where the numbers come from

- [Agent Skills, best practices](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/best-practices): the main file under 500 lines, references one level deep from it, contents at the top of a reference file over 100 lines.
- [Agent Skills, overview](https://platform.claude.com/docs/en/agents-and-tools/agent-skills/overview): the main file under 5,000 tokens, its name and description about 100.
- [Claude Code, memory](https://code.claude.com/docs/en/memory): a `CLAUDE.md` under 200 lines. Ours is `AGENTS.md`, with limits of its own.

Anthropic sets the size for the main file only. Holding detail pages to it too is our choice: it keeps any page cheap to open whole.

## Adding to a page that is over the limits

`tools/docs-long-pages.txt` lists the pages that were over the limits when these came in. The list only gets shorter.

- **A listed page may not grow** by more than 40 tokens over the whole pull request: room for a link or a corrected word. What you add goes on a detail page in its folder (`features/work/<topic>.md`), linked from the listed page. Its new description doesn't count.
- `reference/analytics-events.md` and `compatibility.md` may grow: another rule asks for a row there.
- Sizes are checked on the pages a change touches, so two pull requests that add up to too much turn nobody's check red: the next change to that page splits it.
- When a listed page complies, take its line out of the list; when it moves, change the line.

## Splitting a page

Move the text, don't rewrite it. Cut only what is stale or said elsewhere, and list each cut and its reason in the pull request. Point every link, code comment, workflow and lint message at the new page: `docs-links` names those whose page or heading is gone. Say it to the agents whose open branches change the page.

## What to write

- Implemented behavior in the present tense. Label proposals and unverified deployment steps.
- One explanation per topic, linked from the others. Link to source for schemas and APIs instead of copying them.
- Lowercase kebab-case file names, relative links. A source path in backticks is relative to the repository root.
- What was verified and what wasn't. An old test report or audit is not a current pass.
- No private prompts or chat excerpts ([lint rules](clean-code/lint-rules.md)).
- Figures go in `docs/images/`, generated pictures and logs in `build/`; `docs/screenshots/` is frozen.

## Plans

A plan in `docs/plans/` has a status and five fixed sections, and moves to the archive once it is built or dropped, when what stands is on its feature's page: [writing plans](writing-docs/plans.md).
