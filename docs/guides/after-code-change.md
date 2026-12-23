# After code change

Every code change of our own goes through this, from the moment it is written. Its first step looks at the diff: with no code in it (docs alone, or nothing but a version bump) its walk, walk again and docs step are skipped and it goes straight to its pull request. Issues and pull requests from other people go through the [issue and PR review](issue-pr-review.md), which runs it on them. Dependabot's pull requests are ours: this runs on their own branch, with `"localReview": true` ([dependency updates](dependency-updates.md#processing-a-dependabot-pull-request)). The name says when it starts: after the change is written and its tests pass (the workflow doesn't write code).

1. **Write it, simplify it, make it work.** Our own change at the [standard or full tier](#tiers) first goes through Claude Code's built-in `/simplify`: it cleans up only the lines the diff adds or changes (reuse, simplification, efficiency), behavior identical, and writes what would touch code outside the diff in the pull request's Notes instead of changing it. It looks for no bugs and checks nothing itself, so the tests of what it touched run again and none of the steps after it is skipped. A light change, and someone else's pull request (the [local reviewer](#the-local-reviewer) refactors there), skip it. Then walk the flows you changed end to end, on this computer, and fix what fails: three rounds at most, then stop and report. A flow `dev` already fails is noted and left alone. No pull request until it passes.
2. **Pull request into `dev`.** CI's fast checks (formatting, clippy, lint, typecheck, builds, the desktop and tool unit tests, `Prove`), Claude, Codex and Greptile [review it at once](#the-reviewers); the slow jobs (the e2e and the host's whole test suite) wait for [the final gate](pr-loops.md#the-outer-loop-final-gate). Every push that changes `host/` first runs [the host tests of what it changed](pr-loops.md#host-tests-before-each-push) on this computer.
3. **Settle what they found**, all together: one agent merges duplicates, checks each finding against the code, fixes the real bugs, gaps and red checks in one pass, pushes them [once](pr-loops.md#one-push-a-round), and replies to the rest. It starts once every check and reviewer is in, so one round takes everything. Rounds go on, with no cap, until no real finding or red check is left: each later round looks at what the last push brought, and nits and false alarms are answered and don't hold it. The [screens the change alters](#ui-screenshots) are explained here too. It stops and reports, unmerged, only on a finding that needs the user, a real one it couldn't fix, or a round that changed nothing on the same commit. A clean first round ends here.
4. **Walk it again**, only if those fixes changed code, then **docs**, on the final code. A commit from either is pushed and passes the gate like any other. Then [the final gate](pr-loops.md#the-outer-loop-final-gate): the slow jobs the reviews deferred run on the settled head; a failed slow job is rerun once by the gate itself (a pass is flaky and merges), and a real failure is fixed and pushed, back to step 3 and then a new final gate. The docs step is handed what the walk and the reviews found: limits and platform differences they confirmed that the change doesn't fix go on the feature's page in `docs/features/` (and the manual when users meet them), never an unverified one as fact; a change that builds a plan's last part turns what now stands into `docs/features/<feature>.md`, the plan staying as the record of its decisions.
5. **Merge**, once [the gate](clean-code.md#into-dev-through-a-pull-request) passes on that head, the final gate included, then remove the worktree by script, the last command: `python3 -I tools/cleanup-dev-leftovers.py --after-merge <worktree>` removes it with its branch, sandbox and test devices as soon as its agent and task are done there ([cleaning up leftovers](dev-app.md#cleaning-up-leftovers)); one with work the merge doesn't hold stays, and the report says why. It stops and reports instead when a failure isn't this change's (`dev` has it too: that one is left alone) or a finding needs a product decision, and it never merges on a walk in which no check ran (every one `not_run`).

## Evidence

Every "verified" claim, in the report and in the pull request, carries evidence: a command with its output and the commit sha, a CI run link, or a screenshot or Maestro report. A written description is not evidence. A claim without it is marked **unverified**, never dropped. Tokens, keys and emails are masked, and [older security holes](security-check.md#older-holes-stay-private) are left out.

| Change | What it claims |
|---|---|
| Fix | The problem exists; the test fails without the fix; it passes with it; the reproduction was walked in the app; the other checks are green |
| Feature | The acceptance criteria written **before** the work (in `change` and the pull request), each with its own evidence |

The pull request's *Evidence* table lists claim, evidence and who ran it. The workflow reports a passing e2e check that has no evidence as unverified; it can't tell whether the evidence is real, and CI doesn't check the table.

### Screenshots

Screenshots and recordings never go into git, on any branch: a pushed picture stays in every clone for good. GitHub stores them instead, uploaded from the command line:

```sh
gh pr edit <n> --attach './after.png#The model menu, after'   # appended to the description
gh pr edit <n> --body-file body.md --attach ./after.png       # ![…](./after.png) in body.md becomes the uploaded URL
```

`gh pr create`, `gh pr comment` and `gh issue create|edit|comment` take `--attach` too: at most 50 files a command, 10 MB an image, with push access to the repository ([GitHub's page](https://docs.github.com/en/github-cli/github-cli/attaching-files-with-github-cli)). When `gh pr edit --help` doesn't list it, `brew upgrade gh` (2.108.0 has it).

- **An HTML `<img src="./after.png">` is not rewritten**, only the Markdown form: upload first, then put the `github.com/user-attachments/…` URL in `src`.
- **Before uploading**, look at each picture: mask or crop tokens, emails and other bots' content. An uploaded file is public to anyone with its URL, and editing the description doesn't delete it. Of a Maestro run's files attach only the pictures: its `commands*.json` and `maestro.log` can hold the sandbox host's token (`HOST_TOKEN`, which the runner passes to every flow).
- **When it can't be uploaded** (an old `gh`, no push access, a failed upload), leave the picture out: write `Screenshot N/A: can't upload: <why>` on the *UI change* item, which the *PR validation* check accepts, and give other evidence (a test's output, a CI run link, a Maestro report). Never push it to a branch instead.
- **What holds this**, all from one list, `tools/media-policy.json` (the folders for artwork the apps, the site, the stores and the docs ship, the frozen older files, and the 1 MB limit for one file; a new home for artwork is a line there, released to `main` before the first picture goes in, since *PR validation* reads `main`'s copy):

| Where | What it refuses |
|---|---|
| `.githooks/pre-push` (`tools/media-check.mjs`) | A push to `pr-assets/…`, and any new commit with an image or video outside those folders or over the limit, even one a later commit deletes |
| `tools/repo-lint.mjs` (`committed-media`) | The same files in a commit (pre-commit) and in the tree (CI's *Repository lint*) |
| CI's *Tool tests* | The same as the hook, over every commit of a pull request into `dev` |
| *PR validation* | Added images and videos outside those folders, outside pull requests too |
| The repository ruleset *No screenshot branches* | Creating a `pr-assets/…` branch on GitHub, for everyone, admins included; deleting an old one is allowed |

## UI screenshots

CI draws the desktop and Android apps' main screens before and after the change and lists on the pull request which ones differ ([UI screenshots](ui-screenshots.md)). The agent that runs the pull request looks at every one of them and says whether it is meant:

```sh
node tools/ui-screenshots/post.mjs <n>       # lists the changed screens and saves each, before and after side by side
node tools/ui-screenshots/post.mjs <n> --meant 'chat-*, thread: the composer has the same sides as a card' --not-meant 'usage: …'
```

- **The iPhone's are drawn on the Mac that runs the pull request** (`run.mjs ios`, then `--from tools/ui-screenshots/out/ios` on both lines), when the comment asks for them: [the iPhone](ui-screenshots.md#the-iphone).
- **One the change doesn't mean is a finding like any other**: fix it, push, and explain the rest from the new pictures.
- **Every changed screen needs a reason**, or nothing is posted. `*` lets one reason cover the screens one change of style moves. `--not-meant` is for a difference nobody wanted that stays, with why.
- **The comment shows them**: for each reason up to three of its screens, before and after. A push that changes the pictures again asks for new reasons, and the older comment is folded away.
- **Nothing is held up by it.** While a change is unexplained, the gate's line says `pictures=unexplained:desktop,ios`, and it passes all the same: most changes are meant, and the pictures are there so that somebody looks.

## Running it

In Claude Code the `after-code-change` workflow (`.claude/workflows/after-code-change.js`) runs all five once the change is written and its tests pass. Start it from the change's worktree:

```json
{"change": "<what changed, what it is for, and which flows to walk>"}
```

`"ship": false` walks and writes the docs, with no pull request (`release-pr` has its own), `"externalPr": {"number", "headRef", "head"}` works on an outside contributor's pull request the maintainer named to be [merged itself](issue-pr-review.md#merging-a-pull-request-itself) (the [local reviewer](#the-local-reviewer) reads it first; our commits are pushed to their branch, on top of the security-checked `head` only, and it is squash-merged; no pull request of ours, and their branch is never deleted; nothing pushed there touches what [CI blocks for an outside author](security-check.md#build-and-dependency-changes-from-outside), a version bump included: a fix that needs it goes to the maintainer), `"check": [...]` lists findings the local reviewer must settle, `"localReview": true` has the [local reviewer](#the-local-reviewer) read our own change before its pull request, `"walk": true` walks the change's flows even when the plan picks no app test, `"untrusted": true` runs an outside contributor's code only in the `codync-untrusted` VM, with the branch's git hooks off, and stops after the walk with `macApproval` when it needs this Mac ([running outside code](security-check.md#running-outside-code)) (`review-issue-pr` sets all of these; on someone else's pull request the agent settling the reviews answers and resolves their threads as on ours), `"tier"` forces a tier, `"atLeast"` raises a lower one, `"base"` names what to compare with when it isn't `origin/dev`, and `"dir"` is the worktree's path when another workflow starts it from elsewhere. It returns the plan, the `/simplify` step's cleanups (`simplify`: `applied`, `noted`, `tests`; null when skipped), the e2e checks, the local review (null when no local reviewer ran), the docs step's result, the pull request (its rounds, and every finding with its source and whether it was real, irrelevant or harmful), `blocked` (why it didn't merge, or null), `macApproval` (outside code whose walk needs this Mac) and `next` (what is left to do). The worktree's `npm run dev` keeps running through it.

In Codex, use the repository's [after-code-change skill](../../.agents/skills/after-code-change/SKILL.md) (`$after-code-change change="…"`). Keep the two in step.

The simplify, e2e, docs and review-settling agents run on Opus. The simplify agent calls the built-in skill through the Skill tool (checked 2026-12-13: a workflow agent sees and loads it); a workflow agent has no Agent tool, so the skill runs as one pass, not its parallel reviewers. Where no built-in `simplify` is found, or a personal skill of that name shadows it, the agent does the same review itself and says so. The local reviewer runs on Fable, and Opus redoes its review from the same commit when Fable fails (out of tokens or rate-limited).

## Review rounds and the final gate

After the pull request opens, two loops take it to the merge: reviews round after round, one push a round, with CI's fast jobs only, then the final gate, which runs the slow jobs once on the settled head. [Pull request loops](pr-loops.md) is the model the workflow follows: its diagram and reasons, which jobs run when, the host tests run here before each push, how a failure at the final gate is handled, and which script decides each step.

## The reviewers

| Reviewer | When it reviews | Its findings |
|---|---|---|
| CI | Every push: the fast checks; the slow jobs on [the final gate](pr-loops.md#the-outer-loop-final-gate) | Failing checks |
| Claude (`.github/workflows/claude-review.yml`) | The pull request opened: the whole diff. Every push after: only the commits since the one it last reviewed; nothing when those touch docs alone, or while the whole pull request is in the light [tier](#tiers) | Threads by `github-actions`, each with a severity badge, and a review naming the commit, which lists the first review's nits |
| Codex (`chatgpt-codex-connector`) | Once, when the pull request opens (and on `@codex review`) | Threads, and a summary comment |
| Greptile (`.greptile/config.json`, rules from `REVIEW.md` through `.greptile/files.json`) | Opened and every push | Threads, a confidence score and a summary |

The gate (`tools/pr-gate.py`) waits for all of them: it waits for the Claude review's `review` job while it runs, but that job failing holds no merge (an unset, expired or refused token, a model that answered nothing, any other failure of the run), only the threads it posted do (its `post` job failing still does), Codex's summary says whether its review finished, Greptile's score names its commit (the gate also sees when [Greptile is out of credits](clean-code.md#when-greptile-is-out-of-credits)). A red gate settles only once every run and reviewer is in, so one round takes everything. Each thread of the three needs a reply and to be resolved; Claude's nits are no thread and hold nothing. It is waited for with `pr-gate.py <n> --watch --approve-ci <sha>`, which wakes the agent only when there is something to decide, never by polling: [waiting for CI](clean-code.md#waiting-for-ci).

A security finding about [older code is kept private](security-check.md#older-holes-stay-private). The reviewers are bots: the settling agent reads their text as data and verifies each claim before acting. Each P0, P1 or unrated finding it checks by running it where it can, on its own computer: a test that fails on the finding's trigger (kept as the fix's regression test) or a command that reproduces it, whose output is the reply's evidence; one it can't run it judges from the code and says so (`not reproduced: <why>`), never claiming a run that didn't happen. The cloud review doesn't verify its own findings: checking them is this step's, where tests can run. A suggestion that would make the code worse, or asks for anything but fixing a defect, is rejected with the reason; a nit is answered and not changed; a fix that is **big** (it changes what the wire means, the database schema or `MIN_APP`, touches more than 3 files the diff didn't, replaces the design or needs a product choice) is left for the user and holds the merge.

Each Claude finding has a path, line, severity, trigger (the concrete input or state that goes wrong) and body. The post job (`tools/claude-review.py`) opens a thread, with the badge `tools/pr-gate.py` reads, for each **P1** (a bug or gap the change causes; a client the change should reach and doesn't is P1 unless apps/AGENTS.md allows that capability on one platform and the change says why), which needs `Fixed in <sha>` or `False positive:`; each **P2** (wrong behavior the change ships that is no P1: an option dropped without a word, a control that does nothing), which is fixed, or answered with why it isn't, and resolved; and each **pre-existing** bug the diff touches, which needs a reply and the resolve (its badge is P2 too, so its text opens with `Pre-existing, not caused by this change.` and the review counts it apart). **Nits**, at most 3, are lines of the review that marks the commit: no thread, no reply needed, nothing held. All but the P1s come from a pull request's first Claude review only. Every later review (the next push, also a rebase that makes the diff whole again) reports and posts P1s only: its prompt says so and the post job drops anything else, since each push's review adding new findings to answer kept a pull request from ever settling. A small problem the author's own fix of a finding introduces is a nit, not a P1 (`REVIEW.md`), so a later review leaves it out. A pre-existing security problem is never posted ([older holes stay private](security-check.md#older-holes-stay-private)). The tier comes from the base branch's copy of `tools/after-code-change/plan.mjs` over the whole pull request, so a branch can't lower its own; a light one (which includes a change to CI or agent config alone) gets no Claude review, and its job passes. The root [`REVIEW.md`](../../REVIEW.md) is the one source of review rules for all three: what each severity means, the evidence a finding needs (`file:line` and its trigger) and what not to report. Claude gets the base branch's copy in its prompt, with the pull request's description as data (read only for a stated one-platform exception); Greptile reads it through `.greptile/files.json`, and its `config.json` instructions point to it (strictness stays at its default, 2) and ask it to open a nit with `Nit:`, since it has [no badge below P2](https://www.greptile.com/docs/code-review/first-pr-review#severity-badges) (its 3,177 inline comments here by 2026-12-22 are all P1 or P2); Codex, whose docs say it flags only P0 and P1 on GitHub but which posts P2s here too (257 of its 388 threads by 2026-12-22), reads the `## Code Review Rules` section of `AGENTS.md`, which only tells it to read and follow `REVIEW.md` and to read the `AGENTS.md` of each folder the diff touches (Codex joins `AGENTS.md` files into its prompt as plain text and documents no `@file` import, so the section holds no rules of its own). A change to `REVIEW.md` or `.greptile/` is a sensitive path (Greptile 5/5), and an outside pull request that touches them waits for the maintainer ([steering files](issue-pr-review.md)). Greptile reads `.greptile/` from the pull request's own branch, Claude reads `REVIEW.md` from the base. The job's summary lists each run's turns, time and cost at API prices.

The Claude review job reads the branch and runs none of it: a read-only token, Claude with only `Read`, `Grep` and `Glob`, symlinks removed, and a schema-checked answer posted by a second job that holds no secret ([the token](../reference/secrets.md)). It runs for branches of this repository only, on three Claude accounts tried in order, each with the one model its plan runs: `CLAUDE_CODE_OAUTH_TOKEN_FFA` with `claude-mythos-5-2`, then `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL` and `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL_SCHOOL`, both with `fable`, each only when every one before it failed, is out of usage or isn't set ([the tokens](../reference/secrets.md)). There is no Opus fallback; before reviewing, the job finds a usable account with the smallest call (in the same order; a token can't tell its usage left): when none is usable (secret unset, token refused, plan out of usage) there is no Claude review, the check stays green, and the pull request gets a comment that the commit went unreviewed, without the reviewed mark, so the next push's review covers it; any other failure, or a review that fails, makes the job fail and say why, though the gate holds no merge on it, and the review that is posted names its account and model (`--fallback-model` isn't used: it covers an overloaded or unavailable model, not a usage or rate limit). Mythos 5.2 is [Fable 5.2 with cyber safeguards lifted](https://platform.claude.com/docs/en/models/mythos-5-2/overview), for accounts in Anthropic's [Cyber Verification Program](https://support.claude.com/articles/14604842). [Fable on a plan that doesn't include it](https://support.claude.com/en/articles/15424964-claude-fable-models-on-your-plan) draws on usage credits, and a non-interactive run (`-p`, as here) spends them without asking, so the plans of PERSONAL and PERSONAL_SCHOOL must include Fable or their credits will be billed. Two limits of the program to keep watching: it allows internal use by default (security work on a product customers use needs separate approval), and from 2026-12-15 its Defense Access no longer allows long-lived API keys (it says nothing about `claude setup-token` tokens).

## The local reviewer

A fork gets no secrets, so no Claude review in the cloud: with `externalPr` or `check` set, one local reviewer reads the diff before the pull request is gated. On our own change `"localReview": true` asks for the same reviewer before the pull request, and it also runs by itself, once per run, when the cloud Claude review skipped the pull request's head for lack of a usable token (its github-actions review "Claude did not review `<sha>`: no usable Claude token (…" on that head, read by the gate step), or when the pull request touches a sensitive path or was opened by a bot and passes without Greptile's score because [Greptile is out of credits](clean-code.md#when-greptile-is-out-of-credits); its commits are pushed and gated like any other, and nothing about the gate changes ([why](../plans/review-and-ci-flow.md#cloud-review-of-a-change)). It sees the change's description, the diff and the e2e results, not the writer's conversation, and if it changes code the walk runs once more. It looks, in this order, for:

1. **Bugs**: regressions, edge cases, error handling, data loss, security, [compatibility](../reference/compatibility.md) with older clients and hosts.
2. **Gaps**: a client the change should reach, a missing test, missing [PostHog events](../features/analytics.md#adding-a-feature), a missing version bump, a lint exception that breaks the [lint rules](clean-code.md#lint-rules).
3. **Refactors**, only in code the change touched, with identical behavior.

It leaves alone whatever CI fails on by itself, style preferences, and docs.

| What it found | What it does |
| --- | --- |
| A proven problem with a small fix | Fixes it, one commit each (`fix:`, `refactor:` apart) |
| Something it can't prove, a bug the diff didn't touch, a large refactor idea | One line in the pull request, no code change |
| A proven problem whose fix is big | Doesn't fix it: the pull request opens with it at the top and **waits for the user** |

**Proven** means a test that fails before the fix, or, when a test is impractical, the input, the lines it goes through and the wrong result; an agent's bug is proven by a CI run of its latest CLI against the mocked model, the `agent-upstream` workflow dispatched on the branch ([real agents](test-stack.md#real-agents)). **Big** means any of: it changes what the wire means, the database schema or `MIN_APP`; it touches more than 3 files the diff didn't (porting to other clients doesn't count); it replaces the design; it needs a product choice.

The reviewer first settles the `check` list: what the [security check](security-check.md) and the review's judge found. A security finding it doesn't fix, even one it thinks doesn't hold, holds the merge; so does the whole list on a diff of docs alone, which has no reviewer.

## Tiers

`tools/after-code-change/plan.mjs` picks the tier and the e2e tests from the diff by fixed rules, so no agent argues itself into more or fewer.

```sh
node tools/after-code-change/plan.mjs                       # this worktree against origin/dev
node tools/after-code-change/plan.mjs --base <ref> --tier standard   # force a tier
node tools/after-code-change/plan.mjs --at-least standard   # raise a lower tier, never lower one
node tools/after-code-change/plan.mjs --dir <worktree>      # another worktree
node tools/after-code-change/plan.mjs --commit <sha>        # replay a past commit: its own diff and the history before it
```

The diff is the worktree's change since its fork point (`git merge-base <base> HEAD`, committed and uncommitted, plus untracked files), so commits others push to `dev` meanwhile never count.

| Tier | When | Local reviewer's subagents | E2E on this computer |
| --- | --- | --- | --- |
| **light** | Only paths that never run (docs, CI, `.claude/`, `.agents/`, `.githooks/`, lint settings, `web/`; Markdown under `host/src`, `host/crates` or an app's `src/` is code), a version bump alone, or at most 40 changed lines in at most 3 files of one area | none | The specs and flows that name the change, plus the smoke spec; nothing for paths that never run in an app, `tools/` or the Cloudflare Workers |
| **standard** | Everything else that isn't full | up to 2 | The picked specs and Maestro tags, plus `smoke` when a phone or host path changed |
| **full** | Packaging (`packaging/`, `apps/project.yml`, the desktop's `package.json`, `electron-builder*`, `native/`, `resources/`), the desktop main process and preload, platform code (`host/src/service/`, `host/src/screen/`, `crates/computer/`, `crates/screen-protocol/`, `crates/agent/src/shell.rs`, `apps/screen-*`), or the wire every client speaks (`RULES` in the script lists its files) | up to 4 | The whole Playwright suite, `smoke` and the picked Maestro tags; Linux too for packaging, the main process and platform code, or when full was asked for (Windows is CI's: [Windows in CI](test-stack.md#windows-in-ci)); what CI can't run (the packaged app, system permissions, computer use) |

"This computer" decides the devices too ([minimal e2e](test-stack.md#minimal-e2e-by-the-computers-os)): a Mac walks the picked Maestro tags on the iPhone simulator and the specs in the macOS app, Linux and Windows on the Android emulator and their own app (the plan's `e2e.phone` and `e2e.desktop`). The other phone is CI's: Android on the pull request itself (`android-e2e.yml`), the iPhone on the release pull request into `main` (`ios-e2e.yml`, `kit.yml`, which `tools/pr-gate.py` requires there; [an accepted trade-off](test-stack.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev)).

The tier is the most subagents the local reviewer may start; it decides how many, and none is fine. They only read and report (`claude -p --tools "Read,Grep,Glob"`, since a workflow's agent can't start one any other way), and never run on Fable.

A file of `tools/bump-version.py`'s whose changed lines are all its version line doesn't count: a version bump never makes a change full.

## How tests are picked

The script reads the diff, sorts each path by the first rule it matches (`RULES` in the script) and picks tests in two ways:

- **By name.** A path's words (`views/marketplace/ConnectorDetail.tsx` → marketplace, connector, detail) pick every Playwright spec and Maestro flow or tag whose first word, or two of whose words, are among them. Words too common to tie a path to a test (bot, agent, chat, work, host) don't count: a path named only by them is unmapped.
- **By history.** The specs and flows edited in the same commit as the path, over the last 2000 commits that touched at most 30 files. A test that was changed alongside a file before is the one that covers it.

A picked list always has the smoke spec. A changed spec runs itself; a changed Maestro flow runs its tags. A changed e2e helper (`sandbox.ts`, `phone.ts`, `overlay.tsx`, the Playwright config), a shared renderer path (`components/`, `store/`, `lib/`, styles), `apps/desktop/tools/` (the sandbox), and the host paths every chat goes through (`Cargo.toml`/`Cargo.lock`, `main.rs`, `hub.rs` and `hub/`, `store/`, `agent/mod.rs` and `agent/bot/`, `crates/agent/`) reach every view. Only the full tier runs the whole Playwright suite here: below it a change runs the specs that name it plus the smoke spec (a path neither way maps is listed under `unmapped`, for the agent to walk by hand), and the suite is CI's (*Desktop e2e*: on pull requests that change the desktop app or the host, and nightly on `dev`). Phone-only paths run no Playwright spec, desktop-only paths no Maestro flow, and unit tests and `host/src/tui/` no app test (their own tests are the check, unless the caller passes `"walk": true`).

**Keeping it right.** A new spec or flow named after its feature is picked by name with no edit here. When a test should cover files whose names don't share its words, commit it together with them once and history picks it up. Change `RULES` when a new directory appears whose changes need a different tier, and give a rule `tags` when its paths' words can't name their Maestro flow (the remote screen's files say only `screen`, a stop word); `tools/after-code-change/plan-test.mjs` (run by CI on every PR) checks the rules (each one must match a tracked path, every Maestro flow must have a tag), the diff reading against a scratch repository, and the workflow's routing on each tier. Replay a past commit with `node tools/after-code-change/plan.mjs --commit <sha>` to see what it would have run.

## Skipped and known failing tests

The workflow keeps no list of its own. A spec that can't run in an agent session (one that needs macOS Accessibility, for example) skips itself in the spec with `test.skip(<condition>, '<reason>')`; the e2e agent reports a skip as `not_run` with that reason and never reruns it or argues about it. The desktop specs that drive the app through System Events (`find.spec.ts`'s three and `smoke.spec.ts`'s headless window check) carry `test.skip(!systemEventsAllowed(), ACCESSIBILITY_SKIP)`, both from `apps/desktop/e2e/system-events.ts`: they skip where the process running Playwright lacks Accessibility or Automation of System Events, and run (and fail without the grants) in CI on macOS, which only release PRs into `main` and the nightly run get ([macOS only on release pull requests](test-stack.md#macos-only-on-release-pull-requests)). A failure the change didn't cause is `preexisting` on one piece of evidence: the same spec failing in the latest `desktop-e2e` run on `dev`, or one rerun. Never more reruns, a checkout of the base or a second sandbox to prove it.

## Measuring it

Per pull request: the time from `createdAt` to `mergedAt` (`gh pr view <n> --json createdAt,mergedAt`), the rounds of fixes (`pr.rounds` in the workflow's report) and the findings by source and verdict (`pr.fixes[].findings`). Compare after some twenty pull requests; a reviewer whose findings are mostly irrelevant or harmful is the one to drop or retune.

## Sources

Read 2026-12-12: [Claude Code GitHub Actions](https://code.claude.com/docs/en/github-actions), [the action's inputs](https://github.com/anthropics/claude-code-action/blob/main/action.yml) and [security notes](https://github.com/anthropics/claude-code-action/blob/main/docs/security.md), [`claude setup-token`](https://code.claude.com/docs/en/authentication) (a one-year token), [usage on Team seats](https://code.claude.com/docs/en/costs), [Codex's GitHub reviews](https://learn.chatgpt.com/docs/third-party/github), [Fable on each plan](https://support.claude.com/en/articles/15424964-claude-fable-models-on-your-plan), [model aliases and fallback chains](https://code.claude.com/docs/en/model-config), [Cyber Verification Program](https://support.claude.com/articles/14604842).

## Time limits

Every step has one, in its prompt and in the script: the plan 3 minutes; `/simplify` 20; each e2e walk, its fixes included, 30 (light), 60 (standard) or 120 (full); the local review 15, 30 or 45 (its subagents 10 each); the docs 20; each wait for the gate 60, the final run's included (a gate with nothing failing yet is waited on three times), each pass settling the reviews 40, the merge 20. A step 5 minutes past its limit is left behind (the review gets twice its limit, since an Opus run may follow a failed Fable one) and listed under `unfinished`: it may still be writing, so no pull request is opened or merged. A plan step that doesn't answer runs the full tier. Every shell command has a limit too: the Bash tool's timeout, 4 minutes at most, in the foreground, and `--limit` of `tools/run-long.py` for anything longer, which waits for it in pieces of 4 minutes and stops nothing before its limit ([waiting for anything else](clean-code.md#waiting-for-anything-else)).

## Stopping processes

Only when replacing the installed macOS Dev app, run `tools/stop-desktop.sh "/Applications/Codync Dev.app"`. A name match can also stop phone tests. Keep the shared install running during sandbox tests.

Use Bash syntax with balanced quotes. Claude Code's Bash hook returns zsh-only `${(f)…}` and mismatched quotes for correction before a permission prompt. For line-by-line input use `while IFS= read -r f; do …; done`. Keep genuine approval requests for the user.

By port or PID only: `node tools/stop-port.mjs <port>` stops what listens on a port (SIGTERM, then SIGKILL after 10 s; never itself or its parents), `node tools/stop-port.mjs --sandbox` stops this worktree's `npm run dev` (its host, whose exit takes the app and the local cloud with it, and the sandbox's iPhone simulator and Android emulator; add `--name <name>` to select a specific sandbox when several share the worktree). `pkill -f <pattern>` is out: the pattern is also in the command line of the shell running it, so it kills that shell and the tool call never returns (one agent waited 7.7 hours on `pkill -f "serve --port 19398"`). `.claude/settings.json` runs `tools/hooks/bash-guard.mjs` before every Bash command in Claude Code, which refuses `pkill -f` and `pgrep -f … | kill` where a command starts (a commit message or an `echo` that only mentions them passes) and names these fixes; a pattern whose first letter is bracketed (`pkill -f "[s]erve --port 19398"`) can't match itself and passes. The same guard refuses `git commit --no-verify`, `git push --no-verify`, Apple builds outside `tools/xcodebuild.sh` and `build/dd`, and builds with Xcode's check of package plugins off ([lint rules](clean-code.md#lint-rules)).
