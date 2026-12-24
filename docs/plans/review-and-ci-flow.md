---
description: Read before you add a review, a scanner or a deploy to CI, to see what is built, planned and decided against.
---

# Cloud review and CI automation

Decided 2026-12-12. The cloud review is built and described in
[after code change](../guides/after-code-change.md); the rows below say what else is still a plan.

| Item | Status |
|---|---|
| [Cloud review of a change](#cloud-review-of-a-change) | Built |
| [Scanners on each pull request's diff](#security-scanning) | Built |
| [Older findings kept private](#security-scanning) | Built for the reviewers, as instructions |
| [Cloudflare deploys from CI](#cloudflare-deploys-from-ci) | Built |
| [Release follow-up in CI](#release-follow-up-in-ci) | Built |
| [Retrospective of the review flow](review-retro-2026-12-27.md) | Due 2026-12-27 |

## Cloud review of a change

1. Walk the change end to end on this computer. No pull request until it passes.
2. Open the pull request into `dev`. In parallel: CI, a Claude review in GitHub Actions, a Codex
   review and Greptile.
3. One agent merges duplicate findings and verifies each one before acting on it; a reviewer's
   claim is not taken on trust.
4. Real bugs, gaps and red CI are fixed in one pass. Nits get a reply only.
5. If code changed, walk the affected flows again once the findings have settled.
6. Docs, then merge.

**Stop rule.** Done when verification finds no new real problem and CI is green. No cap on rounds
(2026-12-20, the maintainer: every real finding gets fixed); each round waits for every reviewer and
pushes its fixes once ([one push a round](../guides/pr-loops.md#one-push-a-round)). A finding
that needs a decision stops it and goes to the maintainer.

**Fork pull requests** get no secrets, so they keep the local review, under the existing rule that
outside code doesn't run on the maintainer's computer
([running outside code](../guides/security-check/outside-code.md#running-outside-code)).

**The Claude review** runs [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions)
with three accounts' subscription tokens tried in order (`CLAUDE_CODE_OAUTH_TOKEN_FFA` on Mythos, then
`CLAUDE_CODE_OAUTH_TOKEN_PERSONAL` and `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL_SCHOOL` on Fable: [the tokens](../reference/secrets.md)), so it
uses Claude subscriptions instead of API billing. A public repository's workflow gets no secrets on a fork's pull request.
Built: findings carry a severity and are ranked (P1, P2 for other wrong behavior, pre-existing, at most 3 nits, the nits
as lines of the review's summary, never threads), reviews after the first post P1s only, a light change gets no Claude review, and since 2026-12-24 a pull request is reviewed when it opens and [once more at the final gate](../guides/pr-loops.md#claudes-second-review-at-the-final-gate), not on each push; each P1 is checked on the settling agent's computer, by a test or a reproduction where it can run one
([how](../guides/after-code-change/reviewers.md#the-reviewers)). Not yet: parallel finders by angle for the full tier.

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

## Decided against

- **A scheduled local deep scan of the whole repository.** Pull request CI scans what each pull request
  adds.
- **GitHub auto-merge.** Waiting for the checks and merging stay with the agent. GitHub would also
  need Greptile's score and unresolved threads as a required check before it could be trusted.
- **A local relay for every worktree.** A change to `cloud/` already runs on the worktree's local
  Worker. Everything else keeps using `dev-api`, which catches a new app or host that doesn't work
  with the deployed cloud.

A line for the trial.
