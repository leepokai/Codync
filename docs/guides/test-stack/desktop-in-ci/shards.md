---
description: Read to find a failed desktop shard's traces and logs, or when its test account or window size matters.
---
# A shard of the desktop e2e

**Its account.** A shard of this repository's own runs signs its sandbox into a Clerk test account on the dev cloud (`--cloud`), with the `CODYNC_CLERK_SECRET_KEY` repository secret ([secrets](../../../reference/secrets.md#github-actions-leepokaicodync)); a run from a fork or Dependabot gets no key, so its sandbox is in no account and the specs that need one skip themselves. With a key, each shard first checks that the app really signed in (`signed-in.spec.ts`), so a broken sign-in fails the run instead of skipping those specs. The shard checks out into `ci-<run>-<attempt>-<shard>` (`ci-<run>-<attempt>-w<shard>` on Windows), which names its sandbox and so its account, and deletes the account when it ends; `npm run dev -- --prune` elsewhere leaves a `sandbox-ci-*` account alone for two hours, and deletes one a run failed to delete after that.

**Its result.** Every shard, passed or not, writes its result to its job summary (`tools/ci-e2e-summary.mjs`, from Playwright's JSON report, in a step that runs even when the tests didn't): one ✅ line with its counts, or a table of the failed tests with their file, line and first error line, so a failure shows on the pull request's checks page without opening the log; a spec that passed on its retry is listed as flaky, a shard that stopped before reporting (the sandbox never started) says so, and a shard whose tests all passed but whose job failed or was cancelled anyway (a step that writes no report, a timeout) shows ⚠️ instead of ✅.

A shard that fails also prints the sandbox log and the host log's last 200 lines and uploads its Playwright report, the failed specs' traces and both logs (artifact `desktop-e2e-report-<shard>`, `…-<shard>w` on Windows).

The built host is kept 7 days (artifact `desktop-e2e-host`, `desktop-e2e-hostw` on Windows), so "Re-run failed jobs" reruns a shard on it within a week; later, "Re-run all jobs" builds it again.

Each spec has to pass on a fresh sandbox, whichever specs ran before it in its shard.

**Its window.** A macOS runner's screen (about 1024 × 768; a Linux run's Xvfb screen is 1920 × 1080 and fits it) is smaller than the app's default window: `window-minimum.spec.ts` leaves the window at the size the screen allows, so the specs after it in its shard run in a 1024 × 674 window; the other shard keeps the size the sandbox opens with.
