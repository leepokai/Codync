// Self-check for the after-code-change workflow's outside-code path, with canned agent results: node tools/after-code-change/workflow-test.mjs
import { readFileSync } from 'node:fs'

const src = readFileSync(new URL('../../.claude/workflows/after-code-change.js', import.meta.url), 'utf8')
  .replace('export const meta', 'const meta')
const AsyncFunction = (async () => {}).constructor
const body = new AsyncFunction('args', 'agent', 'parallel', 'phase', 'log', 'workflow', 'setTimeout', src)

// Each agent label gets the answer of the longest key it starts with.
const run = async (args, answers, timer = setTimeout) => {
  const prompts = {}
  const agent = async (prompt, opts) => {
    prompts[opts.label] = prompt
    const key = Object.keys(answers).filter((k) => opts.label.startsWith(k)).sort((a, b) => b.length - a.length)[0]
    return key ? (typeof answers[key] === 'function' ? answers[key]() : answers[key]) : null
  }
  const result = await body(args, agent, (t) => Promise.all(t.map((f) => f())), () => {}, () => {}, async () => null, timer)
  return { result, prompts, ran: (p) => Object.keys(prompts).some((l) => l.startsWith(p)) }
}

let failures = 0
const check = (ok, what) => { if (!ok) { failures++; console.error('FAIL', what) } }

const head = 'a'.repeat(40)
const plan = (e2e) => ({ tier: 'standard', reasons: ['r'], code: true, subagents: 0, e2e: { walk: true, wholeSuite: false, specs: ['chat.spec.ts'], maestro: [], ...e2e } })
const walked = { checks: [{ platform: 'linux', flow: 'chat', result: 'pass', detail: 'ok', evidence: 'run: ok' }], fixes: [], head }
const review = { fixed: [], needsUser: [], noted: [], unchecked: [], subagents: 0, tests: 'ok' }
const answers = (e2e) => ({ plan: plan(e2e), 'e2e:': walked, commit: { head }, simplify: { applied: [], noted: [], tests: 'ok', head }, review, docs: { status: 'none', files: [], why: 'x' } })
const outside = { change: 'a fix', untrusted: true, ship: false, dir: '/w', externalPr: { number: 7, headRef: 'fix/x', head } }

// An outside PR's walk that needs this Mac (an iPhone flow) stops for the maintainer before any review.
let x = await run(outside, answers({ maestro: ['chat'] }))
check(typeof x.result.macApproval === 'string' && x.result.macApproval.includes('iPhone'), `an iPhone flow waits for the maintainer: ${x.result.macApproval}`)
check(!x.ran('review') && !x.ran('gate'), 'no review or pull request before the approval')
check(x.prompts.plan.includes('<main checkout>/tools/after-code-change/plan.mjs'), 'the plan runs from the main checkout, never the branch\'s copy')
const walk = x.prompts['e2e:1']
check(walk.includes('untrusted-vm.py desktop-e2e <worktree> chat.spec.ts') && walk.includes('waits for the maintainer'), 'the walk runs the desktop specs in the VM')
check(!walk.includes('npm run phone-account') && !walk.includes('CODYNC_HOST_BIN'), 'the walk never starts a sandbox on this Mac')
check(walk.includes('GIT_CONFIG_VALUE_0=/dev/null') && walk.includes('with the hooks off'), 'git runs with the branch\'s hooks off')

// The full tier's native checks need this Mac too.
x = await run(outside, { ...answers({ maestro: [] }), plan: { ...plan({ maestro: [] }), tier: 'full' } })
check(x.result.macApproval?.includes('macOS app'), `the full tier waits for the maintainer: ${x.result.macApproval}`)

// Nothing that needs this Mac: the whole change runs in the VM, reviewer included (a fork has no cloud Claude review).
x = await run(outside, answers({ maestro: [] }))
check(!x.result.macApproval && x.ran('review') && x.prompts.review.includes('OUTSIDE CODE') && x.prompts.docs.includes('OUTSIDE CODE'), 'without Mac steps it goes on, every step under the VM rule')

// The branch's copy of a repo tool is the contributor's code: every step names the main checkout's (the gate's too).
const local = /`(python3|node) tools\//
x = await run({ ...outside, ship: true, externalPr: { number: 7, headRef: 'fix/x', head } }, answers({ maestro: [] }))
check(x.ran('gate'), `the outside change reaches its gate: ${Object.keys(x.prompts)}`)
for (const [label, prompt] of Object.entries(x.prompts)) check(!local.test(prompt), `${label} runs no tool from the branch's own tools/ on this Mac: ${prompt.match(local)?.[0]}`)
check(!x.prompts['gate:1'].includes('refuse the push on a Mac'), 'its hooks are off, so none of them asks a Mac for tests')
check(x.prompts['gate:1'].includes('python3 <main checkout>/tools/pr-gate.py <n>'), 'the gate runs the main checkout\'s pr-gate.py')
// Someone else's pull request has the local reviewer's refactor pass instead of /simplify.
check(!x.ran('simplify'), 'an outside pull request skips /simplify')

// Too much code for one review stops at the plan, before anything is walked, unless a reason comes with it.
const tooBig = { ...answers({}), plan: { ...plan({}), size: { lines: 4000, limit: 1500, over: true, largest: ['host/src/hub.rs (3000)'] } } }
x = await run({ change: 'ours' }, tooBig)
check(Object.keys(x.prompts).join() === 'plan' && x.result.blocked?.includes('4000') && x.result.next.includes('splitting.md'), `a change over the limit is split first: ${x.result.next}`)
x = await run({ change: 'ours', sizeReason: 'one rename that only builds whole' }, tooBig)
check(x.ran('e2e') && x.prompts['gate:1'].includes('`Size: N/A: one rename that only builds whole`'), 'a reason goes on, into the description')
x = await run({ ...outside, ship: true }, tooBig)
check(x.ran('e2e'), 'someone else\'s pull request is not ours to split')

// Our own change keeps the local flow.
x = await run({ change: 'ours', ship: false }, answers({ maestro: ['chat'] }))
check(!x.result.macApproval && !x.ran('review') && x.prompts.plan.includes('node tools/after-code-change/plan.mjs') && x.prompts['e2e:1'].includes('npm run phone-account') && !x.prompts['e2e:1'].includes('OUTSIDE CODE'), 'our own change walks this Mac as before')

// A Greptile thread that was only refuted is replied to and resolved without a push: the gate is read again, not given up.
const fixed = { applied: [], rerun: [], findings: [{ source: 'codex', summary: 'not a defect', verdict: 'irrelevant', fixed: false }], unrelated: [], needsUser: [], tests: 'none', resolved: ['t1'] }
const held = { status: 'not_ready', pr: 9, head, findings: ['unhandled thread u0: unresolved'], detail: '' }
const shipping = { ...answers({ maestro: [] }), 'gate:1': held, 'gate:2': { ...held, status: 'ready', findings: [] }, 'gate-fix': fixed, merge: { status: 'merged', detail: '' } }
x = await run({ change: 'ours' }, shipping)
check(x.result.pr?.merged === true, `a thread answered and resolved lets the gate pass on its next read: ${x.result.next}`)
const terms = 'docs/guides/after-code-change.md#terminology'
const skill = readFileSync(new URL('../../.agents/skills/after-code-change/SKILL.md', import.meta.url), 'utf8')
check(x.prompts.docs.includes(terms) && skill.split('## 5. Docs')[1]?.includes(terms), 'both docs steps use the same terminology check')
const mismatch = { status: 'needsCode', files: [], why: 'The label counts rounds as conversations' }
for (const ship of [true, false]) {
  const attempt = await run({ change: 'ours', ship }, { ...shipping, docs: mismatch })
  check(!attempt.ran('merge') && attempt.result.blocked?.includes(mismatch.why) && attempt.result.next.includes(mismatch.why), 'a terminology mismatch goes back to the writer with evidence before handoff')
}
// The gate holds a title that isn't a Conventional Commit subject: each step that meets it is told what to do with it.
check(x.prompts['gate:1'].includes('Conventional Commit subject') && x.prompts['gate:1'].includes('each line of its `title_problems`'), 'the gate step titles the pull request and reports a refused title')
check(x.prompts['gate-fix:1'].includes('gh pr edit <n> --title'), 'the fix step edits a refused title of our own pull request')
// The reply's opening words are what pr-gate.py matches: the prompt shows them exactly, with no stray backslash.
check(x.prompts['gate-fix:1'].includes('`Fixed in <sha>: ...`') && !x.prompts['gate-fix:1'].includes('\\`'), 'the fix step is told the reply form the gate accepts')
// A rejected Greptile finding gets one call back, then our judgment stands: never a question for the user.
check(x.prompts['gate-fix:1'].includes('end that thread reply with `@greptileai`') && x.prompts['gate-fix:1'].includes('Never ask the user to settle a disagreement'), 'the fix step is told how a rejected finding is settled')
// The final run is the slow jobs' alone: no reviewer reads anything there, so nothing it waits for is a review.
const due = { ...held, status: 'final_due', findings: [], claudeSkipped: false, needsReader: false }
x = await run({ change: 'ours' }, { ...shipping, 'gate:1': due, 'gate:2': { ...due, status: 'ready' } })
check(x.prompts['gate:2'].includes('--final') && x.prompts['gate:2'].includes('starts the slow jobs this head deferred, and waits') && !x.ran('review') && x.result.pr?.merged === true, `the final wait is for the slow jobs only: ${x.result.next}`)
// Code only a Mac builds, in a change made elsewhere: the session is told how to ask a Mac, whose answer reaches it alone,
// and how to finish. What waits for the user is still asked.
const noMac = { ...due, status: 'needs_mac' }
x = await run({ change: 'ours' }, { ...shipping, 'gate:1': due, 'gate:2': noMac })
check(!x.ran('merge') && !x.ran('gate:3') && x.result.pr?.number === 9 && x.result.blocked === 'no Mac has walked it yet', `a change no Mac has walked isn't merged: ${x.result.blocked}`)
check(x.result.next.includes('tools/mac-walk.py <n>') && x.result.next.includes('--approve-ci <sha> --final') && x.result.next.includes('gh pr merge <n>') && !x.result.next.includes('Ask the user'), `the session asks a Mac, then finishes: ${x.result.next}`)
check(x.prompts['gate:2'].includes('Exit 7: status needs_mac'), 'the gate step reports the missing walk')
const unwalked = { ...walked, checks: [{ platform: 'linux', flow: 'chat', result: 'not_run', detail: 'no display' }] }
x = await run({ change: 'ours' }, { ...shipping, 'e2e:': unwalked, 'gate:1': due, 'gate:2': noMac })
check(x.result.blocked === 'no end-to-end check ran' && x.result.next.startsWith(`Not merged: ${x.result.blocked}. Ask the user`) && x.result.next.includes('mac-walk.py'), `what waits for the user is asked beside it: ${x.result.next}`)
// On an outside pull request the same replies are posted and resolved, so its gate can pass too.
x = await run({ ...outside, ship: true }, shipping)
check(x.result.pr?.merged === true && x.prompts['gate-fix:1'].includes('in its thread and then resolve it') && x.prompts['gate-fix:1'].includes('gets no second one') && !x.prompts['gate-fix:1'].includes('post nothing'), `replies on an outside pull request are posted, once: ${x.result.next}`)
x = await run({ change: 'ours' }, { ...shipping, 'gate-fix': { ...fixed, resolved: [] } })
check(!x.result.pr?.merged && x.result.blocked?.includes('nothing there could be fixed'), `a gate nothing changed for stays held: ${x.result.next}`)

// A sensitive path that merges while Greptile is out of credits has the local reviewer read it first, once, and is gated again.
const unscored = { ...held, status: 'ready', findings: [], claudeSkipped: false, needsReader: true }
x = await run({ change: 'ours' }, { ...shipping, 'gate:1': unscored, 'gate:2': unscored })
check(x.ran('review') && x.ran('gate:2') && x.result.pr?.merged === true, `the local reviewer reads an unscored sensitive change before it merges: ${x.result.next}`)
// What it finds and can't fix holds the merge; an ordinary unscored change needs no local review.
x = await run({ change: 'ours' }, { ...shipping, 'gate:1': unscored, 'gate:2': unscored, review: { ...review, needsUser: [{ summary: 's', options: 'o', recommendation: 'r' }] } })
check(x.ran('review') && !x.result.pr?.merged && !x.ran('merge'), `its open finding holds the merge: ${x.result.next}`)
x = await run({ change: 'ours' }, { ...shipping, 'gate:1': { ...unscored, needsReader: false } })
check(!x.ran('review') && x.result.pr?.merged === true, `no local review without a sensitive path: ${x.result.next}`)

// Docs alone on a sensitive path have no local reviewer: one agent reads them, its findings are settled before the merge.
const docsPlan = { ...plan({ walk: false }), code: false }
const docsOnly = { ...shipping, plan: docsPlan, 'gate:1': unscored, 'gate:2': unscored, 'read-docs': { findings: [] } }
x = await run({ change: 'ours' }, docsOnly)
check(x.ran('read-docs') && !x.ran('review') && !x.ran('gate-fix') && x.result.pr?.merged === true, `unscored sensitive docs are read before they merge: ${x.result.next}`)
x = await run({ change: 'ours' }, { ...docsOnly, 'read-docs': { findings: ['REVIEW.md:9 drops a rule'] } })
check(x.prompts['gate-fix:1']?.includes('REVIEW.md:9 drops a rule') && !x.ran('read-docs (opus)') && x.result.pr?.merged === true, `what the reader finds is settled, then it merges: ${x.result.next}`)
x = await run({ change: 'ours' }, { ...docsOnly, 'read-docs': null })
check(x.ran('read-docs (opus)') && !x.ran('merge') && x.result.blocked?.includes('read of the docs'), `a read that never finished holds the merge: ${x.result.next}`)
x = await run({ change: 'ours' }, { ...docsOnly, 'gate:1': { ...unscored, needsReader: false } })
check(!x.ran('read-docs') && x.result.pr?.merged === true, `other docs go straight to the merge: ${x.result.next}`)

// Someone else's docs get that reader too, and their gate step is asked about any missing score, not only a sensitive one.
x = await run({ ...outside, ship: true }, docsOnly)
check(x.ran('read-docs') && x.result.pr?.merged === true, `outside docs without a score are read before they merge: ${x.result.next}`)

// No step draws an app's screens or measures their texts unasked (docs/guides/ui-screenshots.md#why-by-hand).
for (const [whose, input, given] of [
  ['the walk on a Mac', { change: 'ours', ship: false }, answers({ app: 'macos' })],
  ['the walk on another computer', { change: 'ours', ship: false }, answers({ app: 'linux' })],
  ['the walk of outside code', outside, answers({ app: 'macos' })],
  ['our pull request', { change: 'ours' }, shipping],
]) {
  x = await run(input, given)
  const drawing = Object.keys(x.prompts).filter((step) => x.prompts[step].includes('ui-screenshots/'))
  check(x.ran('e2e') && !drawing.length, `${whose} draws no screens: ${drawing}`)
}

// What the cloud runs of our own change starts before the walk here; whoever gets no push gets none.
const cloud = 'node tools/cloud-tests.mjs --rust --tags chat --gradle all'
x = await run({ change: 'ours' }, answers({ cloud }))
check(x.prompts['e2e:1'].includes(`${cloud} --no-wait`) && x.prompts['e2e:1'].includes('step-clock.py start e2e:1 120'), 'the walk starts the cloud run and has the time to wait for it')
check(x.prompts['e2e:1'].includes('`--pictures` when the change alters'), 'it says how an Android screen is pictured before and after')
for (const args of [{ change: 'ours', ship: false }, outside]) check(!(await run(args, answers({ cloud }))).prompts['e2e:1'].includes('cloud-tests.mjs'), 'no cloud run where the walk may not push')
x = await run({ change: 'ours' }, { ...shipping, plan: plan({ cloud }), 'gate-fix': { ...fixed, applied: ['lost a file'] } })
check(x.prompts['e2e:2']?.includes('Only what the fixes touch') && !x.prompts['e2e:2'].includes(`${cloud} --no-wait`), 'the second walk runs only what the review fixes touched')

// A computer that can't start its own app is told what it lacks, beside the specs it would run.
x = await run({ change: 'ours' }, answers({ app: 'linux', lacks: 'no display' }))
check(x.prompts['e2e:1'].includes('chat.spec.ts') && /can't start the desktop app yet: no display .*report the specs not_run/.test(x.prompts['e2e:1']), 'what the computer lacks is said, and the specs that wait for it')

// Every step that works starts its clock, and a wait for a turn isn't charged to it (tools/step-clock.py).
x = await run({ change: 'ours' }, shipping)
for (const label of ['simplify', 'e2e:1', 'gate:1', 'gate-fix:1', 'merge']) check(x.prompts[label]?.includes(`step-clock.py start ${label} `), `${label} starts its own clock`)
// The script's own timer gives a step the minutes its clock says it was queued, and then leaves it behind.
const waited = []
const quick = (done, ms) => { waited.push(ms / 60_000); return setTimeout(done, 0) }
let asked = 0
x = await run({ change: 'ours' }, { ...shipping, simplify: () => new Promise(() => {}), 'clock:simplify': () => ({ minutes: [30, 45, 45][asked++] }) }, quick)
check(JSON.stringify(waited.filter((m) => m !== 8 && m !== 2)) === '[25,30,15]', `a queued step gets its minutes back, a stuck one still ends: ${waited}`)
check(x.result.unfinished?.includes('simplify') && !x.ran('e2e'), 'and is reported as unfinished')
// A clock that never answers doesn't hold the step's limit up.
x = await run({ change: 'ours' }, { ...shipping, simplify: () => new Promise(() => {}), 'clock:simplify': () => new Promise(() => {}) }, quick)
check(x.result.unfinished?.includes('simplify'), 'a step whose clock never answers is still left behind')

if (failures) process.exit(1)
console.log('ok')
