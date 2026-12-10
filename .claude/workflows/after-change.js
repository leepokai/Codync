export const meta = {
  name: 'after-change',
  description: 'Review, fix and clean up a finished code change, then end-to-end test what it touches and bring the docs it made stale in step, at the tier its diff calls for (docs/guides/after-change-tiers.md)',
  whenToUse: 'After every code change of our own once its tests pass, before commit (issues and PRs from other people go through review-issue-pr, which runs this on them). Run it from the change\'s worktree. args: {change: what changed and which flows to walk, base?: git ref (default origin/dev), tier?: "light" | "standard" | "full" (forces the tier; by default tools/after-change/plan.mjs picks it from the diff), atLeast?: the lowest tier to run, dir?: the worktree\'s path when not run from it}',
  phases: [
    { title: 'Plan', detail: 'tools/after-change/plan.mjs picks the tier and the e2e tests from the diff' },
    { title: 'Review', detail: 'light: one reviewer; standard and full: correctness, completeness and refactor reviewers; then one verifier that refutes the findings' },
    { title: 'Fix', detail: 'one agent: confirmed findings, refactors worth doing and a cleanup pass, one rebuild (light: only when a finding is confirmed)' },
    { title: 'E2E', detail: 'the picked Playwright specs and Maestro tags (the whole suite only in the full tier), once; a fixed failure is walked again alone' },
    { title: 'Docs', detail: 'one agent brings docs/, the user manual, What\'s New and CLAUDE.md/AGENTS.md pointers in step with the final diff and commits them (skipped for a docs-only diff; Sonnet in the light tier)' },
  ],
}

const input = typeof args === 'string' ? { change: args } : (args ?? {})
const change = input.change ?? 'the uncommitted and unpushed change in this worktree'
const base = input.base ?? 'origin/dev'
const TIERS = ['light', 'standard', 'full']
for (const t of [input.tier, input.atLeast]) {
  if (t !== undefined && !TIERS.includes(t)) throw new Error(`tier and atLeast take one of ${TIERS.join(', ')}`)
}
// An agent's working directory resets between shell calls, so a worktree given by path is named in every command.
const cd = input.dir ? `cd ${input.dir} && ` : ''
const where = input.dir
  ? `in the change's git worktree ${input.dir}: run every command there (\`cd ${input.dir} && …\` in each call, or \`git -C ${input.dir}\`) and use absolute paths under it`
  : 'in the current directory (the change\'s git worktree)'
// Every step has a time limit, and so does every command in it: a hung command once held a run for 7.7 hours.
const shell = (minutes) => `Time limit: finish within ${minutes} minutes; when it runs out, stop and return what you have, saying what didn't finish. Every shell command has a limit too: run it in the foreground with the Bash tool's timeout (10 minutes at most), and a longer one (a build, a test suite) as \`timeout <seconds> <command>\`; never wait without a limit (no open-ended \`sleep\` loops, \`tail -f\` or \`wait\`). Stop a process only by its port or PID: \`node tools/stop-port.mjs <port>\` or \`kill <pid>\` of a process you started; never \`pkill -f\` or \`pgrep -f … | xargs kill\`, whose pattern also matches the shell running it (a Claude Code hook refuses them).`
const scope = `The change: ${change}
Its diff: \`git diff ${base}\` (committed and uncommitted) plus the new files \`git status --short\` lists, ${where}. Touch nothing outside that worktree and no other agent's work. Host tests run one at a time: never start a test binary several times in parallel, or several copies of the suite, not even to hunt a flake (repeat it one run after another, a few times at most).`

// Minutes per step. The e2e limit grows with the tier, and with the whole suite: it alone takes about 45 minutes.
const LIMITS = { plan: 3, review: 25, verify: 15, fix: 30, e2e: { light: 20, standard: 40, full: 90 }, wholeSuite: 60, docs: 15 }

// Steps that passed their limit or returned nothing: the report lists them, and callers treat them as unfinished.
const unfinished = []
// The script has no clock of its own when the runner gives it none; then the prompt's limit is the only one. A step
// left behind may still run, so nothing that would race it (an e2e walk after a fix pass) starts after it.
const withLimit = (minutes, label, work) => {
  const noted = (result) => {
    if (result == null && !unfinished.includes(label)) unfinished.push(label)
    return result
  }
  if (typeof setTimeout !== 'function') return Promise.resolve(work).then(noted)
  let timer
  const late = new Promise((done) => {
    timer = setTimeout(() => {
      log(`${label} passed its ${minutes}-minute limit; going on without it`)
      done(null)
    }, (minutes + 5) * 60_000)
  })
  return Promise.race([work, late]).finally(() => clearTimeout(timer)).then(noted)
}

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

const PLAN = {
  type: 'object',
  properties: {
    tier: { type: 'string', enum: TIERS },
    reasons: { type: 'array', items: { type: 'string' } },
    review: { type: 'string', enum: ['single', 'panel'] },
    docsOnly: { type: 'boolean' },
    e2e: {
      type: 'object',
      properties: {
        walk: { type: 'boolean' },
        platforms: { type: 'string', enum: ['this', 'all'] },
        wholeSuite: { type: 'boolean' },
        specs: { type: 'array', items: { type: 'string' } },
        maestro: { type: 'array', items: { type: 'string' } },
      },
      required: ['walk', 'platforms', 'wholeSuite', 'specs', 'maestro'],
    },
  },
  required: ['tier', 'reasons', 'review', 'e2e'],
}

// When the plan script can't run, the change gets today's full flow: never less checking than it may need.
const FALLBACK = {
  tier: 'full',
  reasons: ['the plan script did not answer: full flow'],
  review: 'panel',
  e2e: { walk: true, platforms: 'this', wholeSuite: true, specs: [], maestro: ['smoke'] },
}

phase('Plan')
const flags = [input.tier ? `--tier ${input.tier}` : '', input.atLeast ? `--at-least ${input.atLeast}` : ''].filter(Boolean).join(' ')
const planPrompt = `Run this one command and return the JSON it prints, field for field (copy every spec and tag exactly; add nothing):
\`${cd}timeout 120 node tools/after-change/plan.mjs --base ${base}${flags ? ` ${flags}` : ''}\`
If it fails, return this JSON with the error as the only reason: ${JSON.stringify(FALLBACK)}`
const planned = (await withLimit(LIMITS.plan, 'plan', agent(planPrompt, { label: 'plan', phase: 'Plan', schema: PLAN, model: 'haiku', effort: 'low' }))) ?? FALLBACK
const tier = planned.tier
log(`Tier: ${tier}. ${planned.reasons.join(' ')}`)

// Review and verification run on Fable, whatever model started the session; agent() returns null
// when Fable fails for good (out of tokens, rate limit after retries), so that agent reruns on Opus.
const reviewAgent = async (prompt, opts) =>
  (await agent(prompt, { ...opts, model: 'fable' })) ??
  agent(prompt, { ...opts, model: 'opus', label: `${opts.label} (opus)` })

const LENSES = {
  correctness: 'correctness: bugs, regressions, broken edge cases, error handling, data loss, security, and compatibility with older clients and hosts (docs/reference/compatibility.md). Report only real defects with a concrete failure scenario; style nits are not findings.',
  completeness: `completeness: every client the change should reach (iPhone, Android, desktop, terminal UI, per CLAUDE.md cross-platform rules), missing or weak tests, the version bump rule, and every lint exception the change adds (a Rust #[expect], an eslint-disable, a swiftlint:disable, a detekt @Suppress) that meets none of the criteria in docs/guides/clean-code.md#lint-rules (its fix is changing the code). Report only real gaps; style nits are not findings. ${planned.docsOnly ? 'Also docs made stale by it (other guides, CLAUDE.md and AGENTS.md pointers, the user manual): a docs-only diff gets no Docs step.' : 'Stale docs, the user manual and What\'s New notes are not findings here: the Docs step after the e2e walk updates them.'}`,
  refactor: 'refactor (docs/guides/clean-code.md "After every change"): responsibility splits, large files that split cleanly (no line limit), long functions, layer leaks, missed reuse, language best practices (Swift 6, Rust rust-skills, strict TypeScript, Compose). Only suggestions worth their diff.',
}
// A light change gets one reviewer with every lens; standard and full get one reviewer per lens.
const REVIEWERS = planned.review === 'single'
  ? [{ name: 'all', text: `Lenses, all three, most important first: ${Object.values(LENSES).join(' Also ')}` }]
  : Object.entries(LENSES).map(([name, text]) => ({ name, text: `Lens: ${text}` }))

phase('Review')
const reviews = await parallel(REVIEWERS.map((r) => () =>
  withLimit(LIMITS.review, `review:${r.name}`, reviewAgent(`Review a code change, read-only (edit nothing). ${r.text}
${scope}
${shell(LIMITS.review)}
Most important first. Return an empty list when there is nothing.`,
    { label: `review:${r.name}`, phase: 'Review', schema: FINDINGS }))))
const byName = Object.fromEntries(REVIEWERS.map((r, i) => [r.name, reviews[i]?.findings ?? []]))
const refactors = byName.refactor ?? []
const found = [...(byName.correctness ?? []), ...(byName.completeness ?? []), ...(byName.all ?? [])]
let confirmed = []
let refuted = []
if (found.length) {
  const verdict = await withLimit(LIMITS.verify, 'verify', reviewAgent(`Verify review findings on a code change, read-only. For each finding, read the code and try to refute it: is the failure scenario real in this code? Default to refuted when you can't reproduce the reasoning. Merge duplicates.
${scope}
${shell(LIMITS.verify)}
Findings:
${JSON.stringify(found, null, 2)}`, { label: 'verify', phase: 'Review', schema: VERDICTS }))
  confirmed = verdict?.confirmed ?? found
  refuted = verdict?.refuted ?? []
}
log(`Review: ${found.length} found, ${confirmed.length} confirmed, ${refactors.length} refactors suggested`)

phase('Fix')
// One editor for findings, refactors and cleanup: one pass over the files and one rebuild, not three.
// A light change was tested before the workflow started, so it gets an editor only for a confirmed finding.
let fixed = null
if (tier !== 'light' || confirmed.length) {
  fixed = await withLimit(LIMITS.fix, 'fix', agent(`Edit the change in one pass, then rerun once only the tests of what you touched: the pull request's CI runs every full check.
${scope}
${shell(LIMITS.fix)}
1. Fix each confirmed finding: the smallest correct fix at its root cause.
${JSON.stringify(confirmed, null, 2)}
2. Apply the refactor suggestions worth their diff; skip the rest with one line why each.
${JSON.stringify(refactors, null, 2)}
3. Clean up the change's own lines (docs/guides/clean-code.md "After every change"): dead code, duplication, unclear names, comments that restate the code or no longer match it, unused imports, places an existing helper should be reused. Keep behavior identical and match the surrounding code.`,
    { label: 'fix', phase: 'Fix', schema: FIXED }))
}

const { e2e } = planned
const e2eMinutes = e2e.wholeSuite ? Math.max(LIMITS.e2e[tier], LIMITS.wholeSuite) : LIMITS.e2e[tier]
// Each command ends well inside the step's limit, so the step reports instead of being left behind.
const commandSeconds = (e2eMinutes - 10) * 60
const platformsText = e2e.platforms === 'all'
  ? 'This computer\'s platform, then Lima Linux (`codync-linux`, holding its lock while it runs: docs/guides/dev-app.md#worktree-sandboxes) and the UTM Windows VM (docs/guides/windows-testing.md), skipping and reporting a VM that isn\'t installed.'
  : 'Only this computer\'s platform.'
const desktopText = e2e.wholeSuite
  ? `Desktop: the whole Playwright suite, \`timeout ${commandSeconds} npm run e2e\` in apps/desktop.`
  : e2e.specs.length
    ? `Desktop: only these Playwright specs, \`timeout ${Math.min(commandSeconds, 1200)} npm run e2e -- ${e2e.specs.join(' ')}\` in apps/desktop, plus any spec you add for a changed flow; no other spec.`
    : 'Desktop: no Playwright spec (the change reaches no desktop view).'
const remoteScreenText = e2e.maestro.includes('remote-screen')
  ? ' The `remote-screen` flow needs the stand-in screen helper on the sandbox\'s `screen.sock` and `-e HOST_PORT=… -e HOST_TOKEN=…`, as the top of apps/maestro/remote-screen.yaml says.'
  : ''
const phonesText = e2e.maestro.length
  ? `Phones: sign the worktree's simulator and the emulator in and pair them with the sandbox first (below), then \`timeout ${Math.min(commandSeconds, 1800)} node tools/maestro-run.mjs --tags ${e2e.maestro.join(',')}\`: it takes the Maestro lock, gives each flow the sandbox's HOST_PORT/HOST_TOKEN and the stand-in agents its header names (split into several Maestro runs where flows need different ones), and runs the flows that clear the apps' state (\`smoke\`: welcome, continue-without-account) last, since they sign the phones out; never the whole Maestro suite, and never one \`maestro --include-tags\` run mixing them.${remoteScreenText}`
  : 'Phones: no Maestro run (the change reaches no phone flow).'

const walk = (flows, round) => withLimit(e2eMinutes, `e2e:${round}`, agent(`End-to-end test a code change on the real apps. The tier is ${tier} (docs/guides/after-change-tiers.md); tools/after-change/plan.mjs picked the tests from the diff: ${planned.reasons.join(' ')}
${scope}
${shell(e2eMinutes)}
${flows}
${platformsText}
${desktopText}
${phonesText}
Computer Use (cua-driver, in the background) only for the native steps docs/guides/test-stack.md lists, and only for a changed flow that needs one.
Walk each flow once, as a person would, until it clearly passes or fails, and note what you saw; don't explore beyond the listed flows and tests. A spec that skips itself (its own \`test.skip\` with a reason, such as one that needs macOS Accessibility in an agent session) is a not_run check with that reason: never rerun it or argue about it. A failure the change didn't cause is \`preexisting\`, not \`fail\`: show it with one piece of evidence, either the same spec failing in the latest desktop-e2e run on dev (\`gh run list --workflow desktop-e2e.yml --branch dev --limit 3\`) or a single rerun; never rerun it more than once, check out the base, or start a second sandbox to prove it. Add or update only the spec or flow each changed flow needs and touch no other test. Edit an existing test only for a reason that matches the behavior the change says it changes, and list each such edit with its reason in the check's evidence; without such a reason the failing test found a regression, so report it as a fail instead of changing the test. Keep it quick: short messages to bots, no sleeps or long-running tasks to stretch a turn, and when \`host/\` is unchanged start \`npm run dev\` with \`CODYNC_HOST_BIN\` pointing at an already built host instead of building one (docs/guides/dev-app.md). Stop the old build before installing the new one. In this worktree \`npm run dev\` in apps/desktop runs an isolated sandbox (docs/guides/dev-app.md#worktree-sandboxes); never stop or replace the shared Codync Dev, the production Codync app or another session's sandbox. In a worktree every client signs into the sandbox's Clerk test account, never the maintainer's: the sandbox runs with \`--cloud\` (without it when the change touches \`cloud/\`: the sandbox then starts its own local cloud, never \`dev-api\`, and the phones go on that cloud with the lines \`npm run dev\` prints, docs/guides/cloudflare-testing.md#which-cloud-a-change-is-tested-on), and the iPhone and Android apps are seeded with \`npm run phone-account -- --ios <udid>\` / \`-- --android <serial>\` on the worktree's test devices: the iPhone on its own simulator \`Codync <sandbox name>\`, never one signed into the maintainer's account (\`npm run dev\` prints its udid, or the command that creates it when there is none yet; \`--prune\` deletes it later), Android on the shared \`codync_worktree\` emulator, the only one that may run (never a second AVD, never \`codync_api36\`, the maintainer's), one test at a time under its lock, with \`pm clear\` and the notification grant first (docs/guides/dev-app.md#worktree-sandboxes). When done, leave this worktree's \`npm run dev\` running (it is stopped after the merge) but stop anything else you started.`,
  { label: `e2e:${round}`, phase: 'E2E', schema: CHECKS }))

phase('E2E')
let checks = []
let e2eFix = null
if (unfinished.includes('fix')) {
  checks = [{ platform: 'any', flow: 'e2e', result: 'not_run', detail: 'The fix pass did not finish within its limit and may still be editing the worktree: no e2e on a change in flux.' }]
} else if (!e2e.walk) {
  const ownChecks = fixed ? 'ran in the fix pass' : 'are the ones that passed before the workflow started'
  checks = [{ platform: 'any', flow: 'nothing to walk', result: 'not_run', detail: `The change reaches no app (${planned.reasons.join(' ')}); its own checks ${ownChecks}.` }]
} else {
  const first = await walk('Walk the flows the change touches with the tests below.', 1)
  checks = first?.checks ?? [{ platform: 'any', flow: 'e2e', result: 'not_run', detail: `The e2e agent returned nothing within its ${e2eMinutes}-minute limit.` }]
  const failures = checks.filter((c) => c.result === 'fail')
  if (failures.length) {
    e2eFix = await withLimit(LIMITS.fix, 'fix:e2e', agent(`Fix these e2e failures in the change, the smallest correct fix at the root cause, then rerun the builds and tests the fix touches.
${scope}
${shell(LIMITS.fix)}
${JSON.stringify(failures, null, 2)}`, { label: 'fix:e2e', phase: 'E2E', schema: FIXED }))
    // Walk again only what was fixed: an unchanged change fails the same way.
    if (e2eFix?.applied.length) {
      const again = await walk(`This is the second walk, after fixes for these failures of the first. Walk only these flows and their tests:\n${JSON.stringify(failures.map((f) => `${f.platform}: ${f.flow}`), null, 2)}`, 2)
      checks = [...checks.filter((c) => c.result !== 'fail'), ...(again?.checks ?? failures)]
    }
  }
}

const DOCS = {
  type: 'object',
  properties: {
    status: { type: 'string', enum: ['updated', 'none'] },
    files: { type: 'array', items: { type: 'string' }, description: 'the doc files edited' },
    commit: { type: 'string', description: 'the docs commit, when status is updated' },
    why: { type: 'string', description: 'what was checked; for none, why no doc needed a change' },
  },
  required: ['status', 'files', 'why'],
}

phase('Docs')
// Last, so it describes the code as fixed and walked. A change still in flux gets no docs commit; nor does a diff of
// docs alone, which is its own docs update.
const docsSkip = unfinished.includes('fix') ? 'the fix pass did not finish: the change may still move'
  : checks.some((c) => c.result === 'fail') ? 'an e2e check failed: the change will change again'
    : planned.docsOnly ? 'the diff is docs only: it is its own docs update'
      : null
const docs = docsSkip ? { status: 'skipped', why: docsSkip } : await withLimit(LIMITS.docs, 'docs', agent(`Bring the docs in step with a finished change: the last step, after its review, fix pass and e2e walk.
${scope}
${shell(LIMITS.docs)}
Read the diff, then find what it made stale (docs/README.md is the index; grep docs/ and web/content/docs/ for the names, settings, files, commands and behavior the diff touches) and update it in this worktree:
1. docs/: every sentence the change made wrong; a plan in docs/plans/ part of which the change builds: mark that part Built and drop "next" / "proposed" for it.
2. The user manual, for anything users see or do differently: its page in web/content/docs/ (docs/guides/user-docs.md maps pages to their sources and gives the writing rules; a feature no page covers gets a new page and its web/app/docs/pages.ts entry). Then \`timeout 300 npm run check:docs\` in web/.
3. What's New, when apps/ios/ or apps/android/ changed in a way their users notice: that version's section (the version tools/bump-version.py set) in apps/ios/WhatsNew.md and apps/android/WhatsNew.md, zh-Hant and en-US (CLAUDE.md "Versioning").
4. CLAUDE.md and AGENTS.md: only a pointer to a file that moved or a rule the change made wrong, keeping both short (CLAUDE.md "Keeping this file short").
Check every sentence you write against the code in this worktree, not against the change's description, and write nothing about code you haven't read. Edit only those doc files, never code or tests. Commit only the files you edited, as one \`docs: …\` Conventional Commit (\`git add\` them, then \`git commit -m … -- <those paths>\`, so every other change stays as it is; the pre-commit hook runs, never \`--no-verify\`). When nothing is stale, edit nothing and return status none, naming the docs you checked.`,
  { label: 'docs', phase: 'Docs', schema: DOCS, ...(tier === 'light' ? { model: 'sonnet', effort: 'low' } : {}) }))

return {
  plan: { tier, reasons: planned.reasons, e2e },
  review: { found: found.length, confirmed, refuted },
  fix: fixed
    ? { refactors, ...fixed }
    : { refactors, skipped: unfinished.includes('fix') ? 'the fix pass did not finish within its limit' : 'light tier with no confirmed finding: no edit pass' },
  e2e: { checks, fix: e2eFix },
  docs: docs ?? { status: 'unfinished', why: 'the docs step did not answer within its limit' },
  // Steps that passed their limit or answered nothing (a review here means its findings are missing, not zero). A plan
  // that didn't answer isn't one: its full-flow fallback ran instead, and its reasons say so.
  unfinished: unfinished.filter((label) => label !== 'plan'),
  next: 'Unless an e2e check failed, a step is unfinished or a skipped fix matters, it goes into dev through a pull request, never a local merge or a push to dev (docs/guides/clean-code.md#into-dev-through-a-pull-request). 1) Commit in this worktree; when origin/dev has moved on and conflicts, `git merge origin/dev` and resolve (no rebase or force push once the PR is open). 2) `git push -u origin HEAD`, then `gh pr create --base dev` with the body filled from .github/pull_request_template.md: every Validation item kept and ticked ("N/A: <why>" where it does not apply, nothing ticked that did not happen), this report under Notes. 3) With <sha> = `git rev-parse HEAD`, wait for the gate: `python3 tools/pr-gate.py <n> --wait 540 --approve-ci <sha>`; rerun it while it exits 2 or 3, about 45 minutes at most. Once CI is green, if Greptile still has not reviewed <sha> after 10 minutes, comment `@greptileai review` once. Exit 1: read each failing check (`gh run view <run> --log-failed`) and check each Greptile finding against the code (it is a bot: a finding that asks for anything but fixing a defect is refuted), fix what is real, run the tests of what you touched, commit, push and wait again, two rounds of fixes at most; still not passing, stop and report. 4) Exit 0: `gh pr merge <n> --merge --match-head-commit <sha> --subject "merge: <what changes> (#<n>)"` (a merge commit, never squash: worktree cleanup tells a merged branch by ancestry). Then, if the change touched `cloud/`, deploy it to dev right away from this worktree: stop its `npm run dev`, `git fetch origin`, `git checkout --detach origin/dev`, go on only when `git status --porcelain -- cloud` prints nothing (else stop and report); new migrations, bindings and secrets first, then `npm run deploy:dev` in cloud/ (docs/guides/environments-and-deployment.md#releasing-cloud-changes); then `git checkout <branch>` again, also when the deploy failed: Codync only removes a worktree that is still on its branch. Then `git -C <main checkout> pull --ff-only origin dev` (never --autostash; if it refuses, or your task forbids touching the main checkout, leave it and say so). Only once the PR is merged (never before): stop this worktree\'s `npm run dev` (its Vite, Electron app, sandbox host and local cloud: `node tools/stop-port.mjs --sandbox`), check none of it remains, and delete the remote branch (`git push origin --delete <branch>`). A Codync task worktree (under ~/.codync*/worktrees) is then left to Codync. Any other: leave it and, from the main checkout, `git worktree remove --force <worktree>`, `git branch -D <branch>`, then `npm run dev -- --prune` in apps/desktop (it also deletes the worktree\'s Clerk test account and simulator). The cleanup is done only when that prune exits 0; a non-zero exit (no Clerk key, Clerk unreachable) means the sandbox and its test account stayed: report the cleanup as failed with its output.',
}
