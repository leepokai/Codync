---
description: Read when you ask which tier a change gets, why a spec or flow was or wasn't picked for it, or how a skipped test is reported.
---

# Tiers, and how tests are picked

## Tiers

`tools/after-code-change/plan.mjs` picks the tier and the e2e tests from the diff by fixed rules, so no agent argues itself into more or fewer.

```sh
node tools/after-code-change/plan.mjs                       # this worktree against origin/dev
node tools/after-code-change/plan.mjs --base <ref> --tier standard   # force a tier
node tools/after-code-change/plan.mjs --at-least standard   # raise a lower tier, never lower one
node tools/after-code-change/plan.mjs --dir <worktree>      # another worktree
node tools/after-code-change/plan.mjs --commit <sha>        # replay a past commit: its own diff and the history before it
node tools/after-code-change/plan.mjs --only <path>,…       # these of the changed files alone
```

The diff is the worktree's change since its fork point (`git merge-base <base> HEAD`, committed and uncommitted, plus untracked files), so commits others push to `dev` meanwhile never count.

| Tier | When | Local reviewer's subagents | E2E on this computer |
| --- | --- | --- | --- |
| **light** | Only paths that never run (docs, CI, `.claude/`, `.agents/`, `.githooks/`, lint settings, `web/`; Markdown under `host/src`, `host/crates` or an app's `src/` is code), a version bump alone, or at most 40 changed lines in at most 3 files of one area | none | The specs and flows that name the change, plus the smoke spec; nothing for paths that never run in an app, `tools/`, `marketing/` or the Cloudflare Workers (`relay/`, `private-relay/`, `discord/`) |
| **standard** | Everything else that isn't full | up to 2 | The picked specs and Maestro tags, plus `smoke` when a phone or host path changed |
| **full** | Packaging (`packaging/`, `apps/project.yml`, the desktop's `package.json`, `electron-builder*`, `native/`, `resources/`), the desktop main process and preload, platform code (`host/src/service/`, `host/src/screen/`, `crates/computer/`, `crates/screen-protocol/`, `crates/agent/src/shell.rs`, `apps/screen-*`, `apps/speech-apple/`), or the wire every client speaks (`RULES` in the script lists its files) | up to 4 | The whole Playwright suite, `smoke` and the picked Maestro tags; what CI can't run (the packaged app, system permissions, computer use) |

A computer walks [its own app](../test-stack/who-tests-what.md) (the plan's `e2e.app`): the picked specs in it, and on a Mac the picked Maestro tags on the iPhone simulator. On Linux and Windows the iPhone's own code picks no walk: [a Mac walks it before the merge](../test-stack/who-tests-what.md#a-mac-walks-what-only-it-builds), with what the plan picks there for those files (`--only`). Android's flows, instrumented tests and build and the host's Rust tests run [in the cloud beside the walk](../test-stack/in-the-cloud.md#in-a-change) (`e2e.cloud`, the command that starts them), and everything, the Linux and the Windows app too, at [the final gate](../pr-loops.md#which-jobs-run-when); the iPhone's whole suite on the release pull request into `main` (`ios-e2e.yml`, `kit.yml`, which `tools/pr-gate.py` requires there; [an accepted trade-off](../test-stack/ci-jobs.md#accepted-the-iphones-unit-tests-dont-hold-a-pull-request-into-dev)).

The tier is the most subagents the local reviewer may start; it decides how many, and none is fine. They only read and report (`claude -p --tools "Read,Grep,Glob"`, since a workflow's agent can't start one any other way), and never run on Fable.

A file of `tools/bump-version.py`'s whose changed lines are all its version line doesn't count: a version bump never makes a change full.

## How tests are picked

The script reads the diff, sorts each path by the first rule it matches (`RULES` in the script) and picks tests in two ways:

- **By name.** A path's words (`views/marketplace/ConnectorDetail.tsx` → marketplace, connector, detail) pick every Playwright spec and Maestro flow or tag whose first word, or two of whose words, are among them. Words too common to tie a path to a test (bot, agent, chat, work, host) don't count: a path named only by them is unmapped.
- **By history.** The specs and flows edited in the same commit as the path, over the last 2000 commits that touched at most 30 files. A test that was changed alongside a file before is the one that covers it.

**The cloud's runs**: a change of `host/` starts the host's Rust tests, which `tools/host-tests.py` [picks there](../test-stack/host-tests.md#what-runs-and-when). Android's tests are picked the same two ways as above, from the paths that reach Android alone (`apps/android/`, `apps/maestro/`, `apps/shared/`, the texts and pages it shares with the iPhone, `host/` but its terminal UI): the tags with a flow CI can run, the instrumented tests whose class name or history names the path, and the Gradle checks when `apps/android/` changed. A desktop, iPhone or tools change starts neither, nor does one with nothing to walk (a unit test or the terminal UI alone): the push that opens its pull request runs the same Rust tests and Gradle checks.

A picked list always has the smoke spec. A changed spec or instrumented test runs itself; a changed Maestro flow runs its tags. A changed e2e helper (`sandbox.ts`, `phone.ts`, `overlay.tsx`, the Playwright config), a shared renderer path (`components/`, `store/`, `lib/`, styles), `apps/desktop/tools/` (the sandbox), and the host paths every chat goes through (`Cargo.toml`/`Cargo.lock`, `main.rs`, `hub.rs` and `hub/`, `store/`, `agent/mod.rs` and `agent/bot/`, `crates/agent/`) reach every view. Only the full tier runs the whole Playwright suite here: below it a change runs the specs that name it plus the smoke spec (a path neither way maps is listed under `unmapped`, for the agent to walk by hand), and the suite is CI's (*Desktop e2e*: on pull requests that change the desktop app or the host, and nightly on `dev`). Phone-only paths run no Playwright spec, desktop-only paths no Maestro flow, and unit tests and `host/src/tui/` no app test (their own tests are the check, unless the caller passes `"walk": true`).

**Keeping it right.** A new spec or flow named after its feature is picked by name with no edit here. When a test should cover files whose names don't share its words, commit it together with them once and history picks it up. Change `RULES` when a new directory appears whose changes need a different tier, and give a rule `tags` when its paths' words can't name their Maestro flow (the remote screen's files say only `screen`, a stop word); `tools/after-code-change/plan-test.mjs` (run by CI on every PR) checks the rules (each one must match a tracked path, every Maestro flow must have a tag), the diff reading against a scratch repository, and the workflow's routing on each tier. Replay a past commit with `node tools/after-code-change/plan.mjs --commit <sha>` to see what it would have run.

## Skipped and known failing tests

The workflow keeps no list of its own. A spec that can't run in an agent session (one that needs macOS Accessibility, for example) skips itself in the spec with `test.skip(<condition>, '<reason>')`; the e2e agent reports a skip as `not_run` with that reason and never reruns it or argues about it. The desktop specs that drive the app through System Events (`find.spec.ts`'s three and `smoke.spec.ts`'s headless window check) carry `test.skip(!systemEventsAllowed(), ACCESSIBILITY_SKIP)`, both from `apps/desktop/e2e/system-events.ts`: they skip where the process running Playwright lacks Accessibility or Automation of System Events, and run (and fail without the grants) in CI on macOS, which only release PRs into `main` and the nightly run get ([macOS only on release pull requests](../test-stack/ci-jobs.md#macos-only-on-release-pull-requests)). A failure the change didn't cause is `preexisting` on one piece of evidence: the same spec or flow [failing on `dev`](../test-stack/ci-jobs.md#shown-to-fail-on-dev-too), or one rerun. Never more reruns, a checkout of the base or a second sandbox to prove it.
