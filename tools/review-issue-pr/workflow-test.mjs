// Self-check for the review-issue-pr workflow's routing, with canned agent results: node tools/review-issue-pr/workflow-test.mjs
import { readFileSync } from 'node:fs'
import { planItem } from './plan.mjs'

const src = readFileSync(new URL('../../.claude/workflows/review-issue-pr.js', import.meta.url), 'utf8')
  .replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', 'workflow', src)

// Runs the workflow; each agent label gets the answer of the longest key it starts with (a function sees the prompt).
const run = async (args, answers) => {
  const calls = []
  const prompts = {}
  const models = {}
  const agent = async (prompt, opts) => {
    calls.push(opts.label)
    prompts[opts.label] = prompt
    models[opts.label] = opts.model
    const key = Object.keys(answers).filter((k) => opts.label.startsWith(k)).sort((a, b) => b.length - a.length)[0]
    const a = key ? answers[key] : null
    return typeof a === 'function' ? a(prompt, opts) : a
  }
  const parallel = (thunks) => Promise.all(thunks.map((t) => t().catch(() => null)))
  const passed = {}
  const workflow = async (name, a) => { calls.push(`workflow:${name}:${a.dir}`); prompts[`workflow:${name}`] = a.change; passed[name] = a; return answers.codeChange }
  const r = await body(args, agent, parallel, () => {}, () => {}, workflow)
  return { results: r.results, outcome: r.results.map((x) => x.outcome).join(','), calls, prompts, models, passed, ran: (p) => calls.some((c) => c.startsWith(p)) }
}

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }

const head = 'a'.repeat(40)
const facts = { title: 't', author: 'someone', external: true, head_sha: head, head_ref: 'fix/x', base: 'dev', cross_repository: true, maintainer_can_modify: true }
const clean = { verdict: 'clean', findings: [], checked: 'x', facts }
const bug = { kind: 'bug_fix', approach: 'sound', deviations: [], excessive_reasons: [], status: 'open', contribution: 'real', reasons: '', author_owes: [], summary: 's' }
const feature = { ...bug, kind: 'feature', excessive_reasons: ['feature'] }
const real = { problem: 'real', evidence: 'e', test: 't', nothing_to_walk: false, pr_fixes_it: 'yes', greptile_ok: false, blocked: 'none', worktree: '/w', branch: 'pr-1' }
const ac = { review: { fixed: [] }, e2e: { checks: [{ result: 'pass' }], fixes: [] }, blocked: null, next: 'handoff' }
const drafts = { drafts: [{ on: '#1', as: 'comment', text: 'x' }], cleanup: '' }
const merged = { status: 'merged', commit: 'm', detail: '' }
const ours = { applied: ['bounded the retries'], skipped: [], tests: 'ok' }
const pr = { 'security:': clean, 'judge:': bug, 'confirm:': real, 'fix:': ours, codeChange: ac, 'ship:': merged, 'drafts:': drafts }

// A routine bug-fix PR: Greptile low at first, its findings fixed, merged on round 2 with the merge pinned to a sha.
let ships = 0
let x = await run('pr 1', { ...pr, 'fix:gate:': { applied: ['f'], skipped: [], tests: 'ok' },
  'ship:': () => (++ships === 1 ? { status: 'not_ready', commit: 'c1', findings: ['f'], detail: '' } : merged) })
check(x.outcome === 'merged' && x.ran('fix:gate:'), `bug-fix PR merges after a gate fix: ${x.outcome}`)
check(x.passed['code-change'].ship === false && x.models['fix:gate:pr#1'] === 'opus', 'code-change opens no pull request of its own, and gate fixes never run on Fable')
check(x.passed['code-change'].atLeast === 'standard' && !x.passed['code-change'].tier, `other people's changes get at least the standard tier: ${x.passed['code-change'].atLeast}`)
check(x.prompts['ship:pr#1:2'].includes('--match-head-commit') && x.prompts['ship:pr#1:2'].includes('c1'), 'round 2 pins the merge and accepts our push')
check(!x.ran('fix:pr#1'), 'a sound PR gets no fix pass before code-change')

// Anything beyond a routine bug fix asks before any worktree or app run.
x = await run('pr 2', { ...pr, 'judge:': feature })
check(x.outcome === 'ask' && !x.ran('confirm:') && !x.ran('workflow:'), `feature asks first: ${x.outcome}`)
x = await run('pr 11', { ...pr, 'judge:': { ...bug, contribution: 'farming' } })
check(x.outcome === 'ask' && !x.ran('confirm:'), `farming asks: ${x.outcome}`)
x = await run({ items: 'pr 2', approved: [2] }, { ...pr, 'judge:': feature })
check(x.outcome === 'changes', `approved feature below Greptile 4 asks for changes: ${x.outcome}`)

// Security: a stop, a lens that died, or lenses that read different heads stop the item before anything runs.
x = await run('pr 3', { ...pr, 'security:injection': { ...clean, verdict: 'stop' } })
check(x.outcome === 'stop' && !x.ran('judge:') && !x.ran('confirm:'), `injection stops: ${x.calls}`)
x = await run('pr 4', { ...pr, 'security:injection': null })
check(x.outcome === 'stop' && !x.ran('judge:'), 'missing lens stops')
x = await run('pr 12', { ...pr, 'security:injection': { ...clean, facts: { ...facts, head_sha: 'b'.repeat(40) } } })
check(x.outcome === 'stop' && !x.ran('judge:'), 'lenses on different heads stop')
x = await run('pr 13', { ...pr, 'security:': { ...clean, facts: { ...facts, head_sha: undefined } } })
check(x.outcome === 'stop', 'a PR without a head sha stops')

// Only PRs into dev: the maintainer's release PR stops; an external PR into main goes on (and is retargeted).
x = await run('pr 14', { ...pr, 'security:': { ...clean, facts: { ...facts, base: 'main', external: false } } })
check(x.outcome === 'stop' && !x.ran('judge:'), `maintainer PR into main stops: ${x.outcome}`)
x = await run('pr 15', { ...pr, 'security:': { ...clean, facts: { ...facts, base: 'main' } } })
check(x.outcome === 'merged' && x.prompts['confirm:pr#15'].includes('--base dev'), `external PR into main is retargeted: ${x.outcome}`)

// Confirm blockers: only a dev conflict is the author's; our leftover work and a moved head keep the worktree.
x = await run('pr 7', { ...pr, 'confirm:': { ...real, blocked: 'head_moved' } })
check(x.outcome === 'unfinished' && !x.ran('drafts:'), `head moved: ${x.outcome}`)
x = await run('pr 16', { ...pr, 'confirm:': { ...real, blocked: 'leftover_work', detail: 'uncommitted fixes' } })
check(x.outcome === 'unfinished' && !x.ran('drafts:') && x.results[0].why === 'uncommitted fixes', `leftover work is kept: ${x.outcome}`)
x = await run('pr 17', { ...pr, 'confirm:': { ...real, blocked: 'conflict' } })
check(x.outcome === 'changes' && x.prompts['drafts:pr#17'].includes('git worktree remove'), `dev conflict asks for changes: ${x.outcome}`)

// A same-repo branch reports maintainerCanModify false but takes our pushes.
const sameRepo = { ...clean, facts: { ...facts, cross_repository: false, maintainer_can_modify: false } }
x = await run('pr 18', { ...pr, 'security:': sameRepo, 'judge:': { ...bug, approach: 'needs_changes' } })
check(x.outcome === 'merged' && x.ran('fix:pr#18'), `same-repo PR needing edits merges after our fix pass: ${x.outcome}`)
x = await run('pr 19', { ...pr, 'security:': { ...clean, facts: { ...facts, maintainer_can_modify: false } }, 'judge:': { ...bug, approach: 'needs_changes' } })
check(x.outcome === 'changes', `fork we can't push to asks for changes: ${x.outcome}`)
x = await run('pr 31', { ...pr, 'confirm:': { ...real, pr_fixes_it: 'partly' } })
check(x.outcome === 'merged' && x.calls.indexOf('fix:pr#31') > -1 && x.calls.indexOf('fix:pr#31') < x.calls.findIndex((c) => c.startsWith('workflow:')), `a partial fix is finished by us before code-change: ${x.outcome}`)
x = await run({ items: 'pr 32', approved: [32] }, { ...pr, 'judge:': { ...feature, approach: 'needs_changes' }, 'confirm:': { ...real, greptile_ok: true } })
check(x.outcome === 'changes' && !x.ran('fix:pr'), `approved feature needing edits goes back to its author: ${x.outcome}`)
const deviation = [{ rule: 'docs kept current', where: 'docs/x.md', why: 'stale' }]
x = await run('pr 34', { ...pr, 'judge:': { ...bug, deviations: deviation } })
check(x.outcome === 'merged' && x.ran('fix:pr#34') && x.prompts['fix:pr#34'].includes('stale'), `a sound bug fix with rule breaks gets our fix pass: ${x.outcome}`)
x = await run({ items: 'pr 35', approved: [35] }, { ...pr, 'judge:': { ...feature, deviations: deviation }, 'confirm:': { ...real, greptile_ok: true } })
check(x.outcome === 'changes' && !x.ran('fix:pr'), `approved feature with rule breaks goes back to its author: ${x.outcome}`)

// A routine bug fix's security concerns are defects we fix on its branch; anything bigger sends them to its author.
const concerns = { ...clean, verdict: 'concerns', findings: [{ where: 'a.rs:1', severity: 'medium', summary: 'unbounded retries', evidence: 'loop {}' }] }
x = await run('pr 27', { ...pr, 'security:': concerns })
check(x.outcome === 'merged' && x.prompts['fix:pr#27'].includes('unbounded retries'), `bug fix with security concerns is finished by us: ${x.outcome}`)
check(x.calls.indexOf('fix:pr#27') < x.calls.findIndex((c) => c.startsWith('workflow:')), 'its defects are fixed before code-change')
check(x.prompts['drafts:pr#27'].includes('bounded the retries'), 'the thank-you lists our fixes')
check(x.prompts['workflow:code-change'].includes('unbounded retries'), 'code-change checks each security finding is gone')
x = await run('pr 33', { ...pr, 'security:': concerns, 'fix:': { ...ours, applied: [], skipped: [{ item: 'unbounded retries', why: 'does not hold' }] } })
check(x.outcome === 'unfinished' && !x.ran('workflow:') && x.results[0].why.includes('unbounded retries'), `a skipped security finding stops for the maintainer: ${x.outcome}`)
x = await run('pr 28', { ...pr, 'security:': { ...concerns, facts: { ...facts, maintainer_can_modify: false } } })
check(x.outcome === 'changes' && !x.ran('fix:pr'), `security concerns on a fork we can't push to ask for changes: ${x.outcome}`)
x = await run({ items: 'pr 29', approved: [29] }, { ...pr, 'security:': concerns, 'judge:': feature, 'confirm:': { ...real, greptile_ok: true } })
check(x.outcome === 'changes' && !x.ran('fix:pr'), `approved feature with security concerns asks for changes: ${x.outcome}`)
x = await run('pr 30', { ...pr, 'security:': concerns, 'fix:': null })
check(x.outcome === 'unfinished' && !x.ran('workflow:'), `PR fix pass died → unfinished: ${x.outcome}`)

// code-change must show the fix working; anything less leaves the item unfinished and unshipped.
for (const [what, report] of [
  ['blocked', { ...ac, blocked: 'needs a decision: stale rings' }],
  ['no e2e checks', { ...ac, e2e: { checks: [] } }],
  ['every check not_run', { ...ac, e2e: { checks: [{ result: 'not_run' }] } }],
  ['code-change died', null],
]) {
  x = await run('pr 8', { ...pr, codeChange: report })
  check(x.outcome === 'unfinished' && !x.ran('ship:'), `${what} → unfinished: ${x.outcome}`)
}
check((await run('pr 8', { ...pr, codeChange: { ...ac, blocked: 'needs a decision: stale rings' } })).results[0].why.includes('stale rings'), 'the maintainer is told what needs a decision')
x = await run('pr 9', { ...pr, 'confirm:': { ...real, test: undefined }, codeChange: { ...ac, plan: { code: false }, e2e: { checks: [{ result: 'not_run' }] } } })
check(x.outcome === 'merged', `a docs-only change has nothing to walk and still merges: ${x.outcome}`)
x = await run('pr 10', { ...pr, 'security:': concerns, codeChange: { ...ac, plan: { code: false }, e2e: { checks: [{ result: 'not_run' }] } } })
check(x.outcome === 'unfinished' && !x.ran('ship:') && x.results[0].why.includes('security'), `security concerns nobody checked again (docs alone: no reviewer) stop for the maintainer: ${x.outcome}`)
x = await run({ items: 'pr 21', e2e: 'full' }, pr)
check(x.passed['code-change'].atLeast === 'full', `full e2e asks code-change for the full tier: ${x.passed['code-change'].atLeast}`)
x = await run('pr 20', { ...pr, 'confirm:': { ...real, nothing_to_walk: true }, codeChange: { ...ac, e2e: { checks: [{ result: 'not_run' }] } } })
check(x.outcome === 'merged', `a tools-only fix with nothing to walk merges: ${x.outcome}`)
x = await run('pr 21', { ...pr, codeChange: { ...ac, review: { fixed: [{ summary: 'lost a file' }] } } })
check(x.prompts['drafts:pr#21'].includes('lost a file'), 'the thank-you lists what the reviewer fixed')

// Ship: a moved head keeps the worktree, unpushable branches ask for changes.
x = await run('pr 22', { ...pr, 'ship:': { status: 'head_moved', detail: 'new commit' } })
check(x.outcome === 'unfinished' && !x.ran('drafts:'), `head moved while shipping: ${x.outcome}`)
x = await run('pr 23', { ...pr, 'ship:': { status: 'cannot_push', detail: '' }, codeChange: { ...ac, docs: { status: 'updated', files: ['web/content/docs/a.md'], commit: 'd0c5' } } })
check(x.outcome === 'changes' && x.prompts['drafts:pr#23'].includes('web/content/docs/a.md'), `cannot push names our docs commit too: ${x.outcome}`)
// Issues: landed, or a reply when not reproduced; a fix that didn't finish never reaches code-change.
const issue = { ...pr, 'confirm:': { ...real, pr_fixes_it: 'not_applicable', branch: 'fix/issue-5-x' }, 'fix:': { applied: ['a'], skipped: [], tests: 'ok' }, 'land:': { status: 'landed', commit: 'c', detail: '' } }
x = await run('issue 5', issue)
check(x.outcome === 'landed', `issue lands: ${x.outcome}`)
x = await run('issue 6', { ...issue, 'confirm:': { ...issue['confirm:'], problem: 'not_reproduced' } })
check(x.outcome === 'reply' && x.prompts['drafts:issue#6'].includes('fix/issue-5-x'), `not reproduced → reply: ${x.outcome}`)
x = await run('issue 24', { ...issue, 'fix:': null })
check(x.outcome === 'unfinished' && !x.ran('workflow:'), `fix died → unfinished: ${x.outcome}`)

// A judge that died leaves its item unfinished, and the items before it keep their results.
x = await run({ items: 'pr 25, pr 26', approved: [26] }, { ...pr, 'judge:pr#26': null })
check(x.outcome === 'merged,unfinished', `dead judge: ${x.outcome}`)

// Only the planner and dev's baseline (neither reads an item's code) run before the security checks; an item's
// judgment follows its own check, and nothing touches a worktree before every check is done.
x = await run('pr 9, issue 10', { ...pr, 'judge:': feature })
const at = (p) => x.calls.findIndex((c) => c.startsWith(p))
const lastSecurity = x.calls.findLastIndex((c) => c.startsWith('security:'))
check(x.calls.slice(0, 2).join() === 'plan,baseline' && x.calls.slice(2, 5).every((c) => c.startsWith('security:')), `security first: ${x.calls}`)
check(at('judge:pr#9') > at('security:injection:pr#9') && at('judge:issue#10') > at('security:issue:issue#10') && at('drafts:') > lastSecurity, `judges after their checks: ${x.calls}`)
x = await run('pr 9, pr 10', pr)
check(x.calls.findIndex((c) => c.startsWith('confirm:')) > x.calls.findLastIndex((c) => c.startsWith('security:')), `no worktree before every check: ${x.calls}`)
let threw = false
try { await run('#12', {}) } catch { threw = true }
check(threw, 'kindless item rejected')

// Tiers (tools/review-issue-pr/plan.mjs): the planner's answer shapes each item's run.
// Plans come from the real planner, fed canned GitHub metadata: one small file for lite, a tooling path for full.
const PATHS = { lite: [{ path: 'host/src/chat/a.rs', additions: 10 }], test: [{ path: 'host/src/chat/a.rs', additions: 10 }, { path: 'host/src/chat/a_tests.rs', additions: 20 }], full: [{ path: 'tools/x.py', additions: 1 }] }
const tier = (number, t, meta = {}) => planItem('pr', number, { state: 'OPEN', isDraft: false, headRefOid: head, files: PATHS[t], ...meta })
const planOf = (...p) => ({ plan: { items: p } })
check(tier(1, 'test').confirm === 'test' && tier(1, 'full').tier === 'full', 'the canned plans have the tiers they are named for')
x = await run('pr 40', { ...pr, ...planOf(tier(40, 'test')), baseline: { dev_sha: 'd', known_failures: ['desktop-e2e: find.spec.ts'] } })
check(x.outcome === 'merged' && x.ran('security:both:pr#40') && !x.ran('security:code') && !x.ran('security:injection'), `a lite PR gets one combined lens: ${x.calls}`)
check(x.passed['code-change'].atLeast === undefined, `a lite PR's code-change picks its own tier: ${x.passed['code-change'].atLeast}`)
check(x.prompts['confirm:pr#40'].includes('no app run') && x.prompts['confirm:pr#40'].includes('find.spec.ts'), 'a lite PR with a test confirms with it, and knows dev\'s failures')
check(x.prompts['workflow:code-change'].includes('find.spec.ts'), 'code-change knows dev\'s failures')
check(x.models['ship:pr#40:1'] === 'sonnet' && x.models['plan'] === 'haiku' && x.models['security:both:pr#40'] === 'opus' && x.models['judge:pr#40'] === 'opus', 'cheap models only on mechanical steps')
x = await run({ items: 'pr 41', e2e: 'full' }, { ...pr, ...planOf(tier(41, 'lite')) })
check(x.passed['code-change'].atLeast === 'full', `full e2e still raises a lite PR: ${x.passed['code-change'].atLeast}`)
x = await run('pr 42', { ...pr, ...planOf(tier(42, 'full')) })
check(x.ran('security:code:pr#42') && x.ran('security:injection:pr#42') && x.passed['code-change'].atLeast === 'standard', 'a full PR gets two lenses and at least standard')
x = await run('issue 43', { ...issue, ...planOf(planItem('issue', 43, { state: 'OPEN' })) })
check(x.outcome === 'landed' && x.passed['code-change'].atLeast === undefined, `an issue's fix gets code-change at its own tier: ${x.outcome}`)

// A head that moved between the plan and the security check, or the planner skipping an item.
x = await run('pr 44', { ...pr, ...planOf(tier(44, 'lite', { headRefOid: 'c'.repeat(40) })) })
check(x.outcome === 'stop' && !x.ran('judge:') && x.results[0].why.includes('planned'), `head moved after planning stops: ${x.outcome}`)
x = await run('pr 45, issue 46', { ...pr, ...planOf(planItem('pr', 45, { state: 'MERGED' }), planItem('issue', 46, { state: 'CLOSED' })) })
check(x.outcome === 'skip,skip' && !x.ran('security:') && !x.ran('baseline'), `closed items are skipped before anything runs: ${x.calls}`)
x = await run('pr 47', { ...pr, plan: null })
check(x.outcome === 'merged' && x.ran('security:code') && x.passed['code-change'].atLeast === 'standard', 'no plan: the standard tier')

// Early exit: already fixed, superseded or obsolete closes with a comment, no worktree.
x = await run('pr 48', { ...pr, 'judge:': { ...bug, status: 'superseded', status_evidence: '#700' } })
check(x.outcome === 'close' && !x.ran('confirm:') && x.ran('drafts:'), `superseded closes: ${x.outcome}`)
check(x.prompts['judge:pr#48'].includes('An open PR never supersedes'), 'only merged work supersedes an item')
x = await run('issue 53', { ...issue, 'judge:': { ...bug, status: 'already_fixed', status_evidence: 'abc123' } })
check(x.outcome === 'close' && !x.ran('confirm:') && !x.ran('workflow:'), `an issue already fixed closes: ${x.outcome}`)
x = await run('pr 54', { ...pr, 'security:injection': { ...clean, verdict: 'stop' }, 'judge:': { ...bug, status: 'superseded' } })
check(x.outcome === 'stop' && !x.ran('judge:') && !x.ran('drafts:'), `a security stop wins over a close: ${x.outcome}`)

// Small features the maintainer pre-approved go on like bug fixes; anything else excessive still asks.
x = await run({ items: 'pr 49', approveSmallFeatures: true }, { ...pr, ...planOf(tier(49, 'lite')), 'judge:': feature })
check(x.outcome === 'merged', `a pre-approved small feature merges: ${x.outcome}`)
x = await run({ items: 'pr 50', approveSmallFeatures: true }, { ...pr, ...planOf(tier(50, 'lite')), 'judge:': { ...feature, excessive_reasons: ['feature', 'dependencies'] } })
check(x.outcome === 'ask', `a pre-approved feature that adds dependencies still asks: ${x.outcome}`)
x = await run({ items: 'pr 51', approveSmallFeatures: true }, { ...pr, ...planOf(tier(51, 'full')), 'judge:': feature })
check(x.outcome === 'ask', `a full-tier feature still asks: ${x.outcome}`)
x = await run('pr 52', { ...pr, ...planOf(tier(52, 'lite')), 'judge:': feature })
check(x.outcome === 'ask', `without the pre-approval a small feature asks: ${x.outcome}`)
for (const [what, judged] of [['farming', { ...feature, contribution: 'farming' }], ['a wrong approach', { ...feature, approach: 'wrong' }], ['a refactor', { ...feature, kind: 'refactor' }]]) {
  x = await run({ items: 'pr 55', approveSmallFeatures: true }, { ...pr, ...planOf(tier(55, 'lite')), 'judge:': judged })
  check(x.outcome === 'ask' && !x.ran('confirm:'), `pre-approval doesn't cover ${what}: ${x.outcome}`)
}

// A lite item whose diff reaches no app: code-change's plan walks nothing, and the reproduction's test carries it.
const noWalk = { ...ac, plan: { tier: 'light', e2e: { walk: false } }, e2e: { checks: [{ flow: 'nothing to walk', result: 'not_run' }] } }
x = await run('pr 56', { ...pr, ...planOf(tier(56, 'lite')), codeChange: noWalk })
check(x.outcome === 'merged', `a change code-change finds nothing to walk for merges on its test: ${x.outcome}`)
x = await run('pr 57', { ...pr, ...planOf(tier(57, 'lite')), 'confirm:': { ...real, test: undefined }, codeChange: noWalk })
check(x.outcome === 'unfinished', `without a test, nothing walked is no proof: ${x.outcome}`)

if (failures) process.exit(1)
console.log('ok')
