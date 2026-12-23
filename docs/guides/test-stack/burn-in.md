---
description: Read when a burn-in job fails, or to know how a changed spec or flow is repeated on its pull request.
---
# Burn-in

A pull request into `dev` that adds or edits tests runs those tests again and again, on their own, before they reach `dev`: a flaky spec that came in with its change (`fallback-reorder.spec.ts`, #1030) used to show only later, as a red check on other people's pull requests. `tools/ci-burn-in.mjs` reads the pull request's diff (the merge commit against its base) and gives `desktop-e2e.yml` and `android-e2e.yml` one or more extra jobs beside their shards, named `… · burn-in i of n`:

- **Desktop**: each changed spec 10 times (`--repeat-each=10`), with no retry, on an app slowed down through Chromium (`attach()` in `sandbox.ts` sends `Emulation.setCPUThrottlingRate`); a test gets 3 minutes there instead of 1. The repeats take the rates in `CODYNC_E2E_CPU_THROTTLE` in turn (`1,1.5,2,2.5,4`), not one high rate, since a race shows only at the speeds where its two sides meet. Measured on CI's Linux runners on 2026-12-15, ten runs a job: the `fallback-reorder.spec.ts` from before #1043 failed in 8 of 9 jobs that held one rate from 1 to 2.5 and in none of the 3 at rates 3, 4 and 6, while all 4 jobs that took the rates in turn caught it (4 to 7 failed runs each). The fixed spec and ten of eleven other specs passed every run at the same rates; the eleventh, `merged-roster.spec.ts`, was flaky in the suite too.
- **Android**: each changed flow 3 times, with no retry and no slowdown (`maestro-run.mjs --repeat 3 --retries 0`). A flow marked `# maestro-run: not in CI` is left out.
- **What counts as a changed test**: an added or edited spec or flow; a deleted one has nothing to run. A changed helper picks the tests that name it when at most three do (a flow's own `.js`, a spec's fixture); one more tests share (`sandbox.ts`, `fixture-command.ts`, a subflow) is left to the whole suite, which runs on the same pull request anyway: burning in a hundred specs would take hours and tell little about the change.

What fits, what the result means and what it costs: [limits and result](burn-in/limits.md).
