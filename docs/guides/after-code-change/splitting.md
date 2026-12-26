---
description: Read before you write a change that may pass 1,500 lines of code, when `pr-size` fails or a commit prints its note, or when you open, retarget or merge a chain of pull requests.
---

# Splitting a large change

**Decision (2026-12-26, the maintainer): a large change is built as several small pull requests, and a check enforces it.** Reviewers and the merge gate work on one pull request at a time: in one of 5,000 lines Claude, Codex and Greptile find less, a round of fixes takes longer, and one open question holds everything.

## Contents

- [The limit](#the-limit)
- [When you hear about it](#when-you-hear-about-it)
- [Cutting a change](#cutting-a-change)
- [Cutting a change that is already written](#cutting-a-change-that-is-already-written)
- [A chain of pull requests](#a-chain-of-pull-requests)
- [Until the last part is merged](#until-the-last-part-is-merged)
- [When it can't be split](#when-it-cant-be-split)

## The limit

**1,500 changed lines of code, added and deleted together** (`SIZE_LIMIT` in `tools/after-code-change/plan.mjs`, counted by its `sizeOf()`). Of the 459 pull requests of ours merged into `dev` from 2026-12-14 to 12-26, half changed at most 121 such lines and nine in ten at most 1,136; 35 (8%) were over the limit, the largest at 14,000.

| Not counted | Why |
| --- | --- |
| Tests (unit, e2e, Maestro flows, the tools' self-checks) wherever they are, and the helpers in a folder of tests | A limit that counts them would be met by leaving them out. Tests inside a Rust source file do count: only whole files are told apart |
| `docs/`, the user manual, other Markdown (but not Markdown a program is built from) | The same |
| Lock files, the Xcode project, language catalogs, fixtures, the site's built demo, SVGs | Written by a tool or a translator, not read line by line |
| A version bump | Not part of the change |

The number of files has no limit: a rename touches many and is quick to read.

## When you hear about it

1. **Before you write**: a change that could pass the limit is [cut first](#cutting-a-change), in its plan.
2. **While you write**: from 1,000 lines on, each commit prints how many lines the branch has. It never refuses the commit. Files git doesn't track yet count too, so a stray one makes the number too high.
3. **At the plan of `after-code-change`**: over the limit the workflow stops there, before anything is walked. `node tools/after-code-change/plan.mjs` prints the count (`size`) at any time.
4. **On the pull request**: `pr-size` in the *Repository lint* check fails, so the gate doesn't pass.

A release into `main`, `main` merged back into `dev` and Dependabot's pull requests aren't measured: they carry what was reviewed elsewhere. The check knows them by the branch's name (`release/…`, `dependabot/…`, or `back-merge` anywhere in it), so give no other branch such a name.

## Cutting a change

Each part works, is tested and can be merged by itself, and `dev` is whole after each one. Write the list of parts, in order, into the plan before the first line of code. Common cuts, in the order they usually go:

1. **What changes nothing for users**: a rename, a move, a refactor the feature needs. Large and mechanical goes alone.
2. **The groundwork**: the types, the storage and its migration, the host method, with their tests.
3. **The behavior** in the host, one case or one entry at a time.
4. **The clients**. A UI change lands in every client in the same change ([cross-platform UI](../../../AGENTS.md#cross-platform-ui-changes)), so cut by screen or by control, each in all clients, not by client. When even one screen in all clients is too much, the clients may be parts of their own that reach users in the same release: say so in each part, and keep it out of reach until the last one.
5. **Taking out what it replaces**.

"The first half of the files" is no part: it neither works nor can be tested. **Every part is built.** This is how [a multi-phase plan is built whole](../../../AGENTS.md#every-change), not a way to stop after part one: the task ends when the last part is merged.

## Cutting a change that is already written

Keep the branch as it is and take the parts out of it: from `origin/dev`, `git worktree add` a branch for the first part, bring over its files (`git checkout <big branch> -- <paths>`, `git checkout -p` for a file two parts share), make it build and pass its tests, and ship it. Then take `dev` into the big branch: what is left there is the next parts.

## A chain of pull requests

**Merge each part as soon as it is ready, then start the next from `dev`.** That is the usual way, and needs nothing special.

When you go on writing before a part is merged, the next part starts from that part's branch, and its pull request **opens into that branch** (`gh pr create --base <the part before>`). GitHub then shows only the part's own lines, and `pr-size` counts only those. Name the parts in each description ("Part 2 of 4, after #1701").

| | Opened into the part before | Once it points at `dev` |
| --- | --- | --- |
| Diff that reviewers and `pr-size` read | Its own lines | Its own lines, the part before being in `dev` |
| CI's fast checks | Run | Run again, against `dev` |
| Claude, Greptile, `Prove`, the screenshots | Don't run (they run into `dev`) | Run |
| The slow jobs (the final run) | Deferred | Run, at [the final gate](../pr-loops.md#the-outer-loop-final-gate) |
| `tools/pr-gate.py` | Never passes (`base_problem`) | The whole gate, nothing left out |

So a waiting part is a preview, and its reviews start when its turn comes. One part goes through `after-code-change` at a time:

1. The part before is merged. Its merge step points the next pull request at `dev` **before** it deletes the merged branch; by hand: `gh pr edit <n> --base dev`. In the other order GitHub closes the next pull request, and it opens again only once the deleted branch is pushed back (tried 2026-12-26).
2. In the next part's worktree: `git fetch origin dev`, `git merge origin/dev`.
3. Run `after-code-change`. Its push runs every check and reviewer against `dev`. The gate refuses a head whose checks started before the base changed, so this push can't be skipped: pointing a pull request at `dev` alone runs only the checks that read its title and description. When `dev` was merged in already and there is nothing to push, an empty commit (`git commit --allow-empty`) starts them.

A finding in an earlier part is fixed in that part, then merged into the later ones: never a fix in part 3 for a bug in part 1.

Nothing about security changes: these branches are in this repository, and a fork's pull request still gets no secret whatever it opens into.

## Until the last part is merged

`dev` can be released on any day, so a part must not leave something half-built in users' hands. In this order:

1. **Out of reach**: no button, command or prompt leads to it until the last part, which adds them. Its tests call it directly.
2. **Whole at every step**: the old way keeps working beside the new until the part that swaps them, which also deletes the old one.
3. **Holding the release**: only when neither works, such as a change of what crosses the wire that every part shares. Ask the maintainer first. The plan's page in `docs/plans/` then says which part starts the hold and which ends it, and no release is cut from `dev` between the two ([unified conversations](../../plans/unified-conversations.md#before-it-starts) does this). An urgent fix meanwhile goes out from `main`, on a release branch of its own.

## When it can't be split

Write a line of its own under *Notes* in the description:

```
Size: N/A: <why no part of it could merge alone>
```

A real one: "renames the wire type in the host and all clients, which only build together". Not one: "it is all one feature", "already written", "the tests need all of it". N/A, one word or the `<why>` as it stands counts as no reason. Saving the description runs the check again. The `after-code-change` workflow takes the same reason as `sizeReason` and writes the line.

The check reads that a reason is there, not that it is good: a reviewer who sees one of the excuses above says so.

The pull requests that were open and over the limit when the check arrived have this line, saying so. There is no list of them in the code, so the exception ends when they are merged or closed.
