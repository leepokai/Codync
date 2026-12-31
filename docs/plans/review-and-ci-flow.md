---
description: Read before you add a review, a scanner or a deploy to CI, to see what is built, planned and decided against.
status: building
updated: 2026-12-31
---

# Cloud review and CI automation

How a change is reviewed today: [after code change](../guides/after-code-change.md) and [pull request loops](../guides/pr-loops.md).

## Contents

- [Goal](#goal)
- [Decided](#decided)
- [Parts](#parts)
- [Open decisions](#open-decisions)
- [Not doing](#not-doing)
- [Cloud review of a change](#cloud-review-of-a-change)
- [Security scanning](#security-scanning)
- [Cloudflare deploys from CI](#cloudflare-deploys-from-ci)
- [Release follow-up in CI](#release-follow-up-in-ci)

## Goal

Every pull request into `dev` is reviewed in the cloud by three reviewers and settled by one agent, and scans, deploys and the work after a release run in CI without anyone waiting on them. Done when the last two parts below are, and the [retrospective](review-and-ci-flow/retrospective.md) has said what the review flow keeps.

## Decided

- 2026-12-12: Claude, Codex and Greptile review in the cloud beside CI, and one agent merges and verifies their findings. Why: a reviewer's claim is not taken on trust.
- 2026-12-12: Our own Claude review runs in GitHub Actions on Claude subscriptions, not the hosted Code Review. Why: the hosted one is for Team and Enterprise plans, offers no model choice and is billed apart from the plan's usage.
- 2026-12-12: A fork's pull request keeps the local review. Why: it gets no secrets, and outside code doesn't run on the maintainer's computer.
- 2026-12-12: Pull request CI scans what the pull request adds, with no scheduled deep scan of the whole repository. Why: each pull request's own additions are scanned already.
- 2026-12-12: A merge into `dev` or `main` deploys by itself, with no approval of deployment files. Why: agents on the maintainer's computer already have the rights to deploy, so a manual gate would stop little.
- 2026-12-12: A release is tagged only after `main`'s deploy succeeds. Why: not recorded.
- 2026-12-12: The dev Cloudflare token can also change production's Workers, which is accepted. Why: a token is limited to accounts and zones, not to one Worker.
- 2026-12-12: No GitHub auto-merge. Why: GitHub would also need Greptile's score and unresolved threads as a required check before it could be trusted.
- 2026-12-12: No local relay for every worktree. Why: a change to `cloud/` already runs on the worktree's local Worker, and `dev-api` catches a new app or host that doesn't work with the deployed cloud.
- 2026-12-13: The cloud Claude review only finds; P1s are verified on the settling agent's computer. Why: the local side can run a test for each finding, a cloud verifier can only read code.
- 2026-12-13: Every finding has a severity, with at most 3 nits. Why: each nit had cost a reply, and a finding with no badge counted as P1 at the gate.
- 2026-12-13: No Claude review for a light change. Why: it saves usage on small diffs, and Codex and Greptile still review them.
- 2026-12-13: One `REVIEW.md` for all three reviewers. Why: one place to change what counts as P1; Claude reads the base branch's copy, so a pull request can't loosen its own rules.
- 2026-12-13: A cross-client gap is P1, unless it is a one-platform capability with the reason in the pull request. Why: the cross-platform rule in `AGENTS.md`.
- 2026-12-13: A missing test or PostHog event is a nit. Why: it doesn't break anything for users.
- 2026-12-13: With no usable token the review is skipped, green, with a visible comment, and the local reviewer reads the change. Why: a dead token shouldn't block merges, but the pull request must not look reviewed.
- 2026-12-13: A failed Claude run holds no merge (#985). Why: the same; its check still goes red.
- 2026-12-13: No verify stage and no finders by angle in the cloud yet. Why: two weeks of numbers come first.
- 2026-12-15: Claude's nits only on a pull request's first review, as lines of its summary. Greptile's P2 threads were left as they are. Why: up to 3 new nit threads a push meant that a pull request never settled.
- 2026-12-20: No cap on review rounds, and one push a round; this replaces two rounds at most. Why: every real finding gets fixed.
- 2026-12-22: Claude has a P2 between P1 and nit: wrong behavior that is no P1, fixed or answered before the merge. Why: its reviews of 31 pull requests that day found no P1 and 33 nits; about 18 of those were wrong behavior, and nobody had to look at them.
- 2026-12-24: Claude reviews at the opening and once more at the final gate, not on each push. Replaced on 2026-12-25. Why: of the 160 pull requests from 12-21 to 12-24 it reviewed 116, and its 168 later reviews found 2 real P1s (#1536, #1469).
- 2026-12-25: Claude reviews a pull request [once, when it opens](../guides/pr-loops.md#claude-reviews-once-when-the-pull-request-opens). Why: from 12-17 to 12-24 its 430 later reviews gave 10 findings that were fixed, its 266 opening ones 39.

## Parts

| Part | State | Pull request |
|---|---|---|
| [Cloud review of a change](#cloud-review-of-a-change) | built | #941 (then #978, #984, #1482, #1622) |
| [Scanners on each pull request's diff](#security-scanning) | built | #891 |
| [Older findings kept private](#security-scanning), as instructions to the reviewers | built | #941 |
| [Cloudflare deploys from CI](#cloudflare-deploys-from-ci) | built | #929 |
| [Release follow-up in CI](#release-follow-up-in-ci) | built | #931 |
| Harden-Runner blocks the deploy job's unknown endpoints: it still runs in `audit` | open | |
| [Retrospective of the review flow](review-and-ci-flow/retrospective.md), due 2026-12-27: rounds and the time to merge are counted, missed bugs and most of the rest are not, and nothing is decided from it | open | |

## Open decisions

- Whether the cloud review gets a verify stage, or parallel finders by angle for the full tier. Recommended: decide from the retrospective: a verify stage if Claude's false positives are still high after local checking, finders by angle if missed bugs cluster in one area.

## Not doing

- The hosted Code Review, a scheduled local deep scan, GitHub auto-merge and a local relay for every worktree: the reasons are under [Decided](#decided).

## Cloud review of a change

1. Walk the change end to end on this computer. No pull request until it passes.
2. Open the pull request into `dev`. In parallel: CI, a Claude review in GitHub Actions, a Codex
   review and Greptile.
3. One agent merges duplicate findings and verifies each one before acting on it; a reviewer's
   claim is not taken on trust.
4. Real bugs, gaps and red CI are fixed in one pass. Nits get a reply only.
5. If code changed, walk the affected flows again once the findings have settled.
6. Docs, then merge.

**Stop rule.** Done when verification finds no new real problem and CI is green. No cap on rounds;
each round waits for every reviewer and pushes its fixes once ([one push a round](../guides/pr-loops.md#one-push-a-round)). A finding
that needs a decision stops it and goes to the maintainer.

**Fork pull requests** get no secrets, so they keep the local review, under the existing rule that
outside code doesn't run on the maintainer's computer
([running outside code](../guides/security-check/outside-code.md#running-outside-code)).

**The Claude review** runs [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions)
with three accounts' subscription tokens tried in order (`CLAUDE_CODE_OAUTH_TOKEN_FFA` on Mythos, then
`CLAUDE_CODE_OAUTH_TOKEN_PERSONAL` and `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL_SCHOOL` on Fable: [the tokens](../reference/secrets.md)), so it
uses Claude subscriptions instead of API billing. A public repository's workflow gets no secrets on a fork's pull request.
Built: findings carry a severity and are ranked (P1, P2 for other wrong behavior, pre-existing, at most 3 nits, the nits
as lines of the review's summary, never threads), a light change gets no Claude review, and since 2026-12-25 a pull request is reviewed [once, when it opens](../guides/pr-loops.md#claude-reviews-once-when-the-pull-request-opens); each P1 is checked on the settling agent's computer, by a test or a reproduction where it can run one
([how](../guides/after-code-change/reviewers.md#the-reviewers)).

**Not used: the hosted [Code Review](https://code.claude.com/docs/en/code-review).** It is for Team
and Enterprise plans, offers no model choice, and is billed as
[usage credits](https://code.claude.com/docs/en/code-review-costs), separately from the plan's
included usage.

## Security scanning

- **Built:** pull request CI scans what the pull request adds and reports only new findings
  ([tools](../guides/security-check.md#tools)). The results may be public: the code isn't merged
  or on anyone's computer yet, and it is fixed before it merges.
- **Built, as instructions only:** a vulnerability found in code that has already shipped is not
  posted in a public comment ([older holes stay private](../guides/security-check.md#older-holes-stay-private)).

## Cloudflare deploys from CI

How it works: [deploying from CI](../guides/environments-and-deployment/deploying-from-ci.md#deploying-from-ci).

- A merge into `dev` or `main` deploys automatically, with no approval step.
- A release is tagged only after `main`'s deploy succeeds.
- The token is set on the deploy step only, and
  [Harden-Runner](https://github.com/step-security/harden-runner) guards that job (audit first,
  then block).
- No approval of deployment files: agents on the maintainer's computer already have the rights to
  deploy, so a manual gate would stop little
  ([why](../guides/environments-and-deployment/deploying-from-ci.md#deploying-from-ci)).
- A Cloudflare token is limited to
  [accounts and zones](https://developers.cloudflare.com/fundamentals/api/get-started/create-token/),
  not to one Worker, so the dev token can also change production's Workers. Accepted.

## Release follow-up in CI

How it works: [after the merge](../guides/development/releases.md#after-the-merge). CI does what the release
agent polled for after a release pull request merges (back-merging `main` into `dev`, deleting the
release branch, opening an issue for a failed release run), and the release workflow's mechanical
steps move to cheaper models.
