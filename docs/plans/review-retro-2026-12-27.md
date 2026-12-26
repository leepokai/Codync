---
description: Read on 2026-12-27, for the checklist that decides what the review flow keeps, or when you ask why the flow is as it is.
---

# Review flow: retrospective on 2026-12-27

Written 2026-12-13. The review flow runs as it is for two weeks. On **2026-12-27**, go through the checklist below and
decide what to keep, change or add. The window is pull requests into `dev` merged from 2026-12-14 to 2026-12-27.

**The rules changed inside the window**: Claude has a P2 since 2026-12-22, since 2026-12-24 it no longer reviews each push,
and since 2026-12-25 only the opening ([the decisions](#decisions-and-why)). Count its reviews, findings, tokens and rounds
before and after 2026-12-24 apart.

## The flow under review

As it is on `dev` at 18a9080c5 (how it works: [after code change](../guides/after-code-change.md)):

1. **Simplify** ([step 1](../guides/after-code-change.md)): our own change at the standard or full tier goes through
   the built-in `/simplify`, which commits cleanups as `refactor: …`.
2. **Walk** the change end to end, then open the pull request into `dev`.
3. **Cloud reviewers** ([the reviewers](../guides/after-code-change/reviewers.md#the-reviewers)) all follow the root
   [`REVIEW.md`](../../REVIEW.md):
   - **Claude** (`.github/workflows/claude-review.yml`) finds only, with no verify step. The base branch's
     `tools/after-code-change/plan.mjs` decides the tier, and a light pull request gets no review. A probe call tries
     account FFA (Mythos), then PERSONAL and PERSONAL_SCHOOL (Fable; the third since 2026-12-17). When none is usable,
     the pull request gets "Claude did not review
     `<sha>`: no usable Claude token (…)". Findings carry P1, P2 (since 2026-12-22), pre_existing or nit, with at most 3 nits, and are posted
     with the badge the gate reads (P1, P2). The model job failing is red but holds no merge (`ADVISORY` in
     `tools/pr-gate.py`).
   - **Greptile** reads `REVIEW.md` through `.greptile/files.json` and has strictness 2.
   - **Codex** reads the `## Code Review Rules` section of `AGENTS.md`.
4. **Local reviewer** ([the local reviewer](../guides/after-code-change/reviewers.md#the-local-reviewer)) runs on someone else's
   pull request, with `localReview`, or by itself when the cloud Claude review skipped the head.
5. **Settle** the findings, two rounds at most. The settling agent checks each P0, P1 or unrated finding by running a
   test or a reproduction where it can, else replies `not reproduced: <why>`. It walks again if code changed, then
   docs, then merges once [the gate](../guides/clean-code/pull-requests.md#into-dev-through-a-pull-request) passes.

## Decisions and why

| Decision | Why |
|---|---|
| The cloud Claude review only finds; P1s are verified on the settling agent's computer | The local side can run a test for each finding; a cloud verifier can only read code |
| Severity on every finding, and at most 3 nits | Nits had been costing a reply each, and a finding with no badge counted as P1 at the gate |
| No Claude review for a light change | Saves usage on small diffs. Codex and Greptile still review them |
| One `REVIEW.md` for all three reviewers | One place to change what counts as P1. Claude reads the base branch's copy, so a pull request can't loosen its own rules |
| A cross-client gap is P1, unless it is a one-platform capability with the reason in the PR description | The cross-platform rule in `AGENTS.md` |
| A missing test or PostHog event is a nit | It doesn't break anything for users |
| Skip the review (green) when no token is usable, with a visible comment, and have the local reviewer read the change | A dead token shouldn't block merges, but the pull request must not look reviewed |
| A failed Claude run holds no merge (#985) | Same reason. Its check still goes red |
| Claude's nits only on a pull request's first review, as lines of its summary review, not threads; later reviews post P1s only (2026-12-15) | Each push's review added up to 3 new nit threads to answer, so a pull request never settled. Greptile's P2 threads on each push have the same shape and were left as they are |
| Claude has a P2 between P1 and nit: wrong behavior that is no P1, on the first review only, fixed or answered before the merge (2026-12-22) | Its reviews of 31 pull requests that day found no P1 and 33 nits. About 18 of those were wrong behavior, and since a nit holds nothing, nobody had to look at them |
| Claude reviews a pull request when it opens and once more at the final gate, not on each push (2026-12-24, replaced by the next line) | Of the 160 pull requests from 12-21 to 12-24 it reviewed 116, and its 168 later reviews found 2 real P1s (#1536, #1469). Greptile and Codex were left as they are |
| Claude reviews a pull request [once, when it opens](../guides/pr-loops.md#claude-reviews-once-when-the-pull-request-opens) (2026-12-25) | From 12-17 to 12-24 its 430 later reviews gave 10 findings that were fixed, its 266 opening ones 39. Code pushed after the opening has no cloud reviewer while Greptile is out of credits |
| No verify stage or per-angle finders yet | Wait for these two weeks of numbers |

## Not yet verified

- Whether Greptile follows `REVIEW.md`, and whether it keeps to at most three nits. On #988 it posted nothing, so we
  couldn't tell. It has no P3: a nit is a P2, which it is asked to start with `Nit:` since 2026-12-22.
- Whether Codex reads `REVIEW.md` through `AGENTS.md`.
- Whether Claude follows the base copy of `REVIEW.md`. The first pull request whose base has it came after #988.
- The no-usable-token path on a real runner. The real CLI's 401 is confirmed; the shape of an out-of-usage error is
  assumed.
- Whether a light pull request that touches only `.github/` or `.claude/` is reviewed well enough without Claude.

## Checklist for 2026-12-27

Set the window first:

```sh
gh pr list --repo leepokai/Codync --base dev --state merged --search "merged:2026-12-14..2026-12-27" \
  --json number,title,createdAt,mergedAt --limit 300 > /tmp/prs.json
```

| Question | How to measure |
|---|---|
| False positives per reviewer | List each pull request's review threads with `gh api graphql` (`pullRequest.reviewThreads { comments(first: 20) { nodes { author { login } body } } }`). Group them by the first comment's author (`github-actions` = Claude, `chatgpt-codex-connector`, `greptile-apps`). Count replies that start `False positive:` against replies that start `Fixed in`. |
| Missed bugs | Take each `fix:` pull request merged in the window, or up to a week after it. Find the pull request that introduced the bug (`git log -L` or `git blame` on the fixed lines, then `gh pr list --search <sha>`), and check whether any reviewer had a thread on those lines. This part is manual. |
| Is Claude's P2 wrong behavior, and not everything? | Each review's text counts its threads (`3 finding(s) in threads (1 P1, 1 P2, 1 pre-existing)`: `gh api repos/leepokai/Codync/pulls/<n>/reviews`). Read every P2 thread, leaving out those that open with `Pre-existing`: would someone meet it, or is it a missing test or code quality, so a nit? Count the replies that start `Fixed in`, those that start `False positive:` and the rest. Read the same reviews' nits for wrong behavior that should have been a P2. |
| Does Greptile follow `REVIEW.md`, and does it stay at 3 nits or fewer? | Count Greptile threads with a P2 badge per reviewed commit (the comment's `original_commit_id`; since 2026-12-22 only those that start with `Nit:`) and list the reviews that had more than 3. Sample 10 Greptile threads and mark any that fall under *Do not report*. |
| Cloud review usage and skips, by account | `gh run list --repo leepokai/Codync --workflow claude-review.yml --created 2026-12-14..2026-12-27 --json databaseId,conclusion --limit 500`. For each run, `gh api repos/leepokai/Codync/actions/runs/<id>/jobs` shows which of `Find (account FFA, Mythos)` / `Find (account PERSONAL, Fable)` / `Find (account PERSONAL_SCHOOL, Fable)` ran, its conclusion and its duration. Skips are reviews whose body starts `Claude did not review`. A failed run is the `review` job's conclusion `failure`. Turns and cost are only in each run's job summary ("Turns and time"), which the API doesn't return: open a sample of runs, or extend the step to write the numbers to the log first. |
| Local reviewer runs | Not on GitHub. Each after-code-change run's journal on this Mac (`~/.claude/projects/*/*/subagents/workflows/wf_*/journal.jsonl`) has a result for the agent labeled `review` when it ran, and the report says why. Codex's runs of the skill leave no record. |
| Is `/simplify` worth it? | In the same journals, the `simplify` agent's `applied` and `noted` lists. On GitHub, count the `refactor:` commits on each pull request (`gh pr view <n> --json commits`) and any reviewer finding on those lines. Compare the time it took against the 20-minute limit. |
| Fix rounds and time to merge | Rounds: the pushes after the pull request opened, counted from its commits' push times (`gh api repos/leepokai/Codync/pulls/<n>/commits` plus the `head_ref_force_pushed`/`committed` events in `gh api repos/leepokai/Codync/issues/<n>/timeline`); Claude's review count doesn't work, since a light pull request has none and a skipped head has no reviewed mark. Time: `mergedAt - createdAt` from `/tmp/prs.json`. Report the median and the slowest five with why. |
| Add a cloud verify stage, or per-angle finders for the full tier? | Decide from the rows above. If Claude's false positives are still high after local checking, try a verify stage. If missed bugs cluster in one area (wire, cross-client, security), try finders by angle on the full tier. |

Write the results and decisions below this line on the day, then update
[the plan](review-and-ci-flow.md) and [after code change](../guides/after-code-change.md).
