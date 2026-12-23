---
description: Read to see which specs, flows and pictures an after-code-change run takes from a tool, and why not more.
---
# E2e checks by tool

| Tool | In every `after-code-change` e2e | Why |
| --- | --- | --- |
| Playwright | The specs [the plan](../../after-code-change.md#how-tests-are-picked) picks from the diff (`npm run e2e -- <specs>`); the whole suite (`npm run e2e`) only in the full tier | The whole suite took most of a run (62% of its time in Nov 2026); a change's own specs catch its regressions, and CI runs the suite on pull requests that change the desktop app or the host, and nightly on `dev`. |
| Maestro | Only the flows tagged `smoke` plus the tags the plan picks for the areas the change touches: `node tools/maestro-run.mjs --tags smoke,<area>,…` (no Maestro run for a change that reaches no phone flow) | A flow takes 6–12 s and the computer has [room for a few phones](../maestro/several-runs.md), so a long run holds up the other worktrees. |
| Maestro, whole suite | CI: Android on every pull request and push to `dev` that touches the phones, their flows or the host; the iPhone on the release pull request into `main`; both every night | Every flow CI can run, with Android's instrumented suite and the iPhone's Kit tests ([phones in CI](../phones-in-ci.md)). |
| Computer Use | Only the changed flows' native steps | The slowest, and it holds the one screen and cursor. |
| UI screenshots | The iPhone's, on a Mac, when the pull request's comment asks for them; CI pictures the desktop's and Android's main screens before and after every push that can change one. The agent running the pull request explains the differences ([UI screenshots](../../ui-screenshots.md)); `node tools/ui-screenshots/run.mjs <desktop\|android\|ios>` draws any of them here | A flow says whether the app works, not whether a page the change never meant to touch looks different. |

Every Maestro flow carries `tags` in its header: one tag per area, named after the feature (`onboarding`, `pairing`, `composer`, …), and `smoke` on the few flows that guard the core path. `tools/after-code-change/plan.mjs` picks the area tags from the diff ([how](../../after-code-change.md#how-tests-are-picked)); a change it can't map to an area runs `smoke` only.
