export const meta = {
  name: 'after-change',
  description: 'Review, fix and clean up a finished code change in one pass, then end-to-end test it (docs/guides/clean-code.md)',
  whenToUse: 'After every code change of our own once its tests pass, before commit (issues and PRs from other people go through review-issue-pr, which runs this on them). Run it from the change\'s worktree. args: {change: what changed and which flows to walk, base?: git ref (default origin/dev), e2e?: "minimal" | "full", dir?: the worktree\'s path when not run from it}',
  phases: [
    { title: 'Review', detail: 'correctness, completeness and refactor reviewers at once, then one verifier that refutes the bug findings' },
    { title: 'Fix', detail: 'one agent: confirmed findings, refactors worth doing and a cleanup pass, one rebuild' },
    { title: 'E2E', detail: 'the changed flows on the real apps, once; a fixed failure is walked again alone' },
  ],
}

const input = typeof args === 'string' ? { change: args } : (args ?? {})
const change = input.change ?? 'the uncommitted and unpushed change in this worktree'
const base = input.base ?? 'origin/dev'
const e2e = input.e2e === 'full' ? 'full' : 'minimal'
// An agent's working directory resets between shell calls, so a worktree given by path is named in every command.
const where = input.dir
  ? `in the change's git worktree ${input.dir}: run every command there (\`cd ${input.dir} && …\` in each call, or \`git -C ${input.dir}\`) and use absolute paths under it`
  : 'in the current directory (the change\'s git worktree)'
const scope = `The change: ${change}
Its diff: \`git diff ${base}\` (committed and uncommitted) plus the new files \`git status --short\` lists, ${where}. Touch nothing outside that worktree and no other agent's work. Host tests run one at a time: never start a test binary several times in parallel, or several copies of the suite, not even to hunt a flake (repeat it one run after another, a few times at most).`

const FINDING = {
  type: 'object',
  properties: {
    file: { type: 'string' },
    line: { type: 'integer' },
    severity: { type: 'string', enum: ['high', 'medium', 'low'] },
    summary: { type: 'string' },
    failure_scenario: { type: 'string', description: 'concrete inputs or state and the wrong result; for a refactor, what it costs to leave as is' },
    fix: { type: 'string' },
  },
  required: ['file', 'severity', 'summary', 'failure_scenario', 'fix'],
}
const FINDINGS = { type: 'object', properties: { findings: { type: 'array', items: FINDING } }, required: ['findings'] }

const VERDICTS = {
  type: 'object',
  properties: {
    confirmed: { type: 'array', items: FINDING },
    refuted: { type: 'array', items: { type: 'object', properties: { summary: { type: 'string' }, why: { type: 'string' } }, required: ['summary', 'why'] } },
  },
  required: ['confirmed', 'refuted'],
}

const FIXED = {
  type: 'object',
  properties: {
    applied: { type: 'array', items: { type: 'string' } },
    skipped: { type: 'array', items: { type: 'object', properties: { item: { type: 'string' }, why: { type: 'string' } }, required: ['item', 'why'] } },
    tests: { type: 'string', description: 'which builds and tests ran and their result' },
  },
  required: ['applied', 'skipped', 'tests'],
}

const CHECKS = {
  type: 'object',
  properties: {
    checks: {
      type: 'array',
      items: {
        type: 'object',
        properties: {
          platform: { type: 'string' },
          flow: { type: 'string' },
          result: { type: 'string', enum: ['pass', 'fail', 'preexisting', 'not_run'], description: 'preexisting: broken the same way without this change, so not its failure' },
          detail: { type: 'string', description: 'what was seen; for fail or preexisting the symptom, for not_run why' },
        },
        required: ['platform', 'flow', 'result', 'detail'],
      },
    },
  },
  required: ['checks'],
}

// Review and verification run on Fable, whatever model started the session; agent() returns null
// when Fable fails for good (out of tokens, rate limit after retries), so that agent reruns on Opus.
const reviewAgent = async (prompt, opts) =>
  (await agent(prompt, { ...opts, model: 'fable' })) ??
  agent(prompt, { ...opts, model: 'opus', label: `${opts.label} (opus)` })

const REVIEWERS = [
  { name: 'correctness', text: 'Lens: correctness: bugs, regressions, broken edge cases, error handling, data loss, security, and compatibility with older clients and hosts (docs/reference/compatibility.md). Report only real defects with a concrete failure scenario; style nits are not findings.' },
  { name: 'completeness', text: 'Lens: completeness: every client the change should reach (iPhone, Android, desktop, terminal UI, per CLAUDE.md cross-platform rules), docs made stale by it (the user manual in web/content/docs/ too, for anything users see or do differently: docs/guides/user-docs.md), missing or weak tests, and the version bump and What\'s New rules, and every lint exception the change adds (a Rust #[expect], an eslint-disable, a swiftlint:disable, a detekt @Suppress) that meets none of the criteria in docs/guides/clean-code.md#lint-rules (its fix is changing the code). Report only real gaps; style nits are not findings.' },
  { name: 'refactor', text: 'Lens: refactor (docs/guides/clean-code.md "After every change"): responsibility splits, large files that split cleanly (no line limit), long functions, layer leaks, missed reuse, language best practices (Swift 6, Rust rust-skills, strict TypeScript, Compose). Only suggestions worth their diff.' },
]

phase('Review')
const reviews = await parallel(REVIEWERS.map((r) => () =>
  reviewAgent(`Review a code change, read-only (edit nothing). ${r.text}
${scope}
Most important first. Return an empty list when there is nothing.`,
    { label: `review:${r.name}`, phase: 'Review', schema: FINDINGS })))
const [bugs, gaps, refactors] = reviews.map((r) => r?.findings ?? [])
const found = [...bugs, ...gaps]
let confirmed = []
let refuted = []
if (found.length) {
  const verdict = await reviewAgent(`Verify review findings on a code change, read-only. For each finding, read the code and try to refute it: is the failure scenario real in this code? Default to refuted when you can't reproduce the reasoning. Merge duplicates.
${scope}
Findings:
${JSON.stringify(found, null, 2)}`, { label: 'verify', phase: 'Review', schema: VERDICTS })
  confirmed = verdict?.confirmed ?? found
  refuted = verdict?.refuted ?? []
}
log(`Review: ${found.length} found, ${confirmed.length} confirmed, ${refactors.length} refactors suggested`)

phase('Fix')
// One editor for findings, refactors and cleanup: one pass over the files and one rebuild, not three.
const fixed = await agent(`Edit the change in one pass, then rerun once the builds and tests of the parts you touched (CLAUDE.md lists each part's checks).
${scope}
1. Fix each confirmed finding: the smallest correct fix at its root cause.
${JSON.stringify(confirmed, null, 2)}
2. Apply the refactor suggestions worth their diff; skip the rest with one line why each.
${JSON.stringify(refactors, null, 2)}
3. Clean up the change's own lines (docs/guides/clean-code.md "After every change"): dead code, duplication, unclear names, comments that restate the code or no longer match it, unused imports, places an existing helper should be reused. Keep behavior identical and match the surrounding code.`,
  { label: 'fix', phase: 'Fix', schema: FIXED })

const walk = (flows, round) => agent(`End-to-end test a code change on the real apps, ${e2e} e2e as CLAUDE.md "End-to-end test every change" defines it (minimal: only this computer's platform; full: also Lima Linux and the UTM Windows VM, skipping and reporting a VM that isn't installed).
${scope}
${flows}
Walk each flow once, as a person would, until it clearly passes or fails, and note what you saw; don't explore beyond the listed flows. Drive them as docs/guides/test-stack.md says: the desktop with the whole Playwright suite (\`npm run e2e\` in apps/desktop against \`npm run dev -- --cdp\`); the phones with one Maestro run under the Maestro lock, only the flows tagged \`smoke\` plus the tags of the areas the change touches (\`--include-tags\`, \`--shard-all\`), never the whole Maestro suite for now; Computer Use (cua-driver, in the background) only for the native steps that guide lists. Add or update only the spec or flow each changed flow needs and touch no other test. Edit an existing test only for a reason that matches the behavior the change says it changes, and list each such edit with its reason in the check's evidence; without such a reason the failing test found a regression, so report it as a fail instead of changing the test. Keep it quick: short messages to bots, no sleeps or long-running tasks to stretch a turn, and when \`host/\` is unchanged start \`npm run dev\` with \`CODYNC_HOST_BIN\` pointing at an already built host instead of building one (docs/guides/dev-app.md). A failure the change didn't cause (the same without it) is \`preexisting\`, not \`fail\`. Stop the old build before installing the new one. In this worktree \`npm run dev\` in apps/desktop runs an isolated sandbox (docs/guides/dev-app.md#worktree-sandboxes); never stop or replace the shared Codync Dev, the production Codync app or another session's sandbox. In a worktree every client signs into the sandbox's Clerk test account, never the maintainer's: the sandbox runs with \`--cloud\` (without it when the change touches \`cloud/\`: the sandbox then starts its own local cloud, never \`dev-api\`, and the phones go on that cloud with the lines \`npm run dev\` prints, docs/guides/cloudflare-testing.md#which-cloud-a-change-is-tested-on), and the iPhone and Android apps are seeded with \`npm run phone-account -- --ios <udid>\` / \`-- --android <serial>\` on the worktree's test devices: the iPhone on its own simulator \`Codync <sandbox name>\`, never one signed into the maintainer's account (\`npm run dev\` prints its udid, or the command that creates it when there is none yet; \`--prune\` deletes it later), Android on the shared \`codync_worktree\` emulator, the only one that may run (never a second AVD, never \`codync_api36\`, the maintainer's), one test at a time under its lock, with \`pm clear\` and the notification grant first (docs/guides/dev-app.md#worktree-sandboxes). When done, leave this worktree's \`npm run dev\` running (it is stopped after the merge) but stop anything else you started. A change with nothing to walk (CI, tools, docs) reports one not_run check saying so.`,
  { label: `e2e:${round}`, phase: 'E2E', schema: CHECKS })

phase('E2E')
const first = await walk('Walk the flows the change touches.', 1)
let checks = first?.checks ?? []
const failures = checks.filter((c) => c.result === 'fail')
let e2eFix = null
if (failures.length) {
  e2eFix = await agent(`Fix these e2e failures in the change, the smallest correct fix at the root cause, then rerun the builds and tests the fix touches.
${scope}
${JSON.stringify(failures, null, 2)}`, { label: 'fix:e2e', phase: 'E2E', schema: FIXED })
  // Walk again only what was fixed: an unchanged change fails the same way.
  if (e2eFix?.applied.length) {
    const again = await walk(`This is the second walk, after fixes for these failures of the first. Walk only these flows:\n${JSON.stringify(failures.map((f) => `${f.platform}: ${f.flow}`), null, 2)}`, 2)
    checks = [...checks.filter((c) => c.result !== 'fail'), ...(again?.checks ?? failures)]
  }
}

return {
  review: { found: found.length, confirmed, refuted },
  fix: { refactors, ...fixed },
  e2e: { checks, fix: e2eFix },
  next: 'Unless an e2e check failed or a skipped fix matters: commit in this worktree, rebase on origin/dev (passing on the worktree is enough, even when dev has moved on: a rebase needs only its conflicts resolved and what they touched still building), fast-forward dev, push origin dev, pull dev in the main checkout; if the change touched `cloud/`, deploy it to dev right away from this worktree, now the clean tree at `origin/dev` (never the shared main checkout): go on only when `git rev-parse HEAD` equals `git rev-parse origin/dev` and `git status --porcelain -- cloud` prints nothing, else stop and report; new migrations, bindings and secrets first, then `npm run deploy:dev` in cloud/ (docs/guides/environments-and-deployment.md#releasing-cloud-changes). Only once that merge is pushed (never before, and not at all if the merge or push fails): stop this worktree\'s `npm run dev` (its Vite, Electron app, sandbox host and local cloud) and check none of it remains, then leave the worktree and, from the main checkout, delete it: `git worktree remove --force <worktree>`, `git branch -D <branch>`, then `npm run dev -- --prune` in apps/desktop (it also deletes the worktree\'s Clerk test account and simulator). The cleanup is done only when that prune exits 0; a non-zero exit (no Clerk key, Clerk unreachable) means the sandbox and its test account stayed: report the cleanup as failed with its output.',
}
