// Self-check for the review-issue-pr workflow's routing, with canned agent results: node tools/review-issue-pr/workflow-test.mjs
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { parseItems, planItem } from './plan.mjs'

const src = readFileSync(new URL('../../.claude/workflows/review-issue-pr.js', import.meta.url), 'utf8')
  .replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', 'workflow', src)

// Runs the workflow; each agent label gets the answer of the longest key it starts with (a function sees the prompt).
const run = async (args, given) => {
  // Unless a case answers for the planner itself, it answers: a standard tier that leaves what steers agents alone.
  const planned = parseItems(typeof args === 'string' ? args : args.items).map((it) => ({ ...it, tier: 'standard', afterCodeChangeAtLeast: 'standard', steersAgents: false, reasons: [] }))
  const answers = { plan: { items: planned }, 'scan:': (_, opts) => scanRun({ pr: Number(opts.label.split('#')[1]) }), ...given }
  // What each PR's scan step returned: a lens that doesn't name its own scan_sha256 hashed that same file.
  const scanFiles = {}
  const calls = []
  const prompts = {}
  const models = {}
  const agent = async (prompt, opts) => {
    calls.push(opts.label)
    prompts[opts.label] = prompt
    models[opts.label] = opts.model
    const key = Object.keys(answers).filter((k) => opts.label.startsWith(k)).sort((a, b) => b.length - a.length)[0]
    const a = key ? answers[key] : null
    const answer = typeof a === 'function' ? a(prompt, opts) : a
    const n = opts.label.split('#')[1]
    if (opts.label.startsWith('scan:')) scanFiles[n] = answer?.file ?? ''
    if (opts.label.startsWith('security:') && answer && !('scan_sha256' in answer)) return { ...answer, scan_sha256: sha(scanFiles[n] ?? '') }
    return answer
  }
  const parallel = (thunks) => Promise.all(thunks.map((t) => t().catch(() => null)))
  const passed = {}
  const workflow = async (name, a) => { calls.push(`workflow:${name}:${a.dir}`); prompts[`workflow:${name}`] = a.change; passed[name] = a; return answers.afterCodeChange }
  const r = await body(args, agent, parallel, () => {}, () => {}, workflow)
  return { results: r.results, outcome: r.results.map((x) => x.outcome).join(','), calls, prompts, models, passed, ran: (p) => calls.some((c) => c.startsWith(p)) }
}

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }

const head = 'a'.repeat(40)
// security-scan.py's result file for a PR (canonical JSON: sorted keys, no spaces), as the scan step returns it.
const sortKeys = (v) => (Array.isArray(v) ? v.map(sortKeys) : v && typeof v === 'object' ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, sortKeys(v[k])])) : v)
const sha = (text) => createHash('sha256').update(text).digest('hex')
const scanResult = (over = {}) => ({ pr: 1, head: 'a'.repeat(40), merge_base: 'm'.repeat(40), base_branch: 'dev', base_commit: 'd'.repeat(40), base_live: 'd'.repeat(40),
  script: 'f'.repeat(40), script_at_dev: 'f'.repeat(40), exit: 0, tools: { gitleaks: 'ran', semgrep: 'ran' }, findings: [], ...over })
const scanRun = (over, exit = 0) => ({ exit, file: JSON.stringify(sortKeys(scanResult(over))) })
const facts = { title: 't', author: 'someone', external: true, head_sha: head, head_ref: 'fix/x', base: 'dev', cross_repository: true, maintainer_can_modify: true }
const clean = { verdict: 'clean', findings: [], scan: [], checked: 'x', facts }
const bug = { kind: 'bug_fix', approach: 'sound', deviations: [], excessive_reasons: [], status: 'open', contribution: 'real', reasons: '', author_owes: [], summary: 's', drafts: { merged: 'thanks', changes: 'please change', decide: 'closing or asking' } }
const feature = { ...bug, kind: 'feature', excessive_reasons: ['feature'] }
const real = { problem: 'real', evidence: 'e', test: 't', test_proves: false, greptile_ok: false, blocked: 'none', worktree: '/w', branch: 'pr-1' }
const done = { pr: { merged: true }, blocked: null, next: 'merged' }
const pr = { 'security:': clean, 'judge:': bug, 'confirm:': real, afterCodeChange: done, 'shortcut:': { status: 'merged', detail: '' } }
const agents = ['plan', 'baseline', 'scan:', 'security:', 'judge:', 'confirm:', 'shortcut:', 'vm-copy:']

// A routine bug-fix PR without a test that proves it goes to after-code-change, which pushes to its branch and merges it.
let x = await run('pr 1', pr)
check(x.outcome === 'merged' && !x.ran('shortcut:'), `bug-fix PR merges through after-code-change: ${x.outcome}`)
let passedTo = x.passed['after-code-change']
check(passedTo.ship === undefined && passedTo.externalPr.number === 1 && passedTo.externalPr.head === head && passedTo.externalPr.headRef === 'fix/x', `after-code-change ships the author's branch from the checked head: ${JSON.stringify(passedTo.externalPr)}`)
check(passedTo.atLeast === 'standard' && !passedTo.tier, `other people's changes get at least the standard tier: ${passedTo.atLeast}`)
check(x.results[0].drafts[0].text === 'thanks', 'the judge drafted the thank-you')
check(passedTo.walk === true, 'after-code-change walks the reproduction even where no app test covers the diff (a TUI-only fix)')
x = await run('pr 1', { ...pr, afterCodeChange: { ...done, pr: { merged: true, fixes: [{ replies: [{ thread: 'T1', text: 'fixed in abc' }] }] } } })
check(x.results[0].drafts.some((d) => d.text === 'fixed in abc' && d.as.includes('T1')), `gate-fix replies to Greptile come back as drafts: ${JSON.stringify(x.results[0].drafts)}`)
check(x.calls.every((c) => c.startsWith('workflow:') || agents.some((a) => c.startsWith(a))), `no fix, ship or draft agent: ${x.calls}`)
// Its review over, the outside PR's copy in the codync-untrusted VM is deleted, by the name its worktree gives it.
check(x.ran('vm-copy:pr#1') && x.prompts['vm-copy:pr#1'].includes('untrusted-vm.py remove pr-1`') && x.prompts['vm-copy:pr#1'].includes('3 included'), `the merged PR's VM copy is removed: ${x.calls}`)
check(x.results[0].vmCopy.startsWith('left in the VM'), `a cleanup that didn't report is surfaced, not swallowed: ${x.results[0].vmCopy}`)
x = await run('pr 1', { ...pr, 'vm-copy:': { removed: true, output: 'deleted' } })
check(x.results[0].vmCopy === 'removed', `a removed copy is reported: ${x.results[0].vmCopy}`)
x = await run('pr 1', { ...pr, 'vm-copy:': () => { throw new Error('VM is gone') } })
check(x.outcome === 'merged' && x.results[0].vmCopy.includes('VM is gone'), `a failed cleanup keeps the review's outcome and names the failure: ${x.results[0].vmCopy}`)

// The shortcut: every condition met merges the PR as it is, with no reviewer and no app.
const proven = { ...pr, 'confirm:': { ...real, test_proves: true } }
const small = { plan: { items: [planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, files: [{ path: 'host/src/chat/a.rs', additions: 10 }, { path: 'host/src/chat/a_tests.rs', additions: 20 }] })] } }
const short = { ...proven, ...small }
x = await run('pr 1', short)
check(x.outcome === 'merged' && x.ran('shortcut:') && !x.ran('workflow:'), `all conditions met: merged as is: ${x.calls}`)
check(x.prompts['shortcut:pr#1'].includes(`--match-head-commit ${head}`) && x.prompts['shortcut:pr#1'].includes(`--approve-ci ${head}`), 'the shortcut merges only the checked commit')
check(x.prompts['confirm:pr#1'].includes('Prove check'), 'a PR with a test is confirmed by CI\'s Prove check')
check(x.prompts['shortcut:pr#1'].includes('--require-proven'), 'the shortcut merges only a proven fix')
const concerns = { ...clean, verdict: 'concerns', findings: [{ where: 'a.rs:1', severity: 'medium', summary: 'unbounded retries', evidence: 'loop {}' }] }
const deviation = [{ rule: 'docs kept current', where: 'docs/x.md', why: 'stale' }]
const full = { plan: { items: [planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, files: [{ path: 'host/src/remote/x.rs', additions: 1 }, { path: 'host/src/chat/a_tests.rs', additions: 2 }] })] } }
for (const [what, args, change] of [
  ['security concerns', 'pr 1', { 'security:': concerns }],
  ['a sensitive path', 'pr 1', full],
  ['no test that proves it', 'pr 1', { 'confirm:': real }],
  ['no plan, approved', { items: 'pr 1', approved: [1] }, { plan: null }],
  ['a rule break', 'pr 1', { 'judge:': { ...bug, deviations: deviation } }],
  ['a defect in the approach', 'pr 1', { 'judge:': { ...bug, approach: 'needs_changes' } }],
  ['full e2e asked', { items: 'pr 1', e2e: 'full' }, {}],
  ['an approved feature', { items: 'pr 1', approved: [1] }, { 'judge:': feature, 'confirm:': { ...real, test_proves: true, greptile_ok: true } }],
]) {
  x = await run(args, { ...short, ...change })
  check(!x.ran('shortcut:') && x.ran('workflow:'), `${what}: no shortcut, after-code-change: ${x.calls}`)
}
// An outside PR that changes what steers agents or reviewers waits for the maintainer, even a routine bug fix.
const steering = { plan: { items: [planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, files: [{ path: '.greptile/config.json', additions: 1 }, { path: 'host/src/chat/a_tests.rs', additions: 2 }] })] } }
const unlisted = { plan: { items: [planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, changedFiles: 200, files: [{ path: 'host/src/chat/a_tests.rs', additions: 2 }] })] } }
for (const [what, change] of [['files GitHub did not list', unlisted], ['no plan, so unknown', { plan: null }]]) {
  x = await run('pr 1', { ...short, ...change })
  check(x.outcome === 'ask' && !x.ran('confirm:') && !x.ran('workflow:'), `${what}: waits for the maintainer: ${x.outcome} ${x.calls}`)
}
x = await run('pr 1', { ...short, ...steering, 'scan:': scanRun({ findings: [{ id: 'S1', tool: 'gitleaks', level: 'high', where: 'a.ts:3', rule: 'r', message: 'm' }] }), 'security:': { ...clean, scan: [{ id: 'S1', real: true, why: 'an AWS key' }] } })
check(x.outcome === 'ask' && x.results[0].why.includes('gitleaks a.ts:3') && x.results[0].why.includes('steers agents'), `one ask names both holds: ${x.results[0].why}`)
x = await run({ items: 'pr 1', approved: [1] }, { ...short, ...unlisted })
check(x.outcome === 'merged' && x.ran('workflow:') && !x.ran('shortcut:'), `an approved PR with unlisted files goes on without the shortcut: ${x.calls}`)
// An outside PR touching what CI's outside-files check blocks goes back to its author, asking for an issue: approved or
// not, since CI fails it either way. Nothing of it is confirmed or run.
const lockfile = { plan: { items: [planItem('pr', 1, { state: 'OPEN', isDraft: false, headRefOid: head, files: [{ path: 'host/Cargo.lock', additions: 5 }, { path: 'host/src/a.rs', additions: 2 }] })] } }
for (const [what, args, change] of [['agent settings', 'pr 1', steering], ['a lockfile', 'pr 1', lockfile], ['approved', { items: 'pr 1', approved: [1] }, steering]]) {
  x = await run(args, { ...short, ...change })
  const reply = x.results[0].drafts?.[0]
  check(x.outcome === 'changes' && !x.ran('confirm:') && !x.ran('workflow:') && reply?.as === 'request_changes' && reply.text.includes('open an issue'),
    `${what}: sent back asking for an issue: ${x.outcome} ${x.calls} ${JSON.stringify(reply)}`)
}
check(x.results[0].drafts[0].text.includes('`.greptile/config.json`'), `the reply names the file: ${x.results[0].drafts[0].text}`)
x = await run('pr 1', { ...short, ...lockfile, 'security:': { ...clean, facts: { ...facts, external: false } } })
check(x.outcome === 'merged', `the maintainer's lockfile change goes on: ${x.outcome}`)
x = await run('pr 1', { ...short, ...steering, 'security:': { ...clean, facts: { ...facts, external: false } } })
check(x.outcome === 'merged', `the maintainer's own PR is not held: ${x.outcome}`)
// The security scan: the hold comes from its result file, never from the lens's retelling. A high finding holds even a
// bug fix for the maintainer unless the lens showed it false; a warning doesn't. Once approved, the finding goes on
// after-code-change's must-check list.
const key = { id: 'S1', tool: 'gitleaks', level: 'high', where: 'a.ts:3', rule: 'aws-access-token', message: 'AWS key' }
const withFinding = (level) => ({ 'scan:': scanRun({ findings: [{ ...key, level }], exit: level === 'high' ? 2 : 1 }) })
const judged = (real) => ({ 'security:': { ...clean, scan: [{ id: 'S1', real, why: real ? 'an AWS key' : 'a made-up key in a test fixture' }] } })
x = await run('pr 1', { ...short, ...withFinding('high'), ...judged(true) })
check(x.outcome === 'ask' && !x.ran('confirm:') && x.results[0].why.includes('gitleaks a.ts:3'), `a real high scan finding asks: ${x.outcome}`)
for (const [level, real] of [['high', false], ['warn', true]]) {
  x = await run('pr 1', { ...short, ...withFinding(level), ...judged(real) })
  check(x.outcome === 'merged', `a ${level} finding judged ${real ? 'real' : 'false'} goes on: ${x.outcome}`)
}
// A lens that leaves a high finding out, or calls it false with no reason, doesn't clear it.
for (const [what, scan] of [['left out', []], ['false with no reason', [{ id: 'S1', real: false, why: ' ' }]]]) {
  x = await run('pr 1', { ...short, ...withFinding('high'), 'security:': { ...clean, scan } })
  check(x.outcome === 'ask' && x.results[0].why.includes('gitleaks a.ts:3'), `a high finding ${what} still holds: ${x.outcome}`)
}
x = await run({ items: 'pr 1', approved: [1] }, { ...pr, ...withFinding('high'), ...judged(true) })
check(x.outcome === 'merged' && x.passed['after-code-change'].check.some((c) => c.startsWith('security scan: gitleaks')), `approved: the reviewer must settle it: ${x.passed['after-code-change']?.check}`)
x = await run('pr 1', short)
check(x.prompts['scan:pr#1'].includes('git show origin/dev:tools/security-scan.py') && x.prompts['scan:pr#1'].includes('security-scan.py" 1 --head'), `the scan step runs dev's copy at the planned head: ${x.prompts['scan:pr#1']}`)
check(x.prompts['security:both:pr#1'].includes('shasum -a 256') && x.prompts['security:both:pr#1'].includes(`security-scan.py" 1 --head ${head}`), 'the code lens runs the scan again and hashes its file')
// No usable result file, or one that isn't this scan's, stops the item before anything runs: never read as clean.
for (const [what, change] of [
  ['no result file', { 'scan:': { exit: 3, file: '' } }],
  ['no scan step', { 'scan:': null }],
  ['a file that is not JSON', { 'scan:': { exit: 0, file: 'all clean' } }],
  ['another PR\'s file', { 'scan:': scanRun({ pr: 2 }) }],
  ['a head other than the lenses read', { 'scan:': scanRun({ head: 'b'.repeat(40) }) }],
  ['a stale dev', { 'scan:': scanRun({ base_live: 'e'.repeat(40) }) }],
  ['a script that is not dev\'s', { 'scan:': scanRun({ script: 'e'.repeat(40) }) }],
  ['a file the lens did not hash', { 'security:': { ...clean, scan_sha256: sha('{}') } }],
  ['a lens with no hash', { 'security:': { ...clean, scan_sha256: undefined } }],
]) {
  x = await run('pr 1', { ...short, ...change })
  check(x.results[0].security.verdict === 'incomplete' && !x.ran('confirm:') && !x.ran('shortcut:') && x.outcome !== 'merged', `${what}: incomplete: ${x.outcome} ${x.results[0].security.why}`)
}
// Edited in transit: the scan step drops the finding, the code lens hashed the real file.
const real1 = scanRun({ findings: [key], exit: 2 }).file
x = await run('pr 1', { ...short, 'scan:': scanRun({}), 'security:': { ...clean, scan_sha256: sha(real1) } })
check(x.results[0].security.verdict === 'incomplete', `a result that lost a finding on the way is caught: ${x.results[0].security.why}`)
x = await run('pr 1', { ...short, 'shortcut:': { status: 'not_ready', detail: 'greptile 3/5' } })
check(x.outcome === 'merged' && x.ran('workflow:'), `a gate that fails takes the full way: ${x.calls}`)
for (const answer of [{ status: 'head_moved', detail: 'new commit' }, null]) {
  x = await run('pr 1', { ...short, 'shortcut:': answer })
  check(x.outcome === 'unfinished' && !x.ran('workflow:'), `a moved head or a silent merge step stops: ${x.outcome}`)
}

// Anything beyond a routine bug fix asks before any worktree or app run.
x = await run('pr 2', { ...pr, 'judge:': feature })
check(x.outcome === 'ask' && !x.ran('confirm:') && !x.ran('workflow:') && x.results[0].drafts[0].text === 'closing or asking', `feature asks first: ${x.outcome}`)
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
check(x.outcome === 'unfinished' && !x.results[0].drafts, `head moved: ${x.outcome}`)
x = await run('pr 16', { ...pr, 'confirm:': { ...real, blocked: 'leftover_work', detail: 'uncommitted fixes' } })
check(x.outcome === 'unfinished' && x.results[0].why === 'uncommitted fixes', `leftover work is kept: ${x.outcome}`)
check(!x.ran('vm-copy:'), 'an unfinished review keeps its VM copy for the rerun')
x = await run('pr 17', { ...pr, 'confirm:': { ...real, blocked: 'conflict' } })
check(x.outcome === 'changes' && x.results[0].drafts[0].as === 'request_changes', `dev conflict asks for changes: ${x.outcome}`)
x = await run('pr 1', { ...short, 'confirm:': { ...real, problem: 'not_reproduced', reply: 'could not see it' } })
check(x.outcome === 'reply' && x.results[0].drafts[0].text === 'could not see it' && !x.ran('shortcut:') && !x.ran('workflow:'), `not seen on dev: stop and reply: ${x.outcome}`)
x = await run('pr 18', { ...pr, 'judge:': { ...bug, approach: 'wrong' } })
check(x.outcome === 'changes' && !x.ran('workflow:'), `a wrong approach goes back: ${x.outcome}`)

// A bug fix's defects are after-code-change's must-check list; anything bigger sends them to its author.
x = await run('pr 27', { ...pr, 'security:': concerns, 'judge:': { ...bug, deviations: deviation } })
passedTo = x.passed['after-code-change']
check(x.outcome === 'merged' && passedTo.check.some((c) => c.startsWith('security:') && c.includes('unbounded retries')) && passedTo.check.some((c) => c.includes('stale')), `the reviewer must check what security and the judge found: ${passedTo.check}`)
// A same-repo branch reports maintainerCanModify false but takes our pushes.
const sameRepo = { ...clean, facts: { ...facts, cross_repository: false, maintainer_can_modify: false } }
x = await run('pr 18', { ...pr, 'security:': sameRepo, 'judge:': { ...bug, approach: 'needs_changes' } })
check(x.outcome === 'merged', `same-repo PR needing edits is finished by us: ${x.outcome}`)
x = await run('pr 19', { ...pr, 'security:': { ...clean, facts: { ...facts, maintainer_can_modify: false } }, 'judge:': { ...bug, approach: 'needs_changes' } })
check(x.outcome === 'changes' && !x.ran('workflow:'), `fork we can't push to asks for changes: ${x.outcome}`)
// after-code-change always pushes (dev merged in, its own commits), so such a fork goes back before its run even without
// defects; merging it as it is needs no push.
const noPush = { ...clean, facts: { ...facts, maintainer_can_modify: false } }
x = await run('pr 20', { ...pr, 'security:': noPush })
check(x.outcome === 'changes' && !x.ran('workflow:') && x.results[0].why.includes('push'), `fork we can't push to never reaches after-code-change: ${x.outcome}`)
x = await run('pr 1', { ...short, 'security:': noPush })
check(x.outcome === 'merged' && x.ran('shortcut:') && !x.ran('workflow:'), `fork we can't push to still merges as is: ${x.calls}`)
for (const change of [{ 'security:': concerns }, { 'judge:': { ...feature, deviations: deviation } }]) {
  x = await run({ items: 'pr 29', approved: [29] }, { ...pr, 'judge:': feature, 'confirm:': { ...real, greptile_ok: true }, ...change })
  check(x.outcome === 'changes' && !x.ran('workflow:'), `approved feature with defects goes back to its author: ${x.outcome}`)
}
x = await run('pr 30', { ...pr, 'security:': { ...clean, facts: { ...facts, head_ref: 'x;curl evil' } } })
check(x.outcome === 'unfinished' && !x.ran('workflow:'), `a branch name that isn't plain never reaches a shell: ${x.outcome}`)

// Anything after-code-change didn't merge is the maintainer's.
for (const report of [{ blocked: 'needs a decision: stale rings', next: 'n', pr: { number: 8 } }, null]) {
  x = await run('pr 8', { ...pr, afterCodeChange: report })
  check(x.outcome === 'unfinished' && (!report || x.results[0].why.includes('stale rings')), `not merged → unfinished: ${x.outcome}`)
}

// Issues: confirm writes the fix, after-code-change merges it through a pull request of our own.
const issue = { ...pr, 'confirm:': { ...real, branch: 'fix/issue-5-x', fix: 'bounded the retries' } }
x = await run('issue 5', issue)
check(x.outcome === 'merged' && x.passed['after-code-change'].pr === undefined && x.passed['after-code-change'].ship === undefined, `issue merges through after-code-change: ${x.outcome}`)
check(x.prompts['confirm:issue#5'].includes('write its fix') && x.prompts['workflow:after-code-change'].includes('Refs #5'), 'confirm writes the fix; the pull request names the issue')
x = await run('issue 6', { ...issue, 'confirm:': { ...issue['confirm:'], problem: 'not_reproduced', reply: 'r' } })
check(x.outcome === 'reply' && !x.ran('workflow:'), `not reproduced → reply: ${x.outcome}`)

// A judge that died leaves its item unfinished, and the items before it keep their results.
x = await run({ items: 'pr 25, pr 26', approved: [26] }, { ...pr, 'judge:pr#26': null })
check(x.outcome === 'merged,unfinished', `dead judge: ${x.outcome}`)

// Only the planner and dev's baseline (neither reads an item's code) run before the security checks; an item's
// judgment follows its own check, and nothing touches a worktree before every check is done.
x = await run('pr 9, issue 10', { ...pr, 'judge:': feature })
const at = (p) => x.calls.findIndex((c) => c.startsWith(p))
const lastSecurity = x.calls.findLastIndex((c) => c.startsWith('security:'))
check(x.calls.slice(0, 2).join() === 'plan,baseline' && x.calls.slice(2, 6).every((c) => c.startsWith('security:') || c.startsWith('scan:')), `security first: ${x.calls}`)
check(at('judge:pr#9') > at('security:injection:pr#9') && at('judge:issue#10') > at('security:issue:issue#10') && lastSecurity > 0, `judges after their checks: ${x.calls}`)
x = await run('pr 9, pr 10', pr)
check(x.calls.findIndex((c) => c.startsWith('confirm:')) > x.calls.findLastIndex((c) => c.startsWith('security:')), `no worktree before every check: ${x.calls}`)
let threw = false
try { await run('#12', {}) } catch { threw = true }
check(threw, 'kindless item rejected')

// Tiers (tools/review-issue-pr/plan.mjs): the planner's answer shapes each item's run.
// Plans come from the real planner, fed canned GitHub metadata: one small file for lite, a tooling path for full.
const PATHS = { lite: [{ path: 'host/src/chat/a.rs', additions: 10 }], full: [{ path: 'host/src/remote/x.rs', additions: 1 }] }
const tier = (number, t, meta = {}) => planItem('pr', number, { state: 'OPEN', isDraft: false, headRefOid: head, files: PATHS[t], ...meta })
const planOf = (...p) => ({ plan: { items: p } })
check(tier(1, 'lite').tier === 'lite' && tier(1, 'full').tier === 'full', 'the canned plans have the tiers they are named for')
x = await run('pr 40', { ...pr, ...planOf(tier(40, 'lite')), baseline: { dev_sha: 'd', known_failures: ['desktop-e2e: find.spec.ts'] } })
check(x.outcome === 'merged' && x.ran('security:both:pr#40') && !x.ran('security:code') && !x.ran('security:injection'), `a lite PR gets one combined lens: ${x.calls}`)
check(x.passed['after-code-change'].atLeast === undefined, `a lite PR's after-code-change picks its own tier: ${x.passed['after-code-change'].atLeast}`)
check(x.prompts['confirm:pr#40'].includes('find.spec.ts') && x.prompts['workflow:after-code-change'].includes('find.spec.ts'), 'confirm and after-code-change know dev\'s failures')
check(x.models.plan === 'haiku' && x.models['security:both:pr#40'] === 'opus' && x.models['judge:pr#40'] === 'opus', 'cheap models only on mechanical steps')
x = await run({ items: 'pr 41', e2e: 'full' }, { ...pr, ...planOf(tier(41, 'lite')) })
check(x.passed['after-code-change'].atLeast === 'full', `full e2e still raises a lite PR: ${x.passed['after-code-change'].atLeast}`)
x = await run('pr 42', { ...pr, ...planOf(tier(42, 'full')) })
check(x.ran('security:code:pr#42') && x.ran('security:injection:pr#42') && x.passed['after-code-change'].atLeast === 'standard', 'a full PR gets two lenses and at least standard')
x = await run('issue 43', { ...issue, ...planOf(planItem('issue', 43, { state: 'OPEN' })) })
check(x.outcome === 'merged' && x.passed['after-code-change'].atLeast === undefined, `an issue's fix gets after-code-change at its own tier: ${x.outcome}`)

// A head that moved between the plan and the security check, or the planner skipping an item.
x = await run('pr 44', { ...pr, ...planOf(tier(44, 'lite', { headRefOid: 'c'.repeat(40) })) })
check(x.outcome === 'stop' && !x.ran('judge:') && x.results[0].why.includes('planned'), `head moved after planning stops: ${x.outcome}`)
x = await run('pr 45, issue 46', { ...pr, ...planOf(planItem('pr', 45, { state: 'MERGED' }), planItem('issue', 46, { state: 'CLOSED' })) })
check(x.outcome === 'skip,skip' && !x.ran('security:') && !x.ran('baseline'), `closed items are skipped before anything runs: ${x.calls}`)
x = await run({ items: 'pr 47', approved: [47] }, { ...pr, plan: null })
check(x.outcome === 'merged' && x.ran('security:code') && x.passed['after-code-change'].atLeast === 'standard', 'no plan: the standard tier')

// Early exit: already fixed, superseded or obsolete closes with a comment, no worktree.
x = await run('pr 48', { ...pr, 'judge:': { ...bug, status: 'superseded', status_evidence: '#700' } })
check(x.outcome === 'close' && !x.ran('confirm:') && x.results[0].drafts.length === 1, `superseded closes: ${x.outcome}`)
check(x.prompts['judge:pr#48'].includes('An open PR never supersedes'), 'only merged work supersedes an item')
x = await run('issue 53', { ...issue, 'judge:': { ...bug, status: 'already_fixed', status_evidence: 'abc123' } })
check(x.outcome === 'close' && !x.ran('confirm:') && !x.ran('workflow:'), `an issue already fixed closes: ${x.outcome}`)
x = await run('pr 54', { ...pr, 'security:injection': { ...clean, verdict: 'stop' }, 'judge:': { ...bug, status: 'superseded' } })
check(x.outcome === 'stop' && !x.ran('judge:') && !x.results[0].drafts, `a security stop wins over a close: ${x.outcome}`)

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

// Outside code (docs/guides/security-check.md#running-outside-code): an outside PR's code runs only in the VM, with
// its git hooks off, until the maintainer approves it for this Mac; our own PRs run here as before.
x = await run('pr 60', pr)
check(x.passed['after-code-change'].untrusted === true && x.results[0].ranOn.includes('VM'), `an outside PR runs in the VM: ${JSON.stringify(x.passed['after-code-change'].untrusted)}`)
check(x.prompts['confirm:pr#60'].includes('untrusted-vm.py run') && x.prompts['confirm:pr#60'].includes('GIT_CONFIG_VALUE_0=/dev/null gh pr checkout'), 'confirm runs its code in the VM and checks it out with its hooks off')
check(!/`python3 tools\//.test(x.prompts['confirm:pr#60']) && x.prompts['confirm:pr#60'].includes('python3 <main checkout>/tools/pr-gate.py 60'), 'confirm runs the main checkout\'s pr-gate.py, never the branch\'s copy')
check(!x.prompts['confirm:pr#60'].includes('--is-ancestor'), 'only an approved rerun continues an earlier worktree')
x = await run('pr 61', { ...pr, 'security:': { ...clean, facts: { ...facts, external: false } } })
check(x.passed['after-code-change'].untrusted === undefined && !x.prompts['confirm:pr#61'].includes('untrusted-vm.py') && x.results[0].ranOn.startsWith('our own'), 'our own PR keeps the local flow')
check(!x.ran('vm-copy:'), 'our own PR has no VM copy to remove')
x = await run('pr 62', { ...pr, 'security:': { ...clean, facts: { ...facts, external: undefined } } })
check(x.passed['after-code-change'].untrusted === true, 'an author nobody named counts as outside')
x = await run({ items: 'pr 63', runOnMac: [{ number: 63, head }] }, pr)
check(x.passed['after-code-change'].untrusted === undefined && !x.prompts['confirm:pr#63'].includes('untrusted-vm.py') && x.results[0].ranOn.includes('approved by the maintainer'), 'an approved outside PR runs on this Mac, and the report says the maintainer approved')
check(x.prompts['confirm:pr#63'].includes(`merge-base --is-ancestor ${head} HEAD`), 'an approved rerun continues the earlier VM review\'s worktree instead of stopping on it as leftover work')
check(x.ran('vm-copy:pr#63'), 'a PR approved for this Mac still drops the VM copy its first review made')
// The approval is for the head the maintainer read: a commit pushed after it runs in the VM again.
x = await run({ items: 'pr 66', runOnMac: [{ number: 66, head: 'b'.repeat(40) }] }, pr)
check(x.passed['after-code-change'].untrusted === true && x.prompts['confirm:pr#66'].includes('untrusted-vm.py run') && x.results[0].ranOn.includes('VM'), `an approval of another head doesn't cover this one: ${x.results[0].ranOn}`)
check(await run({ items: 'pr 67', runOnMac: [67] }, pr).then(() => false, (e) => /runOnMac/.test(e.message)), 'an approval that names no head is refused')
x = await run('pr 64', { ...pr, afterCodeChange: { blocked: 'waits', macApproval: 'the walk needs this Mac: the iPhone simulator flows (chat)', next: 'n', e2e: { checks: [] } } })
check(x.outcome === 'approve_mac' && x.results[0].why.includes('iPhone') && x.results[0].next.includes('runOnMac'), `a walk that needs this Mac asks the maintainer: ${x.outcome}`)
x = await run('pr 65', { ...short, ...planOf(tier(65, 'lite', { files: [{ path: 'host/src/chat/a.rs', additions: 10 }, { path: 'host/src/chat/a_tests.rs', additions: 20 }] })) })
check(x.ran('shortcut:') && x.prompts['confirm:pr#65'].includes('untrusted-vm.py run'), 'the shortcut proves an outside PR\'s tests in the VM too')
check(!/`python3 tools\//.test(x.prompts['shortcut:pr#65']), 'the shortcut runs the main checkout\'s pr-gate.py')

if (failures) process.exit(1)
console.log('ok')
