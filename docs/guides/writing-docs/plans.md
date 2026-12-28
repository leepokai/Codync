---
description: Read before you write, change, finish or drop a plan in docs/plans/, or when repo-lint's docs-plans fails.
---
# Writing plans

A plan says what is wanted, what was decided and why, and how far it is. Every plan has the same frontmatter and opens with the same five sections, so that a reader finds the same answer in the same place. `docs/plans/` holds only plans with work left; `docs-plans` in `tools/repo-lint.mjs` checks what this page asks where it says so.

## Start one

```sh
node tools/docs-plans.mjs --new voice-notes "Voice notes in groups"
```

It writes the page `voice-notes.md` in `docs/plans/` from the template and puts it in the [list](../../plans/README.md). Pick a name no page of `docs/archive/` has: `--new` doesn't look there, and `--archive` would stop at it later. Filled in, a plan looks like this:

```md
---
description: Read before you build voice notes in groups, or change who may play one.
status: building
updated: 2026-12-28
---

# Voice notes in groups

## Goal

A member can send a voice note to a group, and every bot in it gets the words. Done when a note sent from each client is answered by a bot that only read its transcript.

## Decided

- 2026-12-20: The host transcribes, never a client. Why: three clients would each need a speech engine, and their words would differ.
- 2026-12-22: A note is kept for 30 days. Why: it is the time a file in a chat is kept.

## Parts

| Part | State | Pull request |
|---|---|---|
| The host takes a note and transcribes it | built | #1201 |
| Recording in the four clients | building | |
| Playing a note from another computer | open | |

## Open decisions

- Whether a note without words is refused. Recommended: no, because the sound itself can be the message.

## Not doing

- Editing a note's transcript: the sound stays the original, and a wrong word can be answered in the group.
```

## The frontmatter

- `description`: when to read the page, as on [every page](../writing-docs.md#the-shape).
- `status`: how far the whole plan is. It also decides the folder, and the lint fails a page in the wrong one.

  | Status | Means | Folder |
  |---|---|---|
  | `proposed` | The maintainer hasn't said yes. Nothing is built | `docs/plans/` |
  | `approved` | Said yes to. Nothing is built | `docs/plans/` |
  | `building` | A part is building or built, and one is left | `docs/plans/` |
  | `built` | Every part is built, or dropped with the rest built | `docs/archive/` |
  | `dropped` | Won't be built, or was built and taken out again | `docs/archive/` |

- `updated`: the day what the plan says last changed. The lint asks for it when the five sections say something else; a moved link needs none.

## The five sections

In this order, before anything else but the contents. One with nothing to say holds `None.`

1. **Goal**: what gets better for whom, and how anyone can tell it is reached.
2. **Decided**: one list item a decision, `- YYYY-MM-DD: <what>. Why: <reason>.`, or `None yet.` A decision stays when it is replaced: say so in it, and add the new one. With no record of the day write `Undated: `, with none of the reason `Why: not recorded.`: never guess either.
3. **Parts**: a table with the columns *Part*, *State* and *Pull request*. A state is `open`, `building`, `built` or `dropped`. Each part can [merge alone](../after-code-change/splitting.md). A built one names its pull request, its commit, or `not recorded`.
4. **Open decisions**: a question only the maintainer can answer, with the recommended answer and its reason.
5. **Not doing**: what a reader could expect here and won't get, and why.

**The design itself stands below them**, in sections of any name, or on detail pages in `plans/<name>/` when it is long, belongs to one part or is research. The [size limits](../writing-docs.md#the-shape) hold. A detail page has a `description` but no `status`: the plan above it says that once.

## While it is built

The change that builds a part sets its state to `built` with the pull request's number, writes how it works on the feature's page in `docs/features/`, and sets `updated`. A decision made on the way goes into *Decided* in the same change. After any change to a plan's title, description, status or date, `node tools/docs-plans.mjs --index` writes the list again; the lint says when it is behind.

## Finish or drop one

The change that builds the last part, or takes the decision to drop the rest, also moves the plan:

1. How it works now stands in `docs/features/` (or the architecture, guide or reference page it belongs on). Nothing in the archive is current, so what only the plan said about today's behavior moves there first.
2. `node tools/docs-plans.mjs --archive voice-notes built` (or `dropped`) moves the page with its detail pages to `docs/archive/`, sets its status and date, and points every inline link and `docs/plans/…` mention at the new place. A reference-style link with a relative path (`[x]: ../plans/voice-notes.md`) stays as it was, and `docs-links` doesn't read those either: write links inline.
3. Open the page with one line under its title: `**Now:** ` and a link to the page of step 1, or `**Dropped:** ` with when and why. Then `node tools/docs-plans.mjs --index`.
4. Point code comments at the page of step 1 instead: a comment explains today's code.

An archived plan keeps its decisions and their reasons, and isn't brought up to date afterwards. Audits and logs of one day stand in the archive too, without a status, their date at the end of the file's name.

## What the lint can't see

Whether a status is true, a decision is missing, a reason is a good one, or the page behind `**Now:**` says what stands today. Check a status against the code and the merged pull requests, not against the plan's own words.

Nor every forgotten `updated`: it compares the date with the day of the commit your branch started from, so a plan dated that day or later can change on a later day unnoticed. That day is read in the commit's own time zone: where the date is still a day behind it, the lint can ask for a new date on a plan that already has today's, and the commit's day settles it.
