# After-change tiers

How much of the [after-change](clean-code.md#after-every-change-review-e2e-cleanup) workflow a change gets, and which end-to-end tests it runs. A script picks both from the diff, so the same change always gets the same checks and no agent argues itself into more or fewer: `tools/after-change/plan.mjs`.

```sh
node tools/after-change/plan.mjs                       # this worktree against origin/dev
node tools/after-change/plan.mjs --base <ref> --tier standard   # force a tier
node tools/after-change/plan.mjs --at-least standard   # raise a lower tier, never lower one
node tools/after-change/plan.mjs --dir <worktree>      # another worktree
node tools/after-change/plan.mjs --commit <sha>        # replay a past commit: its own diff and the history before it
```

The script refuses any other flag.

The diff is the worktree's change since its fork point (`git merge-base <base> HEAD`, committed and uncommitted, plus untracked files), so commits other agents push to `dev` meanwhile never count as this change. It prints the tier, the reasons, and the e2e plan: whether there is anything to walk, the platforms, the Playwright specs (or the whole suite) and the Maestro tags, and `docsOnly` when only Markdown docs changed (the docs step then has nothing to do). The workflow runs it first, through a small agent, and follows it; `{"tier": …}` or `{"atLeast": …}` in the workflow's args reach the script as `--tier` and `--at-least`. `review-issue-pr` runs other people's standard and full-tier PRs at least standard (`full` when it was asked for full e2e), so they get the review panel, and leaves a lite PR's and an issue fix's tier to the plan ([its tiers](issue-pr-review.md#tiers)); `release-pr` leaves its gate fixes' tier to the plan. A forced or raised tier above light always walks the apps, on the flows the change names even when no test was picked, and a full tier asked for runs on every platform.

## The tiers

| Tier | When | Review | Fix pass | E2E | Docs |
| --- | --- | --- | --- | --- | --- |
| **light** | Only paths that never run (docs, CI, `.claude/`, `.agents/` and `.githooks/`, lint settings, `web/`; Markdown under `host/src`, `host/crates` or an app's `src/` is code, not docs), a version bump alone, or a small change: at most 40 changed lines in at most 3 files in one area (a file's own unit test doesn't count as another area). `tools/` and the Cloudflare Workers in `relay/`, `private-relay/` and `discord/` count like code, so a larger change there is standard, but walk no app | One reviewer with all three lenses, then the verifier when it found something | Only for a confirmed finding (the change's tests already passed before the workflow) | The specs and flows that name the change plus the smoke spec; nothing at all for paths that never run in an app, `tools/` or the Cloudflare Workers | One agent on Sonnet (low effort); none when only Markdown docs changed (`docsOnly`) |
| **standard** | Everything else that is not full: one client, a host area, or a feature ported to several clients | Correctness, completeness and refactor reviewers, then the verifier | Always: findings, refactors worth their diff, cleanup, one rebuild | The picked specs and Maestro tags, plus `smoke` when a phone or host path changed; the whole Playwright suite when a changed path names no spec or reaches every view (below) | One agent on the session's model |
| **full** | Packaging (`packaging/`, `apps/project.yml`, the desktop's `package.json`, `electron-builder*`, `native/`, `resources/`), the desktop main process and preload, platform code (`host/src/service/`, `host/src/screen/`, `crates/agent/src/shell.rs`, `apps/screen-*`), or the wire every client speaks (`host/src/compat.rs`, `api/mod.rs`, `api/events.rs`, `hub/sync.rs`, `remote/channel*`, `remote/relay*`, `remote/crypto.rs`, `remote/identity.rs`, `remote/push.rs`, the desktop's `shared/ipc.ts` and `renderer/client/`, CodyncKit's `Client/`, Android's `HostClient`, `ChannelSocket`, `EncryptedChannel`, `Handshake`, `Frames`, `Compatibility`, `RelayCrypto` and `XWing`) | As standard | As standard | The whole Playwright suite and `smoke` plus the picked Maestro tags; Linux and Windows too for packaging, main process and platform code, or when the full tier was asked for | As standard |

A file of `tools/bump-version.py`'s whose changed lines are all its version line (`MARKETING_VERSION`, the package's `version = "X.Y.Z"` or `"version": "X.Y.Z"`) doesn't count: a version bump in a change never makes it full. A dependency's `version` in `Cargo.toml` is a real change.

## How tests are picked

The script reads the diff, sorts each path by the first rule it matches (`RULES` in the script) and picks tests in two ways:

- **By name.** A path's words (`views/marketplace/ConnectorDetail.tsx` → marketplace, connector, detail) pick every Playwright spec and Maestro flow or tag whose first word, or two of whose words, are among them. Words too common to tie a path to a test (bot, agent, chat, work, host) don't count: a path named only by them is unmapped.
- **By history.** The specs and flows edited in the same commit as the path, over the last 2000 commits that touched at most 30 files. A test that was changed alongside a file before is the one that covers it.

A picked list always has the smoke spec. A changed spec runs itself; a changed Maestro flow runs its tags. A changed e2e helper (`sandbox.ts`, `phone.ts`, `overlay.tsx`, the Playwright config), a shared renderer path (`components/`, `store/`, `lib/`, styles), `apps/desktop/tools/` (the sandbox), and the host paths every chat goes through (`Cargo.toml`/`Cargo.lock`, `main.rs`, `hub.rs` and `hub/`, `store/`, `agent/mod.rs` and `agent/bot/`, `crates/agent/`) reach every spec: the whole suite in the standard and full tiers. In the standard tier a path that neither way maps also runs the whole suite (the plan names it under `unmapped`); a light change runs the smoke spec instead. Phone-only paths run no Playwright spec, desktop-only paths no Maestro flow, unit tests no app test (the fix pass runs them), and `host/src/tui/` neither (its own tests run in the fix pass).

**Keeping it right.** A new spec or flow named after its feature is picked by name with no edit here. When a test should cover files whose names don't share its words, commit it together with them once and history picks it up. Change `RULES` when a new directory appears whose changes need a different tier, and give a rule `tags` when its paths' words can't name their Maestro flow (the remote screen's files say only `screen`, a stop word); `tools/after-change/plan-test.mjs` (run by the pre-commit hook) checks the rules (each one must match a tracked path, every Maestro flow must have a tag), the diff reading against a scratch repository, and the workflow's routing on each tier. Replay a past commit with `node tools/after-change/plan.mjs --commit <sha>` to see what it would have run.

## Skipped and known failing tests

The workflow keeps no list of its own. A spec that can't run in an agent session (one that needs macOS Accessibility, for example) skips itself in the spec with `test.skip(<condition>, '<reason>')`; the e2e agent reports a skip as `not_run` with that reason and never reruns it or argues about it. The desktop specs that drive the app through System Events (`find.spec.ts`'s three and `smoke.spec.ts`'s headless window check) carry `test.skip(!systemEventsAllowed(), ACCESSIBILITY_SKIP)`, both from `apps/desktop/e2e/system-events.ts`: they skip where the process running Playwright lacks Accessibility or Automation of System Events, and run (and fail without the grants) in CI. A spec with no marker that fails in every agent session is handled as `preexisting` below, on its one piece of evidence. A failure the change didn't cause is `preexisting` on one piece of evidence: the same spec failing in the latest `desktop-e2e` run on `dev`, or one rerun. Never more reruns, a checkout of the base or a second sandbox to prove it.

## Time limits

Every step has one, in its prompt and in the script: the plan 3 minutes, each reviewer 25, the verifier 15, each fix pass 30, the e2e walk 20 (light), 40 (standard) or 90 (full), and at least 60 when it runs the whole Playwright suite, the docs step 15. A step 5 minutes past its limit is left behind: the report lists it under `unfinished` (a review there means its findings are missing, not zero), `review-issue-pr` and `release-pr` treat such a run as unfinished (except a docs step alone: the change still ships, with its docs left stale and the report saying so), and no e2e walk starts after a fix pass that didn't finish, since it may still be editing. A plan step that doesn't answer isn't listed: the full flow runs instead and its reason says so. Every shell command has a limit too: the Bash tool's timeout in the foreground, `timeout <seconds>` around anything longer, set 10 minutes inside the step's limit (picked specs and a Maestro run at most 20 and 30 minutes, the whole suite 50 in the standard tier).

## Stopping processes

By port or PID only: `node tools/stop-port.mjs <port>` stops what listens on a port (SIGTERM, then SIGKILL after 10 s; never itself or its parents), `node tools/stop-port.mjs --sandbox` stops this worktree's `npm run dev` (its host, whose exit takes the app and the local cloud with it, and the app's DevTools port). `pkill -f <pattern>` is out: the pattern is also in the command line of the shell running it, so it kills that shell and the tool call never returns (one agent waited 7.7 hours on `pkill -f "serve --port 19398"`). `.claude/settings.json` runs `tools/hooks/bash-guard.mjs` before every Bash command in Claude Code, which refuses `pkill -f` and `pgrep -f … | kill` where a command starts (a commit message or an `echo` that only mentions them passes) and names these fixes; a pattern whose first letter is bracketed (`pkill -f "[s]erve --port 19398"`) can't match itself and passes. The same guard refuses `git commit --no-verify` and Apple builds outside `tools/xcodebuild.sh` and `build/dd` ([lint rules](clean-code.md#lint-rules)).

## Measured

On 2026-12-03, on this Mac (M-series Mac mini), headless sandbox, host built from `dev`:

| Change | Tier and e2e it gets | Before: whole suite | After: picked specs |
| --- | --- | --- | --- |
| One-file host fix (`10a5a4c6d`, 31 lines in `chat/work/dispatch.rs`) | light: one reviewer, no fix pass without a finding; `smoke`, `work` | 716 s (197 tests) | 93 s (31 tests) |
| Single-client UI fix (`7a993434d`, desktop `WorkMark`, 4 files) | standard; `loading-orb`, `smoke`, `work-row-overflow`, `work` | 716 s | 111 s (36 tests) |
| Host change (`4be1cb3ae`, 3 host files) | standard; 8 specs the history ties to them, Maestro `smoke` | 716 s | 111 s (7 of the 8 specs; `smoke` adds about 1 s) |

The whole suite also had 5 failures in the agent session, all not the change's: `find.spec.ts` (3) and the headless check in `smoke.spec.ts` need macOS Accessibility, and `command-capsules.spec.ts` waited for the 2.57.1 version bump. Before the tiers each of them was rerun and argued about; now they skip themselves or count as preexisting on one piece of evidence.

The review stage, from the run of this workflow on its own change (standard, forced): plan 8 s (Haiku), three reviewers in parallel 62 to 192 s, verifier 102 s, fix pass 341 s. A light change skips two reviewers and, with no confirmed finding, the fix pass and the verifier: about 3 minutes of review instead of about 11.

Replaying the last 40 commits on `dev` before this change (`--commit`): 7 light, 26 standard, 7 full. Of the 26 standard, 13 run picked specs (3 to 24 spec files of 114) or no app test, and 13 the whole suite (a shared component or host path, an e2e helper, or a path no spec maps to). Before the tiers every code change among them ran the whole suite (114 spec files, 197 tests) and the three-reviewer panel.
